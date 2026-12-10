use std::collections::HashMap;

use chrono::{Duration as ChronoDuration, Utc};
use serde_json::Value;

use crate::checks::ssl_days_left;
use crate::models::*;
use crate::store::Store;
use crate::util::*;

pub async fn build_snapshot(store: &Store) -> anyhow::Result<StatusSnapshot> {
    let config = store.status_page().await?;
    let groups = store.list_groups().await?;
    let monitors = store.list_monitors(false).await?;
    let incidents = store.active_incidents().await?;
    let maintenances = store.active_maintenance().await?;
    let maintenance_map = store.maintenance_map().await?;
    let uptime_24h = store.uptime_24h_map().await?;
    let uptime_7d = store.uptime_map(7).await?;
    let uptime_30d = store.uptime_map(30).await?;
    let uptime_90d = store.uptime_map(90).await?;
    let history = store.daily_history_map(90).await?;

    let mut views: Vec<MonitorView> = monitors
        .iter()
        .map(|monitor| {
            monitor_view(
                monitor,
                maintenance_map
                    .contains_key(&monitor.id)
                    .then_some("maintenance"),
                uptime_24h.get(&monitor.id).copied(),
                uptime_7d.get(&monitor.id).copied(),
                uptime_30d.get(&monitor.id).copied(),
                uptime_90d.get(&monitor.id).copied(),
                history
                    .get(&monitor.id)
                    .cloned()
                    .unwrap_or_else(|| Store::empty_bars(90)),
            )
        })
        .collect();
    views.sort_by_key(|view| view.name.to_lowercase());
    let view_map: HashMap<i64, MonitorView> =
        views.iter().cloned().map(|view| (view.id, view)).collect();

    let mut group_views: Vec<GroupView> = Vec::new();
    for group in groups {
        let mut items: Vec<MonitorView> = monitors
            .iter()
            .filter(|monitor| monitor.group_id == Some(group.id))
            .map(|monitor| {
                views
                    .iter()
                    .find(|view| view.id == monitor.id)
                    .cloned()
                    .unwrap_or_else(|| {
                        monitor_view(
                            monitor,
                            maintenance_map
                                .contains_key(&monitor.id)
                                .then_some("maintenance"),
                            None,
                            None,
                            None,
                            None,
                            Store::empty_bars(90),
                        )
                    })
            })
            .collect();
        if items.is_empty() {
            continue;
        }
        items.sort_by_key(|item| item.name.to_lowercase());
        let status = aggregate_group_status(&items);
        group_views.push(GroupView {
            id: Some(group.id),
            name: group.name,
            description: group.description,
            status,
            monitor_count: items.len(),
            monitors: items,
        });
    }
    let mut ungrouped: Vec<MonitorView> = monitors
        .iter()
        .filter(|monitor| monitor.group_id.is_none())
        .filter_map(|monitor| view_map.get(&monitor.id).cloned())
        .collect();
    if !ungrouped.is_empty() {
        ungrouped.sort_by_key(|item| item.name.to_lowercase());
        let status = aggregate_group_status(&ungrouped);
        group_views.push(GroupView {
            id: None,
            name: "Other services".to_string(),
            description: None,
            status,
            monitor_count: ungrouped.len(),
            monitors: ungrouped,
        });
    }

    let counts = count_statuses(&views);
    let overall = overall_status(&counts, &views);
    let (headline, description) = if counts.total == 0 {
        (
            "No monitors configured yet.".to_string(),
            "Add your first check from the admin dashboard.".to_string(),
        )
    } else if overall == "pending" {
        (
            "Monitoring is starting.".to_string(),
            "The first checks are still running. Live data will appear here shortly.".to_string(),
        )
    } else {
        (
            overall_label(&overall).to_string(),
            overall_description(&overall, counts.total as usize),
        )
    };

    Ok(StatusSnapshot {
        overall: overall.clone(),
        headline,
        description,
        updated_at: now_iso(),
        counts,
        groups: group_views,
        incidents,
        maintenances,
        settings: public_settings(&config),
    })
}

pub async fn build_monitor_detail(
    store: &Store,
    monitor_id: i64,
) -> anyhow::Result<Option<MonitorDetail>> {
    let Some(monitor) = store.monitor(monitor_id).await? else {
        return Ok(None);
    };
    if !monitor.active {
        return Ok(None);
    }
    let maintenance_map = store.maintenance_map().await?;
    let since_24h = iso(&(Utc::now() - ChronoDuration::hours(24)));
    let uptime_24h = store.uptime_checks(monitor.id, &since_24h).await?;
    let uptime_7d = store.uptime_for_monitor(monitor.id, 7).await?;
    let uptime_30d = store.uptime_for_monitor(monitor.id, 30).await?;
    let uptime_90d = store.uptime_for_monitor(monitor.id, 90).await?;
    let history = store.daily_history(monitor.id, 90).await?;
    let view = monitor_view(
        &monitor,
        maintenance_map
            .contains_key(&monitor.id)
            .then_some("maintenance"),
        uptime_24h,
        uptime_7d,
        uptime_30d,
        uptime_90d,
        history,
    );
    let mut recent_checks = store.recent_checks(monitor.id, 48).await?;
    for check in &mut recent_checks {
        check.message = Some(public_check_message(&check.status, check.in_maintenance).to_string());
    }
    let expiry = monitor.ssl_expiry.clone();
    let public_last_message = public_check_message(&monitor.last_status, false);
    Ok(Some(MonitorDetail {
        monitor: view,
        recent_checks,
        ssl_days_left: ssl_days_left(expiry.as_deref()),
        ssl_expiry: expiry,
        last_message: Some(public_last_message.to_string()),
        last_status_code: monitor.last_status_code,
    }))
}

pub async fn public_history(
    store: &Store,
    kind: &str,
    search: &str,
    limit: i64,
) -> anyhow::Result<Vec<HistoryItem>> {
    store.history(kind, search, limit, 0).await
}

pub fn monitor_view(
    monitor: &Monitor,
    override_status: Option<&str>,
    uptime_24h: Option<f64>,
    uptime_7d: Option<f64>,
    uptime_30d: Option<f64>,
    uptime_90d: Option<f64>,
    history: Vec<Bar>,
) -> MonitorView {
    let status = if !monitor.active {
        "paused".to_string()
    } else if let Some(status) = override_status {
        status.to_string()
    } else if monitor.monitor_type == "manual" {
        monitor.manual_status.clone()
    } else {
        monitor.last_status.clone()
    };
    MonitorView {
        id: monitor.id,
        name: monitor.name.clone(),
        description: monitor.description.clone().unwrap_or_default(),
        monitor_type: monitor.monitor_type.clone(),
        status,
        response_ms: monitor.last_response_ms,
        last_checked_at: monitor.last_checked_at.clone(),
        interval_seconds: monitor.interval_seconds,
        ssl_expiry: monitor.ssl_expiry.clone(),
        uptime_24h,
        uptime_7d,
        uptime_30d,
        uptime_90d,
        history,
        active: monitor.active,
    }
}

pub fn public_settings(config: &StatusPageConfig) -> PublicSettings {
    PublicSettings {
        title: config.title.clone(),
        description: config.description.clone(),
        logo_url: config.logo_url.clone(),
        accent: config.accent.clone(),
        theme: config.theme.clone(),
        show_hero: config.show_hero,
        show_uptime_bars: config.show_uptime_bars,
        show_response_time: config.show_response_time,
        show_history: config.show_history,
        show_subscribe: config.show_subscribe,
        show_powered_by: config.show_powered_by,
        footer_text: config.footer_text.clone(),
        footer_links: config.footer_links.clone(),
    }
}

fn public_check_message(status: &str, in_maintenance: bool) -> &'static str {
    if in_maintenance {
        return "Maintenance check completed.";
    }
    match status {
        "up" => "Check succeeded.",
        "degraded" => "Slow response detected.",
        "down" => "Check failed.",
        _ => "Check completed.",
    }
}

pub fn count_statuses(views: &[MonitorView]) -> StatusCounts {
    let mut counts = StatusCounts {
        total: views.len() as i64,
        up: 0,
        down: 0,
        degraded: 0,
        maintenance: 0,
        paused: 0,
        pending: 0,
    };
    for view in views {
        match view.status.as_str() {
            "up" => counts.up += 1,
            "down" => counts.down += 1,
            "degraded" => counts.degraded += 1,
            "maintenance" => counts.maintenance += 1,
            "paused" => counts.paused += 1,
            _ => counts.pending += 1,
        }
    }
    counts
}

fn overall_status(counts: &StatusCounts, views: &[MonitorView]) -> String {
    if counts.total == 0 {
        return "operational".to_string();
    }
    let active: Vec<&MonitorView> = views
        .iter()
        .filter(|view| view.active && view.status != "paused")
        .collect();
    if active.is_empty() {
        return "operational".to_string();
    }
    if active.iter().any(|view| view.status == "down") {
        return "down".to_string();
    }
    if active.iter().any(|view| view.status == "degraded") {
        return "degraded".to_string();
    }
    if active.iter().any(|view| view.status == "maintenance") {
        return "maintenance".to_string();
    }
    if active.iter().all(|view| view.status == "pending") {
        return "pending".to_string();
    }
    "operational".to_string()
}

fn aggregate_group_status(items: &[MonitorView]) -> String {
    let active: Vec<&MonitorView> = items
        .iter()
        .filter(|item| item.active && item.status != "paused")
        .collect();
    if active.is_empty() {
        return "operational".to_string();
    }
    if active.iter().any(|item| item.status == "down") {
        return "down".to_string();
    }
    if active.iter().any(|item| item.status == "degraded") {
        return "degraded".to_string();
    }
    if active.iter().any(|item| item.status == "maintenance") {
        return "maintenance".to_string();
    }
    "operational".to_string()
}

pub async fn admin_overview(store: &Store) -> anyhow::Result<Value> {
    let stats = store.dashboard_stats().await?;
    let monitors = store.list_monitors(true).await?;
    let response_24h = {
        let since = iso(&(Utc::now() - ChronoDuration::hours(24)));
        store.status_totals(&since).await?
    };
    let groups = store.list_groups().await?;
    Ok(serde_json::json!({
        "stats": stats,
        "monitors": monitors,
        "groups": groups,
        "active_incidents": store.active_incidents().await?,
        "active_maintenance": store.active_maintenance().await?,
        "recent_checks": store.latest_checks(12).await?.into_iter().map(|(check, name)| {
            json_check(&check, &name)
        }).collect::<Vec<_>>(),
        "status_totals_24h": response_24h,
    }))
}

fn json_check(check: &Check, monitor_name: &str) -> Value {
    serde_json::json!({
        "id": check.id,
        "monitor_id": check.monitor_id,
        "monitor_name": monitor_name,
        "status": check.status,
        "response_ms": check.response_ms,
        "status_code": check.status_code,
        "message": check.message,
        "checked_at": check.checked_at,
        "in_maintenance": check.in_maintenance,
    })
}

pub fn group_history(items: &[HistoryItem]) -> Vec<(String, Vec<HistoryItem>)> {
    let mut groups: Vec<(String, Vec<HistoryItem>)> = Vec::new();
    for item in items {
        let key = month_key(&item.date);
        if let Some((_, bucket)) = groups.iter_mut().find(|(month, _)| month == &key) {
            bucket.push(item.clone());
        } else {
            groups.push((key, vec![item.clone()]));
        }
    }
    groups
}

pub fn history_counts(items: &[HistoryItem]) -> HashMap<String, i64> {
    let mut counts = HashMap::from([
        ("all".to_string(), items.len() as i64),
        ("incident".to_string(), 0),
        ("maintenance".to_string(), 0),
    ]);
    for item in items {
        *counts.entry(item.kind.clone()).or_insert(0) += 1;
    }
    counts
}
