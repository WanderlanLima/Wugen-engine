//! The player's own songs: `music/` next to `chars/`.
//!
//! * `title`, `select` and `vs` (any extension below) play on that screen,
//!   before the theme's own song.
//! * A stage whose `bgmusic` file is missing finds it there by name.
//! * In the menus the player on the title plays them all ([`crate::jukebox`]).
//! * Every other song is for fights on stages without music: one is drawn
//!   per fight.

use std::path::{Path, PathBuf};

/// What the audio streams (see `rugen_audio::Audio::play_music`).
const EXTENSIONS: [&str; 4] = ["mp3", "ogg", "wav", "flac"];
/// Screens with a song of their own, by file name.
const SCREENS: [&str; 3] = ["title", "select", "vs"];

fn stem(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// The songs in `root/music/`, sorted.
pub fn songs(root: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(root.join("music")) else {
        return Vec::new();
    };
    let mut v: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let hidden = p
                .file_name()
                .is_none_or(|n| n.to_string_lossy().starts_with('.'));
            let known = p
                .extension()
                .is_some_and(|x| EXTENSIONS.contains(&x.to_string_lossy().to_lowercase().as_str()));
            known && !hidden && p.is_file()
        })
        .collect();
    v.sort();
    v
}

/// The player's song for a menu screen (`title`, `select`, `vs`).
pub fn for_screen(root: &Path, screen: &str) -> Option<PathBuf> {
    songs(root).into_iter().find(|p| stem(p) == screen)
}

/// A song for a fight whose stage has none to play: the one the stage names
/// (`wanted`), else number `draw` of the player's fight songs.
pub fn for_fight(root: &Path, wanted: Option<&str>, draw: u64) -> Option<PathBuf> {
    let all = songs(root);
    if let Some(name) = wanted.and_then(|w| w.rsplit(['/', '\\']).next()) {
        let named = all.iter().find(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name))
        });
        if named.is_some() {
            return named.cloned();
        }
    }
    let pool: Vec<PathBuf> = all
        .into_iter()
        .filter(|p| !SCREENS.contains(&stem(p).as_str()))
        .collect();
    let n = u64::try_from(pool.len()).ok().filter(|n| *n > 0)?;
    pool.get((draw % n) as usize).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn songs_go_where_their_names_say() {
        let root = std::env::temp_dir().join(format!("rugen-music-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(for_fight(&root, None, 3), None, "no folder");
        std::fs::create_dir_all(root.join("music")).unwrap();
        for f in [
            "Title.mp3",
            "b.ogg",
            "a.MP3",
            "Dojo.wav",
            ".c.mp3.part",
            "notes.txt",
        ] {
            std::fs::write(root.join("music").join(f), "x").unwrap();
        }
        let name =
            |p: Option<PathBuf>| p.map(|p| p.file_name().unwrap().to_string_lossy().to_string());
        assert_eq!(
            name(for_screen(&root, "title")).as_deref(),
            Some("Title.mp3")
        );
        assert_eq!(for_screen(&root, "select"), None);
        assert_eq!(
            name(for_fight(&root, Some("sound\\dojo.wav"), 0)).as_deref(),
            Some("Dojo.wav")
        );
        let drawn: std::collections::BTreeSet<String> = (0..6)
            .filter_map(|d| name(for_fight(&root, Some("sound/gone.mp3"), d)))
            .collect();
        assert_eq!(
            drawn.into_iter().collect::<Vec<_>>(),
            ["Dojo.wav", "a.MP3", "b.ogg"],
            "never a screen's song"
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
