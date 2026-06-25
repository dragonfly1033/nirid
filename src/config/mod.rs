use std::path::PathBuf;
use std::sync::{Arc, LazyLock, RwLock};

use kdl::{KdlDocument, KdlNode};
use notify::RecommendedWatcher;
use notify::{event::ModifyKind, Event, EventKind, RecursiveMode, Watcher};
use regex::Regex;
use tracing::{error, info, warn};

#[macro_use]
pub mod parser;
use crate::config::parser::{kdl_node_into, FromKdlNode, Match, WindowMatch, WorkspaceMatch};

// ---------------------------------------------------------------------------
// Config layout
// ---------------------------------------------------------------------------

parse_features! {
    #[derive(Debug)]
    pub struct PinnedWindows {
    }

    #[derive(Debug)]
    pub struct AutoTab {
        pub threshold: usize [4],
    }

    #[derive(Debug)]
    pub struct Swallow {
        pub can_swallow: Vec<WindowMatch> [WINDOW_MATCH_ALL],
        pub can_be_swallowed: Vec<WindowMatch> [WINDOW_MATCH_NONE],
    }

    #[derive(Debug)]
    pub struct MaximizeSolo {
        pub dont_shrink: Vec<WindowMatch> [WINDOW_MATCH_ALL],
        pub ignore: Vec<WindowMatch> [WINDOW_MATCH_NONE],
    }
}

parse_config! {
    #[derive(Debug)]
    pub struct Config {
        pub pinned_windows: PinnedWindows,
        pub auto_tab: AutoTab,
        pub swallow: Swallow,
        pub maximize_solo: MaximizeSolo,
    }
}

// ---------------------------------------------------------------------------
// Defaults
// ---------------------------------------------------------------------------

pub(crate) static WINDOW_MATCH_ALL: LazyLock<Vec<WindowMatch>> =
    LazyLock::new(|| vec![WindowMatch::default()]);
pub(crate) static WINDOW_MATCH_NONE: LazyLock<Vec<WindowMatch>> = LazyLock::new(|| {
    vec![WindowMatch {
        title: Some(Regex::new("a^").unwrap()),
        app_id: Some(Regex::new("a^").unwrap()),
        ..Default::default()
    }]
});

#[allow(unused)]
pub(crate) static WORKSPACE_MATCH_ALL: LazyLock<Vec<WorkspaceMatch>> =
    LazyLock::new(|| vec![WorkspaceMatch::default()]);
#[allow(unused)]
pub(crate) static WORKSPACE_MATCH_NONE: LazyLock<Vec<WorkspaceMatch>> = LazyLock::new(|| {
    vec![WorkspaceMatch {
        name: Some(Regex::new("a^").unwrap()),
        output: Some(Regex::new("a^").unwrap()),
        ..Default::default()
    }]
});

// ---------------------------------------------------------------------------
// Match helpers
// ---------------------------------------------------------------------------

pub(crate) fn matches_any<T, M: Match<T>>(rules: &[M], instance: &T) -> bool {
    rules.iter().any(|r| r.matches(instance))
}

#[allow(unused)]
pub(crate) fn matches_all<T, M: Match<T>>(rules: &[M], instance: &T) -> bool {
    rules.iter().all(|r| r.matches(instance))
}

#[allow(unused)]
pub(crate) fn matches<T, M: Match<T>>(rule: &M, instance: &T) -> bool {
    rule.matches(instance)
}

// ---------------------------------------------------------------------------
// Watch
// ---------------------------------------------------------------------------

pub(crate) fn watch(path: PathBuf, shared: Arc<RwLock<Config>>) {
    std::thread::spawn(move || {
        let (tx, rx) = std::sync::mpsc::channel::<notify::Result<Event>>();

        let mut watcher = match RecommendedWatcher::new(tx, notify::Config::default()) {
            Ok(w) => w,
            Err(e) => {
                error!("failed to create config watcher: {e}");
                return;
            }
        };

        if let Err(e) = watcher.watch(&path, RecursiveMode::NonRecursive) {
            error!("failed to watch {path:?}: {e}");
            return;
        }

        info!("watching {path:?} for config changes");

        for result in rx {
            let event = match result {
                Ok(e) => e,
                Err(e) => {
                    warn!("watcher error: {e}");
                    continue;
                }
            };

            if !matches!(
                event.kind,
                EventKind::Modify(ModifyKind::Data(_)) | EventKind::Create(_)
            ) {
                continue;
            }

            info!("config changed, reloading");
            if let Some(new_cfg) = parse(&path) {
                match shared.write() {
                    Ok(mut guard) => *guard = new_cfg,
                    Err(e) => error!("config lock poisoned: {e}"),
                }
            }
        }
    });
}
