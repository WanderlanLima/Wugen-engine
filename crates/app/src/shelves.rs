//! The fighters of a list the way the CHARACTER SELECT has them
//! ([`crate::roster`]): a shelf per universe, the forms of one fighter on one
//! card. The CATALOGUE and the Modo Adm show theirs like this on a theme with
//! shelves.

use crate::variants::Variants;

/// What a list knows of a fighter.
pub struct One<'a> {
    pub id: &'a str,
    pub name: &'a str,
    /// Its universe ([`crate::universe::Universes::of`]).
    pub world: usize,
    /// Its place in front of the others ([`crate::panel::Panel::place`]).
    pub place: usize,
    /// Not on this device.
    pub away: bool,
}

/// A row on the screen.
#[derive(Debug, PartialEq, Eq)]
pub struct Row {
    pub world: usize,
    /// The first of its universe: it has the name.
    pub named: bool,
    /// Cards of the whole universe.
    pub count: usize,
    /// It scrolls sideways; else it is as wide as the screen and the next
    /// row goes on.
    pub rail: bool,
    /// The fighters of each card, the first one in front.
    pub cards: Vec<Vec<usize>>,
}

/// `all` in rows of `fits` cards. `forms`: who shares a card (`None`: each
/// has its own). The fighters of no universe (`others`), and a universe shown
/// `alone`, fill the screen from top to bottom.
pub fn rows(
    all: &[One],
    forms: Option<&Variants>,
    others: usize,
    alone: bool,
    fits: usize,
) -> Vec<Row> {
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by_cached_key(|&i| {
        let f = &all[i];
        (f.world, f.place, f.away, f.name.to_ascii_lowercase())
    });
    let cards: Vec<Vec<usize>> = match forms {
        Some(v) => v.cards(&all.iter().map(|f| (f.id, f.world)).collect::<Vec<_>>()),
        None => (0..all.len()).map(|i| vec![i]).collect(),
    };
    let mut card_of = vec![0; all.len()];
    for (k, card) in cards.iter().enumerate() {
        for &i in card {
            card_of[i] = k;
        }
    }
    // a card stands where the first of its forms does, in the universe of
    // the one in front
    let mut seen = vec![false; cards.len()];
    let mut heads: Vec<usize> = order.into_iter().map(|i| card_of[i]).collect();
    heads.retain(|&k| !std::mem::replace(&mut seen[k], true));
    let world = |k: usize| all[cards[k][0]].world;
    heads.sort_by_key(|&k| world(k));
    let mut out = Vec::new();
    for group in heads.chunk_by(|&a, &b| world(a) == world(b)) {
        let w = world(group[0]);
        let rail = w != others && !alone;
        let wide = if rail { group.len() } else { fits.max(1) };
        for (n, part) in group.chunks(wide).enumerate() {
            out.push(Row {
                world: w,
                named: n == 0,
                count: group.len(),
                rail,
                cards: part.iter().map(|&k| cards[k].clone()).collect(),
            });
        }
    }
    out
}

/// The form a card shows: the one last looked at, else the first on this
/// device, else the first.
pub fn front(
    card: &[usize],
    looked: impl Fn(usize) -> bool,
    here: impl Fn(usize) -> bool,
) -> usize {
    let find = |f: &dyn Fn(usize) -> bool| card.iter().copied().find(|&i| f(i));
    find(&looked).or_else(|| find(&here)).unwrap_or(card[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(id: &'static str, world: usize, away: bool) -> One<'static> {
        One {
            id,
            name: id,
            world,
            place: usize::MAX,
            away,
        }
    }

    #[test]
    fn a_shelf_per_universe_and_the_rest_in_rows() {
        let mut all = vec![
            one("Zed", 2, false),
            one("Mia", 1, false),
            one("Kai", 0, true),
            one("Ana", 0, true),
            one("Bob", 0, false),
            one("Leo", 2, false),
            one("Rex", 2, false),
        ];
        let of = |all: &[One], alone, fits| -> Vec<(usize, bool, bool, Vec<usize>)> {
            rows(all, None, 2, alone, fits)
                .into_iter()
                .map(|r| (r.world, r.named, r.rail, r.cards.concat()))
                .collect()
        };
        assert_eq!(
            of(&all, false, 2),
            [
                // (what is on the device first)
                (0, true, true, vec![4, 3, 2]),
                (1, true, true, vec![1]),
                (2, true, false, vec![5, 6]),
                (2, false, false, vec![0]),
            ]
        );
        // the owner's order comes before that
        all[2].place = 0;
        assert_eq!(of(&all, false, 2)[0].3, [2, 4, 3]);
        assert_eq!(of(&all[2..5], true, 2).len(), 2, "alone: it fills rows");
        assert_eq!(rows(&all, None, 2, false, 2)[0].count, 3);
        assert!(rows(&[], None, 2, false, 2).is_empty());
    }

    #[test]
    fn a_card_shows_what_was_looked_at() {
        let card = [4, 7, 9];
        assert_eq!(front(&card, |i| i == 9, |i| i == 7), 9);
        assert_eq!(front(&card, |_| false, |i| i == 7), 7);
        assert_eq!(front(&card, |_| false, |_| false), 4);
    }
}
