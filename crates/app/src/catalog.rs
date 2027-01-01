//! The content catalogue: fighters, stages and songs of the releases of
//! Wugen-conteudo (its own repository), listed in the game and downloaded when somebody wants one.
//!
//! `catalog.json` (made by `scripts/catalog.py`) names every file with its
//! size and SHA-256. It is kept in `cache/catalog/` with the portraits, so
//! the list shows without a connection. Fighters and stages that are not
//! installed join the selects through [`crate::prepare`]: picking one starts
//! its download, and the fight waits for it like for one being converted.
//! A download lands in `chars/`, `stages/` or `music/` only once its hash
//! matches.
//!
//! An item also names the versions it replaced (`was`). A player's file that
//! is one of those can be updated from the CATALOGUE page; any other file (the
//! player's own version of a fighter) is never touched.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use rugen_content::{Library, PortraitInfo};
use serde::Deserialize;

use crate::universe::Group;

/// Where the catalogue is, unless `WUGEN_CATALOG` says otherwise.
const URL: &str =
    "https://github.com/WanderlanLima/Wugen-conteudo/releases/download/catalogo/catalog.json";
/// Where the catalogue is.
pub fn url() -> String {
    std::env::var("WUGEN_CATALOG").unwrap_or_else(|_| URL.into())
}
/// The list of the fighters kept apart ([`rugen_content::EXTRA`]), unless
/// `WUGEN_EXTRAS` says otherwise. Read only once somebody searches for them.
const EXTRAS_URL: &str =
    "https://github.com/WanderlanLima/Wugen-Jump-Force/releases/download/lista/jumpforce.json";
const VERSION: u32 = 1;
/// Downloads at once: more only share the same connection.
const WORKERS: usize = 2;
const TRIES: u32 = 3;
/// GitHub's own limit for one file.
const MAX_FILE: u64 = 2 << 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Char,
    Stage,
    Music,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Face {
    pub file: String,
    pub width: u32,
    pub height: u32,
    pub axis: [i32; 2],
    /// The zip of portraits it comes in.
    #[serde(default)]
    pack: String,
}

/// One file of the catalogue.
#[derive(Clone, Debug, Deserialize)]
pub struct Item {
    pub kind: Kind,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub author: String,
    pub file: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
    /// Of what is played in it ([`rugen_fair`]).
    #[serde(default)]
    pub fingerprint: String,
    #[serde(default)]
    pub face: Option<Face>,
    /// Start of the SHA-256 of the versions this one took the place of.
    #[serde(default)]
    was: Vec<String>,
    /// A stage whose scenery is a 3D model.
    #[serde(default)]
    model: bool,
}

#[derive(Debug, Deserialize)]
struct Pack {
    file: String,
    url: String,
    size: u64,
    sha256: String,
}

#[derive(Debug, Deserialize)]
struct Listing {
    version: u32,
    items: Vec<Item>,
    /// Held back until their owner launches them ([`crate::schedule`]). A game
    /// that does not know of it does not offer them.
    #[serde(default)]
    held: Vec<Item>,
    #[serde(default)]
    packs: Vec<Pack>,
    /// `universos.txt`: the groups of the character select.
    #[serde(default)]
    universes: Vec<Group>,
}

/// A name that is one plain file of its folder.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 120
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.()+".contains(c))
}

impl Item {
    /// What is written under the catalogue's names stays in its folder.
    fn sane(&self) -> bool {
        plain(&self.id)
            && plain(&self.file)
            && self.size > 0
            && self.size <= MAX_FILE
            && self.sha256.len() == 64
            && self.face.as_ref().is_none_or(|f| plain(&f.file))
            && Path::new(&self.file)
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| match self.kind {
                    Kind::Char => e == "rgc" || (e == "zip" && self.apart()),
                    Kind::Stage => e == "rgs",
                    Kind::Music => {
                        ["mp3", "ogg", "wav", "flac"].contains(&e.to_ascii_lowercase().as_str())
                    }
                })
    }

    fn apart(&self) -> bool {
        self.kind == Kind::Char && rugen_content::is_extra(&self.id)
    }

    /// Whether a file with this SHA-256 is an older version of it.
    fn replaces(&self, sha: &str) -> bool {
        sha != self.sha256 && self.was.iter().any(|w| w.len() >= 8 && sha.starts_with(w))
    }

    /// Its file in the player's folders.
    fn target(&self, root: &Path) -> PathBuf {
        if self.apart() {
            // (its archive is converted on the way in)
            return root.join("jumpforce").join(format!("{}.rgc", self.id));
        }
        let ext = Path::new(&self.file)
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        root.join(match self.kind {
            Kind::Char => "chars",
            Kind::Stage if self.is_3d() => "stages3d",
            Kind::Stage => "stages",
            Kind::Music => "music",
        })
        .join(format!("{}.{ext}", self.id))
    }

    /// A 3D stage: it lives in a folder of its own.
    pub fn is_3d(&self) -> bool {
        self.kind == Kind::Stage && (self.model || crate::stage3d::known(&self.id).is_some())
    }

    /// Its name, as the project's owner wants it.
    pub fn shown(&self) -> String {
        let own = match self.kind {
            Kind::Char => crate::panel::name(&self.id),
            k => crate::panel::thing(k, &self.id).and_then(|t| t.name),
        };
        own.unwrap_or_else(|| self.name.clone())
    }

    /// Its portrait as the manifests describe one.
    pub fn portrait(&self) -> Option<PortraitInfo> {
        self.face.as_ref().map(|f| PortraitInfo {
            file: f.file.clone(),
            width: f.width,
            height: f.height,
            axis: f.axis,
        })
    }
}

/// `catalog.json` as the game uses it: items it cannot place are skipped.
fn parse(text: &str) -> anyhow::Result<Listing> {
    let mut l: Listing = serde_json::from_str(text)?;
    anyhow::ensure!(
        l.version == VERSION,
        "version {}, this game reads {VERSION}",
        l.version
    );
    l.items.retain(|i| i.sane() && !i.apart());
    l.held.retain(Item::sane);
    l.packs.retain(|p| plain(&p.file) && p.sha256.len() == 64);
    Ok(l)
}

/// The list of those kept apart: `.zip` of a MUGEN folder, or `.rgc`.
/// What the screens call the list of the fighters kept apart
/// ([`rugen_content::EXTRA`]).
pub const EXTRAS_NAME: &str = "JUMP FORCE";

/// A search that opens that list: "jump force", and what to look for in it.
pub fn extra_query(q: &str) -> Option<&str> {
    let gap = [' ', '-', '_'];
    let rest = q.trim_start().strip_prefix("jump")?;
    let rest = rest.trim_start_matches(gap).strip_prefix("force")?;
    (rest.is_empty() || rest.starts_with(gap)).then(|| rest.trim_matches(gap))
}

/// What a search looks for once the list is open: its name is no part of it,
/// nor what is left of the name while it is being deleted.
pub fn extra_filter(q: &str) -> &str {
    let q = q.trim();
    let half = q.len() >= 3 && ["jump force", "jumpforce"].iter().any(|n| n.starts_with(q));
    extra_query(q).unwrap_or(if half { "" } else { q })
}

fn parse_extras(text: &str) -> anyhow::Result<Listing> {
    let mut l: Listing = serde_json::from_str(text)?;
    anyhow::ensure!(l.version == VERSION, "version {}", l.version);
    l.items.retain(|i| i.apart() && i.sane());
    l.packs.retain(|p| plain(&p.file) && p.sha256.len() == 64);
    Ok(l)
}

/// `12.4 MB`.
pub fn size(bytes: u64) -> String {
    let mb = bytes as f64 / 1e6;
    if mb >= 1000.0 {
        format!("{:.1} GB", mb / 1000.0)
    } else if mb >= 10.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{:.1} MB", mb.max(0.1))
    }
}

/// A name as its words: GitHub, the catalogue and the player's own files
/// write spaces and dots differently.
fn words(name: &str) -> Vec<String> {
    name.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Where a download is.
#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    Queued,
    /// Bytes so far.
    Running(u64),
    Failed(String),
    Done,
}

/// Seconds after which a page that opens asks for the list again.
pub const STALE: u64 = 60;

/// How the list itself is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Loading,
    Ready,
    /// The last one kept shows, or none.
    Offline,
}

type Key = (Kind, String);

/// Hashes of the player's files, by path, as long as size and time stay.
type Seen = std::collections::BTreeMap<String, ((u64, u64), String)>;

/// Size and time (ns) of a file.
fn stamp(path: &Path) -> Option<(u64, u64)> {
    let m = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    let t = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some((m.len(), u64::try_from(t.as_nanos()).ok()?))
}

/// The title's notice: `{on, line, action}`, off while nothing is outdated.
pub fn title_json() -> Option<serde_json::Value> {
    let n = updates();
    (n > 0).then(|| {
        serde_json::json!({
            "on": true,
            "line": crate::lang::tf("catalog.n_updates", &[("n", &n)]),
            "action": "catalog",
        })
    })
}

/// Fighters and stages with a newer version.
pub fn updates() -> usize {
    get().map_or(0, |c| {
        c.outdated(Kind::Char).len() + c.outdated(Kind::Stage).len()
    })
}

struct State {
    /// On offer; those of `held` that were launched among them.
    items: Vec<Arc<Item>>,
    held: Vec<Arc<Item>>,
    /// Those kept apart, and how their list is doing (`None`: nobody asked).
    extras: Vec<Arc<Item>>,
    extras_status: Option<Status>,
    universes: Vec<Group>,
    status: Status,
    jobs: HashMap<Key, Job>,
    queue: VecDeque<Arc<Item>>,
    installed: HashSet<Key>,
    /// Installed, in a version the catalogue replaced.
    outdated: HashSet<Key>,
    /// Portraits unpacked so far.
    faces: HashSet<String>,
    /// Why each download was asked for ([`crate::temp`]).
    origins: HashMap<Key, crate::temp::Origin>,
    /// When the list was last asked for.
    asked: Option<std::time::Instant>,
}

impl State {
    /// Offer what was launched of what was held back; `true`: that changed.
    fn launch(&mut self) -> bool {
        let (panel, now) = (crate::panel::get(), rugen_fair::trust::now());
        let is_held = |i: &Arc<Item>, all: &[Arc<Item>]| all.iter().any(|h| Arc::ptr_eq(h, i));
        let out = |i: &&Arc<Item>| crate::schedule::launched(&panel.launch, &i.id, now);
        let new: Vec<Arc<Item>> = self.held.iter().filter(out).cloned().collect();
        let had = self.items.iter().filter(|i| is_held(i, &self.held));
        let same = had.clone().count() == new.len() && had.clone().all(|i| is_held(i, &new));
        if !same {
            let held = std::mem::take(&mut self.held);
            self.items.retain(|i| !is_held(i, &held));
            self.items.extend(new);
            self.held = held;
        }
        !same
    }
}

pub struct Catalog {
    state: Mutex<State>,
    wake: Condvar,
    generation: AtomicU64,
    lib: Library,
    dir: PathBuf,
    url: String,
}

static CATALOG: OnceLock<Arc<Catalog>> = OnceLock::new();

/// The running catalogue (the full game only).
pub fn get() -> Option<&'static Arc<Catalog>> {
    CATALOG.get()
}

/// Read the kept catalogue, then the current one, in the background.
pub fn start(lib: &Library) {
    let url = url();
    if url.is_empty() || CATALOG.get().is_some() {
        return;
    }
    let dir = lib.cache_dir().join("catalog");
    let c = Arc::new(Catalog {
        state: Mutex::new(State {
            items: Vec::new(),
            held: Vec::new(),
            extras: Vec::new(),
            extras_status: None,
            universes: Vec::new(),
            status: Status::Loading,
            jobs: HashMap::new(),
            queue: VecDeque::new(),
            installed: HashSet::new(),
            outdated: HashSet::new(),
            faces: HashSet::new(),
            origins: HashMap::new(),
            asked: Some(std::time::Instant::now()),
        }),
        wake: Condvar::new(),
        generation: AtomicU64::new(1),
        lib: lib.clone(),
        dir,
        url,
    });
    let _ = CATALOG.set(c.clone());
    for k in 0..WORKERS {
        let c = c.clone();
        let _ = std::thread::Builder::new()
            .name(format!("catalog-{k}"))
            .spawn(move || c.work());
    }
    let _ = std::thread::Builder::new()
        .name("catalog".into())
        .spawn(move || c.refresh());
}

/// Is this fighter one of the catalogue's, as it is there now? `Err`: there
/// is no list to look in.
/// The catalogue's file with this content, whatever its kind.
pub fn by_fingerprint(fingerprint: &str) -> Option<Arc<Item>> {
    let s = get()?.lock();
    let mut all = s.items.iter();
    all.find(|i| !i.fingerprint.is_empty() && i.fingerprint == fingerprint)
        .cloned()
}

pub fn has(fingerprint: &str) -> Result<bool, ()> {
    get().ok_or(())?.has(fingerprint)
}

/// Before [`has`], from a thread that can wait: the list may still be coming
/// (the game just opened).
pub fn wait_list(lib: &Library) {
    start(lib);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let coming = |c: &Arc<Catalog>| c.has("").is_err() && c.status() == Status::Loading;
    while get().is_some_and(coming) && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// [`has`] of the fighter a player has here, whatever copy of it plays.
pub fn has_original(lib: &Library, e: &rugen_content::Entry) -> Result<bool, ()> {
    let own = lib.prepare_char(e).ok().and_then(|(_, m)| m.fingerprint);
    own.map_or(Ok(false), |f| has(&f))
}

impl Catalog {
    fn has(&self, fingerprint: &str) -> Result<bool, ()> {
        let s = self.lock();
        let mut chars = s.items.iter().filter(|i| i.kind == Kind::Char).peekable();
        chars.peek().ok_or(())?;
        Ok(!fingerprint.is_empty() && chars.any(|i| i.fingerprint == fingerprint))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn changed(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    /// Moves whenever there is something new to draw.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    /// Folder with the portraits.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn has_face(&self, file: &str) -> bool {
        self.lock().faces.contains(file)
    }

    fn look_faces(&self) {
        let faces = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.ends_with(".png"))
            .collect();
        self.lock().faces = faces;
    }

    fn refresh(&self) {
        self.look_faces();
        let kept = self.dir.join("catalog.json");
        if let Ok(l) = std::fs::read_to_string(&kept)
            .map_err(anyhow::Error::from)
            .and_then(|t| parse(&t))
        {
            self.show(l.items, l.held, l.universes);
        }
        crate::panel::refresh(&self.lib);
        let status = match self.download_list(&kept) {
            Ok(()) => Status::Ready,
            Err(e) => {
                log::info!("catalogue: {e:#}");
                Status::Offline
            }
        };
        self.lock().status = status;
        self.changed();
        self.look_outdated();
    }

    /// Which installed files are a version the catalogue replaced. Reads
    /// them (once each: `seen.json` keeps their hashes), so never on the
    /// game's own thread.
    fn look_outdated(&self) {
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let items: Vec<Arc<Item>> = {
            let s = self.lock();
            let had = |i: &&Arc<Item>| !i.was.is_empty() && i.kind != Kind::Music;
            s.items.iter().filter(had).cloned().collect()
        };
        let kept = self.dir.join("seen.json");
        let seen: Seen = std::fs::read_to_string(&kept)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        let mut now = Seen::new();
        let mut outdated = HashSet::new();
        for i in items {
            let path = i.target(&self.lib.root);
            let Some(stamp) = stamp(&path) else { continue };
            let name = path.display().to_string();
            let sha = match seen.get(&name) {
                Some((s, sha)) if *s == stamp => sha.clone(),
                _ => match rugen_update::sha256_file(&path) {
                    Ok(sha) => sha,
                    Err(e) => {
                        log::warn!("catalogue: {name}: {e}");
                        continue;
                    }
                },
            };
            if i.replaces(&sha) {
                outdated.insert((i.kind, i.id.clone()));
            }
            now.insert(name, (stamp, sha));
        }
        if now != seen
            && let Ok(t) = serde_json::to_string(&now)
        {
            let _ = std::fs::write(&kept, t);
        }
        let moved = {
            let mut s = self.lock();
            std::mem::replace(&mut s.outdated, outdated.clone()) != outdated
        };
        if moved {
            log::info!("catalogue: {} with a newer version", outdated.len());
            self.changed();
        }
    }

    /// [`Catalog::look_outdated`] in the background (the page opened).
    pub fn check_updates(self: &Arc<Self>) {
        let c = self.clone();
        let _ = std::thread::Builder::new()
            .name("catalog".into())
            .spawn(move || c.look_outdated());
    }

    /// The installed files of one kind that have a newer version.
    pub fn outdated(&self, kind: Kind) -> HashSet<String> {
        let s = self.lock();
        let here = s
            .outdated
            .iter()
            .filter(|k| k.0 == kind && s.installed.contains(*k));
        here.map(|k| k.1.clone()).collect()
    }

    /// The list as it is now, when the one here is older than `age` seconds: a
    /// page that shows it opened, or the owner's upload is ready. What is on
    /// show stays until something new comes.
    pub fn renew(self: &Arc<Self>, age: u64) {
        {
            let mut s = self.lock();
            let fresh = s.asked.is_some_and(|t| t.elapsed().as_secs() < age);
            if s.status == Status::Loading || fresh {
                return;
            }
            s.asked = Some(std::time::Instant::now());
        }
        let c = self.clone();
        let _ = std::thread::Builder::new()
            .name("catalog".into())
            .spawn(move || {
                // (one at a time: they write the same files)
                static ONE: Mutex<()> = Mutex::new(());
                let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
                crate::panel::refresh(&c.lib);
                match c.download_list(&c.dir.join("catalog.json")) {
                    Ok(()) => {
                        let was = std::mem::replace(&mut c.lock().status, Status::Ready);
                        if was != Status::Ready {
                            c.changed();
                        }
                        c.look_outdated();
                    }
                    Err(e) => log::info!("catalogue: {e:#}"),
                }
            });
    }

    /// Look for a new catalogue again (the screen opened without one).
    pub fn retry(self: &Arc<Self>) {
        {
            let mut s = self.lock();
            if s.status != Status::Offline {
                return;
            }
            s.status = Status::Loading;
        }
        self.changed();
        let c = self.clone();
        let _ = std::thread::Builder::new()
            .name("catalog".into())
            .spawn(move || c.refresh());
    }

    fn download_list(&self, kept: &Path) -> anyhow::Result<()> {
        let text = rugen_update::net::fetch_text(&self.url, 32 << 20)?;
        let l = parse(&text)?;
        let same = std::fs::read_to_string(kept).is_ok_and(|k| k == text);
        if !same || self.lock().items.is_empty() {
            std::fs::create_dir_all(&self.dir)?;
            let tmp = self.dir.join("catalog.json.tmp");
            std::fs::write(&tmp, &text)?;
            std::fs::rename(&tmp, kept)?;
            log::info!("catalogue: {} files", l.items.len());
            self.show(l.items, l.held, l.universes);
        }
        self.bring_faces(&l.packs);
        Ok(())
    }

    /// The portraits: packs already unpacked left their mark.
    fn bring_faces(&self, packs: &[Pack]) {
        for p in packs {
            let mark = self.dir.join(format!("{}.ok", p.file));
            // (older versions marked a pack of one portrait without unpacking it)
            if mark.is_file() && self.has_pack(&p.file) {
                continue;
            }
            match self.unpack_faces(p) {
                Ok(()) => {
                    let _ = std::fs::write(&mark, "");
                    self.look_faces();
                    self.changed();
                    crate::prepare::catalog_moved();
                }
                Err(e) => log::warn!("catalogue: portraits {}: {e:#}", p.file),
            }
        }
    }

    /// Every portrait of a pack is here.
    fn has_pack(&self, pack: &str) -> bool {
        let s = self.lock();
        let all = s.items.iter().chain(&s.held).chain(&s.extras);
        let faces = all.filter_map(|i| i.face.as_ref());
        faces
            .filter(|f| f.pack == pack)
            .all(|f| s.faces.contains(&f.file))
    }

    fn unpack_faces(&self, p: &Pack) -> anyhow::Result<()> {
        let zip = self.dir.join(format!("{}.part", p.file));
        let got =
            rugen_update::net::download(&p.url, &zip, p.size + 1, &mut |_, _| {}).and_then(|sha| {
                anyhow::ensure!(sha == p.sha256, "not the file the catalogue names");
                rugen_update::apply::extract(&zip, rugen_update::ArchiveKind::Zip, &self.dir)
            });
        let _ = std::fs::remove_file(&zip);
        got
    }

    fn show(&self, items: Vec<Item>, held: Vec<Item>, universes: Vec<Group>) {
        let regrouped = {
            let mut s = self.lock();
            s.items = items.into_iter().map(Arc::new).collect();
            s.held = held.into_iter().map(Arc::new).collect();
            s.launch();
            std::mem::replace(&mut s.universes, universes.clone()) != universes
        };
        self.look_installed();
        if regrouped {
            crate::prepare::catalog_moved();
        }
        self.changed();
    }

    /// The panel changed: what it launches comes in, what it does not any
    /// more goes.
    pub fn settle(&self) {
        if self.lock().launch() {
            self.look_installed();
            self.changed();
        }
    }

    /// A file still held back, by its fighter: its owner tries it before
    /// anybody has it, so it counts as on offer here until the list moves.
    pub fn held_item(&self, id: &str) -> Option<Arc<Item>> {
        let item = {
            let mut s = self.lock();
            let mut all = s.held.iter();
            let is = |i: &&Arc<Item>| i.kind == Kind::Char && i.id.eq_ignore_ascii_case(id);
            let item = all.find(is)?.clone();
            if !s.items.iter().any(|i| Arc::ptr_eq(i, &item)) {
                s.items.push(item.clone());
            }
            item
        };
        self.look_installed();
        Some(item)
    }

    /// Compare the catalogue with the player's folders; what is missing
    /// joins the selects.
    pub fn look_installed(&self) {
        let ids = |v: Vec<rugen_content::Entry>| v.into_iter().map(|e| e.id).collect::<Vec<_>>();
        let keys = |v: Vec<String>| v.iter().map(|n| words(n)).collect::<HashSet<_>>();
        let (chars, stages) = (
            keys(ids(self.lib.chars())),
            keys(ids(self.lib.every_stage())),
        );
        let music: Vec<String> = std::fs::read_dir(self.lib.root.join("music"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| Some(e.path().file_stem()?.to_string_lossy().to_string()))
            .filter(|n| !n.starts_with('.'))
            .collect();
        let music = keys(music);
        let mut missing = Vec::new();
        {
            let mut s = self.lock();
            let mut installed = HashSet::new();
            for i in &s.items {
                let here = match i.kind {
                    Kind::Char => &chars,
                    Kind::Stage => &stages,
                    Kind::Music => &music,
                };
                if here.contains(&words(&i.id)) {
                    installed.insert((i.kind, i.id.clone()));
                } else if i.kind != Kind::Music {
                    missing.push(i.clone());
                }
            }
            let apart = keys(ids(self.lib.extras()));
            for i in &s.extras {
                if apart.contains(&words(&i.id)) {
                    installed.insert((i.kind, i.id.clone()));
                }
            }
            // (deleted since: it can be downloaded again)
            s.jobs
                .retain(|k, j| *j != Job::Done || installed.contains(k));
            s.installed = installed;
        }
        crate::prepare::set_catalog(missing);
        let (asked, extras) = {
            let s = self.lock();
            (s.extras_status.is_some(), s.extras.clone())
        };
        if asked {
            crate::prepare::set_extras(&self.lib, &extras);
        }
    }

    /// Somebody searches for the fighters kept apart: their list, the kept
    /// one first (asked for again when the last try had no connection).
    pub fn want_extras(self: &Arc<Self>) {
        {
            let mut s = self.lock();
            if matches!(s.extras_status, Some(Status::Loading | Status::Ready)) {
                return;
            }
            s.extras_status = Some(Status::Loading);
        }
        let c = self.clone();
        let _ = std::thread::Builder::new()
            .name("extras".into())
            .spawn(move || {
                let kept = c.dir.join("jumpforce.json");
                let show = |text: &str| -> anyhow::Result<Vec<Pack>> {
                    let l = parse_extras(text)?;
                    c.lock().extras = l.items.into_iter().map(Arc::new).collect();
                    c.look_installed();
                    c.changed();
                    Ok(l.packs)
                };
                let old = std::fs::read_to_string(&kept).unwrap_or_default();
                if show(&old).is_err() {
                    // (those on the device show without any list)
                    c.look_installed();
                }
                let url = std::env::var("WUGEN_EXTRAS").unwrap_or_else(|_| EXTRAS_URL.into());
                let got = rugen_update::net::fetch_text(&url, 32 << 20).and_then(|text| {
                    let packs = show(&text)?;
                    std::fs::create_dir_all(&c.dir)?;
                    std::fs::write(&kept, &text)?;
                    Ok(packs)
                });
                let (status, packs) = match got {
                    Ok(p) => (Status::Ready, p),
                    Err(e) => {
                        log::info!("extras: {e:#}");
                        (Status::Offline, Vec::new())
                    }
                };
                c.lock().extras_status = Some(status);
                crate::prepare::catalog_moved();
                c.changed();
                c.bring_faces(&packs);
            });
    }

    /// How the list of those kept apart is doing.
    pub fn extras_status(&self) -> Option<Status> {
        self.lock().extras_status
    }

    pub fn universes(&self) -> Vec<Group> {
        self.lock().universes.clone()
    }

    pub fn status(&self) -> Status {
        self.lock().status
    }

    /// The catalogue's fighter `id` (the portraits of the selects and cups
    /// before it is here).
    pub fn char_item(&self, id: &str) -> Option<Arc<Item>> {
        let s = self.lock();
        let apart = rugen_content::is_extra(id);
        let all = if apart { &s.extras } else { &s.items };
        all.iter()
            .find(|i| i.kind == Kind::Char && i.id.eq_ignore_ascii_case(id))
            .cloned()
    }

    /// Who made a fighter, one still held back among them.
    pub fn author_of(&self, id: &str) -> Option<String> {
        let s = self.lock();
        let mut all = s.items.iter().chain(&s.held);
        let of = all.find(|i| i.kind == Kind::Char && i.id.eq_ignore_ascii_case(id));
        of.map(|i| i.author.clone())
    }

    /// The temporary fighters' ids, lowercase ([`crate::temp`]).
    pub fn temp_ids(&self) -> HashSet<String> {
        crate::temp::all(&self.lib.root)
            .into_iter()
            .map(|t| t.id.to_lowercase())
            .collect()
    }

    /// The portrait file of `item`, once unpacked.
    pub fn face_path(&self, item: &Item) -> Option<PathBuf> {
        // (the owner's own picture of it comes first)
        if item.kind == Kind::Char
            && let Some(own) = crate::cardart::card(&item.id)
        {
            return Some(own);
        }
        let f = item.face.as_ref()?;
        self.has_face(&f.file).then(|| self.dir.join(&f.file))
    }

    pub fn library(&self) -> &Library {
        &self.lib
    }

    /// The name of what each file of the catalogue holds.
    pub fn names_by_file(&self) -> HashMap<String, String> {
        let s = self.lock();
        let all = s.items.iter();
        all.chain(&s.held)
            .map(|i| (i.file.clone(), i.name.clone()))
            .collect()
    }

    /// Every file of one kind: installed, and its download if any.
    pub fn list(&self, kind: Kind) -> Vec<(Arc<Item>, bool, Option<Job>)> {
        let s = self.lock();
        s.items
            .iter()
            .filter(|i| i.kind == kind)
            .map(|i| {
                let k = (i.kind, i.id.clone());
                (i.clone(), s.installed.contains(&k), s.jobs.get(&k).cloned())
            })
            .collect()
    }

    /// [`Self::list`] of the fighters kept apart.
    pub fn list_extras(&self) -> Vec<(Arc<Item>, bool, Option<Job>)> {
        let s = self.lock();
        let row = |i: &Arc<Item>| {
            let k = (i.kind, i.id.clone());
            (i.clone(), s.installed.contains(&k), s.jobs.get(&k).cloned())
        };
        s.extras.iter().map(row).collect()
    }

    /// Why that list is empty.
    pub fn extras_notice(&self) -> &'static str {
        match self.extras_status() {
            Some(Status::Offline) => crate::lang::t("select.extras_offline"),
            _ => crate::lang::t("select.extras_loading"),
        }
    }

    /// Download `item` for `origin` (a fight's is temporary, see
    /// [`crate::temp`]); `first`: before everything waiting. From the
    /// CATALOGUE page an installed temporary fighter becomes the player's.
    pub fn fetch(&self, item: &Arc<Item>, first: bool, origin: crate::temp::Origin) {
        use crate::temp::Origin;
        let k = (item.kind, item.id.clone());
        {
            let mut s = self.lock();
            // the CATALOGUE page's ask wins over a fight's
            let was = s.origins.get(&k).copied();
            if origin == Origin::Catalog || was.is_none() {
                s.origins.insert(k.clone(), origin);
            }
            let update = origin == Origin::Catalog && s.outdated.contains(&k);
            if s.installed.contains(&k) && !update {
                drop(s);
                if origin == Origin::Catalog {
                    crate::temp::keep(&self.lib.root, std::slice::from_ref(&item.id));
                    self.changed();
                }
                return;
            }
            match s.jobs.get(&k) {
                Some(Job::Running(_)) => return,
                Some(Job::Done) if !update => return,
                Some(Job::Queued) => {
                    if !first {
                        return;
                    }
                    s.queue.retain(|q| !(q.kind == k.0 && q.id == k.1));
                }
                _ => {}
            }
            s.jobs.insert(k, Job::Queued);
            if first {
                s.queue.push_front(item.clone());
            } else {
                s.queue.push_back(item.clone());
            }
        }
        crate::prepare::fetching(item, 0.0);
        self.wake.notify_one();
        self.changed();
    }

    /// The download of one, and how big it is.
    pub fn job(&self, kind: Kind, id: &str) -> Option<(Job, u64)> {
        let s = self.lock();
        let mut all = s.items.iter().chain(&s.held).chain(&s.extras);
        let i = all.find(|i| i.kind == kind && i.id.eq_ignore_ascii_case(id))?;
        let job = s.jobs.get(&(kind, i.id.clone()))?.clone();
        Some((job, i.size))
    }

    /// Downloads waiting or running.
    pub fn busy(&self) -> usize {
        let s = self.lock();
        s.jobs
            .values()
            .filter(|j| matches!(j, Job::Queued | Job::Running(_)))
            .count()
    }

    /// Drop what waits; what is running finishes.
    pub fn stop(&self) {
        let dropped: Vec<Arc<Item>> = {
            let mut s = self.lock();
            let q: Vec<_> = s.queue.drain(..).collect();
            for i in &q {
                s.jobs.remove(&(i.kind, i.id.clone()));
            }
            q
        };
        for i in dropped {
            crate::prepare::fetch_stopped(&i);
        }
        self.changed();
    }

    fn work(&self) {
        loop {
            let item = {
                let mut s = self.lock();
                let item = loop {
                    if let Some(i) = s.queue.pop_front() {
                        break i;
                    }
                    s = self.wake.wait(s).unwrap_or_else(|e| e.into_inner());
                };
                s.jobs.insert((item.kind, item.id.clone()), Job::Running(0));
                item
            };
            self.changed();
            let k = (item.kind, item.id.clone());
            let mut result = Err(anyhow::anyhow!("not tried"));
            for n in 0..TRIES {
                if n > 0 {
                    std::thread::sleep(std::time::Duration::from_secs(u64::from(2 * n)));
                }
                result = self.bring(&item, &k);
                match &result {
                    Ok(_) => break,
                    Err(e) => log::warn!("catalogue: {} (try {}): {e:#}", item.file, n + 1),
                }
            }
            let job = match &result {
                Ok(_) => Job::Done,
                Err(e) => Job::Failed(format!("{e:#}")),
            };
            if let Ok(path) = &result
                && item.kind == Kind::Char
            {
                let origin = self
                    .lock()
                    .origins
                    .get(&k)
                    .copied()
                    .unwrap_or(crate::temp::Origin::Catalog);
                crate::temp::landed(&self.lib.root, &item.id, &item.name, path, origin);
            }
            let update = {
                let mut s = self.lock();
                let mut update = false;
                if result.is_ok() {
                    s.installed.insert(k.clone());
                    update = s.outdated.remove(&k);
                }
                s.jobs.insert(k, job);
                update
            };
            if let Ok(path) = &result
                && update
            {
                crate::prepare::replaced(&item, path);
            }
            match result {
                Ok(path) => {
                    log::info!("catalogue: {} is in", path.display());
                    crate::prepare::fetched(&item, Ok(path));
                }
                Err(e) => crate::prepare::fetched(&item, Err(format!("{e:#}"))),
            }
            self.changed();
        }
    }

    /// The archive at `part` becomes the content file `target`.
    fn convert(&self, item: &Item, part: &Path, target: &Path) -> anyhow::Result<()> {
        let tmp = self.lib.cache_dir().join("tmp").join(&item.id);
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp)?;
        // (under its own name: it helps to find the fighter's def)
        let zip = tmp.join(&item.file);
        // beside its place, hidden: the last move is within one folder
        let out = part.with_extension("made");
        let kind = rugen_formats::rgc::Kind::Char;
        let made = std::fs::rename(part, &zip)
            .map_err(anyhow::Error::from)
            .and_then(|()| {
                let data = self.lib.data_dir();
                rugen_content::convert::convert_path_in(&zip, &out, kind, &data, &tmp)
                    .map_err(|e| anyhow::anyhow!("{e}"))
            })
            .and_then(|_| {
                rugen_formats::vfs::forget(&out);
                Ok(std::fs::rename(&out, target)?)
            });
        let _ = std::fs::remove_dir_all(&tmp);
        let _ = std::fs::remove_file(&out);
        made
    }

    /// One download, into its folder.
    fn bring(&self, item: &Item, k: &Key) -> anyhow::Result<PathBuf> {
        let target = item.target(&self.lib.root);
        let dir = target.parent().unwrap_or(&self.lib.root).to_path_buf();
        std::fs::create_dir_all(&dir)?;
        // (the reader wants room past the last byte; the hash settles it)
        // hidden, and not a content file's name: no scan takes half of it
        let part = dir.join(format!(".{}.part", item.file));
        let got = rugen_update::net::download(&item.url, &part, item.size + 1, &mut |n, _| {
            let mut s = self.lock();
            let was = s.jobs.insert(k.clone(), Job::Running(n));
            drop(s);
            let pct = |n: u64| n * 100 / item.size;
            if !matches!(was, Some(Job::Running(w)) if pct(w) == pct(n)) {
                crate::prepare::fetching(item, n as f32 / item.size as f32);
                self.changed();
            }
        })
        .and_then(|sha| {
            anyhow::ensure!(sha == item.sha256, "not the file the catalogue names");
            if item.apart() && item.file.to_ascii_lowercase().ends_with(".zip") {
                self.convert(item, &part, &target)?;
            } else {
                std::fs::rename(&part, &target)?;
            }
            // (an update: the old one may still be open)
            rugen_formats::vfs::forget(&target);
            Ok(target)
        });
        if got.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        got
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(kind: &str, id: &str, file: &str) -> String {
        format!(
            r#"{{"kind":"{kind}","id":"{id}","name":"N","file":"{file}","url":"u","size":5,"sha256":"{}"}}"#,
            "0".repeat(64)
        )
    }

    #[test]
    fn only_files_with_a_place_are_listed() {
        let good = [
            item("char", "Evil_Ryu", "Evil_Ryu-1234.rgc"),
            item("stage", "a", "a.rgs"),
            item("music", "song", "My.Song.(live).mp3"),
        ];
        let bad = [
            item("char", "../x", "x.rgc"),
            item("char", ".x", "x.rgc"),
            item("char", "x", "x.so"),
            item("stage", "x", "x.rgc"),
            item("music", "x", "a/b.mp3"),
        ];
        let all = good.iter().chain(&bad).cloned().collect::<Vec<_>>();
        let text = format!(r#"{{"version":1,"items":[{}]}}"#, all.join(","));
        let l = parse(&text).unwrap();
        assert_eq!(l.items.len(), good.len());
        assert_eq!(
            l.items[0].target(Path::new("/w")),
            Path::new("/w/chars/Evil_Ryu.rgc")
        );
        assert_eq!(
            l.items[2].target(Path::new("/w")),
            Path::new("/w/music/song.mp3")
        );
        assert!(parse(r#"{"version":2,"items":[]}"#).is_err());
    }

    #[test]
    fn those_kept_apart_have_their_own_list_and_folder() {
        let all = [
            item("char", "jf-Zoro", "Zoro.zip"),
            item("char", "Ryu", "Ryu.rgc"),
            item("char", "Ken", "Ken.zip"),
        ];
        let text = format!(r#"{{"version":1,"items":[{}]}}"#, all.join(","));
        let ids = |l: Listing| l.items.into_iter().map(|i| i.id).collect::<Vec<_>>();
        assert_eq!(ids(parse(&text).unwrap()), ["Ryu"]);
        let l = parse_extras(&text).unwrap();
        let file = l.items[0].target(Path::new("/w"));
        assert_eq!(file, Path::new("/w/jumpforce/jf-Zoro.rgc"));
        assert_eq!(ids(l), ["jf-Zoro"]);
    }

    /// Only a file that is a version the catalogue replaced gets an update,
    /// never the player's own.
    #[test]
    fn only_a_replaced_version_is_outdated() {
        let dir = std::env::temp_dir().join(format!("wugen-outdated-{}", std::process::id()));
        let chars = dir.join("chars");
        std::fs::create_dir_all(&chars).unwrap();
        let sha = |t: &str| rugen_update::sha256_hex(t.as_bytes());
        let one = |id: &str| {
            format!(
                r#"{{"kind":"char","id":"{id}","name":"N","file":"{id}.rgc","url":"u","size":5,"sha256":"{}","was":["{}"]}}"#,
                sha("new"),
                &sha("old")[..8]
            )
        };
        for (id, text) in [("Old", "old"), ("New", "new"), ("Mine", "mine")] {
            std::fs::write(chars.join(format!("{id}.rgc")), text).unwrap();
        }
        let ids = ["Old", "New", "Mine", "Absent"].map(one).join(",");
        let l = parse(&format!(r#"{{"version":1,"items":[{ids}]}}"#)).unwrap();
        let all = |s: &mut State| {
            s.installed = s.items.iter().map(|i| (i.kind, i.id.clone())).collect();
        };
        let c = Catalog {
            state: Mutex::new(State {
                items: l.items.into_iter().map(Arc::new).collect(),
                held: Vec::new(),
                extras: Vec::new(),
                extras_status: None,
                universes: Vec::new(),
                status: Status::Ready,
                jobs: HashMap::new(),
                queue: VecDeque::new(),
                installed: HashSet::new(),
                outdated: HashSet::new(),
                faces: HashSet::new(),
                origins: HashMap::new(),
                asked: None,
            }),
            wake: Condvar::new(),
            generation: AtomicU64::new(1),
            lib: Library::discover(Some(&dir)),
            dir: dir.clone(),
            url: String::new(),
        };
        all(&mut c.lock());
        for _ in 0..2 {
            // (the second time from the kept hashes)
            c.look_outdated();
            assert_eq!(c.outdated(Kind::Char), HashSet::from(["Old".to_string()]));
        }
        // a fight asking for it never updates; the page does
        let item =
            |c: &Catalog, id: &str| c.lock().items.iter().find(|i| i.id == id).cloned().unwrap();
        c.fetch(&item(&c, "Old"), true, crate::temp::Origin::Select);
        c.fetch(&item(&c, "Mine"), true, crate::temp::Origin::Catalog);
        assert_eq!(c.busy(), 0);
        c.fetch(&item(&c, "Old"), true, crate::temp::Origin::Catalog);
        assert_eq!(c.busy(), 1);
        std::fs::write(chars.join("Old.rgc"), "newer").unwrap();
        c.look_outdated();
        assert!(c.outdated(Kind::Char).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn names_are_the_same_however_they_are_spaced() {
        assert_eq!(words("Evil.Ryu"), words("evil ryu"));
        assert_eq!(words("Evil_Ryu"), words("Evil - Ryu"));
        assert_ne!(words("Ryu"), words("Evil Ryu"));
        assert_ne!(words("stage1-0"), words("stage10"));
    }
}
