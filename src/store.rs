use std::collections::HashMap;
use std::time::Duration;

use anyhow::{Context, anyhow, bail};
use chrono::{Duration as ChronoDuration, Utc};
use serde_json::{Value, json};
use sqlx::{FromRow, QueryBuilder, Sqlite, SqlitePool};
use url::Url;

use crate::models::*;
use crate::security::{random_token, token_hash};
use crate::util::*;

#[derive(Debug, Clone)]
pub struct Store {
    pub pool: SqlitePool,
}

#[derive(Debug, Clone)]
struct MonitorConfig {
    name: String,
    description: Option<String>,
    monitor_type: String,
    group_id: Option<i64>,
    url: Option<String>,
    hostname: Option<String>,
    port: Option<i64>,
    method: String,
    accepted_status_codes: String,
    keyword: Option<String>,
    keyword_type: String,
    keyword_case_sensitive: bool,
    dns_record_type: String,
    dns_resolver: Option<String>,
    headers_json: Option<String>,
    body: Option<String>,
    ignore_tls: bool,
    follow_redirects: bool,
    interval_seconds: i64,
    timeout_seconds: f64,
    retries: i64,
    retry_interval_seconds: i64,
    slow_threshold_ms: Option<i64>,
    ssl_warning_days: i64,
    active: bool,
    sort_order: i64,
    push_grace_seconds: i64,
    manual_status: String,
}

#[derive(Debug, Clone, FromRow)]
struct IncidentRow {
    id: i64,
    title: String,
    summary: Option<String>,
    severity: String,
    status: String,
    auto: bool,
    monitor_id: Option<i64>,
    started_at: String,
    resolved_at: Option<String>,
    created_at: String,
    updated_at: String,
}

#[derive(Debug, Clone, FromRow)]
struct MaintenanceRow {
    id: i64,
    title: String,
    summary: Option<String>,
    start_at: String,
    end_at: String,
    status: String,
    affects_all: bool,
    created_at: String,
    updated_at: String,
}

#[derive(Debug, Clone, FromRow)]
struct NotificationRow {
    id: i64,
    name: String,
    #[sqlx(rename = "type")]
    notification_type: String,
    config_json: String,
    events_json: String,
    active: bool,
    include_subscribers: bool,
    last_sent_at: Option<String>,
    last_error: Option<String>,
    created_at: String,
    updated_at: String,
}

impl Store {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    // ---------------------------------------------------------------- settings
    pub async fn get_setting(&self, key: &str) -> anyhow::Result<Option<Value>> {
        let row: Option<(String,)> = sqlx::query_as("SELECT value FROM settings WHERE key = ?")
            .bind(key)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.and_then(|(value,)| serde_json::from_str(&value).ok()))
    }

    pub async fn set_setting(&self, key: &str, value: &Value) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO settings(key, value) VALUES(?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(key)
        .bind(serde_json::to_string(value)?)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn status_page(&self) -> anyhow::Result<StatusPageConfig> {
        let stored = self.get_setting("status_page").await?;
        let config = stored
            .and_then(|value| serde_json::from_value::<StatusPageConfig>(value).ok())
            .unwrap_or_default();
        Ok(config)
    }

    pub async fn update_status_page(
        &self,
        payload: StatusPagePayload,
    ) -> anyhow::Result<StatusPageConfig> {
        let mut config = self.status_page().await?;
        if let Some(value) = payload.title {
            config.title = value.trim().to_string();
        }
        if let Some(value) = payload.description {
            config.description = value.trim().to_string();
        }
        if let Some(value) = payload.logo_url {
            config.logo_url = value.trim().to_string();
        }
        if let Some(value) = payload.accent {
            config.accent = normalize_accent(&value)?;
        }
        if let Some(value) = payload.theme {
            if !matches!(value.as_str(), "system" | "light" | "dark") {
                bail!("Theme must be system, light or dark.");
            }
            config.theme = value;
        }
        if let Some(value) = payload.show_hero {
            config.show_hero = value;
        }
        if let Some(value) = payload.show_uptime_bars {
            config.show_uptime_bars = value;
        }
        if let Some(value) = payload.show_response_time {
            config.show_response_time = value;
        }
        if let Some(value) = payload.show_history {
            config.show_history = value;
        }
        if let Some(value) = payload.show_subscribe {
            config.show_subscribe = value;
        }
        if let Some(value) = payload.show_powered_by {
            config.show_powered_by = value;
        }
        if let Some(value) = payload.footer_text {
            config.footer_text = value.trim().to_string();
        }
        if let Some(links) = payload.footer_links {
            config.footer_links = links
                .into_iter()
                .filter(|link| !link.label.trim().is_empty() && is_http_url(&link.url))
                .take(8)
                .collect();
        }
        self.set_setting("status_page", &serde_json::to_value(&config)?)
            .await?;
        Ok(config)
    }

    pub async fn app_settings(&self) -> anyhow::Result<AppSettings> {
        let stored = self.get_setting("app").await?;
        Ok(stored
            .and_then(|value| serde_json::from_value::<AppSettings>(value).ok())
            .unwrap_or_default())
    }

    pub async fn update_app_settings(
        &self,
        payload: AppSettingsPayload,
    ) -> anyhow::Result<AppSettings> {
        let mut settings = self.app_settings().await?;
        if let Some(value) = payload.base_url {
            let value = value.trim().trim_end_matches('/').to_string();
            if !value.is_empty() && !is_http_url(&value) {
                bail!("Base URL must be an http(s) URL.");
            }
            settings.base_url = value;
        }
        if let Some(value) = payload.check_retention_days {
            settings.check_retention_days = value.clamp(7, 3650);
        }
        if let Some(value) = payload.incident_retention_days {
            settings.incident_retention_days = value.clamp(30, 3650);
        }
        if let Some(value) = payload.timezone {
            settings.timezone = value.trim().to_string();
        }
        self.set_setting("app", &serde_json::to_value(&settings)?)
            .await?;
        Ok(settings)
    }

    // ---------------------------------------------------------------- users
    pub async fn user_count(&self) -> anyhow::Result<i64> {
        let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM users")
            .fetch_one(&self.pool)
            .await?;
        Ok(count)
    }

    pub async fn is_setup_complete(&self) -> anyhow::Result<bool> {
        if self.user_count().await? > 0 {
            return Ok(true);
        }
        let value = self.get_setting("setup_complete").await?;
        Ok(matches!(value, Some(Value::Bool(true)))
            || value.as_ref().and_then(Value::as_str) == Some("true"))
    }

    pub async fn get_user(&self, id: i64) -> anyhow::Result<Option<User>> {
        Ok(
            sqlx::query_as::<_, User>("SELECT * FROM users WHERE id = ?")
                .bind(id)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    pub async fn get_user_by_username(&self, username: &str) -> anyhow::Result<Option<User>> {
        Ok(
            sqlx::query_as::<_, User>("SELECT * FROM users WHERE username = ? COLLATE NOCASE")
                .bind(username.trim())
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    pub async fn create_user(&self, username: &str, password_hash: &str) -> anyhow::Result<User> {
        let now = now_iso();
        let mut tx = self.pool.begin().await?;
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO users(username, password_hash, created_at) VALUES(?, ?, ?) RETURNING id",
        )
        .bind(username.trim())
        .bind(password_hash)
        .bind(&now)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query("UPDATE settings SET value = 'true' WHERE key = 'setup_complete'")
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        self.get_user(id)
            .await?
            .ok_or_else(|| anyhow!("User was not created"))
    }

    pub async fn update_user(
        &self,
        id: i64,
        username: Option<&str>,
        password_hash: Option<&str>,
    ) -> anyhow::Result<()> {
        if let Some(username) = username {
            sqlx::query("UPDATE users SET username = ? WHERE id = ?")
                .bind(username.trim())
                .bind(id)
                .execute(&self.pool)
                .await?;
        }
        if let Some(password_hash) = password_hash {
            sqlx::query("UPDATE users SET password_hash = ? WHERE id = ?")
                .bind(password_hash)
                .bind(id)
                .execute(&self.pool)
                .await?;
        }
        Ok(())
    }

    pub async fn ensure_default_group(&self) -> anyhow::Result<()> {
        let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM monitor_groups")
            .fetch_one(&self.pool)
            .await?;
        if count == 0 {
            self.create_group("Core services", "Customer-facing services and APIs", None)
                .await?;
        }
        Ok(())
    }

    // ---------------------------------------------------------------- sessions
    pub async fn create_session(
        &self,
        user_id: i64,
        raw_token: &str,
        csrf_token: &str,
        expires_at: &str,
    ) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO sessions(token_hash, user_id, csrf_token, created_at, expires_at) VALUES(?, ?, ?, ?, ?)",
        )
        .bind(token_hash(raw_token))
        .bind(user_id)
        .bind(csrf_token)
        .bind(now_iso())
        .bind(expires_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_session(&self, raw_token: &str) -> anyhow::Result<Option<SessionInfo>> {
        if raw_token.is_empty() {
            return Ok(None);
        }
        let digest = token_hash(raw_token);
        let session = sqlx::query_as::<_, SessionInfo>(
            "SELECT s.user_id, u.username, s.csrf_token, s.expires_at FROM sessions s \
             JOIN users u ON u.id = s.user_id WHERE s.token_hash = ?",
        )
        .bind(&digest)
        .fetch_optional(&self.pool)
        .await?;
        let Some(session) = session else {
            return Ok(None);
        };
        if parse_iso(&session.expires_at).is_some_and(|expiry| expiry <= Utc::now()) {
            sqlx::query("DELETE FROM sessions WHERE token_hash = ?")
                .bind(&digest)
                .execute(&self.pool)
                .await?;
            return Ok(None);
        }
        Ok(Some(session))
    }

    pub async fn delete_session(&self, raw_token: &str) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM sessions WHERE token_hash = ?")
            .bind(token_hash(raw_token))
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn delete_user_sessions(&self, user_id: i64) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM sessions WHERE user_id = ?")
            .bind(user_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn delete_user_sessions_except(
        &self,
        user_id: i64,
        raw_token: &str,
    ) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM sessions WHERE user_id = ? AND token_hash != ?")
            .bind(user_id)
            .bind(token_hash(raw_token))
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn cleanup_sessions(&self) -> anyhow::Result<u64> {
        let result = sqlx::query("DELETE FROM sessions WHERE expires_at <= ?")
            .bind(now_iso())
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected())
    }

    // ---------------------------------------------------------------- groups
    pub async fn list_groups(&self) -> anyhow::Result<Vec<Group>> {
        Ok(sqlx::query_as::<_, Group>(
            "SELECT g.*, (SELECT COUNT(*) FROM monitors m WHERE m.group_id = g.id) AS monitor_count \
             FROM monitor_groups g ORDER BY g.sort_order ASC, g.name COLLATE NOCASE ASC",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn group(&self, id: i64) -> anyhow::Result<Option<Group>> {
        Ok(
            sqlx::query_as::<_, Group>("SELECT * FROM monitor_groups WHERE id = ?")
                .bind(id)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    pub async fn create_group(
        &self,
        name: &str,
        description: &str,
        sort_order: Option<i64>,
    ) -> anyhow::Result<Group> {
        if name.trim().is_empty() {
            bail!("Group name is required.");
        }
        let sort_order = match sort_order {
            Some(value) => value,
            None => {
                let (next,): (i64,) =
                    sqlx::query_as("SELECT COALESCE(MAX(sort_order), -1) + 1 FROM monitor_groups")
                        .fetch_one(&self.pool)
                        .await?;
                next
            }
        };
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO monitor_groups(name, description, sort_order, created_at) VALUES(?, ?, ?, ?) RETURNING id",
        )
        .bind(name.trim())
        .bind(if description.trim().is_empty() {
            None
        } else {
            Some(description.trim())
        })
        .bind(sort_order)
        .bind(now_iso())
        .fetch_one(&self.pool)
        .await?;
        self.group(id)
            .await?
            .ok_or_else(|| anyhow!("Group was not created"))
    }

    pub async fn update_group(
        &self,
        id: i64,
        payload: GroupPayload,
    ) -> anyhow::Result<Option<Group>> {
        let mut builder = QueryBuilder::<Sqlite>::new("UPDATE monitor_groups SET ");
        let mut separated = builder.separated(", ");
        if let Some(name) = payload.name {
            if name.trim().is_empty() {
                bail!("Group name is required.");
            }
            separated.push("name = ");
            separated.push_bind_unseparated(name.trim().to_string());
        }
        if let Some(description) = payload.description {
            separated.push("description = ");
            separated.push_bind_unseparated(if description.trim().is_empty() {
                None
            } else {
                Some(description.trim().to_string())
            });
        }
        if let Some(sort_order) = payload.sort_order {
            separated.push("sort_order = ");
            separated.push_bind_unseparated(sort_order);
        }
        if let Some(collapsed) = payload.collapsed {
            separated.push("collapsed = ");
            separated.push_bind_unseparated(collapsed);
        }
        separated.push_unseparated(" WHERE id = ");
        separated.push_bind_unseparated(id);
        let query = builder.build();
        query.execute(&self.pool).await?;
        self.group(id).await
    }

    pub async fn delete_group(&self, id: i64) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM monitor_groups WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // ---------------------------------------------------------------- monitors
    pub async fn list_monitors(&self, include_inactive: bool) -> anyhow::Result<Vec<Monitor>> {
        let sql = if include_inactive {
            "SELECT m.*, g.name AS group_name, g.sort_order AS group_sort_order \
             FROM monitors m LEFT JOIN monitor_groups g ON g.id = m.group_id \
             ORDER BY g.sort_order ASC, m.sort_order ASC, m.name COLLATE NOCASE ASC"
        } else {
            "SELECT m.*, g.name AS group_name, g.sort_order AS group_sort_order \
             FROM monitors m LEFT JOIN monitor_groups g ON g.id = m.group_id \
             WHERE m.active = 1 \
             ORDER BY g.sort_order ASC, m.sort_order ASC, m.name COLLATE NOCASE ASC"
        };
        Ok(sqlx::query_as::<_, Monitor>(sql)
            .fetch_all(&self.pool)
            .await?)
    }

    pub async fn monitor(&self, id: i64) -> anyhow::Result<Option<Monitor>> {
        Ok(sqlx::query_as::<_, Monitor>(
            "SELECT m.*, g.name AS group_name, g.sort_order AS group_sort_order \
             FROM monitors m LEFT JOIN monitor_groups g ON g.id = m.group_id WHERE m.id = ?",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn monitor_by_push_token(&self, token: &str) -> anyhow::Result<Option<Monitor>> {
        Ok(sqlx::query_as::<_, Monitor>(
            "SELECT m.*, g.name AS group_name, g.sort_order AS group_sort_order \
             FROM monitors m LEFT JOIN monitor_groups g ON g.id = m.group_id \
             WHERE m.push_token = ? AND m.type = 'push'",
        )
        .bind(token)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn create_monitor(&self, payload: MonitorPayload) -> anyhow::Result<Monitor> {
        let notification_ids = payload.notification_ids.clone();
        let config = MonitorConfig::from_payload(payload, None, self).await?;
        let now = now_iso();
        let push_token = if config.monitor_type == "push" {
            Some(random_token(18))
        } else {
            None
        };
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO monitors(name, description, type, group_id, url, hostname, port, method, \
             accepted_status_codes, keyword, keyword_type, keyword_case_sensitive, dns_record_type, \
             dns_resolver, headers_json, body, ignore_tls, follow_redirects, interval_seconds, \
             timeout_seconds, retries, retry_interval_seconds, slow_threshold_ms, ssl_warning_days, \
             active, sort_order, push_token, push_grace_seconds, manual_status, last_status, next_check_at, \
             created_at, updated_at) \
             VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) \
             RETURNING id",
        )
        .bind(&config.name)
        .bind(&config.description)
        .bind(&config.monitor_type)
        .bind(config.group_id)
        .bind(&config.url)
        .bind(&config.hostname)
        .bind(config.port)
        .bind(&config.method)
        .bind(&config.accepted_status_codes)
        .bind(&config.keyword)
        .bind(&config.keyword_type)
        .bind(config.keyword_case_sensitive)
        .bind(&config.dns_record_type)
        .bind(&config.dns_resolver)
        .bind(&config.headers_json)
        .bind(&config.body)
        .bind(config.ignore_tls)
        .bind(config.follow_redirects)
        .bind(config.interval_seconds)
        .bind(config.timeout_seconds)
        .bind(config.retries)
        .bind(config.retry_interval_seconds)
        .bind(config.slow_threshold_ms)
        .bind(config.ssl_warning_days)
        .bind(config.active)
        .bind(config.sort_order)
        .bind(&push_token)
        .bind(config.push_grace_seconds)
        .bind(&config.manual_status)
        .bind(if config.monitor_type == "manual" {
            config.manual_status.clone()
        } else {
            "pending".to_string()
        })
        .bind(&now)
        .bind(&now)
        .bind(&now)
        .fetch_one(&self.pool)
        .await?;
        if let Some(notification_ids) = notification_ids {
            self.set_monitor_notifications(id, &notification_ids)
                .await?;
        }
        self.monitor(id)
            .await?
            .ok_or_else(|| anyhow!("Monitor was not created"))
    }

    pub async fn update_monitor(
        &self,
        id: i64,
        payload: MonitorPayload,
    ) -> anyhow::Result<Option<Monitor>> {
        let Some(existing) = self.monitor(id).await? else {
            return Ok(None);
        };
        let notification_ids = payload.notification_ids.clone();
        let config = MonitorConfig::from_payload(payload, Some(&existing), self).await?;
        let now = now_iso();
        sqlx::query(
            "UPDATE monitors SET name = ?, description = ?, type = ?, group_id = ?, url = ?, \
             hostname = ?, port = ?, method = ?, accepted_status_codes = ?, keyword = ?, \
             keyword_type = ?, keyword_case_sensitive = ?, dns_record_type = ?, dns_resolver = ?, \
             headers_json = ?, body = ?, ignore_tls = ?, follow_redirects = ?, interval_seconds = ?, \
             timeout_seconds = ?, retries = ?, retry_interval_seconds = ?, slow_threshold_ms = ?, \
             ssl_warning_days = ?, active = ?, sort_order = ?, push_grace_seconds = ?, \
             manual_status = ?, last_status = CASE WHEN ? = 'manual' THEN ? ELSE last_status END, updated_at = ?, \
             next_check_at = CASE WHEN ? = 0 THEN NULL WHEN next_check_at IS NULL THEN ? ELSE next_check_at END, \
             push_token = CASE WHEN type = 'push' AND push_token IS NULL THEN ? ELSE push_token END \
             WHERE id = ?",
        )
        .bind(&config.name)
        .bind(&config.description)
        .bind(&config.monitor_type)
        .bind(config.group_id)
        .bind(&config.url)
        .bind(&config.hostname)
        .bind(config.port)
        .bind(&config.method)
        .bind(&config.accepted_status_codes)
        .bind(&config.keyword)
        .bind(&config.keyword_type)
        .bind(config.keyword_case_sensitive)
        .bind(&config.dns_record_type)
        .bind(&config.dns_resolver)
        .bind(&config.headers_json)
        .bind(&config.body)
        .bind(config.ignore_tls)
        .bind(config.follow_redirects)
        .bind(config.interval_seconds)
        .bind(config.timeout_seconds)
        .bind(config.retries)
        .bind(config.retry_interval_seconds)
        .bind(config.slow_threshold_ms)
        .bind(config.ssl_warning_days)
        .bind(config.active)
        .bind(config.sort_order)
        .bind(config.push_grace_seconds)
        .bind(&config.manual_status)
        .bind(&config.monitor_type)
        .bind(&config.manual_status)
        .bind(&now)
        .bind(config.active)
        .bind(&now)
        .bind(random_token(18))
        .bind(id)
        .execute(&self.pool)
        .await?;
        if let Some(notification_ids) = notification_ids {
            self.set_monitor_notifications(id, &notification_ids)
                .await?;
        }
        self.monitor(id).await
    }

    pub async fn set_monitor_notifications(
        &self,
        monitor_id: i64,
        notification_ids: &[i64],
    ) -> anyhow::Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM monitor_notifications WHERE monitor_id = ?")
            .bind(monitor_id)
            .execute(&mut *tx)
            .await?;
        for notification_id in notification_ids {
            sqlx::query(
                "INSERT OR IGNORE INTO monitor_notifications(monitor_id, notification_id) VALUES(?, ?)",
            )
            .bind(monitor_id)
            .bind(notification_id)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn monitor_notification_ids(&self, monitor_id: i64) -> anyhow::Result<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT notification_id FROM monitor_notifications WHERE monitor_id = ?",
        )
        .bind(monitor_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn delete_monitor(&self, id: i64) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM monitors WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_monitor_active(&self, id: i64, active: bool) -> anyhow::Result<()> {
        sqlx::query(
            "UPDATE monitors SET active = ?, next_check_at = ?, updated_at = ? WHERE id = ?",
        )
        .bind(active)
        .bind(if active { Some(now_iso()) } else { None })
        .bind(now_iso())
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn set_manual_status(&self, id: i64, status: &str) -> anyhow::Result<()> {
        if !matches!(status, "up" | "down" | "degraded") {
            bail!("Invalid manual status.");
        }
        sqlx::query(
            "UPDATE monitors SET manual_status = ?, last_status = ?, last_checked_at = ?, updated_at = ? WHERE id = ?",
        )
        .bind(status)
        .bind(status)
        .bind(now_iso())
        .bind(now_iso())
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn due_monitors(&self, limit: i64) -> anyhow::Result<Vec<Monitor>> {
        Ok(sqlx::query_as::<_, Monitor>(
            "SELECT m.*, g.name AS group_name, g.sort_order AS group_sort_order \
             FROM monitors m LEFT JOIN monitor_groups g ON g.id = m.group_id \
             WHERE m.active = 1 AND m.type != 'manual' AND (m.next_check_at IS NULL OR m.next_check_at <= ?) \
             ORDER BY m.next_check_at ASC LIMIT ?",
        )
        .bind(now_iso())
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn claim_monitor(&self, id: i64, next_check_at: &str) -> anyhow::Result<()> {
        sqlx::query("UPDATE monitors SET next_check_at = ? WHERE id = ?")
            .bind(next_check_at)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_next_check(&self, id: i64, next_check_at: Option<&str>) -> anyhow::Result<()> {
        sqlx::query("UPDATE monitors SET next_check_at = ? WHERE id = ?")
            .bind(next_check_at)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // ---------------------------------------------------------------- checks
    #[allow(clippy::too_many_arguments)]
    pub async fn save_check(
        &self,
        monitor_id: i64,
        status: &str,
        response_ms: Option<f64>,
        status_code: Option<i64>,
        message: &str,
        checked_at: Option<&str>,
        in_maintenance: bool,
    ) -> anyhow::Result<i64> {
        let checked_at = checked_at.map(str::to_string).unwrap_or_else(now_iso);
        let day = day_key(&checked_at);
        let mut tx = self.pool.begin().await?;
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO checks(monitor_id, status, response_ms, status_code, message, checked_at, in_maintenance) \
             VALUES(?, ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(monitor_id)
        .bind(status)
        .bind(response_ms)
        .bind(status_code)
        .bind(message)
        .bind(&checked_at)
        .bind(in_maintenance)
        .fetch_one(&mut *tx)
        .await?;
        if in_maintenance {
            sqlx::query(
                "INSERT INTO daily_stats(monitor_id, day, maintenance_count, response_total, response_count) \
                 VALUES(?, ?, 1, ?, ?) ON CONFLICT(monitor_id, day) DO UPDATE SET \
                 maintenance_count = maintenance_count + 1, \
                 response_total = response_total + excluded.response_total, \
                 response_count = response_count + excluded.response_count",
            )
            .bind(monitor_id)
            .bind(&day)
            .bind(response_ms.unwrap_or(0.0))
            .bind(i64::from(response_ms.is_some()))
            .execute(&mut *tx)
            .await?;
        } else {
            let up = i64::from(status == "up");
            let down = i64::from(status == "down");
            let degraded = i64::from(status == "degraded");
            sqlx::query(
                "INSERT INTO daily_stats(monitor_id, day, up_count, down_count, degraded_count, \
                 response_total, response_count) VALUES(?, ?, ?, ?, ?, ?, ?) \
                 ON CONFLICT(monitor_id, day) DO UPDATE SET \
                 up_count = up_count + excluded.up_count, down_count = down_count + excluded.down_count, \
                 degraded_count = degraded_count + excluded.degraded_count, \
                 response_total = response_total + excluded.response_total, \
                 response_count = response_count + excluded.response_count",
            )
            .bind(monitor_id)
            .bind(&day)
            .bind(up)
            .bind(down)
            .bind(degraded)
            .bind(response_ms.unwrap_or(0.0))
            .bind(i64::from(response_ms.is_some()))
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(id)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn update_monitor_state(
        &self,
        monitor_id: i64,
        status: &str,
        message: &str,
        failures: i64,
        next_check_at: Option<&str>,
        checked_at: Option<&str>,
        response_ms: Option<f64>,
        status_code: Option<i64>,
        ssl_expiry: Option<&str>,
        ssl_checked_at: Option<&str>,
        last_push_at: Option<&str>,
    ) -> anyhow::Result<()> {
        let checked_at = checked_at.map(str::to_string).unwrap_or_else(now_iso);
        sqlx::query(
            "UPDATE monitors SET last_status = ?, last_message = ?, consecutive_failures = ?, \
             next_check_at = ?, last_checked_at = ?, last_response_ms = ?, last_status_code = ?, \
             updated_at = ?, ssl_expiry = COALESCE(?, ssl_expiry), ssl_checked_at = COALESCE(?, ssl_checked_at), \
             last_push_at = COALESCE(?, last_push_at) WHERE id = ?",
        )
        .bind(status)
        .bind(message)
        .bind(failures)
        .bind(next_check_at)
        .bind(&checked_at)
        .bind(response_ms)
        .bind(status_code)
        .bind(&checked_at)
        .bind(ssl_expiry)
        .bind(ssl_checked_at)
        .bind(last_push_at)
        .bind(monitor_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn mark_ssl_alerted(&self, monitor_id: i64) -> anyhow::Result<()> {
        sqlx::query("UPDATE monitors SET ssl_alerted_at = ? WHERE id = ?")
            .bind(now_iso())
            .bind(monitor_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn record_push(&self, monitor_id: i64, response_ms: f64) -> anyhow::Result<()> {
        let now = now_iso();
        self.save_check(
            monitor_id,
            "up",
            Some(response_ms),
            None,
            "Heartbeat received",
            Some(&now),
            false,
        )
        .await?;
        sqlx::query("UPDATE monitors SET last_push_at = ?, last_checked_at = ? WHERE id = ?")
            .bind(&now)
            .bind(&now)
            .bind(monitor_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn recent_checks(&self, monitor_id: i64, limit: i64) -> anyhow::Result<Vec<Check>> {
        Ok(sqlx::query_as::<_, Check>(
            "SELECT * FROM checks WHERE monitor_id = ? ORDER BY checked_at DESC LIMIT ?",
        )
        .bind(monitor_id)
        .bind(limit.clamp(1, 500))
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn checks_since(
        &self,
        monitor_id: i64,
        since: &str,
        limit: i64,
    ) -> anyhow::Result<Vec<Check>> {
        Ok(sqlx::query_as::<_, Check>(
            "SELECT * FROM checks WHERE monitor_id = ? AND checked_at >= ? ORDER BY checked_at ASC LIMIT ?",
        )
        .bind(monitor_id)
        .bind(since)
        .bind(limit.clamp(1, 5000))
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn latest_checks(&self, limit: i64) -> anyhow::Result<Vec<(Check, String)>> {
        let rows = sqlx::query(
            "SELECT c.*, m.name AS monitor_name FROM checks c JOIN monitors m ON m.id = c.monitor_id \
             ORDER BY c.checked_at DESC LIMIT ?",
        )
        .bind(limit.clamp(1, 200))
        .fetch_all(&self.pool)
        .await?;
        let mut result = Vec::new();
        for row in rows {
            let check = Check::from_row(&row)?;
            let name: String = sqlx::Row::try_get(&row, "monitor_name")?;
            result.push((check, name));
        }
        Ok(result)
    }

    pub async fn uptime_checks(&self, monitor_id: i64, since: &str) -> anyhow::Result<Option<f64>> {
        let row: (Option<i64>, Option<i64>) = sqlx::query_as(
            "SELECT SUM(CASE WHEN status IN ('up','degraded') THEN 1 ELSE 0 END), \
             SUM(CASE WHEN status = 'down' THEN 1 ELSE 0 END) FROM checks \
             WHERE monitor_id = ? AND checked_at >= ? AND in_maintenance = 0",
        )
        .bind(monitor_id)
        .bind(since)
        .fetch_one(&self.pool)
        .await?;
        Ok(percent_value(row.0.unwrap_or(0), row.1.unwrap_or(0)))
    }

    pub async fn uptime_map(&self, days: i64) -> anyhow::Result<HashMap<i64, f64>> {
        let start = (Utc::now() - ChronoDuration::days(days.max(1) - 1))
            .format("%Y-%m-%d")
            .to_string();
        let rows: Vec<(i64, Option<i64>, Option<i64>)> = sqlx::query_as(
            "SELECT monitor_id, SUM(up_count + degraded_count), SUM(down_count) \
             FROM daily_stats WHERE day >= ? GROUP BY monitor_id",
        )
        .bind(start)
        .fetch_all(&self.pool)
        .await?;
        let mut map = HashMap::new();
        for (id, up, down) in rows {
            if let Some(value) = percent_value(up.unwrap_or(0), down.unwrap_or(0)) {
                map.insert(id, value);
            }
        }
        Ok(map)
    }

    pub async fn uptime_24h_map(&self) -> anyhow::Result<HashMap<i64, f64>> {
        let since = iso(&(Utc::now() - ChronoDuration::hours(24)));
        let rows: Vec<(i64, Option<i64>, Option<i64>)> = sqlx::query_as(
            "SELECT monitor_id, SUM(CASE WHEN status IN ('up','degraded') THEN 1 ELSE 0 END), \
             SUM(CASE WHEN status = 'down' THEN 1 ELSE 0 END) FROM checks \
             WHERE checked_at >= ? AND in_maintenance = 0 GROUP BY monitor_id",
        )
        .bind(since)
        .fetch_all(&self.pool)
        .await?;
        let mut map = HashMap::new();
        for (id, up, down) in rows {
            if let Some(value) = percent_value(up.unwrap_or(0), down.unwrap_or(0)) {
                map.insert(id, value);
            }
        }
        Ok(map)
    }

    pub async fn daily_history_map(&self, days: i64) -> anyhow::Result<HashMap<i64, Vec<Bar>>> {
        let keys = day_range(days);
        let start = keys
            .first()
            .cloned()
            .unwrap_or_else(|| "1970-01-01".to_string());
        type DailyStatRow = (i64, String, i64, i64, i64, i64, f64, i64);
        let rows: Vec<DailyStatRow> = sqlx::query_as(
            "SELECT monitor_id, day, up_count, down_count, degraded_count, maintenance_count, \
             response_total, response_count FROM daily_stats WHERE day >= ? ORDER BY day ASC",
        )
        .bind(&start)
        .fetch_all(&self.pool)
        .await?;
        type DailyGroup = (i64, i64, f64, i64);
        let mut grouped: HashMap<i64, HashMap<String, DailyGroup>> = HashMap::new();
        for (monitor_id, day, up, down, degraded, _maintenance, total, count) in rows {
            grouped
                .entry(monitor_id)
                .or_default()
                .insert(day, (up + degraded, down, total, count));
        }
        let mut result = HashMap::new();
        for (monitor_id, by_day) in grouped {
            let mut history = Vec::with_capacity(keys.len());
            for day in &keys {
                if let Some((up, down, total, count)) = by_day.get(day) {
                    history.push(Bar {
                        date: day.clone(),
                        percentage: percent_value(*up, *down),
                        avg_response_ms: if *count > 0 {
                            Some(((*total / *count as f64) * 10.0).round() / 10.0)
                        } else {
                            None
                        },
                        count: up + down,
                    });
                } else {
                    history.push(Bar {
                        date: day.clone(),
                        percentage: None,
                        avg_response_ms: None,
                        count: 0,
                    });
                }
            }
            result.insert(monitor_id, history);
        }
        Ok(result)
    }

    pub fn empty_bars(days: i64) -> Vec<Bar> {
        day_range(days)
            .into_iter()
            .map(|date| Bar {
                date,
                percentage: None,
                avg_response_ms: None,
                count: 0,
            })
            .collect()
    }

    pub async fn daily_history(&self, monitor_id: i64, days: i64) -> anyhow::Result<Vec<Bar>> {
        Ok(self
            .daily_history_map(days)
            .await?
            .remove(&monitor_id)
            .unwrap_or_else(|| Self::empty_bars(days)))
    }

    pub async fn status_totals(&self, since: &str) -> anyhow::Result<HashMap<String, i64>> {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT status, COUNT(*) FROM checks WHERE checked_at >= ? AND in_maintenance = 0 GROUP BY status",
        )
        .bind(since)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().collect())
    }

    // ---------------------------------------------------------------- incidents
    async fn incident_monitors(&self, incident_id: i64) -> anyhow::Result<Vec<NamedRef>> {
        Ok(sqlx::query_as::<_, (i64, String)>(
            "SELECT m.id, m.name FROM incident_monitors im JOIN monitors m ON m.id = im.monitor_id \
             WHERE im.incident_id = ? ORDER BY m.name COLLATE NOCASE",
        )
        .bind(incident_id)
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .map(|(id, name)| NamedRef { id, name })
        .collect())
    }

    async fn incident_updates(&self, incident_id: i64) -> anyhow::Result<Vec<IncidentUpdate>> {
        Ok(sqlx::query_as::<_, IncidentUpdate>(
            "SELECT * FROM incident_updates WHERE incident_id = ? ORDER BY created_at ASC, id ASC",
        )
        .bind(incident_id)
        .fetch_all(&self.pool)
        .await?)
    }

    async fn hydrate_incident(
        &self,
        row: IncidentRow,
        include_updates: bool,
    ) -> anyhow::Result<IncidentView> {
        let mut monitors = self.incident_monitors(row.id).await?;
        if monitors.is_empty() {
            if let Some(monitor_id) = row.monitor_id {
                if let Some(monitor) = self.monitor(monitor_id).await? {
                    monitors.push(NamedRef {
                        id: monitor.id,
                        name: monitor.name,
                    });
                }
            }
        }
        let updates = if include_updates {
            self.incident_updates(row.id).await?
        } else {
            Vec::new()
        };
        let duration_seconds = seconds_between(Some(&row.started_at), row.resolved_at.as_deref());
        Ok(IncidentView {
            id: row.id,
            title: row.title,
            summary: row.summary,
            severity: row.severity,
            status: row.status.clone(),
            auto: row.auto,
            monitor_id: row.monitor_id,
            started_at: row.started_at,
            resolved_at: row.resolved_at,
            created_at: row.created_at,
            updated_at: row.updated_at,
            duration_seconds,
            is_active: row.status != "resolved",
            monitors,
            updates,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_incident(
        &self,
        title: &str,
        summary: &str,
        severity: &str,
        status: &str,
        monitor_ids: &[i64],
        auto: bool,
        initial_message: Option<&str>,
    ) -> anyhow::Result<IncidentView> {
        if title.trim().is_empty() {
            bail!("Incident title is required.");
        }
        let severity = if INCIDENT_SEVERITIES.contains(&severity) {
            severity
        } else {
            "minor"
        };
        let status = if INCIDENT_STATUSES.contains(&status) {
            status
        } else {
            "investigating"
        };
        let now = now_iso();
        let mut tx = self.pool.begin().await?;
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO incidents(title, summary, severity, status, auto, monitor_id, started_at, \
             resolved_at, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(title.trim())
        .bind(if summary.trim().is_empty() { None } else { Some(summary.trim()) })
        .bind(severity)
        .bind(status)
        .bind(auto)
        .bind(monitor_ids.first().copied())
        .bind(&now)
        .bind(if status == "resolved" { Some(now.clone()) } else { None })
        .bind(&now)
        .bind(&now)
        .fetch_one(&mut *tx)
        .await?;
        for monitor_id in monitor_ids {
            sqlx::query(
                "INSERT OR IGNORE INTO incident_monitors(incident_id, monitor_id) VALUES(?, ?)",
            )
            .bind(id)
            .bind(monitor_id)
            .execute(&mut *tx)
            .await?;
        }
        let message = initial_message
            .map(str::to_string)
            .filter(|message| !message.trim().is_empty())
            .or_else(|| (!summary.trim().is_empty()).then(|| summary.trim().to_string()))
            .unwrap_or_else(|| "We are investigating this incident.".to_string());
        sqlx::query(
            "INSERT INTO incident_updates(incident_id, status, message, created_at) VALUES(?, ?, ?, ?)",
        )
        .bind(id)
        .bind(status)
        .bind(message)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        self.incident(id)
            .await?
            .ok_or_else(|| anyhow!("Incident was not created"))
    }

    pub async fn incident(&self, id: i64) -> anyhow::Result<Option<IncidentView>> {
        let Some(row) = sqlx::query_as::<_, IncidentRow>("SELECT * FROM incidents WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
        else {
            return Ok(None);
        };
        Ok(Some(self.hydrate_incident(row, true).await?))
    }

    pub async fn find_open_auto_incident(
        &self,
        monitor_id: i64,
    ) -> anyhow::Result<Option<IncidentView>> {
        let row = sqlx::query_as::<_, IncidentRow>(
            "SELECT * FROM incidents WHERE monitor_id = ? AND auto = 1 AND status != 'resolved' \
             ORDER BY started_at DESC LIMIT 1",
        )
        .bind(monitor_id)
        .fetch_optional(&self.pool)
        .await?;
        match row {
            Some(row) => Ok(Some(self.hydrate_incident(row, true).await?)),
            None => Ok(None),
        }
    }

    pub async fn list_incidents(
        &self,
        status: Option<&str>,
        limit: i64,
        offset: i64,
        search: &str,
        active_first: bool,
    ) -> anyhow::Result<Vec<IncidentView>> {
        let mut builder = QueryBuilder::<Sqlite>::new("SELECT * FROM incidents WHERE 1 = 1");
        if let Some(status) = status {
            if status == "active" {
                builder.push(" AND status != 'resolved'");
            } else {
                builder.push(" AND status = ").push_bind(status.to_string());
            }
        }
        if !search.trim().is_empty() {
            let term = format!("%{}%", search.trim());
            builder.push(" AND (title LIKE ").push_bind(term.clone());
            builder.push(" OR summary LIKE ").push_bind(term).push(")");
        }
        if active_first {
            builder.push(
                " ORDER BY CASE WHEN status != 'resolved' THEN 0 ELSE 1 END, started_at DESC",
            );
        } else {
            builder.push(" ORDER BY started_at DESC");
        }
        builder.push(" LIMIT ").push_bind(limit.clamp(1, 500));
        builder.push(" OFFSET ").push_bind(offset.max(0));
        let rows = builder
            .build_query_as::<IncidentRow>()
            .fetch_all(&self.pool)
            .await?;
        let mut incidents = Vec::with_capacity(rows.len());
        for row in rows {
            incidents.push(self.hydrate_incident(row, true).await?);
        }
        Ok(incidents)
    }

    pub async fn count_incidents(&self, status: Option<&str>) -> anyhow::Result<i64> {
        let count: (i64,) = match status {
            Some("active") => {
                sqlx::query_as("SELECT COUNT(*) FROM incidents WHERE status != 'resolved'")
                    .fetch_one(&self.pool)
                    .await?
            }
            Some(status) => {
                sqlx::query_as("SELECT COUNT(*) FROM incidents WHERE status = ?")
                    .bind(status)
                    .fetch_one(&self.pool)
                    .await?
            }
            None => {
                sqlx::query_as("SELECT COUNT(*) FROM incidents")
                    .fetch_one(&self.pool)
                    .await?
            }
        };
        Ok(count.0)
    }

    pub async fn active_incidents(&self) -> anyhow::Result<Vec<IncidentView>> {
        self.list_incidents(Some("active"), 100, 0, "", true).await
    }

    pub async fn add_incident_update(
        &self,
        incident_id: i64,
        status: &str,
        message: &str,
    ) -> anyhow::Result<Option<IncidentView>> {
        let status = if INCIDENT_STATUSES.contains(&status) {
            status
        } else {
            "investigating"
        };
        let now = now_iso();
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO incident_updates(incident_id, status, message, created_at) VALUES(?, ?, ?, ?)",
        )
        .bind(incident_id)
        .bind(status)
        .bind(message.trim())
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        if status == "resolved" {
            sqlx::query(
                "UPDATE incidents SET status = ?, resolved_at = COALESCE(resolved_at, ?), updated_at = ? WHERE id = ?",
            )
            .bind(status)
            .bind(&now)
            .bind(&now)
            .bind(incident_id)
            .execute(&mut *tx)
            .await?;
        } else {
            sqlx::query(
                "UPDATE incidents SET status = ?, resolved_at = NULL, updated_at = ? WHERE id = ?",
            )
            .bind(status)
            .bind(&now)
            .bind(incident_id)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        self.incident(incident_id).await
    }

    pub async fn resolve_auto_incidents(
        &self,
        monitor_id: i64,
        message: &str,
    ) -> anyhow::Result<Vec<i64>> {
        let ids: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM incidents WHERE monitor_id = ? AND auto = 1 AND status != 'resolved'",
        )
        .bind(monitor_id)
        .fetch_all(&self.pool)
        .await?;
        for id in &ids {
            self.add_incident_update(*id, "resolved", message).await?;
        }
        Ok(ids)
    }

    pub async fn delete_incident(&self, id: i64) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM incidents WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // ---------------------------------------------------------------- maintenance
    async fn maintenance_monitors(&self, maintenance_id: i64) -> anyhow::Result<Vec<NamedRef>> {
        Ok(sqlx::query_as::<_, (i64, String)>(
            "SELECT m.id, m.name FROM maintenance_monitors mm JOIN monitors m ON m.id = mm.monitor_id \
             WHERE mm.maintenance_id = ? ORDER BY m.name COLLATE NOCASE",
        )
        .bind(maintenance_id)
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .map(|(id, name)| NamedRef { id, name })
        .collect())
    }

    async fn maintenance_updates(
        &self,
        maintenance_id: i64,
    ) -> anyhow::Result<Vec<MaintenanceUpdate>> {
        Ok(sqlx::query_as::<_, MaintenanceUpdate>(
            "SELECT * FROM maintenance_updates WHERE maintenance_id = ? ORDER BY created_at ASC, id ASC",
        )
        .bind(maintenance_id)
        .fetch_all(&self.pool)
        .await?)
    }

    async fn hydrate_maintenance(&self, row: MaintenanceRow) -> anyhow::Result<MaintenanceView> {
        let now = Utc::now();
        let start = parse_iso(&row.start_at);
        let end = parse_iso(&row.end_at);
        let effective_status = if row.status == "completed" {
            "completed".to_string()
        } else if start.is_some_and(|start| start <= now) && end.is_some_and(|end| now < end) {
            "in_progress".to_string()
        } else if end.is_some_and(|end| now >= end) {
            "completed".to_string()
        } else {
            "scheduled".to_string()
        };
        Ok(MaintenanceView {
            id: row.id,
            title: row.title,
            summary: row.summary,
            start_at: row.start_at,
            end_at: row.end_at,
            status: row.status,
            effective_status: effective_status.clone(),
            affects_all: row.affects_all,
            created_at: row.created_at,
            updated_at: row.updated_at,
            is_active: effective_status == "in_progress",
            monitors: self.maintenance_monitors(row.id).await?,
            updates: self.maintenance_updates(row.id).await?,
        })
    }

    pub async fn create_maintenance(
        &self,
        title: &str,
        summary: &str,
        start_at: &str,
        end_at: &str,
        monitor_ids: &[i64],
        affects_all: bool,
    ) -> anyhow::Result<MaintenanceView> {
        if title.trim().is_empty() {
            bail!("Maintenance title is required.");
        }
        let start =
            parse_iso(start_at).ok_or_else(|| anyhow!("Invalid maintenance start time."))?;
        let end = parse_iso(end_at).ok_or_else(|| anyhow!("Invalid maintenance end time."))?;
        if end <= start {
            bail!("Maintenance end time must be after the start time.");
        }
        let now = now_iso();
        let mut tx = self.pool.begin().await?;
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO maintenance(title, summary, start_at, end_at, status, affects_all, created_at, updated_at) \
             VALUES(?, ?, ?, ?, 'scheduled', ?, ?, ?) RETURNING id",
        )
        .bind(title.trim())
        .bind(if summary.trim().is_empty() { None } else { Some(summary.trim()) })
        .bind(iso(&start))
        .bind(iso(&end))
        .bind(affects_all)
        .bind(&now)
        .bind(&now)
        .fetch_one(&mut *tx)
        .await?;
        for monitor_id in monitor_ids {
            sqlx::query("INSERT OR IGNORE INTO maintenance_monitors(maintenance_id, monitor_id) VALUES(?, ?)")
                .bind(id)
                .bind(monitor_id)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query(
            "INSERT INTO maintenance_updates(maintenance_id, status, message, created_at) VALUES(?, 'scheduled', ?, ?)",
        )
        .bind(id)
        .bind("The maintenance window has been scheduled.")
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        self.maintenance(id)
            .await?
            .ok_or_else(|| anyhow!("Maintenance was not created"))
    }

    pub async fn maintenance(&self, id: i64) -> anyhow::Result<Option<MaintenanceView>> {
        let Some(row) =
            sqlx::query_as::<_, MaintenanceRow>("SELECT * FROM maintenance WHERE id = ?")
                .bind(id)
                .fetch_optional(&self.pool)
                .await?
        else {
            return Ok(None);
        };
        Ok(Some(self.hydrate_maintenance(row).await?))
    }

    pub async fn list_maintenance(
        &self,
        status: Option<&str>,
        limit: i64,
        offset: i64,
        search: &str,
    ) -> anyhow::Result<Vec<MaintenanceView>> {
        let mut builder = QueryBuilder::<Sqlite>::new("SELECT * FROM maintenance WHERE 1 = 1");
        if let Some(status) = status {
            builder.push(" AND status = ").push_bind(status.to_string());
        }
        if !search.trim().is_empty() {
            let term = format!("%{}%", search.trim());
            builder.push(" AND (title LIKE ").push_bind(term.clone());
            builder.push(" OR summary LIKE ").push_bind(term).push(")");
        }
        builder
            .push(" ORDER BY start_at DESC LIMIT ")
            .push_bind(limit.clamp(1, 500));
        builder.push(" OFFSET ").push_bind(offset.max(0));
        let rows = builder
            .build_query_as::<MaintenanceRow>()
            .fetch_all(&self.pool)
            .await?;
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            items.push(self.hydrate_maintenance(row).await?);
        }
        Ok(items)
    }

    pub async fn active_maintenance(&self) -> anyhow::Result<Vec<MaintenanceView>> {
        let now = now_iso();
        let rows = sqlx::query_as::<_, MaintenanceRow>(
            "SELECT * FROM maintenance WHERE status != 'completed' AND start_at <= ? AND end_at > ? \
             ORDER BY start_at ASC",
        )
        .bind(&now)
        .bind(&now)
        .fetch_all(&self.pool)
        .await?;
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            items.push(self.hydrate_maintenance(row).await?);
        }
        Ok(items)
    }

    pub async fn count_maintenance(&self) -> anyhow::Result<i64> {
        let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM maintenance")
            .fetch_one(&self.pool)
            .await?;
        Ok(count)
    }

    pub async fn upcoming_maintenance(&self, limit: i64) -> anyhow::Result<Vec<MaintenanceView>> {
        let rows = sqlx::query_as::<_, MaintenanceRow>(
            "SELECT * FROM maintenance WHERE status = 'scheduled' AND start_at > ? ORDER BY start_at ASC LIMIT ?",
        )
        .bind(now_iso())
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            items.push(self.hydrate_maintenance(row).await?);
        }
        Ok(items)
    }

    pub async fn maintenance_map(&self) -> anyhow::Result<HashMap<i64, MaintenanceView>> {
        let now = now_iso();
        let rows = sqlx::query_as::<_, MaintenanceRow>(
            "SELECT * FROM maintenance WHERE status != 'completed' AND start_at <= ? AND end_at > ?",
        )
        .bind(&now)
        .bind(&now)
        .fetch_all(&self.pool)
        .await?;
        let mut result = HashMap::new();
        for row in rows {
            let item = self.hydrate_maintenance(row).await?;
            if item.affects_all {
                for monitor in self.list_monitors(true).await? {
                    result.insert(monitor.id, item.clone());
                }
            } else {
                for monitor in &item.monitors {
                    result.insert(monitor.id, item.clone());
                }
            }
        }
        Ok(result)
    }

    pub async fn is_monitor_in_maintenance(&self, monitor_id: i64) -> anyhow::Result<bool> {
        Ok(self.maintenance_map().await?.contains_key(&monitor_id))
    }

    pub async fn refresh_maintenance_statuses(&self) -> anyhow::Result<Vec<MaintenanceView>> {
        let rows = sqlx::query_as::<_, MaintenanceRow>(
            "SELECT * FROM maintenance WHERE status != 'completed'",
        )
        .fetch_all(&self.pool)
        .await?;
        let now = Utc::now();
        let now_text = iso(&now);
        let mut changed = Vec::new();
        for row in rows {
            let start = parse_iso(&row.start_at);
            let end = parse_iso(&row.end_at);
            let (target, message) = if end.is_some_and(|end| now >= end) {
                ("completed", "The maintenance window has ended.")
            } else if start.is_some_and(|start| start <= now) {
                ("in_progress", "The maintenance window has started.")
            } else {
                continue;
            };
            if target == row.status {
                continue;
            }
            let mut tx = self.pool.begin().await?;
            sqlx::query("UPDATE maintenance SET status = ?, updated_at = ? WHERE id = ?")
                .bind(target)
                .bind(&now_text)
                .bind(row.id)
                .execute(&mut *tx)
                .await?;
            sqlx::query(
                "INSERT INTO maintenance_updates(maintenance_id, status, message, created_at) VALUES(?, ?, ?, ?)",
            )
            .bind(row.id)
            .bind(target)
            .bind(message)
            .bind(&now_text)
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            if let Some(item) = self.maintenance(row.id).await? {
                changed.push(item);
            }
        }
        Ok(changed)
    }

    pub async fn add_maintenance_update(
        &self,
        maintenance_id: i64,
        status: &str,
        message: &str,
    ) -> anyhow::Result<Option<MaintenanceView>> {
        let status = if MAINTENANCE_STATUSES.contains(&status) {
            status
        } else {
            "in_progress"
        };
        let now = now_iso();
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO maintenance_updates(maintenance_id, status, message, created_at) VALUES(?, ?, ?, ?)",
        )
        .bind(maintenance_id)
        .bind(status)
        .bind(message.trim())
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE maintenance SET status = ?, updated_at = ? WHERE id = ?")
            .bind(status)
            .bind(&now)
            .bind(maintenance_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        self.maintenance(maintenance_id).await
    }

    pub async fn update_maintenance(
        &self,
        id: i64,
        payload: MaintenancePayload,
    ) -> anyhow::Result<Option<MaintenanceView>> {
        let mut builder = QueryBuilder::<Sqlite>::new("UPDATE maintenance SET ");
        let mut separated = builder.separated(", ");
        if let Some(title) = payload.title {
            separated.push("title = ");
            separated.push_bind_unseparated(title.trim().to_string());
        }
        if let Some(summary) = payload.summary {
            separated.push("summary = ");
            separated.push_bind_unseparated(if summary.trim().is_empty() {
                None
            } else {
                Some(summary.trim().to_string())
            });
        }
        if let Some(start_at) = payload.start_at {
            let start = parse_iso(&start_at).ok_or_else(|| anyhow!("Invalid start time."))?;
            separated.push("start_at = ");
            separated.push_bind_unseparated(iso(&start));
        }
        if let Some(end_at) = payload.end_at {
            let end = parse_iso(&end_at).ok_or_else(|| anyhow!("Invalid end time."))?;
            separated.push("end_at = ");
            separated.push_bind_unseparated(iso(&end));
        }
        if let Some(status) = payload.status {
            separated.push("status = ");
            separated.push_bind_unseparated(status);
        }
        if let Some(affects_all) = payload.affects_all {
            separated.push("affects_all = ");
            separated.push_bind_unseparated(affects_all);
        }
        separated.push("updated_at = ");
        separated.push_bind_unseparated(now_iso());
        separated.push_unseparated(" WHERE id = ");
        separated.push_bind_unseparated(id);
        builder.build().execute(&self.pool).await?;
        if let Some(monitor_ids) = payload.monitor_ids {
            let mut tx = self.pool.begin().await?;
            sqlx::query("DELETE FROM maintenance_monitors WHERE maintenance_id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            for monitor_id in monitor_ids {
                sqlx::query(
                    "INSERT OR IGNORE INTO maintenance_monitors(maintenance_id, monitor_id) VALUES(?, ?)",
                )
                .bind(id)
                .bind(monitor_id)
                .execute(&mut *tx)
                .await?;
            }
            tx.commit().await?;
        }
        self.maintenance(id).await
    }

    pub async fn delete_maintenance(&self, id: i64) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM maintenance WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // ---------------------------------------------------------------- notifications
    async fn notification_monitors(&self, notification_id: i64) -> anyhow::Result<Vec<NamedRef>> {
        Ok(sqlx::query_as::<_, (i64, String)>(
            "SELECT m.id, m.name FROM monitor_notifications mn JOIN monitors m ON m.id = mn.monitor_id \
             WHERE mn.notification_id = ? ORDER BY m.name COLLATE NOCASE",
        )
        .bind(notification_id)
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .map(|(id, name)| NamedRef { id, name })
        .collect())
    }

    async fn hydrate_notification(&self, row: NotificationRow) -> anyhow::Result<NotificationView> {
        Ok(NotificationView {
            id: row.id,
            name: row.name,
            notification_type: row.notification_type,
            config: serde_json::from_str(&row.config_json).unwrap_or_else(|_| json!({})),
            events: serde_json::from_str(&row.events_json).unwrap_or_default(),
            active: row.active,
            include_subscribers: row.include_subscribers,
            last_sent_at: row.last_sent_at,
            last_error: row.last_error,
            created_at: row.created_at,
            updated_at: row.updated_at,
            monitors: self.notification_monitors(row.id).await?,
        })
    }

    pub async fn list_notifications(
        &self,
        active_only: bool,
    ) -> anyhow::Result<Vec<NotificationView>> {
        let sql = if active_only {
            "SELECT * FROM notifications WHERE active = 1 ORDER BY name COLLATE NOCASE"
        } else {
            "SELECT * FROM notifications ORDER BY name COLLATE NOCASE"
        };
        let rows = sqlx::query_as::<_, NotificationRow>(sql)
            .fetch_all(&self.pool)
            .await?;
        let mut result = Vec::with_capacity(rows.len());
        for row in rows {
            result.push(self.hydrate_notification(row).await?);
        }
        Ok(result)
    }

    pub async fn notification(&self, id: i64) -> anyhow::Result<Option<NotificationView>> {
        let Some(row) =
            sqlx::query_as::<_, NotificationRow>("SELECT * FROM notifications WHERE id = ?")
                .bind(id)
                .fetch_optional(&self.pool)
                .await?
        else {
            return Ok(None);
        };
        Ok(Some(self.hydrate_notification(row).await?))
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_notification(
        &self,
        name: &str,
        notification_type: &str,
        config: Value,
        events: &[String],
        active: bool,
        include_subscribers: bool,
        monitor_ids: &[i64],
    ) -> anyhow::Result<NotificationView> {
        if name.trim().is_empty() {
            bail!("Notification name is required.");
        }
        if !NOTIFICATION_TYPES.contains(&notification_type) {
            bail!("Unknown notification type.");
        }
        let now = now_iso();
        let mut tx = self.pool.begin().await?;
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO notifications(name, type, config_json, events_json, active, include_subscribers, \
             created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(name.trim())
        .bind(notification_type)
        .bind(serde_json::to_string(&config)?)
        .bind(serde_json::to_string(events)?)
        .bind(active)
        .bind(include_subscribers)
        .bind(&now)
        .bind(&now)
        .fetch_one(&mut *tx)
        .await?;
        for monitor_id in monitor_ids {
            sqlx::query(
                "INSERT OR IGNORE INTO monitor_notifications(monitor_id, notification_id) VALUES(?, ?)",
            )
            .bind(monitor_id)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        self.notification(id)
            .await?
            .ok_or_else(|| anyhow!("Notification was not created"))
    }

    pub async fn update_notification(
        &self,
        id: i64,
        payload: NotificationPayload,
    ) -> anyhow::Result<Option<NotificationView>> {
        let mut builder = QueryBuilder::<Sqlite>::new("UPDATE notifications SET ");
        let mut separated = builder.separated(", ");
        if let Some(name) = payload.name {
            separated.push("name = ");
            separated.push_bind_unseparated(name.trim().to_string());
        }
        if let Some(notification_type) = payload.notification_type {
            if !NOTIFICATION_TYPES.contains(&notification_type.as_str()) {
                bail!("Unknown notification type.");
            }
            separated.push("type = ");
            separated.push_bind_unseparated(notification_type);
        }
        if let Some(config) = payload.config {
            separated.push("config_json = ");
            separated.push_bind_unseparated(serde_json::to_string(&config)?);
        }
        if let Some(events) = payload.events {
            separated.push("events_json = ");
            separated.push_bind_unseparated(serde_json::to_string(&events)?);
        }
        if let Some(active) = payload.active {
            separated.push("active = ");
            separated.push_bind_unseparated(active);
        }
        if let Some(include_subscribers) = payload.include_subscribers {
            separated.push("include_subscribers = ");
            separated.push_bind_unseparated(include_subscribers);
        }
        separated.push("updated_at = ");
        separated.push_bind_unseparated(now_iso());
        separated.push_unseparated(" WHERE id = ");
        separated.push_bind_unseparated(id);
        builder.build().execute(&self.pool).await?;
        if let Some(monitor_ids) = payload.monitor_ids {
            let mut tx = self.pool.begin().await?;
            sqlx::query("DELETE FROM monitor_notifications WHERE notification_id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            for monitor_id in monitor_ids {
                sqlx::query(
                    "INSERT OR IGNORE INTO monitor_notifications(monitor_id, notification_id) VALUES(?, ?)",
                )
                .bind(monitor_id)
                .bind(id)
                .execute(&mut *tx)
                .await?;
            }
            tx.commit().await?;
        }
        self.notification(id).await
    }

    pub async fn delete_notification(&self, id: i64) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM notifications WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn notifications_for_monitor(
        &self,
        monitor_id: i64,
    ) -> anyhow::Result<Vec<NotificationView>> {
        let rows = sqlx::query_as::<_, NotificationRow>(
            "SELECT n.* FROM notifications n WHERE n.active = 1 AND (\
             NOT EXISTS (SELECT 1 FROM monitor_notifications mn WHERE mn.notification_id = n.id) OR \
             EXISTS (SELECT 1 FROM monitor_notifications mn WHERE mn.notification_id = n.id AND mn.monitor_id = ?)) \
             ORDER BY n.name COLLATE NOCASE",
        )
        .bind(monitor_id)
        .fetch_all(&self.pool)
        .await?;
        let mut result = Vec::with_capacity(rows.len());
        for row in rows {
            result.push(self.hydrate_notification(row).await?);
        }
        Ok(result)
    }

    pub async fn notifications_for_global(&self) -> anyhow::Result<Vec<NotificationView>> {
        let rows = sqlx::query_as::<_, NotificationRow>(
            "SELECT n.* FROM notifications n WHERE n.active = 1 AND \
             NOT EXISTS (SELECT 1 FROM monitor_notifications mn WHERE mn.notification_id = n.id) \
             ORDER BY n.name COLLATE NOCASE",
        )
        .fetch_all(&self.pool)
        .await?;
        let mut result = Vec::with_capacity(rows.len());
        for row in rows {
            result.push(self.hydrate_notification(row).await?);
        }
        Ok(result)
    }

    pub async fn log_notification(
        &self,
        notification_id: Option<i64>,
        event: &str,
        ok: bool,
        detail: &str,
    ) {
        let _ = sqlx::query(
            "INSERT INTO notification_logs(notification_id, event, ok, detail, created_at) VALUES(?, ?, ?, ?, ?)",
        )
        .bind(notification_id)
        .bind(event)
        .bind(ok)
        .bind(truncate(detail, 2000))
        .bind(now_iso())
        .execute(&self.pool)
        .await;
    }

    pub async fn mark_notification_result(&self, id: i64, ok: bool, detail: &str) {
        if ok {
            let _ = sqlx::query(
                "UPDATE notifications SET last_sent_at = ?, last_error = NULL WHERE id = ?",
            )
            .bind(now_iso())
            .bind(id)
            .execute(&self.pool)
            .await;
        } else {
            let _ = sqlx::query("UPDATE notifications SET last_error = ? WHERE id = ?")
                .bind(truncate(detail, 1000))
                .bind(id)
                .execute(&self.pool)
                .await;
        }
    }

    // ---------------------------------------------------------------- subscribers
    pub async fn add_subscriber(&self, email: &str) -> anyhow::Result<(Subscriber, bool)> {
        let email = email.trim().to_ascii_lowercase();
        if let Some(existing) =
            sqlx::query_as::<_, Subscriber>("SELECT * FROM subscribers WHERE email = ?")
                .bind(&email)
                .fetch_optional(&self.pool)
                .await?
        {
            if !existing.active {
                let token = random_token(24);
                sqlx::query(
                    "UPDATE subscribers SET active = 1, token = ?, created_at = ? WHERE id = ?",
                )
                .bind(&token)
                .bind(now_iso())
                .bind(existing.id)
                .execute(&self.pool)
                .await?;
                let refreshed =
                    sqlx::query_as::<_, Subscriber>("SELECT * FROM subscribers WHERE id = ?")
                        .bind(existing.id)
                        .fetch_one(&self.pool)
                        .await?;
                return Ok((refreshed, true));
            }
            return Ok((existing, true));
        }
        let token = random_token(24);
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO subscribers(email, token, active, created_at) VALUES(?, ?, 1, ?) RETURNING id",
        )
        .bind(&email)
        .bind(&token)
        .bind(now_iso())
        .fetch_one(&self.pool)
        .await?;
        let subscriber = sqlx::query_as::<_, Subscriber>("SELECT * FROM subscribers WHERE id = ?")
            .bind(id)
            .fetch_one(&self.pool)
            .await?;
        Ok((subscriber, false))
    }

    pub async fn unsubscribe(&self, token: &str) -> anyhow::Result<bool> {
        let result = sqlx::query("UPDATE subscribers SET active = 0 WHERE token = ?")
            .bind(token)
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn list_subscribers(&self) -> anyhow::Result<Vec<Subscriber>> {
        Ok(
            sqlx::query_as::<_, Subscriber>("SELECT * FROM subscribers ORDER BY created_at DESC")
                .fetch_all(&self.pool)
                .await?,
        )
    }

    pub async fn delete_subscriber(&self, id: i64) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM subscribers WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn active_subscriber_emails(&self) -> anyhow::Result<Vec<String>> {
        Ok(
            sqlx::query_scalar("SELECT email FROM subscribers WHERE active = 1")
                .fetch_all(&self.pool)
                .await?,
        )
    }

    pub async fn subscriber_count(&self) -> anyhow::Result<i64> {
        let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM subscribers WHERE active = 1")
            .fetch_one(&self.pool)
            .await?;
        Ok(count)
    }

    // ---------------------------------------------------------------- aggregates
    pub async fn dashboard_stats(&self) -> anyhow::Result<DashboardStats> {
        let monitors = self.list_monitors(true).await?;
        let mut counts = StatusCounts {
            total: 0,
            up: 0,
            down: 0,
            degraded: 0,
            maintenance: 0,
            paused: 0,
            pending: 0,
        };
        let maintenance = self.maintenance_map().await?;
        for monitor in &monitors {
            counts.total += 1;
            if !monitor.active {
                counts.paused += 1;
            } else if maintenance.contains_key(&monitor.id) {
                counts.maintenance += 1;
            } else {
                match monitor.last_status.as_str() {
                    "up" => counts.up += 1,
                    "down" => counts.down += 1,
                    "degraded" => counts.degraded += 1,
                    _ => counts.pending += 1,
                }
            }
        }
        let since = iso(&(Utc::now() - ChronoDuration::hours(1)));
        let average: (Option<f64>,) = sqlx::query_as(
            "SELECT AVG(response_ms) FROM checks WHERE checked_at >= ? AND response_ms IS NOT NULL",
        )
        .bind(since)
        .fetch_one(&self.pool)
        .await?;
        Ok(DashboardStats {
            monitors: counts,
            active_incidents: self.count_incidents(Some("active")).await?,
            subscribers: self.subscriber_count().await?,
            avg_response_ms: average.0.map(|value| (value * 10.0).round() / 10.0),
        })
    }

    pub async fn recent_history(&self, limit: i64) -> anyhow::Result<Vec<HistoryItem>> {
        let incidents = self.list_incidents(None, 12, 0, "", true).await?;
        let maintenance = self.list_maintenance(None, 12, 0, "").await?;
        let mut items: Vec<HistoryItem> = incidents
            .into_iter()
            .map(|incident| HistoryItem {
                kind: "incident".to_string(),
                date: incident.started_at.clone(),
                incident: Some(incident),
                maintenance: None,
            })
            .collect();
        items.extend(maintenance.into_iter().map(|item| HistoryItem {
            kind: "maintenance".to_string(),
            date: item.start_at.clone(),
            incident: None,
            maintenance: Some(item),
        }));
        items.sort_by(|a, b| b.date.cmp(&a.date));
        items.truncate(limit.max(1) as usize);
        Ok(items)
    }

    pub async fn history(
        &self,
        kind: &str,
        search: &str,
        limit: i64,
        offset: i64,
    ) -> anyhow::Result<Vec<HistoryItem>> {
        let mut items = Vec::new();
        if kind == "all" || kind == "incident" {
            items.extend(
                self.list_incidents(None, limit, offset, search, true)
                    .await?
                    .into_iter()
                    .map(|incident| HistoryItem {
                        kind: "incident".to_string(),
                        date: incident.started_at.clone(),
                        incident: Some(incident),
                        maintenance: None,
                    }),
            );
        }
        if kind == "all" || kind == "maintenance" {
            items.extend(
                self.list_maintenance(None, limit, offset, search)
                    .await?
                    .into_iter()
                    .map(|item| HistoryItem {
                        kind: "maintenance".to_string(),
                        date: item.start_at.clone(),
                        incident: None,
                        maintenance: Some(item),
                    }),
            );
        }
        items.sort_by(|a, b| b.date.cmp(&a.date));
        items.truncate(limit.max(1) as usize);
        Ok(items)
    }

    pub async fn prune(
        &self,
        check_days: i64,
        incident_days: i64,
        log_days: i64,
    ) -> anyhow::Result<HashMap<String, u64>> {
        let now = Utc::now();
        let checks_before = iso(&(now - ChronoDuration::days(check_days.max(7))));
        let stats_before = (now - ChronoDuration::days(check_days.max(120) + 30))
            .format("%Y-%m-%d")
            .to_string();
        let incidents_before = iso(&(now - ChronoDuration::days(incident_days.max(30))));
        let logs_before = iso(&(now - ChronoDuration::days(log_days.max(7))));
        let checks = sqlx::query("DELETE FROM checks WHERE checked_at < ?")
            .bind(&checks_before)
            .execute(&self.pool)
            .await?
            .rows_affected();
        let stats = sqlx::query("DELETE FROM daily_stats WHERE day < ?")
            .bind(&stats_before)
            .execute(&self.pool)
            .await?
            .rows_affected();
        let incidents =
            sqlx::query("DELETE FROM incidents WHERE status = 'resolved' AND started_at < ?")
                .bind(&incidents_before)
                .execute(&self.pool)
                .await?
                .rows_affected();
        sqlx::query("DELETE FROM notification_logs WHERE created_at < ?")
            .bind(&logs_before)
            .execute(&self.pool)
            .await?;
        self.cleanup_sessions().await?;
        Ok(HashMap::from([
            ("checks".to_string(), checks),
            ("daily_stats".to_string(), stats),
            ("incidents".to_string(), incidents),
        ]))
    }
}

impl MonitorConfig {
    #[allow(clippy::collapsible_match)]
    async fn from_payload(
        payload: MonitorPayload,
        existing: Option<&Monitor>,
        store: &Store,
    ) -> anyhow::Result<Self> {
        let monitor_type = payload
            .monitor_type
            .clone()
            .or_else(|| existing.map(|m| m.monitor_type.clone()))
            .unwrap_or_else(|| "http".to_string());
        if !MONITOR_TYPES.contains(&monitor_type.as_str()) {
            bail!("Unknown monitor type.");
        }
        let name = payload
            .name
            .clone()
            .or_else(|| existing.map(|m| m.name.clone()))
            .unwrap_or_default();
        if name.trim().is_empty() {
            bail!("Monitor name is required.");
        }
        let description = match payload.description.clone() {
            Some(value) => {
                if value.trim().is_empty() {
                    None
                } else {
                    Some(value.trim().to_string())
                }
            }
            None => existing.and_then(|m| m.description.clone()),
        };
        let mut group_id = payload
            .group_id
            .or_else(|| existing.and_then(|m| m.group_id));
        if group_id == Some(0) {
            group_id = None;
        }
        if let Some(id) = group_id {
            if store.group(id).await?.is_none() {
                bail!("Selected group does not exist.");
            }
        }
        let url = match payload.url.clone() {
            Some(value) => {
                if value.trim().is_empty() {
                    None
                } else {
                    Some(value.trim().to_string())
                }
            }
            None => existing.and_then(|m| m.url.clone()),
        };
        let hostname = match payload.hostname.clone() {
            Some(value) => {
                if value.trim().is_empty() {
                    None
                } else {
                    Some(value.trim().to_string())
                }
            }
            None => existing.and_then(|m| m.hostname.clone()),
        };
        let port = payload.port.or_else(|| existing.and_then(|m| m.port));
        let method = payload
            .method
            .clone()
            .or_else(|| existing.map(|m| m.method.clone()))
            .unwrap_or_else(|| "GET".to_string())
            .trim()
            .to_ascii_uppercase();
        if !["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"].contains(&method.as_str())
        {
            bail!("Unsupported HTTP method.");
        }
        let accepted_status_codes = payload
            .accepted_status_codes
            .clone()
            .or_else(|| existing.map(|m| m.accepted_status_codes.clone()))
            .unwrap_or_else(|| "200-299".to_string());
        crate::checks::parse_accepted_codes(&accepted_status_codes)?;
        let keyword = match payload.keyword.clone() {
            Some(value) => {
                if value.trim().is_empty() {
                    None
                } else {
                    Some(value.trim().to_string())
                }
            }
            None => existing.and_then(|m| m.keyword.clone()),
        };
        let keyword_type = payload
            .keyword_type
            .clone()
            .or_else(|| existing.map(|m| m.keyword_type.clone()))
            .unwrap_or_else(|| "contains".to_string());
        if !matches!(keyword_type.as_str(), "contains" | "not_contains") {
            bail!("Keyword condition must be contains or not_contains.");
        }
        let dns_record_type = payload
            .dns_record_type
            .clone()
            .or_else(|| existing.map(|m| m.dns_record_type.clone()))
            .unwrap_or_else(|| "A".to_string())
            .to_ascii_uppercase();
        if !["A", "AAAA", "CNAME", "MX", "TXT", "NS", "SRV"].contains(&dns_record_type.as_str()) {
            bail!("Unsupported DNS record type.");
        }
        let headers_json = match payload.headers_json.clone() {
            Some(value) => {
                if value.trim().is_empty() {
                    None
                } else {
                    let parsed: Value = serde_json::from_str(&value)
                        .context("Custom headers must be a valid JSON object.")?;
                    if !parsed.is_object() {
                        bail!("Custom headers must be a JSON object.");
                    }
                    Some(serde_json::to_string(&parsed)?)
                }
            }
            None => existing.and_then(|m| m.headers_json.clone()),
        };
        let body = match payload.body.clone() {
            Some(value) => {
                if value.is_empty() {
                    None
                } else {
                    Some(value)
                }
            }
            None => existing.and_then(|m| m.body.clone()),
        };
        let interval_seconds = payload
            .interval_seconds
            .or_else(|| existing.map(|m| m.interval_seconds))
            .unwrap_or(60)
            .clamp(10, 86_400);
        let timeout_seconds = payload
            .timeout_seconds
            .or_else(|| existing.map(|m| m.timeout_seconds))
            .unwrap_or(10.0)
            .clamp(1.0, 120.0);
        let retries = payload
            .retries
            .or_else(|| existing.map(|m| m.retries))
            .unwrap_or(0)
            .clamp(0, 10);
        let retry_interval_seconds = payload
            .retry_interval_seconds
            .or_else(|| existing.map(|m| m.retry_interval_seconds))
            .unwrap_or(30)
            .clamp(10, 3600);
        let slow_threshold_ms = payload
            .slow_threshold_ms
            .or_else(|| existing.and_then(|m| m.slow_threshold_ms))
            .filter(|value| *value > 0);
        let ssl_warning_days = payload
            .ssl_warning_days
            .or_else(|| existing.map(|m| m.ssl_warning_days))
            .unwrap_or(14)
            .clamp(1, 365);
        let active = payload
            .active
            .or_else(|| existing.map(|m| m.active))
            .unwrap_or(true);
        let sort_order = payload
            .sort_order
            .or_else(|| existing.map(|m| m.sort_order))
            .unwrap_or(0);
        let push_grace_seconds = payload
            .push_grace_seconds
            .or_else(|| existing.map(|m| m.push_grace_seconds))
            .unwrap_or(60)
            .clamp(0, 86_400);
        let manual_status = payload
            .manual_status
            .clone()
            .or_else(|| existing.map(|m| m.manual_status.clone()))
            .unwrap_or_else(|| "up".to_string());
        if !matches!(manual_status.as_str(), "up" | "down" | "degraded") {
            bail!("Invalid manual status.");
        }

        match monitor_type.as_str() {
            "http" | "keyword" => {
                let target = url
                    .as_deref()
                    .ok_or_else(|| anyhow!("A URL is required."))?;
                let parsed = Url::parse(target).map_err(|_| anyhow!("Enter a valid URL."))?;
                if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
                    bail!("URL must start with http:// or https://.");
                }
                if monitor_type == "keyword" && keyword.is_none() {
                    bail!("Keyword monitors need a keyword to look for.");
                }
            }
            "tcp" => {
                let host = hostname.as_deref().unwrap_or("").trim();
                if host.is_empty() || host.starts_with('-') || host.chars().any(char::is_whitespace)
                {
                    bail!("A valid hostname is required for TCP monitors.");
                }
                if !port.is_some_and(|port| (1..=65535).contains(&port)) {
                    bail!("A valid TCP port is required.");
                }
            }
            "ping" | "dns" => {
                let host = hostname.as_deref().unwrap_or("").trim();
                if host.is_empty() || host.starts_with('-') || host.chars().any(char::is_whitespace)
                {
                    bail!("A valid hostname is required for this monitor.");
                }
            }
            _ => {}
        }

        Ok(Self {
            name: name.trim().to_string(),
            description,
            monitor_type,
            group_id,
            url,
            hostname,
            port,
            method,
            accepted_status_codes,
            keyword,
            keyword_type,
            keyword_case_sensitive: payload
                .keyword_case_sensitive
                .or_else(|| existing.map(|m| m.keyword_case_sensitive))
                .unwrap_or(false),
            dns_record_type,
            dns_resolver: match payload.dns_resolver.clone() {
                Some(value) => {
                    if value.trim().is_empty() {
                        None
                    } else {
                        Some(value.trim().to_string())
                    }
                }
                None => existing.and_then(|m| m.dns_resolver.clone()),
            },
            headers_json,
            body,
            ignore_tls: payload
                .ignore_tls
                .or_else(|| existing.map(|m| m.ignore_tls))
                .unwrap_or(false),
            follow_redirects: payload
                .follow_redirects
                .or_else(|| existing.map(|m| m.follow_redirects))
                .unwrap_or(true),
            interval_seconds,
            timeout_seconds,
            retries,
            retry_interval_seconds,
            slow_threshold_ms,
            ssl_warning_days,
            active,
            sort_order,
            push_grace_seconds,
            manual_status,
        })
    }
}

fn normalize_accent(value: &str) -> anyhow::Result<String> {
    let value = value.trim();
    if value.len() == 7
        && value.starts_with('#')
        && value[1..].chars().all(|ch| ch.is_ascii_hexdigit())
    {
        Ok(value.to_ascii_lowercase())
    } else {
        bail!("Accent colour must be a hex value such as #10b981.");
    }
}

fn is_http_url(value: &str) -> bool {
    Url::parse(value.trim())
        .map(|url| matches!(url.scheme(), "http" | "https"))
        .unwrap_or(false)
}

pub fn init_duration() -> Duration {
    Duration::from_secs(1)
}
