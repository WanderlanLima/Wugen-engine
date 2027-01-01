//! The picture a player puts on its card in an arena: chosen on the device,
//! framed on the card itself, kept by the server (`/v1/card/image`) and seen
//! by whoever meets the player.

use super::*;
use crate::cardart::Frame;
use crate::cardimage;

/// Mine, in [`OnlineScreen::mem`]: as the card shows it, or all of the one
/// being framed.
pub const PHOTO: &str = "arena_photo";
/// Where the page shows what is being framed (`arena.toml`, `card_photo_view`).
const VIEW: [f32; 4] = [72.0, 104.0, 558.0, 520.0];
/// One press of a button: times closer, share of the view.
const ZOOM: f32 = 1.12;
const MOVE: f32 = 0.05;
/// The whole picture on this device, and how it was framed.
const WHOLE: &str = "cartao-foto.jpg";
const HOW: &str = "cartao-foto.json";

#[derive(Default)]
pub(super) struct Photo {
    /// The server and the name it has for what is in [`PHOTO`] (empty: none).
    of: (String, String),
    /// Whether the server keeps pictures.
    here: bool,
    /// The device's gallery is open.
    away: bool,
    framing: Option<(MemImage, Frame)>,
    /// ... on its way to the server.
    sent: Option<(MemImage, Frame)>,
    /// The mouse holds the picture.
    held: bool,
}

/// How [`WHOLE`] was framed, and what came of it.
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct How {
    server: String,
    name: String,
    zoom: f32,
    at: [f32; 2],
}

pub(super) type Faces = [Option<MemImage>; 2];

fn part(img: &MemImage, f: &Frame) -> [f32; 4] {
    f.part_of([img.0, img.1], cardimage::SIZE)
}

/// `f` with the corner of what it shows at `x`, `y` of the picture.
fn placed(img: &MemImage, f: Frame, [x, y]: [f32; 2]) -> Frame {
    let [_, _, w, h] = part(img, &f);
    let at = |v: f32, len: f32| {
        let room = 1.0 - len;
        if room > 0.0001 {
            (v / room).clamp(0.0, 1.0)
        } else {
            0.5
        }
    };
    Frame {
        at: [at(x, w), at(y, h)],
        ..f
    }
}

/// The picture follows a move of `by` (shares of the view).
fn dragged(img: &MemImage, f: &Frame, by: [f32; 2]) -> Frame {
    let [x, y, w, h] = part(img, f);
    placed(img, *f, [x - by[0] * w, y - by[1] * h])
}

/// `k` times closer; the middle stays.
fn zoomed(img: &MemImage, f: &Frame, k: f32) -> Frame {
    let [x, y, w, h] = part(img, f);
    // (a zoom of 0..1 is one to four times)
    let close = (1.0 + 3.0 * f.zoom) * k;
    let new = Frame {
        zoom: ((close - 1.0) / 3.0).clamp(0.0, 1.0),
        ..*f
    };
    let [_, _, nw, nh] = part(img, &new);
    placed(img, new, [x + (w - nw) / 2.0, y + (h - nh) / 2.0])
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

    /// The part of [`PHOTO`] on show (`x y w h`; empty: all of it).
    pub(super) fn photo_crop(&self) -> String {
        self.photo.framing.as_ref().map_or(String::new(), |(i, f)| {
            let [x, y, w, h] = part(i, f);
            format!("{x:.4} {y:.4} {w:.4} {h:.4}")
        })
    }

    pub(super) fn photo_action(&mut self, what: &str) {
        match what {
            "pick" => self.photo_pick(),
            "remove" => self.photo_send(None),
            "adjust" => self.photo_adjust(),
            "keep" => self.photo_keep(),
            "cancel" => {
                self.photo_left();
            }
            "in" => {
                self.photo_zoom(ZOOM);
            }
            "out" => {
                self.photo_zoom(1.0 / ZOOM);
            }
            "left" => self.photo_by([-MOVE, 0.0]),
            "right" => self.photo_by([MOVE, 0.0]),
            "up" => self.photo_by([0.0, -MOVE]),
            "down" => self.photo_by([0.0, MOVE]),
            "center" => {
                if let Some((_, f)) = &mut self.photo.framing {
                    *f = Frame {
                        zoom: 0.0,
                        at: [0.5, 0.5],
                    };
                }
            }
            _ => {}
        }
    }

    /// Leave the framing: the picture the server has comes back.
    pub(super) fn photo_left(&mut self) -> bool {
        if self.photo.framing.take().is_none() {
            return false;
        }
        self.photo.held = false;
        self.photo.of.1.clear();
        self.set_mem(PHOTO, None);
        self.fetch_card();
        self.pending_focus_key = Some("card_photo".into());
        true
    }

    fn photo_by(&mut self, by: [f32; 2]) {
        if let Some((i, f)) = &mut self.photo.framing {
            *f = dragged(i, f, by);
        }
    }

    /// A finger or the mouse moved that many window pixels.
    pub(super) fn photo_drag(&mut self, x: f32, y: f32) {
        let (x, y) = rugen_ui::window_to_virtual(self.window, x, y);
        self.photo_by([x / VIEW[2], y / VIEW[3]]);
    }

    /// `false`: nothing is being framed.
    pub(super) fn photo_zoom(&mut self, k: f32) -> bool {
        let Some((i, f)) = &mut self.photo.framing else {
            return false;
        };
        *f = zoomed(i, f, k);
        true
    }

    /// Is this point of the window on the picture being framed?
    pub fn glides_at(&self, x: f32, y: f32) -> bool {
        let (x, y) = rugen_ui::window_to_virtual(self.window, x, y);
        let inside = |v: f32, from: f32, len: f32| (from..from + len).contains(&v);
        self.photo.framing.is_some()
            && self.state == State::Card
            && inside(x, VIEW[0], VIEW[2])
            && inside(y, VIEW[1], VIEW[3])
    }

    pub(super) fn photo_press(&mut self, down: bool) {
        self.photo.held = down && self.mouse_px.is_some_and(|(x, y)| self.glides_at(x, y));
    }

    pub(super) fn photo_mouse(&mut self, was: Option<(f32, f32)>, now: (f32, f32)) {
        if let Some(was) = was.filter(|_| self.photo.held) {
            self.photo_drag(now.0 - was.0, now.1 - was.1);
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
            Ok(img) => self.photo_frame(img, Frame::default()),
            Err(e) => {
                log::warn!("online: picture: {e}");
                self.notice(t("arena.photo_bad"), t("arena.photo_bad_body"));
            }
        }
    }

    fn photo_frame(&mut self, img: MemImage, f: Frame) {
        self.set_mem(PHOTO, Some(img.clone()));
        self.photo.framing = Some((img, f));
        self.pending_focus_key = Some("card_photo_keep".into());
    }

    /// Frame the picture on the card again: all of it when it was chosen on
    /// this device, else what the server has.
    fn photo_adjust(&mut self) {
        let how: How = std::fs::read(self.root.join(HOW))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let same = (&how.server, &how.name) == (&self.photo.of.0, &self.photo.of.1);
        let whole = same.then(|| cardimage::open(&self.root.join(WHOLE)));
        if let Some(Ok(img)) = whole {
            let f = Frame {
                zoom: how.zoom.clamp(0.0, 1.0),
                at: how.at,
            };
            self.photo_frame(img, f);
        } else if let Some(img) = self.mem.get(PHOTO).cloned() {
            self.photo_frame(img, Frame::default());
        }
    }

    /// The framed picture goes to the server.
    pub(super) fn photo_keep(&mut self) {
        if let Some((img, f)) = self.photo.framing.take() {
            let shown = cardimage::framed(&img, &f);
            self.photo.held = false;
            self.photo.sent = Some((img, f));
            self.set_mem(PHOTO, Some(shown.clone()));
            self.photo_send(Some(shown));
        }
    }

    /// What the server took can be framed again later.
    fn photo_store(&self, img: &MemImage, f: &Frame) {
        let how = How {
            server: self.photo.of.0.clone(),
            name: self.photo.of.1.clone(),
            zoom: f.zoom,
            at: f.at,
        };
        let write = || -> anyhow::Result<()> {
            std::fs::write(self.root.join(WHOLE), cardimage::whole(img)?)?;
            std::fs::write(self.root.join(HOW), serde_json::to_vec(&how)?)?;
            Ok(())
        };
        if let Err(e) = write() {
            log::warn!("online: the whole picture: {e:#}");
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
                let sent = self.photo.sent.take();
                if self.photo.of.0 == server {
                    self.photo.of.1 = name;
                    if let Some((img, f)) = sent.filter(|_| !gone) {
                        self.photo_store(&img, &f);
                    }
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
    fn the_picture_follows_the_finger() {
        // a tall one: the frame is as wide as it, and moves up and down
        let img: MemImage = (618, 1152, Vec::new());
        let f = Frame {
            zoom: 0.0,
            at: [0.5, 0.0],
        };
        let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.001);
        assert!(near(part(&img, &f), [0.0, 0.0, 1.0, 0.5]));
        let up = dragged(&img, &f, [0.3, -0.5]);
        assert!(near(part(&img, &up), [0.0, 0.25, 1.0, 0.5]), "{up:?}");
        // never past its ends
        let end = dragged(&img, &up, [0.0, -9.0]);
        assert!(near(part(&img, &end), [0.0, 0.5, 1.0, 0.5]));
        // closer around the middle, and back
        let close = zoomed(&img, &up, 2.0);
        assert!(
            near(part(&img, &close), [0.25, 0.375, 0.5, 0.25]),
            "{close:?}"
        );
        assert!(near(
            part(&img, &zoomed(&img, &close, 0.5)),
            part(&img, &up)
        ));
        assert_eq!(zoomed(&img, &close, 99.0).zoom, 1.0);
        assert_eq!(zoomed(&img, &close, 0.01).zoom, 0.0);
        // to a side, once there is room
        let side = dragged(&img, &close, [-0.5, 0.0]);
        assert!(near(part(&img, &side), [0.5, 0.375, 0.5, 0.25]));
    }
}
