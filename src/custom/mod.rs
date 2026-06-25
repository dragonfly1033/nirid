pub(crate) mod handler;
pub(crate) mod listener;

use std::{io::Write, os::unix::net::UnixStream, path::PathBuf};

use serde::{Deserialize, Serialize};

/// Custom events that can be sent to the daemon via `nirid msg <event>`.
/// Add new variants here as you invent them.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CustomEvent {
    PinWindow
}

impl std::str::FromStr for CustomEvent {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        // Try as a JSON string first (e.g. `"pin_window"`), then as a bare word.
        let json_attempt = serde_json::from_str(&format!("\"{s}\""));
        json_attempt.map_err(|_| format!("unknown event: {s}"))
    }
}

/// Path to the Unix domain socket used for custom IPC.
fn get_socket_path() -> PathBuf {
    let runtime_dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".to_string());
    PathBuf::from(runtime_dir).join("nirid.sock")
}

/// Client side: connect to the running daemon and send one event.
pub(crate) fn send_event(event: &CustomEvent) -> std::io::Result<()> {
    let path = get_socket_path();
    let mut stream = UnixStream::connect(&path)?;
    let payload = serde_json::to_string(event).expect("serialization is infallible");
    writeln!(stream, "{payload}")?;
    stream.flush()
}
