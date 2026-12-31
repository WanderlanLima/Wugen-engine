//! The owner's panel: what the project's owner decides about the game for
//! every player (names, universes, who is hidden or under maintenance, which
//! forms share a card...), written in the Modo Adm ([`crate::adminscreen`]).
//!
//! `painel.json` lies on the `conteudo` release of Wugen-conteudo. It is
//! signed: the code is public, so the game takes it only from a key of
//! `owner.keys`, or from the one kept on this very device (the owner sees
//! what was published before a build knows the key). An older one than the
//! one held is refused.
//!
//! A fighter is dressed ([`dress`]) wherever its manifest is read for the
//! menus; the files and the fight itself never change.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use rugen_content::{Entry, Library, Manifest};
use rugen_fair::trust::{self, PublicKey};
use rugen_proto::SignedBlob;
use serde::{Deserialize, Serialize};

use crate::catalog::Kind;
use crate::universe::key;

pub const FILE: &str = "painel.json";
pub const PURPOSE: &str = "wugen-panel";
const URL: &str =
    "https://github.com/WanderlanLima/Wugen-conteudo/releases/download/conteudo/painel.json";
pub const VERSION: u32 = 1;
const MAX: u64 = 8 << 20;
/// The verdict of a fighter under maintenance: greyed and passed over like
/// one that does not run.
const PAUSED: &str = "paused";

fn no(b: &bool) -> bool {
    !*b
}

/// What the owner says about one fighter; what is not said stays as it is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fighter {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub world: Option<String>,
    /// Not in the game's menus, though its file stays.
    #[serde(skip_serializing_if = "no")]
    pub hidden: bool,
    /// On show, but nobody can take it.
    #[serde(skip_serializing_if = "no")]
    pub paused: bool,
    #[serde(skip_serializing_if = "no")]
    pub boss: bool,
    #[serde(skip_serializing_if = "no")]
    pub new: bool,
    #[serde(skip_serializing_if = "no")]
    pub star: bool,
    /// Stronger or weaker, outside the online ([`crate::tune`]).
    #[serde(skip_serializing_if = "crate::tune::Tune::is_normal")]
    pub tune: crate::tune::Tune,
    /// What its moves leave on an Arena Brawl's ground ([`crate::paint`]).
    #[serde(skip_serializing_if = "crate::paint::Said::is_empty")]
    pub paint: crate::paint::Said,
    /// Its picture in the menus.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub art: Option<crate::cardart::Art>,
    /// The days its marks hold on ([`crate::schedule`]).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub days: BTreeMap<String, crate::schedule::Span>,
}

/// What the owner says about a stage or a song.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Thing {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// Not on offer; who has it keeps it.
    #[serde(skip_serializing_if = "no")]
    pub hidden: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Panel {
    pub version: u32,
    /// Goes up with every publication.
    pub serial: u64,
    /// Unix seconds.
    pub when: u64,
    /// By [`key`] of the id.
    pub fighters: BTreeMap<String, Fighter>,
    /// Fighters that come before the others of their universe, in order.
    pub first: Vec<String>,
    /// The same for the universes.
    pub worlds: Vec<String>,
    /// Universes the owner made: they are there without a fighter too.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub made: Vec<String>,
    /// Universes taken out: whoever is still said to be in one is in none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub erased: Vec<String>,
    /// Forms that share a card, and fighters with a card of their own
    /// ([`crate::variants`]).
    pub together: Vec<Vec<String>>,
    pub apart: Vec<String>,
    /// Notices, events and the fighter of the week, by an id of their own.
    pub events: BTreeMap<String, crate::events::Event>,
    /// What is closed.
    pub control: crate::control::Control,
    /// When each file held back joins the game, by [`id_key`].
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub launch: BTreeMap<String, u64>,
    /// By [`id_key`].
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub stages: BTreeMap<String, Thing>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub songs: BTreeMap<String, Thing>,
}

/// The id a panel knows a fighter by: the copy for online play goes with the
/// original.
pub fn id_key(id: &str) -> String {
    key(id.trim_end_matches(rugen_content::fit::ID))
}

impl Panel {
    pub fn fighter(&self, id: &str) -> Option<&Fighter> {
        self.fighters.get(&id_key(id))
    }

    /// Change what is said about `id`; saying nothing is not kept.
    pub fn change(&mut self, id: &str, f: impl FnOnce(&mut Fighter)) {
        let k = id_key(id);
        let mut it = self.fighters.remove(&k).unwrap_or_default();
        f(&mut it);
        if it != Fighter::default() {
            self.fighters.insert(k, it);
        }
    }

    /// The stages, or the songs.
    pub fn things(&self, kind: Kind) -> &BTreeMap<String, Thing> {
        match kind {
            Kind::Music => &self.songs,
            _ => &self.stages,
        }
    }

    pub fn thing(&self, kind: Kind, id: &str) -> Option<&Thing> {
        self.things(kind).get(&id_key(id))
    }

    pub fn change_thing(&mut self, kind: Kind, id: &str, f: impl FnOnce(&mut Thing)) {
        let all = match kind {
            Kind::Music => &mut self.songs,
            _ => &mut self.stages,
        };
        let k = id_key(id);
        let mut it = all.remove(&k).unwrap_or_default();
        f(&mut it);
        if it != Thing::default() {
            all.insert(k, it);
        }
    }

    /// Make a universe, or bring back one that was taken out.
    pub fn found(&mut self, name: &str) {
        self.erased.retain(|n| n != name);
        if !self.made.iter().any(|n| n == name) {
            self.made.push(name.to_string());
        }
    }

    pub fn founded(&self, name: &str) -> bool {
        self.made.iter().any(|n| n == name)
    }

    pub fn erase(&mut self, name: &str) {
        self.made.retain(|n| n != name);
        if !self.erased.iter().any(|n| n == name) {
            self.erased.push(name.to_string());
        }
    }

    pub fn place(&self, id: &str) -> usize {
        let k = id_key(id);
        let at = self.first.iter().position(|f| *f == k);
        at.unwrap_or(usize::MAX)
    }

    /// The same decisions, whenever they were published.
    pub fn same(&self, o: &Panel) -> bool {
        self.fighters == o.fighters
            && (&self.first, &self.worlds) == (&o.first, &o.worlds)
            && (&self.made, &self.erased) == (&o.made, &o.erased)
            && (&self.together, &self.apart) == (&o.together, &o.apart)
            && self.events == o.events
            && self.control == o.control
            && self.launch == o.launch
            && (&self.stages, &self.songs) == (&o.stages, &o.songs)
    }

    /// Name, author, picture, maintenance.
    fn dress(&self, m: &mut Manifest) {
        let Some(f) = self.fighter(&m.id) else { return };
        if let Some(n) = &f.name {
            m.display_name.clone_from(n);
        }
        if let Some(a) = &f.author {
            m.author.clone_from(a);
        }
        if let Some(a) = &f.art {
            crate::cardart::dress(a, m);
        }
        if f.paused {
            m.verify = Some(rugen_content::VerifyInfo {
                verdict: "broken".into(),
                issues: vec![PAUSED.into()],
                engine_version: String::new(),
                schema: String::new(),
                when: 0,
            });
        }
    }
}

/// Is this one of the owner's keys?
fn trusted(k: &PublicKey, own: Option<&PublicKey>) -> bool {
    own == Some(k) || in_build(k)
}

/// The owner's devices this build knows.
fn known() -> impl Iterator<Item = PublicKey> {
    include_str!("owner.keys")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(PublicKey::parse)
}

/// This build takes the panels `k` signs.
pub fn in_build(k: &PublicKey) -> bool {
    known().any(|o| o == *k)
}

/// What `k` signs would be refused by every player: the game knows other
/// devices of the owner's, not this one.
pub fn refused(k: &PublicKey) -> bool {
    known().next().is_some() && !in_build(k)
}

/// A signed panel's content, if its owner signed it.
pub fn open(text: &str, own: Option<&PublicKey>) -> anyhow::Result<Panel> {
    let blob: SignedBlob = serde_json::from_str(text)?;
    let (p, k) = trust::open::<Panel>(&blob, PURPOSE, None)?;
    anyhow::ensure!(trusted(&k, own), "signed by {k}, not by the owner");
    readable(p)
}

fn readable(p: Panel) -> anyhow::Result<Panel> {
    anyhow::ensure!(
        p.version == VERSION,
        "version {}, this game reads {VERSION}",
        p.version
    );
    Ok(p)
}

/// A panel signed by a device the game no longer knows, for the owner to sign
/// again: only on one it does know (`mine`), from the owner's own release.
/// Never what a player's game believes.
pub fn left_behind(text: &str, mine: bool) -> anyhow::Result<Panel> {
    anyhow::ensure!(mine, "this device cannot publish either");
    let blob: SignedBlob = serde_json::from_str(text)?;
    readable(trust::open::<Panel>(&blob, PURPOSE, None)?.0)
}

/// What holds now, and what that was made of: the panel as it was published
/// and the moment something of it begins or ends.
#[derive(Default)]
struct Force {
    now: Option<Arc<Panel>>,
    whole: Panel,
    turns: Option<u64>,
    /// The owner looks at a draft as the players would see it.
    look: Option<Arc<Panel>>,
}

static NOW: RwLock<Option<Force>> = RwLock::new(None);

fn with<T>(f: impl FnOnce(&mut Force) -> T) -> T {
    let mut now = NOW.write().unwrap_or_else(|e| e.into_inner());
    f(now.get_or_insert_default())
}

/// The panel in force (an empty one before any).
pub fn get() -> Arc<Panel> {
    let f = NOW.read().unwrap_or_else(|e| e.into_inner());
    let on = f.as_ref().and_then(|f| f.look.clone().or(f.now.clone()));
    on.unwrap_or_default()
}

/// Of the panel published last, as far as this game knows.
pub fn serial() -> u64 {
    with(|f| f.whole.serial)
}

/// Put `p` in force; the menus look again when it says something else.
pub fn set(p: Panel) {
    let time = trust::now();
    let new = with(|f| {
        let on = crate::schedule::at(&p, time);
        let new = f.now.as_ref().is_none_or(|n| !n.same(&on));
        f.turns = crate::schedule::next(&p, time);
        (f.now, f.whole) = (Some(Arc::new(on)), p);
        new && f.look.is_none()
    });
    if new {
        moved();
    }
}

/// A day that began may turn marks on or off.
pub fn turn() {
    let due = {
        let f = NOW.read().unwrap_or_else(|e| e.into_inner());
        let at = f.as_ref().and_then(|f| f.turns);
        at.is_some_and(|t| t <= trust::now())
    };
    if due {
        let whole = with(|f| std::mem::take(&mut f.whole));
        set(whole);
    }
}

/// The menus show `p` (the owner's draft), or again what is in force. It is
/// kept nowhere: the game that opens next knows nothing of it.
pub fn look(p: Option<Panel>) {
    let time = trust::now();
    let on = p.map(|p| Arc::new(crate::schedule::at(&p, time)));
    let some = on.is_some();
    if with(|f| std::mem::replace(&mut f.look, on).is_some()) || some {
        moved();
    }
}

pub fn looking() -> bool {
    let f = NOW.read().unwrap_or_else(|e| e.into_inner());
    f.as_ref().is_some_and(|f| f.look.is_some())
}

fn moved() {
    if let Some(c) = crate::catalog::get() {
        c.settle();
    }
    crate::prepare::catalog_moved();
}

fn kept(lib: &Library) -> PathBuf {
    lib.cache_dir().join("catalog").join(FILE)
}

/// Read the panel kept here (at launch, before the menus).
pub fn read_kept(lib: &Library) {
    crate::cardart::start(lib);
    crate::showcase::start(lib);
    crate::paint::start(lib);
    if let Ok(text) = std::fs::read_to_string(kept(lib)) {
        match open(&text, crate::admin::own_key(lib).as_ref()) {
            Ok(p) => set(p),
            Err(e) => log::warn!("{FILE}: {e:#}"),
        }
    }
}

/// Take a panel as it was published: it is checked, newer than the one in
/// force, and kept.
pub fn take(lib: &Library, text: &str) -> anyhow::Result<()> {
    let p = open(text, crate::admin::own_key(lib).as_ref())?;
    let have = serial();
    anyhow::ensure!(p.serial >= have, "serial {} after {have}", p.serial);
    let file = kept(lib);
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = file.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, &file)?;
    log::info!("panel {} ({} fighters)", p.serial, p.fighters.len());
    set(p);
    Ok(())
}

/// The published one, from the catalogue's thread. None there yet is no
/// error: the one kept stays.
pub fn refresh(lib: &Library) {
    let url = std::env::var("WUGEN_PANEL").unwrap_or_else(|_| URL.into());
    if url.is_empty() {
        return;
    }
    let got = rugen_update::net::fetch_text(&url, MAX).and_then(|t| take(lib, &t));
    if let Err(e) = got {
        log::info!("panel: {e:#}");
    }
    crate::cardart::fetch(lib);
    crate::showcase::fetch(lib);
}

// ------------------------------------------------------------- the menus

/// As the owner wants it shown.
pub fn dress(m: &mut Manifest) {
    get().dress(m);
}

pub fn hidden(id: &str) -> bool {
    get().fighter(id).is_some_and(|f| f.hidden)
}

/// A stage or a song, as the owner has it.
pub fn thing(kind: Kind, id: &str) -> Option<Thing> {
    get().thing(kind, id).cloned()
}

/// Not on offer, whatever it is.
pub fn put_away(kind: Kind, id: &str) -> bool {
    match kind {
        Kind::Char => hidden(id),
        _ => thing(kind, id).is_some_and(|t| t.hidden),
    }
}

/// A stage in the menus.
pub fn dress_stage(id: &str, m: &mut Manifest) {
    let Some(t) = thing(Kind::Stage, id) else {
        return;
    };
    if let Some(n) = t.name {
        m.display_name = n;
    }
    if let Some(a) = t.author {
        m.author = a;
    }
}

/// Its owner closed it for now (not a fighter that does not run).
pub fn is_paused(m: &Manifest) -> bool {
    let v = m.verify.as_ref();
    v.is_some_and(|v| v.is_broken() && v.issues.iter().any(|i| i == PAUSED))
}

/// Neither hidden nor under maintenance.
pub fn plays(id: &str) -> bool {
    get().fighter(id).is_none_or(|f| !f.hidden && !f.paused)
}

/// The fighters here the computer may bring.
pub fn chars(lib: &Library) -> Vec<Entry> {
    let p = get();
    let all = lib.chars();
    let free = |e: &&Entry| p.fighter(&e.id).is_none_or(|f| !f.hidden && !f.paused);
    let some: Vec<Entry> = all.iter().filter(free).cloned().collect();
    // (somebody has to fight)
    if some.is_empty() { all } else { some }
}

/// The name of a fighter by its id, when the owner gave it one.
pub fn name(id: &str) -> Option<String> {
    get().fighter(id)?.name.clone()
}

/// A fighter in a fight, by its folder (`chars/Kaito.rgc/...`).
pub fn fight_name(d: &rugen_sim::CharData) -> String {
    name(&dir_id(&d.dir)).unwrap_or_else(|| d.display_name.clone())
}

/// The id of the fighter whose files are in `dir`: a content file of
/// `chars/`, or the copy the game made of a zip or a folder
/// (`cache/rgc/chars/kaito-08eecaa312.rgc`).
pub fn dir_id(dir: &Path) -> String {
    let content = dir.ancestors().find(|p| {
        p.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("rgc") || e.eq_ignore_ascii_case("zip"))
    });
    let Some(path) = content else {
        let name = dir.file_name().unwrap_or_default();
        return name.to_string_lossy().to_string();
    };
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let copy = path.parent().is_some_and(|p| p.ends_with("rgc/chars"));
    let hash = |h: &str| h.len() >= 8 && h.bytes().all(|b| b.is_ascii_hexdigit());
    match name.rsplit_once('-') {
        Some((id, h)) if copy && hash(h) => id.to_string(),
        _ => name.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rugen_fair::trust::SigningKey;

    fn signed(p: &Panel, k: &SigningKey) -> String {
        serde_json::to_string(&k.sign(PURPOSE, p).unwrap()).unwrap()
    }

    #[test]
    fn only_the_owner_is_believed() {
        let (owner, other) = (
            SigningKey::from_seed([7; 32]),
            SigningKey::from_seed([8; 32]),
        );
        let mut p = Panel {
            version: VERSION,
            serial: 3,
            ..Default::default()
        };
        p.change("Kaito", |f| f.name = Some("KAITO REI".into()));
        let own = owner.public();
        assert_eq!(open(&signed(&p, &owner), Some(&own)).unwrap(), p);
        assert!(open(&signed(&p, &other), Some(&own)).is_err(), "a stranger");
        assert!(open(&signed(&p, &owner), None).is_err(), "not in the build");
        // the development key is public: it must never be the owner's
        assert!(!in_build(&SigningKey::dev().public()));
        // every line of the file is a key, and a new device is not one yet
        assert_eq!(
            known().count(),
            include_str!("owner.keys")
                .lines()
                .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
                .count()
        );
        assert!(refused(&own) && known().all(|k| !refused(&k)));
        let forged = signed(&p, &owner).replace("KAITO REI", "KAITO MAU");
        assert!(open(&forged, Some(&own)).is_err(), "changed on the way");
        let feed = owner.sign("truth", &p).unwrap();
        let feed = serde_json::to_string(&feed).unwrap();
        assert!(
            open(&feed, Some(&own)).is_err(),
            "signed for something else"
        );
        // the device that signed it was taken off the list
        assert_eq!(left_behind(&signed(&p, &other), true).unwrap(), p);
        assert!(left_behind(&signed(&p, &other), false).is_err());
        assert!(left_behind(&forged, true).is_err(), "changed on the way");
        p.version = 9;
        assert!(open(&signed(&p, &owner), Some(&own)).is_err(), "too new");
        assert!(left_behind(&signed(&p, &owner), true).is_err(), "too new");
    }

    #[test]
    fn a_fighter_is_dressed_and_nothing_is_kept_of_nothing() {
        let mut p = Panel::default();
        p.change("Zero (MMZ)", |f| {
            f.name = Some("ZERO".into());
            f.author = Some("Eu".into());
            f.paused = true;
        });
        let e = Entry {
            id: "zero_mmz".into(),
            source: PathBuf::new(),
            kind: rugen_content::Kind::Content,
        };
        let mut m = crate::prepare::placeholder(&e, false);
        p.dress(&mut m);
        assert_eq!((m.display_name.as_str(), m.author.as_str()), ("ZERO", "Eu"));
        assert!(is_paused(&m));
        p.change("zero_mmz", |f| *f = Fighter::default());
        assert!(p.same(&Panel::default()));
        assert_eq!(dir_id(Path::new("/x/chars/Kaito.rgc/files")), "Kaito");
        assert_eq!(dir_id(Path::new("/x/chars/Kaito")), "Kaito");
        let copy = "/x/cache/rgc/chars/Kaito-X-08eecaa312.rgc";
        assert_eq!(dir_id(Path::new(copy)), "Kaito-X");
        // (a name is a name, whatever it looks like)
        let own = "/x/chars/Kaito-08eecaa312.rgc";
        assert_eq!(dir_id(Path::new(own)), "Kaito-08eecaa312");
    }
}
