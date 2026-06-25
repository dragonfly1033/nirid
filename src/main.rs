mod config;
mod custom;
mod niri;

mod state;

use std::io;
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, RwLock};

use clap::{Parser, Subcommand};
use niri_ipc::socket::Socket;
use niri_ipc::{Event, Request, Response};
use tracing::{debug, error, warn};

use crate::config::Config;
use crate::custom::CustomEvent;
use crate::state::State;

// ---------------------------------------------------------------------------
// Structs and types
// ---------------------------------------------------------------------------

enum AnyEvent {
    Niri(Event),
    Custom(CustomEvent),
}

#[allow(dead_code)]
#[derive(Debug)]
enum DaemonError {
    UnexpectedResponse,
    Io(io::Error),
    NiriError(String),
    NoConfig,
    ConfigError(String),
}

type DaemonResult<T> = Result<T, DaemonError>;

impl From<io::Error> for DaemonError {
    fn from(value: io::Error) -> Self {
        DaemonError::Io(value)
    }
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

#[derive(Parser)]
#[command(name = "nirid", about = "niri window-management daemon")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the daemon (listens to niri events and custom IPC messages).
    Daemon {
        /// Path to config file
        config: Option<PathBuf>,
    },
    /// Send a custom event to the running daemon.
    Msg {
        /// Event name (e.g. `test`).
        event: CustomEvent,
    },
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

fn main() -> DaemonResult<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();

    match cli.command {
        Command::Daemon { config } => run_daemon(config),
        Command::Msg { event } => custom::send_event(&event).map_err(DaemonError::Io),
    }
}

// ---------------------------------------------------------------------------
// Daemon
// ---------------------------------------------------------------------------

fn run_daemon(config_path: Option<PathBuf>) -> DaemonResult<()> {
    let (tx, rx) = mpsc::channel::<AnyEvent>();

    // --- config ---
    let cfg_path = match config_path {
        Some(p) => p,
        None => std::env::var("XDG_CONFIG_HOME")
            .map(|b| PathBuf::from(b).join(PathBuf::from("niri/nirid.kdl")))
            .map_err(|_| DaemonError::NoConfig)?,
    };

    let initial_cfg = config::parse(&cfg_path).unwrap_or_else(|| {
        warn!("using default config (failed to load {:?})", &cfg_path);
        Config::default()
    });
    let cfg: Arc<RwLock<Config>> = Arc::new(RwLock::new(initial_cfg));
    config::watch(cfg_path, Arc::clone(&cfg));

    debug!("{cfg:?}");

    // --- custom IPC listener thread ---
    custom::listener::start_listener(tx.clone());

    // --- niri event stream listener thread ---
    niri::listener::start_listener(tx.clone());

    // --- main loop ---
    let mut state = State::new()?;

    for any_event in rx {
        let cfg = cfg.read().unwrap();
        match any_event {
            AnyEvent::Niri(event) => {
                debug!("niri event: {event:?}");
                state.apply_event(event.clone());
                if let Err(e) = niri::handler::handle(&event, &mut state, &cfg) {
                    error!("niri handler error: {e:?}");
                }
            }
            AnyEvent::Custom(event) => {
                debug!("custom event: {event:?}");
                if let Err(e) = custom::handler::handle(&event, &mut state, &cfg) {
                    error!("custom handler error: {e:?}");
                }
            }
        }
    }

    Ok(())
}
// ---------------------------------------------------------------------------
// Utility functions
// ---------------------------------------------------------------------------

/// Send a single request to niri and return the response.
/// Opens a fresh connection each time, so it's safe to call from anywhere.
fn send_request(request: Request) -> DaemonResult<niri_ipc::Reply> {
    let mut socket = Socket::connect()?;
    socket.send(request).map_err(DaemonError::Io)
}

/// Convenience wrapper — fire an action and ignore the reply.
fn send_action(action: niri_ipc::Action) -> DaemonResult<()> {
    match send_request(Request::Action(action))? {
        Ok(Response::Handled) => Ok(()),
        Ok(_) => Err(DaemonError::UnexpectedResponse),
        Err(e) => Err(DaemonError::NiriError(e)),
    }
}
