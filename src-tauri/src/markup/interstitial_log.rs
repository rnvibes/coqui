//! `<interstitial-log/>`: the fields of the note that are named for a time of the day (`09:31`) as a table of the time and what
//! happened then, in time order, under a first row with the box to log the next entry and the time it will have. What happened is the field's text read as
//! markup, so a checklist in it can be ticked: its boxes say which field they are in.

use super::passes::{resolve, Vault};
use super::parse_full;
use crate::node::Node;

/// Whether a field name is a time of day as the log keeps it: two digits, a colon, two digits (`09:31`). Written with the
/// zeros so that the names sort in the order of the day.
pub fn is_time_key(name: &str) -> bool {
    let b = name.as_bytes();
    b.len() == 5 && b[2] == b':' && b[..2].iter().chain(&b[3..]).all(u8::is_ascii_digit) && &name[..2] < "24" && &name[3..] < "60"
}

/// `09:31` as it is read on the page: `9:31`.
fn label(key: &str) -> String {
    format!("{}:{}", key[..2].trim_start_matches('0').parse::<u32>().unwrap_or(0), &key[3..])
}

/// A box in an entry belongs to the field the entry is in, with the position of the box in that field's text.
fn stamp(node: &mut Node, note: &str, field: &str) {
    match node {
        Node::Text(_) => {}
        Node::Fragment(children) => children.iter_mut().for_each(|c| stamp(c, note, field)),
        Node::Element { children, .. } => children.iter_mut().for_each(|c| stamp(c, note, field)),
        Node::Rana(r) => {
            let crate::node::Rana::Task { at, owner, .. } = &mut **r;
            if at.is_some() {
                *owner = Some(crate::node::TaskOwner { note: note.to_string(), field: Some(field.to_string()) });
            }
            crate::tree::kids_mut(r).for_each(|c| stamp(c, note, field));
        }
    }
}

/// What the tag says of itself.
pub(crate) struct Options {
    /// The entries run from the end of the day.
    pub descending: bool,
    /// The day the log is for (`YYYY-MM-DD`).
    pub date: Option<String>,
    /// `disabled` or `disabled="false"` as written; none when the tag does not say.
    pub disabled: Option<bool>,
    /// Whether the input box grabs focus (`true` by default).
    pub focus: bool,
}

impl Options {
    pub(crate) fn from_attrs(attrs: &[(String, String)]) -> Self {
        let get = |k: &str| attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        Options {
            descending: get("sort").as_deref() == Some("descending"),
            date: get("date"),
            disabled: get("disabled").map(|d| d == "true"),
            focus: get("focus").is_none_or(|f| f != "false"),
        }
    }

    /// Whether the box to log an entry is shown. What the tag says of `disabled` decides; with nothing said,
    /// a log for a day that is not `today`, or in a note created more than 24 hours ago, is disabled by itself.
    pub(crate) fn box_shown(&self, now: &jiff::Zoned, created: Option<jiff::Timestamp>) -> bool {
        match self.disabled {
            Some(disabled) => !disabled,
            None => {
                let today = now.date().to_string();
                let same_day = self.date.as_deref().is_none_or(|day| day == today);
                let within_24h = created.is_none_or(|c| now.timestamp().duration_since(c) <= jiff::SignedDuration::from_hours(24));
                same_day && within_24h
            }
        }
    }
}

/// The log of the note in scope. With no note in scope (a field, say) there is nothing to log into.
pub(super) fn build(vault: &dyn Vault, scope: Option<&str>, stack: &mut Vec<String>, options: &Options, now: &jiff::Zoned) -> Node {
    let descending = options.descending;
    let Some(id) = scope else { return Node::Fragment(vec![]) };
    let created = vault.value(id, "created").and_then(|s| s.parse::<jiff::Timestamp>().ok());
    let mut keys: Vec<String> = vault.note_data(id).map(|d| d.fields.into_iter().map(|(name, _)| name).filter(|n| is_time_key(n)).collect()).unwrap_or_default();
    keys.sort();
    if descending {
        keys.reverse();
    }

    let mut rows = Vec::new();
    for key in keys {
        let text = vault.value(id, &format!("fields.{key}")).unwrap_or_default();
        let marker = format!("interstitial-log:{id}:{key}");
        let mut entry = if stack.contains(&marker) || stack.len() >= 8 {
            Node::el_attrs("span", vec![("class", "error".into())], vec![Node::text("this entry loops or nests too deeply")])
        } else {
            let mut tree = parse_full(&text).tree;
            stamp(&mut tree, id, &key);
            stack.push(marker);
            resolve(&mut tree, vault, Some(id), stack);
            stack.pop();
            tree
        };
        if !super::block::is_block(&entry) {
            entry = Node::el("p", vec![entry]);
        }
        // the row says which field it is, for the buttons the window puts under the time
        rows.push(Node::el_attrs(
            "tr",
            vec![("data-log-entry", key.clone()), ("data-log-entry-note", id.to_string())],
            vec![Node::el_attrs("td", vec![("class", "interstitial-time".into())], vec![Node::text(label(&key))]), Node::el_attrs("td", vec![("class", "interstitial-text".into())], vec![entry])],
        ));
    }

    // a disabled log shows its entries and has no box to add to them
    if !options.box_shown(now, created) {
        if rows.is_empty() {
            return Node::Fragment(vec![]);
        }
        return Node::el_attrs("div", vec![("class", "interstitial-log-box".into())], vec![Node::el_attrs("table", vec![("class", "interstitial-log".into())], vec![Node::el("tbody", rows)])]);
    }

    // the box is the first row, under a clock the window keeps (`interstitial-now`): the time an entry made now will have
    let mut input_attrs = vec![
        ("type", "text".into()),
        ("class", "interstitial-log-input".into()),
        ("placeholder", "Log what is happening now".into()),
        ("aria-label", "New log entry".into()),
        ("data-log-note", id.to_string()),
    ];
    if options.focus {
        input_attrs.push(("data-log-focus", "true".into()));
    }
    let entry_box = Node::el_attrs("input", input_attrs, vec![]);
    rows.insert(
        0,
        Node::el_attrs(
            "tr",
            vec![("class", "interstitial-entry".into())],
            vec![Node::el_attrs("td", vec![("class", "interstitial-time interstitial-now".into())], vec![]), Node::el_attrs("td", vec![("class", "interstitial-text".into())], vec![entry_box])],
        ),
    );
    let parts = vec![Node::el_attrs("table", vec![("class", "interstitial-log".into())], vec![Node::el("tbody", rows)])];
    Node::el_attrs("div", vec![("class", "interstitial-log-box".into())], parts)
}

/// Whether `tree` has at least one `<interstitial-log/>` whose input box is enabled at `now`.
pub(crate) fn accepts_input(tree: &Node, now: &jiff::Zoned, created: Option<jiff::Timestamp>) -> bool {
    match tree {
        Node::Text(_) => false,
        Node::Fragment(children) => children.iter().any(|c| accepts_input(c, now, created)),
        Node::Element { tag, attrs, children } => {
            if tag == "note-interstitial-log" {
                return Options::from_attrs(attrs).box_shown(now, created);
            }
            children.iter().any(|c| accepts_input(c, now, created))
        }
        Node::Rana(r) => crate::tree::kids(r).any(|c| accepts_input(c, now, created)),
    }
}
