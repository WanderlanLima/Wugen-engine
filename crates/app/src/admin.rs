//! What the project's owner does to the catalogue from inside the game: send,
//! replace and delete files of the `conteudo` releases of Wugen-conteudo and
//! sort fighters into universes (`universos.txt`). The page is
//! [`crate::adminscreen`].
//!
//! Hiding the page protects nothing: every change needs the owner's GitHub
//! key. It is typed in once, kept in the game's private folder (never in the
//! Wugen folder, the logs or the repository) and sent to GitHub alone.
//!
//! One worker thread does the calls in order. A file goes up under a name
//! ending in [`PART`], which the converter ignores, and takes its real name
//! last: what is there already is put aside only once the new file is complete.
//!
//! Nothing is lost by a wrong tap: a file deleted or replaced stays on the
//! release under a name ending in [`GONE`], which the converter ignores too,
//! until the owner empties the bin. What the owner says about fighters is the
//! signed panel ([`crate::panel`]), a draft on this device ([`crate::owner`])
//! until it is published.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::Context;
use rugen_content::Library;
use rugen_update::net;
use serde::{Deserialize, Serialize};

use crate::outbox::{self, Job, Outbox, Room, Step};
use crate::universe::{Group, key as plain};

/// Where the game itself is.
const GAME: &str = "WanderlanLima/Wugen-engine";
const REPO: &str = "WanderlanLima/Wugen-conteudo";
const SOURCE: &str = "conteudo";
/// What the converter makes: the game downloads from it.
const MADE: &str = "catalogo";

/// `<base>-<n>`: the converter and the game go on there when one is full.
fn is_more(tag: &str, base: &str) -> bool {
    let n = tag.strip_prefix(base).and_then(|t| t.strip_prefix('-'));
    n.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// What a release is for. The converter reads them all alike: a file on the
/// wrong one still reaches the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shelf {
    /// `conteudo`, and what nobody could tell.
    Fighters,
    Flat,
    Models,
    Songs,
}

impl Shelf {
    const ALL: [Shelf; 4] = [Shelf::Fighters, Shelf::Flat, Shelf::Models, Shelf::Songs];

    fn base(self) -> &'static str {
        match self {
            Shelf::Fighters => SOURCE,
            Shelf::Flat => "conteudo-mapas-2d",
            Shelf::Models => "conteudo-mapas-3d",
            Shelf::Songs => "conteudo-musicas",
        }
    }

    /// `None`: a release of before they were sorted, or none of ours.
    fn of(tag: &str) -> Option<Shelf> {
        let of = |s: &Shelf| tag == s.base() || is_more(tag, s.base());
        Self::ALL.into_iter().find(of)
    }

    /// Where a file or folder goes, by what is in it. The page asks at every
    /// drawing: each is looked into once.
    fn for_file(path: &Path, name: &str) -> Shelf {
        type Seen = std::collections::HashMap<(PathBuf, u64), Shelf>;
        static SEEN: Mutex<Option<Seen>> = Mutex::new(None);
        let end = name.rsplit_once('.').map_or("", |x| x.1).to_lowercase();
        let stage = |model| if model { Shelf::Models } else { Shelf::Flat };
        match end.as_str() {
            "mp3" | "ogg" | "wav" | "flac" => return Shelf::Songs,
            "rgs" | "zip" => {}
            _ => return Shelf::Fighters,
        }
        let key = (
            path.to_path_buf(),
            std::fs::metadata(path).map_or(0, |m| m.len()),
        );
        let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        let seen = seen.get_or_insert_default();
        *seen.entry(key).or_insert_with(|| match end.as_str() {
            "rgs" => stage(rugen_content::entry_is_3d(path)),
            _ => rugen_content::pack::stage_inside(path).map_or(Shelf::Fighters, stage),
        })
    }
}

/// `assets` without the copies left where files were before they were sorted:
/// the same bytes under the same name, on a release of their kind too.
fn once(assets: &[Asset], homes: &[Home]) -> Vec<Asset> {
    let sorted = |a: &Asset| {
        let home = homes.iter().find(|h| h.id == a.release);
        home.and_then(|h| Shelf::of(&h.tag))
            .is_some_and(|s| s != Shelf::Fighters)
    };
    let there: Vec<&Asset> = assets.iter().filter(|a| sorted(a)).collect();
    let copy = |a: &Asset| !sorted(a) && there.iter().any(|t| t.twin(a));
    assets.iter().filter(|a| !copy(a)).cloned().collect()
}

/// Publishing over it would throw away what the other device decided.
pub const FOREIGN: &str = "O QUE ESTÁ PUBLICADO FOI ASSINADO POR OUTRO APARELHO SEU. O JOGO PRECISA CONHECER O CÓDIGO DESTE: VEJA SEGURANÇA.";
const PART: &str = ".part";
const GONE: &str = ".lixo";
/// What a file replaced outside the game is called: it is in the bin too.
const OLD: &str = ".antigo";
const LISTS: [&str; 2] = ["universos.txt", "universes.txt"];
/// The files that wait for their launch ([`crate::schedule`]), one a line.
const HOLDS: &str = "segurados.txt";
const HOLDS_NOTE: &str = "# ficam fora do jogo até o lançamento";
const JSON: &str = "application/vnd.github+json";
/// GitHub's own limit for one file.
const MAX_FILE: u64 = 2 << 30;
/// SHA-256 of the words that open the page, as [`plain`] writes them.
const WORDS: &str = "6631658c063ea7bec9f98ec63fd83dc17a67671aeaadb4221ac3d5a5a234a291";

/// Is this what opens the page?
pub fn opens(text: &str) -> bool {
    let hash = rugen_formats::rgc::sha256(plain(text).as_bytes());
    hash.iter().map(|b| format!("{b:02x}")).collect::<String>() == WORDS
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Asset {
    pub id: u64,
    pub name: String,
    pub size: u64,
    #[serde(default)]
    pub state: String,
    /// `sha256:<hex>`, as GitHub worked it out.
    #[serde(default)]
    pub digest: Option<String>,
    /// The release it is on.
    #[serde(skip)]
    pub release: u64,
}

impl Asset {
    /// As `catalog.json` names its sources.
    fn source(&self) -> String {
        format!("{}:{}", self.id, self.size)
    }

    /// The same file on another release.
    fn twin(&self, o: &Asset) -> bool {
        self.id != o.id
            && self.release != o.release
            && self.digest.is_some()
            && self.digest == o.digest
            && self.name.eq_ignore_ascii_case(&o.name)
    }
}

#[derive(Clone, Debug, Deserialize)]
struct Made {
    kind: crate::catalog::Kind,
    id: String,
    name: String,
    #[serde(default)]
    source: String,
    #[serde(default)]
    face: Option<crate::catalog::Face>,
}

#[derive(Clone, Debug, Deserialize)]
struct Failed {
    error: String,
    source: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct Listing {
    #[serde(default)]
    items: Vec<Made>,
    /// Ready, and held back until they are launched.
    #[serde(default)]
    held: Vec<Made>,
    #[serde(default)]
    failed: Vec<Failed>,
}

/// Something the game offers, or a file still waiting to be converted.
#[derive(Clone, Debug)]
pub struct Entry {
    /// `None`: not converted yet, or it failed (`error`).
    pub kind: Option<crate::catalog::Kind>,
    pub id: String,
    pub name: String,
    pub face: Option<String>,
    pub asset: Asset,
    pub error: Option<String>,
    /// How many entries its file made (deleting it takes them all).
    pub shared: usize,
    /// It waits for its launch: nobody has it yet.
    pub held: bool,
}

#[derive(Clone, Debug)]
pub enum Cmd {
    Key(String),
    Refresh,
    /// Look at the files to send again: there are more, or they may go on.
    Wake,
    /// One more release for files: `conteudo-<n>`.
    Home,
    /// To the bin.
    Delete(Vec<Asset>),
    /// Out of it.
    Restore(Vec<Asset>),
    /// Out of it, beside what has their names now; with their universes.
    Beside(Vec<(Asset, Option<String>)>),
    /// For good.
    Empty(Vec<Asset>),
    /// The draft becomes what every player gets.
    Publish,
    /// How often each file was downloaded.
    Count,
    /// Make the release of the showcase ([`crate::showcase`]).
    Showcase,
}

/// A release of Wugen-conteudo, and how many files it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Home {
    pub id: u64,
    pub tag: String,
    pub used: usize,
    /// The converter reads it.
    pub ours: bool,
}

impl Home {
    /// The converter fills it, and makes the next one itself.
    pub fn made(&self) -> bool {
        self.tag == MADE || is_more(&self.tag, MADE)
    }

    /// Places for more files.
    pub fn free(&self) -> usize {
        let kept = if self.tag == SOURCE { outbox::KEPT } else { 0 };
        (outbox::LIMIT - kept).saturating_sub(self.used)
    }
}

/// A file to send, or a fighter's folder; `over`: the asset it replaces.
#[derive(Clone, Debug)]
pub struct Parcel {
    pub path: PathBuf,
    pub name: String,
    /// As the owner knows it.
    pub label: String,
    pub size: u64,
    pub universe: Option<String>,
    pub over: Option<Asset>,
    /// It waits for its launch.
    pub hold: bool,
}

/// GitHub answered, and did not do it.
#[derive(Debug)]
struct Refusal {
    status: u16,
    /// Too many calls: seconds until it takes more.
    wait: Option<u64>,
    said: String,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (self.wait, self.said.as_str()) {
            (Some(_), _) => f.write_str("O GITHUB PEDIU PARA ESPERAR"),
            (_, "") => f.write_str(why(self.status)),
            (_, said) => write!(f, "O GITHUB RECUSOU: {said}"),
        }
    }
}

impl std::error::Error for Refusal {}

/// What to make of an answer that is not a yes.
fn refusal(r: &net::Reply) -> Refusal {
    let limited = [403, 429].contains(&r.status)
        && (r.wait.is_some() || r.text.to_lowercase().contains("rate limit"));
    // (422 says what is wrong with the file, when the name is not)
    let v: serde_json::Value = serde_json::from_str(&r.text).unwrap_or_default();
    let taken = r.text.contains("already_exists");
    let said = v["errors"][0]["message"].as_str().or(v["message"].as_str());
    let said = said.filter(|_| r.status == 422 && !taken);
    Refusal {
        status: r.status,
        wait: limited.then(|| r.wait.unwrap_or(60).max(5)),
        said: said.unwrap_or_default().to_string(),
    }
}

/// Every release that could take it is full.
#[derive(Debug)]
struct Full;

impl std::fmt::Display for Full {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("NÃO HÁ MAIS LUGAR NOS RELEASES")
    }
}

impl std::error::Error for Full {}

/// The owner took the file off while it was on its way.
#[derive(Debug)]
struct Dropped;

impl std::fmt::Display for Dropped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TIRADO DA FILA")
    }
}

impl std::error::Error for Dropped {}

/// What a file that did not go means for the others.
#[derive(Debug, PartialEq)]
enum After {
    /// It is about this file: the next one goes.
    Next,
    /// It passes: try again in so many seconds (`None`: a little longer each
    /// time).
    Wait(Option<u64>),
    /// It would go wrong for all: the owner has to do something.
    Stop,
}

fn after(e: &anyhow::Error) -> After {
    if let Some(r) = e.chain().find_map(|c| c.downcast_ref::<Refusal>()) {
        return match r.status {
            _ if r.wait.is_some() => After::Wait(r.wait),
            401 | 403 | 404 => After::Stop,
            500.. => After::Wait(None),
            _ => After::Next,
        };
    }
    if e.chain().any(|c| c.is::<Full>()) {
        After::Stop
    } else if net::no_answer(e) {
        After::Wait(None)
    } else {
        After::Next
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Counts {
    pub total: u64,
    pub items: Vec<(String, u64)>,
    /// The APK on the page now, by its name, and how often it was taken.
    pub apk: Option<(String, u64)>,
}

#[derive(Clone, Debug, Default)]
pub struct State {
    pub key: String,
    pub entries: Vec<Entry>,
    /// The bin: deleted or replaced, by the name each had.
    pub gone: Vec<Asset>,
    pub groups: Vec<Group>,
    /// The files held back, by [`plain`] of their name.
    pub holds: Vec<String>,
    /// The panel every player has now (`None`: none was published).
    pub live: Option<crate::panel::Panel>,
    /// There is one, signed by a device this game does not know.
    pub foreign: bool,
    /// The players refuse the one there is (the device that signed it is off
    /// the list): this one can sign it again.
    pub resign: bool,
    /// Downloads by fighter (and stage, song), most first; the APK's.
    pub counts: Option<Counts>,
    /// The converter's last run: how it ended, and when (as GitHub says).
    pub ran: Option<(String, String)>,
    /// What is going on, or how the last thing ended.
    pub line: String,
    pub bad: bool,
    pub busy: bool,
    pub loaded: bool,
    /// The converter on GitHub is at work.
    pub converting: bool,
    /// The converter's last run seen, and the one it was asked to follow.
    run: u64,
    after: Option<(u64, std::time::Instant)>,
    pub assets: Vec<Asset>,
    /// The files of the showcase's own release.
    shown: Vec<Asset>,
    /// The releases, the one the converter fills among them.
    homes: Vec<Home>,
    pub notes: Vec<String>,
    release: u64,
    body: String,
}

pub struct Admin {
    state: Mutex<State>,
    generation: AtomicU64,
    queue: Mutex<Sender<Cmd>>,
    outbox: Mutex<Outbox>,
    /// The file on its way that is not wanted any more.
    dropped: AtomicU64,
    lib: Library,
}

impl State {
    /// The releases, with the files each has now.
    pub fn homes(&self) -> Vec<Home> {
        let mut all = self.homes.clone();
        for h in all.iter_mut().filter(|h| h.ours) {
            h.used = self.assets.iter().filter(|a| a.release == h.id).count();
        }
        all
    }

    /// The names in use: files, those in the bin by what each was called,
    /// and what the converter made of them.
    pub fn names(&self) -> Vec<String> {
        let files = self.assets.iter().map(|a| was(&a.name));
        let made = self.entries.iter().map(|e| e.id.clone());
        files.chain(made).collect()
    }

    /// The showcase's release, once there is one.
    pub fn showcase(&self) -> Option<&Home> {
        self.homes.iter().find(|h| h.tag == crate::showcase::HOME)
    }

    pub fn tag(&self, release: u64) -> String {
        let home = self.homes.iter().find(|h| h.id == release);
        home.map_or(String::new(), |h| h.tag.to_uppercase())
    }

    /// Where there is room, once what `b` still sends is there.
    pub fn rooms(&self, b: &Outbox) -> Vec<Room> {
        let ours = self.homes().into_iter().filter(|h| h.ours);
        ours.map(|h| Room {
            id: h.id,
            free: h.free().saturating_sub(b.coming(h.id)),
        })
        .collect()
    }

    /// Each kind has a release of its own.
    pub fn sorts(&self) -> bool {
        self.has(Shelf::Flat) && self.has(Shelf::Models) && self.has(Shelf::Songs)
    }

    fn has(&self, s: Shelf) -> bool {
        self.homes.iter().any(|h| Shelf::of(&h.tag) == Some(s))
    }

    /// The shelf a file goes to: the fighters' while its own is not there.
    fn shelf(&self, path: &Path, name: &str) -> Shelf {
        let s = Shelf::for_file(path, name);
        if self.has(s) { s } else { Shelf::Fighters }
    }

    /// Whether `a` can have a file of `s` take its place: a fighter and a
    /// stage may share a name.
    fn near(&self, a: &Asset, s: Shelf) -> bool {
        let home = self.homes.iter().find(|h| h.id == a.release);
        match home.and_then(|h| Shelf::of(&h.tag)) {
            Some(of) => of == s,
            None => !self.sorts() || matches!(s, Shelf::Flat | Shelf::Models),
        }
    }

    /// The next name for one more release.
    pub fn next_home(&self) -> String {
        self.next_of(Shelf::Fighters)
    }

    fn next_of(&self, s: Shelf) -> String {
        (2..)
            .map(|n| format!("{}-{n}", s.base()))
            .find(|t| !self.homes.iter().any(|h| h.tag.eq_ignore_ascii_case(t)))
            .unwrap_or_default()
    }
}

static ADMIN: OnceLock<Arc<Admin>> = OnceLock::new();

/// The one running, started on first use.
pub fn get(lib: &Library) -> &'static Arc<Admin> {
    ADMIN.get_or_init(|| {
        let (tx, rx) = channel();
        let a = Arc::new(Admin {
            state: Mutex::new(State {
                key: read_key(lib),
                ..Default::default()
            }),
            generation: AtomicU64::new(1),
            queue: Mutex::new(tx),
            outbox: Mutex::new(Outbox::load(lib)),
            dropped: AtomicU64::new(0),
            lib: lib.clone(),
        });
        // (what was cut goes on)
        a.wake();
        let b = a.clone();
        let _ = std::thread::Builder::new()
            .name("admin".into())
            .spawn(move || b.work(&rx));
        a
    })
}

/// A file of the owner's: in the app's private folder, out of the Wugen one.
pub fn private(lib: &Library, name: &str) -> PathBuf {
    #[cfg(target_os = "android")]
    if let Some(d) = crate::android::app().internal_data_path() {
        return d.join(name);
    }
    lib.root.join(name)
}

fn key_file(lib: &Library) -> PathBuf {
    private(lib, "admin.key")
}

/// The public half of the key this device signs panels with, if it has one.
pub fn own_key(lib: &Library) -> Option<rugen_fair::trust::PublicKey> {
    crate::owner::signing(lib).map(|k| k.public())
}

fn read_key(lib: &Library) -> String {
    std::fs::read_to_string(key_file(lib))
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// Write a file only this app reads, whole or not at all.
pub fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension("tmp");
    let mut o = std::fs::OpenOptions::new();
    o.create(true).write(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.open(&tmp)?.write_all(text.as_bytes())?;
    std::fs::rename(tmp, path)
}

/// GitHub's address; `WUGEN_ADMIN_API` stands in for it in tests.
fn hosts() -> (String, String) {
    match std::env::var("WUGEN_ADMIN_API") {
        Ok(u) => (u.clone(), u),
        Err(_) => (
            "https://api.github.com".into(),
            "https://uploads.github.com".into(),
        ),
    }
}

/// A file name as GitHub keeps it: it would turn odd letters into dots.
pub fn asset_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_.".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    s.trim_matches(['.', '_']).to_string()
}

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(s, _)| s)
}

/// A universe's name as `universos.txt` can hold it.
pub fn group_name(name: &str) -> String {
    let s = name.replace([':', ',', ';', '#', '\n', '\r'], " ");
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    s.to_uppercase().chars().take(40).collect()
}

/// `universos.txt` as `scripts/catalog.py` reads it: the groups and the
/// lines that are notes.
pub fn read_groups(text: &str) -> (Vec<Group>, Vec<String>) {
    let (mut out, mut notes) = (Vec::<Group>::new(), Vec::new());
    for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if line.starts_with('#') {
            notes.push(line.to_string());
        }
        let Some((name, chars)) = line.split_once(':').filter(|_| !line.starts_with('#')) else {
            continue;
        };
        let name = group_name(name);
        let chars = chars.split([',', ';']).map(str::trim);
        let chars = chars.filter(|c| !c.is_empty()).map(str::to_string);
        if name.is_empty() {
            continue;
        }
        match out.iter_mut().find(|g| g.name == name) {
            Some(g) => g.chars.extend(chars),
            None => out.push(Group {
                name,
                chars: chars.collect(),
            }),
        }
    }
    (out, notes)
}

pub fn write_groups(groups: &[Group], notes: &[String]) -> String {
    let mut out: Vec<String> = notes.to_vec();
    for g in groups.iter().filter(|g| !g.chars.is_empty()) {
        out.push(format!("{}: {}", g.name, g.chars.join(", ")));
    }
    out.join("\n") + "\n"
}

/// Move a fighter (known by any of `names`) to `universe`, as `id`.
fn assign(groups: &mut Vec<Group>, names: &[&str], id: &str, universe: &str) {
    let keys: Vec<String> = names.iter().map(|n| plain(n)).collect();
    for g in groups.iter_mut() {
        g.chars.retain(|c| !keys.contains(&plain(c)));
    }
    match groups.iter_mut().find(|g| g.name == universe) {
        Some(g) => g.chars.push(id.to_string()),
        None => groups.push(Group {
            name: universe.to_string(),
            chars: vec![id.to_string()],
        }),
    }
    groups.retain(|g| !g.chars.is_empty());
}

/// The fighters and files to show, from the release and the catalogue.
fn entries(assets: &[Asset], l: &Listing, holds: &[String]) -> Vec<Entry> {
    let mut out = Vec::new();
    for a in assets {
        let ext = a.name.rsplit_once('.').map_or("", |x| x.1).to_lowercase();
        let name = a.name.to_lowercase();
        let own = [LISTS[0], LISTS[1], crate::panel::FILE].contains(&name.as_str());
        let own = own || crate::cardart::is_art(&name) || name == HOLDS;
        if own || ext == "part" || gone(&a.name) {
            continue;
        }
        let source = a.source();
        let of = |all: &'_ [Made]| -> Vec<Made> {
            let some = all.iter().filter(|m| m.source == source);
            some.cloned().collect()
        };
        let held = of(&l.held);
        let on = of(&l.items);
        // (the converter may not have read the list yet)
        let waits = !held.is_empty() || on.is_empty() && holds.contains(&plain(stem(&a.name)));
        let made: Vec<Made> = on.into_iter().chain(held).collect();
        for m in &made {
            out.push(Entry {
                kind: Some(m.kind),
                id: m.id.clone(),
                name: m.name.clone(),
                face: m.face.as_ref().map(|f| f.file.clone()),
                asset: a.clone(),
                error: None,
                shared: made.len(),
                held: waits,
            });
        }
        if made.is_empty() {
            out.push(Entry {
                kind: None,
                id: stem(&a.name).to_string(),
                name: a.name.clone(),
                face: None,
                asset: a.clone(),
                error: l
                    .failed
                    .iter()
                    .find(|f| f.source == source)
                    .map(|f| f.error.clone()),
                shared: 1,
                held: waits,
            });
        }
    }
    // what needs a look first
    out.sort_by_key(|e| (e.kind.is_some(), e.name.to_lowercase()));
    out
}

/// The activity copies what the file manager does not give a path for into
/// `wugen-send/<pick>/<n>/`: once sent it goes.
pub fn drop_copy(path: &Path) {
    let home = path.parent();
    let ours = home.and_then(|p| p.parent()?.parent());
    if let Some(home) = home.filter(|_| ours.is_some_and(|p| p.ends_with("wugen-send"))) {
        let _ = std::fs::remove_dir_all(home);
    }
}

fn plain_hash(digest: &str) -> &str {
    digest.strip_prefix("sha256:").unwrap_or(digest)
}

/// Where each of `files` goes: what takes another's place, to where that is.
/// `None`: to a release that is made when its turn comes.
fn places(s: &State, b: &Outbox, files: &[Parcel]) -> Vec<Option<u64>> {
    let mut rooms = s.rooms(b);
    let mut out: Vec<Option<u64>> = Vec::with_capacity(files.len());
    for p in files {
        let name = asset_name(&p.name);
        let shelf = s.shelf(&p.path, &name);
        let over = p.over.as_ref().map(|o| o.id);
        let named = |a: &&Asset| a.name.eq_ignore_ascii_case(&name) && s.near(a, shelf);
        let old = s.assets.iter().find(|a| Some(a.id) == over);
        let old = old.or_else(|| s.assets.iter().find(named));
        let stays = old.and_then(|a| rooms.iter().find(|r| r.id == a.release && r.free > 0));
        let home = match stays {
            Some(r) => Some(r.id),
            None => {
                // (when the one the owner chose is full, those of its kind)
                let kin = s.homes.iter().filter(|h| Shelf::of(&h.tag) == Some(shelf));
                let mut to = b.to.into_iter().chain(kin.map(|h| h.id));
                to.find_map(|t| outbox::plan(&rooms, Some(t), 1)[0])
            }
        };
        for r in rooms.iter_mut().filter(|r| Some(r.id) == home) {
            r.free -= 1;
        }
        out.push(home);
    }
    out
}

/// Say again where those that wait go.
fn settle(s: &State, b: &mut Outbox) {
    let waits = |j: &&mut Job| j.step == Step::Waiting;
    let mut parcels = Vec::new();
    for j in b.jobs.iter_mut().filter(waits) {
        j.release = 0;
        parcels.push(Parcel {
            path: j.path.clone(),
            name: j.name.clone(),
            label: String::new(),
            size: j.size,
            universe: None,
            over: j.over.clone(),
            hold: false,
        });
    }
    let homes = places(s, b, &parcels);
    for (j, home) in b.jobs.iter_mut().filter(waits).zip(homes) {
        j.release = home.unwrap_or(0);
    }
}

/// Where a file goes now that its turn came: where it was said, unless that
/// filled up meanwhile. `None`: all are full.
fn home_for(s: &State, b: &Outbox, j: &Job) -> Option<u64> {
    let homes = s.homes();
    let open = |h: &&Home| h.ours && h.free() > 0;
    if homes.iter().filter(open).any(|h| h.id == j.release) {
        return Some(j.release);
    }
    let shelf = s.shelf(&j.path, &j.name);
    let chosen = homes.iter().filter(open).find(|h| b.to == Some(h.id));
    let mut kin = homes.iter().filter(open);
    chosen
        .or_else(|| kin.find(|h| Shelf::of(&h.tag) == Some(shelf)))
        .map(|h| h.id)
}

/// A game nobody looks at is stopped within seconds, and what it sends with
/// it: Android is told while there are files on their way.
fn keep_awake(_what: Option<&str>) {
    #[cfg(target_os = "android")]
    crate::android::sending(_what);
}

/// How often the converter is looked at, and how long it may take to start.
const LOOK: std::time::Duration = std::time::Duration::from_secs(20);
const START: std::time::Duration = std::time::Duration::from_secs(180);

/// Is the converter at work? `run`: its newest run (`None`: the key cannot
/// see them), `after`: the one before the last change and how long ago.
fn still(run: Option<(u64, bool)>, after: Option<(u64, std::time::Duration)>) -> bool {
    match (run, after) {
        (Some((_, true)), _) => true,
        // the run that was asked for is not there yet
        (Some((id, false)), Some((old, t))) => id == old && t < START,
        (Some(_), None) => false,
        (None, Some((_, t))) => t < START,
        (None, None) => false,
    }
}

/// Downloads by what each file is; the zips of portraits and the list are
/// nothing anybody chose.
fn counted(
    files: impl Iterator<Item = (String, u64)>,
    names: &std::collections::HashMap<String, String>,
) -> Counts {
    let mut items: Vec<(String, u64)> = files
        .filter_map(|(file, n)| Some((names.get(&file)?.clone(), n)))
        .collect();
    items.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    Counts {
        total: items.iter().map(|i| i.1).sum(),
        items,
        apk: None,
    }
}

/// What became of the files that waited for the converter; `true`: one of
/// them was refused.
fn became(before: &[Asset], now: &[Entry]) -> Option<(String, bool)> {
    let of = |a: &Asset| {
        now.iter()
            .filter(|e| e.asset.id == a.id)
            .collect::<Vec<_>>()
    };
    let (mut good, mut bad) = (Vec::new(), Vec::new());
    for e in before.iter().flat_map(of) {
        if e.kind.is_some() {
            good.push(e.name.to_uppercase());
        } else if e.error.is_some() {
            bad.push(e.name.to_uppercase());
        }
    }
    let said = |v: &[String], one: &str, many: &str| match v {
        [] => None,
        [n] => Some(format!("{n} {one}")),
        v => Some(format!("{} {many}", v.len())),
    };
    let good = said(&good, "JÁ ESTÁ NO JOGO", "ITENS JÁ ESTÃO NO JOGO");
    let bad = said(
        &bad,
        "NÃO FOI CONVERTIDO: VEJA PENDENTES",
        "ITENS NÃO FORAM CONVERTIDOS: VEJA PENDENTES",
    );
    let refused = bad.is_some();
    let all: Vec<String> = good.into_iter().chain(bad).collect();
    (!all.is_empty()).then(|| (all.join(". "), refused))
}

/// GitHub gave no answer: it says nothing about the key.
fn unreached(e: anyhow::Error) -> anyhow::Error {
    use net::Trouble;
    let why = match net::trouble(&e) {
        Trouble::Name => "SEM INTERNET, OU A REDE BLOQUEIA O GITHUB",
        Trouble::Timeout => "O GITHUB DEMOROU DEMAIS. TENTE EM OUTRA REDE",
        Trouble::Secure => "A CONEXÃO SEGURA FALHOU. CONFIRA A DATA E A HORA DO CELULAR",
        Trouble::Cut => "A REDE CORTOU A CONEXÃO COM O GITHUB. TENTE EM OUTRA REDE",
        Trouble::Other => {
            let said = format!("SEM RESPOSTA DO GITHUB: {}", e.root_cause());
            return e.context(said);
        }
    };
    e.context(format!("{why}. A CHAVE NÃO É O PROBLEMA."))
}

fn why(status: u16) -> &'static str {
    match status {
        401 => "O GITHUB NÃO ACEITOU A CHAVE. ELA PODE TER VENCIDO.",
        403 | 404 => {
            "A CHAVE NÃO PODE MUDAR O WUGEN-CONTEUDO (PRECISA DE CONTENTS: READ AND WRITE)."
        }
        422 => "O GITHUB RECUSOU: JÁ EXISTE UM ARQUIVO COM ESSE NOME.",
        _ => "O GITHUB NÃO RESPONDEU DIREITO. TENTE DE NOVO.",
    }
}

impl Admin {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn state(&self) -> State {
        self.lock().clone()
    }

    /// Moves whenever there is something new to draw.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        let out = f(&mut self.lock());
        self.generation.fetch_add(1, Ordering::Relaxed);
        out
    }

    fn say(&self, line: impl Into<String>) {
        let line = line.into();
        self.with(|s| (s.line, s.bad) = (line, false));
    }

    /// Take the last result off the page.
    pub fn hush(&self) {
        let mut s = self.lock();
        if !s.busy {
            (s.line, s.bad) = (String::new(), false);
        }
    }

    pub fn ask(&self, c: Cmd) {
        self.with(|s| s.busy = true);
        if let Ok(q) = self.queue.lock() {
            let _ = q.send(c);
        }
    }

    // ---------------------------------------------------- the files to send

    fn files(&self) -> std::sync::MutexGuard<'_, Outbox> {
        self.outbox.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn outbox(&self) -> Outbox {
        self.files().clone()
    }

    /// Change the list, and keep it.
    fn files_with<T>(&self, f: impl FnOnce(&mut Outbox) -> T) -> T {
        let mut b = self.files();
        let out = f(&mut b);
        b.save(&self.lib);
        drop(b);
        self.generation.fetch_add(1, Ordering::Relaxed);
        out
    }

    fn wake(&self) {
        if let Ok(q) = self.queue.lock() {
            let _ = q.send(Cmd::Wake);
        }
    }

    /// Where each of `files` would go now.
    pub fn places(&self, s: &State, files: &[Parcel]) -> Vec<Option<u64>> {
        places(s, &self.files(), files)
    }

    /// More files to send.
    pub fn post(&self, files: Vec<Parcel>) {
        let s = self.state();
        self.files_with(|b| {
            // (a new round: what arrived in the last one was seen)
            if b.left() == 0 && !b.owed {
                b.jobs.retain(|j| !j.arrived());
            }
            let homes = places(&s, b, &files);
            for (p, home) in files.into_iter().zip(homes) {
                b.add(Job {
                    id: 0,
                    path: p.path,
                    name: asset_name(&p.name),
                    label: p.label,
                    size: p.size,
                    universe: p.universe,
                    over: p.over,
                    release: home.unwrap_or(0),
                    step: Step::Waiting,
                    grouped: false,
                    hold: p.hold,
                });
            }
            (b.paused, b.stuck) = (false, None);
        });
        self.wake();
    }

    /// `true`: after the file that is on its way, none goes until the owner
    /// says so.
    pub fn pause(&self, on: bool) {
        self.files_with(|b| {
            b.paused = on;
            if !on {
                (b.stuck, b.waits) = (None, None);
            }
        });
        self.wake();
    }

    /// Take one off; the one on its way stops.
    pub fn unsend(&self, id: u64) {
        self.files_with(|b| {
            if b.jobs.iter().any(|j| j.id == id && j.step == Step::Sending) {
                self.dropped.store(id, Ordering::Relaxed);
            } else {
                b.jobs.retain(|j| j.id != id);
            }
        });
        self.wake();
    }

    /// Take off all that did not go yet.
    pub fn unsend_all(&self) {
        let left = self.files().jobs.clone();
        let live = left.iter().find(|j| j.step == Step::Sending);
        self.files_with(|b| b.jobs.retain(|j| j.step != Step::Waiting));
        if let Some(j) = live {
            self.unsend(j.id);
        }
        self.wake();
    }

    /// Off the list: what arrived and what failed.
    pub fn tidy(&self) {
        self.files_with(|b| b.jobs.retain(Job::left));
    }

    /// Try what failed once more (`None`: all of it).
    pub fn again(&self, id: Option<u64>) {
        self.files_with(|b| {
            for j in &mut b.jobs {
                if matches!(j.step, Step::Failed(_)) && id.is_none_or(|i| i == j.id) {
                    j.step = Step::Waiting;
                }
            }
            (b.paused, b.stuck) = (false, None);
        });
        self.wake();
    }

    /// Where files go from now on, those that wait too.
    pub fn send_to(&self, to: Option<u64>) {
        let s = self.state();
        self.files_with(|b| {
            b.to = to;
            settle(&s, b);
            b.stuck = None;
        });
        self.wake();
    }

    /// Send what there is to send. The next thing asked for, when there is
    /// one: it goes between two files.
    fn deliver(&self, rx: &Receiver<Cmd>) -> Option<Cmd> {
        // what the releases hold is read once, and then kept in step
        let (mut read, mut tries) = (false, 0);
        loop {
            if let Ok(c) = rx.try_recv() {
                return Some(c);
            }
            if self.lock().key.is_empty() || !self.files().runs() {
                self.settle_up(&mut read);
                keep_awake(None);
                self.files().stand();
                return None;
            }
            let job = self.files().jobs.iter().find(|j| j.left()).cloned();
            let done = if !read {
                self.pull().map(|()| read = true)
            } else if let Some(j) = &job {
                self.deliver_one(j)
            } else {
                // all there: the universes, and the converter
                self.close().map(|()| read = false)
            };
            let Err(e) = done else {
                tries = 0;
                continue;
            };
            log::warn!("admin: sending: {e:#}");
            let said = format!("{e}").to_uppercase();
            let next = after(&e);
            tries += 1;
            let one = job.as_ref().filter(|_| read).map(|j| j.id);
            match (next, one) {
                (After::Next, Some(id)) => {
                    tries = 0;
                    self.files_with(|b| {
                        if e.chain().any(|c| c.is::<Dropped>()) {
                            b.jobs.retain(|j| j.id != id);
                        } else if let Some(j) = b.jobs.iter_mut().find(|j| j.id == id) {
                            j.step = Step::Failed(said);
                        }
                    });
                }
                (After::Wait(asked), _) if tries <= 12 => {
                    let secs = asked.unwrap_or_else(|| outbox::patience(tries - 1));
                    let time = std::time::Duration::from_secs(secs);
                    self.files_with(|b| {
                        b.waits = Some((std::time::Instant::now() + time, said));
                        b.stand();
                    });
                    // (the network may have changed what is there)
                    read = false;
                    let c = rx.recv_timeout(time);
                    self.files_with(|b| b.waits = None);
                    match c {
                        Ok(Cmd::Wake) | Err(RecvTimeoutError::Timeout) => {}
                        Ok(c) => return Some(c),
                        Err(RecvTimeoutError::Disconnected) => return None,
                    }
                }
                _ => {
                    self.files_with(|b| {
                        b.stuck = Some(said);
                        b.stand();
                    });
                }
            }
        }
    }

    /// Stopped by the owner, or by what only the owner can solve: what did
    /// arrive goes into the game meanwhile.
    fn settle_up(&self, read: &mut bool) {
        let owed = {
            let b = self.files();
            b.owed && (b.paused || b.stuck.is_some())
        };
        if *read && owed && !self.lock().key.is_empty() {
            *read = false;
            if let Err(e) = self.close() {
                log::warn!("admin: {e:#}");
            }
        }
    }

    fn deliver_one(&self, j: &Job) -> anyhow::Result<()> {
        let n = {
            let b = self.files();
            (
                b.jobs.iter().filter(|j| !j.left()).count() + 1,
                b.jobs.len(),
            )
        };
        keep_awake(Some(&format!("{} / {} · {}", n.0, n.1, j.label)));
        self.dropped.store(0, Ordering::Relaxed);
        self.files_with(|b| {
            b.sent = 0;
            if let Some(x) = b.jobs.iter_mut().find(|x| x.id == j.id) {
                x.step = Step::Sending;
            }
        });
        anyhow::ensure!(
            j.path.exists(),
            "O ARQUIVO NÃO ESTÁ MAIS NO CELULAR. ESCOLHA DE NOVO"
        );
        // (before the file: the converter may look at any time)
        if j.over.is_none() && self.lock().holds.contains(&plain(stem(&j.name))) != j.hold {
            self.hold(&[stem(&j.name)], j.hold)?;
        }
        let made = j.path.is_dir();
        let file = if made {
            self.pack(&j.path, &j.name)?
        } else {
            j.path.clone()
        };
        let size = std::fs::metadata(&file).map_or(j.size, |m| m.len());
        self.files_with(|b| {
            if let Some(x) = b.jobs.iter_mut().find(|x| x.id == j.id) {
                x.size = size;
            }
        });
        let done = self.put(&file, &j.name, j.over.as_ref(), Some(j));
        if made {
            let _ = std::fs::remove_file(&file);
        }
        let there = done?;
        drop_copy(&j.path);
        self.files_with(|b| {
            b.owed |= !there || j.universe.is_some();
            b.arrive(if there { 0 } else { size });
            if let Some(x) = b.jobs.iter_mut().find(|x| x.id == j.id) {
                x.step = if there { Step::There } else { Step::Sent };
            }
        });
        Ok(())
    }

    /// The files are there: say which universes, and start the converter.
    fn close(&self) -> anyhow::Result<()> {
        let new: Vec<Job> = {
            let b = self.files();
            let new = b.jobs.iter().filter(|j| j.arrived() && !j.grouped);
            new.cloned().collect()
        };
        // (the same file under another name has a universe already)
        let there = self.lock().assets.clone();
        let named = |j: &&Job| there.iter().any(|a| a.name.eq_ignore_ascii_case(&j.name));
        let sorted: Vec<(&str, &str)> = new
            .iter()
            .filter(named)
            .filter_map(|j| Some((stem(&j.name), j.universe.as_deref()?)))
            .collect();
        if !sorted.is_empty() {
            self.group(&sorted)?;
        }
        self.pull()?;
        self.publish()?;
        self.files_with(|b| {
            b.owed = false;
            for j in &mut b.jobs {
                j.grouped |= new.iter().any(|n| n.id == j.id);
            }
        });
        // (one line for all of them: the record holds only so many)
        let sent: Vec<&Job> = new.iter().filter(|j| j.step == Step::Sent).collect();
        let line = match sent.as_slice() {
            [] => return Ok(()),
            [j] => format!("{} FOI ENVIADO", j.name.to_uppercase()),
            all => {
                let s = self.lock();
                let mut tags: Vec<String> = all.iter().map(|j| s.tag(j.release)).collect();
                tags.sort();
                tags.dedup();
                format!("{} ARQUIVOS ENVIADOS PARA {}", all.len(), tags.join(" E "))
            }
        };
        crate::owner::note(&self.lib, line);
        Ok(())
    }

    pub fn forget_key(&self) {
        let _ = std::fs::remove_file(key_file(&self.lib));
        self.with(|s| *s = State::default());
    }

    fn work(&self, rx: &Receiver<Cmd>) {
        let mut next = self.wait(rx);
        // the converter is told once, after the last change
        let mut changed = false;
        while let Some(c) = next {
            if matches!(c, Cmd::Wake) {
                next = self.deliver(rx).or_else(|| self.wait(rx));
                continue;
            }
            // (the converter has nothing to do with the panel or the bin)
            let change = matches!(c, Cmd::Delete(_) | Cmd::Restore(_) | Cmd::Beside(_));
            let mut result = self.run(c);
            if change {
                let line = match &result {
                    Ok(line) => line.clone(),
                    Err(e) => format!("NÃO FOI: {e}").to_uppercase(),
                };
                crate::owner::note(&self.lib, line);
            }
            changed |= change;
            next = rx.try_recv().ok();
            if next.is_some() {
                if let Err(e) = result {
                    log::warn!("admin: {e:#}");
                }
                continue;
            }
            if std::mem::take(&mut changed) {
                let after = self.pull().and_then(|()| self.publish());
                result = result.and_then(|done| after.map(|()| done));
            }
            self.with(|s| {
                s.busy = false;
                match result {
                    Ok(line) => (s.line, s.bad) = (line, false),
                    Err(e) => {
                        log::warn!("admin: {e:#}");
                        (s.line, s.bad) = (format!("{e}").to_uppercase(), true);
                    }
                }
            });
            next = self.deliver(rx).or_else(|| self.wait(rx));
        }
    }

    /// The next thing to do. While GitHub converts, look now and then whether
    /// it is done.
    fn wait(&self, rx: &Receiver<Cmd>) -> Option<Cmd> {
        loop {
            let watch = {
                let s = self.lock();
                s.converting && s.loaded
            };
            if !watch {
                return rx.recv().ok();
            }
            match rx.recv_timeout(LOOK) {
                Ok(c) => return Some(c),
                Err(RecvTimeoutError::Timeout) => {
                    if let Err(e) = self.look() {
                        log::info!("admin: {e:#}");
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return None,
            }
        }
    }

    /// The converter's newest run, and whether it is at work.
    fn last_run(&self) -> Option<(u64, bool)> {
        let path = "actions/workflows/catalogo.yml/runs?per_page=1";
        let text = self.call("GET", path, None).ok()?;
        let v: serde_json::Value = serde_json::from_str(&text).ok()?;
        let r = &v["workflow_runs"][0];
        let text = |k: &str| r[k].as_str().unwrap_or_default().to_string();
        let ran = (text("conclusion"), text("updated_at"));
        self.lock().ran = Some(ran);
        Some((r["id"].as_u64()?, r["status"].as_str()? != "completed"))
    }

    /// The downloads of what the game offers now: GitHub counts each file from
    /// the day it went up, so an updated fighter starts over.
    fn count(&self) -> anyhow::Result<String> {
        #[derive(Deserialize)]
        struct File {
            name: String,
            #[serde(default)]
            download_count: u64,
        }
        #[derive(Deserialize)]
        struct Page {
            #[serde(default)]
            name: String,
            #[serde(default)]
            assets: Vec<File>,
        }
        self.say("CONTANDO OS DOWNLOADS...");
        if !self.lock().loaded {
            self.pull()?;
        }
        let made = self.lock().homes.clone();
        let mut files: Vec<File> = Vec::new();
        for h in made.iter().filter(|h| h.made()) {
            for n in 1.. {
                let path = format!("releases/{}/assets?per_page=100&page={n}", h.id);
                let got: Vec<File> = serde_json::from_str(&self.call("GET", &path, None)?)?;
                let last = got.len() < 100;
                files.extend(got);
                self.say(format!("CONTANDO OS DOWNLOADS... {} ARQUIVOS", files.len()));
                if last {
                    break;
                }
            }
        }
        // (the converted files are named after what the catalogue lists)
        let names: std::collections::HashMap<String, String> = crate::catalog::get()
            .map(|c| c.names_by_file())
            .unwrap_or_default();
        let files = files.into_iter().map(|f| (f.name, f.download_count));
        let mut counts = counted(files, &names);
        // public, and not this key's: without it the rest still counts
        let apk = format!("{}/repos/{GAME}/releases/tags/android-latest", hosts().0);
        let apk = net::fetch_text(&apk, 4 << 20)
            .ok()
            .and_then(|t| serde_json::from_str::<Page>(&t).ok());
        counts.apk = apk.and_then(|p| {
            let file = p.assets.iter().find(|f| f.name.ends_with(".apk"))?;
            Some((p.name.clone(), file.download_count))
        });
        let line = format!("{} DOWNLOADS CONTADOS", counts.total);
        crate::owner::keep_counts(&self.lib, &counts);
        self.with(|s| s.counts = Some(counts));
        Ok(line)
    }

    /// Is the converter done? Then say what became of the files sent, and
    /// bring the game's own list up to date.
    fn look(&self) -> anyhow::Result<()> {
        let run = self.last_run();
        let (after, before) = {
            let s = self.lock();
            let waits = |e: &&Entry| e.kind.is_none() && e.error.is_none();
            let before: Vec<Asset> = s
                .entries
                .iter()
                .filter(waits)
                .map(|e| e.asset.clone())
                .collect();
            (s.after, before)
        };
        if still(run, after.map(|a| (a.0, a.1.elapsed()))) {
            return Ok(());
        }
        self.with(|s| s.after = None);
        self.pull()?;
        if let Some(c) = crate::catalog::get() {
            c.renew(0);
        }
        let line = became(&before, &self.lock().entries);
        if let Some((line, bad)) = line {
            crate::owner::note(&self.lib, line.clone());
            self.with(|s| (s.line, s.bad) = (line, bad));
        }
        Ok(())
    }

    fn run(&self, c: Cmd) -> anyhow::Result<String> {
        match c {
            Cmd::Key(k) => {
                let k: String = k.split_whitespace().collect();
                anyhow::ensure!(
                    k.len() >= 20 && k.chars().all(|c| c.is_ascii_graphic()),
                    "ISSO NÃO PARECE UMA CHAVE DO GITHUB"
                );
                self.say("CONFERINDO A CHAVE...");
                self.with(|s| s.key = k.clone());
                let ok = self.pull().and_then(|()| self.can_write());
                if let Err(e) = ok {
                    self.with(|s| {
                        *s = State {
                            busy: true,
                            ..Default::default()
                        }
                    });
                    return Err(e);
                }
                write_private(&key_file(&self.lib), &k).context("NÃO DEU PARA GUARDAR A CHAVE")?;
                Ok("TUDO CERTO: A CHAVE FICOU GUARDADA SÓ NESTE APARELHO".into())
            }
            Cmd::Refresh => {
                self.say("LENDO O GITHUB...");
                self.pull()?;
                // (a launch whose day came while the page was closed)
                let live = self.lock().live.clone();
                if let Some(p) = live
                    && let Err(e) = self.let_go(&p)
                {
                    log::warn!("admin: launch: {e:#}");
                }
                Ok(String::new())
            }
            Cmd::Delete(all) => {
                self.each("LEVANDO PARA A LIXEIRA", &all, |a| self.bin(a))?;
                Ok(match all.as_slice() {
                    [a] => format!("{} FOI PARA A LIXEIRA", a.name.to_uppercase()),
                    _ => format!("{} FORAM PARA A LIXEIRA", all.len()),
                })
            }
            Cmd::Restore(all) => {
                self.each("TRAZENDO DE VOLTA", &all, |a| self.unbin(a))?;
                Ok(match all.as_slice() {
                    [a] => format!("{} VOLTOU", was(&a.name).to_uppercase()),
                    _ => format!("{} VOLTARAM", all.len()),
                })
            }
            Cmd::Beside(all) => {
                let files: Vec<Asset> = all.iter().map(|x| x.0.clone()).collect();
                let names = std::cell::RefCell::new(Vec::new());
                self.each("TRAZENDO DE VOLTA", &files, |a| {
                    let name = beside(&was(&a.name), &self.lock().names());
                    self.rename(a, &name)?;
                    names.borrow_mut().push(name);
                    Ok(())
                })?;
                let names = names.into_inner();
                let sorted: Vec<(&str, &str)> = names
                    .iter()
                    .zip(&all)
                    .filter_map(|(n, x)| Some((stem(n), x.1.as_deref()?)))
                    .collect();
                if !sorted.is_empty() {
                    self.group(&sorted)?;
                }
                Ok(match names.as_slice() {
                    [n] => format!("{} VOLTOU, E O OUTRO CONTINUA NO JOGO", n.to_uppercase()),
                    _ => format!("{} VOLTARAM, E OS OUTROS CONTINUAM NO JOGO", names.len()),
                })
            }
            Cmd::Empty(all) => {
                self.each("APAGANDO DE VEZ", &all, |a| self.delete(a))?;
                self.pull()?;
                Ok(match all.as_slice() {
                    [a] => format!("{} FOI APAGADO DE VEZ", was(&a.name).to_uppercase()),
                    _ => format!("{} FORAM APAGADOS DE VEZ", all.len()),
                })
            }
            Cmd::Publish => self.publish_panel(),
            Cmd::Count => self.count(),
            Cmd::Home => self.new_home(),
            Cmd::Showcase => {
                self.say("CRIANDO O RELEASE...");
                self.pull()?;
                self.show_home()?;
                Ok("O RELEASE VITRINE ESTÁ PRONTO: SÓ VÍDEOS E BANNERS VÃO PARA LÁ".into())
            }
            // (not a call: `work` sees to it)
            Cmd::Wake => Ok(String::new()),
        }
    }

    // ------------------------------------------------------------- GitHub

    fn call(&self, method: &str, path: &str, body: Option<&str>) -> anyhow::Result<String> {
        self.call_as(method, path, JSON, body)
    }

    fn call_as(
        &self,
        method: &str,
        path: &str,
        accept: &str,
        body: Option<&str>,
    ) -> anyhow::Result<String> {
        let key = self.lock().key.clone();
        let url = format!("{}/repos/{REPO}/{path}", hosts().0);
        let r = net::api(method, &url, &key, accept, body).map_err(unreached)?;
        if !(200..300).contains(&r.status) {
            log::warn!("admin: {method} {path}: http {}", r.status);
            return Err(refusal(&r).into());
        }
        Ok(r.text)
    }

    /// Everything the page shows, as it is now.
    fn pull(&self) -> anyhow::Result<()> {
        #[derive(Deserialize)]
        struct Release {
            id: u64,
            tag_name: String,
            draft: bool,
            #[serde(default)]
            body: Option<String>,
            #[serde(default)]
            assets: Vec<serde::de::IgnoredAny>,
        }
        let mut all: Vec<Release> =
            serde_json::from_str(&self.call("GET", "releases?per_page=100", None)?)?;
        all.retain(|r| !r.draft);
        let is_ours = |r: &Release| r.tag_name.starts_with(SOURCE);
        // the main one, then by name, then what the converter does not read
        all.sort_by_key(|r| {
            (
                !is_ours(r),
                r.tag_name != SOURCE && !r.tag_name.starts_with(MADE),
                r.tag_name.clone(),
            )
        });
        let homes: Vec<Home> = all
            .iter()
            .map(|r| Home {
                id: r.id,
                tag: r.tag_name.clone(),
                used: r.assets.len(),
                ours: is_ours(r),
            })
            .collect();
        let ours: Vec<Release> = all.into_iter().filter(is_ours).collect();
        let main = ours
            .iter()
            .find(|r| r.tag_name == SOURCE)
            .context("O WUGEN-CONTEUDO NÃO TEM O RELEASE CONTEUDO")?;
        let (release, body) = (main.id, main.body.clone().unwrap_or_default());
        let mut assets = Vec::new();
        for r in &ours {
            assets.extend(self.files_of(r.id)?);
        }
        let show = homes.iter().find(|h| h.tag == crate::showcase::HOME);
        let shown = match show.map(|h| h.id) {
            Some(id) => self.files_of(id)?,
            None => Vec::new(),
        };
        // uploads that were cut just before they took their name
        for i in 0..assets.len() {
            let Some(name) = assets[i].name.strip_suffix(PART).map(str::to_string) else {
                continue;
            };
            let free = !assets.iter().any(|a| a.name.eq_ignore_ascii_case(&name));
            if free && assets[i].state == "uploaded" {
                let to = serde_json::json!({ "name": name }).to_string();
                let path = format!("releases/assets/{}", assets[i].id);
                if self.call("PATCH", &path, Some(&to)).is_ok() {
                    assets[i].name = name;
                }
            }
        }
        let mut text = String::new();
        for a in assets.iter().filter(|a| is_list(&a.name)) {
            let path = format!("releases/assets/{}", a.id);
            text += &self.call_as("GET", &path, "application/octet-stream", None)?;
            text.push('\n');
        }
        let (groups, notes) = read_groups(&text);
        let mut holds = Vec::new();
        for a in assets.iter().filter(|a| a.name.eq_ignore_ascii_case(HOLDS)) {
            let path = format!("releases/assets/{}", a.id);
            let text = self.call_as("GET", &path, "application/octet-stream", None)?;
            holds.extend(read_holds(&text));
        }
        let panel = assets.iter().find(|a| a.name == crate::panel::FILE);
        let mut resign = false;
        let live = match panel {
            Some(a) => {
                let path = format!("releases/assets/{}", a.id);
                let text = self.call_as("GET", &path, "application/octet-stream", None)?;
                let own = own_key(&self.lib);
                crate::panel::open(&text, own.as_ref())
                    .inspect_err(|e| log::warn!("admin: {}: {e:#}", crate::panel::FILE))
                    .or_else(|_| {
                        let mine = own.as_ref().is_some_and(crate::panel::in_build);
                        let p = crate::panel::left_behind(&text, mine)?;
                        resign = true;
                        anyhow::Ok(p)
                    })
                    .ok()
            }
            None => None,
        };
        let foreign = panel.is_some() && live.is_none();
        let gone = assets.iter().filter(|a| self::gone(&a.name));
        let gone: Vec<Asset> = gone.cloned().collect();
        // public and only for show: without them the files still list
        let list: Listing = net::fetch_text(&crate::catalog::url(), 32 << 20)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        let run = self.last_run();
        self.with(|s| {
            // (a run just asked for may not be on GitHub's list yet)
            let converting = run.is_some_and(|r| r.1) || s.after.is_some();
            s.run = run.map_or(s.run, |r| r.0);
            s.entries = entries(&once(&assets, &homes), &list, &holds);
            s.holds = holds;
            (s.assets, s.groups, s.notes) = (assets, groups, notes);
            s.shown = shown;
            s.homes = homes;
            (s.gone, s.live) = (gone, live);
            (s.foreign, s.resign) = (foreign, resign);
            (s.release, s.body, s.converting, s.loaded) = (release, body, converting, true);
        });
        Ok(())
    }

    /// Every file of a release.
    fn files_of(&self, release: u64) -> anyhow::Result<Vec<Asset>> {
        let mut all = Vec::new();
        for page in 1.. {
            let path = format!("releases/{release}/assets?per_page=100&page={page}");
            let got: Vec<Asset> = serde_json::from_str(&self.call("GET", &path, None)?)?;
            let n = got.len();
            all.extend(got.into_iter().map(|a| Asset { release, ..a }));
            if n < 100 {
                break;
            }
        }
        Ok(all)
    }

    /// Reading is open to anybody: only writing shows what the key can do.
    fn can_write(&self) -> anyhow::Result<()> {
        let (id, body) = {
            let s = self.lock();
            (s.release, s.body.clone())
        };
        let same = serde_json::json!({ "body": body }).to_string();
        self.call("PATCH", &format!("releases/{id}"), Some(&same))?;
        Ok(())
    }

    /// Saving the release starts the converter; files alone do not.
    fn publish(&self) -> anyhow::Result<()> {
        const MARK: &str = "<!-- wugen ";
        let (id, body) = {
            let s = self.lock();
            (s.release, s.body.clone())
        };
        let kept = body.split(MARK).next().unwrap_or_default().trim_end();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let body = serde_json::json!({ "body": format!("{kept}\n\n{MARK}{now} -->") });
        self.call("PATCH", &format!("releases/{id}"), Some(&body.to_string()))?;
        self.with(|s| {
            s.converting = true;
            s.after = Some((s.run, std::time::Instant::now()));
        });
        Ok(())
    }

    fn delete(&self, a: &Asset) -> anyhow::Result<()> {
        // gone already is as good
        if self.lock().assets.iter().any(|x| x.id == a.id) {
            self.call("DELETE", &format!("releases/assets/{}", a.id), None)?;
        }
        Ok(())
    }

    /// Do `f` to each file, saying how far it is.
    fn each(
        &self,
        what: &str,
        all: &[Asset],
        f: impl Fn(&Asset) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        self.pull()?;
        for (i, a) in all.iter().enumerate() {
            let of = match all.len() {
                1 => String::new(),
                n => format!(" {} DE {n}", i + 1),
            };
            self.say(format!("{what}{of}..."));
            f(a)?;
        }
        Ok(())
    }

    fn rename(&self, a: &Asset, name: &str) -> anyhow::Result<()> {
        let to = serde_json::json!({ "name": name }).to_string();
        self.call("PATCH", &format!("releases/assets/{}", a.id), Some(&to))?;
        self.with(|s| {
            for x in s.assets.iter_mut().filter(|x| x.id == a.id) {
                x.name = name.to_string();
            }
        });
        Ok(())
    }

    /// Put a file aside, under a name nothing has.
    fn bin(&self, a: &Asset) -> anyhow::Result<()> {
        // (a copy of it elsewhere would come back in its place)
        let (names, all) = {
            let s = self.lock();
            let Some(a) = s.assets.iter().find(|x| x.id == a.id) else {
                return Ok(());
            };
            let names = s.assets.iter().map(|x| x.name.to_lowercase());
            let twins = s.assets.iter().filter(|x| x.twin(a));
            let all: Vec<Asset> = twins.chain([a]).cloned().collect();
            (names.collect::<Vec<String>>(), all)
        };
        let name = bin_name(&a.name, &names);
        all.iter().try_for_each(|x| self.rename(x, &name))
    }

    /// The other way: what took its name meanwhile goes to the bin.
    fn unbin(&self, a: &Asset) -> anyhow::Result<()> {
        let name = was(&a.name);
        let there = self.lock().assets.clone();
        for x in there.iter().filter(|x| x.name.eq_ignore_ascii_case(&name)) {
            // (a fighter does not send a stage of its name away)
            if x.release != a.release && self.lock().sorts() {
                continue;
            }
            self.bin(x)?;
        }
        self.rename(a, &name)
    }

    /// Sign the draft, put it on the release and in force here.
    fn publish_panel(&self) -> anyhow::Result<String> {
        self.say("PUBLICANDO...");
        self.pull()?;
        let (live, foreign, resign) = {
            let s = self.lock();
            let live = s.live.clone().unwrap_or_default();
            (live, s.foreign, s.resign)
        };
        anyhow::ensure!(!foreign, "{FOREIGN}");
        let draft = crate::owner::draft(&self.lib, &live);
        anyhow::ensure!(
            resign || !draft.panel.same(&live),
            "NADA MUDOU: NÃO HÁ O QUE PUBLICAR"
        );
        let unfinished = draft.panel.events.values().any(|e| !e.whole());
        anyhow::ensure!(
            !unfinished,
            "FALTA O TÍTULO, O LUTADOR OU O VÍDEO EM UM ITEM DE EVENTOS"
        );
        let mut p = draft.panel.clone();
        let held: Vec<String> = {
            let s = self.lock();
            let held = s.entries.iter().filter(|e| e.held);
            held.map(|e| crate::panel::id_key(&e.id)).collect()
        };
        let time = rugen_fair::trust::now();
        crate::schedule::clean(&mut p, time, |k| held.iter().any(|h| h == k));
        p.version = crate::panel::VERSION;
        p.serial = live.serial.max(crate::panel::serial()) + 1;
        p.when = time;
        let key = crate::owner::signing_or_new(&self.lib)?;
        // (published anyway, it would undo for the players what the other
        // device decided)
        anyhow::ensure!(
            !crate::panel::refused(&key.public()),
            "ESTE APARELHO AINDA NÃO PODE PUBLICAR. VEJA SEGURANÇA > OUTRO APARELHO. O RASCUNHO FICOU GUARDADO."
        );
        self.send_art(&mut p)?;
        self.send_shows(&mut p)?;
        self.say("PUBLICANDO...");
        let blob = key.sign(crate::panel::PURPOSE, &p)?;
        let text = serde_json::to_string(&blob)?;
        let dir = self.lib.cache_dir();
        std::fs::create_dir_all(&dir)?;
        let file = dir.join("admin-painel.json");
        std::fs::write(&file, &text)?;
        let done = self.send(&file, crate::panel::FILE);
        let _ = std::fs::remove_file(&file);
        done?;
        crate::panel::take(&self.lib, &text)?;
        crate::owner::published(&self.lib, &live, &p);
        self.drop_art(&p);
        self.drop_shows(&p);
        // (it is out already: a trouble here is put right when the page opens)
        if let Err(e) = self.let_go(&p) {
            log::warn!("admin: launch: {e:#}");
        }
        Ok(if crate::panel::in_build(&key.public()) {
            "PUBLICADO: OS JOGADORES RECEBEM QUANDO ABRIREM O JOGO".into()
        } else {
            "PUBLICADO, MAS SÓ ESTE APARELHO ACEITA POR ENQUANTO. VEJA SEGURANÇA".into()
        })
    }

    /// The pictures of `p` that are not on a release go up; each says where
    /// it is.
    fn send_art(&self, p: &mut crate::panel::Panel) -> anyhow::Result<()> {
        let wants: Vec<String> = p
            .fighters
            .values()
            .filter_map(|f| Some(f.art.as_ref()?.file()))
            .collect();
        let there = |s: &State, name: &str| {
            let a = s.assets.iter().find(|a| a.name == name)?;
            let home = s.homes.iter().find(|h| h.id == a.release)?;
            Some(home.tag.clone())
        };
        let left = |s: &State| wants.iter().filter(|w| there(s, w).is_none()).count();
        let (all, mut n) = (left(&self.lock()), 0);
        for (id, f) in &mut p.fighters {
            let Some(art) = &mut f.art else { continue };
            let name = art.file();
            // (two fighters may share one)
            if there(&self.lock(), &name).is_none() {
                n += 1;
                self.say(format!("ENVIANDO AS IMAGENS: {n} DE {all}..."));
                let file = crate::cardart::local(art).with_context(|| {
                    format!(
                        "A IMAGEM DE {} NÃO ESTÁ MAIS NESTE APARELHO. ESCOLHA DE NOVO",
                        id.to_uppercase()
                    )
                })?;
                let size = std::fs::metadata(&file.full)?.len();
                // (a file of its own, in no list: where there is room)
                let job = Job {
                    id: u64::MAX,
                    path: file.full.clone(),
                    name: name.clone(),
                    label: name.clone(),
                    size,
                    universe: None,
                    over: None,
                    release: 0,
                    step: crate::outbox::Step::Sending,
                    grouped: false,
                    hold: false,
                };
                self.put(&file.full, &name, None, Some(&job))?;
            }
            art.tag = there(&self.lock(), &name).context("A IMAGEM NÃO CHEGOU AO GITHUB")?;
        }
        Ok(())
    }

    /// Pictures no fighter wears any more leave the releases (this device
    /// has them still, should an older panel come back).
    fn drop_art(&self, p: &crate::panel::Panel) {
        let used: Vec<String> = p
            .fighters
            .values()
            .filter_map(|f| Some(f.art.as_ref()?.file()))
            .collect();
        let all = self.lock().assets.clone();
        let old = all
            .iter()
            .filter(|a| crate::cardart::is_art(&a.name) && !used.contains(&a.name));
        for a in old {
            match self.delete(a) {
                Ok(()) => self.with(|s| s.assets.retain(|x| x.id != a.id)),
                Err(e) => log::warn!("admin: {}: {e:#}", a.name),
            }
        }
    }

    /// The showcase's release, made when there is none yet.
    fn show_home(&self) -> anyhow::Result<u64> {
        if let Some(id) = self.lock().showcase().map(|h| h.id) {
            return Ok(id);
        }
        let tag = crate::showcase::HOME;
        let body = serde_json::json!({
            "tag_name": tag,
            "name": "Vitrine do Wugen",
            "body": "Vídeos e banners da tela inicial, enviados pelo Modo Adm. Nada mais entra aqui.",
            "prerelease": true,
        });
        let id = self.make_release(&body)?;
        self.with(|s| {
            s.homes.push(Home {
                id,
                tag: tag.into(),
                used: 0,
                ours: false,
            });
        });
        crate::owner::note(&self.lib, "VITRINE FOI CRIADO".into());
        Ok(id)
    }

    /// The banners and clips of `p` that are not there go up.
    fn send_shows(&self, p: &mut crate::panel::Panel) -> anyhow::Result<()> {
        let mut all: Vec<&mut crate::showcase::Media> = p
            .events
            .values_mut()
            .filter_map(|e| e.show.media.as_mut())
            .collect();
        let n = all.len();
        for (i, m) in all.iter_mut().enumerate() {
            let name = m.file();
            let same = |a: &Asset| {
                a.name == name
                    && a.size == m.bytes
                    && a.state == "uploaded"
                    && a.digest
                        .as_deref()
                        .is_none_or(|d| plain_hash(d) == m.sha256)
            };
            let there = self.lock().shown.clone();
            if !there.iter().any(same) {
                let home = self.show_home()?;
                self.say(format!("ENVIANDO VÍDEOS E BANNERS: {} DE {n}...", i + 1));
                let file = m.local().context(
                    "UM VÍDEO OU BANNER NÃO ESTÁ MAIS NESTE APARELHO. ESCOLHA DE NOVO EM EVENTOS",
                )?;
                // (one cut on its way holds the name)
                for a in there.iter().filter(|a| a.name == name) {
                    self.call("DELETE", &format!("releases/assets/{}", a.id), None)?;
                    self.with(|s| s.shown.retain(|x| x.id != a.id));
                }
                self.carry(home, &file, &name, &name, m.bytes, None)?;
            }
            m.tag = crate::showcase::HOME.into();
        }
        Ok(())
    }

    /// Those nothing shows any more leave the release (this device keeps
    /// them, should an older panel come back).
    fn drop_shows(&self, p: &crate::panel::Panel) {
        let media = p.events.values().filter_map(|e| e.show.media.as_ref());
        let used: Vec<String> = media.map(crate::showcase::Media::file).collect();
        let there = self.lock().shown.clone();
        for a in there.iter().filter(|a| !used.contains(&a.name)) {
            match self.call("DELETE", &format!("releases/assets/{}", a.id), None) {
                Ok(_) => self.with(|s| s.shown.retain(|x| x.id != a.id)),
                Err(e) => log::warn!("admin: {}: {e:#}", a.name),
            }
        }
    }

    /// One of the page's own files, on the first release: the game looks for
    /// the panel there alone.
    fn send(&self, file: &Path, name: &str) -> anyhow::Result<()> {
        self.pull()?;
        self.put(file, name, None, None)?;
        self.pull()
    }

    /// Upload `file` as `name`; what has the name now, and `over`, make way
    /// once it is up (to the bin, the lists aside). `true`: the same file was
    /// there already. The list of assets is kept in step, not read again.
    fn put(
        &self,
        file: &Path,
        name: &str,
        over: Option<&Asset>,
        job: Option<&Job>,
    ) -> anyhow::Result<bool> {
        let size = std::fs::metadata(file)
            .context("NÃO DEU PARA ABRIR O ARQUIVO")?
            .len();
        anyhow::ensure!(size > 0, "O ARQUIVO ESTÁ VAZIO");
        anyhow::ensure!(size <= MAX_FILE, "O GITHUB SÓ ACEITA ARQUIVOS DE ATÉ 2 GB");
        let name = asset_name(name);
        let same = |a: &Asset, n: &str| a.name.eq_ignore_ascii_case(n);
        let part = format!("{name}{PART}");
        // (what shares the name and is something else stays)
        let (there, all) = {
            let s = self.lock();
            let shelf = job.map(|j| s.shelf(&j.path, &name));
            let near = |a: &&Asset| {
                shelf.is_none_or(|k| s.near(a, k))
                    || over.is_some_and(|o| o.id == a.id)
                    || job.is_some_and(|j| j.release == a.release)
            };
            let there: Vec<Asset> = s.assets.iter().filter(near).cloned().collect();
            (there, s.assets.clone())
        };
        // whole and the same: by what GitHub says of its bytes
        let mut hash = None;
        let mut whole = |all: &[Asset], n: &str| -> anyhow::Result<Option<Asset>> {
            let mut some = all.iter().filter(|a| {
                same(a, n) && a.size == size && a.state == "uploaded" && a.digest.is_some()
            });
            let Some(a) = some.next() else {
                return Ok(None);
            };
            if hash.is_none() {
                hash = Some(net::digest(file).context("NÃO DEU PARA LER O ARQUIVO")?);
            }
            let is = |a: &Asset| a.digest.as_deref().map(plain_hash) == hash.as_deref();
            Ok(is(a).then(|| a.clone()))
        };
        if let Some(a) = whole(&there, &name)? {
            // (another one it was to replace still goes)
            for o in there.iter().filter(|x| over.is_some_and(|o| o.id == x.id)) {
                if o.id != a.id {
                    self.bin(o)?;
                }
            }
            return Ok(true);
        }
        // under another name: the converter takes no fighter twice
        let in_use = |a: &&Asset| {
            ![GONE, PART].iter().any(|e| a.name.ends_with(e)) && !same(a, &name) && a.size == size
        };
        if job.is_some() && over.is_none() {
            for n in all.iter().filter(in_use).map(|a| a.name.clone()) {
                if whole(&all, &n)?.is_some() {
                    return Ok(true);
                }
            }
        }
        let old: Vec<Asset> = there
            .iter()
            .filter(|a| same(a, &name) || over.is_some_and(|o| o.id == a.id))
            .cloned()
            .collect();
        // up already, cut before it took its name
        let new = match whole(&there, &part)? {
            Some(a) => a,
            None => {
                for a in there.iter().filter(|a| same(a, &part)) {
                    self.delete(a)?;
                    self.with(|s| s.assets.retain(|x| x.id != a.id));
                }
                self.upload(file, &part, &name, size, job)?
            }
        };
        for a in &old {
            let list = is_list(&a.name) || a.name.eq_ignore_ascii_case(HOLDS);
            if list || a.name == crate::panel::FILE {
                self.delete(a)?;
                self.with(|s| s.assets.retain(|x| x.id != a.id));
            } else {
                self.bin(a)?;
            }
        }
        let mut tries = 0;
        while let Err(e) = self.rename(&new, &name) {
            tries += 1;
            if tries >= 4 || after(&e) != After::Wait(None) {
                return Err(e);
            }
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
        Ok(false)
    }

    /// The bytes of `file`, as `part`; the asset they became.
    fn upload(
        &self,
        file: &Path,
        part: &str,
        name: &str,
        size: u64,
        job: Option<&Job>,
    ) -> anyhow::Result<Asset> {
        if let Some(j) = job
            && home_for(&self.state(), &self.outbox(), j).is_none()
        {
            let shelf = self.lock().shelf(&j.path, &j.name);
            self.make_home(shelf)?;
        }
        let home = {
            let s = self.lock();
            match job {
                None => s.release,
                Some(j) => home_for(&s, &self.files(), j).ok_or(Full)?,
            }
        };
        if let Some(j) = job.filter(|j| j.release != home) {
            self.files_with(|b| {
                if let Some(x) = b.jobs.iter_mut().find(|x| x.id == j.id) {
                    x.release = home;
                }
            });
        }
        self.carry(home, file, part, name, size, job)
    }

    /// `file` to the release `home`, as `part`.
    fn carry(
        &self,
        home: u64,
        file: &Path,
        part: &str,
        name: &str,
        size: u64,
        job: Option<&Job>,
    ) -> anyhow::Result<Asset> {
        let key = self.lock().key.clone();
        let url = format!(
            "{}/repos/{REPO}/releases/{home}/assets?name={part}",
            hosts().1
        );
        let label = name.to_uppercase();
        let mut told = std::time::Instant::now();
        let (r, hash) = net::upload(&url, &key, file, &mut |sent| {
            let id = self.dropped.load(Ordering::Relaxed);
            if job.is_some_and(|j| j.id == id) {
                return false;
            }
            // (a few times a second: each one draws the page again)
            let time = told.elapsed().as_secs_f64();
            if time < 0.3 && sent < size {
                return true;
            }
            if job.is_some() {
                let mut b = self.files();
                b.sent = sent;
                b.measure();
                drop(b);
                self.generation.fetch_add(1, Ordering::Relaxed);
            } else {
                self.say(format!("ENVIANDO {label} · {}%", sent * 100 / size));
            }
            told = std::time::Instant::now();
            true
        })
        .map_err(|e| {
            let id = self.dropped.load(Ordering::Relaxed);
            if job.is_some_and(|j| j.id == id) {
                return Dropped.into();
            }
            unreached(e)
        })?;
        if r.status != 201 {
            return Err(refusal(&r).into());
        }
        let new: Asset = serde_json::from_str(&r.text)?;
        let whole = new.size == size
            && new.state != "starter"
            && (new.digest.as_deref()).is_none_or(|d| plain_hash(d) == hash);
        let new = Asset {
            release: home,
            ..new
        };
        self.with(|s| {
            let own = s.showcase().is_some_and(|h| h.id == home);
            let list = if own { &mut s.shown } else { &mut s.assets };
            list.push(new.clone());
        });
        anyhow::ensure!(whole, "O ENVIO CHEGOU INCOMPLETO. TENTE DE NOVO.");
        Ok(new)
    }

    /// One more release for files.
    fn new_home(&self) -> anyhow::Result<String> {
        self.say("CRIANDO O RELEASE...");
        self.pull()?;
        let line = format!(
            "{} FOI CRIADO",
            self.make_home(Shelf::Fighters)?.to_uppercase()
        );
        self.files_with(|b| b.stuck = None);
        Ok(line)
    }

    /// The next of its kind (`conteudo-<n>`), and what waits sorted again. Its name.
    fn make_home(&self, shelf: Shelf) -> anyhow::Result<String> {
        let tag = self.lock().next_of(shelf);
        let body = serde_json::json!({
            "tag_name": tag,
            "name": format!("Conteúdo do Wugen: {tag}"),
            "body": "Mais arquivos para o jogo, enviados pelo Modo Adm.",
            "prerelease": true,
        });
        let id = self.make_release(&body)?;
        self.with(|s| {
            let at = s.homes.iter().take_while(|h| h.ours).count();
            let home = Home {
                id,
                tag: tag.clone(),
                used: 0,
                ours: true,
            };
            s.homes.insert(at, home);
        });
        let s = self.state();
        self.files_with(|b| settle(&s, b));
        crate::owner::note(&self.lib, format!("{} FOI CRIADO", tag.to_uppercase()));
        Ok(tag)
    }

    fn make_release(&self, body: &serde_json::Value) -> anyhow::Result<u64> {
        #[derive(Deserialize)]
        struct New {
            id: u64,
        }
        let text = self.call("POST", "releases", Some(&body.to_string()))?;
        Ok(serde_json::from_str::<New>(&text)?.id)
    }

    /// Put fighters in universes (`(id, universe)`) and save the list.
    fn group(&self, all: &[(&str, &str)]) -> anyhow::Result<()> {
        let (mut groups, notes, extra) = {
            let s = self.lock();
            // more than one list (another release): they become one
            let lists = s.assets.iter().filter(|a| is_list(&a.name));
            (
                s.groups.clone(),
                s.notes.clone(),
                lists.cloned().collect::<Vec<_>>(),
            )
        };
        for (id, universe) in all {
            assign(&mut groups, &[id], id, universe);
        }
        let dir = self.lib.cache_dir();
        std::fs::create_dir_all(&dir)?;
        let file = dir.join("admin-universos.txt");
        std::fs::write(&file, write_groups(&groups, &notes))?;
        let done = self.send(&file, LISTS[0]);
        let _ = std::fs::remove_file(&file);
        done?;
        for a in extra
            .iter()
            .filter(|a| !a.name.eq_ignore_ascii_case(LISTS[0]))
        {
            self.delete(a)?;
        }
        Ok(())
    }

    /// Hold files back, by their names without the ending, or let them go.
    fn hold(&self, names: &[&str], on: bool) -> anyhow::Result<()> {
        let mut all = self.lock().holds.clone();
        for n in names.iter().map(|n| plain(n)) {
            all.retain(|h| *h != n);
            if on {
                all.push(n);
            }
        }
        all.sort();
        let dir = self.lib.cache_dir();
        std::fs::create_dir_all(&dir)?;
        let file = dir.join("admin-segurados.txt");
        std::fs::write(&file, format!("{HOLDS_NOTE}\n{}\n", all.join("\n")))?;
        let done = self.send(&file, HOLDS);
        let _ = std::fs::remove_file(&file);
        done
    }

    /// What was launched and is still held back is let go, for the games that
    /// know of no launches; `true`: there was something.
    fn let_go(&self, p: &crate::panel::Panel) -> anyhow::Result<bool> {
        let now = rugen_fair::trust::now();
        let names: Vec<String> = {
            let s = self.lock();
            let due = |e: &&Entry| e.held && crate::schedule::launched(&p.launch, &e.id, now);
            let all = s.entries.iter().filter(due);
            all.map(|e| stem(&e.asset.name).to_string()).collect()
        };
        if names.is_empty() {
            return Ok(false);
        }
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        self.hold(&names, false)?;
        self.publish()?;
        Ok(true)
    }

    /// A fighter's folder as one content file.
    fn pack(&self, dir: &Path, name: &str) -> anyhow::Result<PathBuf> {
        self.say(format!("CONVERTENDO {}...", name.to_uppercase()));
        let out = self.lib.cache_dir().join("admin");
        std::fs::create_dir_all(&out)?;
        let out = out.join(name);
        let _ = std::fs::remove_file(&out);
        rugen_content::convert::convert_path(
            dir,
            &out,
            if name.ends_with(".rgs") {
                rugen_formats::rgc::Kind::Stage
            } else {
                rugen_formats::rgc::Kind::Char
            },
            &self.lib.data_dir(),
        )
        .map_err(|e| anyhow::anyhow!("NÃO DEU PARA CONVERTER: {e}"))?;
        Ok(out)
    }
}

/// Is this a file of the bin?
fn gone(name: &str) -> bool {
    let name = name.to_lowercase();
    name.ends_with(GONE) || name.ends_with(OLD)
}

/// What a file of the bin was called. (`Kaito.zip.2.lixo`: the second one)
pub fn was(name: &str) -> String {
    let end = if gone(name) { name.rfind('.') } else { None };
    let s = end.map_or(name, |at| &name[..at]);
    match s.rsplit_once('.') {
        Some((s, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => s.to_string(),
        _ => s.to_string(),
    }
}

/// A free name for a form of the fighter whose file is `name`: `Kaito.zip`,
/// `Kaito-2.zip`. The converter gives it the id `Kaito-2`, which shares the
/// card of `Kaito` ([`crate::variants`]).
pub fn beside(name: &str, taken: &[String]) -> String {
    let (base, end) = name.rsplit_once('.').unwrap_or((name, ""));
    let base = match base.rsplit_once('-') {
        Some((b, n)) if !b.is_empty() && !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()) => {
            b
        }
        _ => base,
    };
    // (`Kaito-2.rar` and `Kaito-2.zip` would be one fighter's id twice)
    let taken: Vec<String> = taken
        .iter()
        .flat_map(|t| [plain(t), plain(stem(t))])
        .collect();
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|b| !taken.contains(&plain(b)))
        .map(|b| format!("{b}.{end}"))
        .unwrap_or_default()
}

fn bin_name(name: &str, taken: &[String]) -> String {
    (1..)
        .map(|n| match n {
            1 => format!("{name}{GONE}"),
            _ => format!("{name}.{n}{GONE}"),
        })
        .find(|n| !taken.contains(&n.to_lowercase()))
        .unwrap_or_default()
}

/// The names in [`HOLDS`].
fn read_holds(text: &str) -> Vec<String> {
    let lines = text.lines().map(str::trim);
    let lines = lines.filter(|l| !l.is_empty() && !l.starts_with('#'));
    lines.map(plain).collect()
}

fn is_list(name: &str) -> bool {
    LISTS.contains(&name.to_lowercase().as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(id: u64, name: &str) -> Asset {
        Asset {
            id,
            name: name.into(),
            size: 5,
            state: "uploaded".into(),
            digest: None,
            release: 1,
        }
    }

    #[test]
    fn universes_are_read_changed_and_written() {
        let text = "\u{feff}# minha nota\nSmash  League: Kaito, Ryo\nsem nada\nNARUTO: Zed;X\n";
        let (mut g, notes) = read_groups(text);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].name, "SMASH LEAGUE");
        // known by its file's name so far, by its id from now on
        assign(&mut g, &["Zed_v2", "Zed"], "Zed_v2", "SMASH LEAGUE");
        assign(&mut g, &["x"], "x", &group_name("meu: anime, novo"));
        assert_eq!(
            write_groups(&g, &notes),
            "# minha nota\nSMASH LEAGUE: Kaito, Ryo, Zed_v2\nMEU ANIME NOVO: x\n"
        );
        assert_eq!(read_groups(&write_groups(&g, &notes)), (g, notes));
    }

    #[test]
    fn files_wait_fail_or_are_fighters() {
        let assets = [
            asset(1, "Kaito.zip"),
            asset(2, "novo.zip"),
            asset(3, "ruim.zip"),
            asset(4, "universos.txt"),
            asset(5, "x.zip.part"),
            asset(6, "velho.zip.lixo"),
            asset(7, "Kaito.zip.antigo"),
            asset(7, "painel.json"),
        ];
        let l: Listing = serde_json::from_str(
            r#"{"items":[{"kind":"char","id":"Kaito","name":"Kaito K","source":"1:5"}],
                "failed":[{"file":"ruim.zip","error":"no def","source":"3:5"}]}"#,
        )
        .unwrap();
        let e = entries(&assets, &l, &[]);
        let ids: Vec<&str> = e.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["novo", "ruim", "Kaito"]);
        assert!(e[0].error.is_none() && e[1].error.is_some() && e[2].kind.is_some());
        assert_eq!(asset_name("Meu Herói (v2).zip"), "Meu_Her_i__v2_.zip");
        assert!(!opens("") && !opens("naruto"));
    }

    #[test]
    fn the_bin_keeps_every_version() {
        let mut taken = vec!["kaito.zip".to_string()];
        for want in ["Kaito.zip.lixo", "Kaito.zip.2.lixo", "Kaito.zip.3.lixo"] {
            let n = bin_name("Kaito.zip", &taken);
            assert_eq!(n, want);
            assert_eq!(was(&n), "Kaito.zip");
            taken.push(n.to_lowercase());
        }
        assert_eq!(was("Kaito.v2.zip.lixo"), "Kaito.v2.zip");
        assert_eq!(was("Kaito.zip.antigo"), "Kaito.zip");
        assert_eq!(was("Kaito.zip"), "Kaito.zip");
    }

    #[test]
    fn a_form_gets_a_name_of_its_own() {
        let names = |v: &[&str]| v.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let taken = names(&["Kaito.zip", "Kaito"]);
        assert_eq!(beside("Kaito.zip", &taken), "Kaito-2.zip");
        // whatever the file is, the id is taken once
        let taken = names(&["Kaito.zip", "kaito-2.rar", "Kaito-3"]);
        assert_eq!(beside("Kaito.zip", &taken), "Kaito-4.zip");
        assert_eq!(beside("Kaito-2.7z", &taken), "Kaito-4.7z");
        assert_eq!(beside("Zero-X.zip", &[]), "Zero-X-2.zip");
    }

    #[test]
    fn the_converter_is_watched_until_it_is_done() {
        let t = std::time::Duration::from_secs;
        assert!(still(Some((5, true)), None));
        assert!(!still(Some((5, false)), None));
        // the change came after run 5: that one being over says nothing
        assert!(still(Some((5, false)), Some((5, t(20)))));
        assert!(!still(Some((6, false)), Some((5, t(20)))));
        assert!(!still(Some((5, false)), Some((5, t(400)))), "it never came");
        // a key that cannot see the runs
        assert!(still(None, Some((0, t(60)))));
        assert!(!still(None, Some((0, t(400)))));
    }

    #[test]
    fn what_was_sent_is_told_about() {
        let entry = |id, kind, error: Option<&str>| Entry {
            kind,
            id: "x".into(),
            name: format!("Nilo {id}"),
            face: None,
            asset: asset(id, "x.zip"),
            error: error.map(str::to_string),
            shared: 1,
            held: false,
        };
        let char = Some(crate::catalog::Kind::Char);
        let now = [
            entry(1, char, None),
            entry(2, None, Some("broken")),
            entry(3, None, None),
            entry(4, char, None),
        ];
        let of = |ids: &[u64]| {
            let a: Vec<Asset> = ids.iter().map(|&i| asset(i, "x.zip")).collect();
            became(&a, &now)
        };
        assert_eq!(of(&[1]), Some(("NILO 1 JÁ ESTÁ NO JOGO".into(), false)));
        assert_eq!(of(&[1, 4]).unwrap().0, "2 ITENS JÁ ESTÃO NO JOGO");
        assert!(of(&[1, 2]).unwrap().1);
        assert_eq!(of(&[3]), None);
    }

    #[test]
    fn downloads_are_told_by_name() {
        let names = [("Ryo-1.rgc", "Ryo"), ("Mia-2.rgc", "Mia")];
        let names = names.map(|(a, b)| (a.to_string(), b.to_string())).into();
        let files = [
            ("Ryo-1.rgc", 3),
            ("art-9.zip", 80),
            ("Mia-2.rgc", 7),
            ("Old.rgc", 5),
        ];
        let c = counted(files.map(|(n, c)| (n.to_string(), c)).into_iter(), &names);
        assert_eq!(c.total, 10);
        assert_eq!(c.items, [("Mia".to_string(), 7), ("Ryo".to_string(), 3)]);
    }

    fn reply(status: u16, wait: Option<u64>, text: &str) -> net::Reply {
        net::Reply {
            status,
            wait,
            text: text.into(),
        }
    }

    #[test]
    fn a_refusal_is_about_one_file_or_all_or_passes() {
        let of = |r: net::Reply| after(&anyhow::Error::from(refusal(&r)).context("X"));
        assert_eq!(of(reply(403, Some(90), "{}")), After::Wait(Some(90)));
        let said = r#"{"message":"You have exceeded a secondary rate limit"}"#;
        assert_eq!(of(reply(403, None, said)), After::Wait(Some(60)));
        assert_eq!(of(reply(403, None, "{}")), After::Stop, "the key");
        assert_eq!(of(reply(401, None, "{}")), After::Stop);
        assert_eq!(of(reply(502, None, "")), After::Wait(None));
        let big = r#"{"message":"Validation Failed","errors":[{"message":"too big"}]}"#;
        assert_eq!(of(reply(422, None, big)), After::Next);
        assert!(
            refusal(&reply(422, None, big))
                .to_string()
                .ends_with("too big")
        );
        assert_eq!(after(&Full.into()), After::Stop);
        assert_eq!(after(&anyhow::anyhow!("O ARQUIVO ESTÁ VAZIO")), After::Next);
    }

    #[test]
    fn files_go_where_there_is_room() {
        let home = |id, tag: &str, ours| Home {
            id,
            tag: tag.into(),
            used: 0,
            ours,
        };
        let mut s = State {
            homes: vec![
                home(1, SOURCE, true),
                home(2, "conteudo-2", true),
                home(3, MADE, false),
            ],
            ..Default::default()
        };
        // two places left on the first one, the panel's aside
        s.assets = (0..988)
            .map(|i| Asset {
                release: 1,
                ..asset(i, &format!("a{i}.mp3"))
            })
            .collect();
        s.assets.push(Asset {
            release: 2,
            ..asset(5000, "Kaito.zip")
        });
        let files = |names: &[&str]| -> Vec<Parcel> {
            let one = |n: &&str| Parcel {
                path: n.into(),
                name: n.to_string(),
                label: n.to_string(),
                size: 1,
                universe: None,
                over: None,
                hold: false,
            };
            names.iter().map(one).collect()
        };
        let mut b = Outbox::default();
        let four = files(&["x.mp3", "kaito.zip", "y.mp3", "z.mp3"]);
        // (what is replaced stays where it was)
        let to = places(&s, &b, &four);
        assert_eq!(to, [Some(1), Some(2), Some(1), Some(2)]);
        b.to = Some(1);
        let to = places(&s, &b, &files(&["x.mp3", "y.mp3", "z.mp3"]));
        assert_eq!(to, [Some(1), Some(1), Some(2)], "then the next one");
        assert_eq!(s.homes().iter().filter(|h| h.made()).count(), 1);
        // all full: one more is made when the turn comes
        s.assets.extend((0..999).map(|i| Asset {
            release: 2,
            ..asset(6000 + i, &format!("b{i}.mp3"))
        }));
        let to = places(&s, &Outbox::default(), &files(&["x.mp3", "y.mp3", "z.mp3"]));
        assert_eq!(to, [Some(1), Some(1), None]);
        assert!(is_more("conteudo-12", SOURCE) && !is_more("conteudo-stages", SOURCE));
        assert_eq!(s.next_home(), "conteudo-3");
        assert_eq!(s.tag(3), "CATALOGO");
    }

    #[test]
    fn each_kind_goes_to_its_own_release() {
        let homes = [
            (1, SOURCE),
            (2, "conteudo-mapas-2d"),
            (3, "conteudo-mapas-3d"),
            (4, "conteudo-musicas"),
            (5, "conteudo-stages"),
        ];
        let home = |(id, tag): &(u64, &str)| Home {
            id: *id,
            tag: tag.to_string(),
            used: 0,
            ours: true,
        };
        let on = |id, release, name: &str, bytes: &str| Asset {
            release,
            digest: Some(bytes.into()),
            ..asset(id, name)
        };
        let mut s = State {
            homes: homes.iter().map(home).collect(),
            assets: vec![
                on(1, 1, "Link.zip", "fighter"),
                on(2, 5, "Link.zip", "stage"),
                on(3, 2, "link.zip", "stage"),
                on(4, 1, "a.mp3", "song"),
                on(5, 4, "a.mp3", "song"),
            ],
            ..Default::default()
        };
        assert!(s.sorts());
        assert_eq!(Shelf::of("conteudo-mapas-2d-2"), Some(Shelf::Flat));
        assert_eq!(Shelf::of("conteudo-2"), Some(Shelf::Fighters));
        assert_eq!(Shelf::of("conteudo-stages"), None);
        assert_eq!(s.next_of(Shelf::Songs), "conteudo-musicas-2");
        // the copies left behind are not shown twice, the namesake is kept
        let left: Vec<u64> = once(&s.assets, &s.homes).iter().map(|a| a.id).collect();
        assert_eq!(left, [1, 3, 5]);
        assert!(s.near(&s.assets[1], Shelf::Flat) && !s.near(&s.assets[0], Shelf::Flat));

        let dir = std::env::temp_dir().join(format!("wugen-shelf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (id, scenery) in [("flat", "spr=a.sff"), ("deep", "model = a.glb")] {
            std::fs::create_dir_all(dir.join(id)).unwrap();
            let def = format!("[StageInfo]\n[BGdef]\n{scenery}\n");
            std::fs::write(dir.join(id).join("x.def"), def).unwrap();
        }
        let of = [
            ("flat", "flat.rgs"),
            ("deep", "deep.rgs"),
            ("ryu", "ryu.rgc"),
            ("b.ogg", "b.ogg"),
            ("c.rar", "c.rar"),
        ];
        let files = of.map(|(path, name)| Parcel {
            path: dir.join(path),
            name: name.into(),
            label: name.into(),
            size: 1,
            universe: None,
            over: None,
            hold: false,
        });
        let to = places(&s, &Outbox::default(), &files);
        assert_eq!(to, [Some(2), Some(3), Some(1), Some(4), Some(1)]);
        // before they were sorted: all to the main one
        s.homes.truncate(1);
        let to = places(&s, &Outbox::default(), &files);
        assert_eq!(to, [Some(1); 5]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
