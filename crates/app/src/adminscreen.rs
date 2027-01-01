//! The owner's page (`ui/admin.toml`), opened by certain words in the
//! CATALOGUE's search: what the project offers, with buttons to send, replace
//! and delete files ([`crate::admin`]), and what the owner says about the
//! fighters: a draft until it is published ([`crate::owner`],
//! [`crate::panel`]). It is always the Strike theme's page, whatever theme is
//! on. Only its owner reads it, so its words are not in `motif/lang/`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};

use rugen_content::Library;
use serde_json::{Value, json};

use crate::admin::{self, Asset, Cmd, Entry, Parcel, State, drop_copy};
use crate::catalog::{Kind, size};
use crate::control::{self, Lock};
use crate::events::{self, Event, When};
use crate::outbox::{self, Job, LIMIT, Outbox, Step};
use crate::owner::{self, Draft};
use crate::panel::{Fighter, Panel, id_key};
use crate::publiclist;
use crate::shelves;
use crate::showcase::{self, Media, TAGS};
use crate::tune;
use crate::universe::Universes;
use crate::variants::Variants;

mod hub;
mod paints;
mod worlds;

pub use hub::Go;

/// The pages, by their place here; the rail sorts them into areas
/// ([`hub::AREAS`]), but for PUBLICAR, which the bar at the bottom opens.
const TABS: [(&str, Option<Kind>); 17] = [
    ("LUTADORES", Some(Kind::Char)),
    ("CENÁRIOS", Some(Kind::Stage)),
    ("MÚSICAS", Some(Kind::Music)),
    // what the converter refused or has not seen yet
    ("PENDENTES", None),
    ("ENVIAR", None),
    ("TELA INICIAL", None),
    ("MODOS E ONLINE", None),
    ("SAÚDE", None),
    ("LIXEIRA", None),
    ("PUBLICAR", None),
    ("REGISTRO", None),
    ("SEGURANÇA", None),
    ("INÍCIO", None),
    ("LANÇAMENTOS", None),
    ("BALANCEAR", None),
    ("NÚMEROS", None),
    ("UNIVERSOS", None),
];
const CHARS: usize = 0;
const STAGES: usize = 1;
const SONGS: usize = 2;
const WAITING: usize = 3;
const SEND: usize = 4;
const EVENTS: usize = 5;
const CONTROL: usize = 6;
const HEALTH: usize = 7;
const BIN: usize = 8;
const PUBLISH: usize = 9;
const PAST: usize = 10;
const SAFETY: usize = 11;
const HOME: usize = 12;
const LAUNCH: usize = 13;
const BALANCE: usize = 14;
const NUMBERS: usize = 15;
const WORLDS: usize = 16;

/// What was published was signed by a device that is off the list.
const AGAIN: &str =
    "O APARELHO QUE PUBLICOU SAIU DA LISTA. PUBLIQUE DE NOVO PARA OS JOGADORES RECEBEREM.";
/// Letters of an event's title and text, and of a fighter's name.
const LONG: [usize; 3] = [40, 240, 60];
/// And of a tag in the owner's words.
const LABEL: usize = 22;

/// What the chip that narrows the fighters by a mark goes through.
const MARKS: [&str; 8] = [
    "TODOS",
    "ESCONDIDOS",
    "EM MANUTENÇÃO",
    "CHEFES",
    "NOVIDADES",
    "DESTAQUES",
    "BALANCEADOS",
    "MUDADOS",
];
/// What the chip of the files being sent goes through.
const STEPS: [&str; 4] = ["TODOS", "FALTAM", "ENVIADOS", "FALHAS"];
/// Lines drawn at once: the search and the chip narrow the rest.
const SHOWN: usize = 150;
const FILES: [&str; 9] = [
    "zip", "rar", "7z", "rgc", "rgs", "mp3", "ogg", "wav", "flac",
];

/// Something of this device to send.
#[derive(Clone, Debug, PartialEq)]
struct Local {
    path: PathBuf,
    /// The name it goes up with, and the one on show.
    name: String,
    label: String,
    size: u64,
    /// Opens instead of being sent.
    folder: bool,
    /// Its universe is asked: it is, or may be, a fighter.
    fighter: bool,
}

impl Local {
    /// Its name with no `.zip`.
    fn stem(&self) -> &str {
        self.name.rsplit_once('.').map_or(&self.name, |x| x.0)
    }
}

/// It is a fighter, or may be one: the converter did not look yet.
fn fights(e: &Entry) -> bool {
    let end = ext(Path::new(&e.asset.name));
    let may = ["zip", "rar", "7z", "rgc"].contains(&end.as_str());
    e.kind.map_or(may, |k| k == Kind::Char)
}

/// What has the name `a` had before it went to the bin.
fn in_place<'a>(s: &'a State, a: &Asset) -> Option<&'a Entry> {
    let name = admin::was(&a.name);
    let mut all = s.entries.iter();
    all.find(|e| e.asset.name.eq_ignore_ascii_case(&name))
}

#[derive(Clone, Debug)]
enum For {
    /// The fighters marked, by id.
    Fighters(Vec<String>),
    Files(Vec<Local>),
    /// Show only the fighters of one.
    Filter,
    /// The order they come in: each tap gives the next number.
    Order,
    /// The fighters of the event being written.
    Cast,
}

/// The picture of a fighter: chosen, moved into the frame, kept in the draft.
#[derive(Debug)]
struct Framing {
    id: String,
    /// It is the banner of this event, not a fighter's.
    banner: Option<String>,
    name: String,
    /// What was chosen, and the file the page draws it from.
    chosen: Option<(crate::uiscreen::MemImage, PathBuf)>,
    frame: crate::cardart::Frame,
    /// Being read, away from the screen.
    opening: Option<Receiver<anyhow::Result<(crate::uiscreen::MemImage, PathBuf)>>>,
}

/// The stretch of a video that becomes a clip of the showcase.
#[derive(Debug)]
struct Trim {
    event: String,
    file: PathBuf,
    info: rugen_video::Info,
    from: u32,
    len: u32,
}

/// How long a clip may be, in seconds.
const LENGTHS: [u32; 3] = [15, 30, 60];

impl Trim {
    /// From its first second to its last.
    fn all(&self) -> bool {
        self.from == 0 && f64::from(self.len) >= self.info.seconds
    }
}

/// A clip or a link's banner on its way, away from the screen.
struct Making {
    event: String,
    done: Receiver<anyhow::Result<Media>>,
    /// The id of the YouTube video the banner is of.
    youtube: Option<String>,
    /// 0..100.
    told: Arc<AtomicU32>,
    seen: u32,
    stop: Arc<AtomicBool>,
}

impl Drop for Making {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// What has a name that is in use: it takes the place of the other, or both
/// stay ([`Page::clash`]).
#[derive(Clone, Debug)]
enum Clash {
    Files(Vec<Local>),
    /// What is marked in the bin.
    Gone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Name,
    Author,
    /// Of a stage or a song: its name (`true`) or its author.
    Thing(Kind, bool),
    /// Of the event in `ids`.
    Title,
    Text,
    /// What the players read while the online is closed.
    Message,
    /// Of a server every player sees: its code, then its name (`ids`: the key).
    Server,
    ServerName,
    /// Of the showcase: a YouTube address, a tag.
    Link,
    Label,
    /// A universe to make; what confirms that the one in `ids` goes (`true`:
    /// with its fighters).
    World,
    Raze(bool),
}

/// A text being written.
#[derive(Clone, Debug, PartialEq)]
struct Edit {
    field: Field,
    ids: Vec<String>,
    text: String,
}

/// The digits being typed.
#[derive(Clone, Debug, PartialEq)]
enum Ask {
    /// To get in.
    Enter,
    New,
    /// The new one once more.
    Again(String),
}

pub struct Page {
    lib: Library,
    tab: usize,
    query: String,
    /// The list of the fighters kept apart is open ("jump force" was searched
    /// for): only to look at.
    apart: bool,
    /// How far the catalogue was when that list was drawn.
    apart_seen: u64,
    /// What is marked, in the order it was.
    picked: Vec<String>,
    /// A tap marks one more instead of only that one.
    many: bool,
    /// Of [`MARKS`].
    mark: usize,
    draft: Draft,
    editing: Option<Edit>,
    /// The fighters being made stronger or weaker, by id.
    tuning: Vec<String>,
    /// The fighters of this device that do not run, and why (SAÚDE).
    sick: Vec<(String, String)>,
    /// The event being written, by its id.
    event: Option<String>,
    /// Of the event being written, a banner or a clip: its tags are on show,
    /// a video is being chosen, cut, made.
    tagging: bool,
    filming: bool,
    trim: Option<Trim>,
    making: Option<Making>,
    /// The PIN's keypad is up; the digits so far; what it says.
    pin: Option<Ask>,
    digits: String,
    pin_line: String,
    /// SEGURANÇA shows how to use another device.
    steps: bool,
    /// The draft is on its way out: it does not change meanwhile.
    leaving: bool,
    /// Said by the page itself, until the next tap.
    said: String,
    /// The drawing of the only one marked, when the fighter is on this device.
    art: Option<String>,
    /// Cards in a row, as wide as the screen lets it; and on a shelf, beside
    /// its universe.
    cols: usize,
    rail: usize,
    /// The fighter tapped last: the forms on its card are at hand.
    looked: Option<String>,
    /// The form each card shows, by the first of its forms (ids).
    form: HashMap<String, String>,
    /// The files ticked, by their place in `files`.
    ticked: BTreeSet<usize>,
    /// Only the fighters of this universe.
    only: Option<String>,
    /// What was tapped once and asks for another tap: the action.
    sure: Option<&'static str>,
    /// The universes are on show, for this.
    choosing: Option<For>,
    /// A fighter's picture is being chosen.
    framing: Option<Framing>,
    /// The next file sent takes this one's place.
    over: Option<Asset>,
    /// The next files wait for their launch.
    hold: bool,
    /// What was marked before its universe was asked.
    kept: Vec<String>,
    /// The part of the sheet on show.
    sheet: Option<usize>,
    /// The days of a mark are on show: whose, and which.
    dating: Option<(Vec<String>, String)>,
    /// The launch on show, by its file.
    launching: Option<String>,
    /// The launch the event being written belongs to: back to it after.
    came_from: Option<String>,
    checking: Option<hub::Check>,
    /// The moves of a fighter and what each leaves on the ground.
    painting: Option<paints::Painting>,
    /// The fighter a practice fight waits for.
    trying: Option<String>,
    /// Only these fighters, and what they have in common.
    sieve: Option<(String, HashSet<String>)>,
    /// The universe that is to go: its fighters stay or go too. And what was
    /// typed did not confirm it.
    razing: Option<String>,
    missed: bool,
    /// Out of the page: the game takes it from here.
    pub go: Option<Go>,
    /// The page asks what to do with these.
    clash: Option<Clash>,
    /// What was answered: both stay.
    both: bool,
    /// The folder on show; `None`: loose files, or nothing chosen yet.
    folder: Option<PathBuf>,
    /// The one it was entered from: going back stops there.
    top: Option<PathBuf>,
    files: Vec<Local>,
    /// The folder being read, away from the screen.
    reading: Option<Receiver<Vec<Local>>>,
    /// Choosing more files while others are on the list.
    adding: bool,
    /// The releases are on show: where files go.
    homes: bool,
    /// Of [`STEPS`].
    step: usize,
    /// How the game ended the last times, as Android tells it (SAÚDE).
    ends: Vec<(String, String)>,
    /// The device's file manager is open.
    away: bool,
    /// What was chosen holds nothing to send.
    empty: bool,
    seen: u64,
    /// The key being typed in.
    typed: String,
    /// The search field empties with the next draw.
    pub clear: bool,
    /// The cursor goes back to the tabs with the next draw.
    pub home: bool,
    /// A field to fill and write in, with the next draw.
    pub fill: Option<(&'static str, String)>,
}

fn ext(p: &Path) -> String {
    p.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// What a folder is, by its defs: a fighter (`rgc`), a stage (`rgs`) or
/// neither: it opens.
fn folder_kind(dir: &Path) -> Option<&'static str> {
    use std::io::Read;
    let mut stages = 0;
    let defs = std::fs::read_dir(dir).into_iter().flatten().flatten();
    for e in defs.filter(|e| ext(&e.path()) == "def").take(40) {
        let mut text = Vec::new();
        let Ok(f) = std::fs::File::open(e.path()) else {
            continue;
        };
        let _ = f.take(256 << 10).read_to_end(&mut text);
        let text = String::from_utf8_lossy(&text).to_lowercase();
        if text.contains("[bgdef]") && text.contains("[stageinfo]") {
            stages += 1;
        } else if text.contains("[files]") && text.contains("cmd") {
            return Some("rgc");
        }
    }
    (stages == 1).then_some("rgs")
}

/// Those of `paths` that can be sent or opened: folders, then the newest.
fn look(paths: impl IntoIterator<Item = PathBuf>) -> Vec<Local> {
    let mut out: Vec<(std::time::SystemTime, Local)> = Vec::new();
    for path in paths {
        let Some(label) = path.file_name().map(|n| n.to_string_lossy().to_string()) else {
            continue;
        };
        let Ok(m) = std::fs::metadata(&path) else {
            continue;
        };
        if label.starts_with('.') || !m.is_dir() && !FILES.contains(&ext(&path).as_str()) {
            continue;
        }
        let label = storage_name(&path).map_or(label, str::to_string);
        let kind = if m.is_dir() { folder_kind(&path) } else { None };
        let name = kind.map_or(label.clone(), |k| format!("{label}.{k}"));
        let end = ext(Path::new(&name));
        out.push((
            m.modified().unwrap_or(std::time::UNIX_EPOCH),
            Local {
                folder: m.is_dir() && kind.is_none(),
                fighter: (!m.is_dir() || kind.is_some())
                    && ["zip", "rar", "7z", "rgc"].contains(&end.as_str()),
                size: if m.is_dir() { 0 } else { m.len() },
                name,
                label,
                path,
            },
        ));
    }
    out.sort_by(|a, b| {
        let by_name = || a.1.label.to_lowercase().cmp(&b.1.label.to_lowercase());
        b.1.folder.cmp(&a.1.folder).then_with(|| {
            if a.1.folder {
                by_name()
            } else {
                b.0.cmp(&a.0).then_with(by_name)
            }
        })
    });
    out.into_iter().map(|x| x.1).collect()
}

fn inside(dir: &Path) -> Vec<PathBuf> {
    let all = std::fs::read_dir(dir).into_iter().flatten().flatten();
    all.map(|e| e.path()).collect()
}

/// What the device's file manager handed over; empty: nothing was chosen.
static PICKED: Mutex<Option<Vec<PathBuf>>> = Mutex::new(None);

pub fn picked(paths: Vec<PathBuf>) {
    *PICKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(paths);
}

/// ... taken by the page that asked for it.
pub fn take_picked() -> Option<Vec<PathBuf>> {
    PICKED.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Open the device's file manager on files, or show its folders right here
/// ([`picked`] follows both ways). Some phones have no manager that hands a
/// folder over, so the game looks through them itself whenever it may read
/// them. A computer has none here: `WUGEN_ADMIN_FILES`, or the folder of
/// fighters, stands in.
fn open_manager(_lib: &Library, folder: bool) {
    #[cfg(target_os = "android")]
    {
        let roots = if folder {
            crate::android::storage_roots()
        } else {
            Vec::new()
        };
        if roots.is_empty() {
            crate::android::pick(folder);
        } else {
            picked(roots);
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let dir = std::env::var_os("WUGEN_ADMIN_FILES").map(PathBuf::from);
        let dir = dir.unwrap_or_else(|| _lib.chars_dir());
        picked(if folder { vec![dir] } else { inside(&dir) });
    }
}

/// Let the owner choose a picture ([`picked`] follows). A computer has no
/// gallery here: `WUGEN_ADMIN_PICTURE` stands in (`false`: nothing does).
pub fn open_pictures() -> bool {
    #[cfg(target_os = "android")]
    {
        crate::android::pick_picture();
        true
    }
    #[cfg(not(target_os = "android"))]
    {
        let file = std::env::var_os("WUGEN_ADMIN_PICTURE").map(PathBuf::from);
        let any = file.is_some();
        picked(file.into_iter().collect());
        any
    }
}

/// The same for a video (`WUGEN_ADMIN_VIDEO`).
fn open_videos() {
    #[cfg(target_os = "android")]
    crate::android::pick_video();
    #[cfg(not(target_os = "android"))]
    picked(
        std::env::var_os("WUGEN_ADMIN_VIDEO")
            .map(PathBuf::from)
            .into_iter()
            .collect(),
    );
}

/// A storage's own folder has a number for a name.
fn storage_name(path: &Path) -> Option<&'static str> {
    if path == Path::new("/storage/emulated/0") {
        return Some("MEMÓRIA DO CELULAR");
    }
    (path.parent() == Some(Path::new("/storage"))).then_some("CARTÃO DE MEMÓRIA")
}

impl Page {
    pub fn open(lib: &Library) -> Self {
        // (what it showed the players' way is over)
        crate::panel::look(None);
        let a = admin::get(lib);
        let left = hub::left();
        // (back from a look or a test: the list is still the one it was)
        if !a.state().key.is_empty() && left.is_none() {
            a.ask(Cmd::Refresh);
        }
        let back = left.is_some();
        let left = left.unwrap_or(hub::Left {
            tab: HOME,
            picked: Vec::new(),
            sheet: None,
            launching: None,
        });
        Self {
            lib: lib.clone(),
            tab: left.tab,
            hold: false,
            kept: Vec::new(),
            sheet: left.sheet,
            dating: None,
            launching: left.launching,
            came_from: None,
            checking: None,
            painting: None,
            trying: None,
            razing: None,
            missed: false,
            sieve: None,
            go: None,
            query: String::new(),
            apart: false,
            apart_seen: 0,
            picked: left.picked,
            many: false,
            mark: 0,
            draft: Draft::default(),
            editing: None,
            tuning: Vec::new(),
            sick: Vec::new(),
            event: None,
            tagging: false,
            filming: false,
            trim: None,
            making: None,
            pin: (owner::has_pin(lib) && !back).then_some(Ask::Enter),
            digits: String::new(),
            pin_line: String::new(),
            steps: false,
            leaving: false,
            said: String::new(),
            art: None,
            cols: 4,
            rail: 4,
            looked: None,
            form: HashMap::new(),
            ticked: BTreeSet::new(),
            only: None,
            sure: None,
            choosing: None,
            framing: None,
            over: None,
            clash: None,
            both: false,
            folder: None,
            top: None,
            files: Vec::new(),
            reading: None,
            adding: false,
            homes: false,
            step: 0,
            ends: Vec::new(),
            away: false,
            empty: false,
            seen: 0,
            typed: String::new(),
            clear: false,
            home: false,
            fill: None,
        }
    }

    /// How many cards a row holds; `true`: not as many as it had.
    pub fn fit(&mut self, cards: Option<usize>, rail: Option<usize>) -> bool {
        let had = (self.cols, self.rail);
        self.cols = cards.unwrap_or(self.cols).max(1);
        self.rail = rail.unwrap_or(self.rail).max(1);
        had != (self.cols, self.rail)
    }

    pub fn moved(&mut self) -> bool {
        let mut new = take_picked();
        if let Some(f) = &mut self.framing {
            if new.is_some() {
                (self.away, self.seen) = (false, 0);
            }
            if let Some(path) = new.take().and_then(|p| p.into_iter().next()) {
                let (tx, rx) = channel();
                let lib = self.lib.clone();
                f.opening = Some(rx);
                std::thread::spawn(move || {
                    let got = crate::cardart::open(&lib, &path);
                    drop_copy(&path);
                    tx.send(got)
                });
            }
            if let Some(got) = f.opening.as_ref().and_then(|o| o.try_recv().ok()) {
                f.opening = None;
                self.seen = 0;
                match got {
                    Ok(c) => {
                        f.chosen = Some(c);
                        if f.banner.is_none() {
                            f.frame = Default::default();
                        }
                    }
                    Err(e) => {
                        log::warn!("admin: picture: {e:#}");
                        self.said = "NÃO DEU PARA ABRIR ESTA IMAGEM. TENTE OUTRA.".into();
                    }
                }
            }
        }
        if self.filming && new.is_some() {
            (self.filming, self.away, self.seen) = (false, false, 0);
            if let Some(file) = new.take().and_then(|p| p.into_iter().next()) {
                self.cut(file);
            }
        }
        let made = self.made() | self.arrived();
        if let Some(paths) = new.filter(|_| self.tab == SEND) {
            self.away = false;
            match paths.as_slice() {
                [] => self.seen = 0,
                // a folder that is no fighter itself shows what it holds
                [d] if d.is_dir() && folder_kind(d).is_none() => {
                    self.top = Some(d.clone());
                    self.browse(Some(d.clone()));
                }
                _ => {
                    self.browse(None);
                    self.read(paths);
                }
            }
        }
        let read = match self.reading.as_ref().map(Receiver::try_recv) {
            Some(Ok(files)) => {
                // all of it was chosen: ready to go
                let ready = files.iter().enumerate().filter(|(_, l)| !l.folder);
                self.ticked = ready.map(|x| x.0).collect();
                if self.over.is_some() && self.ticked.len() > 1 {
                    self.ticked.clear();
                }
                self.empty = files.is_empty();
                self.files = files;
                true
            }
            Some(Err(TryRecvError::Disconnected)) => true,
            _ => false,
        };
        if read {
            self.reading = None;
        }
        let hub = admin::get(&self.lib);
        let now = hub.generation();
        let moved = std::mem::replace(&mut self.seen, now) != now;
        if moved {
            let s = hub.state();
            self.leaving &= s.busy;
            // (kept while it was not accepted: a failed try is one more tap)
            if s.loaded && !s.busy {
                self.typed.clear();
            }
            if s.loaded && !self.leaving {
                self.draft = owner::draft(&self.lib, &s.live.clone().unwrap_or_default());
            }
            // what is gone from the list is not marked any more
            let there: HashSet<String> = s.entries.iter().map(entry_key).collect();
            if self.tab < SEND && self.choosing.is_none() && !self.apart {
                self.picked.retain(|k| there.contains(k));
            }
        }
        // (its list and its portraits come in while it is on show)
        let now = crate::catalog::get().map_or(0, |c| c.generation());
        let came = std::mem::replace(&mut self.apart_seen, now) != now && self.apart;
        moved || read || made || came
    }

    /// A video was chosen: the stretch of it is next.
    fn cut(&mut self, file: PathBuf) {
        match rugen_video::probe(&file) {
            Ok(info) => {
                // (all of it, unless it is too long)
                let len = (info.seconds.ceil() as u32).clamp(1, rugen_video::LONGEST);
                self.trim = self.event.clone().map(|event| Trim {
                    event,
                    file,
                    info,
                    from: 0,
                    len,
                });
            }
            Err(e) => {
                log::warn!("admin: video: {e:#}");
                drop_copy(&file);
                self.said = "ESTE VÍDEO NÃO ABRE: PRECISA SER MP4 EM H.264. O QUE O YOUTUBE STUDIO BAIXA É ASSIM.".into();
            }
        }
    }

    /// Do `f` away from the screen; what it makes goes in the event.
    fn make(
        &mut self,
        event: String,
        youtube: Option<String>,
        f: impl FnOnce(&Library, &mut dyn FnMut(f32) -> bool) -> anyhow::Result<Media> + Send + 'static,
    ) {
        let (tx, done) = channel();
        let (told, stop) = (
            Arc::new(AtomicU32::new(0)),
            Arc::new(AtomicBool::new(false)),
        );
        self.making = Some(Making {
            event,
            done,
            youtube,
            told: told.clone(),
            seen: 0,
            stop: stop.clone(),
        });
        let lib = self.lib.clone();
        std::thread::spawn(move || {
            let got = f(&lib, &mut |at| {
                told.store((at * 100.0) as u32, Ordering::Relaxed);
                !stop.load(Ordering::Relaxed)
            });
            tx.send(got)
        });
    }

    /// Look at what is being made; `true`: there is something to tell.
    fn made(&mut self) -> bool {
        let Some(m) = &mut self.making else {
            return false;
        };
        let got = match m.done.try_recv() {
            Err(TryRecvError::Empty) => {
                let now = m.told.load(Ordering::Relaxed);
                return std::mem::replace(&mut m.seen, now) != now;
            }
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("the thread is gone")),
            Ok(got) => got,
        };
        let (event, youtube) = (m.event.clone(), m.youtube.clone());
        self.making = None;
        match got {
            Ok(media) => {
                let s = admin::get(&self.lib).state();
                self.said = "PRONTO, ESTÁ NO RASCUNHO. FALTA PUBLICAR.".into();
                self.edit(&s, |p| {
                    if let Some(e) = p.events.get_mut(&event) {
                        if let Some(id) = youtube {
                            e.show.youtube = id;
                        }
                        e.show.media = Some(media);
                    }
                });
            }
            Err(e) => {
                log::warn!("admin: showcase: {e:#}");
                self.said = if youtube.is_some() {
                    "NÃO ACHEI ESSE VÍDEO NO YOUTUBE. CONFIRA O LINK E A INTERNET."
                } else {
                    "NÃO DEU PARA PREPARAR ESTE VÍDEO. TENTE OUTRO MP4."
                }
                .into();
            }
        }
        true
    }

    /// The clip of the event on the page, to play beside it.
    pub fn preview(&self) -> Option<PathBuf> {
        let on = self.tab == EVENTS && self.choosing.is_none() && self.framing.is_none();
        let (_, e) = self.written().filter(|_| on)?;
        let clip = e.show.clip();
        e.show.media.filter(|_| clip)?.local()
    }

    fn preview_json(&self) -> Value {
        let show = self.written().map(|x| x.1.show);
        let on = self.tab == EVENTS && self.choosing.is_none() && self.framing.is_none();
        let file = show.filter(|_| on).and_then(|s| s.media);
        let file = file.and_then(|m| Some((m.local()?, m.form == showcase::Form::Clip)));
        match file {
            Some((_, true)) => json!({ "on": true, "clip": true, "banner": false, "art": "" }),
            Some((f, _)) => {
                json!({ "on": true, "clip": false, "banner": true, "art": f.display().to_string() })
            }
            None => json!({ "on": false }),
        }
    }

    /// Say something else about fighters, in the draft.
    fn edit(&mut self, s: &State, f: impl FnOnce(&mut Panel)) {
        if !s.loaded || self.leaving {
            self.said = "ESPERE TERMINAR O QUE ESTÁ EM ANDAMENTO.".into();
            return;
        }
        f(&mut self.draft.panel);
        let live = s.live.clone().unwrap_or_default();
        owner::save_draft(&self.lib, &self.draft, &live);
    }

    /// Write the name of the registered server `key`.
    fn name_server(&mut self, key: &str) {
        let all = &self.draft.panel.control.servers;
        let Some(s) = all.iter().find(|s| s.key == key) else {
            return;
        };
        let text = s.name.clone();
        self.fill = Some(("edit", text.clone()));
        self.editing = Some(Edit {
            field: Field::ServerName,
            ids: vec![key.to_string()],
            text,
        });
    }

    /// The event on the page, as the draft has it.
    fn written(&self) -> Option<(String, Event)> {
        let id = self.event.clone()?;
        let e = self.draft.panel.events.get(&id)?.clone();
        Some((id, e))
    }

    fn edit_event(&mut self, s: &State, f: impl FnOnce(&mut Event)) {
        if let Some(id) = self.event.clone() {
            self.edit(s, |p| {
                if let Some(e) = p.events.get_mut(&id) {
                    f(e);
                }
            });
        }
    }

    /// Back to the list. One that nothing was said in is not kept.
    fn leave_event(&mut self) {
        let Some((id, e)) = self.written() else {
            self.event = None;
            return;
        };
        self.event = None;
        self.tagging = false;
        if let Some(file) = self.came_from.take() {
            self.tab = LAUNCH;
            self.launching = Some(file);
        }
        let bare = e.show == Default::default();
        if e.title.is_empty() && e.text.is_empty() && e.fighters.is_empty() && bare {
            let s = admin::get(&self.lib).state();
            self.edit(&s, |p| {
                p.events.remove(&id);
            });
        }
    }

    fn turn(&mut self) {
        self.picked.clear();
        self.many = false;
        self.art = None;
        self.ticked.clear();
        self.query.clear();
        self.clear = true;
        self.apart = false;
    }

    /// Look at `paths` away from the screen: a phone takes its time over a
    /// folder of fighters.
    fn read(&mut self, paths: Vec<PathBuf>) {
        let (tx, rx) = channel();
        self.reading = Some(rx);
        std::thread::spawn(move || tx.send(look(paths)));
    }

    /// Show a folder, or the choice of what to send.
    fn browse(&mut self, to: Option<PathBuf>) {
        self.files.clear();
        self.reading = None;
        self.empty = false;
        self.away = false;
        if let Some(d) = to.clone() {
            let (tx, rx) = channel();
            self.reading = Some(rx);
            std::thread::spawn(move || tx.send(look(inside(&d))));
        } else {
            self.top = None;
        }
        self.folder = to;
        self.turn();
    }

    /// Nothing was chosen yet.
    fn asking(&self) -> bool {
        self.folder.is_none() && self.files.is_empty() && self.reading.is_none()
    }

    /// Back inside the page; `false`: there is nowhere to go but out.
    pub fn back(&mut self) -> bool {
        if self.pin.as_ref().is_some_and(|p| *p != Ask::Enter) {
            self.pin = None;
        } else if self.pin.is_some() {
            return false;
        } else if std::mem::take(&mut self.steps) || self.editing.take().is_some() {
            // (what lay over the page is gone)
        } else if self.choosing.take().is_some() {
            self.turn();
            self.picked = std::mem::take(&mut self.kept);
        } else if self.framing.is_some() {
            self.unframe();
        } else if self.clash.take().is_some() {
            // (what was marked still is)
        } else if std::mem::take(&mut self.homes) {
            // (what was ticked to send still is)
        } else if self.apart {
            self.turn();
        } else if !std::mem::take(&mut self.tuning).is_empty() || self.shallower() {
        } else if self.making.take().is_some() || std::mem::take(&mut self.tagging) {
            // (what was being made is not wanted any more)
        } else if let Some(t) = self.trim.take() {
            drop_copy(&t.file);
        } else if self.event.is_some() {
            self.leave_event();
        } else if self.tab == SEND && !self.asking() {
            let up = self.folder.as_ref().and_then(|d| d.parent());
            let up = up.filter(|_| self.folder != self.top);
            let up = up.map(Path::to_path_buf);
            self.browse(up);
        } else if std::mem::take(&mut self.adding) {
            // (to the list of what is being sent)
        } else if self.over.take().is_some() {
            self.tab = CHARS;
            self.turn();
        } else if !self.picked.is_empty() {
            self.picked.clear();
            self.many = false;
            self.art = None;
        } else if self.sieve.take().is_some() {
            // (all of them again)
        } else if self.tab != HOME {
            self.action(&format!("tab:{HOME}"));
        } else {
            return false;
        }
        true
    }

    /// The entries marked, in the order they were.
    fn marked(&self, s: &State) -> Vec<Entry> {
        let of = |k: &String| s.entries.iter().find(|e| entry_key(e) == *k).cloned();
        self.picked.iter().filter_map(of).collect()
    }

    /// The only one marked.
    fn entry(&self, s: &State) -> Option<Entry> {
        let mut all = self.marked(s);
        (all.len() == 1).then(|| all.remove(0))
    }

    /// The fighter as big as its sprites are, when it is on this device.
    fn look_at(&self, s: &State) -> Option<String> {
        let e = self.entry(s).filter(|e| e.kind == Some(Kind::Char))?;
        let k = id_key(&e.id);
        let mut here = self.lib.chars().into_iter();
        let entry = here.find(|c| id_key(&c.id) == k)?;
        let (dir, m) = crate::prepare::ready_char(&self.lib, &entry)?;
        Some(dir.join(m.portrait_big?.file).display().to_string())
    }

    fn mark(&mut self, id: &str, s: &State) {
        if self.apart {
            self.picked = vec![id.to_string()];
            return;
        }
        let was = self.picked.iter().position(|p| p == id);
        if !self.many {
            self.picked.clear();
        }
        match was {
            Some(at) if self.many => {
                self.picked.remove(at);
            }
            // (a second tap on the only one takes the mark off)
            Some(_) if self.choosing.is_none() => {}
            _ => self.picked.push(id.to_string()),
        }
        self.looked = Some(id.to_string());
        self.art = self.look_at(s);
    }

    /// The entries on the card of the one with this key.
    fn deck(&self, s: &State, key: &str) -> Vec<Entry> {
        self.cards(s, |e| entry_key(e) == key)
    }

    /// The entries that share a card with the first one `is` finds.
    fn cards(&self, s: &State, is: impl Fn(&Entry) -> bool) -> Vec<Entry> {
        let all = self.worlds(s);
        let them: Vec<&Entry> = fighters(s).collect();
        let ids: Vec<(&str, usize)> = them
            .iter()
            .map(|e| (e.id.as_str(), world_at(&all, e)))
            .collect();
        let cards = Variants::of_panel(&self.draft.panel).cards(&ids);
        let card = cards.into_iter().find(|c| c.iter().any(|&i| is(them[i])));
        let card = card.unwrap_or_default();
        card.into_iter().map(|i| them[i].clone()).collect()
    }

    /// Several being marked: a card is all its forms, or none.
    fn mark_deck(&mut self, key: &str, s: &State) {
        let shown = self.shown(s);
        let mut keys: Vec<String> = self.deck(s, key).iter().map(entry_key).collect();
        // (the forms a chip leaves out stay out)
        keys.retain(|k| shown.contains(k));
        let all = keys.iter().all(|k| self.picked.contains(k));
        self.picked.retain(|p| !keys.contains(p));
        if !all {
            self.picked.extend(keys);
        }
        self.looked = Some(key.to_string());
        self.art = self.look_at(s);
    }

    /// One form of the card looked at: the card shows it.
    fn mark_form(&mut self, key: &str, s: &State) {
        let deck = self.deck(s, key);
        let this = deck.iter().find(|e| entry_key(e) == key);
        if let (Some(first), Some(e)) = (deck.first(), this) {
            self.form.insert(first.id.clone(), e.id.clone());
        }
        if self.many {
            self.mark(key, s);
        } else {
            self.picked = vec![key.to_string()];
            self.looked = Some(key.to_string());
            self.art = self.look_at(s);
        }
    }

    fn digit(&mut self, arg: &str) {
        self.pin_line.clear();
        match arg {
            "del" => {
                self.digits.pop();
            }
            d if self.digits.len() < owner::PIN_LEN && d.len() == 1 => self.digits.push_str(d),
            _ => {}
        }
        if self.digits.len() < owner::PIN_LEN {
            return;
        }
        let typed = std::mem::take(&mut self.digits);
        match self.pin.clone() {
            Some(Ask::Enter) => match owner::try_pin(&self.lib, &typed) {
                owner::Try::Open => {
                    self.pin = None;
                    self.home = true;
                }
                owner::Try::Wrong(n) => {
                    self.pin_line = format!("PIN ERRADO. RESTAM {n} TENTATIVAS.");
                }
                owner::Try::Wait(s) => {
                    self.pin_line = format!("MUITAS TENTATIVAS. ESPERE {s} SEGUNDOS.");
                }
            },
            Some(Ask::New) => self.pin = Some(Ask::Again(typed)),
            Some(Ask::Again(first)) if first == typed => {
                owner::set_pin(&self.lib, &typed);
                self.pin = None;
                self.said = "PIN CRIADO. ELE É PEDIDO SEMPRE QUE O MODO ADM ABRIR.".into();
            }
            Some(Ask::Again(_)) => {
                self.pin = Some(Ask::New);
                self.pin_line = "NÃO FICOU IGUAL. DIGITE O PIN NOVO DE NOVO.".into();
            }
            None => {}
        }
    }

    /// Turn a mark on for all of them, or off when all have it.
    fn flag(&mut self, s: &State, ids: &[String], of: fn(&mut Fighter) -> &mut bool) {
        let has = |p: &Panel, id: &String| p.fighter(id).is_some_and(|f| *of(&mut f.clone()));
        let on = !ids.iter().all(|id| has(&self.draft.panel, id));
        self.edit(s, |p| {
            for id in ids {
                p.change(id, |f| *of(f) = on);
            }
        });
    }

    /// The forms on this fighter's card, itself among them.
    fn card_of(&self, s: &State, id: &str) -> Vec<String> {
        let k = id_key(id);
        let card = self.cards(s, |e| id_key(&e.id) == k);
        card.into_iter().map(|e| e.id).collect()
    }

    /// The universes as they will be once the draft is published.
    fn worlds(&self, s: &State) -> Universes {
        let mut all = Universes::known(s.groups.clone());
        all.settle(&self.draft.panel);
        all
    }

    /// A copy comes back as a draft: nothing changes for anybody yet.
    fn restore(&mut self, s: &State, at: usize) {
        let Some((_, c)) = owner::copies(&self.lib).into_iter().nth(at) else {
            return;
        };
        let mut panel = c.panel.clone();
        // a fighter whose universe the lists say otherwise now
        let mut then = Universes::known(admin::read_groups(&c.universes).0);
        then.settle(&panel);
        let mut now = Universes::known(s.groups.clone());
        now.settle(&panel);
        for e in fighters(s) {
            let want = world(&then, e);
            if want != OTHERS && want != world(&now, e) {
                panel.change(&e.id, |f| f.world = Some(want));
            }
        }
        let gone = c
            .files
            .iter()
            .filter(|f| !s.assets.iter().any(|a| a.name.eq_ignore_ascii_case(&f.0)));
        let gone = gone.count();
        self.edit(s, |p| *p = panel);
        self.tab = PUBLISH;
        self.turn();
        self.said = match gone {
            0 => "A CÓPIA VIROU RASCUNHO. CONFIRA E PUBLIQUE.".into(),
            n => format!(
                "A CÓPIA VIROU RASCUNHO. {n} ARQUIVOS DELA NÃO ESTÃO MAIS AQUI: VEJA A LIXEIRA."
            ),
        };
    }

    fn chosen(&self) -> Vec<Local> {
        let all = self.ticked.iter().filter_map(|i| self.files.get(*i));
        all.cloned().collect()
    }

    /// The one in the game that `l` is, by the name of either.
    fn old<'a>(&self, s: &'a State, l: &Local) -> Option<&'a Entry> {
        if let Some(o) = &self.over {
            return s.entries.iter().find(|e| e.asset.id == o.id);
        }
        if l.folder {
            return None;
        }
        let name = admin::asset_name(&l.name);
        let same = |e: &&Entry| e.asset.name.eq_ignore_ascii_case(&name);
        let k = id_key(l.stem());
        // (what came with others is not replaced alone)
        let known = |e: &&Entry| {
            let alike = l.fighter && matches!(e.kind, Some(Kind::Char) | None);
            alike && e.shared == 1 && !k.is_empty() && id_key(&e.id) == k
        };
        let all = &s.entries;
        all.iter().find(same).or_else(|| all.iter().find(known))
    }

    /// `files` as they would go, `to` the universe asked for the new ones.
    fn parcels(&self, s: &State, files: &[Local], to: Option<&str>) -> Vec<Parcel> {
        let mut names = s.names();
        let jobs = admin::get(&self.lib).outbox().jobs;
        names.extend(jobs.into_iter().filter(Job::left).map(|j| j.name));
        let all = self.worlds(s);
        let mut one = |l: &Local| {
            let old = self.old(s, l);
            let mut name = l.name.clone();
            let mut universe = to.filter(|_| l.fighter).map(str::to_string);
            if let Some(e) = old {
                // the old name: it stays the same fighter, or is a form of it
                let was = e.asset.name.rsplit_once('.');
                let was = was.map_or(e.asset.name.as_str(), |x| x.0);
                name = format!("{was}.{}", ext(Path::new(&name)));
                universe = None;
                if self.both {
                    name = admin::beside(&name, &names);
                    if fights(e) {
                        universe = Some(world(&all, e)).filter(|w| w != OTHERS);
                    }
                }
            }
            names.push(name.clone());
            Parcel {
                path: l.path.clone(),
                name,
                label: l.label.clone(),
                size: l.size,
                universe,
                over: old.filter(|_| !self.both).map(|e| e.asset.clone()),
                hold: self.hold && old.is_none_or(|_| self.both),
            }
        };
        files.iter().map(&mut one).collect()
    }

    /// To the list of what is being sent, which comes up.
    fn send(&mut self, s: &State, files: &[Local], to: Option<&str>) {
        let all = self.parcels(s, files, to);
        self.over = None;
        self.both = false;
        self.choosing = None;
        self.adding = false;
        self.step = 0;
        self.browse(None);
        if std::mem::take(&mut self.hold) {
            self.tab = LAUNCH;
            self.said =
                "ELE SÓ ENTRA NO JOGO QUANDO VOCÊ LANÇAR. O AVISO DE PRONTO APARECE AQUI.".into();
        }
        admin::get(&self.lib).post(all);
    }

    /// The names are settled: the new fighters' universe is asked.
    fn sort_out(&mut self, s: &State, files: Vec<Local>) {
        if files.iter().any(|l| l.fighter && self.old(s, l).is_none()) {
            self.choosing = Some(For::Files(files));
            self.turn();
        } else {
            self.send(s, &files, None);
        }
    }

    /// What the question is about: each new one, and the one in the game.
    fn clashes<'a>(&self, s: &'a State, c: &Clash) -> Vec<(String, u64, &'a Entry)> {
        match c {
            Clash::Files(files) => files
                .iter()
                .filter_map(|l| Some((l.label.clone(), l.size, self.old(s, l)?)))
                .collect(),
            Clash::Gone => self
                .binned(s)
                .into_iter()
                .filter_map(|a| Some((admin::was(&a.name), a.size, in_place(s, &a)?)))
                .collect(),
        }
    }

    /// Done with the picture, whatever became of it.
    fn unframe(&mut self) {
        self.framing = None;
        self.away = false;
        crate::cardart::close(&self.lib);
    }

    /// The picture a card shows: the draft's, else the fighter's own.
    fn art_of(&self, id: &str) -> Option<PathBuf> {
        let f = self.draft.panel.fighter(id)?;
        crate::cardart::card_of(f.art.as_ref()?)
    }

    fn framing_view(&self, f: &Framing) -> View {
        let own = |f: &Framing| {
            let f = self.draft.panel.fighter(&f.id);
            f.is_some_and(|f| f.art.is_some())
        };
        let mut acts = Vec::new();
        let says = if f.chosen.is_some() {
            acts.push(main("USAR ESTA", "keep"));
            acts.push(btn("OUTRA IMAGEM", "picture"));
            "MOVA OS TRÊS CONTROLES ATÉ O ROSTO FICAR BOM NOS TRÊS LUGARES. VALE PARA TODOS DEPOIS DE PUBLICAR."
        } else {
            acts.push(main("ESCOLHER IMAGEM", "picture"));
            if own(f) {
                acts.push(btn("USAR A ORIGINAL", "bare"));
            }
            "ESCOLHA UMA IMAGEM DO CELULAR. ELA APARECE NO CARTÃO, NA SELEÇÃO E NA TELA DE VS. A LUTA NÃO MUDA."
        };
        acts.push(btn("VOLTAR", "back"));
        let says = match (&f.banner, f.chosen.is_some()) {
            (None, _) => says,
            (_, true) => "MOVA OS TRÊS CONTROLES ATÉ O QUADRO FICAR COMO VOCÊ QUER.",
            (_, false) => "ESCOLHA UMA IMAGEM DO CELULAR. DEITADA, EM 16:9, ELA APARECE INTEIRA.",
        };
        View {
            side: idle("IMAGEM", says),
            acts,
            ..Default::default()
        }
    }

    /// The three places a picture shows in, for the page to draw.
    fn framing_json(&self, s: &State) -> Value {
        let Some(f) = &self.framing else {
            return json!({ "on": false });
        };
        let part = f.chosen.as_ref().map(|(i, _)| f.frame.part([i.0, i.1]));
        // (as wide and high as the theme's: `strikescreens/select.toml`)
        let crop = |w: f32, h: f32| {
            let Some(p) = part else {
                return String::new();
            };
            let [x, y, w, h] = crate::cardart::covered(p, w, h, 0.06);
            format!("{x:.4} {y:.4} {w:.4} {h:.4}")
        };
        let now = match &f.chosen {
            Some((_, path)) => Some(path.display().to_string()),
            None => {
                let e = fighters(s).find(|e| e.id == f.id);
                let full = self.draft.panel.fighter(&f.id).and_then(|f| {
                    Some(
                        crate::cardart::local(f.art.as_ref()?)?
                            .full
                            .display()
                            .to_string(),
                    )
                });
                full.or_else(|| self.art.clone()).or_else(|| self.face(e?))
            }
        };
        let pct = |v: f32| libm::roundf(v * 100.0) as i32;
        let dial = |name: &str, v: f32| json!({ "name": name, "v": v, "pct": pct(v) });
        let wide = match &f.chosen {
            Some((i, _)) if f.banner.is_some() => {
                let [x, y, w, h] = f.frame.part_of([i.0, i.1], showcase::SIZE);
                format!("{x:.4} {y:.4} {w:.4} {h:.4}")
            }
            _ => String::new(),
        };
        json!({
            "on": f.banner.is_none(),
            "banner": f.banner.is_some(),
            "wide": wide,
            "name": f.name.to_uppercase(),
            "initial": initial(&f.name),
            "image": now.clone().unwrap_or_default(),
            "has": now.is_some(),
            "tall": crop(146.0, 348.0),
            "card": crop(116.0, 88.0),
            "big": crop(300.0, 300.0),
            "moves": f.chosen.is_some(),
            "zoom": dial("APROXIMAR", f.frame.zoom),
            "side": dial("LADO", f.frame.at[0]),
            "high": dial("ALTURA", f.frame.at[1]),
        })
    }

    /// What is marked in the bin.
    fn binned(&self, s: &State) -> Vec<Asset> {
        let here = |a: &&Asset| self.picked.contains(&a.id.to_string());
        s.gone.iter().filter(here).cloned().collect()
    }

    fn clash_view(&self, s: &State, c: &Clash) -> View {
        let all = self.clashes(s, c);
        let fighters = all.iter().all(|x| fights(x.2));
        let from = match c {
            Clash::Files(_) => "O NOVO",
            Clash::Gone => "O DA LIXEIRA",
        };
        let lines = all.iter().map(|(label, new, e)| {
            let new = if *new > 0 {
                size(*new)
            } else {
                "UMA PASTA".into()
            };
            let text = format!(
                "{from}: {new} · O QUE JÁ ESTÁ NO JOGO: {}",
                size(e.asset.size)
            );
            line(&label.to_uppercase(), &text, off())
        });
        let (both, says) = if fighters {
            (
                "NOVA VARIANTE",
                "VARIANTE: OS DOIS FICAM NO JOGO, NO MESMO CARTÃO E NO MESMO UNIVERSO. TROCANDO, O ANTIGO SAI DO JOGO E VAI PARA A LIXEIRA.",
            )
        } else {
            (
                "MANTER OS DOIS",
                "MANTENDO OS DOIS, ESTE GANHA UM NÚMERO NO NOME. TROCANDO, O ANTIGO SAI DO JOGO E VAI PARA A LIXEIRA.",
            )
        };
        View {
            lines: lines.collect(),
            side: idle("JÁ EXISTE", says),
            acts: vec![
                main(both, "both"),
                btn("TROCAR O ANTIGO", "instead"),
                btn("VOLTAR", "back"),
            ],
            ..Default::default()
        }
    }

    /// The list of what is being sent is on show.
    fn on_queue(&self, b: &Outbox) -> bool {
        self.on_files()
            && !self.adding
            && self.over.is_none()
            && self.asking()
            && !b.jobs.is_empty()
    }

    /// `adm:<what>:<arg>`.
    pub fn action(&mut self, a: &str) {
        let (what, arg) = a.split_once(':').unwrap_or((a, ""));
        // (a locked page listens to the keypad alone)
        let locked = self.pin == Some(Ask::Enter);
        if locked && !matches!(what, "digit" | "lost") {
            return;
        }
        let sure = self.sure.take().is_some_and(|w| w == what);
        self.said.clear();
        let hub = admin::get(&self.lib);
        // how the last thing ended was read: the page explains itself again
        hub.hush();
        let s = hub.state();
        self.missed = false;
        if self.hub_action(what, arg, &s)
            || self.worlds_action(what, &s, sure)
            || self.paint_action(what, arg, &s)
        {
            return;
        }
        let marked = self.subject(&s);
        let ids: Vec<String> = marked.iter().map(|e| e.id.clone()).collect();
        let files = files_of(&marked);
        match what {
            "digit" => self.digit(arg),
            // out of the PIN: the key goes with it
            "lost" if sure => {
                hub.forget_key();
                owner::drop_pin(&self.lib);
                self.pin = None;
            }
            "lost" => self.sure = Some("lost"),
            "steps" => self.steps = true,
            "web" => {
                if let Some(page) = arg.parse().ok().and_then(|i: usize| PAGES.get(i)) {
                    // (the clipboard holds the code to paste there)
                    if !crate::update::browser(page) {
                        self.said = format!("NÃO DEU PARA ABRIR. O ENDEREÇO É {page}");
                    }
                }
            }
            "pin" => {
                self.pin = Some(Ask::New);
                self.digits.clear();
                self.pin_line.clear();
            }
            "nopin" if sure => {
                owner::drop_pin(&self.lib);
                self.said = "O PIN FOI TIRADO.".into();
            }
            "nopin" => self.sure = Some("nopin"),
            "many" => {
                self.many = !self.many;
                if !self.many {
                    self.picked.truncate(1);
                    self.art = self.look_at(&s);
                }
            }
            "mark" => {
                self.mark = (self.mark + 1) % MARKS.len();
                self.picked.clear();
            }
            "name" | "author" if !ids.is_empty() => {
                let name = what == "name";
                let first = &marked[0];
                let own = self.draft.panel.fighter(&first.id).cloned();
                let own = own.unwrap_or_default();
                let text = if name {
                    own.name.unwrap_or_else(|| first.name.clone())
                } else {
                    own.author.unwrap_or_else(|| author(&first.id))
                };
                self.fill = Some(("edit", text.clone()));
                let field = if name { Field::Name } else { Field::Author };
                self.editing = Some(Edit { field, ids, text });
            }
            // --- the events
            "event" => match arg {
                "notice" | "event" | "week" | "show" => {
                    let kind = match arg {
                        "notice" => events::Kind::Notice,
                        "event" => events::Kind::Event,
                        "show" => events::Kind::Show,
                        _ => events::Kind::Week,
                    };
                    let id = rugen_fair::trust::random_hex(6);
                    let new = Event::new(kind, rugen_fair::trust::now());
                    self.edit(&s, |p| {
                        p.events.insert(id.clone(), new);
                    });
                    if self.draft.panel.events.contains_key(&id) {
                        self.event = Some(id);
                    }
                }
                id => self.event = Some(id.to_string()),
            },
            "title" | "words" => {
                if let Some((id, e)) = self.written() {
                    let title = what == "title";
                    let text = if title { e.title } else { e.text };
                    let field = if title { Field::Title } else { Field::Text };
                    self.fill = Some(("edit", text.clone()));
                    self.editing = Some(Edit {
                        field,
                        ids: vec![id],
                        text,
                    });
                }
            }
            "day" => {
                let (end, by) = arg.split_once(':').unwrap_or_default();
                let by = by.parse().unwrap_or(0);
                self.edit_event(&s, |e| {
                    e.move_day(end == "end", by, rugen_fair::trust::now())
                });
            }
            // --- the showcase
            "banner" => {
                if let Some((id, _)) = self.written() {
                    self.framing = Some(Framing {
                        id: String::new(),
                        banner: Some(id),
                        name: "BANNER".into(),
                        chosen: None,
                        frame: crate::cardart::Frame {
                            zoom: 0.0,
                            at: [0.5, 0.5],
                        },
                        opening: None,
                    });
                    self.away = true;
                    let _ = open_pictures();
                }
            }
            "video" if self.event.is_some() => {
                (self.away, self.filming) = (true, true);
                open_videos();
            }
            "trim" => {
                if let Some(t) = &mut self.trim {
                    let end = t.info.seconds as u32;
                    match arg.split_once(':').unwrap_or_default() {
                        ("from", by) => {
                            let to = t.from.saturating_add_signed(by.parse().unwrap_or(0));
                            t.from = to.min(end.saturating_sub(1));
                        }
                        (_, "0") => {
                            t.from = 0;
                            t.len = (t.info.seconds.ceil() as u32).min(rugen_video::LONGEST);
                        }
                        (_, n) => t.len = n.parse().unwrap_or(LENGTHS[1]),
                    }
                }
            }
            "film" => {
                if let Some(t) = self.trim.take() {
                    let take = rugen_video::Take {
                        from: f64::from(t.from),
                        len: f64::from(t.len),
                    };
                    self.make(t.event, None, move |lib, told| {
                        let got = showcase::clip(lib, &t.file, take, told);
                        drop_copy(&t.file);
                        got
                    });
                }
            }
            "link" | "label" => {
                if let Some((id, e)) = self.written() {
                    let (field, text) = match what {
                        "link" if e.show.youtube.is_empty() => (Field::Link, String::new()),
                        "link" => (Field::Link, showcase::page(&e.show.youtube)),
                        _ => (Field::Label, e.show.label),
                    };
                    self.fill = Some(("edit", text.clone()));
                    self.editing = Some(Edit {
                        field,
                        ids: vec![id],
                        text,
                    });
                }
            }
            "unlink" => self.edit_event(&s, |e| e.show.youtube.clear()),
            "pin_it" => self.edit_event(&s, |e| e.show.pinned = !e.show.pinned),
            "tags" => self.tagging = self.event.is_some(),
            "mark_as" => self.edit_event(&s, |e| e.show.turn_tag(arg)),
            "showcase" if !s.busy => hub.ask(Cmd::Showcase),
            // --- what is closed
            "shut" => {
                let (lock, mode) = arg.split_once(':').unwrap_or_default();
                let lock = match lock {
                    "soon" => Lock::Soon,
                    _ => Lock::Gone,
                };
                self.edit(&s, |p| {
                    let on = p.control.lock(mode) == Some(lock);
                    p.control.set(mode, (!on).then_some(lock));
                });
            }
            "repairs" => self.edit(&s, |p| p.control.repairs = !p.control.repairs),
            "message" => {
                let text = self.draft.panel.control.message.clone();
                self.fill = Some(("edit", text.clone()));
                self.editing = Some(Edit {
                    field: Field::Message,
                    ids: Vec::new(),
                    text,
                });
            }
            "server" => {
                if self.draft.panel.control.servers.len() >= publiclist::MOST {
                    self.said = format!("CABEM {} SERVIDORES. TIRE UM ANTES.", publiclist::MOST);
                } else {
                    self.fill = Some(("edit", String::new()));
                    self.editing = Some(Edit {
                        field: Field::Server,
                        ids: Vec::new(),
                        text: String::new(),
                    });
                }
            }
            "server_name" => self.name_server(arg),
            "unserver" => self.edit(&s, |p| p.control.servers.retain(|s| s.key != arg)),
            // (never more than this APK: there would be nothing to update to)
            "build" => {
                let own = control::own_build().unwrap_or(0);
                self.edit(&s, |p| {
                    let c = &mut p.control;
                    c.build = match arg {
                        "own" => own,
                        "less" => c.build.saturating_sub(1).max(1),
                        _ => 0,
                    };
                    c.strict &= c.build > 0;
                });
            }
            "strict" => self.edit(&s, |p| p.control.strict = !p.control.strict),
            "forever" => self.edit_event(&s, |e| e.until = 0),
            "cast" => {
                if self.event.is_some() {
                    self.choosing = Some(For::Cast);
                    self.only = None;
                    self.turn();
                }
            }
            "uncreate" if sure => {
                if let Some(id) = self.event.take() {
                    self.edit(&s, |p| {
                        p.events.remove(&id);
                    });
                }
            }
            "uncreate" => self.sure = Some("uncreate"),
            "text" => {
                if let Some(e) = &mut self.editing {
                    e.text = arg.to_string();
                }
            }
            "write"
                if self
                    .editing
                    .as_ref()
                    .is_some_and(|e| e.field == Field::Link) =>
            {
                let Some(e) = self.editing.take() else { return };
                let event = e.ids.into_iter().next().unwrap_or_default();
                match showcase::youtube(&e.text) {
                    // (a clip stays: the link is only where to watch it)
                    Some(id) if self.written().is_some_and(|(_, e)| e.show.clip()) => {
                        self.edit_event(&s, |e| e.show.youtube = id);
                    }
                    Some(id) => {
                        self.make(event, Some(id.clone()), move |lib, _| {
                            showcase::thumbnail(lib, &id)
                        });
                    }
                    None => {
                        self.said = "ISSO NÃO É UM LINK DE VÍDEO DO YOUTUBE. NO YOUTUBE, TOQUE EM COMPARTILHAR E COPIAR LINK.".into();
                    }
                }
            }
            "write"
                if self
                    .editing
                    .as_ref()
                    .is_some_and(|e| e.field == Field::Server) =>
            {
                let Some(e) = self.editing.take() else { return };
                let Some(key) = publiclist::code(&e.text) else {
                    self.said = "ISSO NÃO É UM CÓDIGO DE SERVIDOR. NO WUGEN SERVER, INICIE COM PARA TODOS E TOQUE EM COPIAR CÓDIGO DO SERVIDOR.".into();
                    return;
                };
                let known = |p: &Panel| p.control.servers.iter().any(|s| s.key == key);
                if !known(&self.draft.panel) {
                    self.edit(&s, |p| {
                        p.control.servers.push(publiclist::Public {
                            key: key.clone(),
                            name: "SERVIDOR".into(),
                        });
                    });
                }
                // (not kept while something else is on its way out)
                if known(&self.draft.panel) {
                    self.name_server(&key);
                }
            }
            "write" | "original" => {
                if let Some(e) = self.editing.take() {
                    let text = e.text.split_whitespace().collect::<Vec<_>>().join(" ");
                    let long = match e.field {
                        Field::Title => LONG[0],
                        Field::Text | Field::Message => LONG[1],
                        Field::Label => LABEL,
                        Field::ServerName => publiclist::NAME,
                        _ => LONG[2],
                    };
                    let text: String = text.chars().take(long).collect();
                    match (e.field, e.ids.first()) {
                        (Field::World, _) => return self.make_world(&s, &text),
                        (Field::Raze(all), Some(name)) => {
                            return self.raze_said(&s, name, all, &text);
                        }
                        _ => {}
                    }
                    let said = Some(text.clone()).filter(|t| !t.is_empty() && what == "write");
                    self.edit(&s, |p| {
                        if e.field == Field::Message {
                            p.control.message.clone_from(&text);
                        }
                        if e.field == Field::ServerName && !text.is_empty() {
                            let mut all = p.control.servers.iter_mut();
                            if let Some(s) = all.find(|s| e.ids.contains(&s.key)) {
                                s.name = text;
                            }
                            return;
                        }
                        for id in &e.ids {
                            let event = p.events.get_mut(id);
                            match (e.field, event) {
                                (Field::Name, _) => p.change(id, |f| f.name.clone_from(&said)),
                                (Field::Author, _) => p.change(id, |f| f.author.clone_from(&said)),
                                (Field::Thing(k, name), _) => p.change_thing(k, id, |t| {
                                    let of = if name { &mut t.name } else { &mut t.author };
                                    of.clone_from(&said);
                                }),
                                (Field::Title, Some(e)) => e.title.clone_from(&text),
                                (Field::Text, Some(e)) => e.text.clone_from(&text),
                                (Field::Label, Some(e)) => e.show.label.clone_from(&text),
                                _ => {}
                            }
                        }
                    });
                }
            }
            "hide" => self.flag(&s, &ids, |f| &mut f.hidden),
            "pause" => self.flag(&s, &ids, |f| &mut f.paused),
            "boss" => self.flag(&s, &ids, |f| &mut f.boss),
            "new" => self.flag(&s, &ids, |f| &mut f.new),
            "star" => self.flag(&s, &ids, |f| &mut f.star),
            "tune" if !ids.is_empty() => self.tuning = ids,
            "more" | "less" => {
                let all = self.tuning.clone();
                self.edit(&s, |p| {
                    for id in &all {
                        p.change(id, |f| f.tune.step(arg, what == "more"));
                    }
                });
            }
            "even" => {
                let all = self.tuning.clone();
                self.edit(&s, |p| {
                    for id in &all {
                        p.change(id, |f| f.tune = tune::Tune::default());
                    }
                });
            }
            "count" if !s.busy => hub.ask(Cmd::Count),
            "lost_ones" => {
                self.action(&format!("tab:{CHARS}"));
                self.only = Some(OTHERS.into());
            }
            "first" => self.edit(&s, |p| {
                let all = ids.iter().all(|id| p.place(id) != usize::MAX);
                for k in ids.iter().map(|id| id_key(id)) {
                    p.first.retain(|f| *f != k);
                    if !all {
                        p.first.push(k);
                    }
                }
            }),
            "join" if ids.len() > 1 => self.edit(&s, |p| {
                let mut v = Variants::of_panel(p);
                v.join(&ids.iter().map(String::as_str).collect::<Vec<_>>());
                (p.together, p.apart) = v.into_lists();
            }),
            "split" => {
                for id in &ids {
                    let card = self.card_of(&s, id);
                    if card.len() > 1 {
                        self.edit(&s, |p| {
                            let mut v = Variants::of_panel(p);
                            v.split(id, &card.iter().map(String::as_str).collect::<Vec<_>>());
                            (p.together, p.apart) = v.into_lists();
                        });
                    }
                }
            }
            "order" => {
                self.choosing = Some(For::Order);
                self.turn();
            }
            // --- the draft, the record, the copies
            "undo" => {
                let live = s.live.clone().unwrap_or_default();
                self.edit(&s, |p| owner::undo(&live, p, arg));
            }
            "drop" if sure => {
                let live = s.live.clone().unwrap_or_default();
                self.edit(&s, |p| *p = live);
            }
            "drop" => self.sure = Some("drop"),
            "publish" if sure && !s.busy => {
                self.leaving = true;
                hub.ask(Cmd::Publish);
            }
            "publish" => self.sure = Some("publish"),
            "before" => {
                let all = owner::past(&self.lib);
                let old = all.into_iter().nth(arg.parse().unwrap_or(usize::MAX));
                if let Some(old) = old.and_then(|p| p.before) {
                    self.edit(&s, |p| *p = old);
                    self.tab = PUBLISH;
                    self.turn();
                    self.said = "VIROU RASCUNHO. CONFIRA E PUBLIQUE PARA VALER.".into();
                }
            }
            "copy" if s.loaded => {
                let c = owner::Copy {
                    when: rugen_fair::trust::now(),
                    panel: s.live.clone().unwrap_or_default(),
                    universes: admin::write_groups(&s.groups, &s.notes),
                    files: s.assets.iter().map(|a| (a.name.clone(), a.size)).collect(),
                };
                self.said = match owner::save_copy(&self.lib, &c) {
                    Ok(f) => format!("CÓPIA GUARDADA EM {}", f.display()),
                    Err(e) => format!("NÃO DEU PARA GUARDAR A CÓPIA: {e}"),
                };
            }
            "restore" => self.restore(&s, arg.parse().unwrap_or(usize::MAX)),
            "code" => {
                self.said = match owner::signing_or_new(&self.lib) {
                    Ok(k) if crate::clipboard::copy(&k.public().hex()) => {
                        if crate::panel::in_build(&k.public()) {
                            "CÓDIGO COPIADO. O JOGO JÁ CONHECE ESTE APARELHO."
                        } else {
                            "CÓDIGO COPIADO. AGORA COLE NO ARQUIVO DO PROJETO: OUTRO APARELHO > VER PASSOS."
                        }.into()
                    }
                    Ok(_) => "NÃO DEU PARA COPIAR. O CÓDIGO ESTÁ ESCRITO ABAIXO.".into(),
                    Err(e) => format!("{e}"),
                };
            }
            // --- the bin
            "unbin" => {
                let some = self.binned(&s);
                if some.iter().any(|a| in_place(&s, a).is_some()) {
                    self.clash = Some(Clash::Gone);
                } else if !some.is_empty() {
                    hub.ask(Cmd::Restore(some));
                    self.turn();
                }
            }
            "empty" if sure => {
                let some = self.binned(&s);
                if !some.is_empty() {
                    hub.ask(Cmd::Empty(some));
                    self.turn();
                }
            }
            "empty" => self.sure = Some("empty"),
            // --- a fighter's picture
            "image" => {
                if let [e] = marked.as_slice() {
                    let e = e.clone();
                    let named = self.draft.panel.fighter(&e.id);
                    let name = named.and_then(|f| f.name.clone()).unwrap_or(e.name);
                    self.framing = Some(Framing {
                        id: e.id,
                        banner: None,
                        name,
                        chosen: None,
                        frame: Default::default(),
                        opening: None,
                    });
                }
            }
            "picture" if self.framing.is_some() => {
                self.away = true;
                let _ = open_pictures();
            }
            "zoom" | "aside" | "high" => {
                if let (Some(f), Ok(v)) = (&mut self.framing, arg.parse::<f32>()) {
                    let v = v.clamp(0.0, 1.0);
                    match what {
                        "zoom" => f.frame.zoom = v,
                        "aside" => f.frame.at[0] = v,
                        _ => f.frame.at[1] = v,
                    }
                }
            }
            "keep" if self.framing.as_ref().is_some_and(|f| f.banner.is_some()) => {
                let got = self.framing.as_ref().and_then(|f| {
                    let (img, _) = f.chosen.as_ref()?;
                    Some(showcase::keep_banner(&self.lib, img, &f.frame))
                });
                match got {
                    Some(Ok(media)) => {
                        self.edit_event(&s, |e| {
                            e.show.media = Some(media);
                            // (a picture of its own is no video's cover)
                            e.show.youtube.clear();
                        });
                        self.unframe();
                    }
                    Some(Err(e)) => {
                        log::warn!("admin: banner: {e:#}");
                        self.said = "NÃO DEU PARA GUARDAR A IMAGEM.".into();
                    }
                    None => {}
                }
            }
            "keep" => {
                let got = self.framing.as_ref().and_then(|f| {
                    let (img, _) = f.chosen.as_ref()?;
                    let art = crate::cardart::keep(&self.lib, img, &f.frame);
                    Some((f.id.clone(), art))
                });
                match got {
                    Some((id, Ok(art))) => {
                        self.edit(&s, |p| p.change(&id, |f| f.art = Some(art)));
                        self.unframe();
                        if self.said.is_empty() {
                            self.said = "A IMAGEM ESTÁ NO RASCUNHO. FALTA PUBLICAR.".into();
                        }
                    }
                    Some((_, Err(e))) => {
                        log::warn!("admin: picture: {e:#}");
                        self.said = "NÃO DEU PARA GUARDAR A IMAGEM.".into();
                    }
                    None => {}
                }
            }
            "bare" => {
                if let Some(id) = self.framing.as_ref().map(|f| f.id.clone()) {
                    self.edit(&s, |p| p.change(&id, |f| f.art = None));
                    self.unframe();
                }
            }
            // --- a name that is in use
            "both" | "instead" => match self.clash.take() {
                Some(Clash::Files(files)) => {
                    self.both = what == "both";
                    self.sort_out(&s, files);
                }
                Some(Clash::Gone) => {
                    let some = self.binned(&s);
                    if what == "instead" {
                        hub.ask(Cmd::Restore(some));
                    } else {
                        let all = self.worlds(&s);
                        let (some, free): (Vec<Asset>, Vec<Asset>) =
                            some.into_iter().partition(|a| in_place(&s, a).is_some());
                        let of = |a: &Asset| {
                            let e = in_place(&s, a).filter(|e| fights(e))?;
                            Some(world(&all, e)).filter(|w| w != OTHERS)
                        };
                        let some = some.into_iter().map(|a| (a.clone(), of(&a)));
                        hub.ask(Cmd::Beside(some.collect()));
                        if !free.is_empty() {
                            hub.ask(Cmd::Restore(free));
                        }
                    }
                    self.turn();
                }
                None => {}
            },
            "key" => self.typed = arg.trim().to_string(),
            "enter" => hub.ask(Cmd::Key(self.typed.clone())),
            "query" => {
                let asked = crate::catalog::extra_query(&arg.to_lowercase()).is_some();
                if asked && !self.apart && self.tab < SEND && self.choosing.is_none() {
                    self.turn();
                    (self.tab, self.apart, self.clear) = (CHARS, true, false);
                }
                self.query = arg.to_string();
                if let Some(c) = crate::catalog::get().filter(|_| self.apart) {
                    c.want_extras();
                }
            }
            "leave" => self.turn(),
            "tab" => {
                self.tab = arg.parse().unwrap_or(0).min(TABS.len() - 1);
                (self.filming, self.making) = (false, None);
                if let Some(t) = self.trim.take() {
                    drop_copy(&t.file);
                }
                self.editing = None;
                self.steps = false;
                self.came_from = None;
                self.leave_event();
                self.tuning.clear();
                self.choosing = None;
                self.over = None;
                (self.clash, self.both) = (None, false);
                self.surface();
                (self.sieve, self.hold) = (None, false);
                self.unframe();
                self.turn();
                (self.adding, self.homes) = (false, false);
                if self.tab == SEND {
                    self.browse(None);
                }
                if self.tab == HEALTH {
                    self.sick = self.unwell();
                    self.ends = endings();
                }
            }
            "sel" if self.on_files() => {
                let at: usize = arg.parse().unwrap_or(usize::MAX);
                match self.files.get(at).cloned() {
                    Some(l) if l.folder => {
                        if self.folder.is_none() {
                            self.top = Some(l.path.clone());
                        }
                        self.browse(Some(l.path));
                    }
                    Some(_) => {
                        let on = self.ticked.contains(&at);
                        // only one file takes another's place
                        if self.over.is_some() {
                            self.ticked.clear();
                        }
                        if on {
                            self.ticked.remove(&at);
                        } else {
                            self.ticked.insert(at);
                        }
                    }
                    None => {}
                }
            }
            "sel" if matches!(self.choosing, Some(For::Filter)) => {
                self.only = Some(arg.to_string()).filter(|a| !a.is_empty());
                self.choosing = None;
                self.turn();
            }
            "sel" if matches!(self.choosing, Some(For::Order)) => self.edit(&s, |p| {
                let there = p.worlds.iter().position(|w| w == arg);
                match there {
                    Some(at) => {
                        p.worlds.remove(at);
                    }
                    None => p.worlds.push(arg.to_string()),
                }
            }),
            "sel" if matches!(self.choosing, Some(For::Cast)) => {
                let one = self
                    .written()
                    .is_some_and(|(_, e)| e.kind == events::Kind::Week);
                let k = arg.to_string();
                self.edit_event(&s, |e| match e.fighters.iter().position(|f| *f == k) {
                    Some(at) => {
                        e.fighters.remove(at);
                    }
                    None => {
                        if one {
                            e.fighters.clear();
                        }
                        e.fighters.push(k);
                    }
                });
            }
            "sel" => self.mark(arg, &s),
            "deck" => self.mark_deck(arg, &s),
            "form" => self.mark_form(arg, &s),
            // a universe's name: it alone, or all of them again
            "world" => {
                let same = self.only.as_deref() == Some(arg);
                self.only = (!same).then(|| arg.to_string());
            }
            "pick" => {
                self.empty = false;
                self.away = true;
                open_manager(&self.lib, arg == "folder");
            }
            "filter" => {
                self.choosing = Some(For::Filter);
                self.turn();
            }
            "all" if self.apart => {}
            "all" if self.tab < SEND || self.tab == BIN => {
                let shown = self.shown(&s);
                let every = shown.iter().all(|k| self.picked.contains(k));
                self.picked = if every { Vec::new() } else { shown };
                self.many = true;
                self.art = self.look_at(&s);
            }
            "all" => {
                let some = self.ticked.is_empty();
                self.ticked.clear();
                if some {
                    let q = self.query.trim().to_lowercase();
                    let hit = |l: &Local| !l.folder && l.label.to_lowercase().contains(&q);
                    let hits = self.files.iter().enumerate().filter(|(_, l)| hit(l));
                    self.ticked = hits.map(|x| x.0).collect();
                }
            }
            "back" => {
                self.back();
            }
            // --- the files on their way
            "more_files" => {
                self.adding = true;
                self.turn();
            }
            "homes" => {
                if self.tab != SEND {
                    self.tab = SEND;
                    self.turn();
                }
                self.homes = true;
            }
            "to" => {
                hub.send_to(arg.parse().ok());
                self.said = "OS QUE AINDA NÃO FORAM TAMBÉM VÃO PARA LÁ.".into();
            }
            "home" if sure && !s.busy => hub.ask(Cmd::Home),
            "home" => self.sure = Some("home"),
            "hold" => {
                hub.pause(true);
                self.said = "PAUSA DEPOIS DO ARQUIVO QUE ESTÁ INDO.".into();
            }
            "resume" => hub.pause(false),
            "unsend" => hub.unsend(arg.parse().unwrap_or(0)),
            "unsend_all" if sure => hub.unsend_all(),
            "unsend_all" => self.sure = Some("unsend_all"),
            "again" => hub.again(arg.parse().ok()),
            "tidy" => hub.tidy(),
            "step" => {
                self.step = (self.step + 1) % STEPS.len();
            }
            "forget" if sure => {
                hub.forget_key();
                self.turn();
            }
            "forget" => self.sure = Some("forget"),
            "refresh" => hub.ask(Cmd::Refresh),
            "universe" => {
                if !ids.is_empty() {
                    self.choosing = Some(For::Fighters(ids));
                    let kept = std::mem::take(&mut self.picked);
                    self.turn();
                    self.kept = kept;
                }
            }
            "swap" => {
                if let [e] = marked.as_slice() {
                    let e = e.clone();
                    self.surface();
                    self.tab = SEND;
                    self.browse(None);
                    self.over = Some(e.asset);
                }
            }
            "delete" if sure => {
                if !files.is_empty() {
                    hub.ask(Cmd::Delete(files));
                    self.surface();
                    self.turn();
                }
            }
            "delete" => self.sure = Some("delete"),
            "send" => {
                let files = self.chosen();
                self.both = false;
                if files.iter().any(|l| self.old(&s, l).is_some()) {
                    self.clash = Some(Clash::Files(files));
                } else if !files.is_empty() {
                    self.sort_out(&s, files);
                }
            }
            "put" => {
                let name = admin::group_name(self.picked.first().map_or("", String::as_str));
                // (one taken out and written again is back)
                if self.draft.panel.erased.contains(&name) {
                    self.edit(&s, |p| p.found(&name));
                }
                match self.choosing.clone() {
                    Some(For::Files(files)) => {
                        self.send(&s, &files, Some(name.as_str()).filter(|n| !n.is_empty()));
                    }
                    Some(For::Fighters(ids)) if !name.is_empty() => {
                        self.edit(&s, |p| {
                            for id in &ids {
                                p.change(id, |f| f.world = Some(name.clone()));
                            }
                        });
                        self.choosing = None;
                        self.turn();
                        self.picked = std::mem::take(&mut self.kept);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn on_files(&self) -> bool {
        self.tab == SEND && self.choosing.is_none() && self.clash.is_none() && !self.homes
    }

    /// What an action applies to and the buttons beside it.
    pub fn data(&self) -> Value {
        let s = admin::get(&self.lib).state();
        if let Some(ask) = &self.pin {
            return self.pin_data(ask);
        }
        if s.key.is_empty() || !s.loaded && s.line.starts_with("CONFERINDO") {
            return json!({
                "title": "MODO ADM",
                "needs_key": true,
                "ready": false,
                "h1": "1. NO SITE DO GITHUB: SETTINGS > DEVELOPER SETTINGS > FINE-GRAINED TOKENS > GENERATE NEW TOKEN",
                "h2": "2. EM REPOSITORY ACCESS: ONLY SELECT REPOSITORIES > WUGEN-CONTEUDO",
                "h3": "3. EM PERMISSIONS: CONTENTS > READ AND WRITE. NÃO MARQUE MAIS NADA",
                "h4": "4. COPIE A CHAVE E COLE NO CAMPO ACIMA. ELA FICA GUARDADA SÓ NESTE APARELHO",
                "line": s.line, "bad": s.bad, "good": !s.bad,
                "enter": if self.typed.is_empty() { off() } else { main("ENTRAR", "enter") },
            });
        }
        let live = s.live.clone().unwrap_or_default();
        let changes = owner::changes(&live, &self.draft.panel);
        let view = self.view(&s, &changes);
        let count = |k: Kind| s.entries.iter().filter(|e| e.kind == Some(k)).count();
        let waiting = s.entries.iter().filter(|e| e.kind.is_none()).count();
        let outbox = admin::get(&self.lib).outbox();
        let sending = outbox.left();
        let held = s.entries.iter().filter(|e| e.held).count();
        let page = |i: usize| {
            {
                let (label, kind) = TABS[i];
                let n = match (kind, i) {
                    (Some(k), _) => Some(count(k)),
                    (None, LAUNCH) => Some(held).filter(|n| *n > 0),
                    (None, WAITING) => Some(waiting),
                    (None, BIN) => Some(s.gone.len()),
                    (None, EVENTS) => Some(self.draft.panel.events.len()),
                    (None, SEND) => Some(sending).filter(|n| *n > 0),
                    _ => None,
                };
                // what asks for a look
                let hot = [WAITING, SEND, LAUNCH].contains(&i) && n.is_some_and(|n| n > 0);
                json!({
                    "label": label, "on": i == self.tab,
                    "count": n.map(|n| n.to_string()).unwrap_or_default(),
                    "counted": n.is_some() && !hot, "hot": hot,
                    "action": format!("adm:tab:{i}"),
                    "child": true, "area": false,
                })
            }
        };
        // the areas, and the pages of the one that is open under it
        let mut tabs: Vec<Value> = Vec::new();
        for (i, (label, pages)) in hub::AREAS.iter().enumerate() {
            let open = pages.contains(&self.tab);
            tabs.push(json!({
                "label": label, "area": true, "child": false,
                "on": open && pages.len() == 1, "open": open && pages.len() > 1,
                "shut": !open,
                "count": "", "counted": false,
                "hot": false,
                // (a page of a shut area asks for a look)
                "dot": !open && pages.iter().any(|&p| page(p)["hot"] == json!(true)),
                "action": format!("adm:area:{i}"),
            }));
            if open && pages.len() > 1 {
                tabs.extend(pages.iter().map(|&p| page(p)));
            }
        }
        let line = if !s.line.is_empty() {
            s.line.clone()
        } else if !self.said.is_empty() {
            self.said.clone()
        } else if sending > 0 && self.tab != SEND {
            // (it goes on whatever is on show)
            going(&outbox)
        } else {
            self.explain(&s)
        };
        let cols = self.cols.max(1);
        let shelves = view.shelves;
        let rows: Vec<Value> = if shelves.is_empty() {
            let plain = |c: &[Value]| json!({ "cards": c });
            view.cards.chunks(cols).map(plain).collect()
        } else {
            Vec::new()
        };
        let edit = self.editing.as_ref().map(|e| {
            let of = match e.ids.as_slice() {
                [id] => id.to_uppercase(),
                many => format!("{} LUTADORES", many.len()),
            };
            let title = match e.field {
                Field::Name | Field::Thing(_, true) => format!("NOME DE {of}"),
                Field::Author | Field::Thing(_, false) => format!("AUTOR DE {of}"),
                Field::Title => format!("TÍTULO, ATÉ {} LETRAS", LONG[0]),
                Field::Text => format!("TEXTO, ATÉ {} LETRAS", LONG[1]),
                Field::Message => format!("RECADO DO ONLINE, ATÉ {} LETRAS", LONG[1]),
                Field::Server => "COLE O CÓDIGO DO SERVIDOR".into(),
                Field::ServerName => format!("NOME DO SERVIDOR, ATÉ {} LETRAS", publiclist::NAME),
                Field::Link => "LINK DO VÍDEO NO YOUTUBE".into(),
                Field::Label => format!("ETIQUETA, ATÉ {LABEL} LETRAS"),
                Field::World => "NOME DO UNIVERSO NOVO, ATÉ 40 LETRAS".into(),
                Field::Raze(_) if self.missed => "NÃO CONFERE. DIGITE ADM".into(),
                Field::Raze(true) => format!("DIGITE ADM PARA APAGAR {of} E OS LUTADORES"),
                Field::Raze(false) => format!("DIGITE ADM PARA APAGAR {of}"),
            };
            let fighter = matches!(e.field, Field::Name | Field::Author | Field::Thing(..));
            json!({
                "on": true, "title": title,
                "ok": match e.field {
                    Field::Raze(_) => danger("APAGAR", "write"),
                    Field::World => main("CRIAR", "write"),
                    _ => main("GUARDAR", "write"),
                },
                "original": if fighter { btn("USAR O ORIGINAL", "original") } else { off() },
                "cancel": btn("CANCELAR", "back"),
            })
        });
        json!({
            "title": match &self.choosing {
                Some(For::Fighters(ids)) if ids.len() == 1 => {
                    format!("UNIVERSO DE {}", ids[0].to_uppercase())
                }
                Some(For::Fighters(ids)) => format!("UNIVERSO DOS {}", ids.len()),
                Some(For::Files(l)) => {
                    // (one the game knows keeps its own)
                    let new = l.iter().filter(|l| l.fighter && self.old(&s, l).is_none());
                    match new.collect::<Vec<_>>().as_slice() {
                        [l] => format!("UNIVERSO DE {}", l.label.to_uppercase()),
                        new => format!("UNIVERSO DOS {}", new.len()),
                    }
                }
                Some(For::Filter) => "VER UM UNIVERSO".into(),
                Some(For::Order) => "ORDEM DOS UNIVERSOS".into(),
                Some(For::Cast) => "LUTADORES DO EVENTO".into(),
                None if self.framing.as_ref().is_some_and(|f| f.banner.is_some()) => "BANNER".into(),
                None if self.trim.is_some() => "CORTAR O VÍDEO".into(),
                None if self.clash.is_some() => "JÁ EXISTE NO JOGO".into(),
                None if self.framing.is_some() => "IMAGEM DO CARTÃO".into(),
                None => self.heading(&s),
            },
            "needs_key": false,
            "ready": true,
            "busy": s.busy,
            "line": line, "bad": s.bad, "good": !s.bad,
            "tabs": tabs,
            "show_cards": !rows.is_empty() && view.low != 2,
            "show_tiles": !rows.is_empty() && view.low == 2,
            "show_shelves": !shelves.is_empty(),
            "shelves": shelves,
            "rows": rows,
            "framing": self.framing_json(&s),
            "preview": self.preview_json(),
            "film": self.film_json(),
            "show_lines": !view.lines.is_empty(),
            "lines": view.lines,
            "empty": view.empty,
            "searches": self.searches(!view.queue.is_empty()),
            "show_queue": !view.queue.is_empty(),
            "queue": view.queue,
            "chips_on": !view.chips.is_empty() && view.low == 0,
            "parts_on": !view.chips.is_empty() && view.low == 1,
            "parts": if view.low == 1 { view.chips.clone() } else { Vec::new() },
            "chips": if view.low == 0 { view.chips } else { Vec::new() },
            "side": view.side,
            "acts": view.acts,
            "edit": edit.unwrap_or_else(|| json!({ "on": false })),
            "low": view.low == 1, "lower": view.low == 2,
            "headline": view.headline,
            // always at hand: what waits, how it will look, and publishing it
            "draft": match changes.len() {
                0 if s.resign => main("PUBLICAR DE NOVO", &format!("tab:{PUBLISH}")),
                0 => btn("TUDO PUBLICADO", &format!("tab:{PUBLISH}")),
                n => main(&format!("PUBLICAR {}", plural(n, "MUDANÇA", "MUDANÇAS")), &format!("tab:{PUBLISH}")),
            },
            "look": if changes.is_empty() { off() } else { btn("PRÉVIA", "preview") },
            "refresh": btn("ATUALIZAR", "refresh"),
        })
    }

    /// Where the page is, over it.
    fn heading(&self, s: &State) -> String {
        let one = |some: &[Entry]| match some {
            [e] => self.name_of(e).to_uppercase(),
            many => format!("{} MARCADOS", many.len()),
        };
        if self.checking.is_some() {
            "CONFERIR GOLPES".into()
        } else if let Some(p) = &self.painting {
            p.name.to_uppercase()
        } else if self.trying.is_some() {
            "TESTAR LUTA".into()
        } else if !self.tuning.is_empty() {
            "BALANCEAR".into()
        } else if let Some(name) = &self.razing {
            format!("APAGAR {name}")
        } else if let Some((_, m)) = &self.dating {
            let at = crate::schedule::MARKS.iter().position(|x| x == m);
            format!("DATAS: {}", at.map_or("", |i| owner::MARKS[i]))
        } else if self.sheet.is_some() {
            one(&self.subject(s))
        } else if self.launching.is_some() {
            format!("LANÇAR {}", one(&self.subject(s)))
        } else if self.tab == HOME {
            "MODO ADM".into()
        } else {
            TABS[self.tab].0.into()
        }
    }

    fn pin_data(&self, ask: &Ask) -> Value {
        let dots: Vec<Value> = (0..owner::PIN_LEN)
            .map(|i| json!({ "on": i < self.digits.len() }))
            .collect();
        let keys: Vec<Value> = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "", "0", "del"]
            .iter()
            .map(|k| {
                json!({
                    "label": if *k == "del" { "" } else { k },
                    "on": !k.is_empty(), "del": *k == "del",
                    "action": format!("adm:digit:{k}"),
                })
            })
            .collect();
        let (title, line) = match ask {
            Ask::Enter => ("DIGITE O PIN", "SÓ O DONO DO JOGO PASSA DAQUI."),
            Ask::New => ("CRIE UM PIN", "4 NÚMEROS QUE SÓ VOCÊ SAIBA."),
            Ask::Again(_) => ("DIGITE DE NOVO", "O MESMO PIN, PARA CONFERIR."),
        };
        json!({
            "title": "MODO ADM",
            "needs_key": false, "ready": false,
            "pin": {
                "on": true, "title": title, "dots": dots, "keys": keys,
                "line": if self.pin_line.is_empty() { line } else { &self.pin_line },
                "bad": !self.pin_line.is_empty(),
                "lost": match (ask, self.sure.is_some()) {
                    (Ask::Enter, false) => btn("ESQUECI O PIN", "lost"),
                    (Ask::Enter, true) => danger("SAIR DA CHAVE DO GITHUB?", "lost"),
                    _ => btn("CANCELAR", "back"),
                },
            },
        })
    }

    /// A button that asks for a second tap: its two labels.
    fn twice(&self, action: &str, label: &'static str, again: &'static str) -> &'static str {
        if self.sure == Some(action) {
            again
        } else {
            label
        }
    }

    /// The search narrows what is on show.
    fn searches(&self, queue: bool) -> bool {
        self.choosing.as_ref().map_or(
            self.tab < EVENTS || [BIN, WORLDS].contains(&self.tab),
            |c| !matches!(c, For::Order),
        ) && self.tuning.is_empty()
            && self.clash.is_none()
            && self.framing.is_none()
            && !self.homes
            && (self.choosing.is_some() || !self.deep())
            && !(self.on_files() && self.asking() && !queue)
    }

    /// What the page is for, while nothing else is said.
    fn explain(&self, s: &State) -> String {
        if self.apart {
            let n = crate::catalog::get().map_or(0, |c| c.list_extras().len());
            return format!("{n} LUTADORES JUMP FORCE. AQUI É SÓ PARA VER.");
        }
        if self.clash.is_some() {
            return "NADA MUDA ANTES DE VOCÊ ESCOLHER.".into();
        }
        if let Some(f) = &self.framing {
            return if f.opening.is_some() {
                "ABRINDO A IMAGEM..."
            } else if self.away {
                "ESPERANDO VOCÊ ESCOLHER A IMAGEM..."
            } else {
                "FICA NO RASCUNHO ATÉ VOCÊ PUBLICAR."
            }
            .into();
        }
        if let Some(m) = &self.making {
            return match &m.youtube {
                Some(_) => "BUSCANDO A CAPA DO VÍDEO NO YOUTUBE...".into(),
                None => format!(
                    "PREPARANDO O VÍDEO: {}%. PODE DEMORAR, FIQUE NESTA PÁGINA.",
                    m.seen
                ),
            };
        }
        if self.filming {
            return "ESPERANDO VOCÊ ESCOLHER O VÍDEO...".into();
        }
        if self.tab == SEND && self.choosing.is_none() {
            if self.homes {
                return "CADA RELEASE DO GITHUB GUARDA ATÉ 1000 ARQUIVOS, CONTANDO OS DA LIXEIRA."
                    .into();
            } else if self.on_queue(&admin::get(&self.lib).outbox()) {
                return "PODE USAR O RESTO DO JOGO. SE ELE FECHAR, ABRA O MODO ADM E O ENVIO CONTINUA.".into();
            } else if self.away {
                return "ESPERANDO O GERENCIADOR DE ARQUIVOS...".into();
            } else if self.empty {
                return "NÃO ACHEI LUTADOR, CENÁRIO NEM MÚSICA NO QUE VOCÊ ESCOLHEU.".into();
            } else if self.reading.is_some() {
                return "ABRINDO A PASTA...".into();
            } else if let Some(o) = &self.over {
                let name = o.name.to_uppercase();
                return format!("ESCOLHA O ARQUIVO QUE ENTRA NO LUGAR DE {name}");
            } else if let Some(d) = &self.folder {
                return d.display().to_string();
            }
        }
        if s.foreign && self.choosing.is_none() {
            return admin::FOREIGN.into();
        }
        if s.resign && self.choosing.is_none() && [HOME, PUBLISH].contains(&self.tab) {
            return AGAIN.into();
        }
        match (&self.choosing, self.tab) {
            (Some(For::Filter), _) => "TOQUE NO UNIVERSO QUE QUER VER.",
            (Some(For::Order), _) => {
                "TOQUE NOS UNIVERSOS NA ORDEM EM QUE DEVEM APARECER. TOCAR DE NOVO TIRA O NÚMERO."
            }
            (Some(For::Files(_)), _) => {
                "TOQUE NO UNIVERSO E EM ENVIAR, OU ESCREVA NA BUSCA O NOME DE UM NOVO."
            }
            (Some(For::Cast), _) => "TOQUE PARA PÔR OU TIRAR DO EVENTO.",
            (None, EVENTS) if self.trim.is_some() => {
                "O VÍDEO VAI SEM SOM, PORQUE A TELA INICIAL TEM A MÚSICA DO JOGO."
            }
            (None, EVENTS) if self.tagging => "APARECEM EM CIMA DO VÍDEO OU BANNER, ATÉ TRÊS.",
            (None, EVENTS) if self.event.is_some() => {
                "TUDO FICA NO RASCUNHO. OS DIAS COMEÇAM E TERMINAM À MEIA-NOITE DE BRASÍLIA."
            }
            (None, _) if !self.tuning.is_empty() => {
                "VALE FORA DO ONLINE. LÁ, O SERVIDOR REFAZ A LUTA COM OS VALORES ORIGINAIS."
            }
            (None, _) if self.painting.is_some() => {
                "JÁ VALE NO ARENA BRAWL DESTE APARELHO. PARA TODOS, SÓ DEPOIS DE PUBLICAR."
            }
            (None, _) if self.dating.is_some() => {
                "OS DIAS COMEÇAM E TERMINAM À MEIA-NOITE DE BRASÍLIA. JOGOS ANTES DESTA VERSÃO IGNORAM AS DATAS."
            }
            (None, _) if self.sheet == Some(3) => {
                "ATENÇÃO: AQUI NÃO HÁ RASCUNHO. TROCAR E APAGAR VALEM NA HORA PARA TODOS."
            }
            (None, WORLDS) if self.razing.is_some() => "ESCOLHA O QUE FAZER COM OS PERSONAGENS.",
            (None, WORLDS) => "CRIAR E APAGAR UNIVERSO FICAM NO RASCUNHO ATÉ PUBLICAR.",
            (None, HOME) => "TOQUE EM UM ITEM PARA RESOLVER.",
            (None, LAUNCH) => "NINGUÉM VÊ O PERSONAGEM ANTES DO LANÇAMENTO.",
            (None, BALANCE) => "VALE FORA DO ONLINE.",
            (None, NUMBERS) => "CONTE DE VEZ EM QUANDO PARA VER QUEM CRESCE.",
            (None, HEALTH) => "O QUE PRECISA DA SUA ATENÇÃO.",
            (None, CONTROL) => {
                "OPÇÕES E CATÁLOGO NUNCA FECHAM. NINGUÉM É TIRADO DE UMA LUTA EM ANDAMENTO."
            }
            (None, EVENTS) => "O QUE OS JOGADORES VEEM NA TELA INICIAL.",
            (Some(_), _) => "ESCOLHA O UNIVERSO, OU ESCREVA NA BUSCA O NOME DE UM NOVO.",
            (None, SEND) if self.asking() => {
                "PROCURAR AQUI MOSTRA AS PASTAS SEM SAIR DO JOGO. O OUTRO ABRE UM APP DO CELULAR."
            }
            (None, SEND) => "CONFIRA O QUE ESTÁ MARCADO E TOQUE EM ENVIAR.",
            (None, WAITING) => "AINDA NÃO ENTRARAM NO JOGO: O GITHUB NÃO CONVERTEU OU AINDA VAI.",
            (None, BIN) => "O QUE FOI APAGADO OU TROCADO FICA AQUI ATÉ VOCÊ APAGAR DE VEZ.",
            (None, PUBLISH) => "NADA DISTO VALE PARA OS JOGADORES ANTES DE PUBLICAR.",
            (None, PAST) => "O QUE FOI FEITO NESTE APARELHO, DO MAIS NOVO PARA O MAIS ANTIGO.",
            (None, SAFETY) => "QUEM PODE MEXER NO JOGO E AS CÓPIAS DO QUE VOCÊ DECIDIU.",
            _ if s.converting => "O GITHUB ESTÁ ATUALIZANDO O CATÁLOGO. PODE LEVAR ALGUNS MINUTOS.",
            (None, CHARS) => "TOQUE EM UM LUTADOR. O QUE VOCÊ MUDA FICA NO RASCUNHO ATÉ PUBLICAR.",
            (None, STAGES | SONGS) => "NOME E ESCONDER FICAM NO RASCUNHO. TROCAR E APAGAR VALEM NA HORA.",
            _ => "TOQUE EM UM ITEM. AQUI, TROCAR E APAGAR VALEM NA HORA PARA TODOS.",
        }
        .into()
    }

    fn view(&self, s: &State, changes: &[owner::Change]) -> View {
        match &self.choosing {
            Some(For::Cast) => return self.cast_view(s),
            Some(c) => return self.universe_view(s, c),
            None => {}
        }
        if let Some(c) = &self.clash {
            return self.clash_view(s, c);
        }
        if let Some(f) = &self.framing {
            return self.framing_view(f);
        }
        if let Some(c) = &self.checking {
            return self.check_view(s, c);
        }
        if let Some(id) = &self.trying {
            return self.trying_view(s, id);
        }
        if let Some(p) = &self.painting {
            return self.paint_view(s, p);
        }
        if !self.tuning.is_empty() {
            return self.tune_view(s);
        }
        if let Some(name) = &self.razing {
            return self.raze_view(s, name);
        }
        if let Some((ids, m)) = &self.dating {
            return self.dates_view(s, ids, m);
        }
        if let Some(part) = self.sheet.filter(|_| !self.subject(s).is_empty()) {
            return self.sheet_view(s, part);
        }
        if self.launching.is_some() {
            return self.launch_view(s);
        }
        match self.tab {
            HOME => self.home_view(s, changes.len()),
            LAUNCH => self.launches_view(s),
            BALANCE => self.balance_view(s),
            NUMBERS => self.numbers_view(s),
            WORLDS => self.worlds_view(s),
            SEND if self.homes => self.homes_view(s),
            SEND => {
                let b = admin::get(&self.lib).outbox();
                if self.on_queue(&b) {
                    self.queue_view(s, &b)
                } else {
                    self.send_view(s, &b)
                }
            }
            EVENTS => match self.written() {
                Some(_) if self.trim.is_some() => self.trim_view(),
                Some((_, e)) if self.tagging => tags_view(&e.show),
                Some((_, e)) if e.kind == events::Kind::Show => {
                    let mut v = event_view(&e, self.sure.is_some());
                    if self.making.is_some() {
                        v.acts = vec![btn("CANCELAR", "back")];
                    }
                    v
                }
                Some((_, e)) => event_view(&e, self.sure.is_some()),
                None => self.events_view(),
            },
            CONTROL => control_view(&self.draft.panel.control),
            HEALTH => self.health_view(s),
            BIN => self.bin_view(s),
            PUBLISH => self.publish_view(s, changes),
            PAST => self.past_view(),
            SAFETY => self.safety_view(s),
            _ => self.entry_view(s),
        }
    }

    /// The files on their way, each with how far it is and where it goes.
    fn queue_view(&self, s: &State, b: &Outbox) -> View {
        let hit = self.finds();
        let of = |j: &Job| match j.step {
            Step::Sending => 0,
            Step::Failed(_) => 1,
            Step::Waiting => 2,
            Step::Sent | Step::There => 3,
        };
        let mut jobs: Vec<&Job> = b
            .jobs
            .iter()
            .filter(|j| match self.step {
                1 => j.left(),
                2 => j.arrived(),
                3 => matches!(j.step, Step::Failed(_)),
                _ => true,
            })
            .filter(|j| hit(&j.label) || hit(&j.name))
            .collect();
        // the newest of those that arrived first
        jobs.sort_by_key(|j| (of(j), if j.arrived() { u64::MAX - j.id } else { j.id }));
        let (total, some) = (jobs.len(), jobs.iter().take(SHOWN));
        let mut queue: Vec<Value> = some.map(|j| job_line(s, b, j)).collect();
        if total > SHOWN {
            let text = "USE A BUSCA OU O FILTRO PARA ACHAR UM DELES";
            let mut l = line(&format!("E MAIS {}", total - SHOWN), text, off());
            l["bar"] = json!(0);
            queue.push(l);
        }
        let count = |f: fn(&Job) -> bool| b.jobs.iter().filter(|j| f(j)).count();
        let done = count(Job::arrived);
        let failed = count(|j| matches!(j.step, Step::Failed(_)));
        let left = b.left();
        let (all, sent) = b.bytes();
        let mut facts = vec![format!("{} DE {}", size(sent), size(all))];
        if b.pace >= 1.0 && left > 0 {
            facts[0] += &format!(" · {}/S", size(b.pace as u64));
        }
        if left > 0 {
            facts.push(going(b));
        } else if b.owed {
            facts.push("AVISANDO O CONVERSOR...".into());
        } else if s.converting {
            facts.push("O GITHUB ESTÁ CONVERTENDO".into());
        }
        if failed > 0 {
            facts.push(plural(failed, "FALHOU", "FALHARAM"));
        }
        let mut to: Vec<u64> = Vec::new();
        for j in b.jobs.iter().filter(|j| j.left() && j.release != 0) {
            if !to.contains(&j.release) {
                to.push(j.release);
            }
        }
        if to.is_empty() {
            to.extend(b.jobs.iter().rev().find(|j| j.arrived()).map(|j| j.release));
        }
        for h in s.homes().iter().filter(|h| to.contains(&h.id)) {
            facts.push(format!("{}: {} DE {LIMIT}", h.tag.to_uppercase(), h.used));
        }
        let mut side = idle(&format!("{done} DE {}", b.jobs.len()), "");
        let facts: Vec<Value> = facts.iter().map(|t| json!({ "text": t })).collect();
        side["told"] = json!(facts);
        side["barred"] = json!(true);
        side["bar"] = json!(percent(sent, all));
        let mut acts = Vec::new();
        if b.stuck.is_some() || b.paused && left > 0 {
            acts.push(main("CONTINUAR", "resume"));
        } else if left > 0 {
            acts.push(btn("PAUSAR", "hold"));
        }
        acts.push(btn("ENVIAR MAIS", "more_files"));
        acts.push(btn("DESTINO", "homes"));
        if failed > 0 {
            acts.push(btn("TENTAR FALHAS", "again"));
        }
        if done + failed > 0 {
            acts.push(btn("LIMPAR LISTA", "tidy"));
        }
        if left > 0 {
            let label = self.twice("unsend_all", "TIRAR TUDO", "TIRAR MESMO?");
            acts.push(danger(label, "unsend_all"));
        }
        View {
            empty: if queue.is_empty() { "NADA AQUI" } else { "" },
            queue,
            chips: vec![toggle(
                self.step > 0,
                &format!("VER: {}", STEPS[self.step]),
                "step",
            )],
            side,
            acts,
            ..Default::default()
        }
    }

    /// The releases: how full each is, and which one files go to.
    fn homes_view(&self, s: &State) -> View {
        let b = admin::get(&self.lib).outbox();
        let homes = s.homes();
        let next = places_said(s, &[outbox::plan(&s.rooms(&b), None, 1)[0]]);
        let new = s.next_home().to_uppercase();
        let pick = |on: bool, id: String| {
            let label = if on { "DESTINO" } else { "ENVIAR PARA CÁ" };
            toggle(on, label, &format!("to:{id}"))
        };
        let mut lines = vec![line(
            "AUTOMÁTICO",
            &match next.as_str() {
                "" => format!("TODOS CHEIOS. O PRÓXIMO, {new}, É CRIADO SOZINHO"),
                _ if s.sorts() => "LUTADORES, MAPAS 2D, MAPAS 3D E MÚSICAS: CADA UM NO SEU".into(),
                n => format!("ENCHE UM E PASSA PARA O PRÓXIMO. AGORA: {n}"),
            },
            pick(b.to.is_none(), "auto".into()),
        )];
        for h in &homes {
            let title = format!("{}: {} DE {LIMIT}", h.tag.to_uppercase(), h.used);
            let coming = b.coming(h.id);
            let mut l = if h.ours {
                let room = match h.free().saturating_sub(coming) {
                    0 => "CHEIO".to_string(),
                    n => format!("CABEM MAIS {n}"),
                };
                let mut said = vec![room];
                if coming > 0 {
                    said.push(format!("{coming} A CAMINHO"));
                }
                if h.id == homes[0].id {
                    said.push(format!("{} GUARDADOS PARA O PAINEL", outbox::KEPT));
                }
                line(
                    &title,
                    &said.join(" · "),
                    pick(b.to == Some(h.id), h.id.to_string()),
                )
            } else if h.made() {
                line(
                    &title,
                    "O CONVERSOR PÕE AQUI O QUE O JOGO BAIXA. CHEIO, ELE CRIA O PRÓXIMO SOZINHO",
                    off(),
                )
            } else if h.tag == showcase::HOME {
                line(
                    &title,
                    "SÓ PARA OS VÍDEOS E BANNERS DA TELA INICIAL. NADA MAIS ENTRA AQUI",
                    off(),
                )
            } else {
                line(
                    &title,
                    "O JOGO NÃO LÊ ESTE: O NOME NÃO COMEÇA COM CONTEUDO",
                    off(),
                )
            };
            l["barred"] = json!(true);
            l["bar"] = json!(percent(h.used as u64, LIMIT as u64));
            let full = h.used * 10 >= LIMIT * 9;
            l["full"] = json!(full);
            lines.push(l);
        }
        let sure = self.sure == Some("home");
        if s.showcase().is_none() {
            lines.push(line(
                "VITRINE",
                "UM RELEASE SÓ PARA OS VÍDEOS E BANNERS DA TELA INICIAL",
                btn("CRIAR", "showcase"),
            ));
        }
        View {
            lines,
            side: idle(
                "DESTINO",
                &format!(
                    "PARA ONDE VÃO OS ARQUIVOS QUE VOCÊ ENVIAR. O QUE TROCA OUTRO FICA ONDE O ANTIGO ESTAVA. QUANDO NÃO HÁ MAIS LUGAR, {new} É CRIADO SOZINHO."
                ),
            ),
            acts: vec![
                main("PRONTO", "back"),
                if sure {
                    main(&format!("CRIAR {new}?"), "home")
                } else {
                    btn("CRIAR OUTRO", "home")
                },
            ],
            ..Default::default()
        }
    }

    fn send_view(&self, s: &State, b: &Outbox) -> View {
        let hit = self.finds();
        let mut cards = Vec::new();
        if self.asking() {
            for (what, name, second) in [
                ("folder", "PROCURAR AQUI", "PASTAS E ARQUIVOS"),
                ("files", "OUTRO APP", "SÓ ARQUIVOS"),
            ] {
                let mut card = self.card(what, name, second, "", None, false);
                card["action"] = json!(format!("adm:pick:{what}"));
                cards.push(card);
            }
        }
        for (i, l) in self.files.iter().enumerate().filter(|(_, l)| hit(&l.label)) {
            let what = if l.folder {
                "ABRIR PASTA".to_string()
            } else if l.path.is_dir() {
                let stage = l.name.ends_with(".rgs");
                let what = if stage { "CENÁRIO" } else { "LUTADOR" };
                format!("PASTA DE {what}")
            } else {
                size(l.size)
            };
            let taken = self.over.is_none() && self.old(s, l).is_some();
            let state = if taken { "JÁ EXISTE" } else { "" };
            let mut card = self.card(&i.to_string(), &l.label, &what, state, None, taken);
            card["on"] = json!(self.ticked.contains(&i));
            cards.push(card);
        }
        let files = self.chosen();
        let mut acts = Vec::new();
        match files.as_slice() {
            [] => {}
            [l] if self.over.is_some() => {
                acts.push(main(&format!("TROCAR POR {}", l.label), "send"))
            }
            [_] => acts.push(main("ENVIAR", "send")),
            many => acts.push(main(&format!("ENVIAR {} ITENS", many.len()), "send")),
        }
        if self.over.is_none() && self.files.iter().any(|l| !l.folder) {
            let none = files.is_empty();
            acts.push(btn(if none { "MARCAR TODOS" } else { "DESMARCAR" }, "all"));
        }
        if self.over.is_none() {
            let label = if self.hold {
                "SEGURADO: SIM"
            } else {
                "SEGURADO: NÃO"
            };
            acts.push(toggle(self.hold, label, "holding"));
        }
        acts.push(btn("DESTINO", "homes"));
        if !self.asking() || self.over.is_some() || self.adding {
            acts.push(btn("VOLTAR", "back"));
        }
        if s.bad {
            return View {
                cards,
                side: idle("NÃO FOI", &s.line),
                acts,
                ..Default::default()
            };
        }
        let total: u64 = files.iter().map(|l| l.size).sum();
        let side = match files.as_slice() {
            [] if s.converting => idle(
                "AGUARDE",
                "O GITHUB ESTÁ PREPARANDO O QUE VOCÊ ENVIOU. LEVA ALGUNS MINUTOS, E O AVISO APARECE AQUI E NO REGISTRO.",
            ),
            [] if self.hold => idle(
                "NOVO",
                "ESCOLHA O ARQUIVO. ELE É CONVERTIDO, MAS FICA FORA DO JOGO ATÉ VOCÊ LANÇAR.",
            ),
            [] => idle(
                "ENVIAR",
                "LUTADOR, CENÁRIO OU MÚSICA. DEPOIS DE CONVERTIDO, TODOS RECEBEM. SEGURADO: ESPERA VOCÊ LANÇAR.",
            ),
            [l] => about(&l.label, &size(l.size), ""),
            many => about(&format!("{} ITENS", many.len()), &size(total), ""),
        };
        let mut side = side;
        if !files.is_empty() && s.loaded {
            let to = admin::get(&self.lib).places(s, &self.parcels(s, &files, None));
            let mut said: Vec<String> = Vec::new();
            for h in s.homes() {
                let n = to.iter().filter(|t| **t == Some(h.id)).count();
                if n > 0 {
                    let will = h.used + b.coming(h.id) + n;
                    said.push(format!(
                        "{n} EM {} ({will} DE {LIMIT})",
                        h.tag.to_uppercase()
                    ));
                }
            }
            let lost = to.iter().filter(|t| t.is_none()).count();
            if lost > 0 {
                said.push(format!("{lost} EM {} (NOVO)", s.next_home().to_uppercase()));
            }
            side["listed"] = json!(true);
            let list: Vec<Value> = said.iter().take(3).map(|t| json!({ "text": t })).collect();
            side["list"] = json!(list);
        }
        View {
            cards,
            side,
            acts,
            ..Default::default()
        }
    }

    /// The four values of the fighters being tuned.
    fn tune_view(&self, s: &State) -> View {
        let p = &self.draft.panel;
        let of = |id: &String| p.fighter(id).map(|f| f.tune).unwrap_or_default();
        let all: Vec<tune::Tune> = self.tuning.iter().map(of).collect();
        let note = |part: &str| match part {
            "life" => "MAIS VIDA AGUENTA MAIS GOLPES",
            "attack" => "TODO GOLPE DELE TIRA MAIS OU MENOS",
            "defence" => "MAIS DEFESA PERDE MENOS POR GOLPE",
            _ => "O TAMANHO DA BARRA DE ESPECIAL",
        };
        let lines = tune::PARTS.iter().map(|(part, name)| {
            let vals = all.iter().map(|t| t.get(part));
            let (low, high) = (vals.clone().min().unwrap_or(100), vals.max().unwrap_or(100));
            let now = if low == high {
                format!("{low}%")
            } else {
                format!("{low}% A {high}%")
            };
            let step = tune::STEP;
            let up = if high < *tune::RANGE.end() {
                btn(&format!("MAIS {step}%"), &format!("more:{part}"))
            } else {
                off()
            };
            let mut l = line(&format!("{name}: {now}"), note(part), up);
            l["wide"] = json!(false);
            if low > *tune::RANGE.start() {
                l["c"] = btn(&format!("MENOS {step}%"), &format!("less:{part}"));
            }
            l
        });
        let who: Vec<Entry> = fighters(s)
            .filter(|e| self.tuning.contains(&e.id))
            .cloned()
            .collect();
        let all_worlds = self.worlds(s);
        let mut acts = vec![main("PRONTO", "back")];
        if all.iter().any(|t| !t.is_normal()) {
            acts.push(btn("VOLTAR A 100%", "even"));
        }
        View {
            lines: lines.collect(),
            side: self.entry_side(s, &all_worlds, &who),
            acts,
            ..Default::default()
        }
    }

    /// The installed fighters the check found broken.
    fn unwell(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for e in self.lib.chars() {
            let state = crate::prepare::get().and_then(|p| p.state(false, &e.id));
            match state {
                Some(crate::prepare::State::Ready(r)) => {
                    let Some(v) = r.1.verify.filter(|v| v.is_broken()) else {
                        continue;
                    };
                    let why = v.issues.first().cloned().unwrap_or_default();
                    out.push((r.1.display_name.clone(), why));
                }
                Some(crate::prepare::State::Failed(why)) => out.push((e.id.clone(), why)),
                _ => {}
            }
        }
        out
    }

    fn health_view(&self, s: &State) -> View {
        let all = self.worlds(s);
        let mut lines = Vec::new();
        let ran = match &s.ran {
            _ if s.converting => ("CONVERTENDO AGORA".to_string(), String::new()),
            Some((end, at)) => {
                let how = match end.as_str() {
                    "success" => "FUNCIONANDO",
                    "" => "SEM RESPOSTA",
                    _ => "A ÚLTIMA VEZ FALHOU",
                };
                (how.to_string(), when_of(at))
            }
            None => ("NÃO DEU PARA SABER".to_string(), String::new()),
        };
        let mut line_of = |title: String, text: &str, b: Value| lines.push(line(&title, text, b));
        line_of(
            format!("CONVERSOR: {}", ran.0),
            &if ran.1.is_empty() {
                "TRANSFORMA O QUE VOCÊ ENVIA EM LUTADOR DO JOGO".to_string()
            } else {
                format!("ÚLTIMA VEZ EM {}", ran.1)
            },
            off(),
        );
        let waits = |bad: bool| {
            let these = s.entries.iter().filter(|e| e.kind.is_none());
            these
                .filter(|e| e.error.is_some() == bad)
                .collect::<Vec<_>>()
        };
        let see = |go: bool, to: &str| if go { btn("VER", to) } else { off() };
        let refused = waits(true);
        let names = |v: &[&Entry]| {
            v.iter()
                .map(|e| e.name.clone())
                .collect::<Vec<_>>()
                .join(", ")
        };
        line_of(
            format!("RECUSADOS PELO CONVERSOR: {}", refused.len()),
            &if refused.is_empty() {
                "NENHUM".into()
            } else {
                names(&refused)
            },
            see(!refused.is_empty(), &format!("tab:{WAITING}")),
        );
        let lost = fighters(s).filter(|e| world(&all, e) == OTHERS).count();
        line_of(
            format!("LUTADORES SEM UNIVERSO: {lost}"),
            "FICAM EM OUTROS, NO FIM DA SELEÇÃO",
            see(lost > 0, "lost_ones"),
        );
        let bare: Vec<&Entry> = fighters(s).filter(|e| self.bare(e)).collect();
        line_of(
            format!("LUTADORES SEM IMAGEM: {}", bare.len()),
            &if bare.is_empty() {
                "NENHUM".into()
            } else {
                names(&bare)
            },
            see(!bare.is_empty(), "sieve:bare"),
        );
        let twice = twins(s);
        line_of(
            format!("NOMES REPETIDOS: {}", twice.len()),
            &if twice.is_empty() {
                "NENHUM".into()
            } else {
                twice.join(", ")
            },
            see(!twice.is_empty(), "sieve:twins"),
        );
        let (sick, why): (Vec<&String>, Vec<&String>) =
            self.sick.iter().map(|x| (&x.0, &x.1)).unzip();
        let first = sick.iter().zip(&why).map(|(n, w)| format!("{n}: {w}"));
        line_of(
            format!("COM ERRO NESTE APARELHO: {}", sick.len()),
            &if sick.is_empty() {
                "TODOS OS INSTALADOS AQUI FUNCIONAM".into()
            } else {
                first.collect::<Vec<_>>().join(" / ")
            },
            off(),
        );
        // the files: each once
        let mut files: Vec<&Asset> = s.assets.iter().collect();
        files.sort_by_key(|a| std::cmp::Reverse(a.size));
        let total: u64 = files.iter().map(|a| a.size).sum();
        let big: Vec<String> = files
            .iter()
            .take(3)
            .map(|a| format!("{} {}", a.name, size(a.size)))
            .collect();
        line_of(
            format!("ARQUIVOS: {} EM {}", size(total), files.len()),
            &format!("MAIORES: {}", big.join(", ")),
            off(),
        );
        let bin: u64 = s.gone.iter().map(|a| a.size).sum();
        line_of(
            if s.gone.is_empty() {
                "LIXEIRA VAZIA".into()
            } else {
                format!("LIXEIRA: {} EM {}", size(bin), s.gone.len())
            },
            "O QUE FOI APAGADO OU TROCADO OCUPA LUGAR ATÉ VOCÊ ESVAZIAR",
            see(!s.gone.is_empty(), &format!("tab:{BIN}")),
        );
        // GitHub holds a thousand files a release
        let homes = s.homes();
        let read = |h: &&admin::Home| h.ours || h.made();
        let used: Vec<String> = homes
            .iter()
            .filter(read)
            .map(|h| format!("{} {}", h.tag.to_uppercase(), h.used))
            .collect();
        line_of(
            format!("RELEASES: CABEM {LIMIT} EM CADA"),
            &used.join(" · "),
            see(true, "homes"),
        );
        for (when, why) in &self.ends {
            line_of(format!("O JOGO FECHOU EM {when}"), why, off());
        }
        let care = refused.len() + twice.len() + bare.len() + sick.len();
        View {
            lines,
            side: if care == 0 {
                idle("TUDO CERTO", "NADA PRECISA DE VOCÊ AGORA.")
            } else {
                about(
                    &plural(care, "PONTO", "PONTOS"),
                    "PARA OLHAR",
                    "RECUSADOS, SEM IMAGEM, REPETIDOS OU COM ERRO NESTE APARELHO.",
                )
            },
            ..Default::default()
        }
    }

    /// Where in a video the clip begins, and how long it is.
    fn trim_view(&self) -> View {
        let Some(t) = &self.trim else {
            return View::default();
        };
        let clock = |s: u32| format!("{}:{:02}", s / 60, s % 60);
        let whole = t.info.seconds.ceil() as u32;
        let end = (t.from + t.len).min(whole);
        let step = |label: &str, by: i32| btn(label, &format!("trim:from:{by}"));
        let mut from = line("COMEÇA EM", &clock(t.from), step("+ 5 S", 5));
        from["c"] = step("- 5 S", -5);
        let mut fine = line("AJUSTE FINO", "DE UM EM UM SEGUNDO", step("+ 1 S", 1));
        fine["c"] = step("- 1 S", -1);
        let mut lines = vec![from, fine];
        let pick = |on: bool, label: &str, len: u32| toggle(on, label, &format!("trim:len:{len}"));
        let some = |n: u32| pick(t.len == n && !t.all(), &format!("{n} SEGUNDOS"), n);
        let all = if whole > rugen_video::LONGEST {
            pick(
                t.len == rugen_video::LONGEST,
                "3 MINUTOS",
                rugen_video::LONGEST,
            )
        } else {
            pick(t.all(), "INTEIRO", 0)
        };
        let mut len = line(
            "DURAÇÃO",
            &format!("VAI ATÉ {} DE {}", clock(end), clock(whole)),
            all,
        );
        len["c"] = some(LENGTHS[2]);
        lines.push(len);
        let mut short = line("MAIS CURTO", "BAIXA MAIS RÁPIDO", some(LENGTHS[1]));
        short["c"] = some(LENGTHS[0]);
        lines.push(short);
        // (what [`rugen_video`] writes, more or less)
        let mb = (f64::from(end - t.from) * 0.25).min(42.0);
        View {
            lines,
            side: idle(
                "VÍDEO",
                &format!(
                    "CADA JOGADOR BAIXA ISTO UMA VEZ, ANTES DE VER: PERTO DE {} MB. O LIMITE É DE 3 MINUTOS.",
                    (mb.ceil() as u32).max(1)
                ),
            ),
            acts: vec![main("PREPARAR", "film"), btn("CANCELAR", "back")],
            ..Default::default()
        }
    }

    fn events_view(&self) -> View {
        let now = rugen_fair::trust::now();
        let mut all: Vec<(&String, &Event)> = self.draft.panel.events.iter().collect();
        all.sort_by_key(|(_, e)| (e.when(now) == When::Over, std::cmp::Reverse(e.from)));
        let lines: Vec<Value> = all
            .into_iter()
            .map(|(id, e)| {
                let state = match (e.whole(), e.when(now)) {
                    (false, _) => "INCOMPLETO",
                    (_, When::Ahead) => "AGENDADO",
                    (_, When::On) => "NO AR",
                    (_, When::Over) => "TERMINOU",
                };
                let mut said = vec![state.to_string()];
                if e.show.pinned {
                    said.push("FIXA".into());
                }
                said.extend(e.show.media.as_ref().map(Media::said));
                said.push(dates(e));
                line(
                    &owner::event_name(e),
                    &said.join(" · "),
                    btn("MUDAR", &format!("event:{id}")),
                )
            })
            .collect();
        View {
            empty: if lines.is_empty() {
                "NENHUM AVISO OU EVENTO"
            } else {
                ""
            },
            lines,
            side: idle(
                "EVENTOS",
                "VITRINE É O VÍDEO OU BANNER GRANDE. EVENTO TEM DATA E DÁ SELO AOS LUTADORES. AVISO É SÓ TEXTO.",
            ),
            acts: vec![
                main("NOVA VITRINE", "event:show"),
                btn("NOVO EVENTO", "event:event"),
                btn("NOVO AVISO", "event:notice"),
                btn("DA SEMANA", "event:week"),
            ],
            ..Default::default()
        }
    }

    /// The fighters to put in an event: a tap puts one in or out.
    fn cast_view(&self, s: &State) -> View {
        let all = self.worlds(s);
        let hit = self.finds();
        let event = self.written().map(|x| x.1).unwrap_or_default();
        let mut cards = Vec::new();
        let mut them = Vec::new();
        for e in fighters(s) {
            let k = id_key(&e.id);
            let f = self.draft.panel.fighter(&e.id);
            let name = f.and_then(|f| f.name.as_ref()).unwrap_or(&e.name);
            let world = world(&all, e);
            if !hit(name) && !hit(&e.id) && !hit(&world) {
                continue;
            }
            let other = self.only.as_ref().is_some_and(|o| *o != world);
            if other && self.query.trim().is_empty() {
                continue;
            }
            let mut card = self.card(&k, name, &world, "", self.face(e), false);
            let on = event.fighters.contains(&k);
            card["on"] = json!(on);
            cards.push(card);
            them.push(e);
        }
        // (each form can be in it or not: a card each)
        let shelves = if self.query.trim().is_empty() {
            self.shelve(&all, &them, &cards, false)
        } else {
            Vec::new()
        };
        let names: Vec<String> = event.fighters.iter().map(|k| events::name(k)).collect();
        let n = plural(names.len(), "LUTADOR", "LUTADORES");
        View {
            shelves,
            cards,
            side: about(&n, "NO EVENTO", &names.join(", ")),
            acts: vec![main("PRONTO", "back")],
            ..Default::default()
        }
    }

    fn bin_view(&self, s: &State) -> View {
        let hit = self.finds();
        let mut cards = Vec::new();
        for a in &s.gone {
            let name = admin::was(&a.name);
            if hit(&name) {
                let back = s.assets.iter().any(|x| x.name.eq_ignore_ascii_case(&name));
                let state = if back {
                    "HÁ OUTRO NO LUGAR"
                } else {
                    "FORA DO JOGO"
                };
                let id = a.id.to_string();
                cards.push(self.card(&id, &name, &size(a.size), state, None, !back));
            }
        }
        let n = self.picked.len();
        let mut acts = Vec::new();
        if n > 0 {
            acts.push(main("TRAZER DE VOLTA", "unbin"));
            acts.push(danger(
                self.twice("empty", "APAGAR DE VEZ", "DE VEZ MESMO?"),
                "empty",
            ));
        }
        let some = s
            .gone
            .iter()
            .filter(|a| self.picked.contains(&a.id.to_string()));
        let some: Vec<&Asset> = some.collect();
        let side = match some.as_slice() {
            [] => idle(
                "LIXEIRA",
                "MARQUE UM ARQUIVO PARA TRAZER DE VOLTA OU APAGAR DE VEZ.",
            ),
            [a] => about(&admin::was(&a.name), &size(a.size), ""),
            many => {
                let total = many.iter().map(|a| a.size).sum();
                about(&plural(many.len(), "ARQUIVO", "ARQUIVOS"), &size(total), "")
            }
        };
        View {
            empty: if cards.is_empty() {
                "A LIXEIRA ESTÁ VAZIA"
            } else {
                ""
            },
            chips: self.mark_chips(!s.gone.is_empty()),
            cards,
            side,
            acts,
            ..Default::default()
        }
    }

    fn publish_view(&self, s: &State, changes: &[owner::Change]) -> View {
        let lines = changes
            .iter()
            .map(|c| {
                let (title, text) = match c.what.starts_with(owner::LISTS) {
                    true => match c.line.split_once(": ") {
                        Some((t, x)) => (t.to_string(), x.to_string()),
                        None => (c.line.clone(), String::new()),
                    },
                    false => {
                        let e = fighters(s).find(|e| id_key(&e.id) == c.what);
                        let name = e.map_or(c.what.clone(), |e| e.name.clone());
                        (name.to_uppercase(), c.line.clone())
                    }
                };
                line(&title, &text, btn("DESFAZER", &format!("undo:{}", c.what)))
            })
            .collect::<Vec<_>>();
        let mut acts = Vec::new();
        if (s.resign || !changes.is_empty()) && !self.leaving {
            let publish = self.twice("publish", "PUBLICAR", "PUBLICAR MESMO?");
            acts.push(main(publish, "publish"));
        }
        if !changes.is_empty() && !self.leaving {
            acts.push(btn("PRÉVIA NO JOGO", "preview"));
            let drop = self.twice("drop", "DESCARTAR TUDO", "DESCARTAR MESMO?");
            acts.push(danger(drop, "drop"));
        }
        let side = match &s.live {
            _ if !changes.is_empty() => about(
                &plural(changes.len(), "MUDANÇA", "MUDANÇAS"),
                "NO RASCUNHO",
                "OS JOGADORES RECEBEM QUANDO ABRIREM O JOGO, SEM BAIXAR UM APK NOVO.",
            ),
            Some(_) if s.resign => about("PUBLICAR DE NOVO", "NADA NO RASCUNHO", AGAIN),
            Some(p) => about(
                "EM DIA",
                &format!("PUBLICAÇÃO {} · {}", p.serial, owner::say_when(p.when)),
                "",
            ),
            None => idle(
                "PUBLICAR",
                "O QUE VOCÊ MUDAR EM LUTADORES APARECE AQUI ANTES DE VALER.",
            ),
        };
        View {
            empty: if lines.is_empty() {
                "NADA NO RASCUNHO"
            } else {
                ""
            },
            lines,
            side,
            acts,
            ..Default::default()
        }
    }

    fn past_view(&self) -> View {
        let all = owner::past(&self.lib);
        let lines: Vec<Value> = all
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let when = owner::say_when(p.when);
                match &p.before {
                    Some(_) => line(
                        &format!(
                            "PUBLICAÇÃO {} · {when} · {}",
                            p.serial,
                            plural(p.lines.len(), "MUDANÇA", "MUDANÇAS")
                        ),
                        &p.lines.join(" / "),
                        btn("VOLTAR PARA ANTES", &format!("before:{i}")),
                    ),
                    None => line(&p.lines.join(" / "), &when, off()),
                }
            })
            .collect();
        View {
            empty: if lines.is_empty() {
                "NADA FOI FEITO AINDA"
            } else {
                ""
            },
            lines,
            side: idle(
                "REGISTRO",
                "VOLTAR PARA ANTES DESFAZ AQUELA PUBLICAÇÃO E AS QUE VIERAM DEPOIS. VIRA RASCUNHO: SÓ VALE QUANDO VOCÊ PUBLICAR. ARQUIVO APAGADO VOLTA PELA LIXEIRA.",
            ),
            ..Default::default()
        }
    }

    fn safety_view(&self, s: &State) -> View {
        if self.steps {
            return steps_view();
        }
        let key = admin::own_key(&self.lib);
        let known = key.as_ref().is_some_and(crate::panel::in_build);
        let mut lines = vec![match (&key, known) {
            (Some(k), true) => line(
                "ASSINATURA: ESTE JOGO JÁ CONHECE ESTE APARELHO",
                &k.hex(),
                btn("COPIAR CÓDIGO", "code"),
            ),
            (Some(k), false) => line(
                "ASSINATURA: FALTA O JOGO CONHECER ESTE APARELHO",
                &k.hex(),
                main("COPIAR CÓDIGO", "code"),
            ),
            (None, _) => line(
                "ASSINATURA: AINDA NÃO FOI CRIADA",
                "O JOGO SÓ ACEITA O QUE ESTE APARELHO ASSINAR",
                main("CRIAR E COPIAR", "code"),
            ),
        }];
        lines.push(line(
            "OUTRO APARELHO",
            "COMO PUBLICAR TAMBÉM DE UM CELULAR NOVO",
            btn("VER PASSOS", "steps"),
        ));
        if owner::has_pin(&self.lib) {
            let mut l = line(
                "PIN LIGADO",
                "PEDIDO SEMPRE QUE O MODO ADM ABRIR",
                btn("TROCAR", "pin"),
            );
            l["c"] = danger(self.twice("nopin", "TIRAR", "MESMO?"), "nopin");
            lines.push(l);
        } else {
            lines.push(line(
                "SEM PIN",
                "QUEM PEGAR SEU CELULAR ENTRA AQUI",
                main("CRIAR PIN", "pin"),
            ));
        }
        lines.push(line(
            "CÓPIA DE SEGURANÇA",
            "GUARDA O QUE ESTÁ PUBLICADO NA PASTA DO JOGO",
            if s.loaded {
                btn("FAZER CÓPIA", "copy")
            } else {
                off()
            },
        ));
        for (i, (_, c)) in owner::copies(&self.lib).iter().enumerate() {
            let what = [
                format!("PUBLICAÇÃO {}", c.panel.serial),
                plural(
                    c.panel.fighters.len(),
                    "LUTADOR MUDADO",
                    "LUTADORES MUDADOS",
                ),
                plural(c.files.len(), "ARQUIVO NA LISTA", "ARQUIVOS NA LISTA"),
            ];
            lines.push(line(
                &format!("CÓPIA DE {}", owner::say_when(c.when)),
                &what.join(" · "),
                btn("RESTAURAR", &format!("restore:{i}")),
            ));
        }
        let mut l = line("CHAVE DO GITHUB", "GUARDADA SÓ NESTE APARELHO", off());
        l["b"] = danger(
            self.twice("forget", "SAIR DA CHAVE", "SAIR MESMO?"),
            "forget",
        );
        lines.push(l);
        View {
            lines,
            side: idle(
                "SEGURANÇA",
                "O CÓDIGO COPIADO É PÚBLICO E PODE SER ENVIADO. A CHAVE DO GITHUB E O PIN NUNCA SAEM DAQUI: NÃO MANDE PARA NINGUÉM.",
            ),
            ..Default::default()
        }
    }

    /// What the search says of a text.
    fn finds(&self) -> impl Fn(&str) -> bool + use<> {
        let q = self.query.trim().to_lowercase();
        move |t: &str| q.is_empty() || t.to_lowercase().contains(&q)
    }

    fn mark_chips(&self, some: bool) -> Vec<Value> {
        if !some {
            return Vec::new();
        }
        let all = if self.many && !self.picked.is_empty() {
            "MARCAR TUDO / NADA"
        } else {
            "MARCAR TUDO"
        };
        vec![toggle(self.many, "MARCAR VÁRIOS", "many"), btn(all, "all")]
    }

    fn card(
        &self,
        id: &str,
        name: &str,
        second: &str,
        state: &str,
        face: Option<String>,
        alert: bool,
    ) -> Value {
        let on = self.picked.iter().any(|p| p == id);
        json!({
            "name": name.to_uppercase(),
            "second": second,
            "state": state,
            "alert": alert,
            "calm": !alert,
            "face": face.clone().unwrap_or_default(),
            "has_face": face.is_some(),
            "no_face": face.is_none(),
            "initial": name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()),
            "on": on,
            "action": format!("adm:sel:{id}"),
        })
    }

    /// The entries of this tab that the search and the chips let through, with
    /// the universe of each fighter.
    fn listed<'a>(&self, s: &'a State, all: &Universes) -> Vec<(&'a Entry, String)> {
        let kind = TABS[self.tab].1;
        let hit = self.finds();
        let none = Fighter::default();
        let live = s.live.clone().unwrap_or_default();
        let mut out = Vec::new();
        for e in s.entries.iter().filter(|e| e.kind == kind) {
            let mut world_name = String::new();
            let mut name = None;
            if kind == Some(Kind::Char) {
                world_name = world(all, e);
                if self.only.as_ref().is_some_and(|o| *o != world_name) {
                    continue;
                }
                let f = self.draft.panel.fighter(&e.id).unwrap_or(&none);
                let was = live.fighter(&e.id).unwrap_or(&none);
                let tuned = !f.tune.is_normal();
                let marks = [
                    true,
                    f.hidden,
                    f.paused,
                    f.boss,
                    f.new,
                    f.star,
                    tuned,
                    f != was,
                ];
                let sieved = self.sieve.as_ref();
                if !marks[self.mark] || sieved.is_some_and(|x| !x.1.contains(&entry_key(e))) {
                    continue;
                }
                name = f.name.as_ref();
            } else if let Some(k) = kind {
                name = self
                    .draft
                    .panel
                    .thing(k, &e.id)
                    .and_then(|t| t.name.as_ref());
            }
            let shown = name.is_some_and(|n| hit(n));
            if shown || hit(&e.name) || hit(&e.id) || !world_name.is_empty() && hit(&world_name) {
                out.push((e, world_name));
            }
        }
        out
    }

    /// The keys of the cards on show.
    fn shown(&self, s: &State) -> Vec<String> {
        if self.tab == BIN {
            let hit = self.finds();
            let some = s.gone.iter().filter(|a| hit(&admin::was(&a.name)));
            return some.map(|a| a.id.to_string()).collect();
        }
        let all = self.worlds(s);
        let some = self.listed(s, &all);
        some.iter().map(|(e, _)| entry_key(e)).collect()
    }

    fn face(&self, e: &Entry) -> Option<String> {
        if let Some(own) = self.art_of(&e.id) {
            return Some(own.display().to_string());
        }
        let c = crate::catalog::get()?;
        let face = e.face.as_ref().filter(|f| c.has_face(f))?;
        Some(c.dir().join(face).display().to_string())
    }

    /// Fighters on shelves, like the CHARACTER SELECT's. `cards[i]` is the card
    /// of `them[i]`; `stacked`: forms share one.
    fn shelve(
        &self,
        all: &Universes,
        them: &[&Entry],
        cards: &[Value],
        stacked: bool,
    ) -> Vec<Value> {
        let here: HashSet<String> = crate::catalog::get()
            .map(|c| c.list(Kind::Char))
            .unwrap_or_default()
            .iter()
            .filter(|r| r.1)
            .map(|r| r.0.id.clone())
            .collect();
        let p = &self.draft.panel;
        let names: Vec<&str> = them
            .iter()
            .map(|e| {
                p.fighter(&e.id)
                    .and_then(|f| f.name.as_ref())
                    .unwrap_or(&e.name)
            })
            .map(String::as_str)
            .collect();
        let ones: Vec<shelves::One> = them
            .iter()
            .zip(&names)
            .map(|(e, name)| shelves::One {
                id: &e.id,
                name,
                world: world_at(all, e),
                place: p.place(&e.id),
                away: !here.contains(&e.id),
            })
            .collect();
        let forms = stacked.then(|| Variants::of_panel(p));
        let alone = self.only.is_some();
        shelves::rows(&ones, forms.as_ref(), all.others(), alone, self.rail)
            .into_iter()
            .map(|r| {
                let name = all.names.get(r.world).map_or(OTHERS, String::as_str);
                let row: Vec<Value> = r
                    .cards
                    .iter()
                    .map(|deck| {
                        let shows = self.form.get(&them[deck[0]].id);
                        let i =
                            shelves::front(deck, |i| shows == Some(&them[i].id), |i| !ones[i].away);
                        let mut card = cards[i].clone();
                        if deck.len() > 1 {
                            let on = deck.iter().any(|&i| cards[i]["on"] == true);
                            card["on"] = json!(on);
                            card["stacked"] = json!(true);
                            card["forms"] = json!(deck.len().to_string());
                            if self.many {
                                card["action"] = json!(format!("adm:deck:{}", entry_key(them[i])));
                            }
                        }
                        card
                    })
                    .collect();
                json!({
                    "named": r.named, "world": name, "alone": alone,
                    "count": r.count, "press": format!("adm:world:{name}"), "cards": row,
                })
            })
            .collect()
    }

    /// The forms of the card tapped last, for the strip beside the picture.
    fn strip(&self, s: &State) -> Vec<Value> {
        let deck = self.looked.as_ref().map(|k| self.deck(s, k));
        let deck = deck.filter(|d| d.len() > 1).unwrap_or_default();
        let form = |e: &Entry| {
            let face = self.face(e);
            json!({
                "face": face.clone().unwrap_or_default(),
                "has_face": face.is_some(),
                "initial": initial(&e.name),
                "on": self.picked.contains(&entry_key(e)),
                "action": format!("adm:form:{}", entry_key(e)),
            })
        };
        deck.iter().map(form).collect()
    }

    /// The fighters kept apart. They are not of the content repository:
    /// nothing here changes them.
    fn apart_view(&self) -> View {
        let Some(c) = crate::catalog::get() else {
            return View::default();
        };
        let all = c.list_extras();
        let q = self.query.trim().to_lowercase();
        let q = crate::catalog::extra_filter(&q);
        let hit = |t: &str| t.to_lowercase().contains(q);
        let face = |i: &crate::catalog::Item| c.face_path(i).map(|p| p.display().to_string());
        let hits = all
            .iter()
            .filter(|(i, ..)| hit(&i.name) || hit(&i.id) || hit(&i.author));
        let cards: Vec<Value> = hits
            .map(|(i, ..)| self.card(&i.id, &i.name, &i.author, "", face(i), false))
            .collect();
        let name = crate::catalog::EXTRAS_NAME;
        let marked = self.picked.first();
        let marked = marked.and_then(|id| all.iter().find(|r| r.0.id == *id));
        let side = match marked {
            Some((i, here, _)) => {
                let mut v = about(&i.name, name, "");
                let by = format!("POR {}", i.author.to_uppercase());
                let file = format!("{} · {}", i.file, size(i.size)).to_uppercase();
                let place = if *here {
                    "NESTE APARELHO"
                } else {
                    "SÓ PARA BAIXAR"
                };
                v["list"] = json!([
                    { "text": by }, { "text": file }, { "text": place }, { "text": "SÓ PARA JOGAR OFFLINE" }
                ]);
                v["listed"] = json!(true);
                let face = face(i);
                v["portrait"] = json!(face.is_some());
                v["pictured"] = json!(face.is_some());
                v["initial"] = json!(initial(&i.name));
                v["face"] = json!(face.unwrap_or_default());
                v
            }
            None => idle(
                name,
                "SÓ PARA VER: ESTES FICAM EM OUTRO REPOSITÓRIO E SÓ APARECEM PARA QUEM BUSCA JUMP FORCE.",
            ),
        };
        View {
            empty: match (cards.is_empty(), all.is_empty()) {
                (true, true) => c.extras_notice(),
                (true, false) => "NADA AQUI",
                _ => "",
            },
            chips: vec![toggle(true, "SAIR DA LISTA", "leave")],
            cards,
            side,
            ..Default::default()
        }
    }

    fn entry_view(&self, s: &State) -> View {
        if self.apart {
            return self.apart_view();
        }
        let all = self.worlds(s);
        let none = Fighter::default();
        let live = s.live.clone().unwrap_or_default();
        let fighter_tab = self.tab == CHARS;
        let mut cards = Vec::new();
        let listed = self.listed(s, &all);
        for (e, world) in &listed {
            let state = match (&e.kind, &e.error) {
                (None, Some(err)) => plainly(err),
                (None, None) => "ESPERANDO O GITHUB".into(),
                _ => size(e.asset.size),
            };
            let f = self.draft.panel.fighter(&e.id).unwrap_or(&none);
            let f = if fighter_tab { f } else { &none };
            let name = &self.name_of(e);
            let second = if fighter_tab { world } else { &state };
            let mut card = self.card(
                &entry_key(e),
                name,
                second,
                if fighter_tab { "" } else { &state },
                self.face(e),
                e.kind.is_none(),
            );
            if fighter_tab {
                let place = self.draft.panel.place(&e.id);
                card["waits"] = json!(e.held);
                card["hidden"] = json!(f.hidden);
                card["paused"] = json!(f.paused);
                card["boss"] = json!(f.boss);
                card["new"] = json!(f.new);
                card["star"] = json!(f.star);
                card["tuned"] = json!(!f.tune.is_normal());
                card["faded"] = json!(f.hidden || f.paused || e.held);
                card["placed"] = json!(place != usize::MAX);
                card["place"] = json!(place.wrapping_add(1).to_string());
                card["changed"] = json!(f != live.fighter(&e.id).unwrap_or(&none));
            } else if let Some(k) = e.kind {
                let gone = self.draft.panel.thing(k, &e.id).is_some_and(|t| t.hidden);
                card["hidden"] = json!(gone);
                card["faded"] = json!(gone);
                let was = live.thing(k, &e.id);
                card["changed"] = json!(self.draft.panel.thing(k, &e.id) != was);
            }
            cards.push(card);
        }
        let mut chips = self.mark_chips(!s.entries.is_empty());
        if fighter_tab {
            chips.push(toggle(
                self.only.is_some(),
                &format!("UNIVERSO: {}", self.only.as_deref().unwrap_or("TODOS")),
                "filter",
            ));
            match &self.sieve {
                Some((label, _)) => chips.push(toggle(true, &format!("SÓ {label}"), "unsieve")),
                None => {
                    let label = format!("VER: {}", MARKS[self.mark]);
                    chips.push(toggle(self.mark > 0, &label, "mark"));
                }
            }
            chips.push(btn("ORDEM DOS UNIVERSOS", "order"));
        }
        let marked = self.marked(s);
        // (what a search finds is one list, as in the select)
        let on_shelves = fighter_tab && self.query.trim().is_empty();
        let shelves = if on_shelves {
            let them: Vec<&Entry> = listed.iter().map(|x| x.0).collect();
            self.shelve(&all, &them, &cards, true)
        } else {
            Vec::new()
        };
        let mut side = self.entry_side(s, &all, &marked);
        if fighter_tab && !marked.is_empty() {
            let strip = self.strip(s);
            side["formed"] = json!(!strip.is_empty());
            side["forms"] = json!(strip);
        }
        View {
            shelves,
            empty: match (cards.is_empty(), s.loaded) {
                (true, true) => "NADA AQUI",
                (true, false) => "CARREGANDO...",
                _ => "",
            },
            cards,
            chips,
            side,
            acts: self.entry_acts(&marked),
            ..Default::default()
        }
    }

    fn entry_side(&self, s: &State, all: &Universes, marked: &[Entry]) -> Value {
        let e = match marked {
            [] => {
                return idle(
                    TABS[self.tab].0,
                    "TOQUE EM UM ITEM PARA VER O QUE DÁ PARA FAZER. MARCAR VÁRIOS MUDA MUITOS DE UMA VEZ.",
                );
            }
            [e] => e,
            many => {
                let names: Vec<String> = many.iter().map(|e| e.name.to_uppercase()).collect();
                let mut v = about(
                    &plural(many.len(), "MARCADO", "MARCADOS"),
                    "",
                    &names.join(", "),
                );
                let face = many.iter().find_map(|e| self.face(e));
                v["portrait"] = json!(face.is_some());
                v["pictured"] = json!(face.is_some());
                v["face"] = json!(face.unwrap_or_default());
                return v;
            }
        };
        let f = self.draft.panel.fighter(&e.id).cloned().unwrap_or_default();
        let char = e.kind == Some(Kind::Char);
        let mut facts = vec![format!("{} · {}", e.asset.name, size(e.asset.size))];
        let mut more = Vec::new();
        if let Some(err) = &e.error {
            facts = vec![plainly(err), err.clone()];
        }
        if char {
            let by = f.author.clone().unwrap_or_else(|| author(&e.id));
            if !by.is_empty() {
                facts.insert(0, format!("POR {by}"));
            }
            if f.name.is_some() {
                more.push(format!("ERA {}", e.name));
            }
            let forms = self.card_of(s, &e.id).len();
            if !f.tune.is_normal() {
                more.push(f.tune.said());
            }
            if !f.paint.is_empty() {
                more.push(format!("ELEMENTOS: {}", f.paint.said()));
            }
            if forms > 1 {
                more.push(format!("CARD COM MAIS {}", forms - 1));
            }
        }
        if e.shared > 1 {
            more.push(format!("ARQUIVO COM {} LUTADORES", e.shared));
        }
        if !more.is_empty() {
            facts.push(more.join(" · "));
        }
        let second = if char { world(all, e) } else { String::new() };
        let mut v = about(&self.name_of(e), &second, "");
        let list = facts.iter().map(|f| json!({ "text": f.to_uppercase() }));
        v["list"] = list.collect();
        v["listed"] = json!(true);
        // (the owner's picture, as it will be once it is published)
        let own = self.art_of(&e.id).map(|p| p.display().to_string());
        let whole = own.is_none() && self.art.is_some();
        let face = own.or_else(|| self.art.clone()).or_else(|| self.face(e));
        v["whole"] = json!(whole);
        v["portrait"] = json!(!whole && face.is_some());
        v["initial"] = json!(initial(&e.name));
        v["pictured"] = json!(face.is_some());
        v["face"] = json!(face.unwrap_or_default());
        v
    }

    fn entry_acts(&self, marked: &[Entry]) -> Vec<Value> {
        if marked.is_empty() {
            return Vec::new();
        }
        if self.tab != WAITING {
            return self.quick_acts(marked);
        }
        // (nothing can be said of a file that is nothing yet)
        let one = marked.len() == 1;
        let ask = if self.sure == Some("delete") {
            "APAGAR MESMO?"
        } else {
            "APAGAR"
        };
        vec![
            if one {
                btn("TROCAR ARQUIVO", "swap")
            } else {
                off()
            },
            danger(ask, "delete"),
        ]
    }

    fn universe_view(&self, s: &State, c: &For) -> View {
        let all = self.worlds(s);
        let mut count: HashMap<String, usize> = HashMap::new();
        for e in fighters(s) {
            *count.entry(world(&all, e)).or_default() += 1;
        }
        let q = admin::group_name(&self.query);
        let mut cards = Vec::new();
        let filter = matches!(c, For::Filter);
        let order = matches!(c, For::Order);
        let say = |n: &str| {
            let n = count.get(n).copied().unwrap_or(0);
            plural(n, "LUTADOR", "LUTADORES")
        };
        if filter && q.is_empty() {
            let total = plural(count.values().sum(), "LUTADOR", "LUTADORES");
            cards.push(self.card("", "TODOS", &total, "", None, false));
        }
        if filter && OTHERS.contains(&q) && count.contains_key(OTHERS) {
            cards.push(self.card(OTHERS, OTHERS, &say(OTHERS), "", None, false));
        }
        if matches!(c, For::Files(_)) && q.is_empty() {
            let text = "ESCOLHER DEPOIS";
            cards.push(self.card("", "SEM UNIVERSO", text, "", None, false));
        }
        if !filter && !order && !q.is_empty() && !all.names.contains(&q) {
            cards.push(self.card(&q, &q, "CRIAR ESTE UNIVERSO", "NOVO", None, true));
        }
        let first = self.draft.panel.worlds.iter();
        let first: Vec<&String> = first.filter(|n| all.names.contains(n)).collect();
        let place = |n: &String| first.iter().position(|w| *w == n);
        let mut names: Vec<&String> = all.names.iter().collect();
        // the ones in use come first (and stay put while they get numbers)
        names.sort_by_key(|n| {
            let used = count.get(*n).copied().unwrap_or(0);
            (std::cmp::Reverse(used), (*n).clone())
        });
        for n in names.into_iter().filter(|n| order || n.contains(&q)) {
            // an empty one has nothing to show
            if !filter && !order || count.contains_key(n) {
                let mut card = self.card(n, n, &say(n), "", None, false);
                if let Some(at) = place(n).filter(|_| order) {
                    card["placed"] = json!(true);
                    card["place"] = json!((at + 1).to_string());
                }
                cards.push(card);
            }
        }
        let mut acts = Vec::new();
        match (self.picked.first(), c) {
            (None, For::Files(_)) => acts.push(btn("SEM UNIVERSO", "put")),
            (None, _) | (_, For::Filter | For::Order | For::Cast) => {}
            (Some(n), For::Files(_)) if n.is_empty() => acts.push(main("ENVIAR", "put")),
            (Some(_), For::Files(_)) => acts.push(main("ENVIAR", "put")),
            (Some(_), For::Fighters(_)) => acts.push(main("COLOCAR", "put")),
        }
        if matches!(c, For::Files(_) | For::Fighters(_)) {
            acts.push(btn("NOVO UNIVERSO", "new_world"));
        }
        acts.push(btn(if order { "PRONTO" } else { "VOLTAR" }, "back"));
        let side = match self.picked.first() {
            Some(n) if n.is_empty() => about("SEM UNIVERSO", "", ""),
            Some(n) => {
                let mut v = about(n, &say(n), "");
                v["initial"] = json!(initial(n));
                v
            }
            None if order => idle("ORDEM", "OS SEM NÚMERO VÊM DEPOIS, NA ORDEM DE SEMPRE."),
            None => idle("UNIVERSO", "OS MAIS USADOS VÊM PRIMEIRO."),
        };
        View {
            cards,
            side,
            acts,
            ..Default::default()
        }
    }
}

/// What a tab shows: cards or lines, and what is beside them.
#[derive(Default)]
struct View {
    /// How far down the lines begin: 0 at the top, 1 under the chips, 2
    /// under the numbers of INÍCIO.
    low: u8,
    /// Over those numbers.
    headline: String,
    cards: Vec<Value>,
    /// The cards on shelves, when they are fighters.
    shelves: Vec<Value>,
    lines: Vec<Value>,
    /// The files being sent.
    queue: Vec<Value>,
    chips: Vec<Value>,
    side: Value,
    acts: Vec<Value>,
    /// Said in the place of the cards.
    empty: &'static str,
}

/// The side while nothing is marked: what the tab is for.
fn idle(title: &str, text: &str) -> Value {
    json!({ "idle": true, "marked": false, "name": title, "second": "", "facts": text })
}

fn about(name: &str, second: &str, facts: &str) -> Value {
    json!({
        "idle": false, "marked": true,
        "name": name.to_uppercase(), "second": second, "facts": facts.to_uppercase(),
        "whole": false, "portrait": false, "face": "",
        "initial": "", "long": name.chars().count() > 11,
    })
}

fn percent(n: u64, of: u64) -> u64 {
    (n * 100).checked_div(of).unwrap_or(0).min(100)
}

fn places_said(s: &State, to: &[Option<u64>]) -> String {
    let tags: Vec<String> = to.iter().flatten().map(|id| s.tag(*id)).collect();
    tags.join(", ")
}

/// How the sending goes, in a line.
fn going(b: &Outbox) -> String {
    if let Some(why) = &b.stuck {
        return format!("PAROU: {why}");
    }
    if let Some((until, why)) = &b.waits {
        let why = why
            .trim_end_matches('.')
            .trim_end_matches(". TENTE DE NOVO");
        let secs = until
            .saturating_duration_since(std::time::Instant::now())
            .as_secs();
        let time = match secs {
            0..=90 => "SOZINHO EM INSTANTES".to_string(),
            _ => format!("SOZINHO EM {} MIN", secs.div_ceil(60)),
        };
        return format!("CONTINUA {time}: {why}");
    }
    let n = plural(b.left(), "ARQUIVO", "ARQUIVOS");
    let live = b.jobs.iter().any(|j| j.step == Step::Sending);
    match (b.paused, live) {
        (true, true) => return "PAUSA DEPOIS DESTE ARQUIVO".into(),
        (true, false) => return format!("PAUSADO: FALTAM {n}"),
        _ => {}
    }
    let (all, sent) = b.bytes();
    match outbox::time_left(all - sent, b.pace) {
        Some(t) => format!("FALTAM {n}, {t}"),
        None => format!("ENVIANDO: FALTAM {n}"),
    }
}

fn job_line(s: &State, b: &Outbox, j: &Job) -> Value {
    let id = |what: &str| format!("{what}:{}", j.id);
    let (text, act) = match &j.step {
        Step::Sending if b.sent >= j.size => ("TERMINANDO".to_string(), off()),
        Step::Sending => (
            format!(
                "{}% · {} DE {}",
                percent(b.sent, j.size),
                size(b.sent),
                size(j.size)
            ),
            btn("TIRAR", &id("unsend")),
        ),
        Step::Waiting => (
            format!("NA FILA · {}", size(j.size)),
            btn("TIRAR", &id("unsend")),
        ),
        Step::Sent => (format!("ENVIADO · {}", size(j.size)), off()),
        Step::There => (format!("JÁ ESTAVA LÁ, IGUAL · {}", size(j.size)), off()),
        Step::Failed(why) => (why.clone(), btn("TENTAR", &id("again"))),
    };
    let mut l = line(&j.label.to_uppercase(), &text, act);
    l["bar"] = json!(match j.step {
        Step::Sending => percent(b.sent, j.size),
        _ => 0,
    });
    l["home"] = json!(match s.tag(j.release) {
        t if t.is_empty() && s.loaded => s.next_home().to_uppercase(),
        t => t,
    });
    l["live"] = json!(j.step == Step::Sending);
    l["done"] = json!(j.arrived());
    l["failed"] = json!(matches!(j.step, Step::Failed(_)));
    l
}

/// Why Android says the game ended, the last times it was not the player:
/// when, and in the owner's words.
fn endings() -> Vec<(String, String)> {
    #[cfg(target_os = "android")]
    let said = crate::android::endings();
    #[cfg(not(target_os = "android"))]
    let said = std::env::var("WUGEN_ENDINGS").unwrap_or_default();
    said.lines().filter_map(ending).take(3).collect()
}

/// `<ms since 1970>|<reason>|<what the system adds>`.
fn ending(line: &str) -> Option<(String, String)> {
    let mut p = line.splitn(3, '|');
    let when: u64 = p.next()?.parse().ok()?;
    let why = match p.next()?.parse::<u32>().ok()? {
        2 => "O ANDROID ENCERROU O PROCESSO",
        3 => "FALTOU MEMÓRIA NO CELULAR",
        4 | 5 => "ERRO NO JOGO",
        6 => "O JOGO PAROU DE RESPONDER",
        7 => "NÃO CONSEGUIU ABRIR",
        8 => "UMA PERMISSÃO DO JOGO MUDOU",
        9 => "O ANDROID ACHOU QUE GASTAVA DEMAIS",
        12 | 13 => "O ANDROID ENCERROU O JOGO",
        14 => "O ANDROID CONGELOU O JOGO EM SEGUNDO PLANO",
        // (closed by the player, by itself, or by an update)
        _ => return None,
    };
    let more = p.next().unwrap_or_default().trim().to_uppercase();
    let why = if more.is_empty() {
        why.to_string()
    } else {
        format!("{why} ({more})")
    };
    Some((owner::say_when(when / 1000), why))
}

/// In the place of a picture there is none of.
fn initial(name: &str) -> Option<String> {
    let c = name.chars().find(|c| c.is_alphanumeric())?;
    Some(c.to_uppercase().to_string())
}

fn line(title: &str, text: &str, b: Value) -> Value {
    let wide = b["on"] == json!(false);
    json!({ "title": title, "text": text, "wide": wide, "b": b, "c": off() })
}

/// What the players find open.
fn control_view(c: &control::Control) -> View {
    let mut lines = Vec::new();
    for (id, name) in control::MODES {
        let lock = c.lock(id);
        let mut l = line(
            name,
            control::lock_name(lock),
            toggle(
                lock == Some(Lock::Gone),
                "ESCONDER",
                &format!("shut:gone:{id}"),
            ),
        );
        l["c"] = toggle(
            lock == Some(Lock::Soon),
            "EM BREVE",
            &format!("shut:soon:{id}"),
        );
        lines.push(l);
    }
    let said = match (c.repairs, c.message.as_str()) {
        (false, _) => "FUNCIONANDO",
        (true, "") => "EM MANUTENÇÃO, COM O RECADO PADRÃO",
        (true, m) => m,
    };
    let mut online = line("ONLINE", said, toggle(c.repairs, "MANUTENÇÃO", "repairs"));
    online["c"] = btn("RECADO", "message");
    // (the one thing people ask about: at the top)
    lines.insert(0, online);
    let own = control::own_build();
    let mut version = line(
        "VERSÃO MÍNIMA",
        &control::build_name(c),
        match own {
            Some(n) if n != c.build => btn(&format!("USAR A {n}"), "build:own"),
            _ => off(),
        },
    );
    if c.build > 1 {
        version["c"] = btn("MENOS 1", "build:less");
        version["wide"] = json!(false);
    }
    lines.insert(1, version);
    if c.build > 0 {
        let mut old = line(
            "QUEM ESTÁ COM VERSÃO ANTIGA",
            if c.strict {
                "SÓ JOGA ONLINE DEPOIS DE ATUALIZAR"
            } else {
                "VÊ UM AVISO AO ABRIR O JOGO"
            },
            toggle(c.strict, "TRAVAR O ONLINE", "strict"),
        );
        old["c"] = btn("TIRAR", "build:none");
        lines.insert(2, old);
    }
    // right below ONLINE: they are its servers
    let many = match c.servers.len() {
        0 => "NENHUM REGISTRADO".to_string(),
        n => plural(n, "APARECE PARA TODOS", "APARECEM PARA TODOS"),
    };
    let mut at = 1;
    lines.insert(
        at,
        line("SERVIDORES", &many, btn("REGISTRAR SERVIDOR", "server")),
    );
    for s in &c.servers {
        at += 1;
        let mut l = line(
            &s.name.to_uppercase(),
            &format!(
                "CÓDIGO {}...",
                s.key.get(..8).unwrap_or(&s.key).to_uppercase()
            ),
            btn("NOME", &format!("server_name:{}", s.key)),
        );
        l["c"] = danger("TIRAR", &format!("unserver:{}", s.key));
        lines.insert(at, l);
    }
    let shut = c.modes.len() + usize::from(c.repairs);
    View {
        lines,
        side: if shut == 0 {
            idle(
                "CONTROLE",
                "EM BREVE DEIXA O MODO NO MENU, MAS FECHADO. ESCONDER TIRA DO MENU. SÓ VALE DEPOIS DE PUBLICAR, E PARA QUEM TEM O BUILD DESTA VERSÃO EM DIANTE.",
            )
        } else {
            about(
                &plural(shut, "FECHADO", "FECHADOS"),
                "NO RASCUNHO",
                "QUEM ESTÁ SEM INTERNET CONTINUA COM A ÚLTIMA PUBLICAÇÃO QUE RECEBEU.",
            )
        },
        ..Default::default()
    }
}

/// `26/12 ATÉ 01/01`: the last day it is on, not the moment it is over.
fn dates(e: &Event) -> String {
    let day = |at: u64| owner::say_when(at).chars().take(10).collect::<String>();
    match e.until {
        0 => format!("DESDE {}, SEM FIM", day(e.from)),
        end if end - e.from <= events::DAY => format!("SÓ EM {}", day(e.from)),
        end => format!("DE {} ATÉ {}", day(e.from), day(end - events::DAY)),
    }
}

/// One event being written: a line for each thing it says.
fn event_view(e: &Event, sure: bool) -> View {
    let week = e.kind == events::Kind::Week;
    let show = e.kind == events::Kind::Show;
    let or = |t: &str, none: &str| {
        if t.is_empty() {
            none.to_string()
        } else {
            t.to_string()
        }
    };
    let day = |at: u64| owner::say_when(at).chars().take(10).collect::<String>();
    let mut lines = Vec::new();
    if show {
        lines.extend(show_lines(&e.show));
    }
    if !week {
        lines.push(line(
            "TÍTULO",
            &or(&e.title, if show { "OPCIONAL" } else { "FALTA ESCREVER" }),
            btn("ESCREVER", "title"),
        ));
    }
    if !week && !show {
        lines.push(line(
            "TEXTO",
            &or(&e.text, "OPCIONAL"),
            btn("ESCREVER", "words"),
        ));
    }
    if e.kind != events::Kind::Notice {
        let names: Vec<String> = e.fighters.iter().map(|k| events::name(k)).collect();
        let none = if week { "FALTA ESCOLHER" } else { "OPCIONAL" };
        let title = if week { "LUTADOR" } else { "LUTADORES" };
        lines.push(line(
            title,
            &or(&names.join(", "), none),
            btn("ESCOLHER", "cast"),
        ));
    }
    let mut from = line("COMEÇA", &day(e.from), btn("UM DIA DEPOIS", "day:start:1"));
    from["c"] = btn("ANTES", "day:start:-1");
    lines.push(from);
    let last = match e.until {
        0 => "SEM FIM".to_string(),
        end => format!("{}, INCLUINDO ESSE DIA", day(end - events::DAY)),
    };
    let mut end = line("TERMINA", &last, btn("UM DIA DEPOIS", "day:end:1"));
    if e.until != 0 {
        end["c"] = btn("ANTES", "day:end:-1");
    }
    lines.push(end);
    let mut acts = vec![main("PRONTO", "back")];
    let drop = if sure { "APAGAR MESMO?" } else { "APAGAR" };
    acts.push(danger(drop, "uncreate"));
    acts.extend(hub::LASTS.map(|n| btn(&format!("DURA {n} DIAS"), &format!("for:{n}"))));
    if (show || e.kind == events::Kind::Notice) && e.until != 0 {
        acts.push(btn("SEM FIM", "forever"));
    }
    let (kind, note) = match e.kind {
        events::Kind::Week => (
            "DA SEMANA",
            "FICA SOZINHO E GRANDE NA TELA INICIAL ENQUANTO DURAR.",
        ),
        events::Kind::Event => (
            "EVENTO",
            "APARECE COMO AVISO DE QUE VAI COMEÇAR 7 DIAS ANTES.",
        ),
        events::Kind::Show => (
            "VITRINE",
            "O VÍDEO EM ARQUIVO TOCA NO JOGO, SEM ANÚNCIO. PELO LINK TOCA O PLAYER DO YOUTUBE, E ELE DECIDE SE MOSTRA ANÚNCIO.",
        ),
        _ => (
            "AVISO",
            "FICA NA TELA INICIAL. SEM FIM, SÓ SAI QUANDO VOCÊ APAGAR.",
        ),
    };
    View {
        lines,
        side: idle(kind, note),
        acts,
        ..Default::default()
    }
}

/// What a banner or a clip has that the other events do not.
fn show_lines(w: &showcase::Show) -> Vec<Value> {
    let said = w.media.as_ref().map(Media::said);
    let said = said.unwrap_or_else(|| "FALTA ESCOLHER".into());
    let mut media = line("VÍDEO OU BANNER", &said, btn("BANNER", "banner"));
    media["c"] = btn("VÍDEO", "video");
    let linked = !w.youtube.is_empty();
    let mut link = line(
        "YOUTUBE",
        &match (linked, w.clip()) {
            (false, _) => "OPCIONAL".to_string(),
            (true, true) => "BOTÃO ASSISTIR AO LADO DO VÍDEO".into(),
            (true, false) => "TOCA AQUI PELO PLAYER DO YOUTUBE".into(),
        },
        btn(if linked { "TROCAR" } else { "COLAR LINK" }, "link"),
    );
    if linked {
        link["c"] = btn("TIRAR", "unlink");
    }
    let tags = Some(w.tags_said()).filter(|t| !t.is_empty());
    vec![
        media,
        link,
        line(
            "ETIQUETAS",
            &tags.unwrap_or_else(|| "NENHUMA".into()),
            btn("ESCOLHER", "tags"),
        ),
        line(
            "FIXAR NA TELA",
            if w.pinned {
                "FICA PRESO. SÓ REVEZA COM OUTRO FIXO OU NOVO PERSONAGEM"
            } else {
                "PASSA JUNTO COM OS LUTADORES EM DESTAQUE"
            },
            toggle(w.pinned, "FIXAR", "pin_it"),
        ),
    ]
}

fn tags_view(w: &showcase::Show) -> View {
    let mut lines: Vec<Value> = TAGS
        .iter()
        .map(|(tag, id, name)| {
            let on = w.tags.contains(tag);
            let label = if on { "MARCADA" } else { "MARCAR" };
            line(name, "", toggle(on, label, &format!("mark_as:{id}")))
        })
        .collect();
    let own = if w.label.is_empty() {
        "ESCREVA O QUE QUISER".to_string()
    } else {
        w.label.to_uppercase()
    };
    lines.push(line("OUTRA", &own, btn("ESCREVER", "label")));
    View {
        lines,
        side: idle(
            "ETIQUETAS",
            "AS QUATRO PRONTAS APARECEM NO IDIOMA DE CADA JOGADOR. A SUA APARECE COMO VOCÊ ESCREVER.",
        ),
        acts: vec![main("PRONTO", "back")],
        ..Default::default()
    }
}

/// How the owner uses the page on one more device.
fn steps_view() -> View {
    let go = |label: &str, to: usize| btn(label, &format!("web:{to}"));
    let lines = vec![
        line(
            "1. INSTALE O JOGO NO APARELHO NOVO",
            "ABRA O MODO ADM E COLE UMA CHAVE DO GITHUB, FEITA SÓ PARA ELE.",
            off(),
        ),
        line(
            "2. COPIE O CÓDIGO DELE",
            "ESTE BOTÃO COPIA O CÓDIGO DO APARELHO EM QUE VOCÊ ESTÁ.",
            main("COPIAR CÓDIGO", "code"),
        ),
        line(
            "3. COLE NO FIM DO ARQUIVO DO PROJETO",
            "SOZINHO EM UMA LINHA NOVA, SEM APAGAR AS OUTRAS.",
            go("ABRIR ARQUIVO", 0),
        ),
        line(
            "4. TOQUE EM COMMIT CHANGES",
            "DIRETO NO MAIN. ESPERE O APK ANDROID FICAR VERDE.",
            go("VER ANDAMENTO", 1),
        ),
        line(
            "5. INSTALE O APK NOVO",
            "SEGURANÇA DIZ QUANDO O JOGO JÁ CONHECE O APARELHO.",
            go("BAIXAR APK", 2),
        ),
        line(
            "NUNCA COLOQUE A CHAVE DO GITHUB NESSE ARQUIVO",
            "ELE É PÚBLICO. NELE VAI SÓ O CÓDIGO DO APARELHO.",
            off(),
        ),
        line(
            "DESINSTALAR OU LIMPAR OS DADOS APAGA O CÓDIGO",
            "ATUALIZAR POR CIMA NÃO APAGA. SE APAGAR, FAÇA OS PASSOS DE NOVO.",
            off(),
        ),
    ];
    View {
        lines,
        side: idle(
            "PASSOS",
            "O RASCUNHO, O REGISTRO E O PIN FICAM EM CADA APARELHO. PARA TIRAR UM APARELHO, APAGUE A LINHA DELE NO ARQUIVO.",
        ),
        acts: vec![btn("VOLTAR", "back")],
        ..Default::default()
    }
}

/// The pages the steps lead to: the file with the devices, the builds, the
/// newest APK.
const PAGES: [&str; 3] = [
    "https://github.com/WanderlanLima/Wugen-engine/edit/main/crates/app/src/owner.keys",
    "https://github.com/WanderlanLima/Wugen-engine/actions",
    "https://github.com/WanderlanLima/Wugen-engine/releases/download/android-latest/wugen-android.apk",
];

const OTHERS: &str = "OUTROS";

/// The universe a fighter is in.
fn world(all: &Universes, e: &Entry) -> String {
    let at = world_at(all, e);
    all.names.get(at).map_or(OTHERS, String::as_str).to_string()
}

fn world_at(all: &Universes, e: &Entry) -> usize {
    let file = e.asset.name.rsplit_once('.').map_or("", |x| x.0);
    // a pack's name stands for none of its fighters
    let ids: [&str; 3] = [&e.id, &e.name, if e.shared > 1 { "" } else { file }];
    let at = ids.iter().map(|i| all.of(i)).find(|u| *u != all.others());
    at.unwrap_or(all.others())
}

/// The converter's reasons as its owner would say them.
fn plainly(error: &str) -> String {
    let said = [
        ("a file it names is missing", "FALTA UM ARQUIVO"),
        ("no fighter or stage inside", "VAZIO: SEM LUTADOR"),
        ("no usable .def", "FALTA O ARQUIVO .DEF"),
        ("broken:", "O LUTADOR TEM ERROS"),
    ];
    let known = said.iter().find(|(e, _)| error.contains(e));
    known.map_or(error.to_string(), |x| x.1.to_string())
}

fn entry_key(e: &Entry) -> String {
    format!("{}/{}", e.asset.id, e.id)
}

fn fighters(s: &State) -> impl Iterator<Item = &Entry> {
    s.entries.iter().filter(|e| e.kind == Some(Kind::Char))
}

/// The names more than one fighter has.
fn twins(s: &State) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    for e in fighters(s) {
        *seen.entry(e.name.trim().to_uppercase()).or_default() += 1;
    }
    let mut out: Vec<String> = seen.into_iter().filter(|x| x.1 > 1).map(|x| x.0).collect();
    out.sort();
    out
}

/// `2026-12-26T18:36:55Z`, as its owner reads it: `26/12/2026 15:36`.
fn when_of(at: &str) -> String {
    let n = |r: std::ops::Range<usize>| at.get(r).and_then(|t| t.parse::<i64>().ok());
    let (Some(y), Some(m), Some(d), Some(h), Some(min)) =
        (n(0..4), n(5..7), n(8..10), n(11..13), n(14..16))
    else {
        return String::new();
    };
    // (days since 1970, Howard Hinnant's days_from_civil)
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    let secs = days * 86_400 + h * 3600 + min * 60;
    u64::try_from(secs).map_or(String::new(), owner::say_when)
}

/// Their files, each once: a pack holds several fighters.
fn files_of(all: &[Entry]) -> Vec<Asset> {
    let mut out: Vec<Asset> = Vec::new();
    for e in all {
        if !out.iter().any(|a| a.id == e.asset.id) {
            out.push(e.asset.clone());
        }
    }
    out
}

/// Who the catalogue says made a fighter.
fn author(id: &str) -> String {
    let by = crate::catalog::get().and_then(|c| c.author_of(id));
    by.unwrap_or_default()
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn btn(label: &str, action: &str) -> Value {
    json!({ "on": true, "label": label.to_uppercase(), "action": format!("adm:{action}") })
}

/// The thing to do.
fn main(label: &str, action: &str) -> Value {
    let mut b = btn(label, action);
    b["main"] = json!(true);
    b
}

/// One that takes something away.
fn danger(label: &str, action: &str) -> Value {
    let mut b = btn(label, action);
    b["danger"] = json!(true);
    b
}

/// One that is on or off.
fn toggle(lit: bool, label: &str, action: &str) -> Value {
    let mut b = btn(label, action);
    b["lit"] = json!(lit);
    b
}

fn off() -> Value {
    json!({ "on": false, "label": "", "action": "" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_open_and_fighters_are_sent() {
        let dir = std::env::temp_dir().join(format!("wugen-admin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("pasta")).unwrap();
        std::fs::create_dir_all(dir.join("Kaito")).unwrap();
        std::fs::create_dir_all(dir.join("Praia")).unwrap();
        for f in ["a.zip", "tema.mp3", "foto.jpg", ".x.zip", "pasta/leia.def"] {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        std::fs::write(dir.join("Kaito/k.def"), "[Files]\ncmd = k.cmd\n").unwrap();
        std::fs::write(
            dir.join("Praia/p.def"),
            "[StageInfo]\n[BGdef]\n[Files]\ncmd=\n",
        )
        .unwrap();
        let got = look(inside(&dir));
        let find = |n: &str| got.iter().find(|l| l.label == n);
        assert_eq!(got.len(), 5);
        assert!(got[0].folder && got[0].label == "pasta");
        assert!(find("Kaito").is_some_and(|l| l.fighter && !l.folder && l.name == "Kaito.rgc"));
        assert!(find("Praia").is_some_and(|l| !l.fighter && !l.folder && l.name == "Praia.rgs"));
        assert!(find("a.zip").is_some_and(|l| l.fighter));
        assert!(find("tema.mp3").is_some_and(|l| !l.fighter && !l.folder));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn storages_have_names() {
        let name = |p: &str| storage_name(Path::new(p));
        assert_eq!(name("/storage/emulated/0"), Some("MEMÓRIA DO CELULAR"));
        assert_eq!(name("/storage/1A2B-3C4D"), Some("CARTÃO DE MEMÓRIA"));
        assert_eq!(name("/storage/emulated/0/Download"), None);
    }

    #[test]
    fn githubs_time_is_told_as_the_owners() {
        assert_eq!(when_of("2026-12-26T18:36:55Z"), "26/12/2026 15:36");
        assert_eq!(when_of("2027-01-01T01:05:00Z"), "31/12/2026 22:05");
        assert_eq!(when_of(""), "");
    }
}
