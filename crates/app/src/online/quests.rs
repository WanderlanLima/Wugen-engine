//! Level, challenges and prizes of an arena, as its server reckons them
//! (`/v1/progress`).

use super::*;
use crate::playercard::{Card, TITLES};
use rugen_net::online::{Challenge, Prize, Progress};

/// What a challenge or a prize counts.
fn counts(what: &str) -> &'static str {
    match what {
        "fight" => t("arena.q_fight"),
        "win" | "wins" => t("arena.q_win"),
        "ranked" => t("arena.q_ranked"),
        "ranked_win" => t("arena.q_ranked_win"),
        "foes" => t("arena.q_foes"),
        "row" => t("arena.q_row"),
        "level" => t("arena.level"),
        "rating" => t("arena.points"),
        "weeks" => t("arena.q_weeks"),
        _ => "",
    }
}

fn left(secs: u64) -> String {
    match (secs / 86_400, secs / 3600) {
        (0, 0) => t("arena.last_hours").into(),
        (0, h) => tf("arena.hours_left", &[("n", &h)]),
        (d, _) => tf("arena.days_left", &[("n", &d)]),
    }
}

fn challenge(c: &Challenge) -> Value {
    let done = c.now >= c.n;
    json!({
        "what": counts(&c.what),
        "count": format!("{}/{}", c.now, c.n),
        "pct": c.now.min(c.n) * 100 / c.n.max(1),
        "xp": format!("+{} XP", c.xp),
        "done": done,
        "open": !done,
    })
}

/// What `p` asks for, in one line.
fn asks(p: &Prize) -> String {
    match p.need.as_str() {
        "season" => tf("arena.q_season", &[("n", &p.n)]),
        _ => format!("{}: {}", counts(&p.need), p.n),
    }
}

impl OnlineScreen {
    pub(super) fn fetch_progress(&mut self) {
        if self.jobs.iter().any(|j| matches!(j, Job::Progress(_))) {
            return;
        }
        let c = self.client.clone();
        self.jobs
            .push(Job::Progress(Pending::spawn(move || c.progress())));
    }

    /// News since this device last looked: XP, a level, prizes.
    pub(super) fn progress_read(&mut self, p: Progress) {
        let have: Vec<&Prize> = p.prizes.iter().filter(|p| p.have).collect();
        let addr = self.client.server.clone();
        let seen = self.profile.arena_seen.get(&addr).copied();
        let now = (p.xp, p.level, have.len() as u32);
        if let Some((xp, level, prizes)) = seen.filter(|s| p.xp > s.0) {
            let mut body = Vec::new();
            if p.level > level {
                body.push(format!("{} {}", t("arena.level"), p.level));
            }
            if now.2 > prizes {
                body.push(tf("arena.new_prizes", &[("n", &(now.2 - prizes))]));
            }
            let body = match body.is_empty() {
                true => t("arena.xp_body").to_string(),
                false => body.join(" · "),
            };
            self.notice(&format!("+{} XP", p.xp - xp), &body);
        }
        if seen != Some(now) {
            self.profile.arena_seen.insert(addr, now);
            self.profile.save(&self.root);
        }
        self.progress = Some(p);
    }

    pub(super) fn open_quests(&mut self) {
        if self.progress.is_none() {
            self.notice(t("arena.no_quests"), t("arena.no_cards_body"));
            return;
        }
        self.state = State::Quests;
        self.pending_focus_key = Some("quest_card".into());
        self.fetch_progress();
    }

    fn prize(&self, kind: &str, name: &str) -> Option<&Prize> {
        let all = &self.progress.as_ref()?.prizes;
        all.iter().find(|p| p.kind == kind && p.name == name)
    }

    /// This look of the card is not won yet: what it asks for. A server
    /// without prizes gives none of them.
    pub(super) fn locked(&self, kind: &str, name: &str) -> Option<String> {
        if !crate::playercard::is_prize(kind, name) {
            return None;
        }
        match self.prize(kind, name) {
            Some(p) => (!p.have).then(|| asks(p)),
            None => Some(t("arena.no_cards_body").into()),
        }
    }

    /// The next title from `at` this player may wear.
    pub(super) fn next_title(&self, at: usize, dir: &str) -> usize {
        let mut i = at;
        for _ in 0..TITLES.len() {
            i = super::cardedit::step(i, TITLES.len(), dir);
            if self.locked("title", TITLES[i]).is_none() {
                break;
            }
        }
        i
    }

    /// The arena's button, with how many of today's are done.
    pub(super) fn quests_done(&self) -> String {
        let name = t("arena.quests");
        self.progress.as_ref().map_or(name.into(), |p| {
            let done = p.daily.iter().filter(|c| c.now >= c.n).count();
            format!("{name} {done}/{}", p.daily.len())
        })
    }

    pub(super) fn quests_page(&self) -> Value {
        let p = self.progress.clone().unwrap_or_default();
        let color = |name: &str| crate::playercard::COLORS.iter().find(|c| c.0 == name);
        let rank = self.me.as_ref().map_or("", |m| &m.rank);
        let prizes: serde_json::Map<String, Value> = p
            .prizes
            .iter()
            .map(|p| {
                let c = color(&p.name);
                let card = Card {
                    title: p.name.clone(),
                    ..Default::default()
                };
                let count = match p.need.as_str() {
                    "season" => String::new(),
                    _ => format!("{}/{}", p.now.min(p.n), p.n),
                };
                let v = json!({
                    "have": p.have,
                    "locked": !p.have,
                    "asks": match p.need.as_str() {
                        "season" => asks(p),
                        need => counts(need).to_string(),
                    },
                    "count": count,
                    "art": if p.kind == "frame" { format!("{}:s", crate::cardframe::key(rank, &p.name)) } else { String::new() },
                    "title": if p.kind == "title" { card.title_text() } else { "" },
                    "c1": c.map(|c| c.1),
                    "c2": c.map(|c| c.2),
                });
                (p.name.clone(), v)
            })
            .collect();
        let won = p.prizes.iter().filter(|p| p.have).count();
        json!({
            "level": format!("{} {}", t("arena.level"), p.level),
            "xp": format!("{} / {} XP", p.into, p.need),
            "pct": p.into * 100 / p.need.max(1),
            "daily": p.daily.iter().map(challenge).collect::<Vec<_>>(),
            "weekly": challenge(&p.weekly),
            "day_left": left(p.day_left),
            "week_left": left(p.week_left),
            "won": format!("{won}/{}", p.prizes.len()),
            "p": prizes,
            "color": self.row_color(self.sel).unwrap_or(arena::PLAIN),
            "card": self.my_card(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_counted_has_its_words() {
        for what in [
            "fight",
            "win",
            "ranked",
            "ranked_win",
            "foes",
            "row",
            "level",
            "wins",
            "rating",
            "weeks",
        ] {
            assert!(!counts(what).is_empty(), "{what}");
        }
        assert_eq!(counts("future"), "");
    }

    #[test]
    fn a_challenge_fills_up() {
        let c = |now| {
            challenge(&Challenge {
                what: "win".into(),
                n: 3,
                now,
                xp: 160,
            })
        };
        assert_eq!((&c(1)["pct"], &c(1)["done"]), (&json!(33), &json!(false)));
        assert_eq!(
            (&c(3)["count"], &c(3)["done"]),
            (&json!("3/3"), &json!(true))
        );
    }

    #[test]
    fn time_left_reads() {
        assert!(left(3 * 86_400 + 5).contains('3'));
        assert!(left(7_300).contains('2'));
        assert_eq!(left(60), t("arena.last_hours"));
    }
}
