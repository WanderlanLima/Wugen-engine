//! ARENA: what a player's own server (the Wugen Server app) opens into: a
//! door with its login, then a hall with the player's card, every way to
//! fight, the season and the rival. The official server keeps the hub's
//! panel, and so does a theme without these pages.

use super::*;

/// The node only a theme with the arena's pages has.
const MARK: &str = "id = \"arena_ranked\"";
/// The card's picture ([`OnlineScreen::mem`]).
pub(super) const COVER: &str = "arena_cover";
/// The colour of an arena whose host chose none.
pub(super) const PLAIN: &str = "#1fa3b8";
/// Where each division begins, the lowest first.
const TIERS: [(&str, i32); 7] = [
    ("TIN", 0),
    ("BRONZE", 1000),
    ("SILVER", 1200),
    ("GOLD", 1400),
    ("PLATINUM", 1600),
    ("DIAMOND", 1800),
    ("LEGEND", 2000),
];

pub(super) fn drawn_by(page: &str) -> bool {
    page.contains(MARK)
}

/// A division in the player's language; a word of the server's own stays.
pub(super) fn tier_name(rank: &str) -> String {
    match rank {
        "TIN" => t("arena.tin"),
        "BRONZE" => t("arena.bronze"),
        "SILVER" => t("arena.silver"),
        "GOLD" => t("arena.gold"),
        "PLATINUM" => t("arena.platinum"),
        "DIAMOND" => t("arena.diamond"),
        "LEGEND" => t("arena.legend"),
        other => other,
    }
    .to_string()
}

/// How far `rating` is into its division (0..100), and the next one with the
/// points it takes.
fn climb(rating: i32) -> (i32, Option<(&'static str, i32)>) {
    let at = TIERS.iter().rposition(|t| rating >= t.1).unwrap_or(0);
    let Some(&(next, to)) = TIERS.get(at + 1) else {
        return (100, None);
    };
    let from = TIERS[at].1;
    let pct = (rating - from).max(0) * 100 / (to - from);
    (pct, Some((next, to - rating)))
}

fn season_left(s: &rugen_proto::Season) -> String {
    let left = match s.secs_left {
        0 => s.ends_at.saturating_sub(now_secs()),
        n => n,
    };
    match left / 86_400 {
        0 | 1 => t("arena.last_hours").into(),
        n => tf("arena.days_left", &[("n", &n)]),
    }
}

impl OnlineScreen {
    /// Server row `i` opens as an arena.
    pub(super) fn is_arena(&self, i: usize) -> bool {
        self.arenas
            && self.auto.is_none()
            && self
                .servers
                .get(i)
                .is_some_and(|r| !r.official && r.trust != Trust::Impostor)
    }

    /// The row of the server we are on.
    fn here(&self) -> Option<usize> {
        let at = |r: &ServerRow| official::same_server(&r.addr, &self.client.server);
        self.servers.iter().position(at)
    }

    /// We are on an arena with an account.
    pub(super) fn arena_open(&self) -> bool {
        self.client.key.is_some() && self.here().is_some_and(|i| self.is_arena(i))
    }

    /// A division as the page we are on says it.
    pub(super) fn tier(&self, rank: &str) -> String {
        match self.arena {
            true => tier_name(rank),
            false => rank.to_string(),
        }
    }

    pub(super) fn enter_arena(&mut self) {
        if let Some(i) = self.here() {
            self.sel = i;
            // (the key may have been revoked on another device)
            self.check_account(i);
        }
        self.arena = true;
        self.state = State::Arena;
        self.pending_action = None;
        self.pending_focus_key = Some("arena_ranked".into());
        self.board_season = None;
        self.board_fighters = false;
        self.board_fighter = None;
        self.fetch_board();
        self.arena_poll();
        self.fetch_cover();
        self.rival = self.find_rival();
        self.fetch_card();
        self.fetch_progress();
    }

    /// What changes while the player looks.
    pub(super) fn arena_poll(&mut self) {
        let c = self.client.clone();
        self.jobs.push(Job::Rooms(Pending::spawn(move || {
            Ok((c.rooms()?, c.live_matches().unwrap_or_default()))
        })));
        let (c, id) = (self.client.clone(), self.my_id());
        self.jobs
            .push(Job::Me(Pending::spawn(move || c.profile(id))));
    }

    /// The name and the picture of the fighter on the card, read away from
    /// the screen; one at a time, for whoever steps through a long list.
    pub(super) fn fetch_cover(&mut self) {
        let id = self.card_char();
        let busy = self.jobs.iter().any(|j| matches!(j, Job::Cover(..)));
        if busy || self.cover.as_ref().is_some_and(|c| c.0 == id) {
            return;
        }
        let lib = self.lib.clone();
        self.jobs.push(Job::Cover(Pending::spawn(move || {
            let read = || {
                let e = lib.find_char(&id)?;
                lib.prepare_char(&e).ok()?;
                let (dir, m) = crate::prepare::ready_char(&lib, &e)?;
                let big = m.portrait_big.as_ref().map(|p| p.file.clone());
                let file = big.or_else(|| m.art.clone());
                let image = file.and_then(|f| crate::cardart::read(&dir.join(f)).ok());
                Some((m.display_name.clone(), image))
            };
            let (name, image) = read().unwrap_or_default();
            Ok((id, name, image))
        })));
    }

    pub(super) fn cover_read(&mut self, id: String, name: String, image: Option<MemImage>) {
        match image {
            Some(i) => self.mem.insert(COVER.into(), i),
            None => self.mem.remove(COVER),
        };
        self.cover = Some((id, name));
        // (another one may have been chosen meanwhile)
        self.fetch_cover();
    }

    /// Whom this player met most here: name, won, lost; and the latest streak
    /// of wins.
    fn find_rival(&self) -> (Option<crate::history::Rival>, u32) {
        let addr = &self.client.server;
        let key = self.profile.online_keys.get(addr);
        let h = crate::history::History::load(&self.root);
        let s = crate::history::sum(&h.on(Some((addr, key.map_or("", String::as_str)))));
        let streak = if s.streak_won { s.streak } else { 0 };
        (s.rivals.into_iter().next(), streak)
    }

    /// The hub's panel for arena row `i`.
    pub(super) fn arena_panel(&self, i: usize) -> Value {
        let r = &self.servers[i];
        let info = r.info.as_ref();
        let motd = info.map(|i| i.motd.trim().to_uppercase());
        let mut said = Vec::new();
        if !r.fight.official() {
            said.push(r.fight.line());
        }
        said.extend(motd.filter(|m| !m.is_empty()));
        let who = match self.acct_state(i) {
            AcctState::Named(n) => tf("arena.you_are", &[("name", &n.to_uppercase())]),
            _ => t("arena.make_an_account").into(),
        };
        json!({
            "arena": {
                "name": self.row_name(i),
                "color": self.row_color(i).unwrap_or(PLAIN),
                "motd": said.join(" / "),
                "online": info.map_or(0, |i| i.online).to_string(),
                "rooms": info.map_or(0, |i| i.rooms).to_string(),
                "ping": r.ping.map_or("--".into(), |p| p.to_string()),
                "who": who,
                "own": r.public.is_none(),
                "idle": self.pending_action.is_none(),
                "busy": self.pending_action.is_some(),
                "busy_line": tf("online.connecting_to_dots", &[("server", &self.row_name(i))]),
            },
        })
    }

    pub(super) fn arena_action(&mut self, what: &str) {
        match what {
            "forgot" => self.open_forgot(),
            "quests" => self.open_quests(),
            "secret" => self.open_secret(),
            "login" => self.open_form(AcctForm::Login),
            "create" => {
                let kind = match self.acct_state(self.acct_server) {
                    AcctState::Anonymous => AcctForm::Claim,
                    _ => AcctForm::Create,
                };
                self.open_form(kind);
            }
            "card" => self.open_card(),
            // an account without a name: the door gives it one
            "claim" => {
                let i = self.sel;
                self.connect_after = true;
                self.pending_action = Some("arena".into());
                self.open_account(i);
            }
            "settings" => {
                let i = self.sel;
                self.open_profile();
                self.select_account(i);
                self.pending_focus_key = Some(format!("acct_list[{i}].card"));
            }
            "history" => {
                self.hist_here = true;
                self.action("online:history");
            }
            "tournament" => {
                self.action("online:create");
                self.form.tournament = 8;
                self.from_arena = true;
            }
            "code" => {
                self.action("online:join");
                self.from_arena = true;
            }
            "rooms" => {
                self.from_arena = false;
                self.run_action("lobby");
            }
            "new_room" => {
                self.action("online:create");
                self.from_arena = true;
            }
            _ => self.run_action(what),
        }
    }

    pub(super) fn door_json(&self) -> Value {
        let kind = self.acct_form;
        let login = kind == AcctForm::Login && !self.forgot;
        let info = self.servers.get(self.acct_server);
        let info = info.and_then(|r| r.info.as_ref());
        json!({
            "motd": info.map_or("".into(), |i| i.motd.trim().to_uppercase()),
            "online": info.map_or(0, |i| i.online).to_string(),
            "rooms": info.map_or(0, |i| i.rooms).to_string(),
            "name": self.row_name(self.acct_server),
            "color": self.row_color(self.acct_server).unwrap_or(PLAIN),
            "login": login,
            "create": !login && !self.forgot,
            "forgot": self.forgot && !self.has_codes(self.acct_server),
            "recover": self.forgot && self.has_codes(self.acct_server),
            "lost": self.forgot,
            "form": !self.forgot,
        })
    }

    pub(super) fn arena_json(&self) -> Value {
        let me = self.me.clone().unwrap_or_default();
        let fought = me.wins + me.losses > 0;
        let (pct, next) = climb(me.rating);
        let tier = tier_name(&me.rank);
        let board = self.board.as_ref().filter(|b| !b.finished);
        let top: Vec<Value> = board
            .map(|b| b.rows.iter().take(5).enumerate())
            .into_iter()
            .flatten()
            .map(|(i, p)| {
                json!({
                    "pos": format!("{}", i + 1),
                    "name": p.name.to_uppercase(),
                    "rating": p.rating.to_string(),
                    "you": p.id == me.id,
                })
            })
            .collect();
        let live = self.lives.len() + self.rooms.iter().filter(|r| r.live_match > 0).count();
        let rival = &self.rival.0;
        let i = self.sel;
        let count = |n: usize, some: &'static str| match n {
            0 => t("arena.none_now").to_string(),
            n => tf(some, &[("n", &n)]),
        };
        json!({
            "name": self.row_name(i),
            "color": self.row_color(i).unwrap_or(PLAIN),
            "online": self.servers.get(i).and_then(|r| r.info.as_ref())
                .map_or(String::new(), |i| tn(i.online, "online.player_online", "online.online")),
            "card": self.my_card(),
            "guest": matches!(self.acct_state(i), AcctState::Anonymous),
            "named": !matches!(self.acct_state(i), AcctState::Anonymous),
            "tier": tier,
            "quests": self.quests_done(),
            "secret": if self.progress.as_ref().is_some_and(|p| p.recovery) { t("arena.new_code") } else { t("arena.protect") },
            "codes": self.has_codes(i) && !matches!(self.acct_state(i), AcctState::Anonymous),
            "pct": pct,
            "climb": match next {
                _ if self.me.is_none() => String::new(),
                Some((tier, n)) => tf("arena.points_to", &[("n", &n), ("tier", &tier_name(tier))]),
                None => t("arena.highest_division").into(),
            },
            "ranked_sub": if fought {
                format!("{tier} · {}", me.rating)
            } else {
                t("arena.ranked_sub").into()
            },
            "rooms": count(self.rooms.len(), "arena.n_open"),
            "live": count(live, "arena.n_live"),
            "season": board.map_or(String::new(), |b| tf("leaderboard.season_n", &[("n", &b.season.number)])),
            "season_ends": board.map_or(String::new(), |b| season_left(&b.season)),
            "no_top": board.is_some() && top.is_empty(),
            "top": top,
            "rival": rival.as_ref().map(|r| json!({
                "name": r.name.to_uppercase(),
                "won": r.won.to_string(),
                "lost": r.lost.to_string(),
            })),
            "no_rival": rival.is_none(),
            "watch": live > 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_divisions_are_the_servers() {
        for (i, (name, from)) in TIERS.iter().enumerate() {
            assert_eq!(rugen_proto::rank_name(*from), *name);
            if i > 0 {
                assert_eq!(rugen_proto::rank_name(from - 1), TIERS[i - 1].0);
            }
        }
        assert_eq!(climb(1486), (43, Some(("PLATINUM", 114))));
        assert_eq!(climb(1400), (0, Some(("PLATINUM", 200))));
        assert_eq!(climb(-5), (0, Some(("BRONZE", 1005))));
        assert_eq!(climb(2300), (100, None));
        assert_eq!(tier_name("CHAMPION"), "CHAMPION");
    }

    /// Only Strike draws the arena; the others keep the panel for every server.
    #[test]
    fn only_strike_has_the_arena() {
        for theme in ["ink", "dojo", "beyond", "clash", "rift", "strike"] {
            let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../motif/themes/{theme}/ui/online.toml"));
            let text = std::fs::read_to_string(p).unwrap();
            assert_eq!(drawn_by(&text), theme == "strike", "{theme}");
        }
    }
}
