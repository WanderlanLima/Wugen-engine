//! When what the project's owner says about a fighter holds: a mark
//! (hidden, under maintenance, new, featured) may begin and end on a day of
//! its own, and a file sent ahead of time joins the game on the day it is
//! launched. Part of the signed panel ([`crate::panel`]), written in the Modo
//! Adm ([`crate::adminscreen`]). Days are the owner's ([`events::today`]) and
//! go by the player's clock, as the events' do.
//!
//! A game older than this reads the marks and not their days: there a mark
//! holds until it is published without.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::events::{DAY, today};
use crate::panel::{Fighter, Panel};

/// The marks that may have days: how the panel and the page call each.
pub const MARKS: [&str; 4] = ["hidden", "paused", "new", "star"];

/// The first moment it holds and the first it does not any more; 0: open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Span {
    pub from: u64,
    pub until: u64,
}

impl Span {
    pub fn holds(self, now: u64) -> bool {
        now >= self.from && !self.over(now)
    }

    pub fn over(self, now: u64) -> bool {
        self.until != 0 && now >= self.until
    }

    fn open(self) -> bool {
        self == Self::default()
    }

    /// Move an end by whole days. The start does not go before today; past
    /// it, there is none. An end that was not there is a week from today.
    pub fn step(&mut self, end: bool, by: i64, now: u64) {
        let day = today(now);
        let step = |at: u64| at.saturating_add_signed(by * DAY as i64);
        if end {
            self.until = match self.until {
                0 if by > 0 => day.max(self.from) + 7 * DAY,
                0 => 0,
                u => step(u),
            };
            if self.until <= self.from.max(day) {
                self.until = 0;
            }
        } else {
            let from = step(self.from.max(day));
            self.from = if from > day { from } else { 0 };
            if self.until != 0 {
                self.until = self.until.max(self.from + DAY);
            }
        }
    }

    /// `DE 03/01 ATÉ 10/01`, for the owner; empty: always.
    pub fn said(self) -> String {
        let from = (self.from != 0).then(|| format!("DE {}", day_of(self.from)));
        // (the last day it still holds)
        let until = (self.until != 0).then(|| format!("ATÉ {}", day_of(self.until - DAY)));
        let both: Vec<String> = from.into_iter().chain(until).collect();
        both.join(" ")
    }
}

/// `03/01` of a moment.
pub fn day_of(at: u64) -> String {
    crate::owner::say_when(at).chars().take(5).collect()
}

/// One of [`MARKS`] of a fighter.
pub fn mark<'a>(f: &'a mut Fighter, name: &str) -> Option<&'a mut bool> {
    Some(match name {
        "hidden" => &mut f.hidden,
        "paused" => &mut f.paused,
        "new" => &mut f.new,
        "star" => &mut f.star,
        _ => return None,
    })
}

pub fn has(f: &Fighter, name: &str) -> bool {
    mark(&mut f.clone(), name).is_some_and(|b| *b)
}

/// Only days of marks that are on, and that say something.
fn tidy(f: &mut Fighter) {
    let on: Vec<&str> = MARKS.into_iter().filter(|m| has(f, m)).collect();
    f.days.retain(|k, s| on.contains(&k.as_str()) && !s.open());
}

/// Say the days of a mark.
pub fn set(f: &mut Fighter, name: &str, s: Span) {
    f.days.insert(name.into(), s);
    tidy(f);
}

pub fn span(f: &Fighter, name: &str) -> Span {
    f.days.get(name).copied().unwrap_or_default()
}

/// The panel as it holds at `now`: marks out of their days are off.
pub fn at(p: &Panel, now: u64) -> Panel {
    let mut p = p.clone();
    for f in p.fighters.values_mut().filter(|f| !f.days.is_empty()) {
        for m in MARKS {
            if !span(f, m).holds(now)
                && let Some(b) = mark(f, m)
            {
                *b = false;
            }
        }
    }
    p
}

/// Take out what is over: a mark whose last day passed, a launch that is
/// done with (`waiting`: its file is still held back).
pub fn clean(p: &mut Panel, now: u64, waiting: impl Fn(&str) -> bool) {
    let keys: Vec<String> = p.fighters.keys().cloned().collect();
    for k in keys {
        p.change(&k, |f| {
            for m in MARKS {
                if span(f, m).over(now)
                    && let Some(b) = mark(f, m)
                {
                    *b = false;
                }
            }
            tidy(f);
        });
    }
    p.launch.retain(|k, at| *at > now || waiting(k));
}

/// The next moment something of `p` begins or ends.
pub fn next(p: &Panel, now: u64) -> Option<u64> {
    let marks = p.fighters.values().flat_map(|f| f.days.values());
    let ends = marks.flat_map(|s| [s.from, s.until]);
    ends.chain(p.launch.values().copied())
        .filter(|t| *t > now)
        .min()
}

/// Whose file, held back until now, is in the game (`launch`: by
/// [`crate::panel::id_key`]).
pub fn launched(launch: &BTreeMap<String, u64>, id: &str, now: u64) -> bool {
    let k = crate::panel::id_key(id);
    launch.get(&k).is_some_and(|at| *at <= now)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_798_460_000;

    #[test]
    fn a_mark_holds_on_its_days_only() {
        let mut p = Panel::default();
        let day = today(NOW);
        p.change("Kaito", |f| {
            (f.new, f.star, f.hidden) = (true, true, true);
            let (from, until) = (day + 2 * DAY, day + 4 * DAY);
            set(f, "new", Span { from, until });
            set(
                f,
                "hidden",
                Span {
                    from: 0,
                    until: from,
                },
            );
        });
        let see = |now: u64| {
            let p = at(&p, now);
            let f = p.fighter("Kaito").cloned().unwrap();
            (f.new, f.star, f.hidden)
        };
        assert_eq!(see(NOW), (false, true, true));
        assert_eq!(see(day + 2 * DAY), (true, true, false));
        assert_eq!(see(day + 4 * DAY), (false, true, false));
        assert_eq!(next(&p, NOW), Some(day + 2 * DAY));
        let mut q = p.clone();
        clean(&mut q, day + 5 * DAY, |_| false);
        let f = q.fighter("Kaito").unwrap();
        assert!(!f.new && !f.hidden && f.star && f.days.is_empty());
        // turned off, its days go too
        p.change("Kaito", |f| {
            f.new = false;
            set(f, "star", Span::default());
        });
        assert_eq!(p.fighter("Kaito").unwrap().days.len(), 1);
    }

    #[test]
    fn days_are_moved_and_told() {
        let day = today(NOW);
        let mut s = Span::default();
        s.step(false, -1, NOW);
        s.step(true, -1, NOW);
        assert_eq!(s, Span::default(), "nothing before today");
        s.step(false, 1, NOW);
        assert_eq!(s.from, day + DAY);
        s.step(true, 1, NOW);
        assert_eq!(s.until, day + 8 * DAY);
        assert_eq!(
            s.said(),
            format!("DE {} ATÉ {}", day_of(day + DAY), day_of(day + 7 * DAY))
        );
        for _ in 0..9 {
            s.step(false, 1, NOW);
        }
        assert_eq!(s.until, s.from + DAY, "a day at least");
        for _ in 0..20 {
            s.step(false, -1, NOW);
        }
        assert_eq!(s.from, 0);
        for _ in 0..20 {
            s.step(true, -1, NOW);
        }
        assert_eq!(s, Span::default());
    }

    #[test]
    fn a_launch_waits_for_its_day() {
        let mut p = Panel::default();
        p.launch.insert("kaito2".into(), NOW + DAY);
        assert!(!launched(&p.launch, "Kaito-2", NOW));
        assert!(launched(&p.launch, "Kaito-2", NOW + DAY));
        assert!(!launched(&p.launch, "Ryo", NOW + DAY));
        clean(&mut p, NOW + DAY, |_| true);
        assert_eq!(p.launch.len(), 1, "the file is still held back");
        clean(&mut p, NOW + DAY, |_| false);
        assert!(p.launch.is_empty());
    }
}
