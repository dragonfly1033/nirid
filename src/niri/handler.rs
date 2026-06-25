use std::{collections::HashMap, fs};

use niri_ipc::{Action, ColumnDisplay, Event, SizeChange, Window, WindowLayout, WorkspaceReferenceArg};
use tracing::{debug, info, warn};

use crate::{
    config::{self, Config},
    send_action,
    state::{OpenChanged, State, StateMetadata},
    DaemonResult,
};

/// Called for every event received from niri, with state as it was *after* the event.
pub(crate) fn handle(event: &Event, state: &mut State, config: &Config) -> DaemonResult<()> {
    match event {
        Event::WindowOpenedOrChanged { window } => {
            let Some(ev_type) = state.is_open_or_changed(event) else {
                warn!(
                    "WindowOpenedOrChanged: window {} not in before state",
                    window.id
                );
                return Ok(());
            };

            if matches!(ev_type, OpenChanged::Open) {
                handle_window_swallowing(window, state, config)?;
                handle_maximize_solo(window, state, config, event)?;
            }

            Ok(())
        }

        Event::WindowClosed { id } => {
            state.pinned.remove(id);

            let Some(closing) = state.before.windows().get(&id) else {
                warn!("WindowClosed: id {id} not in before state");
                return Ok(());
            };

            handle_maximize_solo(closing, state, config, event)?;

            Ok(())
        }

        Event::WindowLayoutsChanged { changes } => {
            handle_auto_tabbing(&changes, state, config)?;
            Ok(())
        }

        Event::WorkspaceActivated { id: new_wsid, focused: _ } => {
            
            handle_pinned_windows(*new_wsid, state, config)?;

            Ok(())
        }

        _ => Ok(()),
    }
}

/// When a column's window count crosses AUTO_TAB_THRESHOLD, switch its display mode.
/// State must already reflect the new layouts before calling.
fn handle_auto_tabbing(
    changes: &Vec<(u64, WindowLayout)>,
    state: &State,
    config: &Config,
) -> DaemonResult<()> {
    if !config.auto_tab.enabled { return Ok(()); }

    let mut focused_window_id: Option<u64> = None;

    // Group all windows by (workspace_id, col_idx), track focused window per column.
    let mut col_members: HashMap<(u64, usize), Vec<u64>> = HashMap::new();
    let mut col_focused: HashMap<(u64, usize), u64> = HashMap::new();
    for w in state.current.windows().values() {
        let Some(wid) = w.workspace_id else { continue };
        let Some((col_idx, _)) = w.layout.pos_in_scrolling_layout else {
            continue;
        };
        let key = (wid, col_idx);
        col_members.entry(key).or_default().push(w.id);
        if w.is_focused {
            focused_window_id = Some(w.id);
            col_focused.insert(key, w.id);
        }
    }

    // Collect all columns touched by this event: current position + previous position (for expulsions).
    let mut col_keys: std::collections::HashSet<(u64, usize)> = std::collections::HashSet::new();
    for (id, _) in changes {
        if let Some(w) = state.current.windows().get(id) {
            if let (Some(wid), Some((col_idx, _))) =
                (w.workspace_id, w.layout.pos_in_scrolling_layout)
            {
                col_keys.insert((wid, col_idx));
            }
        }
        // Also check where the window was before — its old column may have shrunk below threshold.
        if let Some(w) = state.before.windows().get(id) {
            if let (Some(wid), Some((col_idx, _))) =
                (w.workspace_id, w.layout.pos_in_scrolling_layout)
            {
                col_keys.insert((wid, col_idx));
            }
        }
    }

    let mut focus_stolen = false;
    for col_key in col_keys {
        let Some(members) = col_members.get(&col_key) else {
            continue;
        };
        let count = members.len();
        if count >= config.auto_tab.threshold {
            let target = col_focused.get(&col_key).copied().unwrap_or(members[0]);
            send_action(Action::FocusWindow { id: target })?;
            send_action(Action::SetColumnDisplay {
                display: ColumnDisplay::Tabbed,
            })?;
            if focused_window_id != Some(target) {
                focus_stolen = true;
            }
        };
    }

    if focus_stolen {
        if let Some(id) = focused_window_id {
            send_action(Action::FocusWindow { id })?;
        }
    }

    Ok(())
}

/// Find the parent window of the window with this pid.
fn parent_window<'a>(window: &Window, state: &'a State) -> Option<&'a Window> {
    let Some(mut pid) = window.pid else {
        return None;
    };

    while pid > 0 {
        let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
        let Some(ppid) = status
            .lines()
            .find(|l| l.starts_with("PPid:"))?
            .split_whitespace()
            .nth(1)?
            .parse::<i32>()
            .ok()
        else {
            return None;
        };

        if let Some(window) = state
            .current
            .windows()
            .values()
            .find(|w| w.pid == Some(ppid))
        {
            return Some(window);
        }
        pid = ppid;
    }
    None
}

/// If the new window's direct parent process owns another open window,
/// swallow the child into the parent's column as a tab.
fn handle_window_swallowing(window: &Window, state: &State, config: &Config) -> DaemonResult<()> {
    if !config.swallow.enabled { return Ok(()); }

    let Some(parent_window) = parent_window(window, state) else {
        return Ok(());
    };

    if !config::matches_any(&config.swallow.can_swallow, window)
        || !config::matches_any(&config.swallow.can_be_swallowed, parent_window)
    {
        return Ok(());
    }

    let Some((col_idx, _)) = parent_window.layout.pos_in_scrolling_layout else {
        info!(
            "parent window {} has no scrolling layout position",
            parent_window.id
        );
        return Ok(());
    };

    // Only swallow if the parent is alone in its column.
    let Some(wid) = parent_window.workspace_id else {
        warn!("Window swallowing parent has no workspace id");
        return Ok(());
    };
    let siblings_in_column = state.current.windows_in_column(wid, col_idx).count();
    if siblings_in_column != 1 {
        return Ok(());
    }

    info!(
        "swallowing window {} into parent window {} at column {col_idx}",
        window.id, parent_window.id
    );

    send_action(Action::FocusWindow {
        id: parent_window.id,
    })?;
    send_action(Action::SetColumnDisplay {
        display: ColumnDisplay::Tabbed,
    })?;
    send_action(Action::ConsumeWindowIntoColumn {})?;
    send_action(Action::FocusWindowDown {})?;

    Ok(())
}

// Solo window -> full width. Second window opens -> both half width.
// Second window closes -> Solo full width.
fn handle_maximize_solo(
    window: &Window,
    state: &State,
    config: &Config,
    event: &Event,
) -> DaemonResult<()> {
    let neighbours = window.workspace_id.map_or_else(
        || {
            info!("window {} has no workspace_id", window.id);
            vec![]
        },
        |wid| {
            state
                .current
                .windows_on_workspace(wid)
                .filter(|w| w.id != window.id)
                .collect()
        },
    );

    info!("{event:?}::::::  {:?}", neighbours);

    if matches!(event, Event::WindowOpenedOrChanged { .. }) {
        if !config.maximize_solo.enabled { return Ok(()); }
        if config::matches_any(&config.maximize_solo.ignore, window) { return Ok(()); }
        if is_maximized(window) { return Ok(()); }

        match neighbours.len() {
            0 => {
                send_action(Action::SetWindowWidth {
                    id: Some(window.id),
                    change: SizeChange::SetProportion(100.0),
                })?;
            }
            1 => {
                if !config::matches_any(&config.maximize_solo.dont_shrink, neighbours[0]) {
                    send_action(Action::SetWindowWidth {
                        id: Some(neighbours[0].id),
                        change: SizeChange::SetProportion(50.0),
                    })?;
                    send_action(Action::SetWindowWidth {
                        id: Some(window.id),
                        change: SizeChange::SetProportion(50.0),
                    })?;
                }
            }
            _ => {}
        }
    } else if neighbours.len() == 1 {
        if is_maximized(neighbours[0]) { return Ok(()); }
        send_action(Action::SetWindowWidth {
            id: Some(neighbours[0].id),
            change: SizeChange::SetProportion(100.0),
        })?;
    }

    Ok(())
}

// TODO: This should really be info got from outputs request not hardcoded :(
fn is_maximized(window: &Window) -> bool {
    info!("{:?}", window.layout.window_size);
    window.layout.window_size.0 == 1920 && window.layout.window_size.1 == 1080
}

fn handle_pinned_windows(new_wsid: u64, state: &mut State, config: &Config) -> DaemonResult<()> {
    if !config.pinned_windows.enabled { return Ok(()); }
    
    for (wid, old_wsid) in state.pinned.clone() {
        if let Some(ws) = state.current.workspaces.workspaces.get(&old_wsid) {
            if !ws.is_active {
                send_action(Action::MoveWindowToWorkspace { 
                    window_id: Some(wid), 
                    reference: WorkspaceReferenceArg::Id(new_wsid), 
                    focus: ws.is_focused 
                })?;
                state.pinned.insert(wid, new_wsid);
            }
        }
    }
    Ok(())
}