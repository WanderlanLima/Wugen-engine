//! The owner's page (`ui/admin.toml`), opened by certain words in the
//! CATALOGUE's search: what the project offers, with buttons to send, replace
//! and delete files and to put fighters in universes ([`crate::admin`]).
//! Only its owner reads it, so its words are not in `motif/lang/`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rugen_content::Library;
use serde_json::{Value, json};

use crate::admin::{self, Asset, Cmd, Entry, State};
use crate::catalog::{Kind, size};
use crate::universe::Universes;

const TABS: [(&str, Option<Kind>); 4] = [
    ("LUTADORES", Some(Kind::Char)),
    ("CENÁRIOS", Some(Kind::Stage)),
    ("MÚSICAS", Some(Kind::Music)),
    ("ENVIAR", None),
];
const SEND: usize = 3;
const FILES: [&str; 9] = [
    "zip", "rar", "7z", "rgc", "rgs", "mp3", "ogg", "wav", "flac",
];

/// Something of this device to send.
#[derive(Clone, Debug, PartialEq)]
struct Local {
    path: PathBuf,
    /// The name it goes up with.
    name: String,
    size: u64,
    /// Opens instead of being sent.
    folder: bool,
    /// Its universe is asked: it is, or may be, a fighter.
    fighter: bool,
}

#[derive(Clone, Debug)]
enum For {
    Entry(Box<Entry>),
    File(Local),
}

pub struct Page {
    lib: Library,
    tab: usize,
    query: String,
    picked: Option<String>,
    /// DELETE was tapped once: the next tap does it.
    sure: bool,
    /// The universes are on show, for this.
    choosing: Option<For>,
    /// The next file sent takes this one's place.
    over: Option<Asset>,
    /// The folder on show; `None`: where to look.
    folder: Option<PathBuf>,
    files: Vec<Local>,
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

fn has_def(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|d| d.flatten().any(|e| ext(&e.path()) == "def"))
}

/// What `dir` holds that can be sent or opened: folders, then the newest.
fn look(dir: &Path) -> Vec<Local> {
    let mut out: Vec<(std::time::SystemTime, Local)> = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let (path, name) = (e.path(), e.file_name().to_string_lossy().to_string());
        let Ok(m) = std::fs::metadata(&path) else {
            continue;
        };
        if name.starts_with('.') || !m.is_dir() && !FILES.contains(&ext(&path).as_str()) {
            continue;
        }
        let fighter = !m.is_dir() || has_def(&path);
        out.push((
            m.modified().unwrap_or(std::time::UNIX_EPOCH),
            Local {
                fighter: fighter
                    && ["zip", "rar", "7z", "rgc", ""].contains(
                        &if m.is_dir() {
                            String::new()
                        } else {
                            ext(&path)
                        }
                        .as_str(),
                    ),
                folder: m.is_dir() && !fighter,
                size: if m.is_dir() { 0 } else { m.len() },
                name: if m.is_dir() {
                    format!("{name}.rgc")
                } else {
                    name
                },
                path,
            },
        ));
    }
    out.sort_by(|a, b| (!a.1.folder, b.0).cmp(&(!b.1.folder, a.0)));
    out.into_iter().map(|x| x.1).collect()
}

/// Where fighters are found: the phone's downloads and the game's folder.
fn places(lib: &Library) -> Vec<Local> {
    let near = lib.root.parent().map(|p| p.join("Download"));
    let mut dirs = vec![
        near.unwrap_or_default(),
        PathBuf::from("/storage/emulated/0/Download"),
        lib.root.join("chars"),
        lib.root.join("stages"),
        lib.root.join("music"),
    ];
    if dirs[0].is_dir() {
        dirs.remove(1);
    }
    dirs.retain(|d| d.is_dir());
    dirs.into_iter()
        .map(|path| Local {
            name: path
                .file_name()
                .map(|n| format!("{}.", n.to_string_lossy()))
                .unwrap_or_default(),
            path,
            size: 0,
            folder: true,
            fighter: false,
        })
        .collect()
}

fn shown(l: &Local) -> String {
    if l.folder {
        l.path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default()
    } else {
        l.name.clone()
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
            sure: false,
            choosing: None,
            over: None,
            folder: None,
            files: Vec::new(),
            seen: 0,
            typed: String::new(),
            clear: false,
        }
    }

    pub fn moved(&mut self) -> bool {
        let now = admin::get(&self.lib).generation();
        std::mem::replace(&mut self.seen, now) != now
    }

    fn turn(&mut self) {
        self.picked = None;
        self.query.clear();
        self.clear = true;
    }

    fn browse(&mut self, to: Option<PathBuf>) {
        self.files = match &to {
            Some(d) => look(d),
            None => places(&self.lib),
        };
        self.folder = to;
        self.turn();
    }

    /// Back inside the page; `false`: there is nowhere to go but out.
    pub fn back(&mut self) -> bool {
        if self.choosing.take().is_some() {
            self.turn();
        } else if self.tab == SEND && self.folder.is_some() {
            let up = self.folder.as_ref().and_then(|d| d.parent());
            let top = places(&self.lib)
                .iter()
                .any(|p| Some(&p.path) == self.folder.as_ref());
            let up = up.filter(|_| !top).map(Path::to_path_buf);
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

    fn local(&self) -> Option<Local> {
        let i: usize = self.picked.as_ref()?.parse().ok()?;
        self.files.get(i).cloned()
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
            "sel" => {
                self.picked = Some(arg.to_string());
                if let Some(l) = self.local().filter(|l| l.folder && self.on_files()) {
                    self.browse(Some(l.path));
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
                if let Some(l) = self.local().filter(|l| !l.folder) {
                    // one that takes another's place keeps its universe
                    if l.fighter && self.over.is_none() {
                        self.choosing = Some(For::File(l));
                        self.turn();
                    } else {
                        self.send(l, None);
                    }
                }
            }
            "put" => {
                let name = admin::group_name(self.picked.as_deref().unwrap_or_default());
                match self.choosing.clone() {
                    Some(For::File(l)) => self.send(l, Some(name).filter(|n| !n.is_empty())),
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
            let cards: Vec<Value> = self
                .files
                .iter()
                .enumerate()
                .filter(|(_, l)| hit(&shown(l)))
                .map(|(i, l)| {
                    let what = if l.folder {
                        "ABRIR PASTA".to_string()
                    } else if l.size == 0 {
                        "PASTA DE LUTADOR".to_string()
                    } else {
                        size(l.size)
                    };
                    let state = if self.taken(&s, l) {
                        "JÁ EXISTE: VAI SER TROCADO"
                    } else {
                        ""
                    };
                    self.card(&i.to_string(), &shown(l), &what, state, None, false)
                })
                .collect();
            let b1 = match self.local().filter(|l| !l.folder) {
                Some(l) if self.over.is_some() => btn(&format!("TROCAR POR {}", l.name), "send"),
                Some(l) => btn(&format!("ENVIAR {}", l.name), "send"),
                None => off(),
            };
            let up = self.folder.is_some() || self.over.is_some();
            (
                cards,
                b1,
                if up { btn("VOLTAR", "back") } else { off() },
                off(),
            )
        } else {
            self.entry_cards(&s, &all, &hit)
        };
        let count = |k: Kind| {
            let new = |e: &&Entry| e.kind == Some(k) || e.kind.is_none() && k == Kind::Char;
            s.entries.iter().filter(new).count()
        };
        let tabs: Vec<Value> = TABS
            .iter()
            .enumerate()
            .map(|(i, (label, kind))| {
                json!({
                    "label": kind.map_or(label.to_string(), |k| format!("{label} {}", count(k))),
                    "on": i == self.tab, "off": i != self.tab,
                    "action": format!("adm:tab:{i}"),
                })
            })
            .collect();
        let line = if !s.line.is_empty()
            && (s.busy || s.bad || self.choosing.is_none() && self.over.is_none())
        {
            s.line.clone()
        } else if self.choosing.is_some() {
            "ESCOLHA O UNIVERSO, OU ESCREVA NO CAMPO DE BUSCA O NOME DE UM NOVO.".into()
        } else if let Some(o) = &self.over {
            format!(
                "ESCOLHA O ARQUIVO QUE ENTRA NO LUGAR DE {}",
                o.name.to_uppercase()
            )
        } else if s.converting {
            "O GITHUB ESTÁ ATUALIZANDO O CATÁLOGO. PODE LEVAR ALGUNS MINUTOS.".into()
        } else {
            "ESCOLHA UM ITEM. O QUE VOCÊ MUDAR AQUI VALE PARA TODOS OS JOGADORES.".into()
        };
        json!({
            "title": match &self.choosing {
                Some(For::Entry(e)) => format!("UNIVERSO DE {}", e.name.to_uppercase()),
                Some(For::File(l)) => format!("UNIVERSO DE {}", l.name.to_uppercase()),
                None => "MENU DO DONO".into(),
            },
            "needs_key": false,
            "ready": true,
            "line": line, "bad": s.bad, "good": !s.bad,
            "tabs": tabs,
            "paged": cards.len() > 12,
            "cards": cards,
            "b1": b1, "b2": b2, "b3": b3,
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
        let world = |e: &Entry| {
            let ids = [&e.id, &e.name, &e.asset.name];
            let at = ids.iter().map(|i| all.of(i)).find(|u| *u != all.others());
            at.map_or("OUTROS", |u| &all.names[u]).to_string()
        };
        let mut cards = Vec::new();
        for e in &s.entries {
            if e.kind != kind && !(e.kind.is_none() && kind == Some(Kind::Char)) {
                continue;
            }
            let second = if kind == Some(Kind::Char) {
                world(e)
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
                (None, Some(err)) => format!("NÃO ENTROU: {err}"),
                (None, None) => "ESPERANDO O GITHUB CONVERTER".into(),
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
            .is_some_and(|e| matches!(e.kind, None | Some(Kind::Char)));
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
        let mut count: HashMap<usize, usize> = HashMap::new();
        for e in s.entries.iter().filter(|e| e.kind == Some(Kind::Char)) {
            *count.entry(all.of(&e.id)).or_default() += 1;
        }
        let q = admin::group_name(&self.query);
        let mut cards = Vec::new();
        if matches!(c, For::File(_)) && q.is_empty() {
            cards.push(self.card(
                "",
                "SEM UNIVERSO",
                "CENÁRIO, OU ESCOLHER DEPOIS",
                "",
                None,
                false,
            ));
        }
        if !q.is_empty() && !all.names.contains(&q) {
            cards.push(self.card(&q, &q, "CRIAR ESTE UNIVERSO", "NOVO", None, true));
        }
        let mut names: Vec<(usize, &String)> = all.names.iter().enumerate().collect();
        names.sort_by_key(|n| n.1);
        for (i, n) in names.into_iter().filter(|(_, n)| n.contains(&q)) {
            let second = format!("{} LUTADORES", count.get(&i).unwrap_or(&0));
            cards.push(self.card(n, n, &second, "", None, false));
        }
        let button = match (&self.picked, c) {
            (None, _) => off(),
            (Some(n), For::File(_)) if n.is_empty() => btn("ENVIAR SEM UNIVERSO", "put"),
            (Some(n), For::File(_)) => btn(&format!("ENVIAR EM {n}"), "put"),
            (Some(n), For::Entry(_)) => btn(&format!("COLOCAR EM {n}"), "put"),
        };
        (cards, button)
    }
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
        for f in ["Kaito/Kaito.def", "a.zip", "tema.mp3", "foto.jpg", ".x.zip"] {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        let got = look(&dir);
        let find = |n: &str| got.iter().find(|l| shown(l) == n);
        assert_eq!(got.len(), 4);
        assert!(got[0].folder && shown(&got[0]) == "pasta");
        assert!(find("Kaito.rgc").is_some_and(|l| l.fighter && !l.folder));
        assert!(find("a.zip").is_some_and(|l| l.fighter));
        assert!(find("tema.mp3").is_some_and(|l| !l.fighter && !l.folder));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
