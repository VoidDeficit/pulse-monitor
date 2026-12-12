use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::FromRow;

pub const MONITOR_TYPES: &[&str] = &[
    "http", "keyword", "tcp", "udp", "ping", "dns", "gamedig", "push", "manual",
];
pub const INCIDENT_STATUSES: &[&str] = &["investigating", "identified", "monitoring", "resolved"];
pub const INCIDENT_SEVERITIES: &[&str] = &["minor", "major", "critical"];
pub const MAINTENANCE_STATUSES: &[&str] = &["scheduled", "in_progress", "completed"];
pub const NOTIFICATION_TYPES: &[&str] =
    &["webhook", "discord", "slack", "telegram", "smtp", "ntfy"];
pub const NOTIFICATION_EVENTS: &[&str] =
    &["down", "up", "degraded", "incident", "maintenance", "ssl"];

pub const DEFAULT_STATUS_PAGE: &str = r##"{
  "title": "Pulse",
  "description": "Live service status, uptime and incident history.",
  "logo_url": "",
  "accent": "#10b981",
  "theme": "system",
  "show_hero": true,
  "show_uptime_bars": true,
  "show_response_time": true,
  "show_history": true,
  "show_subscribe": true,
  "show_powered_by": true,
  "footer_text": "",
  "footer_links": []
}"##;

pub const DEFAULT_APP_SETTINGS: &str = r##"{
  "base_url": "",
  "check_retention_days": 180,
  "incident_retention_days": 730,
  "timezone": "UTC"
}"##;

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct User {
    pub id: i64,
    pub username: String,
    #[serde(skip_serializing)]
    pub password_hash: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct SessionInfo {
    pub user_id: i64,
    pub username: String,
    pub csrf_token: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Group {
    pub id: i64,
    pub name: String,
    pub description: Option<String>,
    pub sort_order: i64,
    pub collapsed: bool,
    pub created_at: String,
    #[sqlx(default)]
    pub monitor_count: i64,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Monitor {
    pub id: i64,
    pub name: String,
    pub description: Option<String>,
    #[sqlx(rename = "type")]
    #[serde(rename = "type")]
    pub monitor_type: String,
    pub group_id: Option<i64>,
    pub url: Option<String>,
    pub hostname: Option<String>,
    pub port: Option<i64>,
    pub method: String,
    pub accepted_status_codes: String,
    pub keyword: Option<String>,
    pub keyword_type: String,
    pub keyword_case_sensitive: bool,
    pub dns_record_type: String,
    pub dns_resolver: Option<String>,
    pub game_key: Option<String>,
    pub udp_payload: Option<String>,
    pub udp_expect_response: bool,
    pub headers_json: Option<String>,
    pub body: Option<String>,
    pub ignore_tls: bool,
    pub follow_redirects: bool,
    pub interval_seconds: i64,
    pub timeout_seconds: f64,
    pub retries: i64,
    pub retry_interval_seconds: i64,
    pub slow_threshold_ms: Option<i64>,
    pub ssl_warning_days: i64,
    pub active: bool,
    pub sort_order: i64,
    pub push_token: Option<String>,
    pub push_grace_seconds: i64,
    pub manual_status: String,
    pub last_status: String,
    pub last_checked_at: Option<String>,
    pub last_response_ms: Option<f64>,
    pub last_status_code: Option<i64>,
    pub last_message: Option<String>,
    pub consecutive_failures: i64,
    pub ssl_expiry: Option<String>,
    pub ssl_checked_at: Option<String>,
    pub ssl_alerted_at: Option<String>,
    pub last_push_at: Option<String>,
    pub next_check_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    #[sqlx(default)]
    pub group_name: Option<String>,
    #[sqlx(default)]
    pub group_sort_order: Option<i64>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Check {
    pub id: i64,
    pub monitor_id: i64,
    pub status: String,
    pub response_ms: Option<f64>,
    pub status_code: Option<i64>,
    pub message: Option<String>,
    pub checked_at: String,
    pub in_maintenance: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct IncidentView {
    pub id: i64,
    pub title: String,
    pub summary: Option<String>,
    pub severity: String,
    pub status: String,
    pub auto: bool,
    pub monitor_id: Option<i64>,
    pub started_at: String,
    pub resolved_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub duration_seconds: i64,
    pub is_active: bool,
    pub monitors: Vec<NamedRef>,
    pub updates: Vec<IncidentUpdate>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct IncidentUpdate {
    pub id: i64,
    pub incident_id: i64,
    pub status: String,
    pub message: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct MaintenanceView {
    pub id: i64,
    pub title: String,
    pub summary: Option<String>,
    pub start_at: String,
    pub end_at: String,
    pub status: String,
    pub effective_status: String,
    pub affects_all: bool,
    pub hide_monitors: bool,
    pub created_at: String,
    pub updated_at: String,
    pub is_active: bool,
    pub monitors: Vec<NamedRef>,
    pub updates: Vec<MaintenanceUpdate>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct MaintenanceUpdate {
    pub id: i64,
    pub maintenance_id: i64,
    pub status: String,
    pub message: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct NamedRef {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct NotificationView {
    pub id: i64,
    pub name: String,
    #[serde(rename = "type")]
    pub notification_type: String,
    pub config: Value,
    pub events: Vec<String>,
    pub active: bool,
    pub global: bool,
    pub include_subscribers: bool,
    pub last_sent_at: Option<String>,
    pub last_error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub monitors: Vec<NamedRef>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Subscriber {
    pub id: i64,
    pub email: String,
    #[serde(skip_serializing)]
    pub token: String,
    pub active: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Announcement {
    pub id: i64,
    pub title: String,
    pub body: String,
    pub published: bool,
    pub pinned: bool,
    pub published_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Deserialize)]
pub struct AnnouncementPayload {
    pub title: Option<String>,
    pub body: Option<String>,
    pub published: Option<bool>,
    pub pinned: Option<bool>,
}

#[derive(Debug, Clone, FromRow)]
pub struct BrandLogo {
    pub id: i64,
    pub content_type: String,
    pub bytes: Vec<u8>,
    pub etag: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct StatusCounts {
    pub total: i64,
    pub up: i64,
    pub down: i64,
    pub degraded: i64,
    pub maintenance: i64,
    pub paused: i64,
    pub pending: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Bar {
    pub date: String,
    pub percentage: Option<f64>,
    pub avg_response_ms: Option<f64>,
    pub count: i64,
    pub up_count: i64,
    pub down_count: i64,
    pub degraded_count: i64,
    pub maintenance_count: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct MonitorView {
    pub id: i64,
    pub name: String,
    pub description: String,
    #[serde(rename = "type")]
    pub monitor_type: String,
    pub status: String,
    pub response_ms: Option<f64>,
    pub last_checked_at: Option<String>,
    pub interval_seconds: i64,
    pub ssl_expiry: Option<String>,
    pub uptime_24h: Option<f64>,
    pub uptime_7d: Option<f64>,
    pub uptime_30d: Option<f64>,
    pub uptime_90d: Option<f64>,
    pub history: Vec<Bar>,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct GroupView {
    pub id: Option<i64>,
    pub name: String,
    pub description: Option<String>,
    pub status: String,
    pub uptime_90d: Option<f64>,
    pub history: Vec<Bar>,
    pub monitor_count: usize,
    pub monitors: Vec<MonitorView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StatusPageConfig {
    pub title: String,
    pub description: String,
    pub logo_url: String,
    pub accent: String,
    pub theme: String,
    pub show_hero: bool,
    pub show_uptime_bars: bool,
    pub show_response_time: bool,
    pub show_history: bool,
    pub show_subscribe: bool,
    pub show_powered_by: bool,
    pub footer_text: String,
    pub footer_links: Vec<FooterLink>,
}

impl Default for StatusPageConfig {
    fn default() -> Self {
        Self {
            title: "Pulse".to_string(),
            description: "Live service status, uptime and incident history.".to_string(),
            logo_url: String::new(),
            accent: "#10b981".to_string(),
            theme: "system".to_string(),
            show_hero: true,
            show_uptime_bars: true,
            show_response_time: true,
            show_history: true,
            show_subscribe: true,
            show_powered_by: true,
            footer_text: String::new(),
            footer_links: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub base_url: String,
    pub check_retention_days: i64,
    pub incident_retention_days: i64,
    pub timezone: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            base_url: String::new(),
            check_retention_days: 180,
            incident_retention_days: 730,
            timezone: "UTC".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PublicSettings {
    pub title: String,
    pub description: String,
    pub logo_url: String,
    pub accent: String,
    pub theme: String,
    pub show_hero: bool,
    pub show_uptime_bars: bool,
    pub show_response_time: bool,
    pub show_history: bool,
    pub show_subscribe: bool,
    pub show_powered_by: bool,
    pub footer_text: String,
    pub footer_links: Vec<FooterLink>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FooterLink {
    pub label: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct StatusSnapshot {
    pub overall: String,
    pub headline: String,
    pub description: String,
    pub updated_at: String,
    pub counts: StatusCounts,
    pub groups: Vec<GroupView>,
    pub incidents: Vec<IncidentView>,
    pub maintenances: Vec<MaintenanceView>,
    pub settings: PublicSettings,
}

#[derive(Debug, Clone, Serialize)]
pub struct MonitorDetail {
    pub monitor: MonitorView,
    pub recent_checks: Vec<Check>,
    pub ssl_expiry: Option<String>,
    pub ssl_days_left: Option<i64>,
    pub last_message: Option<String>,
    pub last_status_code: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HistoryItem {
    pub kind: String,
    pub date: String,
    pub incident: Option<IncidentView>,
    pub maintenance: Option<MaintenanceView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DashboardStats {
    pub monitors: StatusCounts,
    pub active_incidents: i64,
    pub subscribers: i64,
    pub avg_response_ms: Option<f64>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct AdminUser {
    pub id: i64,
    pub username: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonitorPayload {
    pub name: Option<String>,
    pub description: Option<String>,
    #[serde(rename = "type")]
    pub monitor_type: Option<String>,
    pub group_id: Option<i64>,
    pub url: Option<String>,
    pub hostname: Option<String>,
    pub port: Option<i64>,
    pub method: Option<String>,
    pub accepted_status_codes: Option<String>,
    pub keyword: Option<String>,
    pub keyword_type: Option<String>,
    pub keyword_case_sensitive: Option<bool>,
    pub dns_record_type: Option<String>,
    pub dns_resolver: Option<String>,
    pub game_key: Option<String>,
    pub udp_payload: Option<String>,
    pub udp_expect_response: Option<bool>,
    pub headers_json: Option<String>,
    pub body: Option<String>,
    pub ignore_tls: Option<bool>,
    pub follow_redirects: Option<bool>,
    pub interval_seconds: Option<i64>,
    pub timeout_seconds: Option<f64>,
    pub retries: Option<i64>,
    pub retry_interval_seconds: Option<i64>,
    pub slow_threshold_ms: Option<i64>,
    pub ssl_warning_days: Option<i64>,
    pub active: Option<bool>,
    pub sort_order: Option<i64>,
    pub push_grace_seconds: Option<i64>,
    pub manual_status: Option<String>,
    pub notification_ids: Option<Vec<i64>>,
}

#[derive(Debug, Deserialize)]
pub struct GroupPayload {
    pub name: Option<String>,
    pub description: Option<String>,
    pub sort_order: Option<i64>,
    pub collapsed: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct IncidentPayload {
    pub title: Option<String>,
    pub summary: Option<String>,
    pub severity: Option<String>,
    pub status: Option<String>,
    pub monitor_ids: Option<Vec<i64>>,
    pub message: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct IncidentUpdatePayload {
    pub status: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct MaintenancePayload {
    pub title: Option<String>,
    pub summary: Option<String>,
    pub start_at: Option<String>,
    pub end_at: Option<String>,
    pub status: Option<String>,
    pub affects_all: Option<bool>,
    pub hide_monitors: Option<bool>,
    pub monitor_ids: Option<Vec<i64>>,
    pub message: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct NotificationPayload {
    pub name: Option<String>,
    #[serde(rename = "type")]
    pub notification_type: Option<String>,
    pub config: Option<Value>,
    pub events: Option<Vec<String>>,
    pub active: Option<bool>,
    pub all_monitors: Option<bool>,
    pub include_subscribers: Option<bool>,
    pub monitor_ids: Option<Vec<i64>>,
}

#[derive(Debug, Default, Deserialize)]
pub struct StatusPagePayload {
    pub title: Option<String>,
    pub description: Option<String>,
    pub logo_url: Option<String>,
    pub accent: Option<String>,
    pub theme: Option<String>,
    pub show_hero: Option<bool>,
    pub show_uptime_bars: Option<bool>,
    pub show_response_time: Option<bool>,
    pub show_history: Option<bool>,
    pub show_subscribe: Option<bool>,
    pub show_powered_by: Option<bool>,
    pub footer_text: Option<String>,
    pub footer_links: Option<Vec<FooterLink>>,
}

#[derive(Debug, Deserialize)]
pub struct AppSettingsPayload {
    pub base_url: Option<String>,
    pub check_retention_days: Option<i64>,
    pub incident_retention_days: Option<i64>,
    pub timezone: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct LoginForm {
    pub username: String,
    pub password: String,
    #[serde(default)]
    pub next: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SetupForm {
    pub site_title: String,
    pub username: String,
    pub password: String,
    pub password_confirm: String,
    #[serde(default)]
    pub setup_token: String,
}
