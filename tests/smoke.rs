use std::net::SocketAddr;
use std::path::PathBuf;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use base64::Engine;
use http_body_util::BodyExt;
use pulse_monitor::config::Config;
use pulse_monitor::models::{MonitorPayload, StatusPagePayload};
use pulse_monitor::notifications::Notifier;
use pulse_monitor::store::Store;
use pulse_monitor::web::{AppState, router};
use tower::ServiceExt;

fn config(data_dir: PathBuf) -> Config {
    Config {
        host: "127.0.0.1".to_string(),
        port: 0,
        data_dir: data_dir.clone(),
        database_url: format!("sqlite://{}?mode=rwc", data_dir.join("pulse.db").display()),
        secure_cookies: false,
        trust_proxy: false,
        scheduler_enabled: false,
        workers: 2,
        log_filter: "warn".to_string(),
        base_url: String::new(),
        setup_token: "test-token".to_string(),
    }
}

#[tokio::test]
async fn public_and_admin_flow() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path().to_path_buf());
    let restart_config = config.clone();
    let pool = pulse_monitor::db::connect(&config).await.unwrap();
    let store = Store::new(pool);
    store.ensure_default_group().await.unwrap();

    let notifier = Notifier::start(store.clone(), config.base_url.clone());
    let state = AppState::new(store.clone(), notifier, None, config);
    let snapshot_cache = state.snapshot_cache.clone();
    let app = router(state);

    let response = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(html.contains("Pulse"));
    assert!(html.contains("No monitors yet"));
    assert!(html.contains("id=\"badge-dialog\""));
    assert!(html.contains("id=\"day-dialog\""));
    assert!(!html.contains("href=\"/admin\""));

    let form = "setup_token=test-token&site_title=Test+Status&username=admin&password=correct-horse-battery&password_confirm=correct-horse-battery";
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/setup")
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .extension(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 40000))))
                .body(Body::from(form))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/announcements")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(html.contains("Announcements"));
    assert!(html.contains("No announcements yet"));
    assert!(html.contains("href=\"/announcements\""));

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/admin")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(html.contains("pulse-admin-data"));
    let csrf = html
        .split("name=\"csrf-token\" content=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_string();

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/admin/announcements")
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &csrf)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"title":"Service update","body":"We are rolling out a network update.","published":true,"pinned":true}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let announcement: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let announcement_id = announcement["id"].as_i64().unwrap();
    assert_eq!(announcement["published"], true);
    assert_eq!(announcement["pinned"], true);

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/announcements")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(html.contains("Service update"));
    assert!(html.contains("We are rolling out a network update."));
    assert!(html.contains("Pinned"));

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(format!("/api/admin/announcements/{announcement_id}"))
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &csrf)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"title":"Updated service update"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let updated: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(updated["title"], "Updated service update");

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/admin/announcements")
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &csrf)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"title":"Hidden draft","body":"Not public yet.","published":false}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let draft: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let draft_id = draft["id"].as_i64().unwrap();

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/announcements")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(html.contains("Updated service update"));
    assert!(!html.contains("Hidden draft"));

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/admin/announcements/{announcement_id}"))
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &csrf)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/admin/announcements/{draft_id}"))
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &csrf)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/announcements")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(!html.contains("Updated service update"));
    assert!(!html.contains("Hidden draft"));

    let payload = serde_json::to_string(&MonitorPayload {
        name: Some("Test monitor".to_string()),
        description: Some("Integration test".to_string()),
        monitor_type: Some("manual".to_string()),
        group_id: Some(1),
        url: None,
        hostname: None,
        port: None,
        method: None,
        accepted_status_codes: None,
        keyword: None,
        keyword_type: None,
        keyword_case_sensitive: None,
        dns_record_type: None,
        dns_resolver: None,
        game_key: None,
        udp_payload: None,
        udp_expect_response: None,
        headers_json: None,
        body: None,
        ignore_tls: None,
        follow_redirects: None,
        interval_seconds: Some(60),
        timeout_seconds: None,
        retries: None,
        retry_interval_seconds: None,
        slow_threshold_ms: None,
        ssl_warning_days: None,
        active: Some(true),
        sort_order: None,
        push_grace_seconds: None,
        manual_status: Some("up".to_string()),
        notification_ids: None,
    })
    .unwrap();
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/admin/monitors")
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &csrf)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(payload))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let created: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let monitor_id = created["id"].as_i64().unwrap();

    let response = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(html.contains("class=\"monitor-row js-monitor\" role=\"button\""));
    assert!(html.contains("class=\"badge-trigger\""));
    assert!(html.contains(&format!("data-badge-monitor=\"{monitor_id}\"")));
    assert!(html.contains("title=\"Embed badges for Test monitor\""));
    assert!(html.contains("aria-label=\"Embed badges for Test monitor\""));
    assert!(html.contains("class=\"group-availability\""));
    assert!(html.contains("class=\"bars group-bars\""));
    assert!(html.contains("data-badge-group=\"1\""));
    assert!(html.contains("data-group-uptime=\"1\""));
    assert!(html.contains("data-history-controls"));
    assert!(html.contains("data-history-timeframe"));
    assert!(html.contains("data-history-monitor"));
    assert!(html.contains("class=\"history-timezone\""));
    assert!(html.contains("Times in UTC"));
    assert!(html.contains("data-up-count="));
    assert!(html.contains("data-down-count="));
    assert!(html.contains("data-monitor-name=\"Test monitor\""));
    assert!(!html.contains("data-response"));
    assert!(!html.contains("data-day-response"));

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/badge/group/1.svg")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers().get(header::CONTENT_TYPE).unwrap(),
        "image/svg+xml; charset=utf-8"
    );

    let now = chrono::Utc::now();
    let start = (now - chrono::Duration::minutes(5))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
    let end = (now + chrono::Duration::hours(1))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();

    let visible_body = serde_json::json!({
        "title": "Visible maintenance",
        "summary": "Monitors should stay visible.",
        "start_at": start,
        "end_at": end,
        "affects_all": false,
        "hide_monitors": false,
        "monitor_ids": [monitor_id],
    });
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/admin/maintenance")
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &csrf)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(visible_body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let visible_maintenance: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(visible_maintenance["hide_monitors"], false);
    let visible_id = visible_maintenance["id"].as_i64().unwrap();

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let snapshot: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(snapshot["counts"]["total"], 1);
    assert_eq!(snapshot["groups"][0]["monitors"][0]["name"], "Test monitor");

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/admin/maintenance/{visible_id}"))
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &csrf)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let hidden_body = serde_json::json!({
        "title": "Hidden maintenance",
        "summary": "Monitors should disappear while this window is active.",
        "start_at": start,
        "end_at": end,
        "affects_all": false,
        "hide_monitors": true,
        "monitor_ids": [monitor_id],
    });
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/admin/maintenance")
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &csrf)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(hidden_body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let hidden_maintenance: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(hidden_maintenance["hide_monitors"], true);
    let hidden_id = hidden_maintenance["id"].as_i64().unwrap();

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/admin/maintenance/{hidden_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let admin_maintenance: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(admin_maintenance["hide_monitors"], true);

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let snapshot: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(snapshot["counts"]["total"], 0);
    assert!(snapshot["groups"].as_array().unwrap().is_empty());
    assert_eq!(snapshot["maintenances"].as_array().unwrap().len(), 1);
    assert_eq!(snapshot["maintenances"][0]["title"], "Hidden maintenance");

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/monitors/{monitor_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/admin/monitors/{monitor_id}/detail"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let response = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(html.contains("alert-banner maintenance"));
    assert!(html.contains("Hidden maintenance"));
    assert!(!html.contains("js-monitor"));

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/admin/maintenance/{hidden_id}"))
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &csrf)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let snapshot: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(snapshot["counts"]["total"], 1);
    assert_eq!(snapshot["groups"][0]["monitors"][0]["name"], "Test monitor");

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/admin/monitors/{monitor_id}/detail"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let detail: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(detail["monitor"]["name"], "Test monitor");
    assert_eq!(detail["monitor"]["type"], "manual");
    assert_eq!(detail["history"].as_array().unwrap().len(), 90);
    assert!(detail["uptime"]["24h"].is_null());
    assert!(detail["series"].as_array().unwrap().is_empty());
    assert!(detail["checks"].as_array().unwrap().is_empty());
    assert!(detail["incidents"].as_array().unwrap().is_empty());

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/admin/monitors/999999/detail")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/admin/monitors/999999/checks")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let snapshot: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(snapshot["overall"], "operational");
    assert_eq!(snapshot["groups"][0]["monitors"][0]["name"], "Test monitor");

    let page = store.status_page().await.unwrap();
    assert_eq!(page.title, "Test Status");
    let updated = store
        .update_status_page(StatusPagePayload {
            title: Some("Updated status".to_string()),
            description: None,
            logo_url: None,
            accent: Some("#22c55e".to_string()),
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
        .await
        .unwrap();
    assert_eq!(updated.title, "Updated status");
    assert_eq!(updated.accent, "#22c55e");

    let (subscriber, existed) = store.add_subscriber("person@example.com").await.unwrap();
    assert!(!existed);
    assert!(subscriber.active);
    let (_, existed) = store.add_subscriber("person@example.com").await.unwrap();
    assert!(existed);
    assert!(store.unsubscribe(&subscriber.token).await.unwrap());
    assert_eq!(store.active_subscriber_emails().await.unwrap().len(), 0);

    let png = base64::engine::general_purpose::STANDARD
        .decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=")
        .unwrap();
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/admin/status-page/logo")
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &csrf)
                .header(header::CONTENT_TYPE, "image/png")
                .body(Body::from(png.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let uploaded: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(uploaded["logo_url"], "/brand/logo");
    assert_eq!(uploaded["status_page"]["logo_url"], "/brand/logo");
    let page = store.status_page().await.unwrap();
    assert_eq!(page.logo_url, "/brand/logo");
    let stored = store.brand_logo().await.unwrap().unwrap();
    assert_eq!(stored.content_type, "image/png");
    assert_eq!(stored.bytes, png);
    let restarted = Store::new(pulse_monitor::db::connect(&restart_config).await.unwrap());
    assert_eq!(restarted.brand_logo().await.unwrap().unwrap().bytes, png);

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/brand/logo")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers().get(header::CONTENT_TYPE).unwrap(),
        "image/png"
    );
    assert_eq!(
        response
            .headers()
            .get(header::CONTENT_LENGTH)
            .unwrap()
            .to_str()
            .unwrap(),
        png.len().to_string()
    );
    let etag = response
        .headers()
        .get(header::ETAG)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert_eq!(etag, format!("\"{}\"", stored.etag));
    let body = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(body.as_ref(), png.as_slice());

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/brand/logo")
                .header(header::IF_NONE_MATCH, &etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(
        response
            .headers()
            .get(header::ETAG)
            .unwrap()
            .to_str()
            .unwrap(),
        etag
    );

    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" onload="alert(1)"><script>alert(1)</script><rect width="10" height="10" fill="#10b981"/></svg>"##;
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/admin/status-page/logo")
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &csrf)
                .header(header::CONTENT_TYPE, "image/svg+xml")
                .body(Body::from(svg.as_slice()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let stored_svg = store.brand_logo().await.unwrap().unwrap();
    assert_eq!(stored_svg.content_type, "image/svg+xml");
    let sanitized = String::from_utf8(stored_svg.bytes.clone()).unwrap();
    assert!(sanitized.contains("<svg"));
    assert!(sanitized.contains("<rect"));
    assert!(!sanitized.to_ascii_lowercase().contains("script"));
    assert!(!sanitized.to_ascii_lowercase().contains("onload"));

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/brand/logo")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers().get(header::CONTENT_TYPE).unwrap(),
        "image/svg+xml"
    );
    let body = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(body.as_ref(), stored_svg.bytes.as_slice());

    let mut oversized = png.clone();
    oversized.resize(1024 * 1024 + 1, 0);
    for (declared, payload) in [
        ("image/png", b"<html>not an image</html>".to_vec()),
        ("image/jpeg", png.clone()),
        ("image/png", Vec::new()),
        ("image/png", oversized),
        ("image/svg+xml", b"<html>not an image</html>".to_vec()),
        ("image/png", svg.to_vec()),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/admin/status-page/logo")
                    .header(header::COOKIE, &cookie)
                    .header("x-csrf-token", &csrf)
                    .header(header::CONTENT_TYPE, declared)
                    .body(Body::from(payload))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/api/admin/status-page/logo")
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &csrf)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let deleted: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(deleted["status_page"]["logo_url"], "");
    assert!(store.brand_logo().await.unwrap().is_none());
    assert_eq!(store.status_page().await.unwrap().logo_url, "");

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/brand/logo")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/admin/status-page")
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &csrf)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"logo_url":"https://example.com/logo.png"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let page = store.status_page().await.unwrap();
    assert_eq!(page.logo_url, "https://example.com/logo.png");
    let response = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(html.contains("https:&#x2f;&#x2f;example.com&#x2f;logo.png"));

    for index in 0..105 {
        let checked_at = (chrono::Utc::now() - chrono::Duration::seconds(105 - index))
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string();
        store
            .save_check(
                monitor_id,
                "up",
                Some(12.5),
                Some(200),
                "HTTP 200",
                Some(&checked_at),
                false,
            )
            .await
            .unwrap();
    }
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/admin/monitors/{monitor_id}/detail"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let detail: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(detail["checks"].as_array().unwrap().len(), 15);
    assert_eq!(detail["checks_page"]["page"], 1);
    assert_eq!(detail["checks_page"]["page_size"], 15);
    assert_eq!(detail["checks_page"]["total"], 105);
    assert_eq!(detail["checks_page"]["page_count"], 7);
    assert_eq!(detail["has_more_checks"], true);

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/monitors/{monitor_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let public_detail: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(public_detail["monitor"]["response_ms"].is_null());
    assert!(
        public_detail["recent_checks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|check| check["response_ms"].is_null())
    );
    let public_history = public_detail["monitor"]["history"].as_array().unwrap();
    assert_eq!(public_history.len(), 90);
    assert!(
        public_history
            .iter()
            .all(|bar| bar["avg_response_ms"].is_null())
    );
    assert!(
        public_history
            .iter()
            .any(|bar| bar["up_count"].as_i64().unwrap_or(0) > 0)
    );

    *snapshot_cache.lock().await = None;
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let snapshot: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let public_group = &snapshot["groups"][0];
    assert!(public_group["uptime_90d"].is_number());
    assert!(public_group["history"].as_array().unwrap().is_empty());
    let public_monitor = &public_group["monitors"][0];
    assert!(public_monitor["response_ms"].is_null());
    assert!(
        public_monitor["history"]
            .as_array()
            .unwrap()
            .iter()
            .all(|bar| bar["avg_response_ms"].is_null())
    );

    let response = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(!html.contains("data-response"));
    assert!(!html.contains("data-day-response"));
    assert!(!html.contains("Response time"));
    assert!(html.contains("data-up-count="));

    let first = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/admin/monitors/{monitor_id}/checks?page=1&page_size=15"
                ))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(first.status(), StatusCode::OK);
    let body = first.into_body().collect().await.unwrap().to_bytes();
    let first_page: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let first_checks = first_page["checks"].as_array().unwrap();
    assert_eq!(first_checks.len(), 15);
    assert_eq!(first_page["page"], 1);
    assert_eq!(first_page["total"], 105);
    assert_eq!(first_page["page_count"], 7);
    assert_eq!(first_page["has_more"], true);
    let first_ids: Vec<i64> = first_checks
        .iter()
        .map(|check| check["id"].as_i64().unwrap())
        .collect();
    assert!(first_ids.windows(2).all(|pair| pair[0] > pair[1]));

    let second = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/admin/monitors/{monitor_id}/checks?page=2&page_size=15"
                ))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(second.status(), StatusCode::OK);
    let body = second.into_body().collect().await.unwrap().to_bytes();
    let second_page: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let second_checks = second_page["checks"].as_array().unwrap();
    assert_eq!(second_checks.len(), 15);
    assert_eq!(second_page["page"], 2);
    let second_ids: Vec<i64> = second_checks
        .iter()
        .map(|check| check["id"].as_i64().unwrap())
        .collect();
    assert!(first_ids.iter().all(|id| !second_ids.contains(id)));

    let last = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/admin/monitors/{monitor_id}/checks?page=7&page_size=15"
                ))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(last.status(), StatusCode::OK);
    let body = last.into_body().collect().await.unwrap().to_bytes();
    let last_page: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(last_page["checks"].as_array().unwrap().len(), 15);
    assert_eq!(last_page["page"], 7);
    assert_eq!(last_page["has_more"], false);

    let incident = store
        .create_incident(
            "Automatic event",
            "",
            "major",
            "investigating",
            &[monitor_id],
            true,
            None,
        )
        .await
        .unwrap();

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/history")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(html.contains("data-history-controls"));
    assert!(html.contains("data-kind=\"incident\""));
    assert!(html.contains("data-timestamp="));
    assert!(html.contains("class=\"history-weekday\""));
    assert!(html.contains("data-history-timeframe"));
    assert!(html.contains("data-history-monitor"));
    assert!(html.contains("Automatic event"));

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/admin/monitors/{monitor_id}/events"))
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &csrf)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(store.incident(incident.id).await.unwrap().is_none());

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/admin/monitors/{monitor_id}/checks"))
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &csrf)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let cleared: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(cleared["deleted"], 105);
    assert_eq!(store.count_checks(monitor_id).await.unwrap(), 0);
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/admin/monitors/{monitor_id}/detail"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let detail: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(detail["checks"].as_array().unwrap().is_empty());
    assert_eq!(detail["checks_page"]["total"], 0);
    assert_eq!(detail["checks_page"]["page_count"], 1);
}

#[tokio::test]
async fn rejects_invalid_csrf() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path().to_path_buf());
    let pool = pulse_monitor::db::connect(&config).await.unwrap();
    let store = Store::new(pool);
    let notifier = Notifier::start(store.clone(), String::new());
    let state = AppState::new(store, notifier, None, config);
    let app = router(state);

    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/admin/monitors")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn udp_and_gamedig_monitors_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path().to_path_buf());
    let pool = pulse_monitor::db::connect(&config).await.unwrap();
    let store = Store::new(pool);

    let udp_payload: MonitorPayload = serde_json::from_value(serde_json::json!({
        "name": "UDP echo",
        "type": "udp",
        "hostname": "127.0.0.1",
        "port": 9,
        "udp_payload": "hello",
        "udp_expect_response": true,
        "interval_seconds": 10,
        "active": true
    }))
    .unwrap();
    let udp = store.create_monitor(udp_payload).await.unwrap();
    assert_eq!(udp.monitor_type, "udp");
    assert_eq!(udp.hostname.as_deref(), Some("127.0.0.1"));
    assert_eq!(udp.udp_payload.as_deref(), Some("hello"));
    assert!(udp.udp_expect_response);

    let game_payload: MonitorPayload = serde_json::from_value(serde_json::json!({
        "name": "Minecraft",
        "type": "gamedig",
        "hostname": "127.0.0.1",
        "port": 25565,
        "game_key": "minecraft",
        "interval_seconds": 60,
        "active": true
    }))
    .unwrap();
    let game = store.create_monitor(game_payload).await.unwrap();
    assert_eq!(game.monitor_type, "gamedig");
    assert_eq!(game.game_key.as_deref(), Some("minecraft"));

    let updated_payload: MonitorPayload = serde_json::from_value(serde_json::json!({
        "type": "udp",
        "hostname": "127.0.0.1",
        "port": 9,
        "udp_payload": "ping",
        "udp_expect_response": false,
        "interval_seconds": 10
    }))
    .unwrap();
    let updated = store
        .update_monitor(game.id, updated_payload)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(updated.monitor_type, "udp");
    assert_eq!(updated.udp_payload.as_deref(), Some("ping"));
    assert!(!updated.udp_expect_response);
}

#[tokio::test]
async fn rejects_unknown_gamedig_game() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path().to_path_buf());
    let pool = pulse_monitor::db::connect(&config).await.unwrap();
    let store = Store::new(pool);
    let payload: MonitorPayload = serde_json::from_value(serde_json::json!({
        "name": "Bad game",
        "type": "gamedig",
        "hostname": "127.0.0.1",
        "game_key": "definitely-not-a-game",
        "interval_seconds": 60,
        "active": true
    }))
    .unwrap();
    let error = store.create_monitor(payload).await.unwrap_err();
    assert!(error.to_string().contains("Unknown GameDig game"));
}

#[tokio::test]
async fn history_window_and_pagination_keep_the_newest_checks() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path().to_path_buf());
    let pool = pulse_monitor::db::connect(&config).await.unwrap();
    let store = Store::new(pool);
    let payload: MonitorPayload = serde_json::from_value(serde_json::json!({
        "name": "High frequency",
        "type": "manual",
        "manual_status": "up",
        "interval_seconds": 10,
        "active": true
    }))
    .unwrap();
    let monitor = store.create_monitor(payload).await.unwrap();
    let base = chrono::Utc::now() - chrono::Duration::seconds(5200);
    let since = (base - chrono::Duration::seconds(1))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
    let mut tx = store.pool.begin().await.unwrap();
    for index in 0..5100 {
        let checked_at = (base + chrono::Duration::seconds(index))
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string();
        sqlx::query(
            "INSERT INTO checks(monitor_id, status, response_ms, status_code, message, checked_at, in_maintenance) \
             VALUES(?, 'up', 10.0, 200, 'ok', ?, 0)",
        )
        .bind(monitor.id)
        .bind(checked_at)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();

    let newest = store.checks_since(monitor.id, &since, 5000).await.unwrap();
    assert_eq!(newest.len(), 5000);
    assert_eq!(
        newest[0].checked_at,
        (base + chrono::Duration::seconds(100))
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string()
    );
    assert_eq!(
        newest[4999].checked_at,
        (base + chrono::Duration::seconds(5099))
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string()
    );

    let first_page = store.checks_page(monitor.id, None, 100).await.unwrap();
    assert_eq!(first_page.len(), 101);
    assert_eq!(first_page[0].id, 5100);
    assert_eq!(first_page[100].id, 5000);
    let second_page = store
        .checks_page(monitor.id, Some(first_page[99].id), 100)
        .await
        .unwrap();
    assert_eq!(second_page[0].id, 5000);
    assert!(second_page.iter().all(|check| check.id < first_page[99].id));
}
