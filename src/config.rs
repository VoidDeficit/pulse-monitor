use std::env;
use std::path::PathBuf;

use anyhow::Context;

#[derive(Debug, Clone)]
pub struct Config {
    pub host: String,
    pub port: u16,
    pub data_dir: PathBuf,
    pub database_url: String,
    pub secure_cookies: bool,
    pub trust_proxy: bool,
    pub scheduler_enabled: bool,
    pub workers: usize,
    pub log_filter: String,
    pub base_url: String,
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let _ = dotenvy::dotenv();
        let data_dir =
            PathBuf::from(env::var("PULSE_DATA_DIR").unwrap_or_else(|_| "./data".to_string()));
        std::fs::create_dir_all(&data_dir)
            .with_context(|| format!("Could not create data directory {}", data_dir.display()))?;
        let database_path = data_dir.join("pulse.db");
        let database_url = env::var("PULSE_DATABASE_URL")
            .unwrap_or_else(|_| format!("sqlite://{}?mode=rwc", database_path.to_string_lossy()));
        Ok(Self {
            host: env::var("PULSE_HOST").unwrap_or_else(|_| "0.0.0.0".to_string()),
            port: env::var("PULSE_PORT")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(3001),
            data_dir,
            database_url,
            secure_cookies: env_bool("PULSE_SECURE_COOKIES", false),
            trust_proxy: env_bool("PULSE_TRUST_PROXY", false),
            scheduler_enabled: !env_bool("PULSE_DISABLE_SCHEDULER", false),
            workers: env::var("PULSE_WORKERS")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(16),
            log_filter: env::var("PULSE_LOG")
                .unwrap_or_else(|_| "pulse_monitor=info,tower_http=warn,sqlx=warn".to_string()),
            base_url: env::var("PULSE_BASE_URL").unwrap_or_default(),
        })
    }
}

fn env_bool(key: &str, default: bool) -> bool {
    env::var(key)
        .map(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(default)
}
