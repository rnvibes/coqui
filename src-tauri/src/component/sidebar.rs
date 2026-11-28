//! The Files panel. The rail, the Notes panel and Settings are the page's own (ui/sidebar.js, ui/notes-panel.js,
//! ui/settings-panel.js). What the user can do with what is drawn here is said by `data-*` attributes, which
//! ui/sidebar.js acts on.

use super::{CQComponent, Cx};
use crate::node::Node;

/// What a place is called (see `PLACES`).
pub(super) fn label_of(cx: &Cx, location: &str) -> String {
    cx.note_at(location).map(|p| p.label.to_string()).unwrap_or_else(|| location.to_string())
}

/// The Files panel: where the file browser is put (ui/aside.js draws it, from `list_dir`).
pub struct Files;

impl CQComponent for Files {
    fn name(&self) -> &'static str {
        "files"
    }
    fn draw(&self, cx: &Cx) -> Result<Node, String> {
        Ok(Node::el_attrs("div", vec![("class", "file-explorer-mount".into()), ("data-mount", "files".into()), ("data-location", cx.location.to_string())], vec![]))
    }
}
