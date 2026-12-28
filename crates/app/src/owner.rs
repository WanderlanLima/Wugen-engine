//! What the project's owner keeps on this device for the Modo Adm
//! ([`crate::adminscreen`]): the key that signs panels, the draft of the
//! next one, what was published before, copies, and the PIN of the page.
//! All of it is in the app's private folder, but for the copies, which go to
//! the Wugen folder to be taken elsewhere.

use std::path::PathBuf;

use anyhow::Context;
use rugen_content::Library;
use rugen_fair::trust::{SigningKey, now};
use serde::{Deserialize, Serialize};

use crate::admin::{private, write_private};
use crate::panel::{Fighter, Panel};

const KEY: &str = "admin-assina.key";
const DRAFT: &str = "admin-rascunho.json";
const PAST: &str = "admin-registro.json";
const PIN: &str = "admin.pin";
const COPIES: &str = "admin-copias";
/// Lines of the record kept.
const KEEP: usize = 60;
/// Digits of a PIN.
pub const PIN_LEN: usize = 4;
/// Wrong PINs before the page makes one wait, and how long (seconds).
const TRIES: u32 = 5;
const WAIT: u64 = 60;

// -------------------------------------------------------------- the key

pub fn signing(lib: &Library) -> Option<SigningKey> {
    SigningKey::parse(&std::fs::read_to_string(private(lib, KEY)).ok()?)
}

pub fn signing_or_new(lib: &Library) -> anyhow::Result<SigningKey> {
    if let Some(k) = signing(lib) {
        return Ok(k);
    }
    let k = SigningKey::generate().context("NÃO DEU PARA CRIAR A ASSINATURA")?;
    write_private(&private(lib, KEY), &k.seed_hex())
        .context("NÃO DEU PARA GUARDAR A ASSINATURA")?;
    Ok(k)
}

// ------------------------------------------------------------ the draft

/// The next panel, not published yet.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    /// The publication it changes.
    pub base: Panel,
    pub panel: Panel,
}

/// The draft on this device, else what is published. When another device
/// published meanwhile, its changes are made again over that.
pub fn draft(lib: &Library, live: &Panel) -> Draft {
    let kept = std::fs::read_to_string(private(lib, DRAFT))
        .ok()
        .and_then(|t| serde_json::from_str::<Draft>(&t).ok());
    let mut panel = live.clone();
    if let Some(d) = kept {
        if d.base.same(live) {
            return d;
        }
        for c in changes(&d.base, &d.panel) {
            undo(&d.panel, &mut panel, &c.what);
        }
    }
    Draft {
        base: live.clone(),
        panel,
    }
}

pub fn save_draft(lib: &Library, d: &Draft, live: &Panel) {
    let file = private(lib, DRAFT);
    let done = if d.panel.same(live) {
        // nothing is left of it
        match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    } else {
        serde_json::to_string(d)
            .map_err(std::io::Error::other)
            .and_then(|t| write_private(&file, &t))
    };
    if let Err(e) = done {
        log::warn!("{DRAFT}: {e}");
    }
}

/// One thing a draft changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    /// What [`undo`] takes back: a fighter's key, or a list's name.
    pub what: String,
    pub line: String,
}

impl Change {
    /// With whom it is about.
    pub fn said(&self) -> String {
        match self.what.starts_with(['#', '@', '$']) {
            true => self.line.clone(),
            false => format!("{}: {}", self.what.to_uppercase(), self.line),
        }
    }
}

fn said(old: &Fighter, new: &Fighter) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut text = |label: &str, a: &Option<String>, b: &Option<String>| {
        if a != b {
            out.push(match b {
                Some(b) => format!("{label}: {b}"),
                None => format!("{label} ORIGINAL"),
            });
        }
    };
    text("NOME", &old.name, &new.name);
    text("AUTOR", &old.author, &new.author);
    text("UNIVERSO", &old.world, &new.world);
    let art = |f: &Fighter| f.art.as_ref().map(|a| a.sha256.clone());
    if art(old) != art(new) {
        out.push(match new.art {
            Some(_) => "IMAGEM NOVA".into(),
            None => "IMAGEM ORIGINAL".into(),
        });
    }
    let mut flag = |a: bool, b: bool, on: &str, off: &str| {
        if a != b {
            out.push(if b { on } else { off }.to_string());
        }
    };
    flag(old.hidden, new.hidden, "ESCONDIDO", "VOLTA A APARECER");
    flag(
        old.paused,
        new.paused,
        "EM MANUTENÇÃO",
        "FORA DA MANUTENÇÃO",
    );
    flag(old.boss, new.boss, "CHEFE", "NÃO É MAIS CHEFE");
    flag(old.new, new.new, "NOVIDADE", "SEM NOVIDADE");
    flag(old.star, new.star, "DESTAQUE", "SEM DESTAQUE");
    if old.tune != new.tune {
        out.push(match new.tune.is_normal() {
            true => "FORÇA NORMAL".into(),
            false => new.tune.said(),
        });
    }
    out.join(" · ")
}

/// What `new` changes in `old`, a line each.
pub fn changes(old: &Panel, new: &Panel) -> Vec<Change> {
    let none = Fighter::default();
    let mut keys: Vec<&String> = old.fighters.keys().chain(new.fighters.keys()).collect();
    keys.sort();
    keys.dedup();
    let mut out = Vec::new();
    for k in keys {
        let (a, b) = (old.fighters.get(k), new.fighters.get(k));
        let line = said(a.unwrap_or(&none), b.unwrap_or(&none));
        if !line.is_empty() {
            out.push(Change {
                what: k.clone(),
                line,
            });
        }
    }
    let mut list = |what: &str, moved: bool, line: &str| {
        if moved {
            out.push(Change {
                what: what.into(),
                line: line.into(),
            });
        }
    };
    list("#first", old.first != new.first, "ORDEM DOS LUTADORES");
    list("#worlds", old.worlds != new.worlds, "ORDEM DOS UNIVERSOS");
    let cards = (&old.together, &old.apart) != (&new.together, &new.apart);
    list("#cards", cards, "VARIANTES AGRUPADAS OU SEPARADAS");
    let mut ids: Vec<&String> = old.events.keys().chain(new.events.keys()).collect();
    ids.sort();
    ids.dedup();
    for id in ids {
        let (a, b) = (old.events.get(id), new.events.get(id));
        let done = match (a, b) {
            (a, b) if a == b => continue,
            (None, _) => "NOVO",
            (_, None) => "APAGADO",
            _ => "MUDADO",
        };
        if let Some(e) = b.or(a) {
            out.push(Change {
                what: format!("@{id}"),
                line: format!("{}: {done}", event_name(e)),
            });
        }
    }
    let (a, b) = (&old.control, &new.control);
    let mut told = |what: &str, line: String| {
        out.push(Change {
            what: format!("${what}"),
            line,
        });
    };
    for (id, name) in crate::control::MODES {
        if a.lock(id) != b.lock(id) {
            let now = crate::control::lock_name(b.lock(id));
            told(id, format!("MODO {name}: {now}"));
        }
    }
    if (a.repairs, &a.message) != (b.repairs, &b.message) {
        let now = if b.repairs {
            "EM MANUTENÇÃO"
        } else {
            "FUNCIONANDO"
        };
        told("online", format!("ONLINE: {now}"));
    }
    if (a.build, a.strict) != (b.build, b.strict) {
        let now = crate::control::build_name(b);
        told("build", format!("VERSÃO MÍNIMA: {now}"));
    }
    if a.servers != b.servers {
        let names: Vec<String> = b.servers.iter().map(|s| s.name.to_uppercase()).collect();
        let now = if names.is_empty() {
            "NENHUM".into()
        } else {
            names.join(", ")
        };
        told("servers", format!("SERVIDORES PARA TODOS: {now}"));
    }
    out
}

/// An event as its owner knows it.
pub fn event_name(e: &crate::events::Event) -> String {
    use crate::events::Kind;
    match e.kind {
        Kind::Week => {
            let who = e.fighters.first().map(|k| crate::events::name(k));
            format!("LUTADOR DA SEMANA {}", who.unwrap_or_default())
        }
        Kind::Event => format!("EVENTO {}", e.title.to_uppercase()),
        Kind::Show => {
            let who = e.fighters.first().map(|k| crate::events::name(k));
            let title = Some(e.title.to_uppercase()).filter(|t| !t.is_empty());
            format!("VITRINE {}", title.or(who).unwrap_or_default())
        }
        _ => format!("AVISO {}", e.title.to_uppercase()),
    }
    .trim_end()
    .to_string()
}

/// Take one change back: what `live` says goes over the draft's.
pub fn undo(live: &Panel, draft: &mut Panel, what: &str) {
    match what {
        "#first" => draft.first.clone_from(&live.first),
        "#worlds" => draft.worlds.clone_from(&live.worlds),
        "#cards" => {
            draft.together.clone_from(&live.together);
            draft.apart.clone_from(&live.apart);
        }
        e if e.starts_with('@') => match live.events.get(&e[1..]) {
            Some(was) => {
                draft.events.insert(e[1..].to_string(), was.clone());
            }
            None => {
                draft.events.remove(&e[1..]);
            }
        },
        "$online" => {
            draft.control.repairs = live.control.repairs;
            draft.control.message.clone_from(&live.control.message);
        }
        "$build" => {
            draft.control.build = live.control.build;
            draft.control.strict = live.control.strict;
        }
        "$servers" => draft.control.servers.clone_from(&live.control.servers),
        m if m.starts_with('$') => draft.control.set(&m[1..], live.control.lock(&m[1..])),
        k => match live.fighters.get(k) {
            Some(f) => {
                draft.fighters.insert(k.to_string(), f.clone());
            }
            None => {
                draft.fighters.remove(k);
            }
        },
    }
}

// ----------------------------------------------------- what was published

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Past {
    pub serial: u64,
    pub when: u64,
    pub lines: Vec<String>,
    /// The panel before it: going back is one tap. (`None`: files were sent
    /// or deleted, and those come back from the bin)
    pub before: Option<Panel>,
}

pub fn past(lib: &Library) -> Vec<Past> {
    std::fs::read_to_string(private(lib, PAST))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// `new` went out over `old`: on record, and the draft is done.
pub fn published(lib: &Library, old: &Panel, new: &Panel) {
    let lines = changes(old, new).into_iter();
    record(
        lib,
        Past {
            serial: new.serial,
            when: new.when,
            lines: lines.map(|c| c.said()).collect(),
            before: Some(old.clone()),
        },
    );
    let _ = std::fs::remove_file(private(lib, DRAFT));
}

/// Something was done to the files.
pub fn note(lib: &Library, line: String) {
    record(
        lib,
        Past {
            serial: 0,
            when: now(),
            lines: vec![line],
            before: None,
        },
    );
}

fn record(lib: &Library, p: Past) {
    let mut all = past(lib);
    all.insert(0, p);
    all.truncate(KEEP);
    let done = serde_json::to_string(&all)
        .map_err(std::io::Error::other)
        .and_then(|t| write_private(&private(lib, PAST), &t));
    if let Err(e) = done {
        log::warn!("{PAST}: {e}");
    }
}

// --------------------------------------------------------------- copies

/// A copy of everything the owner decided, to keep elsewhere. The fighters'
/// files are not in it, only which ones there were.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Copy {
    pub when: u64,
    pub panel: Panel,
    /// `universos.txt`.
    pub universes: String,
    /// The release's files: name and size.
    pub files: Vec<(String, u64)>,
}

fn copies_dir(lib: &Library) -> PathBuf {
    lib.root.join(COPIES)
}

/// `20261226-1530`, in UTC.
pub fn stamp(when: u64) -> String {
    let (y, m, d) = date(when);
    let s = when % 86_400;
    format!("{y:04}{m:02}{d:02}-{:02}{:02}", s / 3600, s % 3600 / 60)
}

/// `26/12/2026 15:30` at three hours behind UTC, as its owner reads it.
pub fn say_when(when: u64) -> String {
    let local = when.saturating_sub(3 * 3600);
    let (y, m, d) = date(local);
    let s = local % 86_400;
    format!("{d:02}/{m:02}/{y} {:02}:{:02}", s / 3600, s % 3600 / 60)
}

/// Year, month and day of a Unix time (Howard Hinnant's civil_from_days).
fn date(when: u64) -> (i64, u32, u32) {
    let z = (when / 86_400) as i64 + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

pub fn save_copy(lib: &Library, c: &Copy) -> anyhow::Result<PathBuf> {
    let dir = copies_dir(lib);
    std::fs::create_dir_all(&dir)?;
    let file = dir.join(format!("painel-{}.json", stamp(c.when)));
    std::fs::write(&file, serde_json::to_string_pretty(c)?)?;
    Ok(file)
}

/// The copies on this device, newest first.
pub fn copies(lib: &Library) -> Vec<(PathBuf, Copy)> {
    let all = std::fs::read_dir(copies_dir(lib)).into_iter().flatten();
    let mut out: Vec<(PathBuf, Copy)> = all
        .flatten()
        .filter_map(|e| {
            let text = std::fs::read_to_string(e.path()).ok()?;
            Some((e.path(), serde_json::from_str(&text).ok()?))
        })
        .collect();
    out.sort_by_key(|c| std::cmp::Reverse(c.1.when));
    out
}

// -------------------------------------------------------------- the PIN

/// Keeps whoever picks the phone up out of the page. It is no more than
/// that: what protects the game is GitHub's key and the signature.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Pin {
    salt: String,
    hash: String,
    #[serde(default)]
    wrong: u32,
    /// No tries before this time.
    #[serde(default)]
    until: u64,
}

fn hash(salt: &str, pin: &str) -> String {
    let mut h = rugen_formats::rgc::sha256(format!("{salt}:{pin}").as_bytes());
    for _ in 0..50_000 {
        h = rugen_formats::rgc::sha256(&h);
    }
    h.iter().map(|b| format!("{b:02x}")).collect()
}

fn read_pin(lib: &Library) -> Option<Pin> {
    serde_json::from_str(&std::fs::read_to_string(private(lib, PIN)).ok()?).ok()
}

fn write_pin(lib: &Library, p: &Pin) {
    let done = serde_json::to_string(p)
        .map_err(std::io::Error::other)
        .and_then(|t| write_private(&private(lib, PIN), &t));
    if let Err(e) = done {
        log::warn!("{PIN}: {e}");
    }
}

pub fn has_pin(lib: &Library) -> bool {
    private(lib, PIN).exists()
}

pub fn set_pin(lib: &Library, pin: &str) {
    let salt = rugen_fair::trust::random_hex(16);
    let hash = hash(&salt, pin);
    write_pin(
        lib,
        &Pin {
            salt,
            hash,
            ..Default::default()
        },
    );
}

pub fn drop_pin(lib: &Library) {
    let _ = std::fs::remove_file(private(lib, PIN));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Try {
    Open,
    /// Tries left.
    Wrong(u32),
    /// Seconds to wait.
    Wait(u64),
}

pub fn try_pin(lib: &Library, pin: &str) -> Try {
    try_pin_at(lib, pin, now())
}

fn try_pin_at(lib: &Library, pin: &str, now: u64) -> Try {
    // (a file that cannot be read keeps the page shut: leaving the key
    // takes it away)
    let Some(mut p) = read_pin(lib) else {
        return Try::Wrong(0);
    };
    // (a clock set back does not lock it for longer than the wait)
    if p.until > now && p.until - now <= WAIT {
        return Try::Wait(p.until - now);
    }
    if hash(&p.salt, pin) == p.hash {
        if p.wrong > 0 {
            (p.wrong, p.until) = (0, 0);
            write_pin(lib, &p);
        }
        return Try::Open;
    }
    p.wrong += 1;
    let out = if p.wrong >= TRIES {
        (p.wrong, p.until) = (0, now + WAIT);
        Try::Wait(WAIT)
    } else {
        Try::Wrong(TRIES - p.wrong)
    };
    write_pin(lib, &p);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paper(tag: &str) -> Library {
        let root = std::env::temp_dir().join(format!("wugen-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        // (without a chars/ of its own the library would look elsewhere)
        std::fs::create_dir_all(root.join("chars")).unwrap();
        let lib = Library::discover(Some(&root));
        assert_eq!(lib.root, root);
        lib
    }

    fn clear(lib: &Library) {
        assert!(lib.root.starts_with(std::env::temp_dir()));
        let _ = std::fs::remove_dir_all(&lib.root);
    }

    #[test]
    fn a_draft_lives_until_it_is_published() {
        let lib = paper("draft");
        let live = Panel::default();
        let mut d = draft(&lib, &live);
        d.panel.change("Kaito", |f| f.hidden = true);
        d.panel.change("Ryo", |f| f.world = Some("LIGA".into()));
        d.panel.first = vec!["ryo".into()];
        save_draft(&lib, &d, &live);
        assert_eq!(draft(&lib, &live), d, "kept while the game is closed");
        let c = changes(&live, &d.panel);
        let lines: Vec<&str> = c.iter().map(|c| c.line.as_str()).collect();
        assert_eq!(
            lines,
            ["ESCONDIDO", "UNIVERSO: LIGA", "ORDEM DOS LUTADORES"]
        );
        let e = crate::events::Event {
            title: "Torneio".into(),
            ..Default::default()
        };
        d.panel.events.insert("7".into(), e);
        let c = changes(&live, &d.panel);
        assert_eq!(c.last().unwrap().said(), "AVISO TORNEIO: NOVO");
        undo(&live, &mut d.panel, "@7");
        let c = &mut d.panel.control;
        c.set("arena", Some(crate::control::Lock::Soon));
        (c.repairs, c.build) = (true, 104);
        c.servers.push(crate::publiclist::Public {
            key: "ab".repeat(32),
            name: "Casa".into(),
        });
        let c = changes(&live, &d.panel);
        let said: Vec<String> = c
            .iter()
            .filter(|c| c.what.starts_with('$'))
            .map(Change::said)
            .collect();
        assert_eq!(
            said,
            [
                "MODO ARENA: EM BREVE",
                "ONLINE: EM MANUTENÇÃO",
                "VERSÃO MÍNIMA: BUILD 104, SÓ AVISA OS ANTIGOS",
                "SERVIDORES PARA TODOS: CASA"
            ]
        );
        for w in ["$arena", "$online", "$build", "$servers"] {
            undo(&live, &mut d.panel, w);
        }
        assert_eq!(d.panel.control, live.control);
        assert!(d.panel.events.is_empty());
        undo(&live, &mut d.panel, "kaito");
        undo(&live, &mut d.panel, "#first");
        assert_eq!(changes(&live, &d.panel).len(), 1);
        let mut out = d.panel.clone();
        out.serial = 1;
        published(&lib, &live, &out);
        assert_eq!(draft(&lib, &out).panel, out, "the draft is done");
        let p = past(&lib);
        assert_eq!(p[0].lines, ["RYO: UNIVERSO: LIGA"]);
        assert_eq!(p[0].before, Some(live.clone()));
        note(&lib, "RYO.ZIP ENVIADO".into());
        assert_eq!((past(&lib).len(), past(&lib)[0].serial), (2, 0));
        // back to how it was: nothing to publish, no draft
        save_draft(
            &lib,
            &Draft {
                base: out.clone(),
                panel: out.clone(),
            },
            &out,
        );
        assert!(!private(&lib, DRAFT).exists());
        // another device published while this one had a draft: both stay
        let mut d = draft(&lib, &out);
        d.panel.change("Ryo", |f| f.star = true);
        save_draft(&lib, &d, &out);
        let mut other = out.clone();
        other.change("Mia", |f| f.new = true);
        let d = draft(&lib, &other);
        assert_eq!(d.base, other);
        assert!(d.panel.fighter("Mia").unwrap().new && d.panel.fighter("Ryo").unwrap().star);
        clear(&lib);
    }

    #[test]
    fn the_pin_makes_one_wait() {
        let lib = paper("pin");
        assert!(!has_pin(&lib));
        set_pin(&lib, "2580");
        assert!(has_pin(&lib));
        assert!(
            !std::fs::read_to_string(private(&lib, PIN))
                .unwrap()
                .contains("2580")
        );
        assert_eq!(try_pin_at(&lib, "2580", 1000), Try::Open);
        for left in (1..TRIES).rev() {
            assert_eq!(try_pin_at(&lib, "0000", 1000), Try::Wrong(left));
        }
        assert_eq!(try_pin_at(&lib, "0000", 1000), Try::Wait(WAIT));
        assert_eq!(try_pin_at(&lib, "2580", 1010), Try::Wait(WAIT - 10));
        assert_eq!(try_pin_at(&lib, "2580", 1000 + WAIT), Try::Open);
        clear(&lib);
    }

    #[test]
    fn copies_and_dates() {
        let lib = paper("copies");
        // 2026-12-26 18:05 UTC
        let when = 1_798_308_300;
        assert_eq!(stamp(when), "20261226-1805");
        assert_eq!(say_when(when), "26/12/2026 15:05");
        let mut c = Copy {
            when,
            panel: Panel::default(),
            universes: "LIGA: ryo\n".into(),
            files: vec![("ryo.zip".into(), 9)],
        };
        save_copy(&lib, &c).unwrap();
        c.when += 3600;
        save_copy(&lib, &c).unwrap();
        let all = copies(&lib);
        assert_eq!((all.len(), all[0].1.when), (2, when + 3600));
        clear(&lib);
    }

    #[test]
    fn the_signature_stays_the_same() {
        let lib = paper("sign");
        assert!(signing(&lib).is_none());
        let k = signing_or_new(&lib).unwrap().public();
        assert_eq!(signing_or_new(&lib).unwrap().public(), k);
        clear(&lib);
    }
}
