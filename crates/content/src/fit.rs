//! PREPARE FOR ONLINE: a copy of a fighter that keeps to the servers'
//! fairness rules ([`rugen_fair::fit`]). The original is not touched; the
//! copy names its author, says in its name that it is one, and lists what
//! changed in `online.txt`.
//!
//! Only the changed texts are kept ([`Recipe`], `online/` under the root).
//! The copy itself is put together when a match, a replay or a visitor asks
//! for it, in `cache/online/`, and goes again with [`Library::drop_copies`].
//! Its description stays with the downloaded fighters', by fingerprint, so
//! every lookup by fingerprint finds it.

use std::fs;
use std::path::{Path, PathBuf};

use rugen_fair::fit::set_in_section;
pub use rugen_fair::fit::{Change, Fit};
use rugen_formats::rgc::{self, Archive, Entry, SectionKind, Writer};

use serde::{Deserialize, Serialize};

pub use rugen_fair::balance::Limits;

use crate::{Error, KeyLock, Kind, Library, Manifest, Result};

/// What the copy's id and shown name end in.
pub const ID: &str = "-online";
pub const NAME: &str = " (ON)";
/// The same for a balanced copy.
pub const BALANCED: &str = " (EQ)";
const NOTES: &str = "online.txt";

/// The id of the copy of `id`.
pub fn copy_id(id: &str) -> String {
    format!("{}{ID}", id.trim_end_matches(ID))
}

/// Goes up when copies come out otherwise and the old ones should not be
/// used. 1: hits the analysis misread were raised to 350. 2: a copy says
/// which fighter it was made from ([`FROM`]).
const RULES: u32 = 2;
/// `[Info]` of a copy: the fingerprint of its original. Servers with only the
/// catalogue's fighters look at it.
const FROM: &str = "wugen.from";

/// How to make the copy of a fighter again.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Recipe {
    /// The original's id and fingerprint.
    id: String,
    from: String,
    /// The changed texts (path, base64).
    texts: Vec<(String, String)>,
    name: String,
    notes: String,
    /// For servers that play balanced ([`rugen_fair::balance`]).
    #[serde(default)]
    balanced: bool,
    /// By which limits.
    #[serde(default)]
    limits: Limits,
    /// The [`RULES`] it was made by (0: before they were counted).
    #[serde(default)]
    rules: u32,
}

fn plan(def: &Path, balanced: Option<&Limits>) -> Result<(Vec<rugen_fair::fit::Edited>, Fit)> {
    let other = |e: rugen_fair::Error| Error::Other(e.to_string());
    let files =
        rugen_fair::files::content_files(rugen_fair::Kind::Char, def, None).map_err(other)?;
    match balanced {
        Some(limits) => rugen_fair::balance::plan(&files, limits).map_err(other),
        None => rugen_fair::fit::plan(&files).map_err(other),
    }
}

/// The changes in words, one a line.
pub fn notes(fit: &Fit) -> String {
    let mut out = String::from("Edited by Wugen (PREPARE FOR ONLINE) for the fairness rules.\n\n");
    for c in &fit.changes {
        out += &match c {
            Change::Off { code, state } => format!("state {state}: {code} switched off\n"),
            Change::Less {
                code,
                state,
                from,
                to,
            } => format!("state {state}: {code}: {from} -> {to}\n"),
            Change::Stat { name, from, to } => format!("{name}: {from} -> {to}\n"),
        };
    }
    out
}

/// What the copy of the fighter `id` at `content` is made of.
fn recipe(
    id: &str,
    from: &str,
    content: &Path,
    balanced: Option<&Limits>,
) -> Result<(Recipe, Fit)> {
    let meta = Archive::open(content)?.meta()?;
    let def = content.join(&meta.def);
    let (edited, fit) = plan(&def, balanced)?;
    let mut texts: Vec<(String, String)> = Vec::new();
    for (p, bytes) in edited {
        let r = p
            .strip_prefix(content)
            .map_err(|_| Error::Other(format!("{}: outside", p.display())))?;
        let r = rgc::canon(&r.to_string_lossy());
        texts.push((r, rugen_proto::b64_encode(&bytes)));
    }
    let end = if balanced.is_some() { BALANCED } else { NAME };
    let name = format!("{}{end}", meta.name.trim_end_matches(end).trim());
    let text = rugen_formats::vfs::read(&def).map_err(|e| Error::Other(e.to_string()))?;
    let quoted = format!("\"{}\"", name.replace('"', ""));
    texts.push((
        rgc::canon(&meta.def),
        rugen_proto::b64_encode(&set_in_section(
            &rename(&text, &quoted, name.is_ascii()),
            "info",
            FROM,
            from,
        )),
    ));
    let r = Recipe {
        id: id.into(),
        from: from.into(),
        texts,
        name,
        notes: notes(&fit),
        balanced: balanced.is_some(),
        limits: balanced.copied().unwrap_or_default(),
        rules: RULES,
    };
    Ok((r, fit))
}

/// Put the copy of `content` together at `out`: its fingerprint.
fn build(content: &Path, r: &Recipe, out: &Path) -> Result<String> {
    let a = Archive::open(content)?;
    let mut meta = a.meta()?;
    meta.source = copy_id(&r.id);
    meta.name = r.name.clone();
    let mut new = Vec::new();
    for (p, text) in &r.texts {
        let bytes = rugen_proto::b64_decode(text)
            .ok_or_else(|| Error::Other(format!("{}: damaged copy notes", r.id)))?;
        new.push((p.clone(), bytes));
    }
    let done = write(&a, &meta, &new, &r.notes, out);
    rugen_formats::vfs::forget(out);
    done.inspect_err(|_| {
        let _ = fs::remove_file(out);
    })
}

/// The def with the shown name; one we cannot write in its encoding stays.
fn rename(def: &[u8], quoted: &str, ascii: bool) -> Vec<u8> {
    if ascii {
        set_in_section(def, "info", "displayname", quoted)
    } else {
        def.to_vec()
    }
}

fn write(
    a: &Archive,
    meta: &rgc::Meta,
    new: &[(String, Vec<u8>)],
    notes: &str,
    tmp: &Path,
) -> Result<String> {
    let mut w = Writer::create(tmp, a.kind)?;
    w.add_meta(meta)?;
    for e in &a.entries {
        match e.kind {
            // the compiled states are the old ones: compiled again on use
            SectionKind::Meta | SectionKind::Logic => continue,
            _ if rgc::canon(&e.path) == NOTES => continue,
            _ => {}
        }
        if let Some((_, bytes)) = new.iter().find(|(p, _)| *p == rgc::canon(&e.path)) {
            let mut n = Entry::new(SectionKind::File, &e.path);
            n.hash = rgc::sha256(bytes);
            w.add(n, bytes, rgc::level())?;
        } else {
            w.add_stored(e.clone(), &a.read_raw(e)?)?;
        }
    }
    let mut n = Entry::new(SectionKind::File, NOTES);
    n.hash = rgc::sha256(notes.as_bytes());
    w.add(n, notes.as_bytes(), rgc::level())?;
    w.finish([0; 32])?;
    // now that it reads back, what it is
    let back = Archive::open(tmp)?;
    let fp = crate::convert::fingerprint_in(&back, tmp, &meta.def).map_err(Error::Other)?;
    let raw = rugen_proto::from_hex(&fp)
        .and_then(|b| <[u8; 32]>::try_from(b).ok())
        .unwrap_or([0; 32]);
    rgc::set_fingerprint(tmp, raw)?;
    Ok(fp)
}

/// Was the file at `p` made by an earlier version, which kept whole copies
/// in `chars/`?
pub(crate) fn is_old_copy(p: &Path) -> bool {
    rugen_formats::vfs::archive(p)
        .ok()
        .and_then(|a| a.meta().ok())
        .is_some_and(|m| m.source.ends_with(ID) && m.name.ends_with(NAME))
}

impl Library {
    fn recipes_dir(&self) -> PathBuf {
        self.root.join("online")
    }

    fn copies_dir(&self) -> PathBuf {
        self.cache_dir().join("online")
    }

    /// Every recipe: its file and the fingerprint of the copy it makes
    /// (`<id>.<fingerprint>.json`).
    fn recipes(&self) -> Vec<(PathBuf, String)> {
        let Ok(rd) = fs::read_dir(self.recipes_dir()) else {
            return Vec::new();
        };
        rd.flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                let (_, fp) = name.strip_suffix(".json")?.rsplit_once('.')?;
                rugen_proto::is_fingerprint(fp).then(|| (e.path(), fp.to_string()))
            })
            .collect()
    }

    fn read_recipe(p: &Path) -> Option<Recipe> {
        serde_json::from_slice(&fs::read(p).ok()?).ok()
    }

    /// Prepare fighter `id` for online play: its copy, ready to use, and
    /// what changed.
    pub fn online_copy(&self, id: &str) -> Result<(PathBuf, Manifest, Fit)> {
        self.copy_for(id, None)
    }

    /// The balanced copy of `entry`, made now if there is none of the
    /// fighter as it is.
    pub fn balanced_copy(
        &self,
        entry: &crate::Entry,
        limits: &Limits,
    ) -> Result<(PathBuf, Manifest)> {
        let limits = Some(&limits.of_copies());
        if let Some(found) = self.ready_copy(entry, limits)? {
            return Ok(found);
        }
        self.copy_for(&entry.id, limits).map(|(d, m, _)| (d, m))
    }

    fn copy_for(&self, id: &str, balanced: Option<&Limits>) -> Result<(PathBuf, Manifest, Fit)> {
        let entry = self
            .find_char(id)
            .ok_or_else(|| Error::Other(format!("{id}: not installed")))?;
        if copy_id(&entry.id) == entry.id {
            return Err(Error::Other(format!("{id}: is a copy already")));
        }
        let (content, from) = self.original(&entry)?;
        let (r, fit) = recipe(&entry.id, &from, &content, balanced)?;
        let (dir, m) = self.assemble(&content, &r, None)?;
        let fp = m.fingerprint.clone().unwrap_or_default();
        // written whole or not at all
        let new = self
            .recipes_dir()
            .join(format!("{}.{fp}.json", crate::sanitize(&r.id)));
        fs::create_dir_all(self.recipes_dir())?;
        let tmp = new.with_extension("tmp");
        let text = serde_json::to_vec(&r).map_err(|e| Error::Other(e.to_string()))?;
        fs::write(&tmp, text)?;
        fs::rename(&tmp, &new)?;
        // (of the balanced ones, the usual limits and one server's others stay)
        let usual = |r: &Recipe| r.limits == Limits::default();
        let old = |o: Recipe| {
            o.id == r.id && o.balanced == r.balanced && (o.rules != RULES || usual(&o) == usual(&r))
        };
        for (p, _) in self.recipes() {
            if p != new && Self::read_recipe(&p).is_some_and(old) {
                let _ = fs::remove_file(p);
            }
        }
        Ok((dir, m, fit))
    }

    /// The content file and fingerprint of an entry.
    fn original(&self, entry: &crate::Entry) -> Result<(PathBuf, String)> {
        let (_, m) = self.prepare_char(entry)?;
        m.content
            .zip(m.fingerprint)
            .ok_or_else(|| Error::Other(format!("{}: no content file", entry.id)))
    }

    /// The copy of `entry` for online play, when one was prepared from the
    /// fighter as it is now, by the rules of now.
    pub fn for_online(&self, entry: &crate::Entry) -> Result<Option<(PathBuf, Manifest)>> {
        if let Some(found) = self.ready_copy(entry, None)? {
            return Ok(Some(found));
        }
        // made by the rules before these, which only did not say from whom
        let before = |r: &Recipe| r.id == entry.id && !r.balanced && r.rules == 1;
        let mut recipes = self.recipes().into_iter();
        let Some(old) = recipes.find_map(|(p, _)| Self::read_recipe(&p).filter(before)) else {
            return Ok(None);
        };
        if self.original(entry)?.1 != old.from {
            return Ok(None);
        }
        self.copy_for(&entry.id, None).map(|(d, m, _)| Some((d, m)))
    }

    /// Does the prepared fighter with this fingerprint keep to the balanced
    /// limits? `Err`: what does not.
    pub fn keeps_balance(&self, fp: &str, limits: &Limits) -> std::result::Result<(), String> {
        let def = self.def_for_fingerprint(fp).ok_or("not here")?;
        rugen_fair::files::content_files(rugen_fair::Kind::Char, &def, None)
            .and_then(|f| rugen_fair::balance::kept(&f, limits))
            .map_err(|e| e.to_string())?
    }

    /// The fingerprint of the original that `fp` is, or says to be a copy of.
    pub fn original_of(&self, fp: &str) -> String {
        self.def_for_fingerprint(fp)
            .and_then(|def| rugen_formats::vfs::read(&def).ok())
            .and_then(|text| rugen_fair::fit::get_in_section(&text, "info", FROM))
            .filter(|from| rugen_proto::is_fingerprint(from))
            .unwrap_or_else(|| fp.to_string())
    }

    fn ready_copy(
        &self,
        entry: &crate::Entry,
        balanced: Option<&Limits>,
    ) -> Result<Option<(PathBuf, Manifest)>> {
        for (p, fp) in self.recipes() {
            let Some(r) = Self::read_recipe(&p)
                .filter(|r| r.id == entry.id && r.rules == RULES)
                .filter(|r| r.balanced.then_some(&r.limits) == balanced)
            else {
                continue;
            };
            let (content, from) = self.original(entry)?;
            if from == r.from {
                return match self.cached(&fp) {
                    Some(found) => Ok(Some(found)),
                    None => self.assemble(&content, &r, Some(&fp)).map(Some),
                };
            }
        }
        Ok(None)
    }

    /// The copy with this fingerprint, put together again if it can be.
    pub(crate) fn copy_again(&self, fp: &str) -> Option<(PathBuf, Manifest)> {
        let (p, _) = self.recipes().into_iter().find(|(_, f)| f == fp)?;
        let r = Self::read_recipe(&p)?;
        let (content, from) = self.original(&self.find_char(&r.id)?).ok()?;
        if from != r.from {
            return None;
        }
        self.assemble(&content, &r, Some(fp))
            .inspect_err(|e| log::warn!("online copy of {}: {e}", r.id))
            .ok()
    }

    /// Make at `out` (an `.rgc`) the copy another player's game makes of the
    /// fighter `id` at `content`, whose fingerprint is `from`: the
    /// fingerprint it came out with. A recipe always makes the same copy, so
    /// it does not have to be sent to who has the original.
    pub fn copy_of(
        &self,
        id: &str,
        content: &Path,
        from: &str,
        balanced: Option<&Limits>,
        out: &Path,
    ) -> Result<String> {
        let limits = balanced.map(|l| l.of_copies());
        let (r, _) = recipe(id, from, content, limits.as_ref())?;
        build(content, &r, out)
    }

    /// Put a copy together in `cache/online/` and describe it. `want`: the
    /// fingerprint it must have.
    fn assemble(
        &self,
        content: &Path,
        r: &Recipe,
        want: Option<&str>,
    ) -> Result<(PathBuf, Manifest)> {
        let _guard = KeyLock::take(format!("online:{}", r.id));
        // another thread was faster
        if let Some(found) = want.and_then(|fp| self.cached(fp)) {
            return Ok(found);
        }
        let dir = self.copies_dir();
        fs::create_dir_all(&dir)?;
        let tmp = dir.join(format!(
            ".{}.{}.rgc",
            crate::sanitize(&r.id),
            std::process::id()
        ));
        let _ = fs::remove_file(&tmp);
        let fp = build(content, r, &tmp)?;
        if want.is_some_and(|w| w != fp) {
            let _ = fs::remove_file(&tmp);
            return Err(Error::Other(format!(
                "{}: the copy came out different",
                r.id
            )));
        }
        let out = dir.join(format!("{fp}.rgc"));
        fs::rename(&tmp, &out)?;
        rugen_formats::vfs::forget(&out);
        let home = self.net_dir(false).join(&fp);
        let id = copy_id(&r.id);
        let mut m = match crate::read_any_manifest(&home) {
            Some(m) if m.readable() && m.fingerprint.as_deref() == Some(&fp) => m,
            _ => self.describe(&out, &home, &id, false, Some(fp))?,
        };
        m.id = id;
        m.source_hash = crate::content_key(&out)?;
        m.content = Some(out.clone());
        Self::save_manifest(&home, &m)?;
        crate::remember(&out, &home);
        Ok((home, m))
    }

    /// Give back the room of the copies put together so far. Only while no
    /// fight is on: they are made again when asked for.
    pub fn drop_copies(&self) {
        let Ok(rd) = fs::read_dir(self.copies_dir()) else {
            return;
        };
        for e in rd.flatten() {
            rugen_formats::vfs::forget(&e.path());
            let _ = fs::remove_file(e.path());
        }
    }

    /// Whole copies an earlier version left in `chars/`: keep the recipe,
    /// and remove the file only when the recipe makes that very fighter.
    pub fn adopt_copies(&self) {
        for e in Self::scan(&self.chars_dir(), "rgc") {
            let base = e.id.trim_end_matches(ID);
            if e.kind != Kind::Content || base == e.id || !is_old_copy(&e.source) {
                continue;
            }
            let Some(orig) = self.find_char(base) else {
                continue;
            };
            let same = self.original(&e).and_then(|(_, old)| {
                let ready = self.recipes().iter().any(|(_, fp)| *fp == old);
                let made = |m: Manifest| m.fingerprint.as_deref() == Some(old.as_str());
                Ok(ready || made(self.online_copy(&orig.id)?.1))
            });
            match same {
                Ok(true) => {
                    rugen_formats::vfs::forget(&e.source);
                    let gone = fs::remove_file(&e.source);
                    log::info!("{}: now made when needed ({gone:?})", e.id);
                }
                Ok(false) => log::warn!("{}: another version, left as it is", e.id),
                Err(err) => log::warn!("{}: left as it is: {err}", e.id),
            }
        }
    }
}
