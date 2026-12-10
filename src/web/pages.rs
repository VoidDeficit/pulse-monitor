use axum::Json;
use axum::extract::{Extension, Form, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use chrono::Datelike;
use serde::Deserialize;
use serde_json::json;
use tracing::error;

use crate::models::{LoginForm, SetupForm, StatusPagePayload};
use crate::security::{password_policy, safe_next, verify_password};
use crate::status;
use crate::util::{html_escape, now_iso, safe_json_for_html};

use super::auth::{
    client_key, current_session, issue_session, redirect_with_cookie, validate_username,
};
use super::{ApiError, AppState, Nonce, html_response};

#[derive(Debug, Deserialize)]
pub struct HistoryQuery {
    pub kind: Option<String>,
    pub q: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct NextQuery {
    pub next: Option<String>,
}

pub async fn status_page(
    State(state): State<AppState>,
    Extension(nonce): Extension<Nonce>,
    headers: HeaderMap,
) -> Result<Html<String>, ApiError> {
    let snapshot = status::build_snapshot(&state.store).await?;
    let config = state.store.status_page().await?;
    let recent = state.store.recent_history(5).await?;
    let base = public_base(&state, &headers).await;
    let context = json!({
        "page_title": format!("{} · Status", config.title),
        "page_description": config.description,
        "canonical": format!("{base}/"),
        "nonce": nonce.0,
        "asset_version": env!("CARGO_PKG_VERSION"),
        "accent": config.accent,
        "theme_color": "#fafafa",
        "body_class": "public",
        "page_key": "status",
        "status_page": config,
        "snapshot": snapshot,
        "recent_history": recent,
        "active_nav": "status",
        "current_year": chrono::Utc::now().year(),
        "csrf": "",
        "canonical_base": base,
    });
    let template = state
        .templates
        .get_template("status.html")
        .map_err(ApiError::from)?;
    let body = template.render(context).map_err(ApiError::from)?;
    Ok(Html(body))
}

pub async fn history_page(
    State(state): State<AppState>,
    Extension(nonce): Extension<Nonce>,
    Query(query): Query<HistoryQuery>,
    headers: HeaderMap,
) -> Result<Html<String>, ApiError> {
    render_history(
        state,
        nonce,
        headers,
        query.kind.as_deref().unwrap_or("all"),
        query.q.as_deref().unwrap_or(""),
        false,
    )
    .await
}

pub async fn maintenance_page(
    State(state): State<AppState>,
    Extension(nonce): Extension<Nonce>,
    Query(query): Query<HistoryQuery>,
    headers: HeaderMap,
) -> Result<Html<String>, ApiError> {
    render_history(
        state,
        nonce,
        headers,
        "maintenance",
        query.q.as_deref().unwrap_or(""),
        true,
    )
    .await
}

async fn render_history(
    state: AppState,
    nonce: Nonce,
    headers: HeaderMap,
    requested_kind: &str,
    search: &str,
    maintenance_page: bool,
) -> Result<Html<String>, ApiError> {
    let kind = match requested_kind {
        "incident" | "maintenance" => requested_kind,
        _ => "all",
    };
    let kind = if maintenance_page {
        "maintenance"
    } else {
        kind
    };
    let items = state.store.history(kind, search, 120, 0).await?;
    let groups = status::group_history(&items);
    let incident_count = state.store.count_incidents(None).await?;
    let maintenance_count = state.store.count_maintenance().await?;
    let config = state.store.status_page().await?;
    let base = public_base(&state, &headers).await;
    let (page_title, nav, heading) = if maintenance_page {
        (
            format!("Maintenance history · {}", config.title),
            "maintenance",
            "Maintenance history",
        )
    } else {
        (
            format!("History · {}", config.title),
            "history",
            "Incident history",
        )
    };
    let context = json!({
        "page_title": page_title,
        "page_description": format!("Incident and maintenance history for {}.", config.title),
        "canonical": format!("{base}/history"),
        "nonce": nonce.0,
        "asset_version": env!("CARGO_PKG_VERSION"),
        "accent": config.accent,
        "theme_color": "#fafafa",
        "body_class": "public",
        "page_key": "history",
        "status_page": config,
        "history_groups": groups,
        "history_counts": {
            "all": incident_count + maintenance_count,
            "incident": incident_count,
            "maintenance": maintenance_count,
        },
        "kind": kind,
        "search": search,
        "active_nav": nav,
        "heading": heading,
        "current_year": chrono::Utc::now().year(),
        "csrf": "",
        "canonical_base": base,
    });
    let template = state
        .templates
        .get_template("history.html")
        .map_err(ApiError::from)?;
    let body = template.render(context).map_err(ApiError::from)?;
    Ok(Html(body))
}

pub async fn login_page(
    State(state): State<AppState>,
    Extension(nonce): Extension<Nonce>,
    Query(query): Query<NextQuery>,
    headers: HeaderMap,
) -> Response {
    if !state.store.is_setup_complete().await.unwrap_or(false) {
        return Redirect::to("/setup").into_response();
    }
    if current_session(&state.store, &headers)
        .await
        .ok()
        .flatten()
        .is_some()
    {
        return Redirect::to(&safe_next(query.next.as_deref())).into_response();
    }
    match render_login(
        &state,
        &nonce,
        query.next.as_deref().unwrap_or(""),
        "",
        "",
        StatusCode::OK,
    )
    .await
    {
        Ok(response) => response,
        Err(error) => error.into_response(),
    }
}

pub async fn login_submit(
    State(state): State<AppState>,
    Extension(nonce): Extension<Nonce>,
    headers: HeaderMap,
    Form(form): Form<LoginForm>,
) -> Response {
    let key = format!(
        "login:{}:{}",
        client_key(&headers, state.config.trust_proxy),
        form.username.to_ascii_lowercase()
    );
    let limit = state.login_limiter.check(&key);
    if !limit.allowed {
        return match render_login(
            &state,
            &nonce,
            form.next.as_deref().unwrap_or(""),
            "Too many attempts. Try again later.",
            &form.username,
            StatusCode::TOO_MANY_REQUESTS,
        )
        .await
        {
            Ok(response) => response,
            Err(error) => error.into_response(),
        };
    }
    let user = match state.store.get_user_by_username(&form.username).await {
        Ok(user) => user,
        Err(error) => {
            error!(error = %error, "login lookup failed");
            return render_login(
                &state,
                &nonce,
                "",
                "Could not sign in right now.",
                &form.username,
                StatusCode::INTERNAL_SERVER_ERROR,
            )
            .await
            .unwrap_or_else(|error| error.into_response());
        }
    };
    let Some(user) = user else {
        return render_login(
            &state,
            &nonce,
            form.next.as_deref().unwrap_or(""),
            "Invalid username or password.",
            &form.username,
            StatusCode::UNAUTHORIZED,
        )
        .await
        .unwrap_or_else(|error| error.into_response());
    };
    let hash = user.password_hash.clone();
    let password = form.password.clone();
    let valid = tokio::task::spawn_blocking(move || verify_password(&password, &hash))
        .await
        .unwrap_or(false);
    if !valid {
        return render_login(
            &state,
            &nonce,
            form.next.as_deref().unwrap_or(""),
            "Invalid username or password.",
            &form.username,
            StatusCode::UNAUTHORIZED,
        )
        .await
        .unwrap_or_else(|error| error.into_response());
    }
    state.login_limiter.reset(&key);
    match issue_session(&state, &headers, user.id).await {
        Ok(session) => {
            redirect_with_cookie(&safe_next(form.next.as_deref()), &session.cookie).await
        }
        Err(error) => {
            error!(error = %error, "could not create session");
            render_login(
                &state,
                &nonce,
                "",
                "Could not create a session.",
                &form.username,
                StatusCode::INTERNAL_SERVER_ERROR,
            )
            .await
            .unwrap_or_else(|error| error.into_response())
        }
    }
}

async fn render_login(
    state: &AppState,
    nonce: &Nonce,
    next: &str,
    error: &str,
    username: &str,
    status: StatusCode,
) -> Result<Response, ApiError> {
    let config = state.store.status_page().await?;
    let context = json!({
        "page_title": format!("Sign in · {}", config.title),
        "page_description": "Sign in to the Pulse monitoring console.",
        "nonce": nonce.0,
        "asset_version": env!("CARGO_PKG_VERSION"),
        "accent": config.accent,
        "theme_color": "#fafafa",
        "body_class": "auth",
        "page_key": "login",
        "status_page": config,
        "setup": false,
        "error": error,
        "username": username,
        "next": next,
        "site_title": "",
        "current_year": chrono::Utc::now().year(),
        "csrf": "",
        "canonical": "",
    });
    let template = state
        .templates
        .get_template("login.html")
        .map_err(ApiError::from)?;
    let body = template.render(context).map_err(ApiError::from)?;
    let mut response = (status, Html(body)).into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    Ok(response)
}

pub async fn setup_page(
    State(state): State<AppState>,
    Extension(nonce): Extension<Nonce>,
) -> Response {
    if state.store.is_setup_complete().await.unwrap_or(false) {
        return Redirect::to("/login").into_response();
    }
    match render_setup(&state, &nonce, "", "", "", StatusCode::OK).await {
        Ok(response) => response,
        Err(error) => error.into_response(),
    }
}

pub async fn setup_submit(
    State(state): State<AppState>,
    Extension(nonce): Extension<Nonce>,
    headers: HeaderMap,
    Form(form): Form<SetupForm>,
) -> Response {
    if state.store.is_setup_complete().await.unwrap_or(false) {
        return Redirect::to("/login").into_response();
    }
    let mut error = String::new();
    if form.site_title.trim().is_empty() || form.site_title.chars().count() > 60 {
        error = "Status page name must be 1–60 characters.".to_string();
    } else if let Err(message) = validate_username(&form.username) {
        error = message;
    } else if let Err(message) = password_policy(&form.password) {
        error = message;
    } else if form.password != form.password_confirm {
        error = "Passwords do not match.".to_string();
    }
    if !error.is_empty() {
        return render_setup(
            &state,
            &nonce,
            &form.site_title,
            &form.username,
            &error,
            StatusCode::BAD_REQUEST,
        )
        .await
        .unwrap_or_else(|error| error.into_response());
    }
    let password = form.password.clone();
    let hash = tokio::task::spawn_blocking(move || crate::security::hash_password(&password))
        .await
        .ok()
        .and_then(Result::ok);
    let Some(hash) = hash else {
        return render_setup(
            &state,
            &nonce,
            &form.site_title,
            &form.username,
            "Could not create the account.",
            StatusCode::INTERNAL_SERVER_ERROR,
        )
        .await
        .unwrap_or_else(|error| error.into_response());
    };
    let user = match state.store.create_user(&form.username, &hash).await {
        Ok(user) => user,
        Err(error) => {
            error!(error = %error, "could not create first user");
            return render_setup(
                &state,
                &nonce,
                &form.site_title,
                &form.username,
                "Could not create the account. The username may already exist.",
                StatusCode::BAD_REQUEST,
            )
            .await
            .unwrap_or_else(|error| error.into_response());
        }
    };
    let _ = state
        .store
        .update_status_page(StatusPagePayload {
            title: Some(form.site_title.trim().to_string()),
            description: Some("Live service status, uptime and incident history.".to_string()),
            logo_url: None,
            accent: None,
            theme: None,
            show_hero: None,
            show_uptime_bars: None,
            show_response_time: None,
            show_history: None,
            show_subscribe: None,
            show_powered_by: None,
            footer_text: None,
            footer_links: None,
        })
        .await;
    let _ = state.store.ensure_default_group().await;
    match issue_session(&state, &headers, user.id).await {
        Ok(session) => redirect_with_cookie("/admin", &session.cookie).await,
        Err(error) => {
            error!(error = %error, "could not create setup session");
            Redirect::to("/login").into_response()
        }
    }
}

async fn render_setup(
    state: &AppState,
    nonce: &Nonce,
    site_title: &str,
    username: &str,
    error: &str,
    status: StatusCode,
) -> Result<Response, ApiError> {
    let config = state.store.status_page().await?;
    let context = json!({
        "page_title": format!("Set up · {}", config.title),
        "page_description": "Set up the Pulse monitoring console.",
        "nonce": nonce.0,
        "asset_version": env!("CARGO_PKG_VERSION"),
        "accent": config.accent,
        "theme_color": "#fafafa",
        "body_class": "auth",
        "page_key": "setup",
        "status_page": config,
        "setup": true,
        "error": error,
        "username": username,
        "next": "",
        "site_title": site_title,
        "current_year": chrono::Utc::now().year(),
        "csrf": "",
        "canonical": "",
    });
    let template = state
        .templates
        .get_template("login.html")
        .map_err(ApiError::from)?;
    let body = template.render(context).map_err(ApiError::from)?;
    let mut response = (status, Html(body)).into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    Ok(response)
}

pub async fn admin_page(
    State(state): State<AppState>,
    Extension(nonce): Extension<Nonce>,
    headers: HeaderMap,
) -> Response {
    let session = match current_session(&state.store, &headers).await {
        Ok(Some(session)) => session,
        Ok(None) => return Redirect::to("/login?next=/admin").into_response(),
        Err(error) => {
            error!(error = %error, "admin session lookup failed");
            return Redirect::to("/login?next=/admin").into_response();
        }
    };
    match build_admin_page(&state, &nonce, &headers, &session).await {
        Ok(html) => html_response(Html(html)),
        Err(error) => {
            error_response(
                &state,
                &nonce,
                StatusCode::INTERNAL_SERVER_ERROR,
                "Admin error",
                &format!("{error:#}"),
            )
            .await
        }
    }
}

async fn build_admin_page(
    state: &AppState,
    nonce: &Nonce,
    headers: &HeaderMap,
    session: &crate::models::SessionInfo,
) -> anyhow::Result<String> {
    let config = state.store.status_page().await?;
    let app_settings = state.store.app_settings().await?;
    let groups = state.store.list_groups().await?;
    let monitors = state.store.list_monitors(true).await?;
    let notifications = state.store.list_notifications(false).await?;
    let stats = state.store.dashboard_stats().await?;
    let base = public_base(state, headers).await;
    let mut monitor_values = Vec::new();
    for monitor in &monitors {
        monitor_values.push(super::api_admin::monitor_json(state, &base, monitor).await?);
    }
    let bootstrap = json!({
        "user": {"id": session.user_id, "username": session.username},
        "csrf": session.csrf_token,
        "status_page": config,
        "app_settings": app_settings,
        "groups": groups,
        "monitors": monitor_values,
        "notifications": notifications,
        "stats": stats,
        "version": env!("CARGO_PKG_VERSION"),
        "data_dir": state.config.data_dir.display().to_string(),
    });
    let context = json!({
        "page_title": format!("Admin · {}", config.title),
        "page_description": "Pulse monitoring console.",
        "nonce": nonce.0,
        "asset_version": env!("CARGO_PKG_VERSION"),
        "accent": config.accent,
        "theme_color": "#fafafa",
        "body_class": "admin-app",
        "page_key": "admin",
        "status_page": config,
        "user": {"id": session.user_id, "username": session.username},
        "csrf": session.csrf_token,
        "bootstrap_json": safe_json_for_html(&bootstrap),
        "current_year": chrono::Utc::now().year(),
        "canonical": "",
    });
    let template = state
        .templates
        .get_template("admin.html")
        .map_err(|error| anyhow::anyhow!(error))?;
    Ok(template.render(context)?)
}

pub async fn render_error(
    state: &AppState,
    status: StatusCode,
    title: &str,
    message: &str,
    nonce: &str,
) -> Response {
    let config = state.store.status_page().await.unwrap_or_default();
    let context = json!({
        "page_title": format!("{title} · {}", config.title),
        "page_description": message,
        "nonce": nonce,
        "asset_version": env!("CARGO_PKG_VERSION"),
        "accent": config.accent,
        "theme_color": "#fafafa",
        "body_class": "public",
        "page_key": "error",
        "status_page": config,
        "current_year": chrono::Utc::now().year(),
        "code": status.as_u16(),
        "title": title,
        "message": message,
        "csrf": "",
        "canonical": "",
    });
    match state
        .templates
        .get_template("error.html")
        .and_then(|template| template.render(context))
    {
        Ok(body) => {
            let mut response = (status, Html(body)).into_response();
            response.headers_mut().insert(
                header::CACHE_CONTROL,
                header::HeaderValue::from_static("no-store"),
            );
            response
        }
        Err(error) => {
            error!(error = %error, "could not render error page");
            (status, format!("{title}: {message}")).into_response()
        }
    }
}

async fn error_response(
    state: &AppState,
    nonce: &Nonce,
    status: StatusCode,
    title: &str,
    message: &str,
) -> Response {
    render_error(state, status, title, message, &nonce.0).await
}

pub async fn public_base(state: &AppState, headers: &HeaderMap) -> String {
    if let Ok(settings) = state.store.app_settings().await {
        if !settings.base_url.is_empty() {
            return settings.base_url.trim_end_matches('/').to_string();
        }
    }
    if !state.config.base_url.is_empty() {
        return state.config.base_url.trim_end_matches('/').to_string();
    }
    let host = if state.config.trust_proxy {
        headers
            .get("x-forwarded-host")
            .and_then(|value| value.to_str().ok())
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    } else {
        None
    }
    .or_else(|| {
        headers
            .get(header::HOST)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string)
    })
    .unwrap_or_else(|| "localhost".to_string());
    let scheme = headers
        .get("x-forwarded-proto")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| matches!(*value, "http" | "https"))
        .map(str::to_string)
        .unwrap_or_else(|| {
            if state.config.secure_cookies {
                "https".to_string()
            } else {
                "http".to_string()
            }
        });
    format!("{scheme}://{host}")
}

pub fn json_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error": message}))).into_response()
}

pub fn escape(value: &str) -> String {
    html_escape(value)
}

pub fn _unused_now() -> String {
    now_iso()
}
