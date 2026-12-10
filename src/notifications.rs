use std::str::FromStr;

use anyhow::{Context, anyhow, bail};
use lettre::message::Mailbox;
use lettre::message::header::ContentType;
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use reqwest::Client;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tracing::{error, info, warn};

use crate::models::{Monitor, NotificationView};
use crate::store::Store;
use crate::util::{now_iso, response_label};

#[derive(Debug, Clone)]
pub struct NotificationEvent {
    pub kind: String,
    pub title: String,
    pub message: String,
    pub monitor: Option<Monitor>,
}

impl NotificationEvent {
    pub fn monitor(
        kind: &str,
        monitor: &Monitor,
        title: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            kind: kind.to_string(),
            title: title.into(),
            message: message.into(),
            monitor: Some(monitor.clone()),
        }
    }

    pub fn global(kind: &str, title: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            kind: kind.to_string(),
            title: title.into(),
            message: message.into(),
            monitor: None,
        }
    }
}

#[derive(Clone)]
pub struct Notifier {
    store: Store,
    http: Client,
    tx: mpsc::Sender<(NotificationView, NotificationEvent)>,
    base_url: String,
}

impl Notifier {
    pub fn start(store: Store, base_url: String) -> Self {
        let (tx, mut rx) = mpsc::channel::<(NotificationView, NotificationEvent)>(500);
        let http = Client::builder()
            .timeout(std::time::Duration::from_secs(15))
            .user_agent("Pulse/1.0 (notification)")
            .build()
            .expect("notification HTTP client");
        let worker_store = store.clone();
        let worker_http = http.clone();
        let worker_base = base_url.clone();
        tokio::spawn(async move {
            while let Some((notification, event)) = rx.recv().await {
                let result = send_notification(
                    &worker_store,
                    &worker_http,
                    &worker_base,
                    &notification,
                    &event,
                )
                .await;
                match result {
                    Ok(detail) => {
                        worker_store
                            .mark_notification_result(notification.id, true, "")
                            .await;
                        worker_store
                            .log_notification(Some(notification.id), &event.kind, true, &detail)
                            .await;
                        info!(
                            notification = %notification.name,
                            event = %event.kind,
                            "notification delivered"
                        );
                    }
                    Err(error) => {
                        let detail = format!("{error:#}");
                        worker_store
                            .mark_notification_result(notification.id, false, &detail)
                            .await;
                        worker_store
                            .log_notification(Some(notification.id), &event.kind, false, &detail)
                            .await;
                        warn!(
                            notification = %notification.name,
                            event = %event.kind,
                            error = %detail,
                            "notification failed"
                        );
                    }
                }
            }
        });
        Self {
            store,
            http,
            tx,
            base_url,
        }
    }

    pub async fn dispatch(&self, event: NotificationEvent) {
        let notifications = if let Some(monitor) = &event.monitor {
            self.store.notifications_for_monitor(monitor.id).await
        } else {
            self.store.notifications_for_global().await
        };
        let Ok(notifications) = notifications else {
            error!("could not load notification targets");
            return;
        };
        for notification in notifications {
            if !notification.events.iter().any(|candidate| {
                candidate == &event.kind
                    || (candidate == "incident"
                        && matches!(
                            event.kind.as_str(),
                            "incident_opened" | "incident_update" | "incident_resolved"
                        ))
                    || (candidate == "maintenance"
                        && matches!(
                            event.kind.as_str(),
                            "maintenance_started" | "maintenance_ended" | "maintenance_update"
                        ))
            }) && !notification.include_subscribers
            {
                continue;
            }
            if let Err(error) = self.tx.try_send((notification.clone(), event.clone())) {
                warn!("notification queue full: {error}");
            }
        }
    }

    pub async fn send_test(&self, notification: &NotificationView) -> anyhow::Result<String> {
        let event = NotificationEvent::global(
            "test",
            "Pulse test notification",
            "This is a test from Pulse. If you can read this, the integration works.",
        );
        let mut notification = notification.clone();
        notification.include_subscribers = false;
        send_notification(
            &self.store,
            &self.http,
            &self.base_url,
            &notification,
            &event,
        )
        .await
    }
}

async fn send_notification(
    store: &Store,
    http: &Client,
    base_url: &str,
    notification: &NotificationView,
    event: &NotificationEvent,
) -> anyhow::Result<String> {
    let text = format_event_text(store, base_url, event).await;
    match notification.notification_type.as_str() {
        "webhook" => send_webhook(http, notification, event, &text).await,
        "discord" => send_discord(http, notification, event, &text).await,
        "slack" => send_slack(http, notification, &text).await,
        "telegram" => send_telegram(http, notification, &text).await,
        "ntfy" => send_ntfy(http, notification, event, &text).await,
        "smtp" => send_smtp(store, notification, &text, event).await,
        other => bail!("Unknown notification type: {other}"),
    }
}

async fn format_event_text(
    store: &Store,
    fallback_base: &str,
    event: &NotificationEvent,
) -> String {
    let base = store
        .app_settings()
        .await
        .map(|settings| settings.base_url)
        .unwrap_or_default();
    let base = if base.is_empty() {
        fallback_base.trim_end_matches('/').to_string()
    } else {
        base.trim_end_matches('/').to_string()
    };
    let mut parts = vec![event.title.clone(), String::new(), event.message.clone()];
    if let Some(monitor) = &event.monitor {
        parts.push(format!("Monitor: {}", monitor.name));
        parts.push(format!("Type: {}", monitor.monitor_type));
        parts.push(format!(
            "Response: {}",
            response_label(monitor.last_response_ms)
        ));
        if !base.is_empty() {
            parts.push(format!("{base}/monitor/{}", monitor.id));
        }
    }
    parts.push(format!("Time: {}", now_iso()));
    parts.join("\n")
}

fn config_str(config: &Value, key: &str) -> anyhow::Result<String> {
    config
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or_else(|| anyhow!("Missing '{key}' in notification configuration."))
}

fn config_string(config: &Value, key: &str) -> Option<String> {
    config
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn html_to_plain(value: &str) -> String {
    value
        .replace("<b>", "")
        .replace("</b>", "")
        .replace("<code>", "")
        .replace("</code>", "")
}

async fn send_webhook(
    http: &Client,
    notification: &NotificationView,
    event: &NotificationEvent,
    text: &str,
) -> anyhow::Result<String> {
    let url = config_str(&notification.config, "url")?;
    let payload = json!({
        "event": event.kind,
        "title": event.title,
        "message": event.message,
        "text": text,
        "monitor": event.monitor.as_ref().map(|monitor| json!({
            "id": monitor.id,
            "name": monitor.name,
            "type": monitor.monitor_type,
            "status": monitor.last_status,
            "response_ms": monitor.last_response_ms,
        })),
        "timestamp": now_iso(),
    });
    let response = http.post(url).json(&payload).send().await?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!("Webhook returned {status}: {}", truncate(&body, 300));
    }
    Ok(format!("Webhook delivered ({status})."))
}

async fn send_discord(
    http: &Client,
    notification: &NotificationView,
    event: &NotificationEvent,
    text: &str,
) -> anyhow::Result<String> {
    let url = config_str(&notification.config, "url")?;
    let colour = match event.kind.as_str() {
        "up" => 0x22c55e,
        "down" => 0xef4444,
        "degraded" | "ssl" => 0xf59e0b,
        "maintenance_started" | "maintenance_ended" => 0x3b82f6,
        _ => 0x10b981,
    };
    let payload = json!({
        "username": "Pulse",
        "embeds": [{
            "title": event.title,
            "description": truncate(text, 3500),
            "color": colour,
            "footer": {"text": "Pulse monitoring"},
            "timestamp": now_iso(),
        }]
    });
    let response = http.post(url).json(&payload).send().await?;
    if !response.status().is_success() {
        bail!("Discord returned {}", response.status());
    }
    Ok("Discord message delivered.".to_string())
}

async fn send_slack(
    http: &Client,
    notification: &NotificationView,
    text: &str,
) -> anyhow::Result<String> {
    let url = config_str(&notification.config, "url")?;
    let response = http
        .post(url)
        .json(&json!({ "text": truncate(text, 3500) }))
        .send()
        .await?;
    if !response.status().is_success() {
        bail!("Slack returned {}", response.status());
    }
    Ok("Slack message delivered.".to_string())
}

async fn send_telegram(
    http: &Client,
    notification: &NotificationView,
    text: &str,
) -> anyhow::Result<String> {
    let token = config_str(&notification.config, "bot_token")?;
    let chat_id = config_str(&notification.config, "chat_id")?;
    let url = format!("https://api.telegram.org/bot{token}/sendMessage");
    let response = http
        .post(url)
        .json(&json!({
            "chat_id": chat_id,
            "text": truncate(text, 4000),
            "disable_web_page_preview": true,
        }))
        .send()
        .await?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        bail!("Telegram returned {status}: {}", truncate(&body, 300));
    }
    Ok("Telegram message delivered.".to_string())
}

async fn send_ntfy(
    http: &Client,
    notification: &NotificationView,
    event: &NotificationEvent,
    text: &str,
) -> anyhow::Result<String> {
    let base =
        config_string(&notification.config, "url").unwrap_or_else(|| "https://ntfy.sh".to_string());
    let topic = config_str(&notification.config, "topic")?;
    let url = format!("{}/{}", base.trim_end_matches('/'), topic);
    let priority = match event.kind.as_str() {
        "down" => "urgent",
        "degraded" | "ssl" => "high",
        _ => "default",
    };
    let mut request = http
        .post(url)
        .header("Title", event.title.clone())
        .header("Priority", priority)
        .header("Tags", event.kind.clone())
        .header("Content-Type", "text/plain; charset=utf-8")
        .body(truncate(text, 3900));
    if let Some(token) = config_string(&notification.config, "token") {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    let response = request.send().await?;
    if !response.status().is_success() {
        bail!("ntfy returned {}", response.status());
    }
    Ok("ntfy message delivered.".to_string())
}

async fn send_smtp(
    store: &Store,
    notification: &NotificationView,
    text: &str,
    event: &NotificationEvent,
) -> anyhow::Result<String> {
    let config = &notification.config;
    let host = config_str(config, "host")?;
    let port = config.get("port").and_then(Value::as_u64).unwrap_or(587) as u16;
    let from = config_str(config, "from")?;
    let mut recipients: Vec<String> = config_string(config, "to")
        .map(|value| {
            value
                .split(',')
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    if notification.include_subscribers
        && (event.kind.starts_with("incident") || event.kind.starts_with("maintenance"))
    {
        for email in store.active_subscriber_emails().await? {
            if !recipients
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(&email))
            {
                recipients.push(email);
            }
        }
    }
    if recipients.is_empty() {
        return Ok("No SMTP recipients configured.".to_string());
    }
    let username = config_string(config, "username");
    let password = config_string(config, "password");
    let port = port.max(1);
    let builder = if config.get("tls").and_then(Value::as_bool).unwrap_or(true) {
        AsyncSmtpTransport::<Tokio1Executor>::relay(&host)
            .context("Could not create SMTP relay")?
            .port(port)
    } else {
        AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&host).port(port)
    };
    let builder = if let (Some(username), Some(password)) = (username, password) {
        builder.credentials(Credentials::new(username, password))
    } else {
        builder
    };
    let mailer = builder.build();
    let from_mailbox = Mailbox::from_str(&from).context("Invalid SMTP from address")?;
    let subject = format!("[Pulse] {}", event.title);
    let mut sent = 0usize;
    let mut last_error: Option<anyhow::Error> = None;
    for recipient in recipients {
        let Ok(mailbox) = Mailbox::from_str(&recipient) else {
            warn!("skipping invalid subscriber address: {recipient}");
            continue;
        };
        let message = Message::builder()
            .from(from_mailbox.clone())
            .to(mailbox)
            .subject(subject.clone())
            .header(ContentType::TEXT_PLAIN)
            .body(html_to_plain(text))
            .context("Could not build email")?;
        match mailer.send(message).await {
            Ok(_) => sent += 1,
            Err(error) => {
                last_error = Some(anyhow!("SMTP send failed: {error}"));
            }
        }
    }
    if sent == 0 {
        if let Some(error) = last_error {
            return Err(error);
        }
        bail!("No valid SMTP recipients.");
    }
    Ok(format!("Email delivered to {sent} recipient(s)."))
}

fn truncate(value: &str, length: usize) -> String {
    crate::util::truncate(value, length)
}
