//! PREPARE FOR ONLINE: a copy of a fighter that keeps to the servers'
//! fairness rules ([`rugen_fair::fit`]). The original is not touched; the
//! copy names its author, says in its name that it is one, and lists what
//! changed in `online.txt`.

use std::path::{Path, PathBuf};

use rugen_fair::fit::set_in_section;
pub use rugen_fair::fit::{Change, Fit};
use rugen_formats::rgc::{self, Archive, Entry, SectionKind, Writer};

use crate::{Error, Library, Result};

/// What the copy's id and shown name end in.
pub const ID: &str = "-online";
pub const NAME: &str = " (ON)";
const NOTES: &str = "online.txt";

/// The id of the copy of `id`.
pub fn copy_id(id: &str) -> String {
    format!("{}{ID}", id.trim_end_matches(ID))
}

/// What a copy of the fighter at `content` (an `.rgc`) would change.
pub fn preview(content: &Path) -> Result<Fit> {
    let meta = Archive::open(content).and_then(|a| a.meta())?;
    Ok(plan(&content.join(&meta.def))?.1)
}

fn plan(def: &Path) -> Result<(Vec<rugen_fair::fit::Edited>, Fit)> {
    let other = |e: rugen_fair::Error| Error::Other(e.to_string());
    let files =
        rugen_fair::files::content_files(rugen_fair::Kind::Char, def, None).map_err(other)?;
    rugen_fair::fit::plan(&files).map_err(other)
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

/// Write the copy of `content` at `out`.
pub fn write_copy(content: &Path, out: &Path) -> Result<Fit> {
    let a = Archive::open(content)?;
    let mut meta = a.meta()?;
    let def = content.join(&meta.def);
    let (edited, fit) = plan(&def)?;
    let rel = |p: &Path| -> Option<String> {
        let r = p.strip_prefix(content).ok()?;
        Some(rgc::canon(&r.to_string_lossy()))
    };
    let mut new: Vec<(String, Vec<u8>)> = Vec::new();
    for (p, bytes) in edited {
        let r = rel(&p).ok_or_else(|| Error::Other(format!("{}: outside", p.display())))?;
        new.push((r, bytes));
    }
    let shown = format!("{}{NAME}", meta.name.trim_end_matches(NAME).trim());
    let text = rugen_formats::vfs::read(&def).map_err(|e| Error::Other(e.to_string()))?;
    let quoted = format!("\"{}\"", shown.replace('"', ""));
    new.push((
        rgc::canon(&meta.def),
        rename(&text, &quoted, shown.is_ascii()),
    ));
    meta.source = format!("{}{ID}", rgc_name(content));
    meta.name = shown;

    // hidden from the library, and named so that it reads as content
    let tmp = out.with_file_name(format!(".{}.{}.rgc", rgc_name(out), std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let done = write(&a, &meta, &new, &notes(&fit), &tmp);
    rugen_formats::vfs::forget(&tmp);
    if let Err(e) = done {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::rename(&tmp, out)?;
    rugen_formats::vfs::forget(out);
    Ok(fit)
}

/// The def with the shown name; one we cannot write in its encoding stays.
fn rename(def: &[u8], quoted: &str, ascii: bool) -> Vec<u8> {
    if ascii {
        set_in_section(def, "info", "displayname", quoted)
    } else {
        def.to_vec()
    }
}

fn rgc_name(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
}

fn write(
    a: &Archive,
    meta: &rgc::Meta,
    new: &[(String, Vec<u8>)],
    notes: &str,
    tmp: &Path,
) -> Result<()> {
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
    Ok(())
}

impl Library {
    /// The copy of fighter `id` for online play, in `chars/`: its id and
    /// what changed.
    pub fn online_copy(&self, id: &str) -> Result<(String, Fit)> {
        let entry = self
            .find_char(id)
            .ok_or_else(|| Error::Other(format!("{id}: not installed")))?;
        let (_, m) = self.prepare_char(&entry)?;
        let content: PathBuf = m
            .content
            .ok_or_else(|| Error::Other(format!("{id}: no content file")))?;
        let new = copy_id(&entry.id);
        if new == entry.id {
            return Err(Error::Other(format!("{id}: is a copy already")));
        }
        let fit = write_copy(&content, &self.chars_dir().join(format!("{new}.rgc")))?;
        Ok((new, fit))
    }
}
