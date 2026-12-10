use std::sync::Arc;

use chrono::Utc;
use dashmap::DashMap;
use dashmap::mapref::entry::Entry;
use tokio::sync::Semaphore;
use tokio::time::{Duration, MissedTickBehavior};
use tracing::{info, warn};

use crate::checks::{CheckResult, run_check, ssl_days_left};
use crate::models::{Check, Monitor};
use crate::notifications::{NotificationEvent, Notifier};
use crate::store::Store;
use crate::util::{iso, now_iso, parse_iso, response_label, truncate};

#[derive(Clone)]
pub struct Scheduler {
    store: Store,
    notifier: Notifier,
    semaphore: Arc<Semaphore>,
    in_flight: Arc<DashMap<i64, ()>>,
    workers: usize,
}

impl Scheduler {
    pub fn spawn(store: Store, notifier: Notifier, workers: usize) -> Self {
        let scheduler = Self {
            store,
            notifier,
            semaphore: Arc::new(Semaphore::new(workers.max(1))),
            in_flight: Arc::new(DashMap::new()),
            workers: workers.max(1),
        };
        tokio::spawn(scheduler.clone().run());
        scheduler
    }

    async fn run(self) {
        info!(workers = self.workers, "monitor scheduler started");
        let mut ticker = tokio::time::interval(Duration::from_secs(1));
        ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut prune_ticker = tokio::time::interval_at(
            tokio::time::Instant::now() + Duration::from_secs(6 * 3600),
            Duration::from_secs(6 * 3600),
        );
        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    if let Err(error) = self.tick().await {
                        warn!(error = %error, "scheduler tick failed");
                    }
                }
                _ = prune_ticker.tick() => {
                    let scheduler = self.clone();
                    tokio::spawn(async move {
                        if let Err(error) = scheduler.prune().await {
                            warn!(error = %error, "prune job failed");
                        }
                    });
                }
            }
        }
    }

    async fn tick(&self) -> anyhow::Result<()> {
        let changed = self.store.refresh_maintenance_statuses().await?;
        for item in changed {
            let (kind, title, message) = if item.status == "completed" {
                (
                    "maintenance_ended",
                    format!("Maintenance ended: {}", item.title),
                    format!(
                        "The maintenance window has ended.\n\n{}",
                        item.summary.clone().unwrap_or_default()
                    ),
                )
            } else {
                (
                    "maintenance_started",
                    format!("Maintenance started: {}", item.title),
                    format!(
                        "A scheduled maintenance window is now in progress.\n\n{}",
                        item.summary.clone().unwrap_or_default()
                    ),
                )
            };
            let monitor_ids: Vec<i64> = if item.affects_all {
                self.store
                    .list_monitors(false)
                    .await?
                    .into_iter()
                    .map(|monitor| monitor.id)
                    .collect()
            } else {
                item.monitors.iter().map(|monitor| monitor.id).collect()
            };
            self.notifier
                .dispatch_for_monitors(
                    NotificationEvent::global(kind, title, message),
                    &monitor_ids,
                )
                .await;
        }

        let due = self.store.due_monitors(100).await?;
        for monitor in due {
            if !monitor.active {
                continue;
            }
            if monitor.monitor_type == "push" {
                if let Err(error) = self.watch_push(&monitor).await {
                    warn!(monitor = %monitor.name, error = %error, "push watchdog failed");
                }
                continue;
            }
            let monitor_id = monitor.id;
            match self.in_flight.entry(monitor_id) {
                Entry::Occupied(_) => continue,
                Entry::Vacant(entry) => {
                    entry.insert(());
                }
            }
            let next = Utc::now() + chrono::Duration::seconds(monitor.interval_seconds.max(10));
            if let Err(error) = self.store.claim_monitor(monitor_id, &iso(&next)).await {
                self.in_flight.remove(&monitor_id);
                warn!(monitor = %monitor.name, error = %error, "could not claim monitor");
                continue;
            }
            let permit = match self.semaphore.clone().acquire_owned().await {
                Ok(permit) => permit,
                Err(_) => {
                    self.in_flight.remove(&monitor_id);
                    break;
                }
            };
            let scheduler = self.clone();
            tokio::spawn(async move {
                if let Err(error) = scheduler.execute_monitor(monitor_id).await {
                    warn!(monitor_id, error = %error, "monitor check failed");
                }
                drop(permit);
            });
        }
        Ok(())
    }

    async fn execute_monitor(&self, monitor_id: i64) -> anyhow::Result<()> {
        let result = async {
            let Some(monitor) = self.store.monitor(monitor_id).await? else {
                return Ok(());
            };
            if !monitor.active || monitor.monitor_type == "manual" || monitor.monitor_type == "push"
            {
                return Ok(());
            }
            let fetch_certificate =
                monitor.monitor_type == "http" || monitor.monitor_type == "keyword";
            let fetch_certificate = fetch_certificate
                && monitor
                    .ssl_checked_at
                    .as_deref()
                    .and_then(parse_iso)
                    .is_none_or(|checked| Utc::now() - checked > chrono::Duration::hours(12));
            let check_timeout = Duration::from_secs_f64(monitor.timeout_seconds.max(1.0) + 5.0);
            let result =
                match tokio::time::timeout(check_timeout, run_check(&monitor, fetch_certificate))
                    .await
                {
                    Ok(result) => result,
                    Err(_) => CheckResult::down(None, "Check timed out."),
                };
            let Some(latest) = self.store.monitor(monitor.id).await? else {
                return Ok(());
            };
            if !latest.active {
                return Ok(());
            }
            let maintenance = self.store.maintenance_map().await?;
            let in_maintenance = maintenance.contains_key(&latest.id);
            self.process_result(&latest, result, in_maintenance).await?;
            Ok(())
        }
        .await;
        self.in_flight.remove(&monitor_id);
        result
    }

    async fn process_result(
        &self,
        monitor: &Monitor,
        mut result: CheckResult,
        in_maintenance: bool,
    ) -> anyhow::Result<()> {
        let now = Utc::now();
        let checked_at = iso(&now);
        let previous = monitor.last_status.clone();
        let mut failures = monitor.consecutive_failures;
        let mut effective;
        let next_seconds;
        if result.status == "down" {
            failures += 1;
            if failures <= monitor.retries {
                effective = previous.clone();
                next_seconds = monitor.retry_interval_seconds;
                result.message = format!(
                    "Attempt {failures} of {} failed: {}",
                    monitor.retries + 1,
                    result.message
                );
            } else {
                effective = "down".to_string();
                next_seconds = monitor.interval_seconds;
            }
        } else {
            failures = 0;
            effective = result.status.clone();
            next_seconds = monitor.interval_seconds;
            if let Some(threshold) = monitor.slow_threshold_ms {
                if result.response_ms.is_some_and(|ms| ms > threshold as f64) {
                    effective = "degraded".to_string();
                    result.status = "degraded".to_string();
                    result.message = format!(
                        "{} Response exceeded the {} ms threshold.",
                        result.message, threshold
                    );
                }
            }
        }
        if in_maintenance {
            effective = result.status.clone();
        }
        self.store
            .save_check(
                monitor.id,
                &result.status,
                result.response_ms,
                result.status_code,
                &result.message,
                Some(&checked_at),
                in_maintenance,
            )
            .await?;
        let next = now + chrono::Duration::seconds(next_seconds);
        self.store
            .update_monitor_state(
                monitor.id,
                &effective,
                &result.message,
                failures,
                Some(&iso(&next)),
                Some(&checked_at),
                result.response_ms,
                result.status_code,
                result.ssl_expiry.as_deref(),
                result.ssl_expiry.as_deref().map(|_| checked_at.as_str()),
                None,
            )
            .await?;
        let updated_monitor = self
            .store
            .monitor(monitor.id)
            .await?
            .unwrap_or_else(|| monitor.clone());

        if let Some(expiry) = &result.ssl_expiry {
            if let Some(days) = ssl_days_left(Some(expiry)) {
                let should_alert = monitor
                    .ssl_alerted_at
                    .as_deref()
                    .and_then(parse_iso)
                    .is_none_or(|last| now - last > chrono::Duration::hours(24));
                if days <= monitor.ssl_warning_days && should_alert {
                    let event = NotificationEvent::monitor(
                        "ssl",
                        &updated_monitor,
                        format!("TLS certificate expiring: {}", monitor.name),
                        format!(
                            "The TLS certificate for {} expires in {} day(s) ({}). Renew it before it expires.",
                            monitor.name,
                            days,
                            crate::util::format_date(Some(expiry))
                        ),
                    );
                    self.notifier.dispatch(event).await;
                    self.store.mark_ssl_alerted(monitor.id).await?;
                }
            }
        }

        let monitor_name = monitor.name.clone();
        let open_incident = self.store.find_open_auto_incident(monitor.id).await?;
        if effective == "down" {
            if !in_maintenance && open_incident.is_none() {
                let title = format!("Monitor '{monitor_name}' is down");
                let summary = format!(
                    "Automated checks could not reach {monitor_name}. We are investigating the outage."
                );
                match self
                    .store
                    .create_incident(
                        &title,
                        &summary,
                        "minor",
                        "investigating",
                        &[monitor.id],
                        true,
                        Some("Automated monitoring detected an outage. We are investigating."),
                    )
                    .await
                {
                    Ok(_) => {
                        self.notifier
                            .dispatch_for_monitors(
                                NotificationEvent::global(
                                    "incident_opened",
                                    format!("Incident opened: {title}"),
                                    summary.clone(),
                                ),
                                &[monitor.id],
                            )
                            .await;
                    }
                    Err(error) => {
                        warn!(monitor = %monitor_name, error = %error, "could not create incident");
                    }
                }
                let event = NotificationEvent::monitor(
                    "down",
                    &updated_monitor,
                    format!("🔴 Monitor down: {monitor_name}"),
                    format!(
                        "{monitor_name} is down.\n\n{}\n\nResponse: {}",
                        truncate(&result.message, 300),
                        response_label(result.response_ms)
                    ),
                );
                self.notifier.dispatch(event).await;
            }
        } else {
            let had_incident = open_incident.is_some();
            let resolved = if had_incident {
                self.store
                    .resolve_auto_incidents(
                        monitor.id,
                        "The service has recovered and checks are succeeding again.",
                    )
                    .await?
            } else {
                Vec::new()
            };
            if had_incident {
                self.notifier
                    .dispatch_for_monitors(
                        NotificationEvent::global(
                            "incident_resolved",
                            format!("Incident resolved: {monitor_name}"),
                            format!(
                                "{monitor_name} has recovered and checks are succeeding again."
                            ),
                        ),
                        &[monitor.id],
                    )
                    .await;
            }
            if previous == "down" || !resolved.is_empty() {
                let event = NotificationEvent::monitor(
                    "up",
                    &updated_monitor,
                    format!("🟢 Monitor recovered: {monitor_name}"),
                    format!(
                        "{monitor_name} has recovered.\n\n{}\n\nResponse: {}",
                        truncate(&result.message, 300),
                        response_label(result.response_ms)
                    ),
                );
                self.notifier.dispatch(event).await;
            } else if !in_maintenance && effective == "degraded" && previous != "degraded" {
                let event = NotificationEvent::monitor(
                    "degraded",
                    &updated_monitor,
                    format!("🟡 Monitor degraded: {monitor_name}"),
                    format!(
                        "{monitor_name} is responding slowly.\n\n{}",
                        truncate(&result.message, 300)
                    ),
                );
                self.notifier.dispatch(event).await;
            }
        }
        Ok(())
    }

    async fn watch_push(&self, monitor: &Monitor) -> anyhow::Result<()> {
        let Some(monitor) = self.store.monitor(monitor.id).await? else {
            return Ok(());
        };
        let monitor = &monitor;
        let now = Utc::now();
        let next = now + chrono::Duration::seconds(30.min(monitor.interval_seconds.max(10)));
        self.store
            .set_next_check(monitor.id, Some(&iso(&next)))
            .await?;
        let last_push = monitor
            .last_push_at
            .as_deref()
            .or(Some(monitor.created_at.as_str()))
            .and_then(parse_iso);
        let grace = monitor.interval_seconds + monitor.push_grace_seconds;
        let overdue = last_push
            .map(|last| (now - last).num_seconds() > grace)
            .unwrap_or(true);
        if !overdue {
            return Ok(());
        }
        let maintenance = self.store.maintenance_map().await?;
        let in_maintenance = maintenance.contains_key(&monitor.id);
        let Some(fresh) = self.store.monitor(monitor.id).await? else {
            return Ok(());
        };
        let fresh_last_push = fresh
            .last_push_at
            .as_deref()
            .or(Some(fresh.created_at.as_str()))
            .and_then(parse_iso);
        if fresh_last_push.is_some_and(|last| (Utc::now() - last).num_seconds() <= grace) {
            return Ok(());
        }
        let message = match monitor.last_push_at.as_deref() {
            Some(last_push) => format!(
                "No heartbeat received in {} (expected every {}).",
                crate::util::humanize_ago(Some(last_push)),
                crate::util::humanize_duration(Some(monitor.interval_seconds))
            ),
            None => format!(
                "No heartbeat received yet (expected every {}).",
                crate::util::humanize_duration(Some(monitor.interval_seconds))
            ),
        };
        if monitor.last_status == "down" {
            if !in_maintenance
                && self
                    .store
                    .find_open_auto_incident(monitor.id)
                    .await?
                    .is_none()
            {
                let title = format!("Monitor '{}' is down", monitor.name);
                self.store
                    .create_incident(
                        &title,
                        "The push monitor stopped receiving heartbeats. We are investigating.",
                        "minor",
                        "investigating",
                        &[monitor.id],
                        true,
                        Some("Automated monitoring stopped receiving heartbeats. We are investigating."),
                    )
                    .await?;
                self.notifier
                    .dispatch_for_monitors(
                        NotificationEvent::global(
                            "incident_opened",
                            format!("Incident opened: {title}"),
                            "The push monitor stopped receiving heartbeats.",
                        ),
                        &[monitor.id],
                    )
                    .await;
            }
            return Ok(());
        }
        self.store
            .save_check(
                monitor.id,
                "down",
                None,
                None,
                &message,
                None,
                in_maintenance,
            )
            .await?;
        self.store
            .update_monitor_state(
                monitor.id,
                "down",
                &message,
                monitor.consecutive_failures + 1,
                Some(&iso(&next)),
                None,
                None,
                None,
                None,
                None,
                None,
            )
            .await?;
        let updated_monitor = self
            .store
            .monitor(monitor.id)
            .await?
            .unwrap_or_else(|| monitor.clone());
        if !in_maintenance
            && self
                .store
                .find_open_auto_incident(monitor.id)
                .await?
                .is_none()
        {
            let title = format!("Monitor '{}' is down", monitor.name);
            let summary = "The push monitor stopped receiving heartbeats. We are investigating.";
            self.store
                .create_incident(
                    &title,
                    summary,
                    "minor",
                    "investigating",
                    &[monitor.id],
                    true,
                    Some(
                        "Automated monitoring stopped receiving heartbeats. We are investigating.",
                    ),
                )
                .await?;
            self.notifier
                .dispatch_for_monitors(
                    NotificationEvent::global(
                        "incident_opened",
                        format!("Incident opened: {title}"),
                        summary,
                    ),
                    &[monitor.id],
                )
                .await;
            let event = NotificationEvent::monitor(
                "down",
                &updated_monitor,
                format!("🔴 Monitor down: {}", monitor.name),
                message,
            );
            self.notifier.dispatch(event).await;
        }
        Ok(())
    }

    pub async fn handle_push(&self, token: &str) -> anyhow::Result<(Monitor, bool)> {
        let Some(monitor) = self.store.monitor_by_push_token(token).await? else {
            return Err(anyhow::anyhow!("Unknown push token."));
        };
        if !monitor.active {
            return Err(anyhow::anyhow!("This push monitor is paused."));
        }
        let maintenance = self.store.maintenance_map().await?;
        let in_maintenance = maintenance.contains_key(&monitor.id);
        let previous = monitor.last_status.clone();
        self.store.record_push(monitor.id, in_maintenance).await?;
        self.store
            .update_monitor_state(
                monitor.id,
                "up",
                "Heartbeat received",
                0,
                Some(&iso(
                    &(Utc::now() + chrono::Duration::seconds(monitor.interval_seconds))
                )),
                Some(&now_iso()),
                None,
                None,
                None,
                None,
                Some(&now_iso()),
            )
            .await?;
        let resolved = self
            .store
            .resolve_auto_incidents(monitor.id, "The push heartbeat has resumed.")
            .await?;
        let updated_monitor = self
            .store
            .monitor(monitor.id)
            .await?
            .unwrap_or_else(|| monitor.clone());
        if !resolved.is_empty() {
            self.notifier
                .dispatch_for_monitors(
                    NotificationEvent::global(
                        "incident_resolved",
                        format!("Incident resolved: {}", monitor.name),
                        "Push heartbeats have resumed.".to_string(),
                    ),
                    &[monitor.id],
                )
                .await;
        }
        if !resolved.is_empty() || previous == "down" {
            let event = NotificationEvent::monitor(
                "up",
                &updated_monitor,
                format!("🟢 Monitor recovered: {}", monitor.name),
                "Push heartbeats have resumed.".to_string(),
            );
            self.notifier.dispatch(event).await;
        }
        let updated = self
            .store
            .monitor(monitor.id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("Monitor disappeared."))?;
        Ok((updated, previous == "down"))
    }

    pub async fn run_now(&self, monitor_id: i64) -> anyhow::Result<bool> {
        let Some(monitor) = self.store.monitor(monitor_id).await? else {
            return Ok(false);
        };
        if monitor.monitor_type == "manual" {
            return Ok(false);
        }
        if monitor.monitor_type == "push" {
            return Ok(false);
        }
        match self.in_flight.entry(monitor_id) {
            Entry::Occupied(_) => Ok(false),
            Entry::Vacant(entry) => {
                entry.insert(());
                let scheduler = self.clone();
                tokio::spawn(async move {
                    let permit = scheduler.semaphore.clone().acquire_owned().await;
                    if let Err(error) = scheduler.execute_monitor(monitor_id).await {
                        warn!(monitor_id, error = %error, "manual check failed");
                    }
                    drop(permit);
                });
                Ok(true)
            }
        }
    }

    pub async fn recent_checks(&self, monitor_id: i64, limit: i64) -> anyhow::Result<Vec<Check>> {
        self.store.recent_checks(monitor_id, limit).await
    }

    async fn prune(&self) -> anyhow::Result<()> {
        let settings = self.store.app_settings().await?;
        let result = self
            .store
            .prune(
                settings.check_retention_days,
                settings.incident_retention_days,
                60,
            )
            .await?;
        info!(?result, "retention cleanup complete");
        Ok(())
    }

    pub fn serialize_state(&self) -> serde_json::Value {
        serde_json::json!({
            "workers": self.workers,
            "in_flight": self.in_flight.len(),
            "time": now_iso(),
        })
    }
}
