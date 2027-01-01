//! Background preparation of the library: converting `chars/` and
//! `stages/` archives into content files, describing them (portraits,
//! fingerprint, profile) and verifying fighters, so the game opens straight
//! to the title like MUGEN and nothing slow runs on the UI thread.
//!
//! A few low-priority worker threads take entries from a queue (stages
//! first, then fighters); a picked fighter jumps to the front
//! ([`Preparer::prioritize`]). Screens ask for an entry's [`State`]: menus
//! draw unready fighters dimmed with a progress ring, the versus screen
//! waits for an unready pick. Only finished content files are ever
//! returned (conversions write a hidden file and rename it when verified),
//! so online matches and replays never see a half-converted fighter.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Instant;

use rugen_content::{Entry, Kind, Library, Manifest};

/// Where an entry is.
#[derive(Clone, Debug)]
pub enum State {
    /// In the catalogue, not on this device ([`crate::catalog`]): nothing
    /// happens until somebody wants it.
    Remote,
    /// Being downloaded: 0..1.
    Fetching(f32),
    Queued,
    /// Being prepared: started at, expected seconds.
    Working(Instant, f32),
    Ready(Box<(PathBuf, Manifest)>),
    Failed(String),
}

impl State {
    /// 0..1 for a progress ring (time against the expected duration while
    /// working, never full before it is done).
    pub fn progress(&self) -> f32 {
        match self {
            State::Remote | State::Queued => 0.0,
            State::Fetching(p) => p.clamp(0.02, 0.95),
            State::Working(since, secs) => {
                (since.elapsed().as_secs_f32() / secs.max(0.1)).clamp(0.0, 0.95)
            }
            State::Ready(_) => 1.0,
            State::Failed(_) => 0.0,
        }
    }

    pub fn done(&self) -> bool {
        matches!(self, State::Ready(_) | State::Failed(_))
    }

    /// Nothing to wait for.
    fn idle(&self) -> bool {
        self.done() || matches!(self, State::Remote)
    }

    /// On this device, ready or not.
    pub fn local(&self) -> bool {
        !matches!(self, State::Remote | State::Fetching(_))
    }
}

struct Item {
    stage: bool,
    entry: Entry,
    state: State,
    /// Expected seconds of work.
    estimate: f32,
    /// Its place in the catalogue, until it is downloaded.
    remote: Option<Arc<crate::catalog::Item>>,
}

#[derive(Default)]
struct Shared {
    items: Vec<Item>,
    /// Indices into `items`, next first.
    queue: VecDeque<usize>,
}

/// An entry, its state, and its place in the catalogue while it is only there.
pub type Listed = (Entry, State, Option<Arc<crate::catalog::Item>>);

pub struct Preparer {
    shared: Mutex<Shared>,
    wake: Condvar,
    lib: Library,
}

static PREPARER: OnceLock<Arc<Preparer>> = OnceLock::new();

/// The running preparer (the full game; `rugen play` and the tools prepare
/// what they need on the spot).
pub fn get() -> Option<&'static Arc<Preparer>> {
    PREPARER.get()
}

/// Worker threads and encoding threads per conversion for this machine:
/// one conversion at a time, spread over every core but two (kept for the
/// game's own frames). A conversion already fills the cores it gets: two
/// at once measured no faster on 12 cores (86 G6 fighters: 6.1 s each
/// either way) and peaked 0.5 GB higher.
fn budget() -> (usize, usize) {
    let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
    (1, cores.saturating_sub(2).max(1))
}

/// Seconds an entry is expected to take: converting an archive goes at
/// roughly 8 MB of archive a second here (plus extraction), describing and
/// verifying a content file well under one.
fn estimate(entry: &Entry) -> f32 {
    let size = std::fs::metadata(&entry.source).map_or(0, |m| m.len()) as f32;
    match entry.kind {
        Kind::Zip | Kind::Rar => 1.0 + size / 8.0e6,
        Kind::Dir => 2.0,
        Kind::Content => 0.4,
    }
}

/// Start preparing everything in `lib` in the background.
pub fn start(lib: &Library) -> Arc<Preparer> {
    if let Some(p) = PREPARER.get() {
        return p.clone();
    }
    let (workers, per) = budget();
    rugen_formats::set_encode_threads(per);
    let p = Arc::new(Preparer {
        shared: Mutex::new(Shared::default()),
        wake: Condvar::new(),
        lib: lib.clone(),
    });
    let _ = PREPARER.set(p.clone());
    let p = PREPARER.get().cloned().unwrap_or(p);
    {
        let mut s = p.lock();
        // stages first: a handful, mostly quick, and every fight needs one
        for (stage, entries) in [(true, lib.every_stage()), (false, lib.chars())] {
            for entry in entries {
                let estimate = estimate(&entry);
                let n = s.items.len();
                s.queue.push_back(n);
                s.items.push(Item {
                    stage,
                    entry,
                    state: State::Queued,
                    estimate,
                    remote: None,
                });
            }
        }
        log::info!(
            "preparing {} fighters and stages in the background ({workers} at a time, {per} threads each)",
            s.items.len()
        );
    }
    for k in 0..workers {
        let p = p.clone();
        let _ = std::thread::Builder::new()
            .name(format!("prepare-{k}"))
            .spawn(move || {
                lower_priority();
                if k == 0 {
                    p.lib.adopt_copies();
                }
                p.work();
            });
    }
    p
}

/// Run this thread (and the encoder threads it starts, which inherit it)
/// below the game's priority so menus stay smooth while converting.
fn lower_priority() {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    nice::lower();
    #[cfg(windows)]
    {
        use thread_priority::{ThreadPriority, WinAPIThreadPriority};
        let below = ThreadPriority::Os(WinAPIThreadPriority::BelowNormal.into());
        if thread_priority::set_current_thread_priority(below).is_err() {
            log::debug!("could not lower the preparation thread's priority");
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
mod nice {
    #![allow(unsafe_code)]

    /// Linux keeps a nice value per thread: 10 for this one.
    pub fn lower() {
        // SAFETY: setpriority only reads its integer arguments; who = 0 is
        // the calling thread on Linux
        let r = unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 10) };
        if r != 0 {
            log::debug!("could not lower the preparation thread's priority");
        }
    }
}

/// Queue what arrived in `chars/` and `stages/` after launch (imported from
/// inside the game). Returns how many entries are new.
#[cfg(target_os = "android")]
pub fn add_new(lib: &Library) -> usize {
    let Some(p) = PREPARER.get() else { return 0 };
    let mut added = 0;
    let mut s = p.lock();
    for (stage, entries) in [(true, lib.every_stage()), (false, lib.chars())] {
        for entry in entries {
            let old = Preparer::find(&s, stage, &entry.id);
            // a failed one is tried again once its file was replaced
            // one of the catalogue got here by another way
            let retry =
                old.is_some_and(|i| matches!(s.items[i].state, State::Failed(_) | State::Remote));
            if old.is_some() && !retry {
                continue;
            }
            let item = Item {
                stage,
                estimate: estimate(&entry),
                entry,
                state: State::Queued,
                remote: None,
            };
            let n = match old {
                Some(i) => {
                    s.items[i] = item;
                    i
                }
                None => {
                    s.items.push(item);
                    s.items.len() - 1
                }
            };
            s.queue.push_back(n);
            added += 1;
        }
    }
    drop(s);
    p.wake.notify_all();
    added
}

impl Preparer {
    fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn work(&self) {
        loop {
            let (i, stage, entry) = {
                let mut s = self.lock();
                let i = loop {
                    if let Some(i) = s.queue.pop_front() {
                        break i;
                    }
                    s = self.wake.wait(s).unwrap_or_else(|e| e.into_inner());
                };
                let it = &mut s.items[i];
                it.state = State::Working(Instant::now(), it.estimate);
                (i, it.stage, it.entry.clone())
            };
            let started = Instant::now();
            let result = if stage {
                self.lib.prepare_stage(&entry)
            } else {
                crate::verify::prepare_verified(&self.lib, &entry)
            };
            let state = match result {
                Ok((dir, m)) => State::Ready(Box::new((dir, m))),
                Err(e) => {
                    log::warn!("{}: {e}", entry.id);
                    State::Failed(e.to_string())
                }
            };
            log::debug!(
                "prepared {} in {} ms",
                entry.id,
                started.elapsed().as_millis()
            );
            let mut s = self.lock();
            s.items[i].state = state;
            if s.items.iter().all(|it| it.state.idle()) {
                log::info!(
                    "timing: everything prepared {} ms after launch",
                    crate::timing::since_launch()
                );
            }
            // a finished conversion replaced its archive with a content file
            if let State::Ready(r) = &s.items[i].state
                && let Some(c) = r.1.content.clone()
                && s.items[i].entry.kind != Kind::Content
                && s.items[i].entry.kind != Kind::Dir
            {
                s.items[i].entry = Entry {
                    id: s.items[i].entry.id.clone(),
                    source: c,
                    kind: Kind::Content,
                };
            }
        }
    }

    fn find(s: &Shared, stage: bool, id: &str) -> Option<usize> {
        s.items
            .iter()
            .position(|it| it.stage == stage && it.entry.id.eq_ignore_ascii_case(id))
    }

    /// The state of fighter (or stage) `id`; `None` when it is not in the
    /// library (added after launch: prepare it on the spot).
    pub fn state(&self, stage: bool, id: &str) -> Option<State> {
        let s = self.lock();
        Self::find(&s, stage, id).map(|i| s.items[i].state.clone())
    }

    /// Prepare `id` next (a fighter just picked, a stage chosen); one of the
    /// catalogue is downloaded first, as a temporary fighter.
    pub fn prioritize(&self, stage: bool, id: &str) {
        self.prioritize_for(stage, id, crate::temp::Origin::Select);
    }

    /// [`Preparer::prioritize`] for `origin` (a tournament's fillers).
    pub fn prioritize_for(&self, stage: bool, id: &str, origin: crate::temp::Origin) {
        let mut s = self.lock();
        let Some(i) = Self::find(&s, stage, id) else {
            return;
        };
        if matches!(s.items[i].state, State::Remote | State::Failed(_))
            && let Some(item) = s.items[i].remote.clone()
        {
            s.items[i].state = State::Fetching(0.0);
            drop(s);
            if let Some(c) = crate::catalog::get() {
                c.fetch(&item, true, origin);
            }
            return;
        }
        if let Some(at) = s.queue.iter().position(|&q| q == i) {
            s.queue.remove(at);
            s.queue.push_front(i);
        }
    }

    /// The catalogue's entry of `id` while it is not on this device.
    pub fn remote(&self, stage: bool, id: &str) -> Option<Arc<crate::catalog::Item>> {
        let s = self.lock();
        let it = &s.items[Self::find(&s, stage, id)?];
        (!it.state.local()).then(|| it.remote.clone()).flatten()
    }

    /// Failed downloads may be tried again (a select opens).
    pub fn forgive_downloads(&self) {
        for it in &mut self.lock().items {
            if it.remote.is_some() && matches!(it.state, State::Failed(_)) {
                it.state = State::Remote;
            }
        }
    }

    /// Fighters (or stages) ready / in the library.
    pub fn counts(&self, stage: bool) -> (usize, usize) {
        let s = self.lock();
        let all = s
            .items
            .iter()
            .filter(|it| it.stage == stage && it.remote.is_none());
        let total = all.clone().count();
        let ready = all.filter(|it| it.state.done()).count();
        (ready, total)
    }

    /// Everything (fighters and stages) prepared or failed.
    pub fn all_done(&self) -> bool {
        self.lock().items.iter().all(|it| it.state.idle())
    }

    /// Every entry of one kind with its state, in library order, and its
    /// place in the catalogue while it is not on this device.
    pub fn entries(&self, stage: bool) -> Vec<Listed> {
        self.listed(|it| it.stage == stage && !rugen_content::is_extra(&it.entry.id))
    }

    fn listed(&self, which: impl Fn(&Item) -> bool) -> Vec<Listed> {
        self.lock()
            .items
            .iter()
            .filter(|it| which(it))
            .map(|it| {
                let away = (!it.state.local()).then(|| it.remote.clone()).flatten();
                (it.entry.clone(), it.state.clone(), away)
            })
            .collect()
    }

    /// [`Self::entries`] of the fighters kept apart
    /// ([`rugen_content::EXTRA`]), once their list was asked for.
    pub fn extras(&self) -> Vec<Listed> {
        self.listed(|it| !it.stage && rugen_content::is_extra(&it.entry.id))
    }

    /// The states of the entries `wanted` names (its values come back with
    /// them): one pass for a whole roster.
    pub fn states(
        &self,
        stage: bool,
        wanted: &std::collections::HashMap<&str, usize>,
    ) -> Vec<(usize, State)> {
        self.lock()
            .items
            .iter()
            .filter(|it| it.stage == stage)
            .filter_map(|it| Some((*wanted.get(it.entry.id.as_str())?, it.state.clone())))
            .collect()
    }
}

/// Moves when the catalogue's entries or portraits change.
static CATALOG_GEN: AtomicU64 = AtomicU64::new(0);

pub fn catalog_generation() -> u64 {
    CATALOG_GEN.load(Ordering::Relaxed)
}

/// The catalogue's portraits or entries changed: the selects look again.
pub fn catalog_moved() {
    CATALOG_GEN.fetch_add(1, Ordering::Relaxed);
}

/// The fighters and stages of the catalogue that are not on this device.
pub fn set_catalog(missing: Vec<Arc<crate::catalog::Item>>) {
    let Some(p) = PREPARER.get() else { return };
    {
        let mut s = p.lock();
        let key = |stage: bool, id: &str| (stage, id.to_ascii_lowercase());
        let mut new: std::collections::HashMap<_, _> = missing
            .into_iter()
            .map(|m| (key(m.kind == crate::catalog::Kind::Stage, &m.id), m))
            .collect();
        for it in &mut s.items {
            if rugen_content::is_extra(&it.entry.id) {
                continue;
            }
            let m = new.remove(&key(it.stage, &it.entry.id));
            // a downloaded fighter deleted since (a temporary one not kept):
            // the catalogue's again
            let gone = !it.stage
                && m.is_some()
                && it.entry.kind == Kind::Content
                && !it.entry.source.as_os_str().is_empty()
                && !it.entry.source.exists();
            if gone {
                it.state = State::Remote;
                it.entry.source = PathBuf::new();
            }
            if !matches!(it.state, State::Remote) {
                continue;
            }
            if m.is_none() {
                it.state = State::Failed("not in the catalogue any more".into());
            }
            it.remote = m;
        }
        let mut new: Vec<_> = new.into_iter().collect();
        new.sort_by(|a, b| a.0.cmp(&b.0));
        for ((stage, _), m) in new {
            s.items.push(Item {
                stage,
                entry: Entry {
                    id: m.id.clone(),
                    source: PathBuf::new(),
                    kind: Kind::Content,
                },
                state: State::Remote,
                estimate: 0.4,
                remote: Some(m),
            });
        }
    }
    catalog_moved();
}

/// The fighters kept apart: those on this device and those of their list.
pub fn set_extras(lib: &Library, list: &[Arc<crate::catalog::Item>]) {
    let Some(p) = PREPARER.get() else { return };
    let mut here: std::collections::HashMap<String, Entry> = lib
        .extras()
        .into_iter()
        .map(|e| (e.id.to_ascii_lowercase(), e))
        .collect();
    let mut away: std::collections::HashMap<String, _> = list
        .iter()
        .map(|m| (m.id.to_ascii_lowercase(), m.clone()))
        .collect();
    let queued = |entry: Entry| Item {
        stage: false,
        estimate: estimate(&entry),
        entry,
        state: State::Queued,
        remote: None,
    };
    let remote = |m: Arc<crate::catalog::Item>| Item {
        stage: false,
        entry: Entry {
            id: m.id.clone(),
            source: PathBuf::new(),
            kind: Kind::Content,
        },
        state: State::Remote,
        estimate: 0.4,
        remote: Some(m),
    };
    {
        let mut s = p.lock();
        let s = &mut *s;
        for (i, it) in s.items.iter_mut().enumerate() {
            if !rugen_content::is_extra(&it.entry.id) || it.stage {
                continue;
            }
            let k = it.entry.id.to_ascii_lowercase();
            let (file, listed) = (here.remove(&k), away.remove(&k));
            match (&it.state, file, listed) {
                (State::Remote | State::Failed(_), Some(e), _) if it.remote.is_some() => {
                    *it = queued(e);
                    s.queue.push_back(i);
                }
                // deleted since (a temporary one not kept)
                (State::Ready(_) | State::Failed(_), None, Some(m)) => *it = remote(m),
                (State::Ready(_), None, None) => {
                    it.state = State::Failed("not here any more".into());
                }
                (State::Remote, None, Some(m)) => it.remote = Some(m),
                _ => {}
            }
        }
        let mut here: Vec<_> = here.into_iter().collect();
        here.sort_by(|a, b| a.0.cmp(&b.0));
        for (k, e) in here {
            away.remove(&k);
            s.queue.push_back(s.items.len());
            s.items.push(queued(e));
        }
        let mut away: Vec<_> = away.into_iter().collect();
        away.sort_by(|a, b| a.0.cmp(&b.0));
        s.items.extend(away.into_iter().map(|(_, m)| remote(m)));
        p.wake.notify_all();
    }
    catalog_moved();
}

/// Run `f` on the entry a catalogue download belongs to.
fn with_download(item: &crate::catalog::Item, f: impl FnOnce(&Preparer, &mut Shared, usize)) {
    let Some(p) = PREPARER.get() else { return };
    let stage = item.kind == crate::catalog::Kind::Stage;
    if item.kind == crate::catalog::Kind::Music {
        return;
    }
    let mut s = p.lock();
    if let Some(i) = Preparer::find(&s, stage, &item.id).filter(|&i| s.items[i].remote.is_some()) {
        f(p, &mut s, i);
    }
}

/// `done` (0..1) of a download is here.
pub fn fetching(item: &crate::catalog::Item, done: f32) {
    with_download(item, |_, s, i| s.items[i].state = State::Fetching(done));
}

/// A download was called off before it started.
pub fn fetch_stopped(item: &crate::catalog::Item) {
    with_download(item, |_, s, i| s.items[i].state = State::Remote);
}

/// A download ended: its file is prepared next, or why there is none.
pub fn fetched(item: &crate::catalog::Item, result: Result<PathBuf, String>) {
    with_download(item, |p, s, i| match result {
        Ok(path) => {
            s.items[i].entry.source = path;
            s.items[i].estimate = estimate(&s.items[i].entry);
            s.items[i].remote = None;
            s.items[i].state = State::Queued;
            s.queue.push_front(i);
            p.wake.notify_all();
        }
        Err(e) => s.items[i].state = State::Failed(e),
    });
    catalog_moved();
}

/// The file of an entry that was already here is a newer version: described
/// again before it is used.
pub fn replaced(item: &crate::catalog::Item, path: &Path) {
    let Some(p) = PREPARER.get() else { return };
    {
        let mut s = p.lock();
        let stage = item.kind == crate::catalog::Kind::Stage;
        let Some(i) = Preparer::find(&s, stage, &item.id) else {
            return;
        };
        s.items[i].entry.source = path.to_path_buf();
        s.items[i].estimate = estimate(&s.items[i].entry);
        s.items[i].state = State::Queued;
        s.queue.retain(|&q| q != i);
        s.queue.push_front(i);
        p.wake.notify_all();
    }
    catalog_moved();
}

/// A fighter's prepared files: from the preparer when it runs (`None`
/// while it is still being prepared, after asking for it next), else
/// prepared and verified on the spot.
pub fn ready_char(lib: &Library, entry: &Entry) -> Option<(PathBuf, Manifest)> {
    let mut ready = ready_as_made(lib, entry)?;
    crate::panel::dress(&mut ready.1);
    Some(ready)
}

fn ready_as_made(lib: &Library, entry: &Entry) -> Option<(PathBuf, Manifest)> {
    match get().and_then(|p| p.state(false, &entry.id).map(|s| (p, s))) {
        Some((_, State::Ready(r))) => Some(*r),
        // listing the catalogue's never downloads them
        Some((_, State::Failed(_) | State::Remote | State::Fetching(_))) => None,
        Some((p, _)) => {
            p.prioritize(false, &entry.id);
            None
        }
        None => crate::verify::prepare_verified(lib, entry).ok(),
    }
}

/// [`ready_char`] for a stage.
pub fn ready_stage(lib: &Library, entry: &Entry) -> Option<(PathBuf, Manifest)> {
    let mut ready = stage_as_made(lib, entry)?;
    crate::panel::dress_stage(&entry.id, &mut ready.1);
    Some(ready)
}

fn stage_as_made(lib: &Library, entry: &Entry) -> Option<(PathBuf, Manifest)> {
    match get().and_then(|p| p.state(true, &entry.id).map(|s| (p, s))) {
        Some((_, State::Ready(r))) => Some(*r),
        // listing the catalogue's never downloads them
        Some((_, State::Failed(_) | State::Remote | State::Fetching(_))) => None,
        Some((p, _)) => {
            p.prioritize(true, &entry.id);
            None
        }
        None => lib.prepare_stage(entry).ok(),
    }
}

/// A fight setup's stand-in path for a fighter or stage still being
/// prepared: resolved to its def before the fight loads
/// ([`resolve_pending`]); never a real file.
pub fn pending_path(stage: bool, id: &str) -> PathBuf {
    PathBuf::from(format!(
        "pending:{}:{id}",
        if stage { "stage" } else { "char" }
    ))
}

/// `(stage, id)` of a [`pending_path`].
pub fn pending_of(p: &Path) -> Option<(bool, String)> {
    let s = p.to_str()?.strip_prefix("pending:")?;
    let (kind, id) = s.split_once(':')?;
    Some((kind == "stage", id.to_string()))
}

/// What a fight setup still waits for: `(stage, id, progress)` of each
/// pending entry (empty = ready to load).
pub fn waiting_for(setup: &crate::play::FightSetup) -> Vec<(bool, String, f32)> {
    let mut paths: Vec<&Path> = vec![&setup.p1, &setup.p2];
    if let Some(s) = &setup.stage {
        paths.push(s);
    }
    if let Some(t) = &setup.teams {
        paths.extend(t.others().map(PathBuf::as_path));
    }
    let mut out = Vec::new();
    for p in paths {
        let Some((stage, id)) = pending_of(p) else {
            continue;
        };
        let st = get().and_then(|pr| pr.state(stage, &id));
        match st {
            Some(State::Ready(_)) => {}
            Some(State::Failed(_)) | None => {}
            Some(s) => {
                if let Some(pr) = get() {
                    pr.prioritize(stage, &id);
                }
                out.push((stage, id, s.progress()));
            }
        }
    }
    out
}

/// What to call a fighter that is not ready yet: its list's name for one of
/// those kept apart, else its id.
pub fn name_until_ready(id: &str) -> String {
    let listed = rugen_content::is_extra(id)
        .then(|| crate::catalog::get()?.char_item(id))
        .flatten();
    listed.map_or_else(|| id.replace('_', " "), |i| i.name.clone())
}

/// Replace a setup's pending paths with the prepared defs (call once
/// [`waiting_for`] is empty). `false` when one failed.
pub fn resolve_pending(setup: &mut crate::play::FightSetup) -> bool {
    let mut ok = true;
    let mut fix = |p: &mut PathBuf, id_out: Option<&mut String>| {
        let Some((stage, id)) = pending_of(p) else {
            return;
        };
        match get().and_then(|pr| pr.state(stage, &id)) {
            Some(State::Ready(r)) => {
                *p = r.1.def_path(&r.0);
                if let Some(o) = id_out {
                    *o = r.1.id.clone();
                }
            }
            _ => ok = false,
        }
    };
    let [id1, id2] = &mut setup.ids;
    fix(&mut setup.p1, Some(id1));
    fix(&mut setup.p2, Some(id2));
    if let Some(s) = setup.stage.as_mut() {
        fix(s, None);
        if pending_of(s).is_some() {
            setup.stage = None;
        }
    }
    if let Some(t) = setup.teams.as_mut() {
        for p in t.others_mut() {
            fix(p, None);
        }
    }
    ok
}

/// Load a fight's fighters (and read its stage) on a helper thread while
/// the versus screen shows, so the fight starts without reading or parsing
/// anything: [`rugen_sim::CharData::preload`] keeps them for the fight's
/// own load. Pending entries are skipped (nothing to read yet).
pub fn preload(setup: &crate::play::FightSetup, data_dir: &Path) {
    PRELOADS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut chars: Vec<PathBuf> = vec![setup.p1.clone()];
    if setup.p2 != setup.p1 {
        chars.push(setup.p2.clone());
    }
    if let Some(t) = &setup.teams {
        chars.extend(t.others().cloned());
    }
    chars.retain(|p| pending_of(p).is_none() && !p.as_os_str().is_empty());
    let stage = setup.stage.clone().filter(|p| pending_of(p).is_none());
    let data_dir = data_dir.to_path_buf();
    let started = std::thread::Builder::new()
        .name("preload".into())
        .spawn(move || {
            let t = Instant::now();
            for c in &chars {
                rugen_sim::CharData::preload(c, &data_dir);
            }
            // the stage's files into the page cache (its sprites decode on
            // draw): the section bytes as stored, never a rebuilt SFF
            if let Some(def) = stage
                && let Ok(d) = rugen_formats::def::Def::open(&def)
            {
                rugen_formats::vfs::warm(&def);
                if let Some(spr) = d.section("bgdef").and_then(|b| b.raw("spr"))
                    && let Ok(p) = rugen_sim::chardata::resolve(
                        def.parent().unwrap_or(Path::new(".")),
                        spr.trim(),
                    )
                {
                    rugen_formats::vfs::warm(&p);
                }
            }
            log::info!(
                "timing: preloading the fight took {} ms",
                t.elapsed().as_millis()
            );
            PRELOADS.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
        });
    if started.is_err() {
        PRELOADS.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Preloads still reading (a panic in one keeps it counted: who waits must
/// give up in the end).
static PRELOADS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn preloading() -> bool {
    PRELOADS.load(std::sync::atomic::Ordering::Relaxed) > 0
}

/// A placeholder manifest for a fighter or stage not prepared yet: its id
/// as the name, nothing else.
pub fn placeholder(entry: &Entry, stage: bool) -> Manifest {
    Manifest {
        cache_version: 0,
        id: entry.id.clone(),
        def: String::new(),
        display_name: entry.id.replace('_', " "),
        author: String::new(),
        portrait_small: None,
        portrait_big: None,
        stand: None,
        source_hash: String::new(),
        verify: None,
        art: None,
        thumb: None,
        fingerprint: None,
        package_def: None,
        content_size: 0,
        profile: None,
        card: None,
        fair_error: None,
        profile_rules: 0,
        stage,
        min_reader: 0,
        content: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_paths_round_trip() {
        let p = pending_path(false, "G6_Naruto");
        assert_eq!(pending_of(&p), Some((false, "G6_Naruto".to_string())));
        assert_eq!(
            pending_of(&pending_path(true, "a:b")),
            Some((true, "a:b".into()))
        );
        assert_eq!(pending_of(Path::new("chars/x.rgc/x.def")), None);
    }

    #[test]
    fn progress_never_fills_before_done() {
        let s = State::Working(Instant::now() - std::time::Duration::from_secs(60), 1.0);
        assert!(s.progress() < 1.0);
        assert_eq!(State::Queued.progress(), 0.0);
    }
}
