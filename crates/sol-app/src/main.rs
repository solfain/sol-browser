//! `sol` — the SOL Browser application-layer entry point.
//!
//! Lifecycle owner: acquires the single-instance lock, initializes the
//! application stores, serves `sol-ipc` (API + SOL window shell), supervises
//! the Chromium engine when configured, runs the browser service over the
//! engine's CDP endpoint, and saves a session snapshot on shutdown.
//!
//! Exit codes (following the verified `claw-server` convention):
//! `0` clean shutdown, `1` startup/runtime failure, `2` IPC port conflict.

mod browser;
mod cli;
mod engine;

use std::sync::Arc;

use clap::Parser;
use sol_chromium::client::CdpClient;
use sol_chromium::supervisor::{EngineProcessSpec, EngineSupervisor};
use sol_ipc::state::{lock as mutex_lock, AppState};
use sol_win::instance::SingleInstanceLock;

use crate::cli::Cli;
use crate::engine::spawn_monitor;

const EXIT_OK: i32 = 0;
const EXIT_FAILURE: i32 = 1;
const EXIT_PORT_CONFLICT: i32 = 2;

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    let code = match run(cli).await {
        Ok(code) => code,
        Err(error) => {
            eprintln!("sol: {error:#}");
            EXIT_FAILURE
        }
    };
    std::process::exit(code);
}

async fn run(cli: Cli) -> anyhow::Result<i32> {
    std::fs::create_dir_all(&cli.profile_root)?;
    let instance_lock = SingleInstanceLock::acquire(cli.profile_root.join("sol.lock"))?;
    init_tracing();
    tracing::info!("SOL application layer starting ({})", env!("CARGO_PKG_VERSION"));

    let token = cli
        .token
        .clone()
        .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());
    let app = Arc::new(AppState::new(cli.profile_root.clone(), token.clone()));

    // Bind IPC first so the engine can receive the final port via its bridge.
    let bind_host: std::net::IpAddr = cli
        .ipc_host
        .parse()
        .map_err(|e| anyhow::anyhow!("invalid --ipc-host {}: {e}", cli.ipc_host))?;
    let listener = match tokio::net::TcpListener::bind((bind_host, cli.ipc_port)).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!(
                "sol: IPC port {} unavailable: {error} (exit code 2 = port conflict)",
                cli.ipc_port
            );
            return Ok(EXIT_PORT_CONFLICT);
        }
    };
    let addr = listener.local_addr()?;
    let endpoint_path = cli.profile_root.join("sol-ipc.json");
    sol_ipc::write_endpoint_file(&endpoint_path, addr.port(), &token)?;
    tracing::info!("sol-ipc + SOL shell listening on http://{addr} (bearer token required)");

    let engine_handle = match &cli.engine_path {
        Some(path) if EngineSupervisor::engine_binary_exists(path) => {
            let spec = EngineProcessSpec {
                engine_path: path.clone(),
                user_data_dir: cli.profile_root.join("Profiles").join("default"),
                cdp_port: cli.cdp_port,
                app_port: Some(addr.port()),
                app_token: Some(token.clone()),
                extra_args: cli.engine_args.clone(),
            };
            Some(spawn_monitor(app.clone(), spec, 2))
        }
        Some(path) => {
            tracing::warn!(
                "engine binary not found at {}; running API-only",
                path.display()
            );
            *mutex_lock(&app.engine_status) = "not configured (engine binary missing)".to_string();
            None
        }
        None => {
            tracing::info!("no --engine-path given; running API-only");
            None
        }
    };

    // Connect the browser service to the engine's CDP endpoint (if any).
    if engine_handle.is_some() {
        let app_for_service = app.clone();
        let cdp_port = cli.cdp_port;
        tokio::spawn(async move {
            match CdpClient::connect_with_retry(cdp_port, 40).await {
                Ok(client) => {
                    let handle = browser::spawn(app_for_service.clone(), client);
                    *mutex_lock(&app_for_service.engine) = Some(handle);
                    *mutex_lock(&app_for_service.engine_status) =
                        format!("running (CDP port {cdp_port})");
                    app_for_service.publish(r#"{"type":"state"}"#);
                    tracing::info!("browser service attached to engine CDP on port {cdp_port}");
                }
                Err(error) => {
                    tracing::error!("could not attach browser service: {error}");
                    *mutex_lock(&app_for_service.engine_status) =
                        format!("attach failed (engine unreachable): {error}");
                }
            }
        });
    }

    let router = sol_ipc::build_router(app.clone());
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    // Clean shutdown: capture the session, clear discovery, stop the engine.
    let snapshot =
        sol_ipc::capture_session(&app, chrono::Utc::now().timestamp_millis());
    let json = serde_json::to_string_pretty(&snapshot)?;
    std::fs::write(cli.profile_root.join("session.json"), json)?;
    mutex_lock(&app.session).save(snapshot);
    sol_ipc::remove_endpoint_file(&endpoint_path);
    if let Some(handle) = engine_handle {
        handle.shutdown();
    }
    drop(instance_lock);
    tracing::info!("shutdown complete");
    Ok(EXIT_OK)
}

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
}

async fn shutdown_signal() {
    if let Err(error) = tokio::signal::ctrl_c().await {
        tracing::warn!("ctrl-c listener failed: {error}");
    }
    tracing::info!("shutdown requested");
}
