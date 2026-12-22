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
        rows.retain(|r| matches(&r.0, &q));
        rows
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
                    "label": format!("{} · {}", crate::lang::t(label), c.list(*kind).len()),
                    "on": i == self.tab,
                    "off": i != self.tab,
                    "action": format!("cat:tab:{i}"),
                })
            })
            .collect();
        let rows = self.rows(c);
        let temps = c.temp_ids();
        let temp = |r: &Row| r.1 && temps.contains(&r.0.id.to_lowercase());
        let cards: Vec<Value> = rows.iter().map(|r| card(c, r, temp(r))).collect();
        // the card picked, if it is on this page's list and not here yet
        let pick = self
            .picked
            .as_ref()
            .and_then(|id| rows.iter().find(|r| &r.0.id == id));
        let pick = match pick {
            // a temporary fighter (brought for a fight): KEEP makes it the player's
            Some(r) if temp(r) => json!({
                "on": true,
                "label": tf("catalog.keep_one", &[("name", &r.0.name.to_uppercase())]),
            }),
            Some(r) if missing(r) => json!({
                "on": true,
                "label": tf(
                    "catalog.get_one",
                    &[("name", &r.0.name.to_uppercase()), ("size", &size(r.0.size))],
                ),
            }),
            _ => json!({ "on": false, "label": "" }),
        };
        let left: Vec<&Row> = rows.iter().filter(|r| missing(r)).collect();
        let bytes: u64 = left.iter().map(|r| r.0.size).sum();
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
            "all": { "on": busy > 0 || !left.is_empty(), "label": label },
            "pick": pick,
        })
    }
}

/// More than the twelve cards of one page.
fn cards_paged(n: usize) -> bool {
    n > 12
}

fn card(c: &Catalog, (i, here, job): &Row, temp: bool) -> Value {
    let face = i
        .face
        .as_ref()
        .filter(|f| c.has_face(&f.file))
        .map(|f| c.dir().join(&f.file).display().to_string())
        .unwrap_or_default();
    let (state, busy, progress) = match job {
        _ if *here && temp => (t("catalog.temporary").to_string(), false, 1.0),
        _ if *here => (t("catalog.installed").to_string(), false, 1.0),
        Some(Job::Queued) => (t("catalog.queued").to_string(), true, 0.0),
        Some(Job::Running(n)) => {
            let p = *n as f32 / i.size.max(1) as f32;
            let pct = libm::roundf(p * 100.0) as i32;
            (tf("catalog.getting_pct", &[("pct", &pct)]), true, p)
        }
        Some(Job::Failed(_)) => (t("catalog.failed").to_string(), false, 0.0),
        _ => (
            tf("catalog.tap_to_get", &[("size", &size(i.size))]),
            false,
            0.0,
        ),
    };
    let failed = !*here && matches!(job, Some(Job::Failed(_)));
    json!({
        "name": i.name.to_uppercase(),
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
        "get": !*here && !busy && !failed,
        "action": format!("cat:sel:{}", i.id),
    })
}
