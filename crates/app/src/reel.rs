//! What moves in the showcase ([`crate::showcase`]): a clip of ours, drawn by
//! the interface like any picture (`mem:reel`), and YouTube's player, which
//! only Android has and which lies over the game.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use rugen_render::Renderer;
use rugen_video::{Clip, Player};

use crate::uiscreen::Cached;

/// The image a theme draws it with.
const KEY: &str = "mem:reel";

pub struct Reel {
    pub file: PathBuf,
    opening: Option<Receiver<Clip>>,
    player: Option<Player>,
    broken: bool,
}

impl Reel {
    pub fn open(file: &Path) -> Self {
        let (tx, rx) = channel();
        let path = file.to_path_buf();
        std::thread::spawn(move || {
            let clip = std::fs::read(&path)
                .map_err(anyhow::Error::from)
                .and_then(Clip::read);
            match clip {
                Ok(c) => {
                    let _ = tx.send(c);
                }
                Err(e) => log::warn!("{}: {e:#}", path.display()),
            }
        });
        Self {
            file: file.to_path_buf(),
            opening: Some(rx),
            player: None,
            broken: false,
        }
    }

    /// One tick of the screen: the picture changes when it is time.
    pub fn tick(&mut self, r: &mut Renderer, textures: &mut HashMap<String, Cached>) {
        if let Some(rx) = &self.opening {
            match rx.try_recv() {
                Ok(c) => {
                    self.player = Some(Player::new(Arc::new(c)));
                    self.opening = None;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.opening = None;
                    self.broken = true;
                }
            }
        }
        let Some(p) = &mut self.player else { return };
        let Some(px) = p.go(1.0 / 60.0) else { return };
        let [w, h] = p.size();
        if let Some(Some((tex, ..))) = textures.get(KEY)
            && r.change_rgba(*tex, w, h, &px)
        {
            return;
        }
        free(r, textures);
        let tex = r.add_smooth(w, h, &px);
        textures.insert(KEY.into(), Some((tex, w, h, None)));
    }

    /// It was seen to its end, or never will be.
    pub fn over(&self) -> bool {
        self.broken || self.player.as_ref().is_some_and(Player::over)
    }

    pub fn broken(&self) -> bool {
        self.broken || self.player.as_ref().is_some_and(Player::broken)
    }
}

pub fn free(r: &mut Renderer, textures: &mut HashMap<String, Cached>) {
    if let Some(Some((tex, ..))) = textures.remove(KEY) {
        r.free_texture(tex);
    }
}

/// YouTube's player, wherever it is wanted; gone with the screen.
#[derive(Default)]
pub struct Stream(Option<(String, [i32; 4])>);

/// A player that shows nothing for this long (ticks) never will.
const DEAF: u64 = 20 * 60;

/// How the video on show does, as the player tells it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub enum Film {
    /// Loading, an advertisement, or no player at all.
    #[default]
    Waiting,
    Playing,
    /// Seen to its end, or refused.
    Over,
}

/// A video of YouTube's stays until it ends, however long it is.
pub fn film_done(film: Film, ticks: u64) -> bool {
    film == Film::Over || film == Film::Waiting && ticks >= DEAF
}

impl Stream {
    /// It had its time: another takes its place, or it begins again.
    pub fn done(&self, ticks: u64) -> bool {
        #[cfg(target_os = "android")]
        let film = crate::android::film();
        #[cfg(not(target_os = "android"))]
        let film = Film::default();
        film_done(film, ticks)
    }

    /// The video and the window's pixels it covers (`x y w h`).
    pub fn want(&mut self, new: Option<(String, [i32; 4])>) {
        if self.0 == new {
            return;
        }
        #[cfg(target_os = "android")]
        match &new {
            Some((id, at)) => crate::android::play_video(id, *at),
            None => crate::android::stop_video(),
        }
        #[cfg(not(target_os = "android"))]
        log::debug!("youtube: {new:?}");
        self.0 = new;
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.want(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_video_of_youtubes_stays_to_its_end() {
        assert!(!film_done(Film::Playing, 60 * 60 * 60), "an hour of it");
        assert!(film_done(Film::Over, 0));
        assert!(!film_done(Film::Waiting, 600) && film_done(Film::Waiting, DEAF));
    }
}
