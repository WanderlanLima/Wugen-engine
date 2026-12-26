//! The CATALOGUE page (`ui/catalog.toml`): everything the project's releases
//! offer, by kind, with what is installed and a tap to download the rest.

use std::sync::Arc;

use serde_json::{Value, json};

use crate::catalog::{Catalog, Item, Job, Kind, Status, size};
use crate::lang::{t, tf};

const KINDS: [(Kind, &str); 3] = [
    (Kind::Char, "catalog.fighters"),
    (Kind::Stage, "catalog.stages"),
    (Kind::Music, "catalog.songs"),
];

#[derive(Default)]
pub struct Page {
    tab: usize,
    query: String,
    /// DOWNLOAD ALL was tapped once: the next tap starts it.
    sure: bool,
    /// The card tapped last: BAIXAR gets it (a tap on a card never downloads).
    picked: Option<String>,
    seen: u64,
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

impl Page {
    pub fn open() -> Self {
        if let Some(c) = crate::catalog::get() {
            c.look_installed();
            c.retry();
            c.renew(crate::catalog::STALE);
            c.check_updates();
            // the notice of the title leads here: to the tab it is about
            if let Some(tab) = KINDS.iter().position(|k| !c.outdated(k.0).is_empty()) {
                return Self {
                    tab,
                    ..Self::default()
                };
            }
        }
        Self::default()
    }

    /// Something moved since the last draw.
    pub fn moved(&mut self) -> bool {
        let now = crate::catalog::get().map_or(0, |c| c.generation());
        std::mem::replace(&mut self.seen, now) != now
    }

    fn rows(&self, c: &Catalog) -> Vec<Row> {
        let q = self.query.trim().to_lowercase();
        let mut rows = c.list(KINDS[self.tab].0);
        if KINDS[self.tab].0 == Kind::Char {
            // (hidden by the project's owner: not on offer)
            rows.retain(|r| !crate::panel::hidden(&r.0.id));
        }
        rows.retain(|r| {
            let name = shown(&r.0);
            matches(&r.0, &q) || name.to_lowercase().contains(&q)
        });
        // what has a newer version comes first
        let old = c.outdated(KINDS[self.tab].0);
        rows.sort_by_key(|r| !old.contains(&r.0.id));
        rows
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
                self.tab = arg.parse().unwrap_or(0).min(KINDS.len() - 1);
            }
            "query" => self.query = arg.to_string(),
            "sel" => self.picked = Some(arg.to_string()),
            "get" => {
                // BAIXAR: the card picked last (arg empty)
                let id = if arg.is_empty() {
                    self.picked.clone().unwrap_or_default()
                } else {
                    arg.to_string()
                };
                let kind = KINDS[self.tab].0;
                if let Some((i, ..)) = c.list(kind).into_iter().find(|(i, ..)| i.id == id) {
                    c.fetch(&i, true, crate::temp::Origin::Catalog);
                }
            }
            "all" if c.busy() > 0 => c.stop(),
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
        let tabs: Vec<Value> = KINDS
            .iter()
            .enumerate()
            .map(|(i, (kind, label))| {
                json!({
                    "label": format!("{} · {}", crate::lang::t(label), offered(c, *kind)),
                    "on": i == self.tab,
                    "off": i != self.tab,
                    "action": format!("cat:tab:{i}"),
                })
            })
            .collect();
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
        json!({
            "tabs": tabs,
            "cards": cards,
            "line": line,
            "paged": cards_paged(rows.len()),
            "all": { "on": busy > 0 || !left.is_empty() || !stale.is_empty(), "label": label },
            "pick": pick,
        })
    }
}

/// How many of a kind are on offer.
fn offered(c: &crate::catalog::Catalog, kind: Kind) -> usize {
    let hidden = |i: &Item| kind == Kind::Char && crate::panel::hidden(&i.id);
    c.list(kind).iter().filter(|r| !hidden(&r.0)).count()
}

/// Its name, as the project's owner wants it.
fn shown(i: &Item) -> String {
    let own = (i.kind == Kind::Char).then(|| crate::panel::name(&i.id));
    own.flatten().unwrap_or_else(|| i.name.clone())
}

/// More than the twelve cards of one page.
fn cards_paged(n: usize) -> bool {
    n > 12
}

/// `old`: here, in a version the catalogue replaced.
fn card(c: &Catalog, (i, here, job): &Row, temp: bool, old: bool) -> Value {
    let here = *here && !old;
    let face = i
        .face
        .as_ref()
        .filter(|f| c.has_face(&f.file))
        .map(|f| c.dir().join(&f.file).display().to_string())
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
        "action": format!("cat:sel:{}", i.id),
    })
}
