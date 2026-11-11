//! The pages of included notes, kept so that a note shown many times, or a page shown again, does not
//! run the included note's scripts again.
//!
//! What a kept page needs to be right is more than the included note's own text: its scripts read other
//! notes, and so do its views and inputs. So nothing is kept past any change to the vault: the cache
//! compares SQLite's count of rows changed since the connection opened, and empties itself when it
//! moves. The entry also holds the text it was built from, and is dropped after a minute, since a
//! relative time ("3 days ago") changes without a write.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use rusqlite::Connection;

use crate::deps::Deps;
use crate::node::Node;

const TTL: Duration = Duration::from_secs(60);
const MAX_ENTRIES: usize = 200;

struct Entry {
    content: String,
    page: Node,
    reads: Deps,
    at: Instant,
}

#[derive(Default)]
struct Inner {
    /// The vault's count of changed rows when the entries were made.
    generation: i64,
    entries: HashMap<String, Entry>,
}

/// Kept pages, for one open vault. It lives with the connection, so a vault that is closed or
/// replaced starts with none.
#[derive(Default)]
pub struct PageCache {
    inner: RefCell<Inner>,
}

fn generation(conn: &Connection) -> i64 {
    // an error counts as a change: nothing is kept
    conn.query_row("SELECT total_changes()", [], |r| r.get(0)).unwrap_or(-1)
}

impl PageCache {
    /// The page kept for this note, if it was built from this text since the vault last changed.
    pub fn get(&self, conn: &Connection, id: &str, content: &str) -> Option<(Node, Deps)> {
        let mut inner = self.inner.borrow_mut();
        let now = generation(conn);
        if inner.generation != now {
            inner.entries.clear();
            inner.generation = now;
            return None;
        }
        let entry = inner.entries.get(id)?;
        (entry.content == content && entry.at.elapsed() < TTL).then(|| (entry.page.clone(), entry.reads.clone()))
    }

    pub fn put(&self, conn: &Connection, id: &str, content: &str, page: &Node, reads: Deps) {
        let mut inner = self.inner.borrow_mut();
        let now = generation(conn);
        if inner.generation != now || inner.entries.len() >= MAX_ENTRIES {
            inner.entries.clear();
            inner.generation = now;
        }
        inner.entries.insert(id.to_string(), Entry { content: content.to_string(), page: page.clone(), reads, at: Instant::now() });
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.inner.borrow().entries.len()
    }
}
