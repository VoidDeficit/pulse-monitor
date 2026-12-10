use std::net::SocketAddr;
use std::path::PathBuf;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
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
    let pool = pulse_monitor::db::connect(&config).await.unwrap();
    let store = Store::new(pool);
    store.ensure_default_group().await.unwrap();

    let notifier = Notifier::start(store.clone(), config.base_url.clone());
    let state = AppState::new(store.clone(), notifier, None, config);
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
