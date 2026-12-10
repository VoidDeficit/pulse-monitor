use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use chrono::{Duration, Utc};
use std::net::SocketAddr;

use crate::models::SessionInfo;
use crate::security::{SESSION_COOKIE, SESSION_DAYS, random_token};
use crate::store::Store;
use crate::util::iso;

use super::{ApiError, AppState};

pub fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    let cookie = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in cookie.split(';') {
        let part = part.trim();
        if let Some((key, value)) = part.split_once('=') {
            if key == name {
                return Some(value.to_string());
            }
        }
    }
    None
}

pub async fn current_session(
    store: &Store,
    headers: &HeaderMap,
) -> anyhow::Result<Option<SessionInfo>> {
    let Some(raw) = cookie_value(headers, SESSION_COOKIE) else {
        return Ok(None);
    };
    store.get_session(&raw).await
}

pub struct IssuedSession {
    pub raw_token: String,
    pub csrf_token: String,
    pub cookie: String,
}

pub async fn issue_session(
    state: &AppState,
    headers: &HeaderMap,
    user_id: i64,
) -> anyhow::Result<IssuedSession> {
    let raw_token = random_token(32);
    let csrf_token = random_token(24);
    let expires = Utc::now() + Duration::days(SESSION_DAYS);
    state
        .store
        .create_session(user_id, &raw_token, &csrf_token, &iso(&expires))
        .await?;
    Ok(IssuedSession {
        cookie: session_cookie(state, headers, &raw_token),
        raw_token,
        csrf_token,
    })
}

pub fn session_cookie(state: &AppState, headers: &HeaderMap, raw_token: &str) -> String {
    let secure = state.config.secure_cookies
        || (state.config.trust_proxy
            && headers
                .get("x-forwarded-proto")
                .and_then(|value| value.to_str().ok())
                .is_some_and(|value| value.eq_ignore_ascii_case("https")));
    format!(
        "{SESSION_COOKIE}={raw_token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}{}",
        SESSION_DAYS * 86_400,
        if secure { "; Secure" } else { "" }
    )
}

pub fn clear_cookie(state: &AppState, headers: &HeaderMap) -> String {
    let secure = state.config.secure_cookies
        || (state.config.trust_proxy
            && headers
                .get("x-forwarded-proto")
                .and_then(|value| value.to_str().ok())
                .is_some_and(|value| value.eq_ignore_ascii_case("https")));
    format!(
        "{SESSION_COOKIE}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{}",
        if secure { "; Secure" } else { "" }
    )
}

pub fn append_cookie(response: &mut Response, cookie: &str) {
    if let Ok(value) = HeaderValue::from_str(cookie) {
        response.headers_mut().append(header::SET_COOKIE, value);
    }
}

pub async fn admin_guard(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let session = current_session(&state.store, request.headers())
        .await
        .map_err(ApiError::from)?
        .ok_or_else(|| ApiError::unauthorized("Sign in to continue."))?;
    if matches!(
        *request.method(),
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    ) {
        let csrf = request
            .headers()
            .get("x-csrf-token")
            .and_then(|value| value.to_str().ok())
            .unwrap_or("");
        if csrf.is_empty() || csrf != session.csrf_token {
            return Err(ApiError::forbidden("Invalid CSRF token."));
        }
    }
    let is_mutation = matches!(
        *request.method(),
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    );
    request.extensions_mut().insert(session);
    let mut response = next.run(request).await;
    if is_mutation {
        *state.snapshot_cache.lock().await = None;
    }
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

pub fn client_key(peer: SocketAddr, headers: &HeaderMap, trust_proxy: bool) -> String {
    if !trust_proxy {
        return peer.ip().to_string();
    }
    if let Some(value) = headers
        .get("x-forwarded-for")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return value.to_string();
    }
    headers
        .get("x-real-ip")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string)
        .unwrap_or_else(|| "local".to_string())
}

pub fn validate_username(username: &str) -> Result<(), String> {
    let username = username.trim();
    if username.len() < 3 || username.len() > 32 {
        return Err("Username must be 3–32 characters.".to_string());
    }
    if !username
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
    {
        return Err(
            "Username can only contain letters, numbers, dots, dashes and underscores.".to_string(),
        );
    }
    Ok(())
}

pub async fn redirect_with_cookie(location: &str, cookie: &str) -> Response {
    let mut response = axum::response::Redirect::to(location).into_response();
    append_cookie(&mut response, cookie);
    response
}

pub fn unauthorized_redirect(next: &str) -> Response {
    axum::response::Redirect::to(&format!("/login?next={}", urlencoding(next))).into_response()
}

fn urlencoding(value: &str) -> String {
    value
        .chars()
        .map(|ch| match ch {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' | '.' | '~' | '/' => ch.to_string(),
            _ => format!("%{:02X}", ch as u32),
        })
        .collect()
}

pub fn not_found_html() -> Response {
    StatusCode::NOT_FOUND.into_response()
}
