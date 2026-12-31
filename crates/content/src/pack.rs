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

/// What a `.zip` brings, told by its defs without unpacking it: a stage
/// (`Some(true)`: a 3D one) or, `None`, anything else.
pub fn stage_inside(zip: &Path) -> Option<bool> {
    use std::io::Read;
    let mut a = zip::ZipArchive::new(fs::File::open(zip).ok()?).ok()?;
    let names = a.file_names().flatten().map(|n| n.into_owned());
    let defs = names.filter(|n| n.to_lowercase().ends_with(".def"));
    let defs: Vec<String> = defs.take(40).collect();
    let mut stage = None;
    for name in defs {
        let mut b = Vec::new();
        let Ok(f) = a.by_name(&name) else { continue };
        if f.take(1 << 20).read_to_end(&mut b).is_err() {
            continue;
        }
        let text = String::from_utf8_lossy(&b).to_lowercase();
        if text.contains("[bgdef]") && text.contains("[stageinfo]") {
            stage = Some(stage.unwrap_or(false) || crate::text_is_3d(&b));
        } else if text.contains("[files]") && text.contains("cmd") {
            return None;
        }
    }
    stage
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

/// Stages name their files from MUGEN's folder (`stages/x.sff`,
/// `sound/x.mp3`) and often come with all of them side by side: put a copy
/// of what is there under another path where the def looks for it.
fn settle(root: &Path, def: &Path, d: &Def) {
    let dir = def.parent().unwrap_or(root);
    for (section, key) in [("bgdef", "spr"), ("music", "bgmusic")] {
        let Some(name) = d.section(section).and_then(|s| s.str(key)) else {
            continue;
        };
        let name = rgc::clean(name);
        if !rgc::safe_rel(&name)
            || name.split('/').any(|p| p == "..")
            || vfs::resolve(dir, &name).is_some()
        {
            continue;
        }
        let base = name.rsplit('/').next().unwrap_or(&name);
        // from MUGEN's folder, beside the def, or the only one of that name
        let from = dir
            .parent()
            .filter(|p| p.starts_with(root))
            .and_then(|p| vfs::resolve(p, &name))
            .or_else(|| vfs::resolve(dir, base))
            .or_else(|| {
                let mut same = files_under(root).into_iter().filter(|(_, p)| {
                    p.file_name()
                        .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(base))
                });
                same.next().filter(|_| same.next().is_none()).map(|x| x.1)
            });
        let to = dir.join(&name);
        if let (Some(from), Some(parent)) = (from, to.parent()) {
            let done = fs::create_dir_all(parent).and_then(|()| fs::copy(&from, &to));
            if let Err(e) = done {
                log::warn!("{}: {e}", to.display());
            }
        }
    }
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
        // stages with a leftover [Files] exist; fighters with a background do not
        if is_stage(&d) {
            settle(root, &p, &d);
            stages.push(p);
        } else if is_char(&d) {
            let dir = p.parent().unwrap_or(root).to_path_buf();
            chars.entry(dir).or_default().push(p);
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
    fn a_zip_tells_a_stage_from_the_rest() {
        use std::io::Write;
        let file = std::env::temp_dir().join(format!("wugen-inside-{}.zip", std::process::id()));
        let of = |def: &str| {
            let mut z = zip::ZipWriter::new(fs::File::create(&file).unwrap());
            let plain = zip::write::SimpleFileOptions::default();
            z.start_file("x/X.DEF", plain).unwrap();
            z.write_all(def.as_bytes()).unwrap();
            z.finish().unwrap();
            super::stage_inside(&file)
        };
        assert_eq!(
            of("[StageInfo]\n[BGdef]\nspr=a.sff\n;model=x\n"),
            Some(false)
        );
        assert_eq!(of("[StageInfo]\n[BGDef]\nmodel = a.glb\n"), Some(true));
        assert_eq!(of("[Files]\ncmd=ryu.cmd\n"), None);
        fs::remove_file(&file).unwrap();
    }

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
        // files side by side, named from MUGEN's folder; a leftover [Files]
        let flat = t.join("flat");
        let named = STAGE
            .replace("s.sff", "stages/S.sff")
            .replace("song.mp3", "sound\\song.mp3");
        write(&flat, "x.def", &format!("{named}{CHAR}"));
        write(&flat, "s.sff", "x");
        write(&flat, "song.mp3", "x");
        let f = contents(&flat, "X", &t.join("s4")).unwrap();
        assert_eq!((f.len(), f[0].stage), (1, true));
        assert!(flat.join("stages/S.sff").is_file() && flat.join("sound/song.mp3").is_file());
        assert!(contents(&t.join("none"), "n", &t).unwrap().is_empty());
        let _ = fs::remove_dir_all(&t);
    }
}
