//! What the project's owner tells the players on the title: notices, events
//! with dates and the fighter of the week. They are part of the signed panel
//! ([`crate::panel`]) and written in the Modo Adm ([`crate::adminscreen`]).
//! Dates go by the player's clock.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::lang::{t, tf};
use crate::panel::{Panel, id_key};

pub const DAY: u64 = 86_400;
/// The owner's midnight (three hours behind UTC).
const ZONE: u64 = 3 * 3600;
/// An event is announced this long before it starts.
const AHEAD: u64 = 7 * DAY;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Notice,
    Event,
    /// The fighter of the week.
    Week,
    /// A banner or a clip ([`crate::showcase`]).
    Show,
    /// Of a newer game than this one.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Event {
    pub kind: Kind,
    pub title: String,
    pub text: String,
    /// By [`id_key`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fighters: Vec<String>,
    /// Unix seconds; the end is the first moment it is over, 0: it stays.
    pub from: u64,
    pub until: u64,
    #[serde(skip_serializing_if = "plain")]
    pub show: crate::showcase::Show,
}

fn plain(s: &crate::showcase::Show) -> bool {
    *s == crate::showcase::Show::default()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    Ahead,
    On,
    Over,
}

/// The owner's day `now` is in, by its first moment.
pub fn today(now: u64) -> u64 {
    now.saturating_sub(ZONE) / DAY * DAY + ZONE
}

/// Whole days, a begun one counts.
fn days(from: u64, to: u64) -> u64 {
    to.saturating_sub(from).div_ceil(DAY)
}

impl Event {
    pub fn new(kind: Kind, now: u64) -> Self {
        let from = today(now);
        Self {
            kind,
            from,
            until: if matches!(kind, Kind::Notice | Kind::Show) {
                0
            } else {
                from + 7 * DAY
            },
            ..Default::default()
        }
    }

    pub fn when(&self, now: u64) -> When {
        if now < self.from {
            When::Ahead
        } else if self.until != 0 && now >= self.until {
            When::Over
        } else {
            When::On
        }
    }

    /// There is something to show.
    pub fn whole(&self) -> bool {
        match self.kind {
            Kind::Week => !self.fighters.is_empty(),
            Kind::Show => self.show.media.is_some(),
            Kind::Unknown => false,
            _ => !self.title.is_empty(),
        }
    }

    /// Move an end by `by` days: at least one day lasts, and no end is a week
    /// from today once it is moved.
    pub fn move_day(&mut self, end: bool, by: i64, now: u64) {
        let step = |at: u64| at.saturating_add_signed(by * DAY as i64);
        if !end {
            let last = self.until;
            self.from = step(self.from);
            if last != 0 {
                self.until = last.max(self.from + DAY);
            }
        } else if self.until == 0 {
            self.until = today(now).max(self.from) + 7 * DAY;
        } else {
            self.until = step(self.until).max(self.from + DAY);
        }
    }

    /// `TERMINA EM 3 DIAS`, in the player's language.
    fn left(&self, now: u64) -> String {
        match self.when(now) {
            When::Ahead => match days(now, self.from) {
                0 | 1 => t("title.starts_tomorrow").into(),
                n => tf("title.starts_in_n_days", &[("n", &n)]),
            },
            _ if self.until == 0 => String::new(),
            _ => match days(now, self.until) {
                0 | 1 => t("title.ends_today").into(),
                2 => t("title.ends_tomorrow").into(),
                n => tf("title.ends_in_n_days", &[("n", &(n - 1))]),
            },
        }
    }
}

/// The notices and events to show now: the ones on, what ends first in front,
/// then those announced.
pub fn on_show(p: &Panel, now: u64) -> Vec<&Event> {
    let shows = |e: &&Event| {
        e.whole()
            && match (e.kind, e.when(now)) {
                (Kind::Week | Kind::Show, _) | (_, When::Over) => false,
                (_, When::On) => true,
                (kind, When::Ahead) => kind == Kind::Event && e.from - now <= AHEAD,
            }
    };
    let mut all: Vec<&Event> = p.events.values().filter(shows).collect();
    let end = |e: &Event| if e.until == 0 { u64::MAX } else { e.until };
    all.sort_by_key(|e| {
        (
            e.when(now) != When::On,
            e.kind == Kind::Notice,
            end(e),
            e.from,
        )
    });
    all
}

/// The fighter of the week, by [`id_key`].
pub fn week(p: &Panel, now: u64) -> Option<&str> {
    let on = |e: &&Event| e.kind == Kind::Week && e.whole() && e.when(now) == When::On;
    let last = p.events.values().filter(on).max_by_key(|e| e.from)?;
    last.fighters.first().map(String::as_str)
}

/// A fighter is in an event that is on.
pub fn takes_part(p: &Panel, id: &str, now: u64) -> bool {
    let k = id_key(id);
    let on = |e: &&Event| e.kind == Kind::Event && e.whole() && e.when(now) == When::On;
    p.events
        .values()
        .filter(on)
        .any(|e| e.fighters.contains(&k))
}

/// For the title: `{on, open, many, count, tag, event, title, text, left,
/// timed, has_cast, cast}` of the one at `at`.
pub fn title_json(p: &Panel, now: u64, at: usize, open: bool) -> Value {
    let all = on_show(p, now);
    let Some(e) = all.get(at % all.len().max(1)) else {
        return json!({ "on": false, "open": false });
    };
    let names: Vec<String> = e.fighters.iter().map(|k| name(k)).collect();
    let event = e.kind == Kind::Event;
    json!({
        "on": true,
        "open": open,
        "many": all.len() > 1,
        "count": format!("{} / {}", at % all.len() + 1, all.len()),
        "tag": t(if event { "title.event" } else { "title.notice" }),
        "event": event,
        "title": e.title.to_uppercase(),
        "text": e.text,
        "left": e.left(now),
        "timed": !e.left(now).is_empty(),
        "update": false,
        "has_cast": !names.is_empty(),
        "cast": tf("title.in_event", &[("who", &names.join(", "))]),
    })
}

/// A fighter's name by its key: the owner's, the catalogue's, else the key.
pub fn name(k: &str) -> String {
    let own = crate::panel::get().fighter(k).and_then(|f| f.name.clone());
    let listed = || {
        let c = crate::catalog::get()?;
        let all = c.list(crate::catalog::Kind::Char);
        let item = all.iter().find(|i| id_key(&i.0.id) == k)?;
        Some(item.0.name.clone())
    };
    own.or_else(listed)
        .unwrap_or_else(|| k.to_string())
        .to_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    // 26/12/2026 15:00 where the owner is
    const NOW: u64 = 1_798_308_000;

    fn panel(all: Vec<Event>) -> Panel {
        let all = all.into_iter().enumerate();
        Panel {
            events: all.map(|(i, e)| (i.to_string(), e)).collect(),
            ..Default::default()
        }
    }

    fn event(kind: Kind, title: &str, from: i64, len: u64) -> Event {
        let from = today(NOW).saturating_add_signed(from * DAY as i64);
        Event {
            kind,
            title: title.into(),
            fighters: vec!["ryo".into()],
            from,
            until: if len == 0 { 0 } else { from + len * DAY },
            ..Default::default()
        }
    }

    #[test]
    fn a_day_begins_at_the_owners_midnight() {
        assert_eq!(crate::owner::say_when(today(NOW)), "26/12/2026 00:00");
        assert_eq!(today(today(NOW)), today(NOW));
        assert_eq!(today(today(NOW) - 1), today(NOW) - DAY);
    }

    #[test]
    fn what_is_on_shows_first() {
        let p = panel(vec![
            event(Kind::Notice, "AVISO", 0, 0),
            event(Kind::Event, "LONGO", -1, 9),
            event(Kind::Event, "CURTO", 0, 1),
            event(Kind::Event, "PASSOU", -5, 5),
            event(Kind::Event, "LOGO", 3, 2),
            event(Kind::Event, "LONGE", 30, 2),
            event(Kind::Notice, "AVISO FUTURO", 2, 0),
            event(Kind::Event, "", 0, 3),
            event(Kind::Week, "", 0, 7),
        ]);
        let titles: Vec<&str> = on_show(&p, NOW).iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, ["CURTO", "LONGO", "AVISO", "LOGO"]);
        assert_eq!(week(&p, NOW), Some("ryo"));
        assert_eq!(week(&p, NOW + 7 * DAY), None);
        assert!(takes_part(&p, "Ryo", NOW));
        assert!(!takes_part(&p, "Mia", NOW) && !takes_part(&p, "Ryo", NOW + 60 * DAY));
    }

    #[test]
    fn dates_move_by_days() {
        let mut e = event(Kind::Event, "X", 0, 1);
        e.move_day(true, -1, NOW);
        assert_eq!(e.until, e.from + DAY, "it lasts a day at least");
        e.move_day(false, 3, NOW);
        assert_eq!((e.from, e.until - e.from), (today(NOW) + 3 * DAY, DAY));
        let mut n = Event::new(Kind::Notice, NOW);
        assert_eq!(n.when(NOW + 900 * DAY), When::On);
        n.move_day(true, 1, NOW);
        assert_eq!(n.until, today(NOW) + 7 * DAY);
        assert_eq!(
            (days(NOW, NOW), days(NOW, NOW + 1), days(0, DAY + 1)),
            (0, 1, 2)
        );
    }

    /// A panel of a later game with a kind this one does not know.
    #[test]
    fn a_kind_from_the_future_is_left_out() {
        let e: Event = serde_json::from_str(r#"{"kind":"raid","title":"X","new":1}"#).unwrap();
        assert_eq!(e.kind, Kind::Unknown);
        assert!(on_show(&panel(vec![e]), NOW).is_empty());
    }
}
