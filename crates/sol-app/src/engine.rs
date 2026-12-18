//! Engine process monitor: spawn, watch and restart the Chromium engine.
//!
//! Runs on a dedicated thread (the work is process polling, not I/O async):
//! the supervisor state machine lives in `sol-chromium`; this module owns the
//! `std::process::Child` handle and mirrors status into `AppState` for
//! `app.status` / `/health`. Restart policy follows the verified `claw-server`
//! conventions: exit code 2 = port conflict (bump port, retry free), other
//! exits consume a bounded restart budget.

use std::process::Child;
use std::sync::Arc;
use std::time::Duration;

use sol_chromium::supervisor::{EngineProcessSpec, EngineSupervisor};
use sol_ipc::state::{lock as mutex_lock, AppState};

/// Handle used to stop the engine at shutdown.
pub struct EngineHandle {
    child_slot: Arc<std::sync::Mutex<Option<Child>>>,
}

impl EngineHandle {
    /// Kills and reaps the engine process if one is running.
    pub fn shutdown(&self) {
        let mut slot = mutex_lock(&self.child_slot);
        if let Some(mut child) = slot.take() {
            tracing::info!("stopping engine (pid {})", child.id());
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Spawns the monitor thread. The engine process itself is started inside the
/// thread so this function never blocks startup.
pub fn spawn_monitor(
    app: Arc<AppState>,
    spec: EngineProcessSpec,
    max_restarts: u32,
) -> EngineHandle {
    let child_slot: Arc<std::sync::Mutex<Option<Child>>> = Arc::new(std::sync::Mutex::new(None));
    let thread_slot = child_slot.clone();
    std::thread::spawn(move || {
        let mut supervisor = EngineSupervisor::new(spec, max_restarts);
        loop {
            {
                let mut slot = mutex_lock(&thread_slot);
                if slot.is_none() {
                    match supervisor.spec().spawn() {
                        Ok(child) => {
                            tracing::info!(
                                "engine started (pid {}): {}",
                                child.id(),
                                supervisor.command_line_display()
                            );
                            set_status(&app, format!("starting (pid {})", child.id()));
                            supervisor.on_spawned();
                            *slot = Some(child);
                        }
                        Err(error) => {
                            tracing::error!("engine spawn failed: {error}");
                            set_status(&app, format!("spawn failed: {error}"));
                            return;
                        }
                    }
                }
                if let Some(child) = slot.as_mut() {
                    match child.try_wait() {
                        Ok(Some(exit)) => {
                            let code = exit.code();
                            tracing::warn!("engine exited with {code:?}");
                            *slot = None;
                            if code == Some(2) {
                                supervisor.on_port_conflict();
                                tracing::info!(
                                    "port conflict; retrying on {}",
                                    supervisor.spec().cdp_endpoint()
                                );
                                set_status(
                                    &app,
                                    format!("port conflict; retrying on port {}", supervisor.spec().cdp_port),
                                );
                            } else {
                                let reason = format!("engine exited with {code:?}");
                                set_status(&app, format!("lost: {reason}"));
                                if !supervisor.on_lost(&reason) {
                                    tracing::error!("restart budget exhausted; giving up");
                                    return;
                                }
                            }
                        }
                        Ok(None) => {
                            set_status(&app, format!("running (pid {})", child.id()));
                        }
                        Err(error) => {
                            *slot = None;
                            let reason = format!("cannot poll engine: {error}");
                            set_status(&app, format!("lost: {reason}"));
                            if !supervisor.on_lost(&reason) {
                                return;
                            }
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
    EngineHandle { child_slot }
}

fn set_status(app: &Arc<AppState>, status: String) {
    let mut current = mutex_lock(&app.engine_status);
    // Attach/diagnostic failures are sticky so the poll loop cannot bury them.
    if current.starts_with("engine unreachable") || current.starts_with("attach failed") {
        return;
    }
    if *current != status {
        *current = status;
    }
}
