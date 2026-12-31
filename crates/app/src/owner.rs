//! What the project's owner keeps on this device for the Modo Adm
//! ([`crate::adminscreen`]): the key that signs panels, the draft of the
//! next one, what was published before, copies, and the PIN of the page.
//! All of it is in the app's private folder, but for the copies, which go to
//! the Wugen folder to be taken elsewhere.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::Context;
use rugen_content::Library;
use rugen_fair::trust::{SigningKey, now};
use serde::{Deserialize, Serialize};

use crate::admin::{private, write_private};
use crate::panel::{Fighter, Panel, Thing};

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
    if let Some(mut d) = kept {
        if d.base.same(live) {
            crate::paint::adopt(lib, &mut d.panel);
            return d;
        }
        for c in changes(&d.base, &d.panel) {
            undo(&d.panel, &mut panel, &c.what);
        }
    }
    crate::paint::adopt(lib, &mut panel);
    Draft {
        base: live.clone(),
        panel,
    }
}

pub fn save_draft(lib: &Library, d: &Draft, live: &Panel) {
    crate::paint::keep(lib, &d.panel, live);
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

/// How what is not a fighter begins, in [`Change::what`].
pub const LISTS: [char; 7] = ['#', '@', '$', '!', '&', '~', '%'];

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
        match self.what.starts_with(LISTS) {
            true => self.line.clone(),
            false => format!("{}: {}", self.what.to_uppercase(), self.line),
        }
    }
}

/// [`crate::schedule::MARKS`], in the owner's words.
pub const MARKS: [&str; 4] = ["ESCONDIDO", "MANUTENÇÃO", "NOVIDADE", "DESTAQUE"];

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
    let off = [
        "VOLTA A APARECER",
        "FORA DA MANUTENÇÃO",
        "SEM NOVIDADE",
        "SEM DESTAQUE",
    ];
    for ((m, name), off) in crate::schedule::MARKS.into_iter().zip(MARKS).zip(off) {
        use crate::schedule::{has, span};
        let (on, days) = (has(new, m), span(new, m));
        let moved = on && span(old, m) != days;
        match days.said() {
            _ if !on && has(old, m) => out.push(off.to_string()),
            s if moved && !s.is_empty() => out.push(format!("{name} {s}")),
            _ if on && !has(old, m) => out.push(name.to_string()),
            _ if moved => out.push(format!("{name} SEM DATA")),
            _ => {}
        }
    }
    if old.boss != new.boss {
        out.push(
            if new.boss {
                "CHEFE"
            } else {
                "NÃO É MAIS CHEFE"
            }
            .into(),
        );
    }
    if old.tune != new.tune {
        out.push(match new.tune.is_normal() {
            true => "FORÇA NORMAL".into(),
            false => new.tune.said(),
        });
    }
    if old.paint != new.paint {
        out.push(format!("ELEMENTOS: {}", new.paint.said()));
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
    let names = [&old.made, &new.made, &old.erased, &new.erased];
    let mut names: Vec<&String> = names.into_iter().flatten().collect();
    names.sort();
    names.dedup();
    for n in names {
        let of = |p: &Panel| (p.made.contains(n), p.erased.contains(n));
        if of(old) != of(new) {
            let how = if new.erased.contains(n) || !new.made.contains(n) {
                "APAGADO"
            } else if old.erased.contains(n) {
                "DE VOLTA"
            } else {
                "NOVO"
            };
            list(&format!("%{n}"), true, &format!("UNIVERSO {n}: {how}"));
        }
    }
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
    let mut ids: Vec<&String> = old.launch.keys().chain(new.launch.keys()).collect();
    ids.sort();
    ids.dedup();
    for id in ids {
        let (a, b) = (old.launch.get(id), new.launch.get(id));
        if a != b {
            let name = crate::events::name(id);
            let line = match b {
                Some(at) => format!("LANÇAMENTO DE {name}: {}", crate::schedule::day_of(*at)),
                None => format!("LANÇAMENTO DE {name}: CANCELADO"),
            };
            out.push(Change {
                what: format!("!{id}"),
                line,
            });
        }
    }
    for (mark, what, a, b) in [
        ('&', "CENÁRIO", &old.stages, &new.stages),
        ('~', "MÚSICA", &old.songs, &new.songs),
    ] {
        let mut ids: Vec<&String> = a.keys().chain(b.keys()).collect();
        ids.sort();
        ids.dedup();
        let none = Thing::default();
        for id in ids {
            let (x, y) = (a.get(id).unwrap_or(&none), b.get(id).unwrap_or(&none));
            if x == y {
                continue;
            }
            let mut said = Vec::new();
            for (label, x, y) in [("NOME", &x.name, &y.name), ("AUTOR", &x.author, &y.author)] {
                if x != y {
                    said.push(match y {
                        Some(y) => format!("{label}: {y}"),
                        None => format!("{label} ORIGINAL"),
                    });
                }
            }
            if x.hidden != y.hidden {
                said.push(
                    if y.hidden {
                        "ESCONDIDO"
                    } else {
                        "VOLTA A APARECER"
                    }
                    .into(),
                );
            }
            out.push(Change {
                what: format!("{mark}{id}"),
                line: format!("{what} {}: {}", id.to_uppercase(), said.join(" · ")),
            });
        }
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
        w if w.starts_with('%') => {
            let n = &w[1..];
            for (was, now) in [
                (&live.made, &mut draft.made),
                (&live.erased, &mut draft.erased),
            ] {
                now.retain(|x| x != n);
                if was.iter().any(|x| x == n) {
                    now.push(n.to_string());
                }
            }
        }
        l if l.starts_with('!') => put_back(&live.launch, &mut draft.launch, &l[1..]),
        s if s.starts_with('&') => put_back(&live.stages, &mut draft.stages, &s[1..]),
        s if s.starts_with('~') => put_back(&live.songs, &mut draft.songs, &s[1..]),
        k => put_back(&live.fighters, &mut draft.fighters, k),
    }
}

/// `k` as it was in `live`.
fn put_back<T: Clone>(live: &BTreeMap<String, T>, draft: &mut BTreeMap<String, T>, k: &str) {
    match live.get(k) {
        Some(was) => {
            draft.insert(k.to_string(), was.clone());
        }
        None => {
            draft.remove(k);
        }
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
    crate::paint::keep(lib, new, new);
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

// ------------------------------------------------------------ the numbers

const COUNTS: &str = "admin-contagens.json";

/// The downloads as they were counted on a day.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Tally {
    pub when: u64,
    pub items: BTreeMap<String, u64>,
}

/// What was counted before, oldest first.
pub fn tallies(lib: &Library) -> Vec<Tally> {
    std::fs::read_to_string(private(lib, COUNTS))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// Keep a count: one a day, the last of it.
pub fn keep_counts(lib: &Library, c: &crate::admin::Counts) {
    let when = now();
    let mut all = tallies(lib);
    let day = crate::events::today(when);
    all.retain(|t| crate::events::today(t.when) != day);
    all.push(Tally {
        when,
        items: together(&c.items),
    });
    let old = all.len().saturating_sub(KEEP);
    all.drain(..old);
    let done = serde_json::to_string(&all)
        .map_err(std::io::Error::other)
        .and_then(|t| write_private(&private(lib, COUNTS), &t));
    if let Err(e) = done {
        log::warn!("{COUNTS}: {e}");
    }
}

/// Two of the same name count as one.
fn together(items: &[(String, u64)]) -> BTreeMap<String, u64> {
    let mut out = BTreeMap::new();
    for (name, n) in items {
        *out.entry(name.clone()).or_default() += n;
    }
    out
}

/// What each gained since a week ago, or since the first count when there is
/// none that old: most first, and how many days that is.
pub fn growth(all: &[Tally]) -> Option<(Vec<(String, u64)>, u64)> {
    let last = all.last()?;
    let before = &all[..all.len() - 1];
    let week = last.when.saturating_sub(7 * crate::events::DAY);
    let from = before.iter().rev().find(|t| t.when <= week);
    let from = from.or(before.first())?;
    let gained = |(name, n): (&String, &u64)| {
        // (GitHub starts a replaced file over)
        let was = from.items.get(name).copied().filter(|w| w <= n);
        (name.clone(), n - was.unwrap_or(0))
    };
    let mut items: Vec<(String, u64)> = last.items.iter().map(gained).collect();
    items.retain(|i| i.1 > 0);
    items.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let days = ((last.when - from.when + crate::events::DAY / 2) / crate::events::DAY).max(1);
    Some((items, days))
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

    #[test]
    fn days_launches_and_stages_are_changes_that_can_be_undone() {
        use crate::schedule::{Span, set};
        let live = Panel::default();
        let mut p = live.clone();
        p.launch.insert("aurora".into(), 1_798_513_200);
        p.change("Kaito", |f| {
            f.new = true;
            let (from, until) = (1_798_513_200, 1_799_722_800);
            set(f, "new", Span { from, until });
        });
        let night = Thing {
            name: Some("Porto".into()),
            hidden: true,
            ..Default::default()
        };
        p.stages.insert("porto".into(), night.clone());
        p.songs.insert("final".into(), night);
        let all = changes(&live, &p);
        let said: Vec<&str> = all.iter().map(|c| c.line.as_str()).collect();
        assert_eq!(said[0], "NOVIDADE DE 29/12 ATÉ 11/01", "said once");
        assert!(said[1].starts_with("LANÇAMENTO DE ") && said[1].ends_with(": 29/12"));
        assert_eq!(all.len(), 4, "{said:?}");
        for c in &all {
            undo(&live, &mut p, &c.what);
        }
        assert_eq!(changes(&live, &p), []);
        // a mark that stays on, without its days
        let mut a = live.clone();
        a.change("Kaito", |f| {
            f.star = true;
            set(
                f,
                "star",
                Span {
                    from: 1_798_513_200,
                    until: 0,
                },
            );
        });
        let mut b = a.clone();
        b.change("Kaito", |f| set(f, "star", Span::default()));
        assert_eq!(changes(&a, &b)[0].line, "DESTAQUE SEM DATA");
        b.change("Kaito", |f| f.star = false);
        assert_eq!(changes(&a, &b)[0].line, "SEM DESTAQUE");
    }

    #[test]
    fn what_grew_is_counted_from_a_week_ago() {
        let day = crate::events::DAY;
        let tally = |at: u64, items: &[(&str, u64)]| Tally {
            when: at * day,
            items: items.iter().map(|i| (i.0.to_string(), i.1)).collect(),
        };
        let one = tally(100, &[("Kaito", 10)]);
        assert_eq!(growth(std::slice::from_ref(&one)), None);
        let all = [
            one,
            tally(103, &[("Kaito", 20), ("Iara", 50)]),
            // (Iara's file was replaced; Lia is new)
            tally(110, &[("Kaito", 28), ("Iara", 4), ("Lia", 9)]),
        ];
        let (items, days) = growth(&all).unwrap();
        let items: Vec<(&str, u64)> = items.iter().map(|i| (i.0.as_str(), i.1)).collect();
        assert_eq!(
            (items, days),
            (vec![("Lia", 9), ("Kaito", 8), ("Iara", 4)], 7)
        );
        let twice = [("Akemi".to_string(), 3), ("Akemi".to_string(), 4)];
        assert_eq!(together(&twice)["Akemi"], 7);
    }

    #[test]
    fn universes_made_and_erased_are_changes_that_can_be_undone() {
        let mut live = Panel::default();
        live.found("VELHO");
        let mut p = live.clone();
        p.found("LIGA");
        p.erase("VELHO");
        p.erase("NARUTO");
        let all = changes(&live, &p);
        let said: Vec<&str> = all.iter().map(|c| c.line.as_str()).collect();
        assert_eq!(
            said,
            [
                "UNIVERSO LIGA: NOVO",
                "UNIVERSO NARUTO: APAGADO",
                "UNIVERSO VELHO: APAGADO"
            ]
        );
        for c in &all {
            undo(&live, &mut p, &c.what);
        }
        assert_eq!(p, live);
        p.erase("NARUTO");
        let gone = p.clone();
        p.found("NARUTO");
        assert_eq!(changes(&gone, &p)[0].line, "UNIVERSO NARUTO: DE VOLTA");
        assert!(!p.same(&gone));
    }
}
