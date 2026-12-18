//! Command line of the `sol` binary.

use std::path::PathBuf;

use clap::Parser;

/// SOL Browser application layer: supervises the Chromium-based engine and
/// serves the local `sol-ipc` API plus the SOL window shell.
#[derive(Parser, Debug)]
#[command(name = "sol", version, about)]
pub struct Cli {
    /// Root directory for SOL profile data and state.
    #[arg(long, default_value = "./sol-data")]
    pub profile_root: PathBuf,

    /// Path to the Chromium-based engine binary (`sol-browser`). When omitted
    /// the application runs without an engine (API + state only).
    #[arg(long)]
    pub engine_path: Option<PathBuf>,

    /// Loopback CDP port handed to the engine.
    #[arg(long, default_value_t = 49337)]
    pub cdp_port: u16,

    /// Local IPC port (0 picks an ephemeral port).
    #[arg(long, default_value_t = 0)]
    pub ipc_port: u16,

    /// Interface the IPC + UI server binds to (0.0.0.0 exposes to the preview
    /// proxy; loopback stays private by default).
    #[arg(long, default_value = "127.0.0.1")]
    pub ipc_host: String,

    /// Extra engine switches appended verbatim (repeatable), e.g.
    /// `--engine-arg=--headless=new --engine-arg=--no-sandbox`.
    #[arg(long = "engine-arg", value_name = "SWITCH")]
    pub engine_args: Vec<String>,

    /// Override the generated IPC bearer token (mostly for tests).
    #[arg(long)]
    pub token: Option<String>,
}
