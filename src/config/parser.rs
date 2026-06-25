use kdl::KdlNode;
use niri_ipc::{Window, Workspace};
use regex::Regex;
use tracing::warn;

// ---------------------------------------------------------------------------
// Macros
// ---------------------------------------------------------------------------

macro_rules! parse_config {
    (
        $(#[$attr:meta])*
        $vis:vis struct Config {
            $( $fvis:vis $field:ident : $ty:ty, )*
        }
    ) => {
        $(#[$attr])*
        #[derive(Default)]
        $vis struct Config {
            $($fvis $field: $ty,)*
        }

        $vis fn parse(path: &std::path::Path) -> Option<Config> {
            let src = match std::fs::read_to_string(path) {
                Ok(s) => s,
                Err(e) => { error!("failed to read config {path:?}: {e}"); return None; }
            };
            let doc: KdlDocument = match src.parse() {
                Ok(d) => d,
                Err(e) => { error!("failed to parse config {path:?}: {e}"); return None; }
            };

            let mut config = Config::default();

            $(
                if let Some(node) = doc.get(&$crate::config::parser::to_kebab(stringify!($field))) {
                    config.$field = <$ty>::from_kdl_node(node, stringify!($field));
                } else {
                    warn!("{} was not found in config. Using default.", stringify!($field));
                    config.$field = <$ty>::default();
                }
            )*

            Some(config)
        }

    };
}

macro_rules! parse_features {
    (
        $(
            $(#[$attr:meta])*
            $vis:vis struct $name:ident {
                $( $fvis:vis $field:ident : $ty:ty [$default:expr], )*
            }
        )*
    ) => {
        $(
            $(#[$attr])*
            #[derive(Default)]
            $vis struct $name {
                pub enabled: bool,
                $($fvis $field: $ty,)*
            }

            impl FromKdlNode for $name {
                fn from_kdl_node(node: &KdlNode, _field: &str) -> Self {
                    let enabled: bool = node.get("off").is_none();
                    Self { enabled, $( $field: kdl_node_into::<$ty>(node, &$crate::config::parser::to_kebab(stringify!($field))).unwrap_or_else(|| {
                        warn!("{} was not found in config {node:?}. Using default.", stringify!($field));
                        $default.clone()
                    }), )* }
                }
            }
        )*
    };
}

// ---------------------------------------------------------------------------
// Traits
// ---------------------------------------------------------------------------

pub(crate) trait FromKdlNode: Sized {
    fn from_kdl_node(node: &KdlNode, field: &str) -> Self;
}

pub(crate) trait TryFromKdlNode: Sized {
    fn try_from_kdl_node(node: &KdlNode, field: &str) -> Option<Self>;
}

pub(crate) fn kdl_node_into<T: TryFromKdlNode>(node: &KdlNode, field: &str) -> Option<T> {
    T::try_from_kdl_node(node, field)
}

impl TryFromKdlNode for usize {
    fn try_from_kdl_node(node: &KdlNode, field: &str) -> Option<Self> {
        node.children()
            .map(|children| {
                children
                    .get(field)
                    .and_then(|v| v.get(0))
                    .and_then(|v| v.as_integer())
                    .and_then(|i| {
                        usize::try_from(i)
                            .map_err(|_| {
                                warn!("{i} is invalid usize");
                            })
                            .ok()
                    })
            })
            .flatten()
    }
}

impl TryFromKdlNode for String {
    fn try_from_kdl_node(node: &KdlNode, field: &str) -> Option<Self> {
        node.children()
            .map(|children| {
                children
                    .get(field)
                    .and_then(|v| v.get(0))
                    .and_then(|v| v.as_string())
                    .map(|v| v.to_owned())
            })
            .flatten()
    }
}

impl TryFromKdlNode for Vec<WindowMatch> {
    fn try_from_kdl_node(node: &KdlNode, field: &str) -> Option<Self> {
        node.children()
            .map(|children| {
                children.get(field).and_then(|child| {
                    child.children().map(|children| {
                        children
                            .nodes()
                            .iter()
                            .filter(|n| n.name().value() == "match-window")
                            .filter_map(parse_window_match)
                            .collect()
                    })
                })
            })
            .flatten()
    }
}
impl TryFromKdlNode for Vec<WorkspaceMatch> {
    fn try_from_kdl_node(node: &KdlNode, field: &str) -> Option<Self> {
        node.children()
            .map(|children| {
                children.get(field).and_then(|child| {
                    child.children().map(|children| {
                        children
                            .nodes()
                            .iter()
                            .filter(|n| n.name().value() == "match-workspace")
                            .filter_map(parse_workspace_match)
                            .collect()
                    })
                })
            })
            .flatten()
    }
}

// ---------------------------------------------------------------------------
// Utilities
// ---------------------------------------------------------------------------

/// Convert `snake_case` to `kebab-case`.
pub(crate) fn to_kebab(s: &str) -> String {
    s.replace('_', "-")
}

fn parse_window_match(node: &KdlNode) -> Option<WindowMatch> {
    let app_id = node
        .get("app-id")
        .and_then(|v| v.as_string())
        .map(|s| {
            Regex::new(s)
                .map_err(|e| {
                    warn!("invalid app-id regex {s:?}: {e}");
                    e
                })
                .ok()
        })
        .flatten();

    let title = node
        .get("title")
        .and_then(|v| v.as_string())
        .map(|s| {
            Regex::new(s)
                .map_err(|e| {
                    warn!("invalid title regex {s:?}: {e}");
                    e
                })
                .ok()
        })
        .flatten();

    let is_focused = node.get("is-focused").and_then(|v| v.as_bool());
    let is_floating = node.get("is-floating").and_then(|v| v.as_bool());
    let is_urgent = node.get("is-urgent").and_then(|v| v.as_bool());

    Some(WindowMatch {
        title,
        app_id,
        is_focused,
        is_floating,
        is_urgent,
    })
}

fn parse_workspace_match(node: &KdlNode) -> Option<WorkspaceMatch> {
    let idx = node.get("idx").and_then(|v| v.as_integer()).and_then(|i| {
        u8::try_from(i)
            .map_err(|_| {
                warn!("{i} is invalid workspace idx");
            })
            .ok()
    });

    let name = node
        .get("name")
        .and_then(|v| v.as_string())
        .map(|s| {
            Regex::new(s)
                .map_err(|e| {
                    warn!("invalid name regex {s:?}: {e}");
                    e
                })
                .ok()
        })
        .flatten();

    let output = node
        .get("output")
        .and_then(|v| v.as_string())
        .map(|s| {
            Regex::new(s)
                .map_err(|e| {
                    warn!("invalid output regex {s:?}: {e}");
                    e
                })
                .ok()
        })
        .flatten();

    let is_focused = node.get("is-focused").and_then(|v| v.as_bool());
    let is_active = node.get("is-active").and_then(|v| v.as_bool());
    let is_urgent = node.get("is-urgent").and_then(|v| v.as_bool());

    Some(WorkspaceMatch {
        idx,
        name,
        output,
        is_focused,
        is_active,
        is_urgent,
    })
}

// ---------------------------------------------------------------------------
// Match types
// ---------------------------------------------------------------------------

pub(crate) trait Match<T> {
    fn matches(&self, instance: &T) -> bool;
}

#[derive(Default, Debug, Clone)]
pub(crate) struct WindowMatch {
    pub title: Option<Regex>,
    pub app_id: Option<Regex>,
    pub is_focused: Option<bool>,
    pub is_floating: Option<bool>,
    pub is_urgent: Option<bool>,
}

impl Match<Window> for WindowMatch {
    fn matches(&self, window: &Window) -> bool {
        if let Some(re) = &self.app_id {
            match &window.app_id {
                Some(s) if re.is_match(s) => {}
                _ => return false,
            }
        }
        if let Some(re) = &self.title {
            match &window.title {
                Some(s) if re.is_match(s) => {}
                _ => return false,
            }
        }
        if let Some(a) = self.is_floating {
            if a != window.is_floating {
                return false;
            }
        }
        if let Some(a) = self.is_focused {
            if a != window.is_focused {
                return false;
            }
        }
        if let Some(a) = self.is_urgent {
            if a != window.is_urgent {
                return false;
            }
        }
        true
    }
}

#[derive(Default, Debug, Clone)]
pub(crate) struct WorkspaceMatch {
    pub idx: Option<u8>,
    pub name: Option<Regex>,
    pub output: Option<Regex>,
    pub is_focused: Option<bool>,
    pub is_active: Option<bool>,
    pub is_urgent: Option<bool>,
}

impl Match<Workspace> for WorkspaceMatch {
    fn matches(&self, workspace: &Workspace) -> bool {
        if let Some(re) = &self.name {
            match &workspace.name {
                Some(s) if re.is_match(s) => {}
                _ => return false,
            }
        }
        if let Some(re) = &self.output {
            match &workspace.output {
                Some(s) if re.is_match(s) => {}
                _ => return false,
            }
        }
        if let Some(a) = self.idx {
            if a != workspace.idx {
                return false;
            }
        }
        if let Some(a) = self.is_active {
            if a != workspace.is_active {
                return false;
            }
        }
        if let Some(a) = self.is_focused {
            if a != workspace.is_focused {
                return false;
            }
        }
        if let Some(a) = self.is_urgent {
            if a != workspace.is_urgent {
                return false;
            }
        }
        true
    }
}
