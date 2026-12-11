use anyhow::Context;
use pulse_monitor::config::Config;
use pulse_monitor::web::{AppState, router};
use tracing::info;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    #[cfg(unix)]
    unsafe {
        libc::umask(0o077);
    }
    let config = Config::from_env()?;
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::new(&config.log_filter))
        .init();

    let pool = pulse_monitor::db::connect(&config).await?;
    let store = pulse_monitor::store::Store::new(pool.clone());
    store.ensure_default_group().await?;
    if !store.is_setup_complete().await? {
        println!("Pulse setup token: {}", config.setup_token);
        info!(setup_token = %config.setup_token, "first-run setup token");
    }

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

    tokio::spawn(console_commands());

    let state = AppState::new(store, notifier, scheduler, config.clone());
    let app = router(state);
    let listener = tokio::net::TcpListener::bind((config.host.as_str(), config.port))
        .await
        .with_context(|| format!("Could not bind {}:{}", config.host, config.port))?;
    info!(address = %listener.local_addr()?, "Pulse is listening");
    println!("Pulse is running at http://{}:{}", config.host, config.port);
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    .context("HTTP server stopped unexpectedly")?;
    let _ = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(&pool)
        .await;
    pool.close().await;
    info!("Pulse stopped cleanly");
    Ok(())
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut terminate = signal(SignalKind::terminate()).expect("SIGTERM handler");
        let mut interrupt = signal(SignalKind::interrupt()).expect("SIGINT handler");
        tokio::select! {
            _ = terminate.recv() => {},
            _ = interrupt.recv() => {},
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

async fn console_commands() {
    use tokio::io::{AsyncBufReadExt, BufReader};

    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let command = parts.next().unwrap_or_default();
        if command != "/login" {
            println!(
                "[Pulse] Unknown command. Available: /login --management-url URL --setup-key KEY"
            );
            continue;
        }
        let args: Vec<&str> = parts.collect();
        println!("[Pulse] Running NetBird /login...");
        match tokio::process::Command::new("/login")
            .args(&args)
            .stdout(std::process::Stdio::inherit())
            .stderr(std::process::Stdio::inherit())
            .status()
            .await
        {
            Ok(status) if status.success() => println!("[Pulse] /login finished."),
            Ok(status) => println!("[Pulse] /login exited with {status}."),
            Err(error) => println!("[Pulse] Could not run /login: {error}"),
        }
    }
}
