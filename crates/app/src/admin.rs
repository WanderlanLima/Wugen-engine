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
use serde::Deserialize;

use crate::universe::{Group, key as plain};

/// Where the game itself is.
const GAME: &str = "WanderlanLima/Wugen-engine";
const REPO: &str = "WanderlanLima/Wugen-conteudo";
const SOURCE: &str = "conteudo";
/// Publishing over it would throw away what the other device decided.
pub const FOREIGN: &str = "O QUE ESTÁ PUBLICADO FOI ASSINADO POR OUTRO APARELHO SEU. O JOGO PRECISA CONHECER O CÓDIGO DESTE: VEJA SEGURANÇA.";
const PART: &str = ".part";
const GONE: &str = ".lixo";
const LISTS: [&str; 2] = ["universos.txt", "universes.txt"];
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

#[derive(Clone, Debug, Deserialize)]
pub struct Asset {
    pub id: u64,
    pub name: String,
    pub size: u64,
    #[serde(default)]
    pub state: String,
    /// The release it is on.
    #[serde(skip)]
    pub release: u64,
}

impl Asset {
    /// As `catalog.json` names its sources.
    fn source(&self) -> String {
        format!("{}:{}", self.id, self.size)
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
}

#[derive(Clone, Debug)]
pub enum Cmd {
    Key(String),
    Refresh,
    /// A file, or a fighter's folder; `over`: the asset it replaces.
    Send {
        path: PathBuf,
        name: String,
        universe: Option<String>,
        over: Option<Asset>,
    },
    /// To the bin.
    Delete(Vec<Asset>),
    /// Out of it.
    Restore(Vec<Asset>),
    /// For good.
    Empty(Vec<Asset>),
    /// The draft becomes what every player gets.
    Publish,
    /// How often each file was downloaded.
    Count,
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
    /// The panel every player has now (`None`: none was published).
    pub live: Option<crate::panel::Panel>,
    /// There is one, signed by a device this game does not know.
    pub foreign: bool,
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
    pub notes: Vec<String>,
    release: u64,
    body: String,
}

pub struct Admin {
    state: Mutex<State>,
    generation: AtomicU64,
    queue: Mutex<Sender<Cmd>>,
    lib: Library,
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
            lib: lib.clone(),
        });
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
fn entries(assets: &[Asset], l: &Listing) -> Vec<Entry> {
    let mut out = Vec::new();
    for a in assets {
        let ext = a.name.rsplit_once('.').map_or("", |x| x.1).to_lowercase();
        let name = a.name.to_lowercase();
        let own = [LISTS[0], LISTS[1], crate::panel::FILE].contains(&name.as_str());
        if own || ["part", "lixo"].contains(&ext.as_str()) {
            continue;
        }
        let source = a.source();
        let made: Vec<&Made> = l.items.iter().filter(|m| m.source == source).collect();
        for m in &made {
            out.push(Entry {
                kind: Some(m.kind),
                id: m.id.clone(),
                name: m.name.clone(),
                face: m.face.as_ref().map(|f| f.file.clone()),
                asset: a.clone(),
                error: None,
                shared: made.len(),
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
            });
        }
    }
    // what needs a look first
    out.sort_by_key(|e| (e.kind.is_some(), e.name.to_lowercase()));
    out
}

/// The activity copies what the file manager does not give a path for into
/// `wugen-send/<pick>/<n>/`: once sent it goes.
fn drop_copy(path: &Path, sent: bool) {
    let home = path.parent().filter(|_| sent);
    let ours = home.and_then(|p| p.parent()?.parent());
    if let Some(home) = home.filter(|_| ours.is_some_and(|p| p.ends_with("wugen-send"))) {
        let _ = std::fs::remove_dir_all(home);
    }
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

    pub fn forget_key(&self) {
        let _ = std::fs::remove_file(key_file(&self.lib));
        self.with(|s| *s = State::default());
    }

    fn work(&self, rx: &Receiver<Cmd>) {
        let mut next = self.wait(rx);
        // the converter is told once, after the last change
        let mut changed = false;
        // several files are sent in a row: one that fails does not hide
        let (mut done, mut failed) = (0, Vec::<String>::new());
        while let Some(c) = next {
            // (the converter has nothing to do with the panel or the bin)
            let change = matches!(c, Cmd::Send { .. } | Cmd::Delete(_) | Cmd::Restore(_));
            let what = match &c {
                Cmd::Send { name, .. } => name.clone(),
                _ => String::new(),
            };
            let sent = matches!(c, Cmd::Send { .. });
            let mut result = self.run(c);
            if change {
                let line = match &result {
                    Ok(line) => line.clone(),
                    Err(e) => format!("NÃO FOI {what}: {e}").to_uppercase(),
                };
                crate::owner::note(&self.lib, line);
            }
            match &result {
                Ok(_) => done += usize::from(sent),
                Err(e) => failed.push(format!("{what}: {e}")),
            }
            changed |= change;
            next = rx.try_recv().ok();
            if next.is_none() {
                if std::mem::take(&mut changed) {
                    let after = self.pull().and_then(|()| self.publish());
                    result = result.and_then(|done| after.map(|()| done));
                }
                if let Some(f) = failed
                    .first()
                    .filter(|_| result.is_ok() || failed.len() > 1)
                {
                    result = Err(anyhow::anyhow!("{} NÃO FORAM. {f}", failed.len()));
                } else if done > 1 && result.is_ok() {
                    result = Ok(format!("{done} ENVIADOS"));
                }
                (done, failed) = (0, Vec::new());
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
                next = self.wait(rx);
            } else if let Err(e) = result {
                log::warn!("admin: {e:#}");
            }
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
            id: u64,
            #[serde(default)]
            name: String,
            #[serde(default)]
            assets: Vec<File>,
        }
        self.say("CONTANDO OS DOWNLOADS...");
        let page: Page =
            serde_json::from_str(&self.call("GET", "releases/tags/catalogo", None)?)?;
        let mut files: Vec<File> = Vec::new();
        for n in 1.. {
            let path = format!("releases/{}/assets?per_page=100&page={n}", page.id);
            let got: Vec<File> = serde_json::from_str(&self.call("GET", &path, None)?)?;
            let last = got.len() < 100;
            files.extend(got);
            self.say(format!("CONTANDO OS DOWNLOADS... {} ARQUIVOS", files.len()));
            if last {
                break;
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
            Cmd::Send {
                path,
                name,
                universe,
                over,
            } => {
                let made = path.is_dir();
                let file = if made {
                    self.pack(&path, &name)?
                } else {
                    path.clone()
                };
                let done = self.send(&file, &name, over);
                drop_copy(&path, done.is_ok());
                if made {
                    let _ = std::fs::remove_file(&file);
                }
                let name = done?;
                if let Some(u) = universe {
                    self.group(&[stem(&name)], stem(&name), &u)?;
                }
                Ok(format!("{} FOI ENVIADO", name.to_uppercase()))
            }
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
            anyhow::bail!(why(r.status));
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
        }
        let all: Vec<Release> =
            serde_json::from_str(&self.call("GET", "releases?per_page=100", None)?)?;
        let ours: Vec<Release> = all
            .into_iter()
            .filter(|r| r.tag_name.starts_with(SOURCE) && !r.draft)
            .collect();
        let main = ours
            .iter()
            .find(|r| r.tag_name == SOURCE)
            .context("O WUGEN-CONTEUDO NÃO TEM O RELEASE CONTEUDO")?;
        let (release, body) = (main.id, main.body.clone().unwrap_or_default());
        let mut assets = Vec::new();
        for r in &ours {
            for page in 1.. {
                let path = format!("releases/{}/assets?per_page=100&page={page}", r.id);
                let got: Vec<Asset> = serde_json::from_str(&self.call("GET", &path, None)?)?;
                let n = got.len();
                assets.extend(got.into_iter().map(|a| Asset { release: r.id, ..a }));
                if n < 100 {
                    break;
                }
            }
        }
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
        let panel = assets.iter().find(|a| a.name == crate::panel::FILE);
        let live = match panel {
            Some(a) => {
                let path = format!("releases/assets/{}", a.id);
                let text = self.call_as("GET", &path, "application/octet-stream", None)?;
                crate::panel::open(&text, own_key(&self.lib).as_ref())
                    .inspect_err(|e| log::warn!("admin: {}: {e:#}", crate::panel::FILE))
                    .ok()
            }
            None => None,
        };
        let foreign = panel.is_some() && live.is_none();
        let gone = assets.iter().filter(|a| a.name.ends_with(GONE));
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
            s.entries = entries(&assets, &list);
            (s.assets, s.groups, s.notes) = (assets, groups, notes);
            (s.gone, s.live, s.foreign) = (gone, live, foreign);
            (s.release, s.body, s.converting, s.loaded) = (release, body, converting, true);
        });
        Ok(())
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
        let names: Vec<String> = {
            let s = self.lock();
            if !s.assets.iter().any(|x| x.id == a.id) {
                return Ok(());
            }
            s.assets.iter().map(|x| x.name.to_lowercase()).collect()
        };
        self.rename(a, &bin_name(&a.name, &names))
    }

    /// The other way: what took its name meanwhile goes to the bin.
    fn unbin(&self, a: &Asset) -> anyhow::Result<()> {
        let name = was(&a.name);
        let there = self.lock().assets.clone();
        for x in there.iter().filter(|x| x.name.eq_ignore_ascii_case(&name)) {
            self.bin(x)?;
        }
        self.rename(a, &name)
    }

    /// Sign the draft, put it on the release and in force here.
    fn publish_panel(&self) -> anyhow::Result<String> {
        self.say("PUBLICANDO...");
        self.pull()?;
        let (live, foreign) = {
            let s = self.lock();
            (s.live.clone().unwrap_or_default(), s.foreign)
        };
        anyhow::ensure!(!foreign, "{FOREIGN}");
        let draft = crate::owner::draft(&self.lib, &live);
        anyhow::ensure!(
            !draft.panel.same(&live),
            "NADA MUDOU: NÃO HÁ O QUE PUBLICAR"
        );
        let unfinished = draft.panel.events.values().any(|e| !e.whole());
        anyhow::ensure!(!unfinished, "FALTA O TÍTULO OU O LUTADOR EM UM DOS EVENTOS");
        let mut p = draft.panel.clone();
        p.version = crate::panel::VERSION;
        p.serial = live.serial.max(crate::panel::get().serial) + 1;
        p.when = rugen_fair::trust::now();
        let key = crate::owner::signing_or_new(&self.lib)?;
        // (published anyway, it would undo for the players what the other
        // device decided)
        anyhow::ensure!(
            !crate::panel::refused(&key.public()),
            "ESTE APARELHO AINDA NÃO PODE PUBLICAR. VEJA SEGURANÇA > OUTRO APARELHO. O RASCUNHO FICOU GUARDADO."
        );
        let blob = key.sign(crate::panel::PURPOSE, &p)?;
        let text = serde_json::to_string(&blob)?;
        let dir = self.lib.cache_dir();
        std::fs::create_dir_all(&dir)?;
        let file = dir.join("admin-painel.json");
        std::fs::write(&file, &text)?;
        let done = self.send(&file, crate::panel::FILE, None);
        let _ = std::fs::remove_file(&file);
        done?;
        crate::panel::take(&self.lib, &text)?;
        crate::owner::published(&self.lib, &live, &p);
        Ok(if crate::panel::in_build(&key.public()) {
            "PUBLICADO: OS JOGADORES RECEBEM QUANDO ABRIREM O JOGO".into()
        } else {
            "PUBLICADO, MAS SÓ ESTE APARELHO ACEITA POR ENQUANTO. VEJA SEGURANÇA".into()
        })
    }

    /// Upload `file` as `name`; what has the name now, and `over`, make way
    /// once it is up (to the bin, the lists aside). The name it got.
    fn send(&self, file: &Path, name: &str, over: Option<Asset>) -> anyhow::Result<String> {
        let size = std::fs::metadata(file)
            .context("NÃO DEU PARA ABRIR O ARQUIVO")?
            .len();
        anyhow::ensure!(size > 0, "O ARQUIVO ESTÁ VAZIO");
        anyhow::ensure!(size <= MAX_FILE, "O GITHUB SÓ ACEITA ARQUIVOS DE ATÉ 2 GB");
        self.pull()?;
        let name = asset_name(name);
        let same = |a: &Asset, n: &str| a.name.eq_ignore_ascii_case(n);
        let part = format!("{name}{PART}");
        let (old, home) = {
            let s = self.lock();
            let old: Vec<Asset> = s
                .assets
                .iter()
                .filter(|a| same(a, &name) || over.as_ref().is_some_and(|o| o.id == a.id))
                .cloned()
                .collect();
            // where the old one is, else the newest release with room
            let room = |r: u64| s.assets.iter().filter(|a| a.release == r).count() < 990;
            let mut homes: Vec<u64> = s.assets.iter().map(|a| a.release).collect();
            homes.insert(0, s.release);
            let home = old.iter().map(|a| a.release).next();
            // (the game looks for the panel on the first release alone)
            let home = home.or_else(|| (name == crate::panel::FILE).then_some(s.release));
            let home = home.or_else(|| homes.into_iter().find(|r| room(*r)));
            (
                old,
                home.context("O RELEASE ESTÁ CHEIO: CRIE O CONTEUDO-2")?,
            )
        };
        // the rest of a try that was cut
        let cut: Vec<Asset> = self.lock().assets.clone();
        for a in cut.iter().filter(|a| same(a, &part)) {
            self.delete(a)?;
        }
        let key = self.lock().key.clone();
        let url = format!(
            "{}/repos/{REPO}/releases/{home}/assets?name={part}",
            hosts().1
        );
        let label = name.to_uppercase();
        let mut shown = u64::MAX;
        let r = net::upload(&url, &key, file, &mut |sent| {
            let pct = sent * 100 / size;
            if pct != shown {
                shown = pct;
                self.say(format!("ENVIANDO {label} · {pct}%"));
            }
        })
        .map_err(|e| {
            let e = unreached(e);
            let said = format!("O ENVIO PAROU EM {shown}%. {e}");
            e.context(said)
        })?;
        anyhow::ensure!(r.status == 201, why(r.status));
        let new: Asset = serde_json::from_str(&r.text)?;
        anyhow::ensure!(
            new.size == size && new.state != "starter",
            "O ENVIO CHEGOU INCOMPLETO. TENTE DE NOVO."
        );
        for a in &old {
            if is_list(&a.name) || a.name == crate::panel::FILE {
                self.delete(a)?;
            } else {
                self.bin(a)?;
            }
        }
        let rename = serde_json::json!({ "name": name }).to_string();
        let path = format!("releases/assets/{}", new.id);
        let mut tries = 0;
        while let Err(e) = self.call("PATCH", &path, Some(&rename)) {
            tries += 1;
            anyhow::ensure!(tries < 4, "{e}");
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
        self.pull()?;
        Ok(name)
    }

    /// Put a fighter in a universe and save the list.
    fn group(&self, names: &[&str], id: &str, universe: &str) -> anyhow::Result<()> {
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
        assign(&mut groups, names, id, universe);
        let dir = self.lib.cache_dir();
        std::fs::create_dir_all(&dir)?;
        let file = dir.join("admin-universos.txt");
        std::fs::write(&file, write_groups(&groups, &notes))?;
        let done = self.send(&file, LISTS[0], None);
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

/// What a file of the bin was called. (`Kaito.zip.2.lixo`: the second one)
pub fn was(name: &str) -> String {
    let s = name.strip_suffix(GONE).unwrap_or(name);
    match s.rsplit_once('.') {
        Some((s, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => s.to_string(),
        _ => s.to_string(),
    }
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
            asset(7, "painel.json"),
        ];
        let l: Listing = serde_json::from_str(
            r#"{"items":[{"kind":"char","id":"Kaito","name":"Kaito K","source":"1:5"}],
                "failed":[{"file":"ruim.zip","error":"no def","source":"3:5"}]}"#,
        )
        .unwrap();
        let e = entries(&assets, &l);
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
}
