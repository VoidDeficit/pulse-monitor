use axum::Json;
use axum::body::Bytes;
use axum::extract::{Extension, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::models::*;
use crate::notifications::NotificationEvent;
use crate::security::{SESSION_COOKIE, hash_password, password_policy, verify_password};

use super::auth::{clear_cookie, cookie_value, validate_username};
use super::pages::public_base;
use super::{ApiError, AppState};

#[derive(Debug, Deserialize)]
pub struct IncidentQuery {
    pub status: Option<String>,
    pub q: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct AccountPayload {
    pub username: Option<String>,
    pub current_password: Option<String>,
    pub new_password: Option<String>,
    pub new_password_confirm: Option<String>,
}

pub async fn overview(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let base = public_base(&state, &headers).await;
    let stats = state.store.dashboard_stats().await?;
    let monitors = state.store.list_monitors(true).await?;
    let notification_map = state.store.monitor_notification_map().await?;
    let mut monitor_values = Vec::new();
    for monitor in &monitors {
        let ids = notification_map
            .get(&monitor.id)
            .cloned()
            .unwrap_or_default();
        monitor_values.push(monitor_json_with_ids(&base, monitor, &ids));
    }
    let groups = state.store.list_groups().await?;
    let active_incidents = state.store.active_incidents().await?;
    let active_maintenance = state.store.active_maintenance().await?;
    let recent = state.store.latest_checks(12).await?;
    let recent_checks: Vec<Value> = recent
        .iter()
        .map(|(check, name)| check_json(check, name))
        .collect();
    Ok(Json(json!({
        "stats": stats,
        "monitors": monitor_values,
        "groups": groups,
        "active_incidents": active_incidents,
        "active_maintenance": active_maintenance,
        "recent_checks": recent_checks,
    })))
}

pub async fn me(
    State(state): State<AppState>,
    Extension(session): Extension<SessionInfo>,
) -> Result<Json<Value>, ApiError> {
    let user = state
        .store
        .get_user(session.user_id)
        .await?
        .ok_or_else(|| ApiError::unauthorized("User no longer exists."))?;
    Ok(Json(json!({
        "user": {"id": user.id, "username": user.username},
        "csrf": session.csrf_token,
    })))
}

pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(raw) = cookie_value(&headers, SESSION_COOKIE) {
        let _ = state.store.delete_session(&raw).await;
    }
    let mut response = Json(json!({"ok": true})).into_response();
    if let Ok(value) = HeaderValue::from_str(&clear_cookie(&state, &headers)) {
        response.headers_mut().append(header::SET_COOKIE, value);
    }
    response
}

pub async fn gamedig_games() -> Json<Value> {
    let mut games: Vec<Value> = gamedig::GAMES
        .entries()
        .map(|(key, game)| {
            json!({
                "key": *key,
                "name": game.name,
                "default_port": game.default_port,
            })
        })
        .collect();
    games.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Json(json!({"games": games}))
}

pub async fn list_monitors(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let base = public_base(&state, &headers).await;
    let monitors = state.store.list_monitors(true).await?;
    let notification_map = state.store.monitor_notification_map().await?;
    let mut values = Vec::new();
    for monitor in &monitors {
        let ids = notification_map
            .get(&monitor.id)
            .cloned()
            .unwrap_or_default();
        values.push(monitor_json_with_ids(&base, monitor, &ids));
    }
    Ok(Json(json!({
        "monitors": values,
        "groups": state.store.list_groups().await?,
        "notifications": state.store.list_notifications(false).await?,
    })))
}

pub async fn get_monitor(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let monitor = state
        .store
        .monitor(id)
        .await?
        .ok_or_else(|| ApiError::not_found("Monitor not found."))?;
    let base = public_base(&state, &headers).await;
    Ok(Json(monitor_json(&state, &base, &monitor).await?))
}

pub async fn create_monitor(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<MonitorPayload>,
) -> Result<Json<Value>, ApiError> {
    let monitor = state.store.create_monitor(payload).await?;
    let base = public_base(&state, &headers).await;
    Ok(Json(monitor_json(&state, &base, &monitor).await?))
}

pub async fn update_monitor(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(payload): Json<MonitorPayload>,
) -> Result<Json<Value>, ApiError> {
    let monitor = state
        .store
        .update_monitor(id, payload)
        .await?
        .ok_or_else(|| ApiError::not_found("Monitor not found."))?;
    let base = public_base(&state, &headers).await;
    Ok(Json(monitor_json(&state, &base, &monitor).await?))
}

pub async fn delete_monitor(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    if !state.store.delete_monitor(id).await? {
        return Err(ApiError::not_found("Monitor not found."));
    }
    Ok(Json(json!({"ok": true})))
}

#[derive(Debug, Deserialize)]
pub struct MonitorChecksQuery {
    pub before: Option<i64>,
    pub limit: Option<i64>,
    pub page: Option<i64>,
    pub page_size: Option<i64>,
}

pub async fn monitor_detail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let monitor = state
        .store
        .monitor(id)
        .await?
        .ok_or_else(|| ApiError::not_found("Monitor not found."))?;
    let base = public_base(&state, &headers).await;
    let monitor_value = monitor_json(&state, &base, &monitor).await?;
    let now = chrono::Utc::now();
    let since_24h = crate::util::iso(&(now - chrono::Duration::hours(24)));
    let check_page_size = 15_i64;
    let checks = state.store.checks_offset(id, check_page_size, 0).await?;
    let check_total = state.store.count_checks(id).await?;
    let check_page_count = ((check_total + check_page_size - 1) / check_page_size).max(1);
    let raw_series = state.store.checks_since(id, &since_24h, 5000).await?;
    let step = ((raw_series.len() as f64) / 240.0).ceil().max(1.0) as usize;
    let mut series: Vec<Value> = raw_series
        .iter()
        .enumerate()
        .filter(|(index, _)| index % step == 0)
        .map(|(_, check)| {
            json!({
                "checked_at": check.checked_at,
                "response_ms": check.response_ms,
                "status": check.status,
                "in_maintenance": check.in_maintenance,
            })
        })
        .collect();
    if let Some(last) = raw_series.last() {
        if series
            .last()
            .and_then(|entry| entry.get("checked_at"))
            .and_then(Value::as_str)
            != Some(last.checked_at.as_str())
        {
            series.push(json!({
                "checked_at": last.checked_at,
                "response_ms": last.response_ms,
                "status": last.status,
                "in_maintenance": last.in_maintenance,
            }));
        }
    }
    let history = state.store.daily_history(id, 90).await?;
    let uptime_24h = state.store.uptime_checks(id, &since_24h).await?;
    let uptime_7d = state.store.uptime_for_monitor(id, 7).await?;
    let uptime_30d = state.store.uptime_for_monitor(id, 30).await?;
    let uptime_90d = state.store.uptime_for_monitor(id, 90).await?;
    let average_response_24h = state.store.average_response_since(id, &since_24h).await?;
    let incidents = state.store.incidents_for_monitor(id, 5).await?;
    Ok(Json(json!({
        "monitor": monitor_value,
        "checks": checks,
        "checks_page": {
            "page": 1,
            "page_size": check_page_size,
            "total": check_total,
            "page_count": check_page_count,
        },
        "has_more_checks": check_total > check_page_size,
        "series": series,
        "history": history,
        "uptime": {
            "24h": uptime_24h,
            "7d": uptime_7d,
            "30d": uptime_30d,
            "90d": uptime_90d,
        },
        "average_response_24h": average_response_24h,
        "incidents": incidents,
        "ssl_days_left": crate::checks::ssl_days_left(monitor.ssl_expiry.as_deref()),
    })))
}

pub async fn monitor_checks(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<MonitorChecksQuery>,
) -> Result<Json<Value>, ApiError> {
    if state.store.monitor(id).await?.is_none() {
        return Err(ApiError::not_found("Monitor not found."));
    }
    if let Some(before) = query.before {
        let limit = query.limit.unwrap_or(50).clamp(1, 200);
        let mut checks = state.store.checks_page(id, Some(before), limit).await?;
        let has_more = checks.len() > limit as usize;
        if has_more {
            checks.truncate(limit as usize);
        }
        return Ok(Json(json!({"checks": checks, "has_more": has_more})));
    }
    let page_size = query.page_size.unwrap_or(15).clamp(1, 50);
    let total = state.store.count_checks(id).await?;
    let page_count = ((total + page_size - 1) / page_size).max(1);
    let page = query.page.unwrap_or(1).clamp(1, page_count);
    let checks = state
        .store
        .checks_offset(id, page_size, (page - 1) * page_size)
        .await?;
    Ok(Json(json!({
        "checks": checks,
        "page": page,
        "page_size": page_size,
        "total": total,
        "page_count": page_count,
        "has_more": page < page_count,
    })))
}

pub async fn clear_monitor_checks(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    if state.store.monitor(id).await?.is_none() {
        return Err(ApiError::not_found("Monitor not found."));
    }
    let deleted = state.store.clear_checks(id).await?;
    Ok(Json(json!({"ok": true, "deleted": deleted})))
}

pub async fn clear_monitor_events(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    if state.store.monitor(id).await?.is_none() {
        return Err(ApiError::not_found("Monitor not found."));
    }
    let deleted = state.store.clear_auto_incidents(id).await?;
    Ok(Json(json!({"ok": true, "deleted": deleted})))
}

pub async fn check_monitor(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let monitor = state
        .store
        .monitor(id)
        .await?
        .ok_or_else(|| ApiError::not_found("Monitor not found."))?;
    if !monitor.active {
        return Err(ApiError::conflict("Resume the monitor before checking it."));
    }
    let scheduler = state
        .scheduler
        .as_ref()
        .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "Scheduler is disabled."))?;
    if scheduler.run_now(id).await? {
        Ok(Json(json!({"queued": true})))
    } else {
        Err(ApiError::conflict(
            "A check is already running, or this monitor is passive.",
        ))
    }
}

pub async fn pause_monitor(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    if !state.store.set_monitor_active(id, false).await? {
        return Err(ApiError::not_found("Monitor not found."));
    }
    Ok(Json(json!({"ok": true})))
}

pub async fn resume_monitor(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    if !state.store.set_monitor_active(id, true).await? {
        return Err(ApiError::not_found("Monitor not found."));
    }
    Ok(Json(json!({"ok": true})))
}

pub async fn create_group(
    State(state): State<AppState>,
    Json(payload): Json<GroupPayload>,
) -> Result<Json<Value>, ApiError> {
    let name = payload
        .name
        .as_deref()
        .ok_or_else(|| ApiError::bad_request("Group name is required."))?;
    let group = state
        .store
        .create_group(
            name,
            payload.description.as_deref().unwrap_or(""),
            payload.sort_order,
        )
        .await?;
    Ok(Json(json!(group)))
}

pub async fn update_group(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(payload): Json<GroupPayload>,
) -> Result<Json<Value>, ApiError> {
    let group = state
        .store
        .update_group(id, payload)
        .await?
        .ok_or_else(|| ApiError::not_found("Group not found."))?;
    Ok(Json(json!(group)))
}

pub async fn delete_group(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    if !state.store.delete_group(id).await? {
        return Err(ApiError::not_found("Group not found."));
    }
    Ok(Json(json!({"ok": true})))
}

pub async fn list_incidents(
    State(state): State<AppState>,
    Query(query): Query<IncidentQuery>,
) -> Result<Json<Value>, ApiError> {
    let status = query.status.as_deref().filter(|value| !value.is_empty());
    let incidents = state
        .store
        .list_incidents(
            status,
            query.limit.unwrap_or(100).clamp(1, 500),
            query.offset.unwrap_or(0).max(0),
            query.q.as_deref().unwrap_or(""),
            true,
        )
        .await?;
    Ok(Json(json!({
        "incidents": incidents,
        "active_count": state.store.count_incidents(Some("active")).await?,
    })))
}

pub async fn get_incident(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<IncidentView>, ApiError> {
    let incident = state
        .store
        .incident(id)
        .await?
        .ok_or_else(|| ApiError::not_found("Incident not found."))?;
    Ok(Json(incident))
}

pub async fn create_incident(
    State(state): State<AppState>,
    Json(payload): Json<IncidentPayload>,
) -> Result<Json<Value>, ApiError> {
    let title = payload
        .title
        .as_deref()
        .ok_or_else(|| ApiError::bad_request("Incident title is required."))?;
    let monitor_ids = payload.monitor_ids.clone().unwrap_or_default();
    let incident = state
        .store
        .create_incident(
            title,
            payload.summary.as_deref().unwrap_or(""),
            payload.severity.as_deref().unwrap_or("minor"),
            payload.status.as_deref().unwrap_or("investigating"),
            &monitor_ids,
            false,
            payload.message.as_deref(),
        )
        .await?;
    let kind = if incident.status == "resolved" {
        "incident_resolved"
    } else {
        "incident_opened"
    };
    let event_title = if incident.status == "resolved" {
        format!("Incident resolved: {title}")
    } else {
        format!("Incident opened: {title}")
    };
    state
        .notifier
        .dispatch_for_monitors(
            NotificationEvent::global(
                kind,
                event_title,
                payload
                    .summary
                    .clone()
                    .filter(|summary| !summary.trim().is_empty())
                    .or(payload.message.clone())
                    .unwrap_or_else(|| {
                        if incident.status == "resolved" {
                            "This incident has been resolved.".to_string()
                        } else {
                            "A new incident has been opened.".to_string()
                        }
                    }),
            ),
            &monitor_ids,
        )
        .await;
    Ok(Json(json!(incident)))
}

pub async fn add_incident_update(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(payload): Json<IncidentUpdatePayload>,
) -> Result<Json<IncidentView>, ApiError> {
    let message = payload
        .message
        .as_deref()
        .map(str::trim)
        .filter(|message| !message.is_empty())
        .ok_or_else(|| ApiError::bad_request("An update message is required."))?;
    let existing = state
        .store
        .incident(id)
        .await?
        .ok_or_else(|| ApiError::not_found("Incident not found."))?;
    let status = payload.status.as_deref().unwrap_or(&existing.status);
    let incident = state
        .store
        .add_incident_update(id, status, message)
        .await?
        .ok_or_else(|| ApiError::not_found("Incident not found."))?;
    let monitor_ids: Vec<i64> = incident.monitors.iter().map(|monitor| monitor.id).collect();
    let kind = if incident.status == "resolved" {
        "incident_resolved"
    } else {
        "incident_update"
    };
    state
        .notifier
        .dispatch_for_monitors(
            NotificationEvent::global(
                kind,
                format!("Incident update: {}", incident.title),
                format!("{}\n\n{}", status, message),
            ),
            &monitor_ids,
        )
        .await;
    Ok(Json(incident))
}

pub async fn delete_incident(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    if !state.store.delete_incident(id).await? {
        return Err(ApiError::not_found("Incident not found."));
    }
    Ok(Json(json!({"ok": true})))
}

pub async fn list_maintenance(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    Ok(Json(json!({
        "maintenance": state.store.list_maintenance(None, 200, 0, "").await?,
        "monitors": state.store.list_monitors(true).await?,
    })))
}

pub async fn get_maintenance(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<MaintenanceView>, ApiError> {
    let item = state
        .store
        .maintenance(id)
        .await?
        .ok_or_else(|| ApiError::not_found("Maintenance window not found."))?;
    Ok(Json(item))
}

pub async fn create_maintenance(
    State(state): State<AppState>,
    Json(payload): Json<MaintenancePayload>,
) -> Result<Json<Value>, ApiError> {
    let title = payload
        .title
        .as_deref()
        .ok_or_else(|| ApiError::bad_request("Maintenance title is required."))?;
    let start = payload
        .start_at
        .as_deref()
        .ok_or_else(|| ApiError::bad_request("Start time is required."))?;
    let end = payload
        .end_at
        .as_deref()
        .ok_or_else(|| ApiError::bad_request("End time is required."))?;
    let item = state
        .store
        .create_maintenance(
            title,
            payload.summary.as_deref().unwrap_or(""),
            start,
            end,
            &payload.monitor_ids.unwrap_or_default(),
            payload.affects_all.unwrap_or(false),
            payload.hide_monitors.unwrap_or(false),
        )
        .await?;
    Ok(Json(json!(item)))
}

pub async fn update_maintenance(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(payload): Json<MaintenancePayload>,
) -> Result<Json<Value>, ApiError> {
    let item = state
        .store
        .update_maintenance(id, payload)
        .await?
        .ok_or_else(|| ApiError::not_found("Maintenance window not found."))?;
    Ok(Json(json!(item)))
}

pub async fn add_maintenance_update(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(payload): Json<IncidentUpdatePayload>,
) -> Result<Json<MaintenanceView>, ApiError> {
    let message = payload
        .message
        .as_deref()
        .map(str::trim)
        .filter(|message| !message.is_empty())
        .ok_or_else(|| ApiError::bad_request("An update message is required."))?;
    let status = payload.status.as_deref().unwrap_or("in_progress");
    let item = state
        .store
        .add_maintenance_update(id, status, message)
        .await?
        .ok_or_else(|| ApiError::not_found("Maintenance window not found."))?;
    let monitor_ids: Vec<i64> = if item.affects_all {
        state
            .store
            .list_monitors(false)
            .await?
            .into_iter()
            .map(|monitor| monitor.id)
            .collect()
    } else {
        item.monitors.iter().map(|monitor| monitor.id).collect()
    };
    state
        .notifier
        .dispatch_for_monitors(
            NotificationEvent::global(
                "maintenance_update",
                format!("Maintenance update: {}", item.title),
                message.to_string(),
            ),
            &monitor_ids,
        )
        .await;
    Ok(Json(item))
}

pub async fn delete_maintenance(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    if !state.store.delete_maintenance(id).await? {
        return Err(ApiError::not_found("Maintenance window not found."));
    }
    Ok(Json(json!({"ok": true})))
}

pub async fn list_notifications(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    Ok(Json(json!({
        "notifications": state.store.list_notifications(false).await?,
        "monitors": state.store.list_monitors(true).await?,
    })))
}

pub async fn create_notification(
    State(state): State<AppState>,
    Json(payload): Json<NotificationPayload>,
) -> Result<Json<Value>, ApiError> {
    let name = payload
        .name
        .as_deref()
        .ok_or_else(|| ApiError::bad_request("Notification name is required."))?;
    let notification_type = payload
        .notification_type
        .as_deref()
        .ok_or_else(|| ApiError::bad_request("Notification type is required."))?;
    let config = payload.config.unwrap_or_else(|| json!({}));
    let events = payload.events.unwrap_or_default();
    let include_subscribers = payload.include_subscribers.unwrap_or(false);
    let monitor_ids = payload.monitor_ids.unwrap_or_default();
    let global = payload.all_monitors.unwrap_or(monitor_ids.is_empty());
    if !global && monitor_ids.is_empty() {
        return Err(ApiError::bad_request(
            "Select at least one monitor, or enable All monitors.",
        ));
    }
    validate_notification(notification_type, &config, &events, include_subscribers)?;
    let item = state
        .store
        .create_notification(
            name,
            notification_type,
            config,
            &events,
            payload.active.unwrap_or(true),
            global,
            include_subscribers,
            &monitor_ids,
        )
        .await?;
    Ok(Json(json!(item)))
}

pub async fn update_notification(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(payload): Json<NotificationPayload>,
) -> Result<Json<Value>, ApiError> {
    if payload.notification_type.is_some()
        || payload.config.is_some()
        || payload.events.is_some()
        || payload.include_subscribers.is_some()
    {
        let existing = state
            .store
            .notification(id)
            .await?
            .ok_or_else(|| ApiError::not_found("Notification not found."))?;
        let notification_type = payload
            .notification_type
            .clone()
            .unwrap_or(existing.notification_type);
        let config = payload.config.clone().unwrap_or(existing.config);
        let events = payload.events.clone().unwrap_or(existing.events);
        let include_subscribers = payload
            .include_subscribers
            .unwrap_or(existing.include_subscribers);
        validate_notification(&notification_type, &config, &events, include_subscribers)?;
    }
    let item = state
        .store
        .update_notification(id, payload)
        .await?
        .ok_or_else(|| ApiError::not_found("Notification not found."))?;
    Ok(Json(json!(item)))
}

pub async fn delete_notification(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    if !state.store.delete_notification(id).await? {
        return Err(ApiError::not_found("Notification not found."));
    }
    Ok(Json(json!({"ok": true})))
}

pub async fn test_notification(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let notification = state
        .store
        .notification(id)
        .await?
        .ok_or_else(|| ApiError::not_found("Notification not found."))?;
    match state.notifier.send_test(&notification).await {
        Ok(message) => {
            state
                .store
                .log_notification(Some(id), "test", true, &message)
                .await;
            state.store.mark_notification_result(id, true, "").await;
            Ok(Json(json!({"ok": true, "message": message})))
        }
        Err(error) => {
            let message = crate::notifications::redact_error(&format!("{error:#}"));
            state
                .store
                .log_notification(Some(id), "test", false, &message)
                .await;
            state
                .store
                .mark_notification_result(id, false, &message)
                .await;
            Err(ApiError::bad_request(message))
        }
    }
}

pub async fn get_status_page(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    Ok(Json(json!({
        "status_page": state.store.status_page().await?,
        "groups": state.store.list_groups().await?,
    })))
}

pub async fn update_status_page(
    State(state): State<AppState>,
    Json(payload): Json<StatusPagePayload>,
) -> Result<Json<Value>, ApiError> {
    let page = state.store.update_status_page(payload).await?;
    Ok(Json(json!({"status_page": page})))
}

const MAX_BRAND_LOGO_BYTES: usize = 1024 * 1024;

pub async fn upload_brand_logo(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    if body.is_empty() {
        return Err(ApiError::bad_request("The logo image is empty."));
    }
    if body.len() > MAX_BRAND_LOGO_BYTES {
        return Err(ApiError::bad_request(
            "Logo images must be 1 MiB or smaller.",
        ));
    }
    let declared = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(|value| {
            value
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        })
        .unwrap_or_default();
    let Some(content_type) = sniff_image_type(&body) else {
        return Err(ApiError::bad_request(
            "Logo must be a PNG, JPEG, GIF, WebP or SVG image.",
        ));
    };
    if declared != content_type {
        return Err(ApiError::bad_request(
            "The image does not match its declared Content-Type.",
        ));
    }
    let body = if content_type == "image/svg+xml" {
        sanitize_svg(&body)?
    } else {
        body.to_vec()
    };
    if body.len() > MAX_BRAND_LOGO_BYTES {
        return Err(ApiError::bad_request(
            "Logo images must be 1 MiB or smaller.",
        ));
    }
    let previous = state.store.brand_logo().await?;
    let etag = hex::encode(Sha256::digest(&body));
    state
        .store
        .set_brand_logo(content_type, &body, &etag)
        .await?;
    let payload = StatusPagePayload {
        logo_url: Some("/brand/logo".to_string()),
        ..Default::default()
    };
    let page = match state.store.update_status_page(payload).await {
        Ok(page) => page,
        Err(error) => {
            restore_brand_logo(&state.store, previous).await;
            return Err(error.into());
        }
    };
    Ok(Json(json!({
        "status_page": page,
        "logo_url": "/brand/logo",
    })))
}

pub async fn delete_brand_logo(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let previous = state.store.brand_logo().await?;
    state.store.clear_brand_logo().await?;
    let payload = StatusPagePayload {
        logo_url: Some(String::new()),
        ..Default::default()
    };
    let page = match state.store.update_status_page(payload).await {
        Ok(page) => page,
        Err(error) => {
            restore_brand_logo(&state.store, previous).await;
            return Err(error.into());
        }
    };
    Ok(Json(json!({"status_page": page})))
}

async fn restore_brand_logo(store: &crate::store::Store, logo: Option<BrandLogo>) {
    if let Some(logo) = logo {
        let _ = store
            .set_brand_logo(&logo.content_type, &logo.bytes, &logo.etag)
            .await;
    } else {
        let _ = store.clear_brand_logo().await;
    }
}

fn looks_like_svg(bytes: &[u8]) -> bool {
    let prefix = String::from_utf8_lossy(&bytes[..bytes.len().min(16 * 1024)]);
    prefix
        .trim_start_matches('\u{feff}')
        .to_ascii_lowercase()
        .contains("<svg")
}

fn sanitize_svg(bytes: &[u8]) -> Result<Vec<u8>, ApiError> {
    let mut filter = svg_hush::Filter::new();
    filter.set_content_type_header("image/svg+xml");
    filter.set_data_url_filter(svg_hush::data_url_filter::allow_standard_images);
    let mut output = Vec::with_capacity(bytes.len());
    filter
        .filter(bytes, &mut output)
        .map_err(|_| ApiError::bad_request("That SVG could not be parsed."))?;
    if output.is_empty() {
        return Err(ApiError::bad_request("That SVG could not be parsed."));
    }
    Ok(output)
}

fn sniff_image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if looks_like_svg(bytes) {
        Some("image/svg+xml")
    } else {
        None
    }
}

pub async fn list_announcements(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    Ok(Json(json!({
        "announcements": state.store.list_announcements(true).await?,
    })))
}

pub async fn create_announcement(
    State(state): State<AppState>,
    Json(payload): Json<AnnouncementPayload>,
) -> Result<Json<Announcement>, ApiError> {
    Ok(Json(state.store.create_announcement(payload).await?))
}

pub async fn update_announcement(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(payload): Json<AnnouncementPayload>,
) -> Result<Json<Announcement>, ApiError> {
    state
        .store
        .update_announcement(id, payload)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::not_found("Announcement not found."))
}

pub async fn delete_announcement(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    if !state.store.delete_announcement(id).await? {
        return Err(ApiError::not_found("Announcement not found."));
    }
    Ok(Json(json!({"ok": true})))
}

pub async fn get_settings(
    State(state): State<AppState>,
    Extension(session): Extension<SessionInfo>,
) -> Result<Json<Value>, ApiError> {
    let user = state
        .store
        .get_user(session.user_id)
        .await?
        .ok_or_else(|| ApiError::unauthorized("User no longer exists."))?;
    Ok(Json(json!({
        "app_settings": state.store.app_settings().await?,
        "user": {"id": user.id, "username": user.username},
        "subscribers": state.store.list_subscribers().await?,
        "stats": state.store.dashboard_stats().await?,
    })))
}

pub async fn update_settings(
    State(state): State<AppState>,
    Json(payload): Json<AppSettingsPayload>,
) -> Result<Json<Value>, ApiError> {
    let settings = state.store.update_app_settings(payload).await?;
    Ok(Json(json!({"app_settings": settings})))
}

pub async fn update_account(
    State(state): State<AppState>,
    Extension(session): Extension<SessionInfo>,
    headers: HeaderMap,
    Json(payload): Json<AccountPayload>,
) -> Result<Json<Value>, ApiError> {
    let user = state
        .store
        .get_user(session.user_id)
        .await?
        .ok_or_else(|| ApiError::unauthorized("User no longer exists."))?;
    let mut new_username: Option<String> = None;
    if let Some(username) = payload.username.as_deref() {
        if username.trim() != user.username {
            validate_username(username).map_err(ApiError::bad_request)?;
            if state
                .store
                .get_user_by_username(username)
                .await?
                .is_some_and(|existing| existing.id != user.id)
            {
                return Err(ApiError::bad_request("That username is already taken."));
            }
            new_username = Some(username.trim().to_string());
        }
    }
    let mut new_hash: Option<String> = None;
    if let Some(new_password) = payload.new_password.as_deref() {
        if !new_password.is_empty() {
            let current = payload.current_password.as_deref().unwrap_or("");
            let hash = user.password_hash.clone();
            let current = current.to_string();
            let valid = tokio::task::spawn_blocking(move || verify_password(&current, &hash))
                .await
                .unwrap_or(false);
            if !valid {
                return Err(ApiError::bad_request("Current password is incorrect."));
            }
            if payload.new_password_confirm.as_deref() != Some(new_password) {
                return Err(ApiError::bad_request("New passwords do not match."));
            }
            password_policy(new_password).map_err(ApiError::bad_request)?;
            let new_password = new_password.to_string();
            new_hash = Some(
                tokio::task::spawn_blocking(move || hash_password(&new_password))
                    .await
                    .map_err(|error| {
                        ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
                    })?
                    .map_err(ApiError::bad_request)?,
            );
        }
    }
    state
        .store
        .update_user(user.id, new_username.as_deref(), new_hash.as_deref())
        .await?;
    if new_hash.is_some() {
        if let Some(raw) = cookie_value(&headers, SESSION_COOKIE) {
            state
                .store
                .delete_user_sessions_except(user.id, &raw)
                .await?;
        }
    }
    Ok(Json(json!({
        "user": {"id": user.id, "username": user.username}
    })))
}

pub async fn list_subscribers(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    Ok(Json(json!({
        "subscribers": state.store.list_subscribers().await?,
    })))
}

pub async fn delete_subscriber(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    if !state.store.delete_subscriber(id).await? {
        return Err(ApiError::not_found("Subscriber not found."));
    }
    Ok(Json(json!({"ok": true})))
}

pub async fn export_data(State(state): State<AppState>) -> Result<Response, ApiError> {
    let filename = format!(
        "pulse-backup-{}.db",
        chrono::Utc::now().format("%Y%m%d-%H%M%S")
    );
    let temp_path = state.config.data_dir.join(format!(
        ".pulse-backup-{}.db",
        crate::security::random_token(8)
    ));
    let _ = tokio::fs::remove_file(&temp_path).await;
    sqlx::query("VACUUM INTO ?")
        .bind(temp_path.to_string_lossy().to_string())
        .execute(&state.store.pool)
        .await?;
    let body = tokio::fs::read(&temp_path).await?;
    let _ = tokio::fs::remove_file(&temp_path).await;
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/vnd.sqlite3")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{filename}\""),
        )
        .header(header::CACHE_CONTROL, "no-store")
        .body(axum::body::Body::from(body))
        .map_err(|error| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))
}

pub async fn monitor_json(
    state: &AppState,
    base_url: &str,
    monitor: &Monitor,
) -> anyhow::Result<Value> {
    let notification_ids = state.store.monitor_notification_ids(monitor.id).await?;
    Ok(monitor_json_with_ids(base_url, monitor, &notification_ids))
}

pub fn monitor_json_with_ids(base_url: &str, monitor: &Monitor, notification_ids: &[i64]) -> Value {
    let mut value = serde_json::to_value(monitor).unwrap_or_else(|_| json!({}));
    if let Some(object) = value.as_object_mut() {
        object.insert("notification_ids".to_string(), json!(notification_ids));
        if monitor.monitor_type == "push" {
            if let Some(token) = &monitor.push_token {
                object.insert(
                    "push_url".to_string(),
                    json!(format!(
                        "{}/api/push/{}",
                        base_url.trim_end_matches('/'),
                        token
                    )),
                );
            }
        }
    }
    value
}

fn check_json(check: &Check, monitor_name: &str) -> Value {
    json!({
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

fn validate_notification(
    notification_type: &str,
    config: &Value,
    events: &[String],
    include_subscribers: bool,
) -> Result<(), ApiError> {
    if !NOTIFICATION_TYPES.contains(&notification_type) {
        return Err(ApiError::bad_request("Unknown notification type."));
    }
    let string = |key: &str| {
        config
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
    };
    let need = |key: &str| {
        string(key)
            .map(|_| ())
            .ok_or_else(|| ApiError::bad_request(format!("Missing '{key}'.")))
    };
    match notification_type {
        "webhook" | "discord" | "slack" => {
            let url =
                string("url").ok_or_else(|| ApiError::bad_request("A webhook URL is required."))?;
            if !(url.starts_with("https://") || url.starts_with("http://")) {
                return Err(ApiError::bad_request(
                    "Webhook URL must start with http:// or https://.",
                ));
            }
        }
        "telegram" => {
            need("bot_token")?;
            need("chat_id")?;
        }
        "ntfy" => {
            need("topic")?;
            if let Some(url) = string("url") {
                if !(url.starts_with("https://") || url.starts_with("http://")) {
                    return Err(ApiError::bad_request(
                        "ntfy server must start with http:// or https://.",
                    ));
                }
            }
        }
        "smtp" => {
            need("host")?;
            need("from")?;
            if !include_subscribers {
                need("to")?;
            }
            if let Some(port) = config.get("port").and_then(Value::as_i64) {
                if !(1..=65535).contains(&port) {
                    return Err(ApiError::bad_request("SMTP port is invalid."));
                }
            }
        }
        _ => {}
    }
    for event in events {
        if !NOTIFICATION_EVENTS.contains(&event.as_str()) {
            return Err(ApiError::bad_request(format!(
                "Unknown notification event: {event}"
            )));
        }
    }
    if events.is_empty() && !include_subscribers {
        return Err(ApiError::bad_request("Select at least one event to send."));
    }
    Ok(())
}
