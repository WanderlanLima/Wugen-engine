//! The picture a player puts on its card in an arena: chosen on the device,
//! framed on the card itself, kept by the server (`/v1/card/image`) and seen
//! by whoever meets the player.

use super::*;
use crate::cardart::Frame;
use crate::cardimage;

/// Mine, in [`OnlineScreen::mem`].
const PHOTO: &str = "arena_photo";
/// One press: of the zoom's way, of the room there is to a side.
const ZOOM: f32 = 0.08;
const MOVE: f32 = 0.1;

#[derive(Default)]
pub(super) struct Photo {
    /// The server and the name it has for what is in [`PHOTO`] (empty: none).
    of: (String, String),
    /// Whether the server keeps pictures.
    here: bool,
    /// The device's gallery is open.
    away: bool,
    framing: Option<(MemImage, Frame)>,
}

pub(super) type Faces = [Option<MemImage>; 2];

fn moved(f: &Frame, how: &str) -> Frame {
    let (mut zoom, [mut x, mut y]) = (f.zoom, f.at);
    match how {
        "in" => zoom += ZOOM,
        "out" => zoom -= ZOOM,
        "left" => x -= MOVE,
        "right" => x += MOVE,
        "up" => y -= MOVE,
        "down" => y += MOVE,
        _ => {}
    }
    Frame {
        zoom: zoom.clamp(0.0, 1.0),
        at: [x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)],
    }
}

/// The picture on player `id`'s card; one that does not read is none.
fn read(c: &OnlineClient, id: u64) -> OnlineResult<Option<MemImage>> {
    let img = cardimage::decode(&c.card_image(id)?);
    if let Err(e) = &img {
        log::warn!("online: the picture of player {id}: {e:#}");
    }
    Ok(img.ok())
}

impl OnlineScreen {
    /// A picture of the page's, or none any more.
    pub(super) fn set_mem(&mut self, key: &str, img: Option<MemImage>) {
        match img {
            Some(i) => self.mem.insert(key.into(), i),
            None => self.mem.remove(key),
        };
        self.stale.push(format!("mem:{key}"));
    }

    /// Whose texture shows an older picture goes.
    pub(super) fn drop_stale(&mut self, r: &mut Renderer) {
        for key in self.stale.drain(..) {
            if let Some(Some((tex, ..))) = self.textures.remove(&key) {
                r.free_texture(tex);
            }
        }
    }

    /// Another server: its card has another picture.
    pub(super) fn photo_of_here(&mut self) {
        if self.photo.of.0 != self.client.server {
            self.photo = Photo {
                of: (self.client.server.clone(), String::new()),
                ..Default::default()
            };
            self.set_mem(PHOTO, None);
        }
    }

    /// The server says which picture is on my card (`None`: it keeps none).
    pub(super) fn photo_named(&mut self, name: Option<&str>) {
        self.photo.here = name.is_some();
        let busy = |j: &Job| matches!(j, Job::Photo(..) | Job::PhotoKept(..));
        let name = name.unwrap_or_default();
        if self.photo.framing.is_some() || name == self.photo.of.1 || self.jobs.iter().any(busy) {
            return;
        }
        if name.is_empty() {
            self.photo.of.1.clear();
            self.set_mem(PHOTO, None);
            return;
        }
        let (c, id, of) = (
            self.client.clone(),
            self.my_id(),
            (self.client.server.clone(), name.to_string()),
        );
        let job = Pending::spawn(move || read(&c, id));
        self.jobs.push(Job::Photo(of, job));
    }

    pub(super) fn photo_read(&mut self, of: (String, String), img: Option<MemImage>) {
        if of.0 == self.client.server && self.photo.framing.is_none() {
            self.photo.of = of;
            self.set_mem(PHOTO, img);
        }
    }

    /// The key of the picture on my card.
    pub(super) fn photo_key(&self) -> Option<String> {
        self.mem.contains_key(PHOTO).then(|| format!("mem:{PHOTO}"))
    }

    pub(super) fn photo_json(&self) -> Value {
        json!({
            "framing": self.photo.framing.is_some(),
            "idle": self.photo.framing.is_none(),
            "mine": self.photo.framing.is_none() && self.mem.contains_key(PHOTO),
        })
    }

    pub(super) fn photo_action(&mut self, what: &str) {
        match what {
            "pick" => self.photo_pick(),
            "remove" => self.photo_send(None),
            "keep" => self.photo_keep(),
            "cancel" => {
                self.photo.framing = None;
                self.photo.of.1.clear();
                self.set_mem(PHOTO, None);
                // the one the server has comes back
                self.fetch_card();
                self.pending_focus_key = Some("card_photo".into());
            }
            how => {
                if let Some((_, f)) = &mut self.photo.framing {
                    *f = moved(f, how);
                    self.photo_show();
                }
            }
        }
    }

    fn photo_pick(&mut self) {
        if !self.photo.here {
            self.notice(t("arena.no_photos"), t("arena.no_cards_body"));
        } else if matches!(self.acct_state(self.sel), AcctState::Anonymous) {
            self.notice(t("arena.photo_account"), t("arena.photo_account_body"));
        } else if crate::adminscreen::open_pictures() {
            self.photo.away = true;
        } else {
            self.notice(t("arena.photo_phone"), t("arena.photo_phone_body"));
        }
    }

    /// Look for what the gallery handed over (every tick).
    pub(super) fn photo_back(&mut self) {
        if !self.photo.away {
            return;
        }
        let Some(chosen) = crate::adminscreen::take_picked() else {
            return;
        };
        self.photo.away = false;
        if let Some(path) = chosen.into_iter().next() {
            let open =
                move || cardimage::open(&path).map_err(|e| OnlineError::Decode(format!("{e:#}")));
            self.jobs.push(Job::PhotoOpened(Pending::spawn(open)));
        }
    }

    pub(super) fn photo_opened(&mut self, img: OnlineResult<MemImage>) {
        match img {
            Ok(_) if self.state != State::Card => {}
            Ok(img) => {
                self.photo.framing = Some((img, Frame::default()));
                self.photo_show();
                self.pending_focus_key = Some("card_photo_keep".into());
            }
            Err(e) => {
                log::warn!("online: picture: {e}");
                self.notice(t("arena.photo_bad"), t("arena.photo_bad_body"));
            }
        }
    }

    fn photo_show(&mut self) {
        if let Some((img, f)) = &self.photo.framing {
            let shown = cardimage::framed(img, f);
            self.set_mem(PHOTO, Some(shown));
        }
    }

    /// The framed picture goes to the server.
    pub(super) fn photo_keep(&mut self) {
        if self.photo.framing.take().is_some() {
            let shown = self.mem.get(PHOTO).cloned();
            self.photo_send(shown);
        }
    }

    fn photo_send(&mut self, img: Option<MemImage>) {
        if img.is_none() {
            self.set_mem(PHOTO, None);
        }
        let (c, server) = (self.client.clone(), self.client.server.clone());
        let job = Pending::spawn(move || {
            let bytes = match &img {
                Some(i) => {
                    cardimage::encode(i).map_err(|e| OnlineError::Decode(format!("{e:#}")))?
                }
                None => Vec::new(),
            };
            c.set_card_image(&bytes)
        });
        self.jobs.push(Job::PhotoKept(server, job));
        self.pending_focus_key = Some("card_photo".into());
    }

    pub(super) fn photo_sent(&mut self, server: String, name: OnlineResult<String>) {
        match name {
            Ok(name) => {
                let gone = name.is_empty();
                if self.photo.of.0 == server {
                    self.photo.of.1 = name;
                }
                if gone {
                    self.notice(t("arena.photo_gone"), t("arena.photo_gone_body"));
                } else {
                    self.notice(t("arena.photo_kept"), t("arena.photo_kept_body"));
                }
            }
            Err(e) => {
                log::warn!("online: picture: {e}");
                self.photo.of.1.clear();
                self.set_mem(PHOTO, None);
                self.fetch_card();
                self.notice(t("arena.photo_lost"), t("arena.photo_lost_body"));
            }
        }
    }

    /// The pictures of both players of match `id`, for its page.
    pub(super) fn fetch_faces(&mut self, id: u64, cards: &[CardInfo; 2]) {
        let who = [0, 1].map(|i| {
            let named = cards[i].image.as_ref().is_some_and(|n| !n.is_empty());
            named.then_some(cards[i].profile.id)
        });
        if who == [None; 2] {
            return;
        }
        let c = self.client.clone();
        let job = Pending::spawn(move || {
            // (one that does not come leaves the other)
            Ok(who.map(|w| w.and_then(|id| read(&c, id).ok().flatten())))
        });
        self.jobs.push(Job::Faces(id, job));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_stays_on_the_picture() {
        let mut f = Frame::default();
        for how in ["in", "left", "up"] {
            for _ in 0..30 {
                f = moved(&f, how);
            }
        }
        assert_eq!((f.zoom, f.at), (1.0, [0.0, 0.0]));
        for how in ["out", "right", "down"] {
            for _ in 0..30 {
                f = moved(&f, how);
            }
        }
        assert_eq!((f.zoom, f.at), (0.0, [1.0, 1.0]));
        assert_eq!(moved(&f, "else"), f);
    }
}
