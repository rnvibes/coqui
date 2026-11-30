//! How the app performs as a vault grows, kept to be looked at later (Settings ▸ Vault ▸ Performance, `:performance`).
//!
//! It is kept outside the vault, in `performance.sqlite` in the app's data folder: it would change what it measures if
//! it were in the vault, and backups, exports and syncing would carry it. So it holds nothing of what a vault says: counts,
//! sizes and times only, never a title, a search or a note's text. A statement is kept by its shape, with every quoted
//! string and number in it made `?`.
//!
//! Two kinds of row:
//! - a snapshot of a vault (how many notes, how big its parts are) when it is opened, when it is closed, once a day while
//!   it is open, and when the page is looked at;
//! - how long things took, counted per day in buckets that double (1, 2, 4, 8… µs), so a year of use is a few thousand
//!   rows and p50 and p95 can still be read from them. Commands that are felt (open, search, render, save) are timed
//!   whole, and every SQL statement a vault runs is timed by SQLite itself.
//!
//! Every row says whether the app was a debug build (several times slower, so not to be mixed with release), its version,
//! and whether the vault had just been opened (cold) or not (warm). Times are kept in memory and written once a minute and
//! when a vault closes, so measuring adds no write to what is measured.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use rusqlite::trace::{TraceEvent, TraceEventCodes};
use rusqlite::{params, Connection};
use serde::Serialize;

/// How long after a vault is opened its times count as cold: its pages are still being read from the disk and decrypted.
const COLD: Duration = Duration::from_secs(120);
/// How often what was timed is written.
const FLUSH: Duration = Duration::from_secs(60);
/// The most statement shapes kept for a vault in a day; the rest are counted together.
const SHAPES: usize = 300;
const OTHER_SHAPES: &str = "(other statements)";
/// The key in the vault's `app_data` that names it here, so that its history follows it when the file is moved.
const ID_KEY: &str = "performance_id";

pub const BUILD: &str = if cfg!(debug_assertions) { "debug" } else { "release" };
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS snapshot (
    vault       TEXT NOT NULL,
    at          TEXT NOT NULL,
    reason      TEXT NOT NULL,
    build       TEXT NOT NULL,
    version     TEXT NOT NULL,
    notes       INTEGER NOT NULL,
    images      INTEGER NOT NULL,
    locked      INTEGER NOT NULL,
    tags        INTEGER NOT NULL,
    links       INTEGER NOT NULL,
    fields      INTEGER NOT NULL,
    text_bytes  INTEGER NOT NULL,
    image_bytes INTEGER NOT NULL,
    db_bytes    INTEGER NOT NULL,
    free_bytes  INTEGER NOT NULL,
    wal_bytes   INTEGER NOT NULL,
    index_bytes INTEGER
);
CREATE INDEX IF NOT EXISTS snapshot_vault_at ON snapshot(vault, at);
CREATE TABLE IF NOT EXISTS timing (
    vault    TEXT NOT NULL,
    day      TEXT NOT NULL,
    build    TEXT NOT NULL,
    version  TEXT NOT NULL,
    kind     TEXT NOT NULL,
    name     TEXT NOT NULL,
    warm     INTEGER NOT NULL,
    bucket   INTEGER NOT NULL,
    count    INTEGER NOT NULL,
    total_us INTEGER NOT NULL,
    max_us   INTEGER NOT NULL,
    PRIMARY KEY (vault, day, build, version, kind, name, warm, bucket)
) WITHOUT ROWID;
";

struct Perf {
    store: PathBuf,
    inner: Mutex<Inner>,
    /// The store's connection, apart from `inner` so that writing never holds up what is being timed.
    conn: Mutex<Option<Connection>>,
}

#[derive(Default)]
struct Inner {
    /// Open vaults, by the path of their file.
    vaults: HashMap<String, Open>,
    pending: HashMap<Key, Agg>,
    /// The statement shapes seen for a vault on a day, to keep to `SHAPES`.
    shapes: HashMap<(String, String), HashSet<String>>,
}

struct Open {
    id: String,
    opened: Instant,
    snapshot: Instant,
}

#[derive(Hash, PartialEq, Eq, Clone, Debug)]
struct Key {
    vault: String,
    day: String,
    kind: &'static str,
    name: String,
    warm: bool,
    bucket: u8,
}

#[derive(Default, Clone, Copy, Debug, PartialEq)]
struct Agg {
    count: u64,
    total_us: u64,
    max_us: u64,
}

static PERF: OnceLock<Perf> = OnceLock::new();

thread_local! {
    /// The file of the vault this thread last held: what the statements it runs are counted for.
    static CURRENT: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Set while a snapshot is taken, so that its own statements are not counted.
    static QUIET: RefCell<bool> = const { RefCell::new(false) };
    /// When the statements this thread is running started.
    static CLOCK: RefCell<Clock> = RefCell::default();
}

/// Times statements from when SQLite starts one to when it finishes it. SQLite's own time for a statement is only to the
/// millisecond here, which reads most of them as 0. A statement can start while another is still going (one read row by
/// row while others run), so each SQL text has a stack of starts.
#[derive(Default)]
struct Clock {
    started: HashMap<String, Vec<Instant>>,
}

impl Clock {
    fn start(&mut self, sql: &str, at: Instant) {
        // a trigger's own steps are said as a comment, and finish with the statement that set them off
        if sql.trim_start().starts_with("--") { return; }
        // a start with no finish is not kept for ever
        if self.started.len() > 64 { self.started.clear(); }
        self.started.entry(sql.to_string()).or_default().push(at);
    }

    fn stop(&mut self, sql: &str, at: Instant) -> Option<Duration> {
        let starts = self.started.get_mut(sql)?;
        let start = starts.pop()?;
        if starts.is_empty() { self.started.remove(sql); }
        Some(at.duration_since(start))
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

fn today() -> String { jiff::Zoned::now().date().to_string() }

/// The bucket a time falls in: `b` holds [2^b, 2^(b+1)) µs, and 0 everything under 2 µs.
fn bucket(us: u64) -> u8 { if us < 2 { 0 } else { (63 - us.leading_zeros()) as u8 } }

/// What a bucket stands for when percentiles are read: its middle, on the doubling scale.
fn bucket_us(b: u8) -> f64 { if b == 0 { 1.0 } else { 2f64.powi(b as i32) * std::f64::consts::SQRT_2 } }

/// The value under which `q` of the counts fall, from `(bucket, count)` pairs.
fn percentile(buckets: &[(u8, u64)], q: f64) -> f64 {
    let mut sorted = buckets.to_vec();
    sorted.sort_by_key(|(b, _)| *b);
    let total: u64 = sorted.iter().map(|(_, c)| c).sum();
    if total == 0 { return 0.0; }
    let want = (q * total as f64).ceil().max(1.0) as u64;
    let mut seen = 0;
    for (b, c) in &sorted {
        seen += c;
        if seen >= want { return bucket_us(*b); }
    }
    bucket_us(sorted.last().map_or(0, |(b, _)| *b))
}

/// A statement as it is kept: quoted strings and numbers made `?`, spaces made one, and no longer than 200 characters. So
/// nothing a note says, or a search asked, is kept, even from a query a note wrote.
pub fn shape(sql: &str) -> String {
    let mut out = String::with_capacity(sql.len().min(220));
    let mut chars = sql.chars().peekable();
    let mut prev: Option<char> = None;
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                // to the closing quote, '' being a quote inside
                loop {
                    match chars.next() {
                        None => break,
                        Some('\'') if chars.peek() == Some(&'\'') => { chars.next(); }
                        Some('\'') => break,
                        _ => {}
                    }
                }
                out.push('?');
                prev = Some('?');
            }
            c if c.is_ascii_digit() && !prev.is_some_and(|p| p.is_alphanumeric() || p == '_' || p == '?' || p == '$' || p == ':' || p == '@') => {
                while chars.peek().is_some_and(|d| d.is_ascii_digit() || *d == '.') { chars.next(); }
                if !out.ends_with('?') { out.push('?'); }
                prev = Some('?');
            }
            c if c.is_whitespace() => {
                if !out.is_empty() && !out.ends_with(' ') { out.push(' '); }
                prev = Some(' ');
            }
            c => {
                out.push(c);
                prev = Some(c);
            }
        }
        if out.chars().count() >= 200 {
            out.push('…');
            break;
        }
    }
    out.trim_end().to_string()
}

impl Inner {
    fn record(&mut self, path: &str, kind: &'static str, name: &str, took: Duration) {
        let Some(open) = self.vaults.get(path) else { return };
        let vault = open.id.clone();
        let warm = open.opened.elapsed() >= COLD;
        let day = today();
        let mut name = name.to_string();
        if kind == "sql" {
            let seen = self.shapes.entry((vault.clone(), day.clone())).or_default();
            if !seen.contains(&name) {
                if seen.len() >= SHAPES { name = OTHER_SHAPES.into(); } else { seen.insert(name.clone()); }
            }
        }
        let us = took.as_micros().min(u64::MAX as u128) as u64;
        let agg = self.pending.entry(Key { vault, day, kind, name, warm, bucket: bucket(us) }).or_default();
        agg.count += 1;
        agg.total_us += us;
        agg.max_us = agg.max_us.max(us);
    }
}

/// Start keeping what is measured, in `dir`. Until this is called (as in tests) nothing is measured.
pub fn init(dir: PathBuf) {
    if std::fs::create_dir_all(&dir).is_err() { return; }
    let perf = Perf { store: dir.join("performance.sqlite"), inner: Mutex::default(), conn: Mutex::default() };
    if PERF.set(perf).is_ok() {
        std::thread::spawn(|| loop {
            std::thread::sleep(FLUSH);
            flush();
        });
    }
}

/// Say which vault this thread is now working in (`vault::hold` does, each time a vault is taken).
pub fn working_in(conn: &Connection) {
    if PERF.get().is_none() { return; }
    let path = conn.path().filter(|p| !p.is_empty());
    CURRENT.with(|c| {
        let mut c = c.borrow_mut();
        if c.as_deref() != path { *c = path.map(str::to_string); }
    });
}

fn on_trace(event: TraceEvent<'_>) {
    let now = Instant::now();
    let (sql, sqlite_took) = match event {
        TraceEvent::Stmt(_, sql) => return CLOCK.with(|c| c.borrow_mut().start(sql, now)),
        TraceEvent::Profile(stmt, took) => (stmt.sql().into_owned(), took),
        _ => return,
    };
    // ours to the microsecond, or SQLite's to the millisecond if the start was missed
    let took = CLOCK.with(|c| c.borrow_mut().stop(&sql, now)).unwrap_or(sqlite_took);
    if QUIET.with(|q| *q.borrow()) { return; }
    let Some(perf) = PERF.get() else { return };
    let Some(path) = CURRENT.with(|c| c.borrow().clone()) else { return };
    let name = shape(&sql);
    if name.is_empty() { return; }
    lock(&perf.inner).record(&path, "sql", &name, took);
}

/// A vault was opened: give it a name here if it has none, time its statements, and take its first snapshot. A vault with
/// no file (a scratch one) is not measured.
pub fn opened(conn: &Connection) {
    let Some(perf) = PERF.get() else { return };
    let Some(path) = conn.path().filter(|p| !p.is_empty()).map(str::to_string) else { return };
    let id = match crate::app_data::get(conn, crate::app_data::VAULT, ID_KEY) {
        Ok(Some(id)) => id,
        Ok(None) => {
            let id = uuid::Uuid::new_v4().to_string();
            if crate::app_data::set(conn, crate::app_data::VAULT, ID_KEY, &id).is_err() { return; }
            id
        }
        Err(_) => return,
    };
    let now = Instant::now();
    lock(&perf.inner).vaults.insert(path, Open { id, opened: now, snapshot: now });
    conn.trace_v2(TraceEventCodes::SQLITE_TRACE_STMT | TraceEventCodes::SQLITE_TRACE_PROFILE, Some(on_trace));
    working_in(conn);
    snapshot(conn, "open");
}

/// A vault is about to close: its last snapshot, and what was timed in it written.
pub fn closing(conn: &Connection) {
    let Some(perf) = PERF.get() else { return };
    let Some(path) = conn.path().filter(|p| !p.is_empty()) else { return };
    if !lock(&perf.inner).vaults.contains_key(path) { return; }
    snapshot(conn, "close");
    conn.trace_v2(TraceEventCodes::empty(), None);
    lock(&perf.inner).vaults.remove(path);
    flush();
}

/// A snapshot of an open vault once a day, however long it is kept open. Cheap to call often.
pub fn daily(conn: &Connection) {
    let Some(perf) = PERF.get() else { return };
    let Some(path) = conn.path() else { return };
    let due = lock(&perf.inner).vaults.get(path).is_some_and(|v| v.snapshot.elapsed() >= Duration::from_secs(24 * 3600));
    if due { snapshot(conn, "daily"); }
}

/// Time a command, for the vault of `conn`, until what this gives is dropped.
pub fn time(conn: &Connection, name: &'static str) -> Timer {
    Timer { path: PERF.get().and(conn.path()).map(str::to_string), name, start: Instant::now() }
}

/// Count a command that was timed by hand (opening a vault, before it had a connection to time it with).
pub fn took(conn: &Connection, name: &'static str, took: Duration) {
    let (Some(perf), Some(path)) = (PERF.get(), conn.path()) else { return };
    lock(&perf.inner).record(path, "command", name, took);
}

pub struct Timer {
    path: Option<String>,
    name: &'static str,
    start: Instant,
}

impl Drop for Timer {
    fn drop(&mut self) {
        let (Some(perf), Some(path)) = (PERF.get(), self.path.as_deref()) else { return };
        lock(&perf.inner).record(path, "command", self.name, self.start.elapsed());
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub at: String,
    pub reason: String,
    pub build: String,
    pub version: String,
    pub notes: i64,
    pub images: i64,
    pub locked: i64,
    pub tags: i64,
    pub links: i64,
    pub fields: i64,
    pub text_bytes: i64,
    pub image_bytes: i64,
    pub db_bytes: i64,
    pub free_bytes: i64,
    pub wal_bytes: i64,
    /// None where SQLite was built without the table that tells how big each table is.
    pub index_bytes: Option<i64>,
}

/// What a vault is now: how many of each thing, and how big each part is.
pub fn measure(conn: &Connection) -> Result<Snapshot, String> {
    let e = |e: rusqlite::Error| e.to_string();
    // a number, whether SQLite gives it as one or as text: SQLCipher answers some pragmas (page_size) with text
    let one = |sql: &str| {
        conn.query_row(sql, [], |r| match r.get_ref(0)? {
            rusqlite::types::ValueRef::Integer(n) => Ok(n),
            rusqlite::types::ValueRef::Text(t) => std::str::from_utf8(t).ok().and_then(|t| t.trim().parse().ok()).ok_or(rusqlite::Error::InvalidColumnType(0, "a number".into(), rusqlite::types::Type::Text)),
            other => Err(rusqlite::Error::InvalidColumnType(0, "a number".into(), other.data_type())),
        })
        .map_err(e)
    };
    let page_size = one("PRAGMA page_size")?;
    let wal_bytes = conn.path().filter(|p| !p.is_empty()).and_then(|p| std::fs::metadata(format!("{p}-wal")).ok()).map_or(0, |m| m.len() as i64);
    // the full-text index is the tables FTS5 keeps for `note_search`; dbstat is read a table at a time, which is quick
    let index_bytes = (|| {
        let mut stmt = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE 'note\\_search%' ESCAPE '\\'").ok()?;
        let names: Vec<String> = stmt.query_map([], |r| r.get(0)).ok()?.collect::<Result<_, _>>().ok()?;
        let mut sum = 0;
        for name in names {
            sum += conn.query_row("SELECT coalesce(sum(pgsize), 0) FROM dbstat WHERE name = ?1 AND aggregate = TRUE", [&name], |r| r.get::<_, i64>(0)).ok()?;
        }
        Some(sum)
    })();
    let (notes, images, locked, text_bytes, image_bytes) = conn
        .query_row(
            "SELECT coalesce(sum(content_type NOT LIKE 'image/%'), 0), coalesce(sum(content_type LIKE 'image/%'), 0), coalesce(sum(content_type = ?1), 0), \
                    coalesce(sum(length(CAST(content AS BLOB))), 0), coalesce(sum(CASE WHEN content_type LIKE 'image/%' THEN length(data) END), 0) FROM notes",
            [crate::content_type::ENCRYPTED],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .map_err(e)?;
    Ok(Snapshot {
        at: jiff::Timestamp::now().to_string(),
        reason: String::new(),
        build: BUILD.into(),
        version: VERSION.into(),
        notes,
        images,
        locked,
        tags: one("SELECT count(DISTINCT tag) FROM note_tag")?,
        links: one("SELECT count(*) FROM note_edge")?,
        fields: one("SELECT count(*) FROM note_field")?,
        text_bytes,
        image_bytes,
        db_bytes: one("PRAGMA page_count")? * page_size,
        free_bytes: one("PRAGMA freelist_count")? * page_size,
        wal_bytes,
        index_bytes,
    })
}

/// Take a snapshot of an open vault and keep it. What goes wrong is only said on the console: measuring never gets in
/// the way.
fn snapshot(conn: &Connection, reason: &str) {
    let Some(perf) = PERF.get() else { return };
    let Some(path) = conn.path() else { return };
    let Some(id) = lock(&perf.inner).vaults.get(path).map(|v| v.id.clone()) else { return };
    QUIET.with(|q| *q.borrow_mut() = true);
    let measured = measure(conn);
    QUIET.with(|q| *q.borrow_mut() = false);
    let snap = match measured {
        Ok(s) => Snapshot { reason: reason.into(), ..s },
        Err(e) => return eprintln!("performance: a vault could not be measured: {e}"),
    };
    if let Some(v) = lock(&perf.inner).vaults.get_mut(path) { v.snapshot = Instant::now(); }
    let written = with_store(perf, |db| {
        db.execute(
            "INSERT INTO snapshot VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            params![id, snap.at, snap.reason, snap.build, snap.version, snap.notes, snap.images, snap.locked, snap.tags, snap.links, snap.fields,
                    snap.text_bytes, snap.image_bytes, snap.db_bytes, snap.free_bytes, snap.wal_bytes, snap.index_bytes],
        )
        .map(|_| ())
    });
    if let Err(e) = written { eprintln!("performance: a snapshot could not be kept: {e}"); }
}

fn open_store(path: &std::path::Path) -> rusqlite::Result<Connection> {
    let db = Connection::open(path)?;
    db.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")?;
    db.execute_batch(SCHEMA)?;
    Ok(db)
}

fn with_store<T>(perf: &Perf, work: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T, String> {
    let mut conn = lock(&perf.conn);
    if conn.is_none() { *conn = Some(open_store(&perf.store).map_err(|e| e.to_string())?); }
    work(conn.as_ref().expect("opened above")).map_err(|e| e.to_string())
}

fn write(db: &Connection, pending: &HashMap<Key, Agg>) -> rusqlite::Result<()> {
    let tx = db.unchecked_transaction()?;
    {
        let mut stmt = tx.prepare(
            "INSERT INTO timing VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) \
             ON CONFLICT DO UPDATE SET count = count + excluded.count, total_us = total_us + excluded.total_us, max_us = max(max_us, excluded.max_us)",
        )?;
        for (k, a) in pending {
            stmt.execute(params![k.vault, k.day, BUILD, VERSION, k.kind, k.name, k.warm, k.bucket, a.count as i64, a.total_us as i64, a.max_us as i64])?;
        }
    }
    tx.commit()
}

/// Write what was timed since the last time.
pub fn flush() {
    let Some(perf) = PERF.get() else { return };
    let pending = std::mem::take(&mut lock(&perf.inner).pending);
    if pending.is_empty() { return; }
    if let Err(e) = with_store(perf, |db| write(db, &pending)) {
        eprintln!("performance: what was timed could not be kept: {e}");
    }
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Daily {
    pub day: String,
    pub name: String,
    pub build: String,
    pub warm: bool,
    pub count: u64,
    pub total_us: u64,
    pub max_us: u64,
    pub p50_us: f64,
    pub p95_us: f64,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Statement {
    pub shape: String,
    pub count: u64,
    pub total_us: u64,
    pub max_us: u64,
    pub p50_us: f64,
    pub p95_us: f64,
}

#[derive(Serialize, Debug)]
pub struct Report {
    /// The build the app is now, and the one this report is of ("release", "debug" or "all").
    pub build: &'static str,
    pub showing: String,
    pub version: &'static str,
    pub open_seconds: u64,
    pub now: Option<Snapshot>,
    pub snapshots: Vec<Snapshot>,
    /// Commands, a row a day.
    pub daily: Vec<Daily>,
    /// The statements that took longest in all over the last 30 days, the slowest first.
    pub statements: Vec<Statement>,
    pub store_bytes: u64,
}

type Buckets = Vec<(u8, u64)>;

fn read_report(db: &Connection, vault: &str, showing: &str) -> rusqlite::Result<(Vec<Snapshot>, Vec<Daily>, Vec<Statement>)> {
    let any = showing == "all";
    let mut stmt = db.prepare(
        "SELECT at, reason, build, version, notes, images, locked, tags, links, fields, text_bytes, image_bytes, db_bytes, free_bytes, wal_bytes, index_bytes \
         FROM snapshot WHERE vault = ?1 AND (?2 OR build = ?3) ORDER BY at",
    )?;
    let snapshots = stmt
        .query_map(params![vault, any, showing], |r| {
            Ok(Snapshot {
                at: r.get(0)?, reason: r.get(1)?, build: r.get(2)?, version: r.get(3)?, notes: r.get(4)?, images: r.get(5)?, locked: r.get(6)?,
                tags: r.get(7)?, links: r.get(8)?, fields: r.get(9)?, text_bytes: r.get(10)?, image_bytes: r.get(11)?, db_bytes: r.get(12)?,
                free_bytes: r.get(13)?, wal_bytes: r.get(14)?, index_bytes: r.get(15)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    // commands: a row a day, a name, a build and warm or cold
    let mut days: std::collections::BTreeMap<(String, String, String, bool), (Agg, Buckets)> = Default::default();
    let mut stmt = db.prepare(
        "SELECT day, name, build, warm, bucket, sum(count), sum(total_us), max(max_us) FROM timing \
         WHERE vault = ?1 AND kind = 'command' AND (?2 OR build = ?3) GROUP BY day, name, build, warm, bucket",
    )?;
    let mut rows = stmt.query(params![vault, any, showing])?;
    while let Some(r) = rows.next()? {
        let entry = days.entry((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)).or_default();
        let (count, total, max) = (r.get::<_, i64>(5)? as u64, r.get::<_, i64>(6)? as u64, r.get::<_, i64>(7)? as u64);
        entry.0.count += count;
        entry.0.total_us += total;
        entry.0.max_us = entry.0.max_us.max(max);
        entry.1.push((r.get::<_, i64>(4)? as u8, count));
    }
    let daily = days
        .into_iter()
        .map(|((day, name, build, warm), (a, b))| Daily { day, name, build, warm, count: a.count, total_us: a.total_us, max_us: a.max_us, p50_us: percentile(&b, 0.5).min(a.max_us as f64), p95_us: percentile(&b, 0.95).min(a.max_us as f64) })
        .collect();

    // statements over the last 30 days, warm only: cold reads are the disk's, not the statement's
    let since = jiff::Zoned::now().date().checked_sub(jiff::Span::new().days(30)).map(|d| d.to_string()).unwrap_or_default();
    let mut shapes: HashMap<String, (Agg, Buckets)> = HashMap::new();
    let mut stmt = db.prepare(
        "SELECT name, bucket, sum(count), sum(total_us), max(max_us) FROM timing \
         WHERE vault = ?1 AND kind = 'sql' AND warm AND day >= ?2 AND (?3 OR build = ?4) GROUP BY name, bucket",
    )?;
    let mut rows = stmt.query(params![vault, since, any, showing])?;
    while let Some(r) = rows.next()? {
        let entry = shapes.entry(r.get(0)?).or_default();
        let (count, total, max) = (r.get::<_, i64>(2)? as u64, r.get::<_, i64>(3)? as u64, r.get::<_, i64>(4)? as u64);
        entry.0.count += count;
        entry.0.total_us += total;
        entry.0.max_us = entry.0.max_us.max(max);
        entry.1.push((r.get::<_, i64>(1)? as u8, count));
    }
    let mut statements: Vec<Statement> = shapes
        .into_iter()
        .map(|(shape, (a, b))| Statement { shape, count: a.count, total_us: a.total_us, max_us: a.max_us, p50_us: percentile(&b, 0.5).min(a.max_us as f64), p95_us: percentile(&b, 0.95).min(a.max_us as f64) })
        .collect();
    statements.sort_by(|a, b| b.total_us.cmp(&a.total_us));
    statements.truncate(25);
    Ok((snapshots, daily, statements))
}

/// What the Performance page shows for the vault of `conn`: a snapshot taken now, then all that was kept.
pub fn report(conn: &Connection, showing: &str) -> Result<Report, String> {
    let showing = if matches!(showing, "release" | "debug" | "all") { showing } else { BUILD };
    let perf = PERF.get().ok_or("performance is not being measured")?;
    let Some(path) = conn.path().filter(|p| !p.is_empty()) else {
        return Err("a scratch vault is not measured: save it to a file first".into());
    };
    let (id, open_seconds) = lock(&perf.inner).vaults.get(path).map(|v| (v.id.clone(), v.opened.elapsed().as_secs())).ok_or("this vault is not being measured")?;
    snapshot(conn, "review");
    flush();
    QUIET.with(|q| *q.borrow_mut() = true);
    let now = measure(conn).ok();
    QUIET.with(|q| *q.borrow_mut() = false);
    let (snapshots, daily, statements) = with_store(perf, |db| read_report(db, &id, showing))?;
    let store_bytes = [String::new(), "-wal".into()].iter().filter_map(|s| std::fs::metadata(format!("{}{s}", perf.store.display())).ok()).map(|m| m.len()).sum();
    Ok(Report { build: BUILD, showing: showing.into(), version: VERSION, open_seconds, now, snapshots, daily, statements, store_bytes })
}

#[tauri::command(async)]
pub fn performance_report(state: crate::session::VaultState, build: Option<String>) -> Result<Report, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or("no vault is open")?;
    report(&session.conn, build.as_deref().unwrap_or(BUILD))
}

/// The page says how long showing a note took there: `draw_us` to put the page in and draw its charts, math and code;
/// `total_us` from asking for the page to having it drawn, which is the time that is felt.
#[tauri::command(async)]
pub fn performance_shown(state: crate::session::VaultState, draw_us: u64, total_us: u64) {
    let guard = crate::vault::hold(&state.session);
    if let Some(session) = guard.as_ref() {
        took(&session.conn, "draw", Duration::from_micros(draw_us));
        took(&session.conn, "show note", Duration::from_micros(total_us));
    }
}

/// Whether the store at `path` has kept anything for a vault: for tests.
#[cfg(test)]
fn count(db: &Connection, table: &str) -> i64 { db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_statement_keeps_its_shape_and_nothing_it_was_given() {
        assert_eq!(shape("SELECT  id FROM notes\n WHERE title = 'my secret diary' AND n > 42"), "SELECT id FROM notes WHERE title = ? AND n > ?");
        assert_eq!(shape("SELECT 'it''s' , 3.14, x1, ?1, :name2"), "SELECT ? , ?, x1, ?1, :name2");
        assert_eq!(shape("INSERT INTO t VALUES (1, 2, 3)"), "INSERT INTO t VALUES (?, ?, ?)");
        assert!(shape(&"x".repeat(500)).chars().count() <= 201);
    }

    #[test]
    fn times_fall_in_doubling_buckets_and_percentiles_are_read_from_them() {
        assert_eq!(bucket(0), 0);
        assert_eq!(bucket(1), 0);
        assert_eq!(bucket(2), 1);
        assert_eq!(bucket(3), 1);
        assert_eq!(bucket(1000), 9);
        let b = [(3u8, 90u64), (10, 10)];
        assert!(percentile(&b, 0.5) < 16.0);
        assert!(percentile(&b, 0.95) > 1024.0);
        assert_eq!(percentile(&[], 0.5), 0.0);
    }

    #[test]
    fn a_day_of_timings_is_one_row_a_bucket_and_a_report_reads_it_back() {
        let db = open_store(std::path::Path::new(":memory:")).unwrap();
        let mut inner = Inner::default();
        inner.vaults.insert("/v.coqui".into(), Open { id: "V".into(), opened: Instant::now() - COLD, snapshot: Instant::now() });
        for us in [10, 11, 12, 5000] { inner.record("/v.coqui", "command", "search", Duration::from_micros(us)); }
        inner.record("/v.coqui", "sql", "SELECT ?", Duration::from_micros(40));
        inner.record("/elsewhere", "command", "search", Duration::from_micros(10)); // not an open vault: not kept
        write(&db, &inner.pending).unwrap();
        write(&db, &inner.pending).unwrap(); // written twice, counted twice
        assert_eq!(count(&db, "timing"), 3);
        let (_, daily, statements) = read_report(&db, "V", BUILD).unwrap();
        assert_eq!(daily.len(), 1);
        assert_eq!((daily[0].count, daily[0].max_us, daily[0].warm), (8, 5000, true));
        assert_eq!(statements.len(), 1);
        assert_eq!(statements[0].count, 2);
        let (_, other, _) = read_report(&db, "V", if BUILD == "debug" { "release" } else { "debug" }).unwrap();
        assert!(other.is_empty());
    }

    #[test]
    fn statement_shapes_are_kept_to_a_number_a_day() {
        let mut inner = Inner::default();
        inner.vaults.insert("/v".into(), Open { id: "V".into(), opened: Instant::now(), snapshot: Instant::now() });
        for i in 0..SHAPES + 5 { inner.record("/v", "sql", &format!("SELECT x{i}"), Duration::from_micros(1)); }
        assert!(inner.pending.keys().any(|k| k.name == OTHER_SHAPES));
        assert_eq!(inner.pending.keys().map(|k| &k.name).collect::<HashSet<_>>().len(), SHAPES + 1);
    }

    #[test]
    fn a_statement_is_timed_from_its_start_to_its_finish_even_with_another_inside_it() {
        let t = Instant::now();
        let mut clock = Clock::default();
        clock.start("SELECT a", t);
        clock.start("SELECT b", t + Duration::from_micros(10));
        clock.start("-- TRIGGER x", t + Duration::from_micros(15)); // a trigger's step: not a statement of its own
        assert_eq!(clock.stop("SELECT b", t + Duration::from_micros(30)), Some(Duration::from_micros(20)));
        assert_eq!(clock.stop("SELECT a", t + Duration::from_micros(250)), Some(Duration::from_micros(250)));
        assert_eq!(clock.stop("SELECT a", t), None);
        assert!(clock.started.is_empty());
    }

    #[test]
    fn an_encrypted_vault_file_is_measured_too() {
        let dir = std::env::temp_dir().join(format!("coqui-perf-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("v.vault.db");
        crate::db::export_encrypted(&crate::db::open_scratch().unwrap(), &path, "pass phrase").unwrap();
        let conn = crate::db::open_vault(&path, "pass phrase").unwrap();
        let measured = measure(&conn);
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
        let s = measured.unwrap();
        assert!(s.db_bytes > 0 && s.index_bytes.is_some(), "{s:?}");
    }

    #[test]
    fn a_vault_is_measured_without_reading_what_it_says() {
        let conn = crate::db::open_scratch().unwrap();
        conn.execute("INSERT INTO notes (id, title, content, created, modified) VALUES ('a', 'A', 'hello', '', '')", []).unwrap();
        conn.execute("INSERT INTO notes (id, title, content_type, created, modified, data) VALUES ('p', 'P', 'image/png', '', '', x'00010203')", []).unwrap();
        let before = measure(&conn).unwrap();
        assert!(before.notes >= 1 && before.images == 1 && before.image_bytes == 4 && before.db_bytes > 0);
        assert!(before.text_bytes >= 5);
        assert!(before.index_bytes.is_some_and(|b| b > 0), "dbstat is there to size the search index: {:?}", before.index_bytes);
    }
}
