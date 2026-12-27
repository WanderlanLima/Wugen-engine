//! The showcase of the title: banners and clips the project's owner puts
//! there to present fighters. Each is an [`Event`] of [`Kind::Show`] in the
//! signed panel, so it has a title, fighters and dates like the others; its
//! file lies on a release of its own ([`HOME`]) and is named in the panel by
//! its SHA-256.
//!
//! A clip is a file of ours ([`rugen_video`]): it plays inside the game, with
//! no player and no advertisement. A YouTube link instead gives a banner (its
//! thumbnail) over which Android puts YouTube's own player.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use rugen_content::Library;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::events::{Event, Kind, When};
use crate::lang::t;
use crate::panel::Panel;
use crate::uiscreen::MemImage;

/// The release: nothing else goes there, and the converter does not read it.
pub const HOME: &str = "vitrine";
/// A banner, 16:9.
pub const SIZE: [u32; 2] = [1280, 720];
const MAX: u64 = 48 << 20;
const RELEASES: &str = "https://github.com/WanderlanLima/Wugen-conteudo/releases/download";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Form {
    #[default]
    Banner,
    Clip,
    /// Of a newer game than this one.
    #[serde(other)]
    Unknown,
}

/// The file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Media {
    pub form: Form,
    pub sha256: String,
    /// The release it is on (empty: not sent yet).
    pub tag: String,
    pub bytes: u64,
    /// Of a clip.
    pub seconds: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tag {
    New,
    Fixed,
    Buff,
    Nerf,
    #[serde(other)]
    Unknown,
}

/// As its owner chooses them.
pub const TAGS: [(Tag, &str, &str); 4] = [
    (Tag::New, "new", "NOVO PERSONAGEM"),
    (Tag::Fixed, "fixed", "PERSONAGEM CORRIGIDO"),
    (Tag::Buff, "buff", "BUFF"),
    (Tag::Nerf, "nerf", "NERF"),
];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Show {
    pub media: Option<Media>,
    pub tags: Vec<Tag>,
    /// One in the owner's words.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// It stays: the featured fighters do not take turns with it.
    pub pinned: bool,
    /// The id of a YouTube video.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub youtube: String,
}

impl Media {
    /// Nothing else than a hash and a release's name becomes a path.
    fn sane(&self) -> bool {
        let hex = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
        self.form != Form::Unknown
            && self.sha256.len() == 64
            && self.sha256.chars().all(hex)
            && self
                .tag
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
    }

    fn end(&self) -> &'static str {
        match self.form {
            Form::Clip => "wgv",
            _ => "webp",
        }
    }

    /// Its name on GitHub.
    pub fn file(&self) -> String {
        let id = self.sha256.get(..16).unwrap_or_default();
        format!("{HOME}-{id}.{}", self.end())
    }

    /// It on this device.
    pub fn local(&self) -> Option<PathBuf> {
        let dir = DIR.get().filter(|_| self.sane())?;
        Some(path(dir, self)).filter(|p| p.is_file())
    }

    /// `VÍDEO DE 30 S · 8 MB`.
    pub fn said(&self) -> String {
        match self.form {
            Form::Clip => format!(
                "VÍDEO DE {} S · {}",
                self.seconds,
                crate::catalog::size(self.bytes)
            ),
            _ => format!("BANNER · {}", crate::catalog::size(self.bytes)),
        }
    }
}

impl Show {
    pub fn clip(&self) -> bool {
        self.media.as_ref().is_some_and(|m| m.form == Form::Clip)
    }

    /// YouTube's player goes over it (a clip of ours needs none).
    pub fn online(&self) -> Option<&str> {
        let id = Some(self.youtube.as_str()).filter(|y| is_id(y))?;
        (!self.clip()).then_some(id)
    }

    /// The tags, in the player's language.
    fn labels(&self) -> Vec<(&'static str, String)> {
        let of = |t: &Tag| TAGS.iter().find(|x| x.0 == *t);
        let known = self.tags.iter().filter_map(of);
        let own = Some(self.label.to_uppercase()).filter(|l| !l.is_empty());
        known
            .map(|x| {
                let said = match x.0 {
                    Tag::New => t("title.tag_new"),
                    Tag::Fixed => t("title.tag_fixed"),
                    Tag::Buff => t("title.tag_buff"),
                    _ => t("title.tag_nerf"),
                };
                (x.1, said.to_string())
            })
            .chain(own.map(|l| ("own", l)))
            .collect()
    }

    /// As its owner reads them.
    pub fn tags_said(&self) -> String {
        let known = TAGS.iter().filter(|x| self.tags.contains(&x.0));
        let mut all: Vec<String> = known.map(|x| x.2.to_string()).collect();
        all.extend(Some(self.label.to_uppercase()).filter(|l| !l.is_empty()));
        all.join(", ")
    }

    pub fn turn_tag(&mut self, id: &str) {
        let Some((tag, ..)) = TAGS.iter().find(|x| x.1 == id) else {
            return;
        };
        match self.tags.iter().position(|t| t == tag) {
            Some(i) => {
                self.tags.remove(i);
            }
            None => self.tags.push(*tag),
        }
    }
}

fn is_id(id: &str) -> bool {
    id.len() == 11
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The video a YouTube address is about, however it was copied.
pub fn youtube(text: &str) -> Option<String> {
    let text = text.trim();
    let rest = text.split_once("://").map_or(text, |x| x.1);
    let (host, path) = rest.split_once('/')?;
    let host = host.to_lowercase();
    let host = ["www.", "m.", "music."]
        .iter()
        .find_map(|p| host.strip_prefix(p))
        .unwrap_or(&host);
    let id = match host {
        "youtu.be" => path,
        "youtube.com" | "youtube-nocookie.com" => {
            let (page, query) = path.split_once('?').unwrap_or((path, ""));
            if page.trim_end_matches('/') == "watch" {
                query.split('&').find_map(|q| q.strip_prefix("v="))?
            } else {
                let (kind, id) = page.split_once('/')?;
                ["shorts", "embed", "live", "v"]
                    .contains(&kind)
                    .then_some(id)?
            }
        }
        _ => return None,
    };
    let id = id.split(['?', '&', '/', '#']).next()?;
    is_id(id).then(|| id.to_string())
}

/// Where a link opens.
pub fn page(id: &str) -> String {
    format!("https://www.youtube.com/watch?v={id}")
}

// ----------------------------------------------------------- on the title

/// Those on show at `now` whose file is here: the pinned first, then the
/// newest. While one is pinned nothing else takes a turn but what presents
/// new fighters.
pub fn on_show(p: &Panel, now: u64) -> Vec<(&String, &Event)> {
    pick(p, now, |m| m.local().is_some())
}

fn pick(p: &Panel, now: u64, here: impl Fn(&Media) -> bool) -> Vec<(&String, &Event)> {
    let media = |e: &Event| e.show.media.as_ref().is_some_and(&here);
    let on = |e: &Event| e.kind == Kind::Show && e.when(now) == When::On && media(e);
    let mut all: Vec<(&String, &Event)> = p.events.iter().filter(|x| on(x.1)).collect();
    if all.iter().any(|x| x.1.show.pinned) {
        all.retain(|x| x.1.show.pinned || x.1.show.tags.contains(&Tag::New));
    }
    all.sort_by_key(|(id, e)| (!e.show.pinned, std::cmp::Reverse(e.from), (*id).clone()));
    all
}

/// What the title shows of one.
pub fn json(e: &Event, at: usize, of: usize) -> Value {
    let tags: Vec<Value> = e
        .show
        .labels()
        .into_iter()
        .take(3)
        .map(|(id, label)| {
            json!({
                "label": label,
                "new": id == "new", "fixed": id == "fixed", "buff": id == "buff",
                "nerf": id == "nerf", "own": id == "own",
            })
        })
        .collect();
    let names: Vec<String> = e.fighters.iter().map(|k| crate::events::name(k)).collect();
    let title = if e.title.is_empty() {
        names.join(" · ")
    } else {
        e.title.to_uppercase()
    };
    let file = e.show.media.as_ref().and_then(Media::local);
    let tag = |i: usize| tags.get(i).cloned().unwrap_or(json!({}));
    json!({
        "on": true,
        "clip": e.show.clip(),
        "banner": !e.show.clip(),
        "art": match &file {
            Some(f) if !e.show.clip() => f.display().to_string(),
            _ => String::new(),
        },
        "title": title,
        "t1": tag(0), "t2": tag(1), "t3": tag(2),
        "tagged": !tags.is_empty(),
        "watch": is_id(&e.show.youtube),
        "many": of > 1,
        "count": format!("{} / {of}", at + 1),
    })
}

// -------------------------------------------------------------- the files

static DIR: OnceLock<PathBuf> = OnceLock::new();
/// Goes up when a file came: the title looks again.
static NEWS: AtomicU64 = AtomicU64::new(0);

pub fn generation() -> u64 {
    NEWS.load(Ordering::Relaxed)
}

/// Where the files are, from the launch on.
pub fn start(lib: &Library) -> &'static Path {
    DIR.get_or_init(|| lib.cache_dir().join(HOME))
}

fn path(dir: &Path, m: &Media) -> PathBuf {
    let name = &m.sha256[..16];
    match m.form {
        Form::Clip => dir.join(format!("{name}.wgv")),
        // (the theme draws those smooth)
        _ => dir.join(format!("{name}@2x.webp")),
    }
}

/// Bring what the panel in force shows, now or within days. From a thread
/// that can wait. Banners first: they are small.
pub fn fetch(lib: &Library) {
    let dir = start(lib);
    let panel = crate::panel::get();
    let now = rugen_fair::trust::now();
    let base = std::env::var("WUGEN_PANEL").ok();
    let base = base.and_then(|u| u.rsplit_once('/').map(|x| x.0.to_string()));
    let live = |e: &&Event| e.kind == Kind::Show && e.when(now) != When::Over;
    let shows = panel.events.values().filter(live);
    let mut wants: Vec<&Media> = shows.filter_map(|e| e.show.media.as_ref()).collect();
    wants.sort_by_key(|m| m.bytes);
    for m in wants {
        if !m.sane() || m.local().is_some() {
            continue;
        }
        let url = match &base {
            Some(b) => format!("{b}/{}", m.file()),
            None => format!("{RELEASES}/{}/{}", m.tag, m.file()),
        };
        match bring(dir, m, &url) {
            Ok(()) => {
                NEWS.fetch_add(1, Ordering::Relaxed);
            }
            Err(e) => log::warn!("{}: {e:#}", m.file()),
        }
    }
    // (the owner's device keeps them: an older panel may come back)
    if crate::owner::signing(lib).is_none() {
        prune(dir, &panel, now);
    }
}

fn bring(dir: &Path, m: &Media, url: &str) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir)?;
    let part = dir.join("vitrine.part");
    let sha = rugen_update::net::download(url, &part, MAX, &mut |_, _| {})?;
    if sha != m.sha256 {
        let _ = std::fs::remove_file(&part);
        anyhow::bail!("not the file the panel names");
    }
    std::fs::rename(&part, path(dir, m))?;
    Ok(())
}

fn prune(dir: &Path, p: &Panel, now: u64) {
    let used: Vec<PathBuf> = p
        .events
        .values()
        .filter(|e| e.when(now) != When::Over)
        .filter_map(|e| e.show.media.as_ref().filter(|m| m.sane()))
        .map(|m| path(dir, m))
        .collect();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if !used.contains(&e.path()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Keep `bytes` here, ready to be sent.
fn keep(lib: &Library, form: Form, seconds: u32, bytes: &[u8]) -> anyhow::Result<Media> {
    let hash = rugen_formats::rgc::sha256(bytes);
    let m = Media {
        form,
        sha256: hash.iter().map(|b| format!("{b:02x}")).collect(),
        tag: String::new(),
        bytes: bytes.len() as u64,
        seconds,
    };
    anyhow::ensure!(m.bytes <= MAX, "{} bytes", m.bytes);
    let dir = start(lib);
    std::fs::create_dir_all(dir)?;
    let to = path(dir, &m);
    let part = dir.join("nova.part");
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, &to)?;
    Ok(m)
}

/// The part of a picture framed by the owner, as a banner.
pub fn keep_banner(
    lib: &Library,
    img: &MemImage,
    frame: &crate::cardart::Frame,
) -> anyhow::Result<Media> {
    let part = frame.part_of([img.0, img.1], SIZE);
    let made = crate::cardart::cut(img, part, SIZE);
    keep(lib, Form::Banner, 0, &crate::cardart::encode(&made)?)
}

/// The banner of a YouTube video: its thumbnail, the largest there is.
pub fn thumbnail(lib: &Library, id: &str) -> anyhow::Result<Media> {
    anyhow::ensure!(is_id(id), "not a video's id");
    let base = std::env::var("WUGEN_YTIMG").unwrap_or_else(|_| "https://i.ytimg.com".into());
    let dir = start(lib);
    std::fs::create_dir_all(dir)?;
    let part = dir.join("capa.part");
    let mut last = None;
    for size in ["maxresdefault", "sddefault", "hqdefault"] {
        let url = format!("{base}/vi_webp/{id}/{size}.webp");
        let got = rugen_update::net::download(&url, &part, 8 << 20, &mut |_, _| {})
            .and_then(|_| Ok(std::fs::read(&part)?))
            .and_then(|b| crate::uiscreen::decode_webp(&b));
        let _ = std::fs::remove_file(&part);
        match got {
            Ok(img) => {
                let middle = crate::cardart::Frame {
                    zoom: 0.0,
                    at: [0.5, 0.5],
                };
                return keep_banner(lib, &img, &middle);
            }
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("no thumbnail")))
}

/// A clip made of a stretch of the owner's file.
pub fn clip(
    lib: &Library,
    file: &Path,
    take: rugen_video::Take,
    told: &mut dyn FnMut(f32) -> bool,
) -> anyhow::Result<Media> {
    let bytes = rugen_video::shrink(file, take, told)?;
    let seconds = rugen_video::Clip::read(bytes.clone())?.seconds();
    keep(lib, Form::Clip, libm::round(seconds) as u32, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::DAY;

    #[test]
    fn a_link_is_read_however_it_was_copied() {
        let id = Some("sgq6q5Qoqzo".to_string());
        for link in [
            "https://youtu.be/sgq6q5Qoqzo?is=0OrYxDqigXI7PUEp",
            "https://www.youtube.com/watch?v=sgq6q5Qoqzo&t=12s",
            "https://m.youtube.com/watch?app=desktop&v=sgq6q5Qoqzo",
            " youtube.com/shorts/sgq6q5Qoqzo ",
            "https://youtube.com/live/sgq6q5Qoqzo?feature=share",
        ] {
            assert_eq!(youtube(link), id, "{link}");
        }
        for bad in [
            "",
            "sgq6q5Qoqzo",
            "https://youtu.be/short",
            "https://example.com/watch?v=sgq6q5Qoqzo",
            "https://youtube.com/@canal",
            "https://youtu.be/<script>abc",
        ] {
            assert_eq!(youtube(bad), None, "{bad}");
        }
    }

    fn show(from: u64, pinned: bool, tags: &[Tag]) -> Event {
        let mut e = Event::new(Kind::Show, from);
        e.show = Show {
            media: Some(Media {
                sha256: "ab".repeat(32),
                ..Default::default()
            }),
            tags: tags.to_vec(),
            pinned,
            ..Default::default()
        };
        e
    }

    #[test]
    fn a_pinned_one_shares_only_with_new_fighters() {
        let now = 1_798_308_000;
        let mut p = Panel::default();
        let mut put = |id: &str, e: Event| p.events.insert(id.into(), e);
        let over = Event {
            until: now - DAY,
            ..show(now - 30 * DAY, true, &[])
        };
        put("old", show(now - 2 * DAY, false, &[Tag::Buff]));
        put("new", show(now - DAY, false, &[Tag::New]));
        put("over", over);
        let ids = |p: &Panel| -> Vec<String> {
            let all = pick(p, now, |_| true).into_iter();
            all.map(|x| x.0.clone()).collect()
        };
        // (one that is over holds nothing)
        assert_eq!(ids(&p), ["new", "old"]);
        p.events
            .insert("pin".into(), show(now - 3 * DAY, true, &[]));
        assert_eq!(ids(&p), ["pin", "new"]);
        assert!(pick(&p, now, |_| false).is_empty(), "no file, no show");
    }

    #[test]
    fn a_show_of_a_later_game_still_opens() {
        let text = r#"{"kind":"show","show":{"media":{"form":"hologram","sha256":""},"tags":["new","reborn"]}}"#;
        let e: Event = serde_json::from_str(text).unwrap();
        assert_eq!(e.show.tags, [Tag::New, Tag::Unknown]);
        assert!(!e.show.media.unwrap().sane());
        // the others say nothing about it
        let notice = Event::new(Kind::Notice, 0);
        assert!(!serde_json::to_string(&notice).unwrap().contains("show"));
    }
}
