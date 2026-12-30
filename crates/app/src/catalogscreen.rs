//! The CATALOGUE page (`ui/catalog.toml`): everything the project's releases
//! offer, by kind, with what is installed and a tap to download the rest.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::{Value, json};

use crate::catalog::{Catalog, Item, Job, Kind, Status, size};
use crate::lang::{t, tf};
use crate::shelves;
use crate::universe::Universes;
use crate::variants::Variants;

const KINDS: [(Kind, &str); 3] = [
    (Kind::Char, "catalog.fighters"),
    (Kind::Stage, "catalog.stages"),
    (Kind::Music, "catalog.songs"),
];

#[derive(Default)]
pub struct Page {
    tab: usize,
    query: String,
    /// The list of the fighters kept apart is open ("jump force" was searched
    /// for), until a tab is tapped.
    apart: bool,
    /// The box of the search is to be emptied.
    clear: bool,
    /// DOWNLOAD ALL was tapped once: the next tap starts it.
    sure: bool,
    /// The card tapped last: BAIXAR gets it (a tap on a card never downloads).
    picked: Option<String>,
    seen: u64,
    /// A theme with shelves: cards in a plain row, and on a shelf beside its
    /// universe (0: no such theme).
    cols: usize,
    rail: usize,
    /// The groups and the shared cards, as the CHARACTER SELECT has them.
    worlds: Universes,
    forms: Variants,
    /// The universe shown alone.
    only: Option<usize>,
    /// The form each card shows, by the first of its forms (ids).
    form: HashMap<String, String>,
    /// The drawing of the one picked, when it is on this device.
    art: Option<String>,
}

type Row = (Arc<Item>, bool, Option<Job>);

/// On its way.
fn coming(r: &Row) -> bool {
    matches!(r.2, Some(Job::Queued | Job::Running(_)))
}

fn matches(i: &Item, query: &str) -> bool {
    query.is_empty()
        || [&i.name, &i.id, &i.author]
            .iter()
            .any(|s| s.to_lowercase().contains(query))
}

/// Not here and not on its way.
fn missing(r: &Row) -> bool {
    !r.1 && !matches!(r.2, Some(Job::Queued | Job::Running(_) | Job::Done))
}

/// The next visit starts at the songs.
static SONGS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn songs_first() {
    SONGS.store(true, std::sync::atomic::Ordering::Relaxed);
}

impl Page {
    pub fn open() -> Self {
        let songs = SONGS.swap(false, std::sync::atomic::Ordering::Relaxed);
        if let Some(c) = crate::catalog::get() {
            c.look_installed();
            c.retry();
            c.renew(crate::catalog::STALE);
            c.check_updates();
            if songs {
                return Self {
                    tab: 2,
                    ..Self::default()
                }
                .grouped();
            }
            // the notice of the title leads here: to the tab it is about
            if let Some(tab) = KINDS.iter().position(|k| !c.outdated(k.0).is_empty()) {
                return Self {
                    tab,
                    ..Self::default()
                }
                .grouped();
            }
        }
        Self::default().grouped()
    }

    /// Read the universes and the shared cards.
    fn grouped(mut self) -> Self {
        self.group();
        self
    }

    fn group(&mut self) {
        if let Some(c) = crate::catalog::get() {
            let had = self.only.and_then(|u| self.worlds.names.get(u).cloned());
            self.worlds = crate::roster::load_universes(c.library());
            self.forms = Variants::load(&c.library().root);
            let at = |n: String| self.worlds.names.iter().position(|w| *w == n);
            self.only = match self.only {
                Some(_) if had.is_none() => Some(self.worlds.others()),
                _ => had.and_then(at),
            };
        }
    }

    /// How many cards the theme's rows hold; `true`: not as many as they had.
    pub fn fit(&mut self, cards: Option<usize>, rail: Option<usize>) -> bool {
        let had = (self.cols, self.rail);
        self.cols = cards.unwrap_or(self.cols).max(1);
        self.rail = rail.unwrap_or(self.rail).max(1);
        had != (self.cols, self.rail)
    }

    /// Something moved since the last draw.
    pub fn moved(&mut self) -> bool {
        let now = crate::catalog::get().map_or(0, |c| c.generation());
        let moved = std::mem::replace(&mut self.seen, now) != now;
        if moved && self.cols > 0 {
            self.group();
        }
        moved
    }

    /// Cancel goes from one universe to all of them first.
    pub fn back(&mut self) -> bool {
        if self.apart {
            self.leave();
            return true;
        }
        self.only.take().is_some()
    }

    /// Out of the list kept apart.
    fn leave(&mut self) {
        if std::mem::take(&mut self.apart) {
            self.query.clear();
            self.clear = true;
            self.picked = None;
            self.art = None;
        }
    }

    /// The search was dropped here: its box is to be emptied too.
    pub fn cleared(&mut self) -> bool {
        std::mem::take(&mut self.clear)
    }

    /// Everything of the open list.
    fn list(&self, c: &Catalog) -> Vec<Row> {
        if self.apart {
            c.list_extras()
        } else {
            c.list(KINDS[self.tab].0)
        }
    }

    fn rows(&self, c: &Catalog) -> Vec<Row> {
        let q = self.query.trim().to_lowercase();
        let q = if self.apart {
            crate::catalog::extra_filter(&q)
        } else {
            &q
        };
        let mut rows = self.list(c);
        // (hidden by the project's owner: not on offer)
        rows.retain(|r| !crate::panel::put_away(r.0.kind, &r.0.id) && !r.0.is_3d());
        rows.retain(|r| {
            let name = shown(&r.0);
            matches(&r.0, q) || name.to_lowercase().contains(q)
        });
        if let Some(u) = self.alone() {
            rows.retain(|r| self.worlds.of(&r.0.id) == u);
        }
        // what has a newer version comes first
        let old = c.outdated(KINDS[self.tab].0);
        rows.sort_by_key(|r| !old.contains(&r.0.id));
        rows
    }

    /// The universe shown alone (what a search finds comes from all of them).
    fn alone(&self) -> Option<usize> {
        let fighters = KINDS[self.tab].0 == Kind::Char;
        self.only
            .filter(|_| fighters && !self.apart && self.query.trim().is_empty())
    }

    /// The fighter as big as its sprites are, when it is on this device.
    fn look_at(&self, c: &Catalog) -> Option<String> {
        let id = self.picked.as_ref()?;
        let lib = c.library();
        let entry = lib.find_char(id).filter(|e| e.id == *id)?;
        let (dir, m) = crate::prepare::ready_char(lib, &entry)?;
        Some(dir.join(m.portrait_big?.file).display().to_string())
    }

    fn pick(&mut self, c: &Catalog, id: &str) {
        self.picked = Some(id.to_string());
        self.art = (KINDS[self.tab].0 == Kind::Char && self.cols > 0)
            .then(|| self.look_at(c))
            .flatten();
    }

    /// The fighters of `rows` in shelves, by their index there.
    fn shelved(&self, rows: &[Row]) -> Vec<shelves::Row> {
        let panel = crate::panel::get();
        let names: Vec<String> = rows.iter().map(|r| shown(&r.0)).collect();
        let ones: Vec<shelves::One> = rows
            .iter()
            .zip(&names)
            .map(|(r, name)| shelves::One {
                id: &r.0.id,
                name,
                world: self.worlds.of(&r.0.id),
                place: panel.place(&r.0.id),
                away: !r.1,
            })
            .collect();
        let alone = self.alone().is_some();
        let others = self.worlds.others();
        shelves::rows(&ones, Some(&self.forms), others, alone, self.rail)
    }

    fn world_name(&self, u: usize) -> String {
        let name = self.worlds.names.get(u).map(String::as_str);
        name.unwrap_or(t("select.universe_others")).to_uppercase()
    }

    /// For a theme with shelves: the rows of cards, and the one picked with
    /// the forms it shares a card with.
    fn shelves_json(&self, rows: &[Row], cards: &[Value]) -> Value {
        let at = |id: &str| rows.iter().position(|r| r.0.id == id);
        let fighters = KINDS[self.tab].0 == Kind::Char;
        let (mut on_shelves, mut plain) = (Vec::new(), Vec::new());
        let mut deck_of = Vec::new();
        let picked = self.picked.as_deref().and_then(at);
        if fighters && !self.apart && self.query.trim().is_empty() {
            let alone = self.alone().is_some();
            for r in self.shelved(rows) {
                let row: Vec<Value> = r
                    .cards
                    .iter()
                    .map(|deck| {
                        let shows = self.form.get(&rows[deck[0]].0.id);
                        let i =
                            shelves::front(deck, |i| shows == Some(&rows[i].0.id), |i| rows[i].1);
                        let mut card = cards[i].clone();
                        card["stacked"] = json!(deck.len() > 1);
                        card["forms"] = json!(deck.len().to_string());
                        if picked.is_some_and(|p| deck.contains(&p)) {
                            card["on"] = json!(true);
                            deck_of.clone_from(deck);
                        }
                        card
                    })
                    .collect();
                on_shelves.push(json!({
                    "named": r.named, "world": self.world_name(r.world),
                    "alone": alone, "count": r.count,
                    "press": format!("cat:world:{}", r.world), "cards": row,
                }));
            }
        } else {
            for (n, part) in cards.chunks(self.cols.max(1)).enumerate() {
                let mut part = part.to_vec();
                if let Some(p) = picked.filter(|p| p / self.cols.max(1) == n) {
                    part[p % self.cols.max(1)]["on"] = json!(true);
                }
                plain.push(json!({ "cards": part }));
            }
        }
        let both = |shelves: Vec<Value>, rows: Vec<Value>, side: Value| {
            json!({
                "show_shelves": !shelves.is_empty(), "shelves": shelves,
                "show_rows": !rows.is_empty(), "rows": rows, "side": side,
            })
        };
        let Some(p) = picked else {
            return both(on_shelves, plain, json!({ "marked": false, "idle": true }));
        };
        let mut side = cards[p].clone();
        let forms: Vec<Value> = deck_of
            .iter()
            .filter(|_| deck_of.len() > 1)
            .map(|&i| {
                let c = &cards[i];
                json!({
                    "face": c["face"], "has_face": c["has_face"], "initial": c["initial"],
                    "on": i == p, "here": c["here"],
                    "action": format!("cat:form:{}", rows[i].0.id),
                })
            })
            .collect();
        side["marked"] = json!(true);
        side["idle"] = json!(false);
        side["long"] = json!(
            side["name"]
                .as_str()
                .is_some_and(|n| n.chars().count() > 11)
        );
        side["world"] = json!(if self.apart {
            crate::catalog::EXTRAS_NAME.to_string()
        } else if fighters {
            self.world_name(self.worlds.of(&rows[p].0.id))
        } else {
            String::new()
        });
        side["whole"] = json!(self.art.is_some());
        side["portrait"] = json!(self.art.is_none() && side["has_face"] == true);
        side["blank"] = json!(self.art.is_none() && side["has_face"] != true);
        if let Some(a) = &self.art {
            side["face"] = json!(a);
        }
        side["formed"] = json!(!forms.is_empty());
        side["forms"] = json!(forms);
        both(on_shelves, plain, side)
    }

    /// Here in a version the catalogue replaced, and not on its way.
    fn old(&self, c: &Catalog, r: &Row) -> bool {
        r.1 && !coming(r) && c.outdated(r.0.kind).contains(&r.0.id)
    }

    /// `cat:<what>:<arg>`.
    pub fn action(&mut self, a: &str) {
        let Some(c) = crate::catalog::get() else {
            return;
        };
        let (what, arg) = a.split_once(':').unwrap_or((a, ""));
        let sure = std::mem::take(&mut self.sure);
        match what {
            "tab" => {
                self.leave();
                self.tab = arg.parse().unwrap_or(0).min(KINDS.len() - 1);
                self.picked = None;
                self.art = None;
            }
            "query" => {
                self.query = arg.to_string();
                if crate::catalog::extra_query(&arg.to_lowercase()).is_some() && !self.apart {
                    self.apart = true;
                    self.tab = 0;
                    self.picked = None;
                    self.art = None;
                }
                if self.apart {
                    c.want_extras();
                }
            }
            "sel" => self.pick(c, arg),
            // another form of the card: the card shows it from now on
            "form" => {
                let rows = self.rows(c);
                let deck = self
                    .shelved(&rows)
                    .into_iter()
                    .flat_map(|r| r.cards)
                    .find(|d| d.iter().any(|&i| rows[i].0.id == arg));
                if let Some(first) = deck.map(|d| rows[d[0]].0.id.clone()) {
                    self.form.insert(first, arg.to_string());
                }
                self.pick(c, arg);
            }
            // a universe's name: it alone, or all of them again
            "world" => {
                let at = arg.parse().ok();
                self.only = if self.only.is_some() { None } else { at };
            }
            "get" => {
                // BAIXAR: the card picked last (arg empty)
                let id = if arg.is_empty() {
                    self.picked.clone().unwrap_or_default()
                } else {
                    arg.to_string()
                };
                if let Some((i, ..)) = self.list(c).into_iter().find(|(i, ..)| i.id == id) {
                    c.fetch(&i, true, crate::temp::Origin::Catalog);
                }
            }
            "all" if c.busy() > 0 => c.stop(),
            // (tens of GB: those come one by one)
            "all" if self.apart => {}
            "all" if self.rows(c).iter().any(|r| self.old(c, r)) => {
                for r in self.rows(c).iter().filter(|r| self.old(c, r)) {
                    c.fetch(&r.0, false, crate::temp::Origin::Catalog);
                }
            }
            "all" if sure => {
                for r in self.rows(c).iter().filter(|r| missing(r)) {
                    c.fetch(&r.0, false, crate::temp::Origin::Catalog);
                }
            }
            "all" => self.sure = true,
            _ => {}
        }
    }

    pub fn data(&self) -> Value {
        let Some(c) = crate::catalog::get() else {
            return json!({ "tabs": [], "cards": [], "line": t("catalog.offline"), "all": { "on": false } });
        };
        let mut tabs: Vec<Value> = KINDS
            .iter()
            .enumerate()
            .map(|(i, (kind, label))| {
                json!({
                    "label": format!("{} · {}", crate::lang::t(label), offered(c, *kind)),
                    "on": i == self.tab && !self.apart,
                    "off": i != self.tab || self.apart,
                    "action": format!("cat:tab:{i}"),
                })
            })
            .collect();
        if self.apart {
            // (the themes have room for three)
            let label = format!(
                "{} · {}",
                crate::catalog::EXTRAS_NAME,
                c.list_extras().len()
            );
            tabs.insert(
                0,
                json!({ "label": label, "on": true, "off": false, "action": "cat:open" }),
            );
            tabs.truncate(KINDS.len());
        }
        let rows = self.rows(c);
        let temps = c.temp_ids();
        let temp = |r: &Row| r.1 && temps.contains(&r.0.id.to_lowercase());
        let newer = c.outdated(KINDS[self.tab].0);
        let old = |r: &Row| r.1 && newer.contains(&r.0.id);
        let cards: Vec<Value> = rows.iter().map(|r| card(c, r, temp(r), old(r))).collect();
        // the card picked, if it is on this page's list and not here yet
        let pick = self
            .picked
            .as_ref()
            .and_then(|id| rows.iter().find(|r| &r.0.id == id));
        let pick = match pick {
            Some(r) if old(r) && !coming(r) => json!({
                "on": true,
                "label": tf(
                    "catalog.update_one",
                    &[("name", &shown(&r.0).to_uppercase()), ("size", &size(r.0.size))],
                ),
            }),
            // a temporary fighter (brought for a fight): KEEP makes it the player's
            Some(r) if temp(r) => json!({
                "on": true,
                "label": tf("catalog.keep_one", &[("name", &shown(&r.0).to_uppercase())]),
            }),
            Some(r) if missing(r) => json!({
                "on": true,
                "label": tf(
                    "catalog.get_one",
                    &[("name", &shown(&r.0).to_uppercase()), ("size", &size(r.0.size))],
                ),
            }),
            _ => json!({ "on": false, "label": "" }),
        };
        let left: Vec<&Row> = rows.iter().filter(|r| missing(r)).collect();
        let bytes: u64 = left.iter().map(|r| r.0.size).sum();
        let stale: Vec<&Row> = rows.iter().filter(|r| old(r) && !coming(r)).collect();
        let stale_bytes: u64 = stale.iter().map(|r| r.0.size).sum();
        let busy = c.busy();
        let line = match c.status() {
            _ if self.apart && c.list_extras().is_empty() => c.extras_notice().to_string(),
            Status::Loading if rows.is_empty() => t("catalog.loading").to_string(),
            Status::Offline if rows.is_empty() && self.query.is_empty() => {
                t("catalog.offline").to_string()
            }
            _ if rows.is_empty() && !self.query.is_empty() => {
                t("catalog.nothing_found").to_string()
            }
            _ if rows.is_empty() => t("catalog.empty").to_string(),
            _ if busy > 0 => tf("catalog.n_downloading", &[("n", &busy)]),
            Status::Offline => t("catalog.offline_list").to_string(),
            _ if !stale.is_empty() => tf("catalog.n_updates", &[("n", &stale.len())]),
            _ => tf(
                "catalog.n_installed_of_t",
                &[
                    ("n", &rows.iter().filter(|r| r.1).count()),
                    ("t", &rows.len()),
                ],
            ),
        };
        let label = if busy > 0 {
            t("catalog.stop").to_string()
        } else if !stale.is_empty() {
            tf(
                "catalog.update_all",
                &[("n", &stale.len()), ("size", &size(stale_bytes))],
            )
        } else if self.sure {
            t("catalog.tap_again").to_string()
        } else {
            tf(
                "catalog.get_all",
                &[("n", &left.len()), ("size", &size(bytes))],
            )
        };
        // (one theme has the shelves, the others the pages of cards)
        let shelved = (self.cols > 0).then(|| self.shelves_json(&rows, &cards));
        let cards = if shelved.is_some() { Vec::new() } else { cards };
        let mut d = json!({
            "tabs": tabs,
            "cards": cards,
            "line": line,
            "paged": cards_paged(rows.len()),
            "all": { "on": busy > 0 || !self.apart && !(left.is_empty() && stale.is_empty()), "label": label },
            "pick": pick,
        });
        if let (Value::Object(d), Some(Value::Object(own))) = (&mut d, shelved) {
            d.extend(own);
        }
        d
    }
}

/// How many of a kind are on offer.
fn offered(c: &crate::catalog::Catalog, kind: Kind) -> usize {
    let hidden = |i: &Item| crate::panel::put_away(i.kind, &i.id) || i.is_3d();
    c.list(kind).iter().filter(|r| !hidden(&r.0)).count()
}

/// Its name, as the project's owner wants it.
fn shown(i: &Item) -> String {
    i.shown()
}

/// More than the twelve cards of one page.
fn cards_paged(n: usize) -> bool {
    n > 12
}

/// `old`: here, in a version the catalogue replaced.
fn card(c: &Catalog, (i, here, job): &Row, temp: bool, old: bool) -> Value {
    let here = *here && !old;
    let face = c
        .face_path(i)
        .map(|f| f.display().to_string())
        .unwrap_or_default();
    let (state, busy, progress) = match job {
        _ if here && temp => (t("catalog.temporary").to_string(), false, 1.0),
        _ if here => (t("catalog.installed").to_string(), false, 1.0),
        Some(Job::Queued) => (t("catalog.queued").to_string(), true, 0.0),
        Some(Job::Running(n)) => {
            let p = *n as f32 / i.size.max(1) as f32;
            let pct = libm::roundf(p * 100.0) as i32;
            (tf("catalog.getting_pct", &[("pct", &pct)]), true, p)
        }
        Some(Job::Failed(_)) => (t("catalog.failed").to_string(), false, 0.0),
        _ if old => (tf("catalog.newer", &[("size", &size(i.size))]), false, 0.0),
        _ => (
            tf("catalog.tap_to_get", &[("size", &size(i.size))]),
            false,
            0.0,
        ),
    };
    let failed = !here && matches!(job, Some(Job::Failed(_)));
    json!({
        "name": shown(i).to_uppercase(),
        "author": i.author.to_uppercase(),
        "initial": i.name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()),
        "face": face,
        "has_face": !face.is_empty(),
        "no_face": face.is_empty(),
        "state": state,
        "busy": busy,
        "progress": progress,
        "here": here,
        "failed": failed,
        "get": !here && !busy && !failed,
        "fresh": !here && !busy && !failed && !old,
        "old": old,
        "temp": here && temp,
        "action": format!("cat:sel:{}", i.id),
    })
}
