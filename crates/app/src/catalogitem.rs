//! `rugen catalog-item <file> --out <dir> --data <dir> [--id name]`: what the catalogue's
//! workflow (`scripts/catalog.py`) runs on every file put on the content
//! release. Finds out what the file holds, converts it, has the engine try
//! the fighters, and leaves the content files and their portraits in `--out`
//! with `item.json` describing them.

use std::path::{Path, PathBuf};

use anyhow::Context;
use rugen_content::{Entry, Kind, Library, Manifest, pack};
use serde_json::{Value, json};

pub fn run(args: &[String]) -> anyhow::Result<()> {
    let opt = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1).cloned())
    };
    let out = PathBuf::from(opt("--out").context("--out <dir>")?);
    let src = PathBuf::from(
        args.get(1)
            .filter(|a| !a.starts_with("--"))
            .context("usage: rugen catalog-item <file> --out <dir> --data <dir> [--id name]")?,
    );
    let stem = |p: &Path| {
        p.file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default()
    };
    let id = file_id(&opt("--id").unwrap_or_else(|| stem(&src)));
    let ext = src
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let _ = std::fs::remove_dir_all(&out);
    let root = out.join("work");
    std::fs::create_dir_all(root.join("chars"))?;
    std::fs::create_dir_all(root.join("stages"))?;
    // the common states fighters are built on (`scripts/stage-data.sh`)
    let data = PathBuf::from(opt("--data").context("--data <folder with common1.cns>")?);
    std::fs::create_dir_all(root.join("data"))?;
    for f in std::fs::read_dir(&data)
        .with_context(|| data.display().to_string())?
        .flatten()
        .filter(|f| f.path().is_file())
    {
        std::fs::copy(f.path(), root.join("data").join(f.file_name()))?;
    }
    let lib = Library::discover(Some(&root));
    anyhow::ensure!(
        lib.data_dir() == lib.root.join("data"),
        "{}: no common1.cns",
        data.display()
    );
    let place = |stage: bool, id: &str| {
        let (dir, ext) = if stage {
            ("stages", "rgs")
        } else {
            ("chars", "rgc")
        };
        root.join(dir).join(format!("{id}.{ext}"))
    };
    let mut entries: Vec<(bool, Entry)> = Vec::new();
    let mut failed: Vec<Value> = Vec::new();
    let entry = |stage: bool, id: &str| Entry {
        id: id.to_string(),
        source: place(stage, id),
        kind: Kind::Content,
    };
    match ext.as_str() {
        "rgc" | "rgs" => {
            let stage = ext == "rgs";
            std::fs::copy(&src, place(stage, &id))?;
            entries.push((stage, entry(stage, &id)));
        }
        "zip" | "rar" | "7z" => {
            let name = src
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let content = pack::unpack(&src, &out.join("unpacked"))?;
            let found = pack::contents(&content, &id, &out.join("split"))?;
            anyhow::ensure!(!found.is_empty(), "no fighter or stage inside");
            for f in found {
                let id = file_id(&f.id);
                if entries
                    .iter()
                    .any(|(s, e)| *s == f.stage && e.id.eq_ignore_ascii_case(&id))
                {
                    continue;
                }
                match f.convert(&name, &place(f.stage, &id), &lib.data_dir()) {
                    Ok(()) => entries.push((f.stage, entry(f.stage, &id))),
                    Err(e) => failed.push(json!({ "id": id, "error": e.to_string() })),
                }
            }
        }
        _ => anyhow::bail!(".{ext} is not .zip, .rar, .7z, .rgc or .rgs"),
    }
    let mut items = Vec::new();
    for (stage, e) in entries {
        match describe(&lib, &out, stage, &e) {
            Ok(v) => items.push(v),
            Err(err) => failed.push(json!({ "id": e.id, "error": format!("{err:#}") })),
        }
    }
    for d in ["work", "unpacked", "split"] {
        let _ = std::fs::remove_dir_all(out.join(d));
    }
    std::fs::write(
        out.join("item.json"),
        serde_json::to_string_pretty(&json!({ "items": items, "failed": failed }))?,
    )?;
    Ok(())
}

/// A name every file system, and GitHub's asset names, keep as it is.
fn file_id(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let s = s
        .split('_')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("_");
    let s: String = s.chars().take(60).collect();
    if s.is_empty() { "content".into() } else { s }
}

fn describe(lib: &Library, out: &Path, stage: bool, e: &Entry) -> anyhow::Result<Value> {
    let (dir, m): (PathBuf, Manifest) = if stage {
        lib.prepare_stage(e)?
    } else {
        crate::verify::prepare_verified(lib, e)?
    };
    if let Some(v) = m.verify.as_ref().filter(|v| v.is_broken()) {
        anyhow::bail!("broken: {}", v.issues.join("; "));
    }
    let fingerprint = m
        .fingerprint
        .clone()
        .context("a file it names is missing or does not open")?;
    let sha = rugen_update::sha256_file(&e.source)?;
    let ext = if stage { "rgs" } else { "rgc" };
    // the hash in the name: a new version is a new file, never a half
    // replaced one
    let file = format!("{}-{}.{ext}", e.id, &sha[..8]);
    std::fs::copy(&e.source, out.join(&file))?;
    let portrait = if stage {
        m.thumb.clone()
    } else {
        m.portrait_big.clone().or(m.portrait_small.clone())
    };
    let face = portrait.and_then(|p| {
        let name = format!("{}.png", &sha[..16]);
        std::fs::copy(dir.join(&p.file), out.join(&name)).ok()?;
        Some(json!({ "file": name, "width": p.width, "height": p.height, "axis": p.axis }))
    });
    let mut v = json!({
        "kind": if stage { "stage" } else { "char" },
        "id": e.id,
        "name": m.display_name,
        "author": m.author,
        "file": file,
        "size": std::fs::metadata(&e.source)?.len(),
        "sha256": sha,
        "fingerprint": fingerprint,
        "face": face,
    });
    if stage {
        v["model"] = json!(rugen_content::entry_is_3d(&e.source));
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::file_id;

    #[test]
    fn ids_are_plain() {
        assert_eq!(file_id("Evil.Ryu (por alguém)"), "Evil_Ryu_por_algu_m");
        assert_eq!(file_id("../.."), "content");
        assert_eq!(file_id("kfm-720"), "kfm-720");
    }
}
