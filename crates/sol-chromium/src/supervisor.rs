//! Engine process specification and supervision states.
//!
//! `EngineProcessSpec` builds the exact command line used to launch the
//! Chromium-based `sol-browser` binary; `EngineSupervisor` tracks the process
//! lifecycle (`Stopped → Starting → Ready → Lost`) and the restart policy.
//! Follows the verified `claw-server` conventions: loopback-only debugging
//! port, exit code 2 = port conflict (retries on a bumped port), bounded
//! restarts.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use serde::{Deserialize, Serialize};
use sol_core::error::SolError;

/// How to launch the engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineProcessSpec {
    /// Path to the engine binary (`sol-browser.exe`).
    pub engine_path: PathBuf,
    /// Chromium `--user-data-dir` (the profile directory to load).
    pub user_data_dir: PathBuf,
    /// Loopback CDP port.
    pub cdp_port: u16,
    /// `--sol-app-port`: the SOL IPC port handed to the chrome bridge.
    pub app_port: Option<u16>,
    /// `--sol-app-token`: per-run token for the chrome bridge.
    pub app_token: Option<String>,
    /// Extra switches appended verbatim.
    pub extra_args: Vec<String>,
}

impl EngineProcessSpec {
    /// Builds the full command line (program first, then switches).
    pub fn build_command_line(&self) -> Vec<String> {
        let mut args = vec![
            self.engine_path.to_string_lossy().to_string(),
            format!("--remote-debugging-port={}", self.cdp_port),
            format!("--user-data-dir={}", self.user_data_dir.to_string_lossy()),
            "--no-first-run".to_string(),
            "--no-default-browser-check".to_string(),
        ];
        if let Some(port) = self.app_port {
            args.push(format!("--sol-app-port={port}"));
        }
        if let Some(token) = &self.app_token {
            args.push(format!("--sol-app-token={token}"));
        }
        args.extend(self.extra_args.iter().cloned());
        args
    }

    /// The loopback WebSocket endpoint the CDP client connects to.
    pub fn cdp_endpoint(&self) -> String {
        format!("ws://127.0.0.1:{}/devtools/browser", self.cdp_port)
    }

    /// Spawns the engine process.
    pub fn spawn(&self) -> Result<Child, SolError> {
        let mut command = Command::new(&self.engine_path);
        command.args(self.build_command_line().iter().skip(1));
        command.spawn().map_err(|e| {
            SolError::Engine(format!(
                "failed to spawn {}: {e}",
                self.engine_path.display()
            ))
        })
    }
}

/// Supervision state of the engine process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum EngineState {
    /// No engine configured or all restarts exhausted.
    #[default]
    Stopped,
    /// Process spawned, waiting for the CDP endpoint.
    Starting,
    /// CDP endpoint answering.
    Ready,
    /// Process exited or the connection dropped.
    Lost {
        reason: String,
    },
}

/// Engine process supervisor with a bounded restart policy.
pub struct EngineSupervisor {
    spec: EngineProcessSpec,
    state: EngineState,
    restarts: u32,
    max_restarts: u32,
}

impl EngineSupervisor {
    /// A supervisor for `spec`, allowing up to `max_restarts` automatic
    /// restarts (a port-conflict retry does not count against the budget).
    pub fn new(spec: EngineProcessSpec, max_restarts: u32) -> Self {
        Self {
            spec,
            state: EngineState::Stopped,
            restarts: 0,
            max_restarts,
        }
    }

    /// Current state.
    pub fn state(&self) -> &EngineState {
        &self.state
    }

    /// The active spec.
    pub fn spec(&self) -> &EngineProcessSpec {
        &self.spec
    }

    /// Records that the process was spawned.
    pub fn on_spawned(&mut self) {
        self.state = EngineState::Starting;
    }

    /// Records that the CDP endpoint is answering.
    pub fn on_ready(&mut self) {
        self.state = EngineState::Ready;
    }

    /// Records a loss and returns whether a restart is allowed.
    pub fn on_lost(&mut self, reason: &str) -> bool {
        self.state = EngineState::Lost {
            reason: reason.to_string(),
        };
        if self.restarts < self.max_restarts {
            self.restarts += 1;
            true
        } else {
            false
        }
    }

    /// Handles a port conflict (exit code 2): bumps the CDP port and allows an
    /// immediate retry without consuming the restart budget.
    pub fn on_port_conflict(&mut self) {
        self.spec.cdp_port = self.spec.cdp_port.saturating_add(1);
        self.state = EngineState::Stopped;
    }

    /// Number of restarts consumed so far.
    pub fn restarts(&self) -> u32 {
        self.restarts
    }

    /// Convenience for logs: the launch line as one string.
    pub fn command_line_display(&self) -> String {
        self.spec.build_command_line().join(" ")
    }

    /// Whether the given path points at an existing engine binary.
    pub fn engine_binary_exists(path: &Path) -> bool {
        path.is_file()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn spec() -> EngineProcessSpec {
        EngineProcessSpec {
            engine_path: PathBuf::from("C:/SOL/sol-browser.exe"),
            user_data_dir: PathBuf::from("C:/SOL/Profiles/p-1"),
            cdp_port: 49337,
            app_port: Some(9300),
            app_token: Some("secret".to_string()),
            extra_args: vec!["--guest".to_string()],
        }
    }

    #[test]
    fn command_line_contains_required_switches() {
        let line = spec().build_command_line();
        assert_eq!(line[0], "C:/SOL/sol-browser.exe");
        assert!(line.contains(&"--remote-debugging-port=49337".to_string()));
        assert!(line.contains(&"--user-data-dir=C:/SOL/Profiles/p-1".to_string()));
        assert!(line.contains(&"--no-first-run".to_string()));
        assert!(line.contains(&"--sol-app-port=9300".to_string()));
        assert!(line.contains(&"--sol-app-token=secret".to_string()));
        assert!(line.contains(&"--guest".to_string()));
        assert_eq!(
            spec().cdp_endpoint(),
            "ws://127.0.0.1:49337/devtools/browser"
        );
    }

    #[test]
    fn supervisor_tracks_lifecycle_and_restart_budget() {
        let mut supervisor = EngineSupervisor::new(spec(), 1);
        assert_eq!(supervisor.state(), &EngineState::Stopped);
        supervisor.on_spawned();
        assert_eq!(supervisor.state(), &EngineState::Starting);
        supervisor.on_ready();
        assert_eq!(supervisor.state(), &EngineState::Ready);

        assert!(supervisor.on_lost("renderer crash"), "first restart allowed");
        assert_eq!(supervisor.restarts(), 1);
        assert!(!supervisor.on_lost("again"), "budget exhausted");
    }

    #[test]
    fn port_conflict_bumps_port_without_consuming_budget() {
        let mut supervisor = EngineSupervisor::new(spec(), 0);
        supervisor.on_spawned();
        supervisor.on_port_conflict();
        assert_eq!(supervisor.spec().cdp_port, 49338);
        assert_eq!(supervisor.restarts(), 0);
    }
}
