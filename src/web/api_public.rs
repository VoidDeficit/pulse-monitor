use axum::Json;
use axum::body::Body;
use axum::extract::{ConnectInfo, Extension, Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use chrono::{Datelike, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use std::net::SocketAddr;

use crate::models::HistoryItem;
use crate::status;
use crate::util::{html_escape, now_iso, parse_iso, status_label, xml_escape};

use super::auth::client_key;
use super::pages::public_base;
use super::{ApiError, AppState, Nonce, no_store};

#[derive(Debug, Deserialize)]
pub struct HistoryQuery {
    pub kind: Option<String>,
    pub q: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct TokenQuery {
    pub token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SubscribePayload {
    pub email: String,
    #[serde(default)]
    pub website: String,
}

pub async fn status(State(state): State<AppState>) -> Result<Response, ApiError> {
    let mut snapshot = state.snapshot().await?;
    for group in &mut snapshot.groups {
        group.history.clear();
        for monitor in &mut group.monitors {
            monitor.history.clear();
        }
    }
    let mut response = Json(snapshot).into_response();
    no_store(&mut response);
    Ok(response)
}

pub async fn brand_logo(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let Some(logo) = state.store.brand_logo().await? else {
        return Err(ApiError::not_found("No logo has been uploaded."));
    };
    let etag = format!("\"{}\"", logo.etag);
    let cache_control = "public, max-age=0, must-revalidate";
    let not_modified = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| if_none_match(value, &logo.etag));
    if not_modified {
        return Ok(Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header(header::ETAG, etag)
            .header(header::CACHE_CONTROL, cache_control)
            .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
            .body(Body::empty())?);
    }
    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, logo.content_type)
        .header(header::CONTENT_LENGTH, logo.bytes.len().to_string())
        .header(header::ETAG, etag)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CACHE_CONTROL, cache_control)
        .body(Body::from(logo.bytes))?)
}

fn if_none_match(value: &str, etag: &str) -> bool {
    let quoted = format!("\"{etag}\"");
    value.split(',').map(str::trim).any(|candidate| {
        candidate == "*"
            || candidate == etag
            || candidate == quoted
            || candidate
                .strip_prefix("W/")
                .is_some_and(|weak| weak == etag || weak == quoted)
    })
}

pub async fn monitor_detail(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Response, ApiError> {
    let detail = status::build_monitor_detail(&state.store, id)
        .await?
        .ok_or_else(|| ApiError::not_found("Monitor not found."))?;
    let mut response = Json(detail).into_response();
    no_store(&mut response);
    Ok(response)
}

pub async fn incident_detail(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<crate::models::IncidentView>, ApiError> {
    let incident = state
        .store
        .incident(id)
        .await?
        .ok_or_else(|| ApiError::not_found("Incident not found."))?;
    Ok(Json(incident))
}

pub async fn maintenance_detail(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<crate::models::MaintenanceView>, ApiError> {
    let item = state
        .store
        .maintenance(id)
        .await?
        .ok_or_else(|| ApiError::not_found("Maintenance window not found."))?;
    Ok(Json(item))
}

pub async fn history(
    State(state): State<AppState>,
    Query(query): Query<HistoryQuery>,
) -> Result<Json<Value>, ApiError> {
    let kind = match query.kind.as_deref().unwrap_or("all") {
        "incident" | "maintenance" => query.kind.as_deref().unwrap_or("all"),
        _ => "all",
    };
    let items = state
        .store
        .history(
            kind,
            query.q.as_deref().unwrap_or(""),
            query.limit.unwrap_or(50).clamp(1, 200),
            0,
        )
        .await?;
    Ok(Json(json!({ "items": items })))
}

pub async fn subscribe(
    State(state): State<AppState>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(payload): Json<SubscribePayload>,
) -> Result<Json<Value>, ApiError> {
    if !state.store.status_page().await?.show_subscribe {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "Status subscriptions are disabled.",
        ));
    }
    if !payload.website.trim().is_empty() {
        return Ok(Json(json!({"ok": true})));
    }
    let key = format!(
        "subscribe:{}",
        client_key(peer, &headers, state.config.trust_proxy)
    );
    let limit = state.subscribe_limiter.check(&key);
    if !limit.allowed {
        return Err(ApiError::too_many(format!(
            "Too many attempts. Try again in {} seconds.",
            limit.retry_after
        )));
    }
    let email = payload.email.trim().to_ascii_lowercase();
    if email.len() > 254
        || email.chars().any(char::is_control)
        || !email_address::EmailAddress::is_valid(&email)
    {
        return Err(ApiError::bad_request("Enter a valid email address."));
    }
    state.store.add_subscriber(&email).await?;
    Ok(Json(json!({
        "ok": true,
        "message": "You're subscribed to status updates."
    })))
}

pub async fn unsubscribe_page(
    State(state): State<AppState>,
    Extension(nonce): Extension<Nonce>,
    method: Method,
    Query(query): Query<TokenQuery>,
) -> Result<Response, ApiError> {
    if method == Method::HEAD {
        return Ok(StatusCode::METHOD_NOT_ALLOWED.into_response());
    }
    let success = match query.token.as_deref() {
        Some(token) if !token.is_empty() => state.store.unsubscribe(token).await?,
        _ => false,
    };
    let config = state.store.status_page().await?;
    let context = json!({
        "page_title": if success { format!("Unsubscribed · {}", config.title) } else { format!("Link not found · {}", config.title) },
        "page_description": "Manage your status page subscription.",
        "nonce": nonce.0,
        "asset_version": crate::web::assets::version(),
        "accent": config.accent,
        "accent_fg": crate::util::contrast_fg(&config.accent),
        "theme_color": "#fafafa",
        "body_class": "public",
        "page_key": "unsubscribe",
        "status_page": config,
        "success": success,
        "current_year": chrono::Utc::now().year(),
        "csrf": "",
        "canonical": "",
    });
    let body = state
        .templates
        .get_template("unsubscribe.html")
        .map_err(ApiError::from)?
        .render(context)
        .map_err(ApiError::from)?;
    let mut response = Html(body).into_response();
    crate::web::no_store(&mut response);
    Ok(response)
}

pub async fn push(
    State(state): State<AppState>,
    Path(token): Path<String>,
    method: Method,
) -> Response {
    if method == Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let monitor = match state.store.monitor_by_push_token(&token).await {
        Ok(Some(monitor)) => monitor,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    if !monitor.active {
        return StatusCode::CONFLICT.into_response();
    }
    let Some(scheduler) = &state.scheduler else {
        return (StatusCode::SERVICE_UNAVAILABLE, "Scheduler is disabled.").into_response();
    };
    match scheduler.handle_push(&token).await {
        Ok((_monitor, _recovered)) => (StatusCode::OK, "OK").into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

pub async fn overall_badge(State(state): State<AppState>) -> Response {
    let snapshot = match state.snapshot().await {
        Ok(snapshot) => snapshot,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    badge_response(&snapshot.overall, None)
}

pub async fn monitor_badge(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    let id = id.trim_end_matches(".svg").parse::<i64>().ok();
    let Some(id) = id else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let monitor = match state.store.monitor(id).await {
        Ok(Some(monitor)) => monitor,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    if !monitor.active {
        return StatusCode::NOT_FOUND.into_response();
    }
    let status = match state.store.is_monitor_in_maintenance(id).await {
        Ok(true) => "maintenance".to_string(),
        Ok(false) if monitor.monitor_type == "manual" => monitor.manual_status.clone(),
        Ok(false) => monitor.last_status.clone(),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    badge_response(&status, Some(&monitor.name))
}

pub async fn group_badge(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    let id = id.trim_end_matches(".svg");
    let snapshot = match state.snapshot().await {
        Ok(snapshot) => snapshot,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let group = snapshot.groups.iter().find(|group| {
        if id == "other" {
            group.id.is_none()
        } else {
            group.id == id.parse::<i64>().ok()
        }
    });
    let Some(group) = group else {
        return StatusCode::NOT_FOUND.into_response();
    };
    badge_response(&group.status, Some(&group.name))
}

fn badge_response(status: &str, monitor_name: Option<&str>) -> Response {
    let status = status.to_string();
    let label = match status.as_str() {
        "operational" => "Operational".to_string(),
        "down" => monitor_name.map_or("Outage".to_string(), |_| "Down".to_string()),
        "degraded" => "Degraded".to_string(),
        "maintenance" => "Maintenance".to_string(),
        other => status_label(other).to_string(),
    };
    let colour = match status.as_str() {
        "up" | "operational" => "#22c55e",
        "down" => "#ef4444",
        "degraded" => "#f59e0b",
        "maintenance" => "#3b82f6",
        _ => "#a3a3a3",
    };
    let right_width = 72 + label.chars().count() as i64 * 7;
    let width = 122 + right_width;
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="28" role="img" aria-label="Pulse: {label}">
<rect width="{width}" height="28" rx="5" fill="#18181b"/>
<rect x="0" y="0" width="118" height="28" rx="5" fill="#27272a"/>
<rect x="112" y="0" width="12" height="28" fill="#27272a"/>
<text x="59" y="18" fill="#fafafa" font-family="Verdana,DejaVu Sans,sans-serif" font-size="11" font-weight="700" text-anchor="middle">PULSE</text>
<rect x="118" y="0" width="{right_width}" height="28" fill="{colour}"/>
<text x="{label_x}" y="18" fill="#ffffff" font-family="Verdana,DejaVu Sans,sans-serif" font-size="10.5" font-weight="700" text-anchor="middle">{label}</text>
</svg>"##,
        width = width,
        right_width = right_width,
        label = html_escape(&label),
        label_x = 118 + right_width / 2,
        colour = colour,
    );
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "image/svg+xml; charset=utf-8")
        .header(header::CACHE_CONTROL, "public, max-age=60")
        .body(axum::body::Body::from(svg))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

pub async fn feed_json(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let base = public_base(&state, &headers).await;
    let config = state.store.status_page().await?;
    let items = state.store.history("all", "", 40, 0).await?;
    let entries: Vec<Value> = items
        .iter()
        .map(|item| feed_entry_json(item, &base))
        .collect();
    Ok(Json(json!({
        "version": "https://jsonfeed.org/version/1.1",
        "title": format!("{} · Status", config.title),
        "home_page_url": format!("{base}/"),
        "feed_url": format!("{base}/feed.json"),
        "description": config.description,
        "items": entries,
    })))
}

pub async fn feed_xml(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let base = public_base(&state, &headers).await;
    let config = state.store.status_page().await?;
    let items = state.store.history("all", "", 40, 0).await?;
    let mut xml = String::new();
    xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str("<rss version=\"2.0\"><channel>");
    xml.push_str(&format!(
        "<title>{}</title><link>{}/</link><description>{}</description><language>en</language><lastBuildDate>{}</lastBuildDate>",
        xml_escape(&format!("{} · Status", config.title)),
        xml_escape(&base),
        xml_escape(&config.description),
        Utc::now().to_rfc2822()
    ));
    for item in &items {
        let (title, summary, date, guid, link) = feed_fields(item, &base);
        let pub_date = parse_iso(&date)
            .map(|value| value.to_rfc2822())
            .unwrap_or_else(|| Utc::now().to_rfc2822());
        xml.push_str(&format!(
            "<item><title>{}</title><link>{}</link><guid isPermaLink=\"false\">{}</guid><pubDate>{}</pubDate><description>{}</description></item>",
            xml_escape(&title),
            xml_escape(&link),
            xml_escape(&guid),
            pub_date,
            xml_escape(&summary)
        ));
    }
    xml.push_str("</channel></rss>");
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/rss+xml; charset=utf-8")
        .header(header::CACHE_CONTROL, "public, max-age=60")
        .body(axum::body::Body::from(xml))
        .map_err(ApiError::from)
}

fn feed_entry_json(item: &HistoryItem, base: &str) -> Value {
    let (title, summary, date, id, url) = feed_fields(item, base);
    json!({
        "id": id,
        "title": title,
        "content_text": summary,
        "date_published": date,
        "url": url,
    })
}

fn feed_fields(item: &HistoryItem, base: &str) -> (String, String, String, String, String) {
    if let Some(incident) = &item.incident {
        (
            incident.title.clone(),
            incident
                .summary
                .clone()
                .unwrap_or_else(|| format!("Incident {}", incident.status)),
            incident.started_at.clone(),
            format!("incident-{}", incident.id),
            format!("{base}/history"),
        )
    } else if let Some(maintenance) = &item.maintenance {
        (
            maintenance.title.clone(),
            maintenance
                .summary
                .clone()
                .unwrap_or_else(|| "Scheduled maintenance".to_string()),
            maintenance.start_at.clone(),
            format!("maintenance-{}", maintenance.id),
            format!("{base}/history"),
        )
    } else {
        (
            "Status update".to_string(),
            String::new(),
            now_iso(),
            "status".to_string(),
            format!("{base}/"),
        )
    }
}
