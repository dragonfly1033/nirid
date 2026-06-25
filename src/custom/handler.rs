use niri_ipc::{Request, Response};
use tracing::{debug, info};

use crate::{DaemonError, DaemonResult, config::Config, custom::CustomEvent, send_request, state::State};

/// Called for every custom event sent via `nirid msg` with state *after* event.
pub(crate) fn handle(event: &CustomEvent, state: &mut State, config: &Config) -> DaemonResult<()> {
    match event {
        CustomEvent::PinWindow => {
            handle_pinning_window(state, config)?;

            Ok(())
        }
    }
}

fn handle_pinning_window(state: &mut State, config: &Config) -> DaemonResult<()> {
    if !config.pinned_windows.enabled { return Ok(()); }

    match send_request(Request::FocusedWindow)? {
        Ok(Response::FocusedWindow(Some(window))) => {
            if !window.is_floating {
                info!("Tried pinning non-floating window.");
                return Ok(());
            }

            if let Some(wsid) = window.workspace_id {
                if state.pinned.insert(window.id, wsid).is_some() {
                    state.pinned.remove(&window.id); // toggle behaviour
                }
            }

            Ok(())
        },
        Ok(Response::FocusedWindow(None)) => {
            info!("Tried pinning but no focused window.");
            Ok(())
        },
        Ok(_) => Err(DaemonError::UnexpectedResponse),
        Err(e) => Err(DaemonError::NiriError(e)),
    }
}
