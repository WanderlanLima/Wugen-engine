//! The owner's page (`ui/admin.toml`), opened by certain words in the
//! CATALOGUE's search: what the project offers, with buttons to send, replace
//! and delete files and to put fighters in universes ([`crate::admin`]).
//! Only its owner reads it, so its words are not in `motif/lang/`.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use rugen_content::Library;
use serde_json::{Value, json};

use crate::admin::{self, Asset, Cmd, Entry, State};
use crate::catalog::{Kind, size};
use crate::universe::Universes;

const TABS: [(&str, Option<Kind>); 5] = [
    ("LUTADORES", Some(Kind::Char)),
    ("CENÁRIOS", Some(Kind::Stage)),
    ("MÚSICAS", Some(Kind::Music)),
    // what the converter refused or has not seen yet
    ("PENDENTES", None),
    ("ENVIAR", None),
];
const WAITING: usize = 3;
const SEND: usize = 4;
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

#[derive(Clone, Debug)]
enum For {
    Entry(Box<Entry>),
    Files(Vec<Local>),
    /// Show only the fighters of one.
    Filter,
}

pub struct Page {
    lib: Library,
    tab: usize,
    query: String,
    picked: Option<String>,
    /// The files ticked, by their place in `files`.
    ticked: BTreeSet<usize>,
    /// Only the fighters of this universe.
    only: Option<String>,
    /// DELETE was tapped once: the next tap does it.
    sure: bool,
    /// The universes are on show, for this.
    choosing: Option<For>,
    /// The next file sent takes this one's place.
    over: Option<Asset>,
    /// The folder on show; `None`: loose files, or nothing chosen yet.
    folder: Option<PathBuf>,
    /// The one it was entered from: going back stops there.
    top: Option<PathBuf>,
    files: Vec<Local>,
    /// The folder being read, away from the screen.
    reading: Option<Receiver<Vec<Local>>>,
    /// The device's file manager is open.
    away: bool,
    /// What was chosen holds nothing to send.
    empty: bool,
    seen: u64,
    /// The key being typed in.
    typed: String,
    /// The search field empties with the next draw.
    pub clear: bool,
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

/// Open the device's file manager on files or on folders ([`picked`]
/// follows). A computer has none here: `WUGEN_ADMIN_FILES`, or the folder of
/// fighters, stands in for what would be chosen.
fn open_manager(_lib: &Library, folder: bool) {
    #[cfg(target_os = "android")]
    crate::android::pick(folder);
    #[cfg(not(target_os = "android"))]
    {
        let dir = std::env::var_os("WUGEN_ADMIN_FILES").map(PathBuf::from);
        let dir = dir.unwrap_or_else(|| _lib.chars_dir());
        picked(if folder { vec![dir] } else { inside(&dir) });
    }
}

impl Page {
    pub fn open(lib: &Library) -> Self {
        let a = admin::get(lib);
        if !a.state().key.is_empty() {
            a.ask(Cmd::Refresh);
        }
        Self {
            lib: lib.clone(),
            tab: 0,
            query: String::new(),
            picked: None,
            ticked: BTreeSet::new(),
            only: None,
            sure: false,
            choosing: None,
            over: None,
            folder: None,
            top: None,
            files: Vec::new(),
            reading: None,
            away: false,
            empty: false,
            seen: 0,
            typed: String::new(),
            clear: false,
        }
    }

    pub fn moved(&mut self) -> bool {
        let new = PICKED.lock().unwrap_or_else(|e| e.into_inner()).take();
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
        let now = admin::get(&self.lib).generation();
        std::mem::replace(&mut self.seen, now) != now || read
    }

    fn turn(&mut self) {
        self.picked = None;
        self.ticked.clear();
        self.query.clear();
        self.clear = true;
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
        if self.choosing.take().is_some() {
            self.turn();
        } else if self.tab == SEND && !self.asking() {
            let up = self.folder.as_ref().and_then(|d| d.parent());
            let up = up.filter(|_| self.folder != self.top);
            let up = up.map(Path::to_path_buf);
            self.browse(up);
        } else if self.over.take().is_some() {
            self.tab = 0;
            self.turn();
        } else {
            return false;
        }
        true
    }

    fn entry(&self, s: &State) -> Option<Entry> {
        let id = self.picked.as_ref()?;
        s.entries.iter().find(|e| &entry_key(e) == id).cloned()
    }

    fn chosen(&self) -> Vec<Local> {
        let all = self.ticked.iter().filter_map(|i| self.files.get(*i));
        all.cloned().collect()
    }

    fn send(&mut self, l: Local, universe: Option<String>) {
        let mut name = l.name.clone();
        let over = self.over.take();
        if let Some(o) = &over {
            // the old name, so it stays the same fighter
            let end = ext(Path::new(&name));
            name = o
                .name
                .rsplit_once('.')
                .map_or(o.name.as_str(), |x| x.0)
                .to_string();
            name = format!("{name}.{end}");
        }
        admin::get(&self.lib).ask(Cmd::Send {
            path: l.path,
            name,
            universe,
            over,
        });
        self.choosing = None;
        self.turn();
    }

    /// `adm:<what>:<arg>`.
    pub fn action(&mut self, a: &str) {
        let (what, arg) = a.split_once(':').unwrap_or((a, ""));
        let sure = std::mem::take(&mut self.sure);
        let hub = admin::get(&self.lib);
        // how the last thing ended was read: the page explains itself again
        hub.hush();
        let s = hub.state();
        match what {
            "key" => self.typed = arg.trim().to_string(),
            "enter" => hub.ask(Cmd::Key(std::mem::take(&mut self.typed))),
            "query" => self.query = arg.to_string(),
            "tab" => {
                self.tab = arg.parse().unwrap_or(0).min(SEND);
                self.choosing = None;
                self.over = None;
                self.turn();
                if self.tab == SEND {
                    self.browse(None);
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
            "sel" => self.picked = Some(arg.to_string()),
            "pick" => {
                self.empty = false;
                self.away = true;
                open_manager(&self.lib, arg == "folder");
            }
            "filter" => {
                self.choosing = Some(For::Filter);
                self.turn();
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
            "forget" if sure => {
                hub.forget_key();
                self.turn();
            }
            "forget" => self.sure = true,
            "refresh" => hub.ask(Cmd::Refresh),
            "universe" => {
                self.choosing = self.entry(&s).map(|e| For::Entry(Box::new(e)));
                self.turn();
            }
            "swap" => {
                if let Some(e) = self.entry(&s) {
                    self.tab = SEND;
                    self.browse(None);
                    self.over = Some(e.asset);
                }
            }
            "delete" if sure => {
                if let Some(e) = self.entry(&s) {
                    hub.ask(Cmd::Delete(e.asset));
                    self.picked = None;
                }
            }
            "delete" => self.sure = true,
            "send" => {
                let files = self.chosen();
                // one that takes another's place keeps its universe
                if self.over.is_none() && files.iter().any(|l| l.fighter) {
                    self.choosing = Some(For::Files(files));
                    self.turn();
                } else {
                    for l in files {
                        self.send(l, None);
                    }
                }
            }
            "put" => {
                let name = admin::group_name(self.picked.as_deref().unwrap_or_default());
                match self.choosing.clone() {
                    Some(For::Files(files)) => {
                        for l in files {
                            let to = Some(name.clone()).filter(|n| l.fighter && !n.is_empty());
                            self.send(l, to);
                        }
                    }
                    Some(For::Entry(entry)) if !name.is_empty() => {
                        hub.ask(Cmd::Assign {
                            entry,
                            universe: name,
                        });
                        self.choosing = None;
                        self.turn();
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn on_files(&self) -> bool {
        self.tab == SEND && self.choosing.is_none()
    }

    pub fn data(&self) -> Value {
        let s = admin::get(&self.lib).state();
        if s.key.is_empty() || !s.loaded && s.line.starts_with("CONFERINDO") {
            return json!({
                "title": "MENU DO DONO",
                "needs_key": true,
                "ready": false,
                "h1": "1. NO SITE DO GITHUB: SETTINGS > DEVELOPER SETTINGS > FINE-GRAINED TOKENS > GENERATE NEW TOKEN",
                "h2": "2. EM REPOSITORY ACCESS: ONLY SELECT REPOSITORIES > WUGEN-CONTEUDO",
                "h3": "3. EM PERMISSIONS: CONTENTS > READ AND WRITE. NÃO MARQUE MAIS NADA",
                "h4": "4. COPIE A CHAVE E COLE NO CAMPO ACIMA. ELA FICA GUARDADA SÓ NESTE APARELHO",
                "line": s.line, "bad": s.bad, "good": !s.bad,
                "tabs": [], "cards": [], "paged": false,
                "b1": if self.typed.is_empty() { off() } else { btn("ENTRAR", "enter") }, "b2": off(), "b3": off(),
            });
        }
        let all = Universes::load(Path::new("/nowhere"), s.groups.clone());
        let q = self.query.trim().to_lowercase();
        let hit = |t: &str| q.is_empty() || t.to_lowercase().contains(&q);
        let (cards, b1, b2, b3) = if let Some(c) = &self.choosing {
            let (cards, label) = self.universe_cards(&s, &all, c);
            (cards, label, btn("VOLTAR", "back"), off())
        } else if self.tab == SEND {
            let mut cards = Vec::new();
            if self.asking() {
                for (what, name, second) in [
                    (
                        "files",
                        "ESCOLHER ARQUIVOS",
                        "ZIP, RAR, 7Z, RGC, RGS, MP3...",
                    ),
                    ("folder", "ESCOLHER PASTA", "DE UM LUTADOR OU DE VÁRIOS"),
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
                let state = match (self.ticked.contains(&i), self.taken(&s, l)) {
                    (true, true) => "MARCADO · TROCA O QUE JÁ EXISTE",
                    (true, false) => "MARCADO",
                    (false, true) => "JÁ EXISTE",
                    _ => "",
                };
                let mut card = self.card(&i.to_string(), &l.label, &what, state, None, false);
                card["on"] = json!(self.ticked.contains(&i));
                cards.push(card);
            }
            let files = self.chosen();
            let b1 = match files.as_slice() {
                [] => off(),
                [l] if self.over.is_some() => btn(&format!("TROCAR POR {}", l.label), "send"),
                [l] => btn(&format!("ENVIAR {}", l.label), "send"),
                many => btn(&format!("ENVIAR {} ITENS", many.len()), "send"),
            };
            let up = !self.asking() || self.over.is_some();
            let b2 = if up { btn("VOLTAR", "back") } else { off() };
            let b3 = match (self.over.is_none(), self.files.iter().any(|l| !l.folder)) {
                (true, true) if files.is_empty() => btn("MARCAR TODOS", "all"),
                (true, true) => btn("DESMARCAR", "all"),
                _ => off(),
            };
            (cards, b1, b2, b3)
        } else {
            self.entry_cards(&s, &all, &hit)
        };
        let count = |k: Kind| s.entries.iter().filter(|e| e.kind == Some(k)).count();
        let waiting = s.entries.iter().filter(|e| e.kind.is_none()).count();
        let tabs: Vec<Value> = TABS
            .iter()
            .enumerate()
            .map(|(i, (label, kind))| {
                json!({
                    "label": match kind {
                        Some(k) => format!("{label} {}", count(*k)),
                        None if i == WAITING => format!("{label} {waiting}"),
                        None => label.to_string(),
                    },
                    "on": i == self.tab, "off": i != self.tab,
                    "action": format!("adm:tab:{i}"),
                })
            })
            .collect();
        let line = if !s.line.is_empty() {
            s.line.clone()
        } else if self.away && self.tab == SEND {
            "ESPERANDO O GERENCIADOR DE ARQUIVOS...".into()
        } else if self.empty && self.tab == SEND {
            "NÃO ACHEI LUTADOR, CENÁRIO NEM MÚSICA NO QUE VOCÊ ESCOLHEU.".into()
        } else if self.reading.is_some() {
            "ABRINDO A PASTA...".into()
        } else if matches!(self.choosing, Some(For::Filter)) {
            "ESCOLHA O UNIVERSO QUE QUER VER.".into()
        } else if self.choosing.is_some() {
            "ESCOLHA O UNIVERSO, OU ESCREVA NO CAMPO DE BUSCA O NOME DE UM NOVO.".into()
        } else if let Some(o) = &self.over {
            format!(
                "ESCOLHA O ARQUIVO QUE ENTRA NO LUGAR DE {}",
                o.name.to_uppercase()
            )
        } else if let Some(d) = self.folder.as_ref().filter(|_| self.tab == SEND) {
            d.display().to_string()
        } else if self.tab == SEND {
            if self.asking() {
                "TOQUE EM UM DOS DOIS: ABRE O GERENCIADOR DE ARQUIVOS DO CELULAR."
            } else {
                "CONFIRA O QUE ESTÁ MARCADO E TOQUE EM ENVIAR."
            }
            .into()
        } else if self.tab == WAITING {
            "ESTES AINDA NÃO ENTRARAM NO JOGO: O GITHUB NÃO CONSEGUIU CONVERTER OU AINDA VAI."
                .into()
        } else if s.converting {
            "O GITHUB ESTÁ ATUALIZANDO O CATÁLOGO. PODE LEVAR ALGUNS MINUTOS.".into()
        } else {
            "ESCOLHA UM ITEM. O QUE VOCÊ MUDAR AQUI VALE PARA TODOS OS JOGADORES.".into()
        };
        json!({
            "title": match &self.choosing {
                Some(For::Entry(e)) => format!("UNIVERSO DE {}", e.name.to_uppercase()),
                Some(For::Files(l)) if l.len() == 1 => {
                    format!("UNIVERSO DE {}", l[0].label.to_uppercase())
                }
                Some(For::Files(l)) => format!("UNIVERSO DOS {}", l.len()),
                Some(For::Filter) => "VER UM UNIVERSO".into(),
                None => "MENU DO DONO".into(),
            },
            "needs_key": false,
            "ready": true,
            "line": line, "bad": s.bad, "good": !s.bad,
            "tabs": tabs,
            "paged": cards.len() > 12,
            "cards": cards,
            "b1": b1, "b2": b2, "b3": b3,
            "filter": format!("UNIVERSO: {}", self.only.as_deref().unwrap_or("TODOS")),
            "filters": self.tab == 0 && self.choosing.is_none(),
            "refresh": "ATUALIZAR",
            "forget": if self.sure && self.picked.is_none() { "TEM CERTEZA?" } else { "SAIR DA CHAVE" },
        })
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
        let on = self.picked.as_deref() == Some(id);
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

    /// Its name is on the release already.
    fn taken(&self, s: &State, l: &Local) -> bool {
        let name = admin::asset_name(&l.name);
        !l.folder
            && s.entries
                .iter()
                .any(|e| e.asset.name.eq_ignore_ascii_case(&name))
    }

    fn entry_cards(
        &self,
        s: &State,
        all: &Universes,
        hit: &dyn Fn(&str) -> bool,
    ) -> (Vec<Value>, Value, Value, Value) {
        let kind = TABS[self.tab].1;
        let c = crate::catalog::get();
        let mut cards = Vec::new();
        for e in &s.entries {
            // the tab of what waits has no kind either
            if e.kind != kind {
                continue;
            }
            let second = if kind == Some(Kind::Char) {
                let world = world(all, e);
                if self.only.as_ref().is_some_and(|o| *o != world) {
                    continue;
                }
                world
            } else {
                size(e.asset.size)
            };
            if !hit(&e.name) && !hit(&e.id) && !hit(&second) {
                continue;
            }
            let face = e.face.as_ref().filter(|f| c.is_some_and(|c| c.has_face(f)));
            let face = face
                .zip(c)
                .map(|(f, c)| c.dir().join(f).display().to_string());
            let state = match (&e.kind, &e.error) {
                (None, Some(err)) => plainly(err),
                (None, None) => "ESPERANDO O GITHUB".into(),
                _ => size(e.asset.size),
            };
            cards.push(self.card(
                &entry_key(e),
                &e.name,
                &second,
                &state,
                face,
                e.kind.is_none(),
            ));
        }
        let e = self.entry(s);
        let fighter = e
            .as_ref()
            .is_some_and(|e| e.kind == Some(Kind::Char) || e.kind.is_none() && !e.asset.stage);
        let on = |yes: bool, label: &str, act: &str| if yes { btn(label, act) } else { off() };
        let last = match &e {
            Some(e) if self.sure && e.shared > 1 => format!("APAGAR OS {} DO ARQUIVO?", e.shared),
            Some(_) if self.sure => "TOQUE DE NOVO: APAGAR".into(),
            _ => "APAGAR".into(),
        };
        (
            cards,
            on(e.is_some() && fighter, "MUDAR UNIVERSO", "universe"),
            on(e.is_some(), "TROCAR ARQUIVO", "swap"),
            on(e.is_some(), &last, "delete"),
        )
    }

    fn universe_cards(&self, s: &State, all: &Universes, c: &For) -> (Vec<Value>, Value) {
        let mut count: HashMap<String, usize> = HashMap::new();
        for e in s.entries.iter().filter(|e| e.kind == Some(Kind::Char)) {
            *count.entry(world(all, e)).or_default() += 1;
        }
        let q = admin::group_name(&self.query);
        let mut cards = Vec::new();
        let filter = matches!(c, For::Filter);
        let say = |n: &str| match count.get(n) {
            Some(1) => "1 LUTADOR".to_string(),
            n => format!("{} LUTADORES", n.unwrap_or(&0)),
        };
        if filter && q.is_empty() {
            let total = format!("{} LUTADORES", count.values().sum::<usize>());
            cards.push(self.card("", "TODOS", &total, "", None, false));
        }
        if filter && OTHERS.contains(&q) && count.contains_key(OTHERS) {
            cards.push(self.card(OTHERS, OTHERS, &say(OTHERS), "SEM UNIVERSO", None, false));
        }
        if matches!(c, For::Files(_)) && q.is_empty() {
            cards.push(self.card(
                "",
                "SEM UNIVERSO",
                "CENÁRIO, OU ESCOLHER DEPOIS",
                "",
                None,
                false,
            ));
        }
        if !filter && !q.is_empty() && !all.names.contains(&q) {
            cards.push(self.card(&q, &q, "CRIAR ESTE UNIVERSO", "NOVO", None, true));
        }
        let mut names: Vec<&String> = all.names.iter().collect();
        names.sort();
        for n in names.into_iter().filter(|n| n.contains(&q)) {
            // an empty one has nothing to show
            if !filter || count.contains_key(n) {
                cards.push(self.card(n, n, &say(n), "", None, false));
            }
        }
        let button = match (&self.picked, c) {
            (None, _) | (_, For::Filter) => off(),
            (Some(n), For::Files(_)) if n.is_empty() => btn("ENVIAR SEM UNIVERSO", "put"),
            (Some(n), For::Files(_)) => btn(&format!("ENVIAR EM {n}"), "put"),
            (Some(n), For::Entry(_)) => btn(&format!("COLOCAR EM {n}"), "put"),
        };
        (cards, button)
    }
}

const OTHERS: &str = "OUTROS";

/// The universe a fighter is in.
fn world(all: &Universes, e: &Entry) -> String {
    let file = e.asset.name.rsplit_once('.').map_or("", |x| x.0);
    // a pack's name stands for none of its fighters
    let ids: [&str; 3] = [&e.id, &e.name, if e.shared > 1 { "" } else { file }];
    let at = ids.iter().map(|i| all.of(i)).find(|u| *u != all.others());
    at.map_or(OTHERS, |u| &all.names[u]).to_string()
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

fn btn(label: &str, action: &str) -> Value {
    json!({ "on": true, "label": label.to_uppercase(), "action": format!("adm:{action}") })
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
}
