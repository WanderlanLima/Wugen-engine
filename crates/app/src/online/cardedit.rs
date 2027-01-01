//! The player's card in an arena: read, changed and kept there
//! (`/v1/card`), and laid beside the opponent's before a fight.

use super::arena::COVER;
use super::*;
use crate::playercard::{BACKS, COLORS, Meeting, Shown, TITLES};

/// Frames beside each other on the page.
const FRAME_ROW: usize = 9;

fn parse(v: &Value) -> Card {
    serde_json::from_value(v.clone()).unwrap_or_default()
}

/// One step from `at` around a list of `n`.
pub(super) fn step(at: usize, n: usize, dir: &str) -> usize {
    match dir {
        "prev" => (at + n - 1) % n,
        _ => (at + 1) % n,
    }
}

impl OnlineScreen {
    /// The fighter on the card: the one chosen for it, else the one this
    /// player brings.
    pub(super) fn card_char(&self) -> String {
        let own = &self.profile.card_char;
        match self.lib.find_char(own) {
            Some(_) => own.clone(),
            None => self.my_char(),
        }
    }

    pub(super) fn fetch_card(&mut self) {
        if self.jobs.iter().any(|j| matches!(j, Job::Card(_))) {
            return;
        }
        self.card_here = None;
        self.photo_of_here();
        let (c, id) = (self.client.clone(), self.my_id());
        self.jobs
            .push(Job::Card(Pending::spawn(move || c.card(id))));
    }

    pub(super) fn card_read(&mut self, c: CardInfo) {
        if c.profile.id != self.my_id() {
            return;
        }
        self.card_here = Some(true);
        self.rival.1 = c.streak;
        self.photo_named(c.image.as_deref());
        // (one on its way to the server is newer)
        if !self.jobs.iter().any(|j| matches!(j, Job::CardKept(..))) {
            self.card = parse(&c.card);
            self.card_kept = self.card.clone();
        }
        if std::mem::take(&mut self.card_open) && self.state == State::Arena {
            self.open_card();
        }
    }

    pub(super) fn card_unread(&mut self, e: &OnlineError) {
        log::info!("online: card: {e}");
        self.card = Card::default();
        self.card_kept = Card::default();
        // a server from before the cards
        if matches!(e, OnlineError::Server(e) if e == "no such route") {
            self.card_here = Some(false);
        }
        if std::mem::take(&mut self.card_open) {
            match self.card_here {
                Some(_) => self.open_card(),
                None => self.notice(t("arena.card_unread"), t("arena.card_unread_body")),
            }
        }
    }

    pub(super) fn open_card(&mut self) {
        match self.card_here {
            Some(true) => {
                self.state = State::Card;
                self.frame_page = self.card.frame() / FRAME_ROW;
                self.pending_focus_key = Some("card_done".into());
            }
            Some(false) => self.notice(t("arena.no_cards"), t("arena.no_cards_body")),
            // never the page before the card: what it does not show would be lost
            None => {
                self.card_open = true;
                self.fetch_card();
            }
        }
    }

    /// Back to the arena; what changed goes to the server.
    pub(super) fn card_done(&mut self) {
        self.photo_keep();
        if self.card != self.card_kept {
            let was = std::mem::replace(&mut self.card_kept, self.card.clone());
            let (c, card) = (self.client.clone(), json!(self.card));
            let job = Pending::spawn(move || c.set_card(&card));
            self.jobs.push(Job::CardKept(job, was));
        }
        self.state = State::Arena;
        self.pending_focus_key = Some("arena_card".into());
    }

    /// The server did not take the card: PRONTO tries again.
    pub(super) fn card_lost(&mut self, was: Card, why: &str) {
        log::warn!("online: card: {why}");
        self.card_kept = was;
        self.toast = Some(Toast {
            title: t("arena.card_lost").into(),
            body: t("arena.card_lost_body").into(),
            retry: None,
            error: true,
            at: self.tick,
        });
    }

    pub(super) fn card_action(&mut self, what: &str) {
        let (kind, name) = what.split_once(':').unwrap_or((what, ""));
        if let Some(asks) = self.locked(kind, name) {
            self.notice(t("arena.prize"), &asks);
            return;
        }
        match kind {
            "done" => self.card_done(),
            "photo" => self.photo_action(name),
            "frames" => {
                let pages = crate::cardframe::all().len().div_ceil(FRAME_ROW);
                self.frame_page = step(self.frame_page, pages, name);
            }
            "color" => self.card.color = name.into(),
            "back" => self.card.back = name.into(),
            "frame" => self.card.frame = name.into(),
            "title" => {
                let at = self.next_title(self.card.title(), name);
                self.card.title = TITLES[at].into();
            }
            "fighter" => {
                let all = self.lib.chars();
                let now = self.card_char();
                let at = all.iter().position(|e| e.id == now).unwrap_or(0);
                if let Some(e) = all.get(step(at, all.len().max(1), name)) {
                    self.profile.card_char.clone_from(&e.id);
                    self.profile.save(&self.root);
                    self.fetch_cover();
                }
            }
            _ => {}
        }
    }

    /// My card's data for the arena and for the page that changes it.
    pub(super) fn my_card(&self) -> Value {
        let me = self.me.clone().unwrap_or_default();
        let shown = Shown {
            card: self.card.clone(),
            id: me.id,
            name: self.my_name(),
            place: self.row_name(self.sel),
            season: self.season_now(),
            rank: me.rank.clone(),
            rating: me.rating,
            wins: me.wins,
            losses: me.losses,
            streak: self.rival.1,
            level: self.progress.as_ref().map_or(0, |p| p.level),
        };
        let art = self.mem.get(COVER).map(crate::cardart::fills);
        let key = format!("mem:{COVER}");
        let photo = self.photo_key();
        let mut d = shown.data(art.map(|fills| (key.as_str(), fills)), photo.as_deref());
        d["fighter"] = json!(self.card_fighter());
        d["photo_crop"] = json!(self.photo_crop());
        d
    }

    /// The name of the fighter on the card.
    fn card_fighter(&self) -> String {
        let id = self.card_char();
        match &self.cover {
            Some((of, name)) if *of == id && !name.is_empty() => name.to_uppercase(),
            _ => id.replace('_', " ").to_uppercase(),
        }
    }

    fn season_now(&self) -> String {
        let board = self.board.as_ref().filter(|b| !b.finished);
        board.map_or(String::new(), |b| arena::season_name(&b.season))
    }

    pub(super) fn card_page(&self) -> Value {
        let title = self.card.title_text();
        let (_, c1, c2) = COLORS[self.card.color()];
        let looks = |kind: &str, all: &[&str], now: usize| -> Vec<Value> {
            let one = |(i, n): (usize, &&str)| json!({ "name": n, "on": i == now, *n: true, "locked": self.locked(kind, n).is_some() });
            all.iter().enumerate().map(one).collect()
        };
        let all = crate::cardframe::all();
        let rank = &self.me.as_ref().map_or("", |m| &m.rank);
        let mut frames = looks("frame", all, self.card.frame());
        frames.drain(..self.frame_page * FRAME_ROW);
        frames.truncate(FRAME_ROW);
        for f in &mut frames {
            let name = f["name"].as_str().unwrap_or_default();
            f["art"] = json!(format!("{}:s", crate::cardframe::key(rank, name)));
            f["here"] = json!(true);
        }
        let color = self.card.color();
        let colors: Vec<Value> = COLORS
            .iter()
            .enumerate()
            .map(|(i, c)| json!({ "name": c.0, "c1": c.1, "c2": c.2, "on": i == color, "locked": self.locked("color", c.0).is_some() }))
            .collect();
        json!({
            "card": self.my_card(),
            "c1": c1,
            "c2": c2,
            "fighter": self.card_fighter(),
            "title": if title.is_empty() { t("arena.t_none") } else { title },
            "colors": colors,
            "backs": looks("back", &BACKS, self.card.back()),
            "frames": frames,
            "more_frames": all.len() > FRAME_ROW,
            "frame_page": format!("{}/{}", self.frame_page + 1, all.len().div_ceil(FRAME_ROW)),
            "photo": self.photo_json(),
        })
    }

    /// What the cards' page shows before the fight exists; `have`: the sides
    /// whose picture it has.
    pub fn brisk_wait(&self, have: [bool; 2]) -> Option<Wait> {
        let mx = self.mx.as_ref()?;
        let v = mx.snap.view.as_ref()?;
        let me = usize::from(v.side == 2);
        let (up, down) = (&mx.snap.uploads, &mx.snap.downloads);
        let moving = |x: &[Xfer]| {
            let part = x.iter().map(Xfer::fraction).sum::<f32>() / x.len().max(1) as f32;
            (!x.iter().all(Xfer::finished)).then_some(part)
        };
        let pct = |what: &str, part: f32| format!("{what} {}%", (part * 100.0) as i32);
        let (line, done) = if mx.snap.preparing || v.fighters[me].is_none() {
            (t("online.preparing_your_fighter").to_string(), 0.05)
        } else if v.fighters[1 - me].is_none() {
            (t("select.they_are_picking").to_string(), 0.1)
        } else if let Some(part) = moving(down) {
            (pct(t("online.receiving_fighter"), part), 0.1 + 0.5 * part)
        } else if let Some(part) = moving(up) {
            (pct(t("online.sending_fighter"), part), 0.1 + 0.5 * part)
        } else {
            (t("watch.connecting_to_the_match").to_string(), 0.65)
        };
        let sides = [0, 1].map(|i| {
            let d = &v.fighters[i].as_ref()?.decl;
            // (looked up now and then: the opponent's file is on its way)
            let look = !have[i] && self.tick % 15 == 0;
            let def = look.then(|| self.lib.def_for_fingerprint(&d.fingerprint));
            Some((d.name.clone(), def.flatten()))
        });
        let stage = v.stage.as_ref().map(|c| c.decl.name.clone());
        Some(Wait {
            line,
            done,
            sides,
            stage: stage.unwrap_or_default(),
        })
    }

    /// The cards of the match being arranged.
    pub fn brisk_cards(&self) -> Option<Meeting> {
        let mx = self.mx.as_ref()?;
        let side = mx.snap.view.as_ref()?.side;
        let bout = Bout {
            match_id: mx.driver.id,
            players: mx.players,
            my_side: usize::from(side == 2),
            ranked: mx.ranked,
            spectator: side > 2,
        };
        self.cards_of(&bout, mx.room.as_deref())
    }

    /// How much of the cards arrived (0: none, 1: the cards, 2: the pictures).
    pub fn cards_here(&self) -> u8 {
        let id = self.mx.as_ref().map(|m| m.driver.id);
        let cards = self.meeting.as_ref().is_some_and(|c| Some(c.0) == id);
        let faces = self.faces.as_ref().is_some_and(|c| Some(c.0) == id);
        u8::from(cards) + u8::from(cards && faces)
    }

    /// Read both players' cards while match `id` gets ready. The official
    /// server has none, and neither do others than Wugen Server's.
    pub(super) fn fetch_meeting(&mut self, id: u64, players: [u64; 2]) {
        self.meeting = None;
        self.faces = None;
        if self.trust_of(&self.client.server).is_official() || players.contains(&0) {
            return;
        }
        let c = self.client.clone();
        let [a, b] = players;
        // (a hiccup of the line must not cost the page its cards)
        let read = move |id| {
            let mut got = c.card(id);
            for _ in 0..3 {
                if got.is_ok() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(400));
                got = c.card(id);
            }
            got
        };
        let job = Pending::spawn(move || Ok([read(a)?, read(b)?]));
        self.jobs.push(Job::Meeting(id, job));
    }

    /// Both cards of match `m`, if they came in time.
    pub(super) fn cards_of(&self, m: &Bout, room: Option<&str>) -> Option<Meeting> {
        let (_, cards) = self.meeting.as_ref().filter(|c| c.0 == m.match_id)?;
        let sides = cards.clone().map(|c| Shown {
            card: parse(&c.card),
            id: c.profile.id,
            place: self.server_name(),
            season: self.season_now(),
            rank: c.profile.rank,
            rating: c.profile.rating,
            wins: c.profile.wins,
            losses: c.profile.losses,
            streak: c.streak,
            level: c.level,
            name: c.profile.name,
        });
        let score = (!m.spectator).then(|| {
            let h = crate::history::History::load(&self.root);
            let key = self.profile.online_keys.get(&self.client.server);
            let here = h.on(Some((&self.client.server, key.map_or("", String::as_str))));
            let foe = m.players[1 - m.my_side];
            let mut score = [0, 0];
            for f in here.into_iter().filter(|f| f.foe_id == foe) {
                score[if f.won { m.my_side } else { 1 - m.my_side }] += 1;
            }
            score
        });
        let label = match (m.ranked, room) {
            (true, _) => t("online.ranked").to_string(),
            (_, Some(code)) => format!("{} {code}", t("arena.room")),
            _ => t("online.quick_match").to_string(),
        };
        let faces = self.faces.as_ref().filter(|f| f.0 == m.match_id);
        Some(Meeting {
            sides,
            photos: faces.map(|f| f.1.clone()).unwrap_or_default(),
            label,
            score,
        })
    }
}

/// A match as its cards need it.
pub(super) struct Bout {
    pub match_id: u64,
    pub players: [u64; 2],
    pub my_side: usize,
    pub ranked: bool,
    pub spectator: bool,
}

/// The cards' page while the match is being arranged.
pub struct Wait {
    pub line: String,
    /// 0 to 1.
    pub done: f32,
    /// Each fighter's name and, when asked for and here, its file.
    pub sides: [Option<(String, Option<PathBuf>)>; 2],
    pub stage: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lists_go_around() {
        assert_eq!([step(0, 3, "prev"), step(2, 3, "next")], [2, 0]);
        assert_eq!([step(1, 3, "prev"), step(1, 3, "next")], [0, 2]);
    }

    #[test]
    fn a_card_from_elsewhere_reads() {
        assert_eq!(parse(&json!({})), Card::default());
        assert_eq!(parse(&json!({"color": 3})), Card::default());
        assert_eq!(parse(&json!({"color": "ice", "new": 1})).color(), 4);
    }
}
