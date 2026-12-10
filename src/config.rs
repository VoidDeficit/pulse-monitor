use std::env;
use std::path::PathBuf;

use anyhow::{Context, bail};

use crate::security::random_token;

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
    pub setup_token: String,
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let _ = dotenvy::dotenv();
        let data_dir =
            PathBuf::from(env::var("PULSE_DATA_DIR").unwrap_or_else(|_| "./data".to_string()));
        std::fs::create_dir_all(&data_dir)
            .with_context(|| format!("Could not create data directory {}", data_dir.display()))?;
        let database_path = data_dir.join("pulse.db");
        let database_url = match env::var("PULSE_DATABASE_URL")
            .ok()
            .filter(|value| !value.trim().is_empty())
        {
            Some(value) => {
                if !value.starts_with("sqlite:") {
                    bail!("PULSE_DATABASE_URL must be a SQLite URL (sqlite:...)");
                }
                value
            }
            None => format!(
                "sqlite://{}?mode=rwc",
                encode_sqlite_path(&database_path.to_string_lossy())
            ),
        };
        let port = match env::var("PULSE_PORT")
            .ok()
            .filter(|value| !value.trim().is_empty())
        {
            Some(value) => {
                let parsed: u16 = value
                    .trim()
                    .parse()
                    .with_context(|| format!("PULSE_PORT must be a number, got '{value}'"))?;
                if parsed == 0 {
                    bail!("PULSE_PORT must be between 1 and 65535");
                }
                parsed
            }
            None => 3001,
        };
        let workers = match env::var("PULSE_WORKERS")
            .ok()
            .filter(|value| !value.trim().is_empty())
        {
            Some(value) => {
                let parsed: usize = value
                    .trim()
                    .parse()
                    .with_context(|| format!("PULSE_WORKERS must be a number, got '{value}'"))?;
                if !(1..=1024).contains(&parsed) {
                    bail!("PULSE_WORKERS must be between 1 and 1024");
                }
                parsed
            }
            None => 16,
        };
        let setup_token = env::var("PULSE_SETUP_TOKEN")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| random_token(24));
        Ok(Self {
            host: env::var("PULSE_HOST").unwrap_or_else(|_| "0.0.0.0".to_string()),
            port,
            data_dir,
            database_url,
            secure_cookies: env_bool("PULSE_SECURE_COOKIES", false)?,
            trust_proxy: env_bool("PULSE_TRUST_PROXY", false)?,
            scheduler_enabled: !env_bool("PULSE_DISABLE_SCHEDULER", false)?,
            workers,
            log_filter: env::var("PULSE_LOG")
                .unwrap_or_else(|_| "pulse_monitor=info,tower_http=warn,sqlx=warn".to_string()),
            base_url: env::var("PULSE_BASE_URL").unwrap_or_default(),
            setup_token,
        })
    }
}

fn env_bool(key: &str, default: bool) -> anyhow::Result<bool> {
    let Ok(value) = env::var(key) else {
        return Ok(default);
    };
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        "" => Ok(default),
        other => bail!("{key} must be true/false, got '{other}'"),
    }
}

fn encode_sqlite_path(path: &str) -> String {
    path.replace('%', "%25")
        .replace('?', "%3F")
        .replace('#', "%23")
}
