use std::str::FromStr;
use std::time::Duration;

use anyhow::Context;
use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};

use crate::config::Config;
use crate::models::{DEFAULT_APP_SETTINGS, DEFAULT_STATUS_PAGE};

pub async fn connect(config: &Config) -> anyhow::Result<SqlitePool> {
    let options = SqliteConnectOptions::from_str(&config.database_url)
        .with_context(|| format!("Invalid SQLite URL: {}", config.database_url))?
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(30));
    let pool = SqlitePoolOptions::new()
        .max_connections(12)
        .acquire_timeout(Duration::from_secs(30))
        .connect_with(options)
        .await
        .context("Could not connect to SQLite")?;
    sqlx::raw_sql(include_str!("../migrations/0001_init.sql"))
        .execute(&pool)
        .await
        .context("Could not initialise the database schema")?;
    sqlx::query("INSERT OR IGNORE INTO settings(key, value) VALUES(?, ?)")
        .bind("status_page")
        .bind(DEFAULT_STATUS_PAGE)
        .execute(&pool)
        .await?;
    sqlx::query("INSERT OR IGNORE INTO settings(key, value) VALUES(?, ?)")
        .bind("app")
        .bind(DEFAULT_APP_SETTINGS)
        .execute(&pool)
        .await?;
    sqlx::query("INSERT OR IGNORE INTO settings(key, value) VALUES(?, ?)")
        .bind("setup_complete")
        .bind("false")
        .execute(&pool)
        .await?;
    sqlx::query(
        "UPDATE monitors SET last_status = manual_status \
         WHERE type = 'manual' AND last_status = 'pending'",
    )
    .execute(&pool)
    .await?;
    ensure_column(
        &pool,
        "notifications",
        "global",
        "global INTEGER NOT NULL DEFAULT 1",
    )
    .await?;
    ensure_column(&pool, "monitors", "game_key", "game_key TEXT").await?;
    ensure_column(&pool, "monitors", "udp_payload", "udp_payload TEXT").await?;
    ensure_column(
        &pool,
        "monitors",
        "udp_expect_response",
        "udp_expect_response INTEGER NOT NULL DEFAULT 0",
    )
    .await?;
    ensure_column(
        &pool,
        "maintenance",
        "hide_monitors",
        "hide_monitors INTEGER NOT NULL DEFAULT 0",
    )
    .await?;
    sqlx::query(
        "UPDATE notifications SET global = 0 WHERE EXISTS \
         (SELECT 1 FROM monitor_notifications mn WHERE mn.notification_id = notifications.id)",
    )
    .execute(&pool)
    .await?;
    let _ = sqlx::query("PRAGMA optimize").execute(&pool).await;
    Ok(pool)
}

async fn ensure_column(
    pool: &SqlitePool,
    table: &str,
    column: &str,
    definition: &str,
) -> anyhow::Result<()> {
    let rows: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info(?)")
        .bind(table)
        .fetch_all(pool)
        .await?;
    if !rows.iter().any(|name| name == column) {
        sqlx::query(&format!("ALTER TABLE {table} ADD COLUMN {definition}"))
            .execute(pool)
            .await?;
    }
    Ok(())
}
