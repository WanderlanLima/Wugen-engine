//! What an archive holds, told from its files: fighters, stages or both.
//! The library trusts the folder a file was dropped in (`chars/`,
//! `stages/`); whoever gets files without one (`rugen catalog-item`) asks here.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use rugen_formats::def::Def;
use rugen_formats::{rgc, vfs};

use crate::extract::{content_root, extract_rar, extract_zip, files_under, find_main_def};
use crate::{Error, Result, convert};

/// One fighter or stage of an unpacked archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub stage: bool,
    pub id: String,
    /// Folder to convert, and its main def relative to it.
    pub root: PathBuf,
    pub def: String,
}

/// Unpack a `.zip`, `.rar` or `.7z` into `dst` (emptied first); returns the
/// folder the content starts in.
pub fn unpack(src: &Path, dst: &Path) -> Result<PathBuf> {
    let _ = fs::remove_dir_all(dst);
    fs::create_dir_all(dst)?;
    let zip = src
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
    // the other extractor is `unrar`, `7z` or `bsdtar`: .7z too
    if zip {
        extract_zip(src, dst)?;
    } else {
        extract_rar(src, dst)?;
    }
    Ok(content_root(dst))
}

fn is_char(d: &Def) -> bool {
    d.section("files")
        .is_some_and(|f| f.raw("cmd").is_some() && f.raw("anim").is_some())
}

fn is_stage(d: &Def) -> bool {
    d.section("bgdef").is_some() && d.section("stageinfo").is_some()
}

fn stem(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// Every fighter (a folder with fighter defs is one) and stage under `root`.
/// A lone one takes the archive's name `id`. `scratch` holds the files of
/// each stage of a pack, which share one folder.
pub fn contents(root: &Path, id: &str, scratch: &Path) -> Result<Vec<Found>> {
    let mut chars: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
    let mut stages = Vec::new();
    for (_, p) in files_under(root) {
        if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("def")) {
            continue;
        }
        let Ok(d) = Def::open(&p) else { continue };
        if is_char(&d) {
            let dir = p.parent().unwrap_or(root).to_path_buf();
            chars.entry(dir).or_default().push(p);
        } else if is_stage(&d) {
            stages.push(p);
        }
    }
    let lone = chars.len() + stages.len() == 1;
    let mut out = Vec::new();
    for dir in chars.keys() {
        let folder = dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let (from, name) = if lone {
            (root, id.to_string())
        } else {
            (dir.as_path(), folder)
        };
        // the def named after the folder is the fighter; the others are
        // its variants
        let def = find_main_def(dir, &stem(dir), false)
            .or_else(|| find_main_def(dir, id, false))
            .map(|d| dir.join(d))
            .filter(|p| Def::open(p).is_ok_and(|d| is_char(&d)))
            .or_else(|| chars[dir].first().cloned());
        let def = match def.as_deref().and_then(|p| p.strip_prefix(from).ok()) {
            Some(d) => d.to_string_lossy().replace('\\', "/"),
            None => continue,
        };
        out.push(Found {
            stage: false,
            id: name,
            root: from.to_path_buf(),
            def,
        });
    }
    let several = stages.len() > 1 || !chars.is_empty();
    for p in stages {
        let rel = p.strip_prefix(root).unwrap_or(&p);
        let (from, name) = if several {
            let own = scratch.join(format!("stage-{}", out.len()));
            stage_files(root, &p, &own)?;
            (own, stem(&p))
        } else {
            (root.to_path_buf(), id.to_string())
        };
        out.push(Found {
            stage: true,
            id: name,
            root: from,
            def: rel.to_string_lossy().replace('\\', "/"),
        });
    }
    Ok(out)
}

/// Copy one stage of a pack (its def, sprites and song) to a folder of its own.
fn stage_files(root: &Path, def: &Path, own: &Path) -> Result<()> {
    let mut files = vec![def.to_path_buf()];
    files.extend(
        rugen_fair::files::content_files(rugen_fair::Kind::Stage, def, None)
            .map(|f| f.entries.into_iter().map(|e| e.source).collect::<Vec<_>>())
            .unwrap_or_default(),
    );
    let dir = def.parent().unwrap_or(root);
    if let Ok(d) = Def::open(def)
        && let Some(song) = d.section("music").and_then(|m| m.str("bgmusic"))
        && !song.trim().is_empty()
    {
        files.extend(vfs::resolve(dir, song.trim()));
    }
    for f in files {
        let Ok(rel) = f.strip_prefix(root) else {
            continue;
        };
        let to = own.join(rel);
        if let Some(d) = to.parent() {
            fs::create_dir_all(d)?;
        }
        fs::copy(&f, to)?;
    }
    Ok(())
}

impl Found {
    /// Convert it into the content file `out`.
    pub fn convert(&self, name: &str, out: &Path, data_dir: &Path) -> Result<()> {
        let kind = if self.stage {
            rgc::Kind::Stage
        } else {
            rgc::Kind::Char
        };
        let src = convert::Source {
            root: self.root.clone(),
            def: self.def.clone(),
            kind,
            name: name.to_string(),
        };
        let r = convert::convert(&src, out, data_dir, None)?;
        if r.fingerprint.is_none() {
            return Err(Error::Other(format!(
                "{}: a file it names is missing or does not open",
                self.id
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    const CHAR: &str =
        "[Info]\nname=\"x\"\n[Files]\ncmd=a.cmd\ncns=a.cns\nsprite=a.sff\nanim=a.air\n";
    const STAGE: &str = "[Info]\nname=\"s\"\n[StageInfo]\nzoffset=200\n[BGdef]\nspr=s.sff\n[Music]\nbgmusic=song.mp3\n";

    #[test]
    fn archives_are_told_by_their_files() {
        let t = std::env::temp_dir().join(format!("rugen-pack-{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        // a fighter with a variant, an intro and a screenpack-like def
        let one = t.join("one");
        write(&one, "ryu.def", CHAR);
        write(&one, "ryu-evil.def", CHAR);
        write(&one, "intro.def", "[SceneDef]\nspr=i.sff\n");
        let f = contents(&one, "Evil_Ryu", &t.join("s1")).unwrap();
        assert_eq!(f.len(), 1);
        assert_eq!((f[0].stage, f[0].id.as_str()), (false, "Evil_Ryu"));
        assert_eq!(f[0].def, "ryu-evil.def", "the first one: none has the name");
        // a lone stage
        let st = t.join("st");
        write(&st, "stages/beach.def", STAGE);
        let f = contents(&st, "Beach", &t.join("s2")).unwrap();
        assert_eq!(f.len(), 1);
        assert_eq!((f[0].stage, f[0].id.as_str()), (true, "Beach"));
        assert_eq!(f[0].def, "stages/beach.def");
        // a pack: every one by its own name, a stage with only its files
        let pack = t.join("pack");
        write(&pack, "chars/Ken/ken.def", CHAR);
        write(&pack, "chars/Ken/other.def", CHAR);
        write(&pack, "stages/a.def", STAGE);
        write(&pack, "stages/b.def", STAGE);
        write(&pack, "stages/song.mp3", "x");
        write(&pack, "readme.txt", "hi");
        let f = contents(&pack, "Pack", &t.join("s3")).unwrap();
        let ids: Vec<_> = f.iter().map(|f| (f.stage, f.id.as_str())).collect();
        assert_eq!(ids, [(false, "Ken"), (true, "a"), (true, "b")]);
        assert_eq!(f[0].def, "ken.def");
        assert!(f[1].root.join("stages/song.mp3").is_file());
        assert!(!f[1].root.join("stages/b.def").exists());
        assert!(contents(&t.join("none"), "n", &t).unwrap().is_empty());
        let _ = fs::remove_dir_all(&t);
    }
}
