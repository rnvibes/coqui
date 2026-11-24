//! The model in memory: one at a time, shared by whoever is using it, and let go a while after the last of them is done.
//! The only way a model is loaded or let go, so that a page or a script can ask for either and never does it itself.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Unloaded,
    Loading,
    Loaded,
    /// Loaded, and answering.
    Busy,
}

impl Status {
    pub fn name(self) -> &'static str {
        match self {
            Status::Unloaded => "unloaded",
            Status::Loading => "loading",
            Status::Loaded => "loaded",
            Status::Busy => "busy",
        }
    }
}

struct Loaded<M> {
    path: String,
    model: Arc<M>,
    users: usize,
    /// How long after the last use it is let go; `None` is never.
    unload_after: Option<Duration>,
    idle_since: Instant,
    /// To be let go as soon as no one is using it.
    doomed: bool,
}

struct State<M> {
    loaded: Option<Loaded<M>>,
    loading: Option<String>,
    /// Loads to be thrown away when they finish: an unload was asked for meanwhile.
    cancel_loading: bool,
}

type Told = Box<dyn Fn() + Send + Sync>;

pub struct Pool<M> {
    state: Mutex<State<M>>,
    changed: Condvar,
    told: Mutex<Option<Told>>,
}

/// A model in use. It is not let go while this is held.
pub struct Lease<M: Send + Sync + 'static> {
    pool: &'static Pool<M>,
    /// There until the lease is dropped.
    model: Option<Arc<M>>,
}

impl<M: Send + Sync + 'static> std::ops::Deref for Lease<M> {
    type Target = Arc<M>;
    fn deref(&self) -> &Arc<M> {
        self.model.as_ref().expect("a lease has its model until it is dropped")
    }
}

/// Says no load is going on, however the load ends.
struct Loading<M: Send + Sync + 'static>(&'static Pool<M>);

impl<M: Send + Sync + 'static> Drop for Loading<M> {
    fn drop(&mut self) {
        let mut s = self.0.lock();
        s.loading = None;
        s.cancel_loading = false;
        drop(s);
        self.0.tell();
    }
}

impl<M: Send + Sync + 'static> Pool<M> {
    pub const fn new() -> Self {
        Pool {
            state: Mutex::new(State { loaded: None, loading: None, cancel_loading: false }),
            changed: Condvar::new(),
            told: Mutex::new(None),
        }
    }

    /// Start letting idle models go, and say what is told of each change. Once, when the app starts.
    pub fn start(&'static self, told: Option<Told>) {
        *self.told.lock().unwrap_or_else(|p| p.into_inner()) = told;
        std::thread::spawn(move || self.reap());
    }

    fn lock(&self) -> MutexGuard<'_, State<M>> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn tell(&self) {
        self.changed.notify_all();
        if let Some(f) = self.told.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
            f();
        }
    }

    /// The model at `path`, loaded by `load` if it is not the one in memory. Another one is let go first, once no one
    /// is using it, so that two are never in memory together.
    pub fn take(&'static self, path: &str, unload_after: Option<Duration>, load: impl FnOnce() -> Result<M, String>) -> Result<Lease<M>, String> {
        let mut s = self.lock();
        let before = loop {
            let loading = s.loading.is_some();
            let wait = match (loading, s.loaded.as_mut()) {
                (true, _) => true,
                (false, Some(l)) if l.path == path && !l.doomed => {
                    l.users += 1;
                    l.unload_after = unload_after;
                    let model = Arc::clone(&l.model);
                    drop(s);
                    self.tell();
                    return Ok(Lease { pool: self, model: Some(model) });
                }
                (false, Some(l)) => l.users > 0,
                (false, None) => false,
            };
            if !wait {
                break s.loaded.take();
            }
            s = self.changed.wait(s).unwrap_or_else(|p| p.into_inner());
        };
        s.loading = Some(path.to_string());
        drop(s);
        let loading = Loading(self);
        self.tell();
        if let Some(l) = before {
            // whoever used it may still be putting it down
            let end = Instant::now() + Duration::from_secs(5);
            while Arc::strong_count(&l.model) > 1 && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        let model = Arc::new(load()?);
        let mut s = self.lock();
        let doomed = s.cancel_loading;
        s.loaded = Some(Loaded { path: path.to_string(), model: Arc::clone(&model), users: 1, unload_after, idle_since: Instant::now(), doomed });
        s.loading = None;
        drop(s);
        drop(loading);
        Ok(Lease { pool: self, model: Some(model) })
    }

    pub fn status(&self, path: &str) -> Status {
        let s = self.lock();
        if s.loading.as_deref() == Some(path) {
            return Status::Loading;
        }
        match &s.loaded {
            Some(l) if l.path == path && l.users > 0 => Status::Busy,
            Some(l) if l.path == path => Status::Loaded,
            _ => Status::Unloaded,
        }
    }

    /// Let go of the model at `path`, or (`None`) of whichever there is: now, or when whoever is using it is done.
    pub fn unload(&self, path: Option<&str>) {
        let mut s = self.lock();
        if s.loading.as_deref().is_some_and(|l| path.is_none_or(|p| p == l)) {
            s.cancel_loading = true;
        }
        let mut gone = None;
        if let Some(l) = s.loaded.as_mut().filter(|l| path.is_none_or(|p| p == l.path)) {
            if l.users > 0 {
                l.doomed = true;
            } else {
                gone = s.loaded.take();
            }
        }
        drop(s);
        drop(gone);
        self.tell();
    }

    fn release(&self) {
        let mut s = self.lock();
        let mut gone = None;
        if let Some(l) = s.loaded.as_mut() {
            l.users -= 1;
            l.idle_since = Instant::now();
            if l.users == 0 && (l.doomed || l.unload_after == Some(Duration::ZERO)) {
                gone = s.loaded.take();
            }
        }
        drop(s);
        drop(gone);
        self.tell();
    }

    fn reap(&self) {
        let mut s = self.lock();
        loop {
            let due = s.loaded.as_ref().filter(|l| l.users == 0).and_then(|l| l.idle_since.checked_add(l.unload_after?));
            s = match due {
                None => self.changed.wait(s).unwrap_or_else(|p| p.into_inner()),
                Some(at) if at > Instant::now() => self.changed.wait_timeout(s, at - Instant::now()).unwrap_or_else(|p| p.into_inner()).0,
                Some(_) => {
                    let gone = s.loaded.take();
                    drop(s);
                    drop(gone);
                    self.tell();
                    self.lock()
                }
            };
        }
    }
}

impl<M: Send + Sync + 'static> Drop for Lease<M> {
    fn drop(&mut self) {
        // before the pool is told: once it says a model is gone, this does not still hold it
        self.model = None;
        self.pool.release();
    }
}

/// A field's seconds as a time: blank is none.
pub fn seconds(text: &str) -> Result<Option<Duration>, String> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(None);
    }
    t.parse::<f64>()
        .ok()
        .and_then(|n| Duration::try_from_secs_f64(n).ok())
        .map(Some)
        .ok_or_else(|| format!("`unload-after` is a number of seconds, 0 or more, and not \"{t}\""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::sync::mpsc::channel;

    /// A model that counts how many like it are in memory.
    struct Fake(Arc<AtomicUsize>);
    impl Fake {
        fn load(count: &Arc<AtomicUsize>) -> Result<Fake, String> {
            count.fetch_add(1, SeqCst);
            Ok(Fake(Arc::clone(count)))
        }
    }
    impl Drop for Fake {
        fn drop(&mut self) {
            self.0.fetch_sub(1, SeqCst);
        }
    }

    fn pool() -> (&'static Pool<Fake>, Arc<AtomicUsize>) {
        let p: &'static Pool<Fake> = Box::leak(Box::new(Pool::new()));
        p.start(None);
        (p, Arc::default())
    }

    fn until(what: &str, f: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        while !f() {
            assert!(Instant::now() < end, "{what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn a_model_is_loaded_once_and_kept_when_nothing_says_to_let_it_go() {
        let (p, n) = pool();
        drop(p.take("a", None, || Fake::load(&n)).unwrap());
        drop(p.take("a", None, || panic!("loaded twice")).unwrap());
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!((p.status("a"), n.load(SeqCst)), (Status::Loaded, 1));
    }

    #[test]
    fn another_model_is_loaded_only_after_the_one_before_is_gone() {
        let (p, n) = pool();
        drop(p.take("a", None, || Fake::load(&n)).unwrap());
        let held = n.clone();
        let b = p.take("b", None, move || { assert_eq!(held.load(SeqCst), 0, "both in memory"); Fake::load(&held) }).unwrap();
        assert_eq!((p.status("a"), p.status("b")), (Status::Unloaded, Status::Busy));
        // and it waits for one in use
        let (tx, rx) = channel();
        let m = n.clone();
        std::thread::spawn(move || { let l = p.take("a", None, || { assert_eq!(m.load(SeqCst), 0); Fake::load(&m) }).unwrap(); tx.send(()).unwrap(); drop(l); });
        assert!(rx.recv_timeout(Duration::from_millis(60)).is_err());
        assert_eq!((p.status("a"), p.status("b")), (Status::Unloaded, Status::Busy), "one in use is not taken away");
        drop(b);
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
    }

    #[test]
    fn it_is_let_go_after_the_last_use_and_never_during_one() {
        let (p, n) = pool();
        let after = Some(Duration::from_millis(80));
        let lease = p.take("a", after, || Fake::load(&n)).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(p.status("a"), Status::Busy, "a long answer is not cut off");
        drop(lease);
        assert_eq!(p.status("a"), Status::Loaded);
        // a use before the time is up starts the time again
        for _ in 0..4 {
            std::thread::sleep(Duration::from_millis(40));
            drop(p.take("a", after, || panic!("it was let go while it was being used")).unwrap());
        }
        until("let go", || p.status("a") == Status::Unloaded && n.load(SeqCst) == 0);
    }

    #[test]
    fn no_time_at_all_lets_it_go_at_once() {
        let (p, n) = pool();
        drop(p.take("a", Some(Duration::ZERO), || Fake::load(&n)).unwrap());
        assert_eq!((p.status("a"), n.load(SeqCst)), (Status::Unloaded, 0));
    }

    #[test]
    fn unloading_one_in_use_waits_for_it() {
        let (p, n) = pool();
        let lease = p.take("a", None, || Fake::load(&n)).unwrap();
        p.unload(Some("b"));
        p.unload(None);
        assert_eq!(p.status("a"), Status::Busy);
        drop(lease);
        assert_eq!((p.status("a"), n.load(SeqCst)), (Status::Unloaded, 0));
    }

    #[test]
    fn unloading_while_it_loads_throws_it_away_when_it_is_done() {
        let (p, n) = pool();
        let (tx, rx) = channel::<()>();
        let m = n.clone();
        let t = std::thread::spawn(move || drop(p.take("a", None, || { rx.recv().unwrap(); Fake::load(&m) })));
        until("loading", || p.status("a") == Status::Loading);
        p.unload(None);
        tx.send(()).unwrap();
        t.join().unwrap();
        assert_eq!((p.status("a"), n.load(SeqCst)), (Status::Unloaded, 0));
        drop(p.take("a", None, || Fake::load(&n)).unwrap());
        assert_eq!(p.status("a"), Status::Loaded, "the next load is kept");
    }

    #[test]
    fn a_load_that_fails_or_panics_leaves_the_next_one_free() {
        let (p, n) = pool();
        assert!(p.take("a", None, || Err("no".into())).is_err());
        assert!(std::thread::spawn(move || drop(p.take("a", None, || panic!("on purpose")))).join().is_err());
        assert_eq!(p.status("a"), Status::Unloaded);
        drop(p.take("a", None, || Fake::load(&n)).unwrap());
        assert_eq!(p.status("a"), Status::Loaded);
    }

    #[test]
    fn seconds_are_a_number_that_is_not_negative() {
        assert_eq!(seconds(" "), Ok(None));
        assert_eq!(seconds("2.5"), Ok(Some(Duration::from_millis(2500))));
        assert_eq!(seconds("0"), Ok(Some(Duration::ZERO)));
        for bad in ["-1", "NaN", "inf", "soon"] {
            assert!(seconds(bad).is_err(), "{bad}");
        }
    }
}
