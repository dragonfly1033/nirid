use std::collections::HashMap;

use niri_ipc::state::{EventStreamState, EventStreamStatePart};
use niri_ipc::{Event, Request, Response, Window, WindowLayout, Workspace};

use crate::{send_request, DaemonError, DaemonResult};

fn get_workspaces() -> DaemonResult<Vec<Workspace>> {
    match send_request(Request::Workspaces)?.map_err(DaemonError::NiriError)? {
        Response::Workspaces(workspaces) => Ok(workspaces),
        _ => Err(DaemonError::UnexpectedResponse),
    }
}

fn get_windows() -> DaemonResult<Vec<Window>> {
    match send_request(Request::Windows)?.map_err(DaemonError::NiriError)? {
        Response::Windows(windows) => Ok(windows),
        _ => Err(DaemonError::UnexpectedResponse),
    }
}

pub(crate) enum OpenChanged {
    Open,
    Changed,
}

#[derive(Default)]
pub(crate) struct State {
    pub current: EventStreamState,
    pub before: BeforeState,
    pub pinned: HashMap<u64, u64> // window id -> workspace id
}

#[derive(Default)]
pub(crate) struct BeforeState {
    pub workspaces: HashMap<u64, Workspace>,
    pub windows: HashMap<u64, Window>,
}

impl From<&EventStreamState> for BeforeState {
    fn from(value: &EventStreamState) -> Self {
        let mut workspaces: HashMap<u64, Workspace> = HashMap::new();
        let mut windows: HashMap<u64, Window> = HashMap::new();

        for (wid, w) in value.workspaces.workspaces.iter() {
            workspaces.insert(
                *wid,
                Workspace {
                    id: w.id,
                    idx: w.idx,
                    name: w.name.clone(),
                    output: w.output.clone(),
                    is_urgent: w.is_urgent,
                    is_active: w.is_active,
                    is_focused: w.is_focused,
                    active_window_id: w.active_window_id,
                },
            );
        }

        for (wid, w) in value.windows.windows.iter() {
            windows.insert(
                *wid,
                Window {
                    id: w.id,
                    title: w.title.clone(),
                    app_id: w.app_id.clone(),
                    pid: w.pid,
                    workspace_id: w.workspace_id,
                    is_focused: w.is_focused,
                    is_floating: w.is_floating,
                    is_urgent: w.is_urgent,
                    layout: WindowLayout {
                        pos_in_scrolling_layout: w.layout.pos_in_scrolling_layout,
                        tile_pos_in_workspace_view: w.layout.tile_pos_in_workspace_view,
                        tile_size: w.layout.tile_size,
                        window_offset_in_tile: w.layout.window_offset_in_tile,
                        window_size: w.layout.window_size,
                    },
                    focus_timestamp: w.focus_timestamp,
                },
            );
        }

        Self {
            workspaces,
            windows,
        }
    }
}

impl State {
    pub(crate) fn new() -> DaemonResult<Self> {
        let mut this = Self::default();
        this.fetch()?;
        Ok(this)
    }

    /// Fetch windows and workspaces from niri, replacing the stale mirror.
    /// Call this after your handler has sent actions that changed layout.
    fn fetch(&mut self) -> DaemonResult<()> {
        let windows = get_windows()?;
        let workspaces = get_workspaces()?;
        self.current.apply(Event::WindowsChanged { windows });
        self.current.apply(Event::WorkspacesChanged { workspaces });
        Ok(())
    }

    /// Apply an event incrementally.
    pub(crate) fn apply_event(&mut self, event: Event) {
        self.before = BeforeState::from(&self.current);
        self.current.apply(event);
    }

    pub(crate) fn is_open_or_changed(&self, event: &Event) -> Option<OpenChanged> {
        if let Event::WindowOpenedOrChanged { window } = event {
            if !self.before.windows().contains_key(&window.id) {
                return Some(OpenChanged::Open);
            } else {
                return Some(OpenChanged::Changed);
            }
        } else {
            return None;
        }
    }
}

pub trait StateMetadata {
    // fn windows_on_workspace(&self, workspace_id: u64) -> impl Iterator<Item = &Window>;
    // fn windows_in_column(&self, workspace_id: u64, column_idx: usize) -> impl Iterator<Item = &Window>;
    // fn is_open_or_changed(&self, event: &Event) -> Option<OpenChanged>;
    fn windows(&self) -> &HashMap<u64, Window>;
    #[allow(unused)]
    fn workspaces(&self) -> &HashMap<u64, Workspace>;

    fn windows_on_workspace(&self, workspace_id: u64) -> impl Iterator<Item = &Window> {
        self.windows()
            .values()
            .filter(move |w| w.workspace_id == Some(workspace_id))
    }

    fn windows_in_column(
        &self,
        workspace_id: u64,
        column_idx: usize,
    ) -> impl Iterator<Item = &Window> {
        self.windows().values().filter(move |w| {
            w.layout.pos_in_scrolling_layout.map(|(c, _)| c) == Some(column_idx)
                && w.workspace_id == Some(workspace_id)
        })
    }
}

impl StateMetadata for EventStreamState {
    fn windows(&self) -> &HashMap<u64, Window> {
        &self.windows.windows
    }
    fn workspaces(&self) -> &HashMap<u64, Workspace> {
        &self.workspaces.workspaces
    }
}

impl StateMetadata for BeforeState {
    fn windows(&self) -> &HashMap<u64, Window> {
        &self.windows
    }
    fn workspaces(&self) -> &HashMap<u64, Workspace> {
        &self.workspaces
    }
}
