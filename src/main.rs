use anyhow::Context;
use pulse_monitor::config::Config;
use pulse_monitor::web::{AppState, router};
use tracing::info;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config = Config::from_env()?;
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::new(&config.log_filter))
        .init();

    let pool = pulse_monitor::db::connect(&config).await?;
    let store = pulse_monitor::store::Store::new(pool);
    store.ensure_default_group().await?;

    let notifier =
        pulse_monitor::notifications::Notifier::start(store.clone(), config.base_url.clone());
    let scheduler = if config.scheduler_enabled {
        Some(pulse_monitor::scheduler::Scheduler::spawn(
            store.clone(),
            notifier.clone(),
            config.workers,
        ))
    } else {
        None
    };

    let state = AppState::new(store, notifier, scheduler, config.clone());
    let app = router(state);
    let listener = tokio::net::TcpListener::bind((config.host.as_str(), config.port))
        .await
        .with_context(|| format!("Could not bind {}:{}", config.host, config.port))?;
    info!(address = %listener.local_addr()?, "Pulse is listening");
    println!("Pulse is running at http://{}:{}", config.host, config.port);
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .context("HTTP server stopped unexpectedly")?;
    Ok(())
}
