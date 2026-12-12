use std::sync::Arc;
use std::time::Instant;

use axum::body::Body;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use tower_http::compression::CompressionLayer;
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;
use tracing::error;

use crate::config::Config;
use crate::notifications::Notifier;
use crate::scheduler::Scheduler;
use crate::security::RateLimiter;
use crate::security::random_token;
use crate::store::Store;
use crate::util::now_iso;

pub mod api_admin;
pub mod api_public;
pub mod assets;
pub mod auth;
pub mod pages;
pub mod render;

#[derive(Clone)]
pub struct AppState {
    pub store: Store,
    pub notifier: Notifier,
    pub scheduler: Option<Scheduler>,
    pub config: Config,
    pub templates: Arc<minijinja::Environment<'static>>,
    pub login_limiter: Arc<RateLimiter>,
    pub login_ip_limiter: Arc<RateLimiter>,
    pub subscribe_limiter: Arc<RateLimiter>,
    pub setup_lock: Arc<tokio::sync::Mutex<()>>,
    pub dummy_password_hash: Arc<String>,
    pub snapshot_cache: Arc<tokio::sync::Mutex<Option<(Instant, crate::models::StatusSnapshot)>>>,
    pub started_at: DateTime<Utc>,
    pub started_instant: Instant,
}

impl AppState {
    pub fn new(
        store: Store,
        notifier: Notifier,
        scheduler: Option<Scheduler>,
        config: Config,
    ) -> Self {
        Self {
            store,
            notifier,
            scheduler,
            config,
            templates: Arc::new(render::environment()),
            login_limiter: Arc::new(RateLimiter::new(8, std::time::Duration::from_secs(300))),
            login_ip_limiter: Arc::new(RateLimiter::new(30, std::time::Duration::from_secs(300))),
            subscribe_limiter: Arc::new(RateLimiter::new(12, std::time::Duration::from_secs(600))),
            setup_lock: Arc::new(tokio::sync::Mutex::new(())),
            dummy_password_hash: Arc::new(
                crate::security::hash_password("pulse-timing-placeholder")
                    .unwrap_or_else(|_| "invalid".to_string()),
            ),
            snapshot_cache: Arc::new(tokio::sync::Mutex::new(None)),
            started_at: Utc::now(),
            started_instant: Instant::now(),
        }
    }

    pub async fn snapshot(&self) -> anyhow::Result<crate::models::StatusSnapshot> {
        let mut cache = self.snapshot_cache.lock().await;
        if let Some((created, snapshot)) = cache.as_ref() {
            if created.elapsed() < std::time::Duration::from_secs(5) {
                return Ok(snapshot.clone());
            }
        }
        let snapshot = crate::status::build_snapshot(&self.store).await?;
        *cache = Some((Instant::now(), snapshot.clone()));
        Ok(snapshot)
    }
}

#[derive(Clone, Debug)]
pub struct Nonce(pub String);

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub message: String,
}

impl ApiError {
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }

    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, message)
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, message)
    }

    pub fn too_many(message: impl Into<String>) -> Self {
        Self::new(StatusCode::TOO_MANY_REQUESTS, message)
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(error: anyhow::Error) -> Self {
        if let Some(validation) = error.downcast_ref::<crate::errors::ValidationError>() {
            return Self::bad_request(validation.0.clone());
        }
        if let Some(missing) = error.downcast_ref::<crate::errors::NotFoundError>() {
            return Self::not_found(missing.0.clone());
        }
        let text = error.to_string();
        if text.contains("FOREIGN KEY constraint failed") {
            return Self::bad_request("A referenced record does not exist.");
        }
        if text.contains("UNIQUE constraint failed") {
            return Self::bad_request("That value is already in use.");
        }
        error!(error = %error, "request failed");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Something went wrong on the server.",
        )
    }
}

impl From<minijinja::Error> for ApiError {
    fn from(error: minijinja::Error) -> Self {
        error!(error = %error, "template error");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not render the page.",
        )
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(error: sqlx::Error) -> Self {
        anyhow::Error::new(error).into()
    }
}

impl From<std::io::Error> for ApiError {
    fn from(error: std::io::Error) -> Self {
        anyhow::Error::new(error).into()
    }
}

impl From<serde_json::Error> for ApiError {
    fn from(error: serde_json::Error) -> Self {
        error!(error = %error, "json error");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not encode a response.",
        )
    }
}

impl From<axum::http::Error> for ApiError {
    fn from(error: axum::http::Error) -> Self {
        error!(error = %error, "http error");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not build a response.",
        )
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "error": self.message }))).into_response()
    }
}

pub fn router(state: AppState) -> Router {
    let admin_api = Router::new()
        .route("/overview", get(api_admin::overview))
        .route("/me", get(api_admin::me))
        .route("/logout", post(api_admin::logout))
        .route(
            "/monitors",
            get(api_admin::list_monitors).post(api_admin::create_monitor),
        )
        .route("/gamedig-games", get(api_admin::gamedig_games))
        .route(
            "/monitors/{id}",
            get(api_admin::get_monitor)
                .put(api_admin::update_monitor)
                .delete(api_admin::delete_monitor),
        )
        .route("/monitors/{id}/detail", get(api_admin::monitor_detail))
        .route(
            "/monitors/{id}/checks",
            get(api_admin::monitor_checks).delete(api_admin::clear_monitor_checks),
        )
        .route(
            "/monitors/{id}/events",
            axum::routing::delete(api_admin::clear_monitor_events),
        )
        .route("/monitors/{id}/check", post(api_admin::check_monitor))
        .route("/monitors/{id}/pause", post(api_admin::pause_monitor))
        .route("/monitors/{id}/resume", post(api_admin::resume_monitor))
        .route("/groups", post(api_admin::create_group))
        .route(
            "/groups/{id}",
            put(api_admin::update_group).delete(api_admin::delete_group),
        )
        .route(
            "/incidents",
            get(api_admin::list_incidents).post(api_admin::create_incident),
        )
        .route(
            "/incidents/{id}",
            get(api_admin::get_incident).delete(api_admin::delete_incident),
        )
        .route(
            "/incidents/{id}/updates",
            post(api_admin::add_incident_update),
        )
        .route(
            "/maintenance",
            get(api_admin::list_maintenance).post(api_admin::create_maintenance),
        )
        .route(
            "/maintenance/{id}",
            get(api_admin::get_maintenance)
                .put(api_admin::update_maintenance)
                .delete(api_admin::delete_maintenance),
        )
        .route(
            "/maintenance/{id}/updates",
            post(api_admin::add_maintenance_update),
        )
        .route(
            "/notifications",
            get(api_admin::list_notifications).post(api_admin::create_notification),
        )
        .route(
            "/notifications/{id}",
            put(api_admin::update_notification).delete(api_admin::delete_notification),
        )
        .route(
            "/notifications/{id}/test",
            post(api_admin::test_notification),
        )
        .route(
            "/announcements",
            get(api_admin::list_announcements).post(api_admin::create_announcement),
        )
        .route(
            "/announcements/{id}",
            put(api_admin::update_announcement).delete(api_admin::delete_announcement),
        )
        .route(
            "/status-page",
            get(api_admin::get_status_page).put(api_admin::update_status_page),
        )
        .route(
            "/status-page/logo",
            post(api_admin::upload_brand_logo).delete(api_admin::delete_brand_logo),
        )
        .route(
            "/settings",
            get(api_admin::get_settings).put(api_admin::update_settings),
        )
        .route("/account", put(api_admin::update_account))
        .route("/subscribers", get(api_admin::list_subscribers))
        .route(
            "/subscribers/{id}",
            axum::routing::delete(api_admin::delete_subscriber),
        )
        .route("/export", get(api_admin::export_data))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::admin_guard,
        ));

    Router::new()
        .route("/", get(pages::status_page))
        .route("/history", get(pages::history_page))
        .route("/announcements", get(pages::announcements_page))
        .route("/maintenance", get(pages::maintenance_page))
        .route("/monitor/{id}", get(pages::monitor_redirect))
        .route("/login", get(pages::login_page).post(pages::login_submit))
        .route("/setup", get(pages::setup_page).post(pages::setup_submit))
        .route("/admin", get(pages::admin_page))
        .route("/unsubscribe", get(api_public::unsubscribe_page))
        .route("/api/status", get(api_public::status))
        .route("/api/monitors/{id}", get(api_public::monitor_detail))
        .route("/api/incidents/{id}", get(api_public::incident_detail))
        .route("/api/maintenance/{id}", get(api_public::maintenance_detail))
        .route("/api/history", get(api_public::history))
        .route("/api/subscribe", post(api_public::subscribe))
        .route("/brand/logo", get(api_public::brand_logo))
        .route(
            "/api/push/{token}",
            get(api_public::push).post(api_public::push),
        )
        .route("/badge.svg", get(api_public::overall_badge))
        .route("/badge/group/{id}", get(api_public::group_badge))
        .route("/badge/{id}", get(api_public::monitor_badge))
        .route("/feed.xml", get(api_public::feed_xml))
        .route("/feed.json", get(api_public::feed_json))
        .route("/healthz", get(healthz))
        .route("/manifest.webmanifest", get(manifest))
        .route("/robots.txt", get(robots))
        .route("/static/{file}", get(static_asset))
        .nest("/api/admin", admin_api)
        .fallback(fallback)
        .with_state(state.clone())
        .layer(middleware::from_fn_with_state(state.clone(), origin_guard))
        .layer(middleware::from_fn(api_response_guard))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            security_headers,
        ))
        .layer(CompressionLayer::new())
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            std::time::Duration::from_secs(30),
        ))
        .layer(TraceLayer::new_for_http())
}

async fn healthz(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "version": env!("CARGO_PKG_VERSION"),
        "uptime_seconds": state.started_instant.elapsed().as_secs(),
        "time": now_iso(),
    }))
}

async fn manifest(State(state): State<AppState>) -> Response {
    let page = state.store.status_page().await.unwrap_or_default();
    let payload = json!({
        "name": page.title,
        "short_name": page.title,
        "description": page.description,
        "start_url": "/",
        "display": "standalone",
        "background_color": "#fafafa",
        "theme_color": page.accent,
        "icons": [{
            "src": "/static/favicon.svg",
            "sizes": "any",
            "type": "image/svg+xml",
            "purpose": "any maskable"
        }]
    });
    Response::builder()
        .status(StatusCode::OK)
        .header(
            header::CONTENT_TYPE,
            "application/manifest+json; charset=utf-8",
        )
        .header(header::CACHE_CONTROL, "public, max-age=300")
        .body(Body::from(payload.to_string()))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn robots() -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(Body::from(
            "User-agent: *\nAllow: /\nDisallow: /admin\nDisallow: /api/admin\nDisallow: /login\nDisallow: /setup\n",
        ))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn static_asset(Path(file): Path<String>) -> Response {
    let (body, content_type) = match file.as_str() {
        "theme.css" => (assets::THEME_CSS, "text/css; charset=utf-8"),
        "public.css" => (assets::PUBLIC_CSS, "text/css; charset=utf-8"),
        "admin.css" => (assets::ADMIN_CSS, "text/css; charset=utf-8"),
        "public.js" => (assets::PUBLIC_JS, "text/javascript; charset=utf-8"),
        "admin.js" => (assets::ADMIN_JS, "text/javascript; charset=utf-8"),
        "favicon.svg" => (assets::FAVICON_SVG, "image/svg+xml"),
        "logo.svg" => (assets::LOGO_SVG, "image/svg+xml"),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, "public, max-age=3600")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .body(Body::from(body))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn security_headers(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    let nonce = random_token(18);
    request.extensions_mut().insert(Nonce(nonce.clone()));
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    let csp = format!(
        "default-src 'self'; base-uri 'self'; object-src 'none'; \
         script-src 'self' 'nonce-{nonce}'; style-src 'self' 'unsafe-inline'; \
         img-src 'self' data: https:; font-src 'self'; connect-src 'self'; \
         media-src 'self'; frame-ancestors 'none'; form-action 'self'"
    );
    if let Ok(value) = HeaderValue::from_str(&csp) {
        headers.insert(header::CONTENT_SECURITY_POLICY, value);
    }
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("strict-origin-when-cross-origin"),
    );
    headers.insert(
        header::HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static("geolocation=(), microphone=(), camera=()"),
    );
    if state.config.secure_cookies {
        headers.insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000; includeSubDomains"),
        );
    }
    response
}

async fn origin_guard(State(state): State<AppState>, request: Request, next: Next) -> Response {
    if matches!(
        *request.method(),
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    ) {
        if let Some(origin) = request
            .headers()
            .get(header::ORIGIN)
            .and_then(|value| value.to_str().ok())
        {
            let host = request
                .headers()
                .get(header::HOST)
                .and_then(|value| value.to_str().ok())
                .unwrap_or("");
            let forwarded = if state.config.trust_proxy {
                request
                    .headers()
                    .get("x-forwarded-host")
                    .and_then(|value| value.to_str().ok())
                    .unwrap_or("")
            } else {
                ""
            };
            let origin_host = origin
                .split("://")
                .nth(1)
                .unwrap_or(origin)
                .split('/')
                .next()
                .unwrap_or("");
            if !host.is_empty() && origin_host != host && origin_host != forwarded {
                return (StatusCode::FORBIDDEN, "Cross-origin request blocked.").into_response();
            }
        }
    }
    next.run(request).await
}

async fn fallback(
    State(state): State<AppState>,
    Extension(nonce): Extension<Nonce>,
    headers: HeaderMap,
) -> Response {
    let wants_html = headers
        .get(header::ACCEPT)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.contains("text/html"));
    if wants_html {
        pages::render_error(
            &state,
            StatusCode::NOT_FOUND,
            "Page not found",
            "The page you are looking for does not exist.",
            &nonce.0,
        )
        .await
    } else {
        ApiError::not_found("Not found").into_response()
    }
}

pub fn no_store(response: &mut Response) {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
}

pub fn html_response(body: Html<String>) -> Response {
    let mut response = body.into_response();
    no_store(&mut response);
    response
}

async fn api_response_guard(request: Request, next: Next) -> Response {
    let path = request.uri().path().to_string();
    let mut response = next.run(request).await;
    if path.starts_with("/api/")
        || path == "/unsubscribe"
        || path.starts_with("/monitor/")
        || path == "/"
        || path == "/history"
        || path == "/maintenance"
    {
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    if path.starts_with("/api/")
        && matches!(
            response.status(),
            StatusCode::BAD_REQUEST
                | StatusCode::UNSUPPORTED_MEDIA_TYPE
                | StatusCode::UNPROCESSABLE_ENTITY
        )
    {
        let is_json = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("application/json"));
        if !is_json {
            let status = response.status();
            let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
                .await
                .unwrap_or_default();
            let message = String::from_utf8_lossy(&body).trim().to_string();
            response = (
                status,
                Json(json!({
                    "error": if message.is_empty() { "Request rejected.".to_string() } else { message }
                })),
            )
                .into_response();
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        }
    }
    response
}
