//! Host for `rugen-ui` screens: loads `motif/ui/<name>.toml`, paints with the
//! renderer and the motif fonts, decodes WebP/PNG/SFF assets, maps the mouse,
//! and turns actions into shell transitions. The title and options screens
//! live here when the motif ships `ui/title.toml` / `ui/options.toml`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use rugen_render::{Camera, Draw, PaletteId, Renderer, TextureId};
use rugen_sim::Buttons;
use rugen_ui::{Event, Nav, Painter, Rect, ScreenDef, TextKey, Ui};
use serde_json::{Value, json};
use winit::keyboard::{Key, NamedKey};

use crate::config::Config;
use crate::game::{Mode, ResultInfo, Transition};
use crate::lang::{t, tf, tn};
use crate::play::FightSetup;
use crate::roster::{Outcome, Roster};
use crate::sprites::{FontGpu, SpriteSheet};
use crate::system::SystemData;
use crate::versus::Portrait;

/// Which hardcoded behaviour backs the screen's actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiKind {
    Title,
    Options,
    /// Character / stage select for a game mode.
    Select(Mode),
    /// VS screen before a fight (`ui/vs.toml`).
    Versus,
    /// ... with both players' cards (`ui/meeting.toml`).
    Meeting,
    /// Post-match result (`ui/result.toml`).
    Result,
    /// In-match pause menu (`ui/pause.toml`).
    Pause,
    /// Key bindings page for one player (`ui/controls.toml`).
    Controls,
    /// Stage select between the fighter select and the VS screen (`ui/stages.toml`).
    Stages,
    /// CHALLENGE menu: a card per challenge mode (`ui/challenge.toml`).
    Challenge,
    /// SPECIAL modes: a card for each fight that is not a plain one
    /// (`ui/special.toml`).
    Special,
    /// PRACTICE page: TRAINING, WATCH and the DEBUGGER (`ui/practice.toml`).
    Practice,
    /// What the project's releases offer to download (`ui/catalog.toml`).
    Catalog,
    /// The owner's page (`ui/admin.toml`).
    Admin,
    /// TEAM MODE step before the fighter grid of VS MODE / WATCH (`ui/teams.toml`).
    Teams(Mode),
    /// TOURNAMENT: the cup's setup, round reveal, bracket and podium (`ui/cup.toml`).
    Cup,
    /// Which temporary fighters stay (`ui/keep.toml`).
    Keep,
    /// What a player takes to an arena (`ui/build.toml`).
    Build,
    /// The fighter debugger's panel around a running match (`ui/debug.toml`).
    Debug,
}

/// A decoded RGBA image kept in memory and drawn through a `mem:<name>` asset key.
pub type MemImage = (u32, u32, Vec<u8>);

/// Map a winit key to a text-input key.
pub fn text_key(key: &Key) -> Option<TextKey> {
    Some(match key {
        Key::Named(NamedKey::Backspace) => TextKey::Backspace,
        Key::Named(NamedKey::Enter) => TextKey::Enter,
        Key::Named(NamedKey::Escape) => TextKey::Escape,
        Key::Named(NamedKey::Space) => TextKey::Char(' '),
        Key::Character(c) => TextKey::Char(c.chars().next()?),
        _ => return None,
    })
}

/// Per-character record in the profile.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct CharStats {
    pub plays: u32,
    pub wins: u32,
}

/// A server's rating of this player, kept for the title screen rank card.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct RankSnap {
    pub server: String,
    /// The server proved it is the official one (global ranking).
    pub official: bool,
    pub rating: i32,
    pub rank: String,
    pub wins: u32,
    pub losses: u32,
}

/// Local player profile (`profile.json` in the game root).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    pub level: u32,
    pub xp: u32,
    pub wins: u32,
    pub losses: u32,
    pub shards: u32,
    /// Fight rank (0..=30) and the EXP behind it (`show.rs`).
    pub fight_rank: u32,
    pub fight_exp: u32,
    pub avatar: String,
    /// Per-character plays / wins keyed by cache manifest id.
    #[serde(default)]
    pub chars: std::collections::BTreeMap<String, CharStats>,
    /// `rugen-server` anonymous account (empty until first online use).
    #[serde(default)]
    pub online_key: String,
    #[serde(default)]
    pub online_id: u64,
    /// Character brought into online matches (empty = `[net] p1`).
    #[serde(default)]
    pub main_char: String,
    /// Fighter on the player's card (empty: the one above).
    #[serde(default)]
    pub card_char: String,
    /// XP, level and prizes last seen on each arena.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub arena_seen: std::collections::BTreeMap<String, (u32, u32, u32)>,
    /// Accounts on other servers, keyed by server address: (id, key). The
    /// key is all this file holds of an account: passwords are never stored.
    #[serde(default)]
    pub online_accounts: std::collections::BTreeMap<String, (u64, String)>,
    /// Username of the named account each server address is logged in to
    /// (shown offline; absent = an anonymous account or none).
    #[serde(default)]
    pub online_names: std::collections::BTreeMap<String, String>,
    /// Last known online rating per server address.
    #[serde(default)]
    pub online_ranks: std::collections::BTreeMap<String, RankSnap>,
    /// CHALLENGE bests per fighter (cache manifest id); profiles from
    /// before the modes have none.
    #[serde(default)]
    pub challenge: std::collections::BTreeMap<String, crate::challenge::ChallengeBest>,
    /// Replays shared or watched by code, newest first (REPLAYS · RECENT).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_replays: Vec<RecentReplay>,
    /// Online consent per server address: the player agreed that their
    /// fighters go to that server, their opponents and viewers. Absent =
    /// never agreed (nothing is uploaded there).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub online_consent: std::collections::BTreeMap<String, Consent>,
    /// Public key (hex) each community server address proved to hold (it
    /// signed a nonce of ours). The address of a server hosted on a phone
    /// changes at every start; its key does not.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub online_keys: std::collections::BTreeMap<String, String>,
    /// Servers an account was just made on, whose fight rules are still to
    /// be told: once, on going in.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub rules_due: std::collections::BTreeMap<String, bool>,
}

/// Terms of the online consent dialog. Raise it when they change: every
/// player is asked again.
pub const CONSENT_VERSION: u32 = 1;

/// Days a server keeps fighters when it does not say (older servers).
pub const CONSENT_DAYS: u32 = 3;

/// One server's online consent.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Consent {
    /// [`CONSENT_VERSION`] the player agreed to.
    pub version: u32,
    /// Days the dialog said the server keeps fighters.
    pub days: u32,
    /// Unix time of the answer.
    pub at: u64,
}

impl Consent {
    /// Still valid for a server keeping fighters `days` days (0: unknown).
    pub fn covers(&self, days: u32) -> bool {
        self.version >= CONSENT_VERSION && (days == 0 || self.days == days)
    }
}

/// A shared replay the player shared or watched.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RecentReplay {
    pub server: String,
    pub code: String,
    pub title: String,
    /// Unix time it was shared or watched.
    pub at: u64,
}

impl Profile {
    /// Whether the player agreed to send fighters to `server`, which keeps
    /// them `days` days (0: the server does not say).
    pub fn consents(&self, server: &str, days: u32) -> bool {
        self.online_consent
            .get(server)
            .is_some_and(|c| c.covers(days))
    }

    /// Everything kept under the address `from` goes under `to` (the same
    /// server at a new address). What `to` already holds stays.
    pub fn move_server(&mut self, from: &str, to: &str) {
        fn moved<T>(m: &mut std::collections::BTreeMap<String, T>, from: &str, to: &str) {
            let old: Vec<String> = m
                .keys()
                .filter(|k| crate::official::same_server(k, from) && *k != to)
                .cloned()
                .collect();
            for k in old {
                if let Some(v) = m.remove(&k) {
                    m.entry(to.to_string()).or_insert(v);
                }
            }
        }
        moved(&mut self.online_accounts, from, to);
        moved(&mut self.online_names, from, to);
        moved(&mut self.online_ranks, from, to);
        moved(&mut self.online_consent, from, to);
        moved(&mut self.online_keys, from, to);
        moved(&mut self.rules_due, from, to);
        for r in &mut self.recent_replays {
            if crate::official::same_server(&r.server, from) {
                r.server = to.to_string();
            }
        }
    }

    /// Remember a replay code (newest first, ten kept).
    pub fn note_replay(&mut self, r: RecentReplay) {
        self.recent_replays.retain(|x| x.code != r.code);
        self.recent_replays.insert(0, r);
        self.recent_replays.truncate(10);
    }
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            name: "PLAYER".into(),
            level: 1,
            xp: 0,
            wins: 0,
            losses: 0,
            shards: 0,
            fight_rank: 0,
            fight_exp: 0,
            avatar: "ui/avatar.webp".into(),
            chars: Default::default(),
            online_key: String::new(),
            online_id: 0,
            main_char: String::new(),
            card_char: String::new(),
            arena_seen: Default::default(),
            online_accounts: Default::default(),
            online_names: Default::default(),
            online_ranks: Default::default(),
            challenge: Default::default(),
            recent_replays: Vec::new(),
            online_consent: Default::default(),
            online_keys: Default::default(),
            rules_due: Default::default(),
        }
    }
}

impl Profile {
    pub fn save(&self, root: &Path) {
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(root.join("profile.json"), text);
        }
    }

    /// EXP of an offline match: the line for the result screen.
    pub fn earn(&mut self, exp: u32) -> String {
        use crate::show::{RANK_MAX, rank_goal};
        self.fight_exp = self.fight_exp.saturating_add(exp);
        let was = self.fight_rank;
        while self.fight_rank < RANK_MAX && self.fight_exp >= rank_goal(self.fight_rank) {
            self.fight_rank += 1;
        }
        let key = if self.fight_rank > was {
            "result.rank_up"
        } else {
            "result.rank_line"
        };
        let goal = if self.fight_rank < RANK_MAX {
            rank_goal(self.fight_rank).to_string()
        } else {
            "MAX".into()
        };
        tf(
            key,
            &[
                ("rank", &self.fight_rank),
                ("exp", &exp),
                ("total", &self.fight_exp),
                ("goal", &goal),
            ],
        )
    }

    /// Record a finished match for character `id`; levels up every 100 xp.
    pub fn record(&mut self, id: &str, won: bool) {
        if won {
            self.wins += 1;
            self.xp += 20;
            self.shards += 5;
        } else {
            self.losses += 1;
            self.xp += 8;
            self.shards += 1;
        }
        self.level = 1 + self.xp / 100;
        if !id.is_empty() {
            let e = self.chars.entry(id.to_string()).or_default();
            e.plays += 1;
            if won {
                e.wins += 1;
            }
        }
    }

    /// Placeholder until ranked exists: a rating derived from wins.
    pub fn rating_text(&self) -> String {
        if self.wins + self.losses == 0 {
            t("title.unranked").into()
        } else {
            format!("{}", 1000 + self.wins as i64 * 25 - self.losses as i64 * 15)
        }
    }

    /// Title screen rank card: (title, rating, line). The official rating
    /// when known, else the best community one (labelled), else local.
    pub fn rank_card(&self) -> (String, String, String) {
        let official = self.online_ranks.values().find(|r| r.official);
        let community = self
            .online_ranks
            .values()
            .filter(|r| !r.official && r.wins + r.losses > 0)
            .max_by_key(|r| r.rating);
        match (official, community) {
            (Some(r), _) => (
                t("title.ranked_official").into(),
                r.rating.to_string(),
                tf(
                    "title.rank_w_l",
                    &[("rank", &r.rank), ("w", &r.wins), ("l", &r.losses)],
                ),
            ),
            (None, Some(r)) => (
                t("title.ranked_community").into(),
                r.rating.to_string(),
                format!(
                    "{} · {}",
                    r.server.to_uppercase().chars().take(14).collect::<String>(),
                    r.rank
                ),
            ),
            (None, None) => (
                t("title.ranked_local").into(),
                if self.wins + self.losses == 0 {
                    "1500".into()
                } else {
                    self.rating_text()
                },
                tf(
                    "title.rank_w_l",
                    &[
                        (
                            "rank",
                            &t(if self.wins + self.losses == 0 {
                                "title.unranked"
                            } else {
                                "common.local"
                            }),
                        ),
                        ("w", &self.wins),
                        ("l", &self.losses),
                    ],
                ),
            ),
        }
    }

    pub fn load(root: &Path) -> Self {
        let path = root.join("profile.json");
        match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_default(),
            Err(_) => {
                let p = Self::default();
                p.save(root);
                p
            }
        }
    }
}

/// Decoded image cache entry: texture, size and (for SFF sprites) palette.
pub(crate) type Cached = Option<(TextureId, u32, u32, Option<PaletteId>)>;

/// Mouse events in window pixels.
#[derive(Clone, Copy, Debug)]
pub enum MouseEvent {
    Move(f32, f32),
    Left,
    Button(bool),
    Wheel(f32),
    /// A finger on a scroller that follows it: down, moved by, lifted.
    Grab(f32, f32),
    Pull(f32, f32),
    /// Two fingers there: how many times further apart they are.
    Pinch(f32),
    Release,
}

pub struct UiScreen {
    pub kind: UiKind,
    ui: Ui,
    motif: PathBuf,
    textures: HashMap<String, Cached>,
    /// Options / controls screens: the edited config.
    pub config: Config,
    pub dirty: bool,
    profile: Profile,
    news: Value,
    /// Installed UI themes for the INTERFACE cards.
    themes: Vec<crate::themes::Card>,
    /// The player's `themes/` (OPEN THEMES FOLDER).
    themes_dir: PathBuf,
    /// A user theme's screen that failed to load on a live reload: the
    /// last good one stays, this strip says why.
    theme_error: Option<String>,
    /// Debugger panel: the data the shell hands over every tick, and the
    /// `dbg:` actions pressed since the shell last took them.
    debug: Value,
    debug_actions: Vec<String>,
    window: (u32, u32),
    mouse_px: Option<(f32, f32)>,
    pending: Option<Transition>,
    /// Select screens only.
    roster: Option<Roster>,
    /// Stage select only.
    stages: Option<crate::stagesel::StageSel>,
    /// Background preparation last shown: (ready, total) fighters and
    /// stages; `None` once everything is ready.
    prep_seen: Option<(usize, usize)>,
    /// The updater's generation last drawn (title pill, UPDATE tab).
    update_gen: u64,
    /// Versus screen: what the fight still waits for (`waiting` in the
    /// data: on, name, progress, line).
    waiting: Value,
    /// Buttons held this tick (auto-repeat on the stage strip).
    held: [Buttons; 2],
    /// Wheel turned over the stage select since the last tick.
    stage_wheel: f32,
    /// What each player last pressed with: the hints name its keys or the
    /// pad's buttons.
    devices: [crate::input::Device; 2],
    room: String,
    /// VS screen: the fight to start and the ticks left.
    versus: Option<(FightSetup, i32)>,
    meeting: Option<Box<crate::playercard::Meeting>>,
    /// The cards came up before the fight was arranged: the ticks they have
    /// been up and how far the bar is (0 to 1).
    meeting_from: Option<(i32, f32)>,
    /// The stage's name, before there is a fight.
    meeting_stage: String,
    /// Result screen.
    result: Option<ResultInfo>,
    /// In-memory images (`mem:p1`...) for portraits that are not files.
    mem: HashMap<String, MemImage>,
    /// Options / controls pages (see `settings.rs`).
    settings: SettingsPage,
    /// Pause menu: who paused, their move list, what the menu offers.
    pause: Option<PauseInfo>,
    /// Move list page shown by the pause menu.
    moves_page: usize,
    /// TRAINING pause menu: the panel on display (`moves`, `display`, ...).
    panel: &'static str,
    /// Focus key seen last tick (the training panel follows the menu focus).
    pause_focus: Option<String>,
    /// Title: installed fighters the feature panel cycles through (newest first).
    featured: Vec<Featured>,
    /// VERSUS, RESULT: whose picture has a background of its own
    /// ([`crate::cardart::fills`]).
    plates: [bool; 2],
    feature_at: usize,
    /// Title: the owner's banners and clips ([`crate::showcase`]), each with
    /// the first of its fighters; the one whose turn it is (`None`: a
    /// featured fighter's), since when, and how many fighters went by.
    shows: Vec<(crate::events::Event, Option<Featured>)>,
    turn: Option<usize>,
    turned: u64,
    passed: usize,
    /// The clip on show, there or on the owner's page.
    reel: Option<crate::reel::Reel>,
    stream: crate::reel::Stream,
    /// Title: the owner's notices ([`crate::events`]): the one on show, and
    /// whether it is open.
    event_at: usize,
    /// The music player is wanted, and how far it and its list are out.
    player_open: bool,
    player: crate::jukebox::Look,
    event_open: bool,
    /// Title: why something just asked for does not open ([`crate::control`]).
    stop: Option<crate::control::Stop>,
    /// Title: the panel and the hour its facts are of.
    told: (u64, u64, u64),
    /// Title: arena facts, computed once.
    arenas: Value,
    /// Title: stage for the featured fighter's training run.
    try_stage: Option<PathBuf>,
    ticks: u64,
    /// Stage select: the library (default stage for an empty RANDOM).
    lib: Option<rugen_content::Library>,
    /// Controls page opened from the pause menu (Esc goes back to the match).
    from_pause: bool,
    /// SPECIAL: the arena whose ways to fight are on show (`""`: the modes).
    special: &'static str,
    /// CHALLENGE menu: the mode cards (rules and bests), computed once.
    challenge: Value,
    /// TEAM MODE step only.
    teamstep: Option<crate::teamstep::TeamStep>,
    /// TOURNAMENT page (setup, round, bracket, podium).
    cup: Option<crate::cupscreen::CupPage>,
    /// KEEP page (temporary fighters).
    keep: Option<crate::keepscreen::KeepPage>,
    /// BUILD page (the moves for an arena).
    build: Option<crate::buildscreen::BuildPage>,
    /// The CATALOGUE page.
    catalog: Option<crate::catalogscreen::Page>,
    admin: Option<crate::adminscreen::Page>,
}

/// An arena's camera and aim on the pause menu ([`crate::settings`]' ids).
const ARENA_ROWS: [&str; 2] = ["arena_camera", "arena_aim"];

fn arena_rows(c: &Config) -> Vec<Value> {
    let of = [
        (crate::settings::arena_cameras(), c.game.arena_still),
        (crate::settings::arena_aims(), c.game.arena_soft),
    ];
    let row = |(id, (options, on)): (&str, ([&str; 2], bool))| {
        let go = format!("arena:{id}");
        json!({
            "id": id, "label": t(&format!("pause.{id}")), "options": options,
            "sel": usize::from(on), "left": go, "right": go, "press": go,
        })
    };
    ARENA_ROWS.into_iter().zip(of).map(row).collect()
}

/// What the pause menu shows.
pub struct PauseInfo {
    /// Side that paused (0 = 1P).
    pub side: usize,
    pub name: String,
    pub art: Option<MemImage>,
    /// Command file the move list came from.
    pub cmd: String,
    pub moves: Vec<crate::screeninfo::Move>,
    /// The frozen fight under the menu.
    pub scene: Option<MemImage>,
    /// Mode to go back to for CHARACTER SELECT (None: no select screen).
    pub mode: Option<Mode>,
    /// TRAINING: the training lab's settings, edited by the menu.
    pub training: Option<TrainingInfo>,
    /// A Free Arena or an Arena Brawl: its camera and aim are here too.
    pub arena: bool,
    /// A fight against a bot of an online bracket: no second try, and
    /// leaving it is giving it up.
    pub counts: bool,
}

/// The pause menu of a TRAINING match: its tool settings and who fights.
#[derive(Clone, Debug)]
pub struct TrainingInfo {
    pub cfg: crate::training::TrainingCfg,
    /// Display names of P1 and the dummy (P2).
    pub fighters: [String; 2],
    /// Frames recorded in each slot.
    pub slots: [usize; crate::training::SLOTS],
    /// What P1 presses for START (it stops a recording).
    pub start: String,
    /// The fighter debugger is open on this match.
    pub debugger: bool,
}

impl TrainingInfo {
    /// The DUMMY panel's recorder block.
    fn rec_json(&self) -> Value {
        use crate::training::{RECORD_FRAMES, SLOTS};
        let slot = self.cfg.slot.min(SLOTS - 1);
        let n = self.slots[slot];
        let line = if n == 0 {
            t("training.empty_up_to_10_s").to_string()
        } else {
            tf(
                "training.secs_of_10_s_n_frames",
                &[("secs", &format!("{:.1}", n as f32 / 60.0)), ("n", &n)],
            )
        };
        json!({
            "title": tf("training.recording_slot_i_of_n", &[("i", &(slot + 1)), ("n", &SLOTS)]),
            "pct": format!("{:.1}", n as f32 * 100.0 / RECORD_FRAMES as f32),
            "line": line,
            "help": tf(
                "training.record_gives_you_control_press_key",
                &[("key", &self.start.to_uppercase())]
            ),
            "has": n > 0,
        })
    }
}

/// Panels of the training pause menu (beside the menu, instead of the move list).
const TRAINING_PANELS: [&str; 2] = ["dummy", "display"];

/// A fighter for the title's feature panel.
#[derive(Clone)]
struct Featured {
    name: String,
    art: String,
    source: String,
    /// `None`: it is still in the catalogue.
    def: Option<PathBuf>,
    /// The owner's fighter of the week.
    week: bool,
    /// [`crate::panel::id_key`] of its id.
    key: String,
}

/// Pause move list layout (virtual pixels): two columns this tall per page,
/// a group label row and a move row.
const MOVE_COL_H: f32 = 494.0;
const MOVE_GROUP_H: f32 = 30.0;
const MOVE_ROW_H: f32 = 38.0;
/// A move whose name and notation do not fit one line: notation underneath.
const MOVE_TALL_H: f32 = 62.0;
/// A mechanic: one line, and two of explanation under it.
const MOVE_NOTE_H: f32 = 74.0;
const MOVE_COL_W: f32 = 358.0;

/// The move list as pages of two columns of rows: group labels (marked
/// `(CONT.)` at the top of a column that continues a group) and moves. `width(font,
/// text)` measures text (font 1 = small, 2 = caption).
fn move_pages(
    moves: &[crate::screeninfo::Move],
    width: &dyn Fn(i32, &str) -> f32,
) -> Vec<[Vec<Value>; 2]> {
    layout_moves(moves, width)
}

fn layout_moves(
    moves: &[crate::screeninfo::Move],
    width: &dyn Fn(i32, &str) -> f32,
) -> Vec<[Vec<Value>; 2]> {
    use crate::screeninfo::Part;
    let mut cols: Vec<Vec<Value>> = vec![Vec::new()];
    let mut used = 0.0f32;
    let mut group = None;
    for m in moves {
        let new_group = group != Some(m.group);
        // the row as pause.toml draws it: name, cost tag; notation pieces
        // (key caps padded 7 px a side) 4 px apart
        let cost_w = m.cost.as_deref().map_or(0.0, |c| width(1, c) + 10.0 + 8.0);
        let notation_w: f32 = m
            .parts
            .iter()
            .map(|p| match p {
                Part::Text(t) => width(2, t),
                Part::Button(b) => width(2, b) + 14.0,
            })
            .sum::<f32>()
            + 4.0 * m.parts.len().saturating_sub(1) as f32;
        let tall = m.note.is_none() && width(2, &m.name) + cost_w + 16.0 + notation_w > MOVE_COL_W;
        let row_h = match (m.note, tall) {
            (Some(_), _) => MOVE_NOTE_H,
            (None, true) => MOVE_TALL_H,
            (None, false) => MOVE_ROW_H,
        };
        let need = row_h + if new_group { MOVE_GROUP_H } else { 0.0 };
        if used + need > MOVE_COL_H && used > 0.0 {
            cols.push(Vec::new());
            used = 0.0;
        }
        let col = cols.last_mut().expect("one column");
        if new_group || col.is_empty() {
            // a group carried over from the previous column says so
            // instead of repeating its heading as if it started again
            let label = if new_group {
                m.group.label().to_string()
            } else {
                tf("pause.group_cont", &[("group", &m.group.label())])
            };
            col.push(json!({ "group": true, "label": label, "cont": !new_group }));
            used += MOVE_GROUP_H;
        }
        let parts: Vec<Value> = m
            .parts
            .iter()
            .map(|p| match p {
                Part::Text(t) => json!({ "text": t, "cap": false }),
                Part::Button(b) => json!({ "text": b, "cap": true }),
            })
            .collect();
        col.push(json!({
            "group": false,
            "tall": tall,
            "short": !tall && m.note.is_none(),
            "noted": m.note.is_some(),
            "note": m.note.unwrap_or_default(),
            "name": m.name,
            "cost": m.cost.clone().unwrap_or_default(),
            "parts": parts,
        }));
        used += row_h;
        group = Some(m.group);
    }
    let mut pages = Vec::new();
    let mut it = cols.into_iter();
    while let Some(a) = it.next() {
        pages.push([a, it.next().unwrap_or_default()]);
    }
    pages
}
/// Ticks each featured fighter stays on the title.
const FEATURE_TICKS: u64 = 300;
/// Featured fighters between one round of the showcase and the next.
const BETWEEN: usize = 3;

/// Where the owner's page goes when it is left for a while.
fn out(go: crate::adminscreen::Go) -> Transition {
    match go {
        crate::adminscreen::Go::Look => Transition::Title,
        crate::adminscreen::Go::Try(id) => Transition::TryFighter(id),
    }
}

/// What the title's facts were made of: the panel, the hour, the files here.
fn title_facts() -> (u64, u64, u64) {
    let hour = rugen_fair::trust::now() / 3600;
    (
        crate::panel::get().when,
        hour,
        crate::showcase::generation(),
    )
}

/// Whose turn comes after `now`, among `shows` and the featured `fighters`
/// (0: they take none).
fn next_turn(
    now: Option<usize>,
    shows: usize,
    fighters: usize,
    passed: &mut usize,
) -> Option<usize> {
    match now {
        Some(i) if i + 1 < shows => Some(i + 1),
        Some(_) if fighters == 0 => Some(0),
        Some(_) => {
            *passed = 1;
            None
        }
        None if shows > 0 && *passed >= BETWEEN.min(fighters) => Some(0),
        None => {
            *passed += 1;
            None
        }
    }
}

/// Menu confirm / back key names for a device: Enter / Esc, or the pad's
/// South / East buttons by its family's names.
fn menu_hints(device: crate::input::Device) -> (String, String) {
    match device {
        // the menus are tapped, not driven by the on-screen pad
        crate::input::Device::Pad(crate::input::PadKind::Touch) => ("TAP".into(), "<".into()),
        crate::input::Device::Pad(kind) => (
            crate::keylabel::pad_cap(kind, 4).plain(),
            crate::keylabel::pad_cap(kind, 5).plain(),
        ),
        crate::input::Device::Keyboard => ("ENTER".into(), "ESC".into()),
    }
}

/// One-line description of a title menu entry.
fn menu_desc(id: &str) -> &'static str {
    match id {
        "arcade" => t("title.desc_arcade"),
        "challenge" => t("title.desc_challenge"),
        "survival" => t("title.desc_survival"),
        "bossrush" => t("title.desc_bossrush"),
        "timeattack" => t("title.desc_timeattack"),
        "tournament" => t("title.desc_tournament"),
        "versus" => t("title.desc_versus"),
        "arena" => t("title.desc_arena"),
        "special" => t("title.desc_special"),
        "practice" => t("title.desc_practice"),
        "catalog" => t("title.desc_catalog"),
        "training" => t("title.desc_training"),
        "tutorial" => t("title.desc_tutorial"),
        "watch" => t("title.desc_watch"),
        "online" => t("title.desc_online"),
        "profile" => t("title.desc_profile"),
        "netplay" => t("title.desc_netplay"),
        "options" => t("title.desc_options"),
        "exit" => t("title.desc_exit"),
        _ => "",
    }
}

/// Where leaving a fighter select goes: the online screen, PRACTICE for
/// the modes it opens (when the theme has the page), else the title.
fn select_exit(mode: Mode, motif: &Path) -> Transition {
    match mode {
        Mode::Online | Mode::Netplay => Transition::Online,
        // back to the cup's setup
        Mode::Tournament if UiScreen::available(motif, UiKind::Cup) => {
            Transition::Cup(crate::cupscreen::View::Setup)
        }
        // the team modes: back to the TEAM MODE step
        Mode::Versus | Mode::Watch if UiScreen::available(motif, UiKind::Teams(mode)) => {
            Transition::Select(mode)
        }
        Mode::Training | Mode::Watch | Mode::Debugger
            if UiScreen::available(motif, UiKind::Practice) =>
        {
            Transition::Practice
        }
        Mode::FreeWatch if UiScreen::available(motif, UiKind::Special) => {
            Transition::SpecialAt("free")
        }
        Mode::BrawlWatch if UiScreen::available(motif, UiKind::Special) => {
            Transition::SpecialAt("brawl")
        }
        Mode::Arena
        | Mode::Depth
        | Mode::Free
        | Mode::Brawl
        | Mode::FreeArcade
        | Mode::BrawlArcade
            if UiScreen::available(motif, UiKind::Special) =>
        {
            Transition::Special
        }
        _ => Transition::Title,
    }
}

/// Where backing out of the TEAM MODE step goes: PRACTICE for WATCH (in a
/// theme with the page), else the title.
fn team_exit(mode: Mode, motif: &Path) -> Transition {
    if mode == Mode::Watch && UiScreen::available(motif, UiKind::Practice) {
        Transition::Practice
    } else {
        Transition::Title
    }
}

/// State of the options tabs and the controls page.
#[derive(Default)]
struct SettingsPage {
    /// Active options tab.
    tab: usize,
    /// Focus key seen last tick (help line and tab follow it).
    last_focus: Option<String>,
    controls: Option<crate::settings::Controls>,
    ticks: u64,
    /// The edits differ from rugen.toml (the host compares every tick).
    unsaved: bool,
    /// Ticks left of the SAVED toast.
    toast: u32,
    /// Leaving with unsaved changes: the SAVE / DISCARD / CANCEL dialog is
    /// up, holding where to go once it is answered.
    confirm: Option<Transition>,
    /// The mechanic explained in the window over the MECHANICS tab, and the
    /// focus to go back to once it is closed.
    info: Option<(&'static str, Option<String>)>,
    /// Controls opened from the pause menu: leaving goes back to the match.
    from_pause: bool,
    /// What the host has to do with the edits (see [`SaveRequest`]).
    request: Option<SaveRequest>,
}

/// Options / controls: the player asked to write the edits to rugen.toml or
/// to drop them (the live preview goes back to the saved settings).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveRequest {
    Save,
    Discard,
}

/// Theme cards per row on the INTERFACE tab (`themes` grid `columns`).
const THEME_COLUMNS: usize = 4;

/// Ticks the SAVED toast stays up.
const SAVED_TOAST: u32 = 120;

pub(crate) use rugen_ui::viewport;

/// How long both cards stay on the screen at least, ticks. The fight loads
/// meanwhile.
const MEETING: i32 = 180;
/// ... and the least once the fight is there, for cards that were already up.
const MEETING_END: i32 = 45;
/// Longest wait for a fight's files to be read ahead, ticks past the end.
const PATIENCE: i32 = 20 * 60;

impl UiScreen {
    /// True when the motif (or the flat `motif/` it falls back to) provides a TOML for this screen.
    pub fn available(motif: &Path, kind: UiKind) -> bool {
        motif_file(motif, &format!("ui/{}", Self::file(kind))).is_some()
    }

    fn file(kind: UiKind) -> &'static str {
        match kind {
            UiKind::Title => "title.toml",
            UiKind::Options => "options.toml",
            UiKind::Select(_) => "select.toml",
            UiKind::Versus => "vs.toml",
            UiKind::Meeting => "meeting.toml",
            UiKind::Result => "result.toml",
            UiKind::Pause => "pause.toml",
            UiKind::Controls => "controls.toml",
            UiKind::Stages => "stages.toml",
            UiKind::Challenge => "challenge.toml",
            UiKind::Special => "special.toml",
            UiKind::Practice => "practice.toml",
            UiKind::Catalog => "catalog.toml",
            UiKind::Admin => "admin.toml",
            UiKind::Teams(_) => "teams.toml",
            UiKind::Cup => "cup.toml",
            UiKind::Keep => "keep.toml",
            UiKind::Build => "build.toml",
            UiKind::Debug => "debug.toml",
        }
    }

    /// Start the leave animation; the shell waits for [`left`](Self::left).
    pub fn leave(&mut self) {
        self.ui.leave();
    }
    pub fn leaving(&self) -> bool {
        self.ui.leaving()
    }
    pub fn left(&self) -> bool {
        self.ui.left()
    }

    /// VS screen for `setup` with both sides' portraits.
    #[allow(clippy::too_many_arguments)]
    pub fn load_versus(
        motif: &Path,
        root: &Path,
        sys: &SystemData,
        config: &Config,
        lib: &rugen_content::Library,
        setup: FightSetup,
        sides: [Portrait; 2],
    ) -> anyhow::Result<Self> {
        let [mut a, b] = sides;
        let meeting = a.meeting.take();
        let kind = match meeting {
            Some(_) if Self::available(motif, UiKind::Meeting) => UiKind::Meeting,
            _ => UiKind::Versus,
        };
        let mut s = Self::load(kind, motif, root, sys, config, lib)?;
        for (i, p) in [a, b].into_iter().enumerate() {
            if let Some((w, h, rgba, _)) = p.image {
                let img = (w, h, rgba);
                s.plates[i] = crate::cardart::fills(&img);
                s.mem.insert(format!("p{}", i + 1), img);
            }
            s.mem
                .insert(format!("name{}", i + 1), (0, 0, p.name.into_bytes()));
        }
        let time = match kind {
            UiKind::Meeting => MEETING,
            _ => sys.versus.time.max(60),
        };
        s.meeting = meeting;
        for i in 0..2 {
            let m = s.meeting.as_mut().filter(|_| kind == UiKind::Meeting);
            if let Some(p) = m.and_then(|m| m.photos[i].take()) {
                s.mem.insert(format!("face{}", i + 1), p);
            }
        }
        s.versus = Some((setup, time));
        s.refresh_data(sys);
        Ok(s)
    }

    /// The cards' page of a match still being arranged (see
    /// [`set_meeting`](Self::set_meeting), [`begin_fight`](Self::begin_fight)).
    pub fn load_meeting(
        motif: &Path,
        root: &Path,
        sys: &SystemData,
        config: &Config,
        lib: &rugen_content::Library,
    ) -> anyhow::Result<Self> {
        let mut s = Self::load(UiKind::Meeting, motif, root, sys, config, lib)?;
        s.meeting_from = Some((0, 0.0));
        s.refresh_data(sys);
        Ok(s)
    }

    /// The cards' page waits for its match.
    pub fn arranging(&self) -> bool {
        self.kind == UiKind::Meeting && self.versus.is_none() && self.meeting_from.is_some()
    }

    /// The sides whose fighter's picture is here.
    pub fn meeting_has(&self) -> [bool; 2] {
        [1, 2].map(|i| self.mem.contains_key(&format!("p{i}")))
    }

    pub fn has_cards(&self) -> u8 {
        let faces = [1, 2]
            .iter()
            .any(|i| self.mem.contains_key(&format!("face{i}")));
        u8::from(self.meeting.is_some()) + u8::from(faces)
    }

    /// Both cards, as they arrive.
    pub fn set_cards(&mut self, mut m: crate::playercard::Meeting) {
        for (i, photo) in m.photos.iter_mut().enumerate() {
            if let Some(p) = photo.take() {
                self.mem.entry(format!("face{}", i + 1)).or_insert(p);
            }
        }
        self.meeting = Some(Box::new(m));
    }

    /// How the match being arranged goes.
    pub fn set_meeting(&mut self, w: crate::online::Wait, sys: &SystemData) {
        for (i, s) in w.sides.into_iter().enumerate() {
            let Some((name, def)) = s else { continue };
            if let Some(def) = def {
                let (_, image) = crate::game::char_card(&def);
                self.set_picture(i, image);
            }
            self.mem
                .insert(format!("name{}", i + 1), (0, 0, name.into_bytes()));
        }
        self.meeting_stage = w.stage;
        if let Some((ticks, done)) = self.meeting_from.as_mut() {
            *ticks += 1;
            // (the bar never goes back)
            *done = done.max(w.done);
        }
        let on = json!({ "on": true, "line": w.line, "progress": w.done });
        if on != self.waiting || self.ticks % 4 == 0 {
            self.waiting = on;
            self.refresh_data(sys);
        }
    }

    fn set_picture(&mut self, i: usize, image: Option<MemImage>) {
        let key = format!("p{}", i + 1);
        if let Some(img) = image.filter(|_| !self.mem.contains_key(&key)) {
            self.plates[i] = crate::cardart::fills(&img);
            self.mem.insert(key, img);
        }
    }

    /// The match being arranged is `setup`: the same page counts down to it.
    pub fn begin_fight(&mut self, setup: FightSetup, sides: [Portrait; 2], sys: &SystemData) {
        for (i, p) in sides.into_iter().enumerate() {
            self.set_picture(i, p.image.map(|(w, h, rgba, _)| (w, h, rgba)));
            self.mem
                .insert(format!("name{}", i + 1), (0, 0, p.name.into_bytes()));
        }
        let up = self.meeting_from.map_or(0, |m| m.0);
        self.versus = Some((setup, (MEETING - up).max(MEETING_END)));
        self.refresh_data(sys);
    }

    /// The online fight this page counts down to.
    pub fn next_online(&self) -> Option<&FightSetup> {
        let (setup, _) = self.versus.as_ref()?;
        matches!(setup.net, Some(crate::play::NetMode::Relay { .. })).then_some(setup)
    }

    /// Stage select for the fight the fighter select lined up.
    pub fn load_stages(
        motif: &Path,
        root: &Path,
        sys: &SystemData,
        config: &Config,
        lib: &rugen_content::Library,
        plan: crate::stagesel::StagePlan,
    ) -> anyhow::Result<Self> {
        let mut s = Self::load(UiKind::Stages, motif, root, sys, config, lib)?;
        s.stages = Some(crate::stagesel::StageSel::new(plan, lib));
        s.lib = Some(lib.clone());
        s.refresh_data(sys);
        Ok(s)
    }

    /// TEAM MODE step for `mode` (VS MODE or WATCH), starting from the
    /// teams picked last time.
    #[allow(clippy::too_many_arguments)]
    pub fn load_teams(
        motif: &Path,
        root: &Path,
        sys: &SystemData,
        config: &Config,
        lib: &rugen_content::Library,
        mode: Mode,
        last: Option<crate::teamstep::Choice>,
        tag_keys: [String; 2],
    ) -> anyhow::Result<Self> {
        let mut s = Self::load(UiKind::Teams(mode), motif, root, sys, config, lib)?;
        s.teamstep = Some(crate::teamstep::TeamStep::new(mode, last, tag_keys));
        s.refresh_data(sys);
        Ok(s)
    }

    /// The TOURNAMENT page on `page`'s view.
    pub fn load_cup(
        motif: &Path,
        root: &Path,
        sys: &SystemData,
        config: &Config,
        lib: &rugen_content::Library,
        page: crate::cupscreen::CupPage,
    ) -> anyhow::Result<Self> {
        let mut s = Self::load(UiKind::Cup, motif, root, sys, config, lib)?;
        let first = match page.view {
            crate::cupscreen::View::Setup if page.saved.is_some() => Some("resume"),
            crate::cupscreen::View::Setup => Some("opts[0].row"),
            _ => None,
        };
        s.cup = Some(page);
        s.refresh_data(sys);
        if first.is_some() {
            s.ui.set_focus(first);
        }
        Ok(s)
    }

    /// The KEEP page with `page`'s fighters.
    pub fn load_keep(
        motif: &Path,
        root: &Path,
        sys: &SystemData,
        config: &Config,
        lib: &rugen_content::Library,
        page: crate::keepscreen::KeepPage,
    ) -> anyhow::Result<Self> {
        let mut s = Self::load(UiKind::Keep, motif, root, sys, config, lib)?;
        s.keep = Some(page);
        s.refresh_data(sys);
        Ok(s)
    }

    /// The BUILD page before a fight in an arena.
    pub fn load_build(
        motif: &Path,
        root: &Path,
        sys: &SystemData,
        config: &Config,
        lib: &rugen_content::Library,
        page: crate::buildscreen::BuildPage,
    ) -> anyhow::Result<Self> {
        let mut s = Self::load(UiKind::Build, motif, root, sys, config, lib)?;
        s.build = Some(page);
        s.refresh_data(sys);
        s.ui.set_focus(Some("go"));
        Ok(s)
    }

    /// The SPECIAL page with one of its pages open.
    pub fn open_special(&mut self, page: &'static str, sys: &SystemData) {
        self.special = page;
        self.refresh_data(sys);
    }

    /// What `a` does on the BUILD page.
    fn build_action(&mut self, a: &str, sys: &SystemData) -> Option<Transition> {
        let out = self.build.as_mut().and_then(|p| p.action(a));
        if out.is_none() {
            self.refresh_data(sys);
        }
        out
    }

    /// The fighter grid after the TEAM MODE step: its teams and the sides
    /// the computer plays (VS MODE).
    pub fn set_teams(&mut self, teams: [crate::roster::Team; 2], cpu: [bool; 2], sys: &SystemData) {
        if let Some(r) = self.roster.as_mut() {
            r.set_cpu(cpu);
            r.set_teams(teams);
            self.ui.set_dual(r.dual());
        }
        self.refresh_data(sys);
    }

    /// The fighter select opens with this fighter under the cursor.
    pub fn light_fighter(&mut self, id: &str, sys: &SystemData) {
        if let Some(r) = self.roster.as_mut() {
            r.light(id);
        }
        self.refresh_data(sys);
    }

    /// Back on the fighter select from the stage select: both picks locked again.
    pub fn restore_picks(&mut self, picks: &crate::roster::Picks, sys: &SystemData) {
        if let Some(r) = self.roster.as_mut() {
            r.restore(picks);
        }
        self.refresh_data(sys);
    }

    /// The controls page was opened from the pause menu.
    pub fn set_from_pause(&mut self, from_pause: bool, sys: &SystemData) {
        self.from_pause = from_pause;
        self.settings.from_pause = from_pause;
        self.refresh_data(sys);
    }

    /// Online fighter pick: the team the room asks for.
    pub fn set_online_team(&mut self, team: crate::roster::Team, sys: &SystemData) {
        if let Some(r) = self.roster.as_mut() {
            r.set_online_team(team);
            self.refresh_data(sys);
        }
    }

    /// Online fighter pick: who the opponent is (and their fighter once picked).
    pub fn set_online_foe(&mut self, name: String, fighter: Option<String>, sys: &SystemData) {
        let Some(r) = self.roster.as_mut() else {
            return;
        };
        if r.foe() != (&name, &fighter) {
            r.set_foe(name, fighter);
            self.refresh_data(sys);
        }
    }

    /// Buttons held this tick (before [`tick`](Self::tick)).
    pub fn set_held(&mut self, held: [Buttons; 2]) {
        self.held = held;
    }

    /// Debugger panel: new data for this tick.
    pub fn set_debug_data(&mut self, data: Value, sys: &SystemData) {
        if data != self.debug {
            self.debug = data;
            self.refresh_data(sys);
        }
    }

    /// The `dbg:` actions pressed since the last call.
    pub fn take_debug_actions(&mut self) -> Vec<String> {
        std::mem::take(&mut self.debug_actions)
    }

    /// Where the debugger's fight view sits (the `view` node, virtual units).
    pub fn view_rect(&self) -> Option<rugen_ui::Rect> {
        self.ui.rect_of("view")
    }

    /// The mouse in virtual units, when it is over the window.
    pub fn mouse_virtual(&self) -> Option<(f32, f32)> {
        self.mouse_px
            .map(|(x, y)| rugen_ui::window_to_virtual(self.window, x, y))
    }

    /// A user theme's files changed: read this screen's TOML again and drop
    /// the cached images, keeping the focus and the screen's state. A TOML
    /// that does not parse keeps the screen as it was and shows the error.
    pub fn reload_theme(
        &mut self,
        r: Option<&mut Renderer>,
        sys: &SystemData,
        lib: &rugen_content::Library,
    ) {
        let rel = format!("ui/{}", Self::file(self.kind));
        let parsed = motif_file(&self.motif, &rel)
            .ok_or_else(|| format!("{rel}: missing"))
            .and_then(|p| std::fs::read_to_string(&p).map_err(|e| format!("{rel}: {e}")))
            .and_then(|t| {
                ScreenDef::parse_for(&t, crate::deck::screen_profile())
                    .map_err(|e| format!("{rel}: {e}"))
            });
        match parsed {
            Ok(def) => {
                if let Some(r) = r {
                    self.release_gpu(r);
                }
                self.ui.replace_def(def);
                if self.roster.as_ref().is_some_and(Roster::dual) {
                    self.ui.set_dual(true);
                }
                self.themes = crate::themes::cards(lib);
                self.theme_error = None;
                self.refresh_data(sys);
                log::info!("theme: {rel} reloaded");
            }
            Err(e) => {
                log::warn!("theme: {e}");
                self.theme_error = Some(e);
            }
        }
    }

    /// Free the GPU textures this screen uploaded (it is being replaced);
    /// sprite-sheet entries belong to the system sheet and stay.
    pub fn release_gpu(&mut self, r: &mut Renderer) {
        if let Some(st) = self.stages.as_mut() {
            st.release(r, &mut self.textures);
        }
        for (key, c) in self.textures.drain() {
            if let Some((tex, ..)) = c
                && !key.starts_with("sff:")
            {
                r.free_texture(tex);
            }
        }
    }

    /// Free the pictures of films that are over.
    fn drop_films(&mut self, r: &mut Renderer) {
        let mem = &self.mem;
        self.textures.retain(|key, c| {
            let name = key.strip_prefix("mem:");
            let over =
                name.is_some_and(|n| n.starts_with(crate::film::FILM) && !mem.contains_key(n));
            if over && let Some((tex, ..)) = c {
                r.free_texture(*tex);
            }
            !over
        });
    }

    /// Result screen after a match.
    pub fn load_result(
        motif: &Path,
        root: &Path,
        sys: &SystemData,
        config: &Config,
        lib: &rugen_content::Library,
        info: ResultInfo,
    ) -> anyhow::Result<Self> {
        let mut s = Self::load(UiKind::Result, motif, root, sys, config, lib)?;
        for (i, art) in info.arts.iter().enumerate() {
            if let Some(img) = art {
                s.plates[i] = crate::cardart::fills(img);
                s.mem.insert(format!("p{}", i + 1), img.clone());
            }
        }
        s.result = Some(info);
        s.refresh_data(sys);
        Ok(s)
    }

    /// Pause menu over a frozen match.
    pub fn load_pause(
        motif: &Path,
        root: &Path,
        sys: &SystemData,
        config: &Config,
        lib: &rugen_content::Library,
        mut info: PauseInfo,
    ) -> anyhow::Result<Self> {
        let mut s = Self::load(UiKind::Pause, motif, root, sys, config, lib)?;
        if let Some(img) = info.scene.take() {
            s.mem.insert("scene".into(), img);
        }
        if let Some(img) = info.art.take() {
            s.mem.insert("pauser".into(), img);
        }
        s.pause = Some(info);
        s.refresh_data(sys);
        Ok(s)
    }

    /// TRAINING pause menu: the training settings as the menu left them.
    pub fn training_cfg(&self) -> Option<crate::training::TrainingCfg> {
        self.pause
            .as_ref()
            .and_then(|p| p.training.as_ref())
            .map(|t| t.cfg.clone())
    }

    /// Focus inside a training panel (`display[2].row`): the index of that
    /// panel's entry in the menu.
    fn training_menu_at(&self, focus: &str) -> Option<usize> {
        let id = TRAINING_PANELS
            .iter()
            .find(|p| focus.starts_with(&format!("{p}[")))?;
        self.ui.data()["menu"]
            .as_array()?
            .iter()
            .position(|m| m["id"] == *id)
    }

    /// Title facts: featured fighters (newest archive first) and the arenas.
    fn load_title_facts(&mut self, lib: &rugen_content::Library) {
        let mut feats: Vec<(std::time::SystemTime, Featured)> = Vec::new();
        // only what is prepared: the rest is converting in the background
        // (crate::prepare) and joins when ready
        for e in crate::panel::chars(lib) {
            let Some((dir, m)) = crate::prepare::ready_char(lib, &e) else {
                continue;
            };
            let file = m
                .art
                .clone()
                .or_else(|| m.portrait_big.as_ref().map(|p| p.file.clone()));
            let Some(file) = file else { continue };
            let when = std::fs::metadata(&e.source)
                .and_then(|md| md.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            let source = e
                .source
                .strip_prefix(&lib.root)
                .unwrap_or(&e.source)
                .display()
                .to_string();
            feats.push((
                when,
                Featured {
                    name: m.display_name.to_uppercase(),
                    art: dir.join(file).display().to_string(),
                    source,
                    def: Some(m.def_path(&dir)),
                    week: false,
                    key: crate::panel::id_key(&m.id),
                },
            ));
        }
        feats.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
        self.featured = feats.into_iter().map(|(_, f)| f).collect();
        let (panel, now) = (crate::panel::get(), rugen_fair::trust::now());
        self.told = title_facts();
        self.set_shows(&panel, now);
        // an APK too old says so, once each time the game opens
        static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if let Some(stop) = crate::control::outdated()
            && !SAID.swap(true, std::sync::atomic::Ordering::Relaxed)
        {
            self.stop_at(stop);
        }
        // the owner's fighter of the week stays alone on the title
        if let Some(f) = crate::events::week(&panel, now).and_then(|k| self.of_the_week(k)) {
            self.featured = vec![f];
        }
        self.feature_at %= self.featured.len().max(1);
        let stages = lib.stages();
        let first = stages
            .iter()
            .find(|e| e.id.eq_ignore_ascii_case("training"))
            .or_else(|| stages.first())
            .and_then(|e| crate::prepare::ready_stage(lib, e));
        self.try_stage = match crate::prepare::get() {
            Some(_) => first.as_ref().map(|(d, m)| m.def_path(d)),
            None => lib.default_stage(),
        };
        let (count, name) = match first {
            Some((_, m)) => (stages.len(), m.display_name.to_uppercase()),
            None if self.try_stage.is_some() => (1, t("title.training_room").to_string()),
            None => (0, t("title.no_arenas_yet").to_string()),
        };
        self.arenas = json!({
            "count": count,
            "name": name,
            "line": format!("1 / {}", count.max(1)),
        });
        // a system package keeps player files in the user data dir: say where
        let chars = if lib.root == lib.assets {
            "CHARS/".to_string()
        } else {
            let dir = lib.chars_dir();
            let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
            match home.as_deref().and_then(|h| dir.strip_prefix(h).ok()) {
                Some(rel) => format!("~/{}/", rel.display()),
                None => format!("{}/", dir.display()),
            }
        };
        self.arenas["drop"] = Value::from(tf("title.drop_fighters_into", &[("chars", &chars)]));
        let fighters = lib.chars().len();
        self.arenas["counts"] = Value::from(format!(
            "{} · {}",
            tn(fighters, "online.fighter", "online.fighters"),
            tn(count, "common.arena", "title.arenas")
        ));
    }

    /// One of the owner's notices lies over the title.
    /// Something lies over the title that the back button closes.
    pub fn covered(&self) -> bool {
        self.notice_open() || self.player_open
    }

    /// The music player's part of the title alone.
    fn show_player(&mut self) {
        let v = crate::jukebox::json(self.player_open, self.player);
        if self.ui.data()["player"] != v {
            self.ui.data_mut()["player"] = v;
        }
    }

    /// Put away the list, else the player; `false`: neither is out.
    fn close_player(&mut self) -> bool {
        if !std::mem::take(&mut self.player.list) && !std::mem::take(&mut self.player_open) {
            return false;
        }
        crate::jukebox::keep();
        self.show_player();
        true
    }

    /// The list comes out and goes in; the song moves on.
    fn tick_player(&mut self) {
        let ease = |at: &mut f32, want: bool| {
            let off = f32::from(want) - *at;
            if off.abs() < 0.004 {
                *at += off;
            } else {
                *at += off * if off > 0.0 { 0.17 } else { 0.28 };
            }
            off != 0.0
        };
        let p = &mut self.player;
        let moves = ease(&mut p.grown, self.player_open && p.list);
        // (the list goes in before the card does)
        let moves = ease(&mut p.out, self.player_open || p.grown > 0.2) || moves;
        if moves {
            self.show_player();
        } else if self.ticks % if self.player_open { 12 } else { 30 } == 0 {
            if self.ticks % 180 == 0 {
                crate::jukebox::scan();
            }
            self.show_player();
        }
    }

    pub fn notice_open(&self) -> bool {
        self.event_open || self.stop.is_some()
    }

    fn close_notice(&mut self) {
        self.event_open = false;
        self.stop = None;
    }

    /// Say on the title why something does not open.
    pub fn tell(&mut self, stop: crate::control::Stop, sys: &SystemData) {
        self.stop_at(stop);
        self.refresh_data(sys);
    }

    /// A theme without the window has the phone say it.
    fn stop_at(&mut self, stop: crate::control::Stop) {
        if self.ui.has("event_close") {
            self.stop = Some(stop);
            return;
        }
        log::info!("closed: {} ({})", stop.title, stop.tag);
        #[cfg(target_os = "android")]
        crate::android::toast(&format!("{}: {}", stop.title, stop.text));
    }

    fn event_json(&self) -> Value {
        let now = rugen_fair::trust::now();
        let open = self.event_open && self.stop.is_none();
        let v = crate::events::title_json(&crate::panel::get(), now, self.event_at, open);
        match &self.stop {
            Some(s) => crate::control::stop_json(s, v),
            None => v,
        }
    }

    /// Here, or still in the catalogue.
    fn of_the_week(&self, key: &str) -> Option<Featured> {
        if let Some(f) = self.featured.iter().find(|f| f.key == key) {
            return Some(Featured {
                week: true,
                ..f.clone()
            });
        }
        let c = crate::catalog::get()?;
        let all = c.list(crate::catalog::Kind::Char);
        let (item, ..) = all
            .iter()
            .find(|i| crate::panel::id_key(&i.0.id) == key && crate::panel::plays(&i.0.id))?;
        Some(Featured {
            name: crate::events::name(key),
            art: c.face_path(item)?.display().to_string(),
            source: String::new(),
            def: None,
            week: true,
            key: key.to_string(),
        })
    }

    /// The profile for screens, plus `record` (`LV 3 · 1 WIN`).
    fn profile_json(&self) -> Value {
        let mut v = serde_json::to_value(&self.profile).unwrap_or(Value::Null);
        if let Value::Object(m) = &mut v {
            m.insert(
                "record".into(),
                Value::from(tf(
                    "title.lv_n_record",
                    &[
                        ("lv", &self.profile.level),
                        (
                            "wins",
                            &tn(self.profile.wins as usize, "common.win", "common.wins"),
                        ),
                    ],
                )),
            );
        }
        v
    }

    /// Fighter on the title's feature panel.
    fn featured_json(&self) -> Value {
        let plate = |f: &&Featured| crate::cardart::is_plate(Path::new(&f.art));
        let show = self.presented().is_some();
        match self.feature() {
            // (the showcase is what is seen: of its fighter, the button)
            Some(f) if show => json!({
                "name": "", "art": "", "source": f.source,
                "present": true, "named": false, "empty": false, "week": false,
                "away": f.def.is_none(),
                "here": f.def.is_some() && crate::control::training(),
            }),
            Some(f) => json!({
                "name": f.name,
                "art": f.art,
                "plate": plate(&f),
                "cutout": !plate(&f),
                "source": f.source,
                "present": true,
                "named": true,
                "empty": false,
                "week": f.week,
                "away": f.def.is_none(),
                "here": f.def.is_some() && crate::control::training(),
            }),
            None => {
                json!({ "name": "", "art": "", "source": "", "present": false, "named": false, "empty": !show, "week": false, "away": false })
            }
        }
    }

    /// The owner's banner or clip whose turn it is.
    fn presented(&self) -> Option<&crate::events::Event> {
        Some(&self.shows.get(self.turn?)?.0)
    }

    /// The fighter the title's button is about.
    fn feature(&self) -> Option<&Featured> {
        match self.turn.and_then(|i| self.shows.get(i)) {
            Some((_, f)) => f.as_ref(),
            None => self.featured.get(self.feature_at),
        }
    }

    fn show_json(&self) -> Value {
        match (self.presented(), self.turn) {
            (Some(e), Some(at)) => {
                let mut v = crate::showcase::json(e, at, self.shows.len());
                // (a notice stands to the right of its title)
                let tight = !crate::events::on_show(&crate::panel::get(), rugen_fair::trust::now())
                    .is_empty();
                (v["tight"], v["roomy"]) = (tight.into(), (!tight).into());
                v
            }
            _ => json!({ "on": false }),
        }
    }

    /// The showcase as the panel has it now; the one on show keeps its turn.
    fn set_shows(&mut self, panel: &crate::panel::Panel, now: u64) {
        // (another theme has no place for it)
        let all = if self.ui.has("showcase") {
            crate::showcase::on_show(panel, now)
        } else {
            Vec::new()
        };
        let all: Vec<_> = all
            .into_iter()
            .map(|(_, e)| {
                let who = e.fighters.iter().find_map(|k| self.of_the_week(k));
                (e.clone(), who.map(|f| Featured { week: false, ..f }))
            })
            .collect();
        let was = self.presented().map(|e| e.show.media.clone());
        let same = was.and_then(|m| all.iter().position(|x| x.0.show.media == m));
        if same.is_none() {
            self.turned = self.ticks;
        }
        self.turn = same.or((!all.is_empty()).then_some(0));
        self.shows = all;
    }

    /// Whoever had its time gives way: the showcase first, then a few of the
    /// featured fighters, unless one is pinned. `true`: another is on.
    fn take_turns(&mut self) -> bool {
        let gone = self.ticks.saturating_sub(self.turned);
        let done = match self.presented() {
            Some(e) if e.show.clip() => self
                .reel
                .as_ref()
                .is_some_and(|r| (r.over() && gone >= FEATURE_TICKS) || r.broken()),
            Some(e) if cfg!(target_os = "android") && e.show.online().is_some() => {
                self.stream.done(gone)
            }
            _ => gone >= FEATURE_TICKS,
        };
        if !done {
            return false;
        }
        self.turned = self.ticks;
        let pinned = self.shows.iter().any(|x| x.0.show.pinned);
        let next = next_turn(
            self.turn,
            self.shows.len(),
            if pinned { 0 } else { self.featured.len() },
            &mut self.passed,
        );
        if next == self.turn && self.turn.is_some() {
            return false;
        }
        if next.is_none() {
            self.feature_at = (self.feature_at + 1) % self.featured.len().max(1);
        }
        self.turn = next;
        true
    }

    /// The clip on show goes on, and YouTube's player is where it belongs.
    fn tick_reel(&mut self, r: &mut Renderer) {
        let want = match self.kind {
            UiKind::Title => self
                .presented()
                .filter(|e| e.show.clip())
                .and_then(|e| e.show.media.as_ref()?.local()),
            UiKind::Admin => self.admin.as_ref().and_then(|p| p.preview()),
            _ => return,
        };
        if want.as_deref() != self.reel.as_ref().map(|r| r.file.as_path()) {
            crate::reel::free(r, &mut self.textures);
            self.reel = want.map(|f| crate::reel::Reel::open(&f));
        }
        if let Some(reel) = &mut self.reel {
            reel.tick(r, &mut self.textures);
        }
        let settled = self.ticks.saturating_sub(self.turned) > 24;
        let free = settled && !self.covered() && !self.ui.leaving();
        let online = self.presented().and_then(|e| e.show.online());
        let at = online.filter(|_| free).and_then(|id| {
            let at = self.ui.rect_of("showcase")?;
            let (vw, vh) = viewport(self.window);
            let k = [self.window.0 as f32 / vw, self.window.1 as f32 / vh];
            let px = |v: f32, k: f32| libm::roundf(v * k) as i32;
            Some((
                id.to_string(),
                [
                    px(at.x, k[0]),
                    px(at.y, k[1]),
                    px(at.w, k[0]),
                    px(at.h, k[1]),
                ],
            ))
        });
        self.stream.want(at);
    }

    /// The players' last input devices (keyboard or a pad family): hints
    /// follow them, as fight overlays do.
    pub fn set_devices(&mut self, devices: [crate::input::Device; 2], sys: &SystemData) {
        if devices != self.devices {
            self.devices = devices;
            self.refresh_data(sys);
        }
    }

    /// What `player` presses for binding `slot` (keys or pad buttons).
    fn hint_cap(&self, player: usize, slot: usize) -> String {
        crate::keylabel::cap(&self.config.input, player, slot, self.devices[player]).plain()
    }

    /// Key labels of P1's bindings for hint keycaps.
    fn keys_json(&self) -> Value {
        json!({
            "a": self.hint_cap(0, 4),
            "b": self.hint_cap(0, 5),
            "c": self.hint_cap(0, 6),
            "x": self.hint_cap(0, 7),
            "s": self.hint_cap(0, 10),
            "start": self.hint_cap(0, crate::keylabel::START),
        })
    }

    /// Menu confirm / back hints (`hint.ok`, `hint.back`): Enter and Esc on
    /// the keyboard, the pad's A and B (by its family's names) on a pad.
    /// `hint.touch`: the screen is tapped (no function keys to name).
    fn hint_json(&self) -> Value {
        let (ok, back) = menu_hints(self.devices[0]);
        json!({
            "ok": ok,
            "back": back,
            "pad": matches!(self.devices[0], crate::input::Device::Pad(_)),
            "touch": self.devices[0] == crate::input::Device::Pad(crate::input::PadKind::Touch),
        })
    }

    /// Function keys a screen handles itself (TAB search / F1 sort on the roster).
    pub fn hotkey(&mut self, key: &Key, sys: &SystemData) -> bool {
        // options / controls: F2 saves
        if matches!(self.kind, UiKind::Options | UiKind::Controls)
            && *key == Key::Named(NamedKey::F2)
        {
            self.action("save", sys);
            return true;
        }
        // MECHANICS: F1 explains the focused row, and closes the window again
        if self.kind == UiKind::Options && *key == Key::Named(NamedKey::F1) {
            if self.settings.info.is_some() {
                self.close_info(sys);
                return true;
            }
            return self.explain_focused(sys);
        }
        // stage strip: Page Up / Down, Home / End, a letter jumps by name
        if let Some(st) = self.stages.as_mut() {
            return match st.key(key) {
                Some(moved) => {
                    if moved {
                        self.refresh_data(sys);
                    }
                    true
                }
                None => false,
            };
        }
        if self.roster.is_none() {
            return false;
        }
        let action = match key {
            Key::Named(NamedKey::Tab) => "search",
            Key::Named(NamedKey::F1) => "sort",
            _ => return false,
        };
        self.action(action, sys);
        true
    }

    /// The game mode a select screen was opened for.
    pub fn mode(&self) -> Option<Mode> {
        match self.kind {
            UiKind::Select(m) => Some(m),
            _ => None,
        }
    }

    pub fn load(
        kind: UiKind,
        motif: &Path,
        root: &Path,
        sys: &SystemData,
        config: &Config,
        lib: &rugen_content::Library,
    ) -> anyhow::Result<Self> {
        let path = motif_file(motif, &format!("ui/{}", Self::file(kind)))
            .unwrap_or_else(|| motif.join("ui").join(Self::file(kind)));
        let text = std::fs::read_to_string(&path).with_context(|| path.display().to_string())?;
        let def = ScreenDef::parse_for(&text, crate::deck::screen_profile())
            .with_context(|| path.display().to_string())?;
        let news = motif_file(motif, "news.json")
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .unwrap_or_else(|| json!([]));
        let mut s = Self {
            kind,
            ui: Ui::new(def, Value::Null),
            motif: motif.to_path_buf(),
            textures: HashMap::new(),
            config: config.clone(),
            dirty: false,
            profile: Profile::load(root),
            themes: crate::themes::cards(lib),
            themes_dir: lib.themes_dir(),
            theme_error: None,
            debug: Value::Null,
            debug_actions: Vec::new(),
            news,
            window: (1280, 720),
            mouse_px: None,
            pending: None,
            roster: match kind {
                UiKind::Select(mode) => {
                    let mut r = Roster::new(mode, lib, config.game.ai_level);
                    r.set_supports(config.game.support);
                    Some(r)
                }
                _ => None,
            },
            stages: None,
            held: [Buttons::default(); 2],
            stage_wheel: 0.0,
            devices: [crate::input::Device::Keyboard; 2],
            room: if kind == UiKind::Select(Mode::Online) {
                t("online.online").into()
            } else {
                t("common.local").into()
            },
            versus: None,
            meeting: None,
            meeting_from: None,
            meeting_stage: String::new(),
            result: None,
            mem: HashMap::new(),
            settings: SettingsPage {
                controls: (kind == UiKind::Controls).then(|| crate::settings::Controls::new(0)),
                ..Default::default()
            },
            pause: None,
            moves_page: 0,
            panel: "moves",
            pause_focus: None,
            featured: Vec::new(),
            plates: [false; 2],
            feature_at: 0,
            shows: Vec::new(),
            turn: None,
            turned: 0,
            passed: 0,
            reel: None,
            stream: Default::default(),
            event_at: 0,
            player_open: false,
            player: crate::jukebox::Look::default(),
            event_open: false,
            stop: None,
            told: (0, 0, 0),
            arenas: Value::Null,
            try_stage: None,
            prep_seen: None,
            update_gen: crate::update::notice_generation(),
            waiting: Value::Null,
            ticks: 0,
            lib: None,
            from_pause: false,
            special: "",
            challenge: Value::Null,
            teamstep: None,
            cup: None,
            keep: None,
            build: None,
            catalog: (kind == UiKind::Catalog).then(crate::catalogscreen::Page::open),
            admin: (kind == UiKind::Admin).then(|| crate::adminscreen::Page::open(lib)),
        };
        if kind == UiKind::Title
            && let Some(c) = crate::catalog::get()
        {
            c.renew(crate::catalog::STALE);
        }
        if kind == UiKind::Title {
            s.load_title_facts(lib);
            s.lib = Some(lib.clone());
        }
        if kind == UiKind::Challenge {
            let (bosses, flagged) = crate::challenge::bosses(lib);
            s.challenge = crate::challenge::cards(&s.profile.challenge, bosses.len(), flagged);
        }
        if let (Some(r), Some(n)) = (&mut s.roster, s.ui.page_cells("grid")) {
            r.page = n;
        }
        if let (Some(r), true) = (&mut s.roster, s.ui.has_glide("rows")) {
            r.shelve(5);
        }
        if let (Some(p), true) = (&mut s.catalog, s.ui.has_glide("rows")) {
            p.fit(Some(6), Some(5));
        }
        // (somebody may have joined the catalogue since)
        if s.roster.is_some()
            && let Some(c) = crate::catalog::get()
        {
            c.renew(crate::catalog::STALE);
        }
        if let Some(r) = &s.roster
            && r.dual()
        {
            s.ui.set_dual(true);
        }
        if let Some(r) = &s.roster
            && r.is_empty()
        {
            log::warn!("no characters in chars/");
            s.pending = Some(Transition::Title);
        }
        s.refresh_data(sys);
        Ok(s)
    }

    /// Rebuild the data context the TOML binds to.
    pub fn refresh_data(&mut self, sys: &SystemData) {
        let t = crate::framestats::enabled().then(std::time::Instant::now);
        self.refresh_data_inner(sys);
        if let Some(t) = t {
            crate::framestats::add(crate::framestats::Phase::Data, t.elapsed());
        }
    }

    fn refresh_data_inner(&mut self, sys: &SystemData) {
        let data = match self.kind {
            UiKind::Select(_) => match &self.roster {
                Some(r) => {
                    let mut d = r.data(&self.profile, &self.room);
                    d["keys"] = self.keys_json();
                    // the pick hint names the key of whoever picks now: both
                    // players' while two cursors pick at once, none when done
                    let open = r.open_picks();
                    let label = |p: usize| self.hint_cap(p, 4);
                    let pick = match (r.dual(), open) {
                        (_, [false, false]) => String::new(),
                        (true, [true, true]) => format!("{} / {}", label(0), label(1)),
                        (true, [false, true]) => label(1),
                        _ => label(0),
                    };
                    d["pick_key"] = Value::from(pick);
                    let typing = self.ui.text_focused();
                    d["searching"] = json!(typing);
                    d["sort_shut"] = json!(typing || d["apart_aside"] == true);
                    d
                }
                None => Value::Null,
            },
            UiKind::Stages => match &self.stages {
                Some(st) => {
                    let mut d = st.data();
                    d["keys"] = self.keys_json();
                    d
                }
                None => Value::Null,
            },
            UiKind::Versus | UiKind::Meeting => {
                let (setup, left) = match &self.versus {
                    Some(v) => (Some(&v.0), v.1),
                    None => (None, 0),
                };
                let name = |i: usize| {
                    self.mem
                        .get(&format!("name{i}"))
                        .map(|(_, _, b)| String::from_utf8_lossy(b).to_string())
                        .unwrap_or_default()
                };
                // a team: the mode and the partners under the name; VS MODE
                // against the computer: CPU on that side
                let team = |i: usize| {
                    let line = setup
                        .and_then(|s| s.teams.as_ref())
                        .map(|t| t.line(i - 1))
                        .unwrap_or_default();
                    let cpu =
                        setup.is_some_and(|s| s.mode == Some(Mode::Versus) && s.ai[i - 1] > 0);
                    match (cpu, line.is_empty()) {
                        (true, true) => t("common.cpu").to_string(),
                        (true, false) => tf("fight.cpu_line", &[("line", &line)]),
                        (false, _) => line,
                    }
                };
                let side = |i: usize| {
                    let has = self.mem.contains_key(&format!("p{i}"));
                    let plate = self.plates[i - 1];
                    json!({ "name": name(i), "name_up": name(i).to_uppercase(), "art": format!("mem:p{i}"), "has_art": has, "plate": has && plate, "cutout": has && !plate, "team": team(i) })
                };
                let (stage_name, stage_thumb) = setup
                    .and_then(|s| s.stage.as_ref())
                    .map(|p| stage_card(p))
                    .unwrap_or_else(|| (self.meeting_stage.clone(), String::new()));
                let card = |i: usize| {
                    let art = format!("mem:p{}", i + 1);
                    let has = self.mem.contains_key(&art[4..]);
                    let m = self.meeting.as_ref()?;
                    let face = format!("mem:face{}", i + 1);
                    let photo = self.mem.contains_key(&face[4..]).then_some(&*face);
                    let mut d =
                        m.sides[i].data(has.then_some((art.as_str(), self.plates[i])), photo);
                    d["fighter"] = json!(name(i + 1).to_uppercase());
                    Some(d)
                };
                let meeting = self.meeting.as_ref().map(|m| {
                    json!({
                        "label": m.label,
                        "score": m.score.map(|[a, b]| json!({ "a": a.to_string(), "b": b.to_string() })),
                        "first": m.score == Some([0, 0]),
                        "met": m.score.is_some_and(|s| s != [0, 0]),
                        "pct": self.meeting_pct(left),
                    })
                });
                json!({
                    "p1": side(1),
                    "p2": side(2),
                    "card1": card(0),
                    "card2": card(1),
                    "meeting": meeting,
                    "stage": { "name": stage_name, "thumb": stage_thumb, "has_thumb": !stage_thumb.is_empty() },
                    "countdown": (left + 59) / 60,
                    "profile": self.profile_json(),
                })
            }
            UiKind::Result => match &self.result {
                Some(r) => {
                    let w = r.winner;
                    let winner_name = w.map(|i| r.names[i].clone()).unwrap_or_default();
                    let has_art = w.is_some_and(|i| r.arts[i].is_some());
                    let plate = w.is_some_and(|i| self.plates[i]);
                    let headline = match w {
                        Some(_) => t("result.winner"),
                        None => t("result.draw"),
                    };
                    json!({
                        "headline": headline,
                        "winner_up": winner_name.to_uppercase(),
                        "winner_line": tf("fight.name_wins", &[("name", &winner_name.to_uppercase())]),
                        "winner_big": w.is_some() && winner_name.chars().count() <= 12,
                        "winner_small": w.is_some() && winner_name.chars().count() > 12,
                        "winner": winner_name,
                        "winner_art": w.map(|i| format!("mem:p{}", i + 1)).unwrap_or_default(),
                        "has_art": has_art,
                        "plate": plate,
                        "cutout": has_art && !plate,
                        "p1": r.names[0],
                        "p2": r.names[1],
                        "rounds": format!("{} - {}", r.wins[0], r.wins[1]),
                        "rating": r.rating,
                        "has_rating": !r.rating.is_empty(),
                        "quick": r.quick,
                        "arcade": r.arcade,
                        "can_select": !r.quick && !r.arcade && r.setup.mode.is_some(),
                        "can_rematch": !r.arcade,
                        "can_title": !r.quick,
                        "profile": self.profile_json(),
                        "quote": r.quote,
                        "stats": r.stats.iter().map(|(k, v)| json!({ "label": k, "value": v })).collect::<Vec<_>>(),
                        "full": r.full.iter().map(|(k, v)| json!({ "label": k, "won": v[0], "lost": v[1] })).collect::<Vec<_>>(),
                        "has_full": !r.full.is_empty(),
                        "rank": r.rank,
                        "has_rank": !r.rank.is_empty(),
                        "loser": match w {
                            Some(i) => json!({
                                "name": r.names[1 - i],
                                "art": format!("mem:p{}", 2 - i),
                                "has_art": r.arts[1 - i].is_some(),
                            }),
                            None => json!({ "name": "", "art": "", "has_art": false }),
                        },
                        "draw": w.is_none(),
                        "hot": w == Some(0),
                        "cold": w == Some(1),
                        "menu": result_menu(r),
                    })
                }
                None => Value::Null,
            },
            UiKind::Pause => {
                let info = self.pause.as_ref();
                let moves = info.map(|p| p.moves.as_slice()).unwrap_or(&[]);
                let width = |font: i32, t: &str| {
                    // as drawn: the Steam Deck's font where it replaces this one
                    let font = crate::deck::font_slot(font, 1.0, |s| sys.fonts.contains_key(&s));
                    sys.fonts
                        .get(&font)
                        .map_or(t.chars().count() as f32 * 9.0, |f| f.width(t, 1.0))
                };
                let pages = move_pages(moves, &width);
                let count = pages.len().max(1);
                let page = self.moves_page % count;
                let [col1, col2] = pages.into_iter().nth(page).unwrap_or_default();
                let training = info.and_then(|p| p.training.as_ref());
                let mut menu = vec![
                    json!({ "id": "resume", "label": t("pause.resume"), "action": "resume" }),
                    json!({ "id": "moves", "label": t("pause.move_list"), "action": "moves" }),
                    json!({ "id": "restart", "label": t("pause.restart_round"), "action": "restart" }),
                    json!({ "id": "controls", "label": t("pause.button_config"), "action": "controls" }),
                ];
                if training.is_some() {
                    // the training lab: its panels after RESUME, a reset that says what it does
                    for (k, id) in TRAINING_PANELS.iter().enumerate() {
                        let label = t(&format!("pause.{id}"));
                        let go = format!("panel:{id}");
                        menu.insert(
                            1 + k,
                            json!({ "id": id, "label": label, "action": go, "right": go }),
                        );
                    }
                    if let Some(m) = menu.iter_mut().find(|m| m["id"] == "restart") {
                        m["label"] = json!(t("pause.reset_positions"));
                    }
                    // the tutorial's lessons, with this fighter against the dummy
                    menu.insert(
                        1,
                        json!({ "id": "lessons", "label": t("practice.lessons"), "action": "lessons" }),
                    );
                    // the fighter debugger on this match (F12 too)
                    let label = if training.is_some_and(|t| t.debugger) {
                        t("pause.close_debugger")
                    } else {
                        t("practice.debugger")
                    };
                    let at = menu
                        .iter()
                        .position(|m| m["id"] == "controls")
                        .map_or(menu.len(), |i| i + 1);
                    menu.insert(
                        at,
                        json!({ "id": "debugger", "label": label, "action": "debugger" }),
                    );
                }
                // an arena's camera and aim (in Training: on its DISPLAY panel)
                let arena: Vec<Value> = info
                    .filter(|p| p.arena)
                    .map(|_| arena_rows(&self.config))
                    .unwrap_or_default();
                if training.is_none() {
                    let at = menu.iter().position(|m| m["id"] == "controls");
                    let at = at.unwrap_or(menu.len());
                    for (k, r) in arena.iter().enumerate() {
                        let sel = r["sel"].as_u64().unwrap_or(0) as usize;
                        let now = r["options"][sel].as_str().unwrap_or_default();
                        let label = r["label"].as_str().unwrap_or_default();
                        let line = json!({
                            "id": r["id"], "label": format!("{label}: {now}"),
                            "action": r["press"], "right": r["press"],
                        });
                        menu.insert(at + k, line);
                    }
                }
                let mut display = training.map_or(json!([]), |t| t.cfg.display_json());
                if let Some(rows) = display.as_array_mut().filter(|_| training.is_some()) {
                    rows.extend(arena);
                }
                // Survival carries P1's life between fights: a restarted round
                // would hand it back full
                if info.is_some_and(|p| p.mode == Some(Mode::Survival) || p.counts) {
                    menu.retain(|m| m["id"] != "restart");
                }
                if info.is_some_and(|p| p.mode.is_some()) {
                    menu.push(
                        json!({ "id": "select", "label": t("common.character_select"), "action": "select" }),
                    );
                }
                let quit = if info.is_some_and(|p| p.counts) {
                    t("pause.give_up")
                } else {
                    t("pause.quit_to_menu")
                };
                menu.push(json!({ "id": "quit", "label": quit, "action": "quit" }));
                // left / right page the move list, except on an entry with its own panel
                for m in &mut menu {
                    if m.get("right").is_none() {
                        m["right"] = json!("page:1");
                    }
                    m["left"] = json!("page:-1");
                }
                let cmd = info.map(|p| p.cmd.to_uppercase()).unwrap_or_default();
                let name = info.map(|p| p.name.to_uppercase()).unwrap_or_default();
                let title = tf("pause.name_move_list", &[("name", &name)]);
                let empty = if cmd.is_empty() {
                    t("pause.this_fighter_has_no_command_file").to_string()
                } else {
                    tf("pause.no_special_moves_found_in_cmd", &[("cmd", &cmd)])
                };
                let who = match training {
                    Some(tr) => tf(
                        "pause.p1_vs_dummy",
                        &[
                            ("p1", &tr.fighters[0].to_uppercase()),
                            ("dummy", &tr.fighters[1].to_uppercase()),
                        ],
                    ),
                    None => format!("P{} · {name}", info.map_or(1, |p| p.side + 1)),
                };
                let panel = if training.is_some() {
                    self.panel
                } else {
                    "moves"
                };
                json!({
                    "profile": self.profile_json(),
                    "version": env!("CARGO_PKG_VERSION"),
                    "menu": menu,
                    "training": training.is_some(),
                    "show_moves": panel == "moves",
                    "show_display": panel == "display",
                    "show_dummy": panel == "dummy",
                    "display": display,
                    "dummy": training.map_or(json!([]), |t| t.cfg.dummy_json()),
                    "rec": training.map_or(json!({}), TrainingInfo::rec_json),
                    "who": who,
                    "hot": info.is_none_or(|p| p.side == 0),
                    "cold": info.is_some_and(|p| p.side == 1),
                    "name": name,
                    // the header shrinks for long names so it never reaches the page count
                    "title_big": title.chars().count() <= 20,
                    "title": title,
                    "art": "mem:pauser",
                    "has_art": self.mem.contains_key("pauser"),
                    "scene": "mem:scene",
                    "has_scene": self.mem.contains_key("scene"),
                    "col1": col1,
                    "col2": col2,
                    "has_moves": !moves.is_empty(),
                    "no_moves": moves.is_empty(),
                    "empty": empty,
                    "source": if cmd.is_empty() || moves.is_empty() { String::new() } else {
                        tf("pause.read_from_cmd_costs_from_power_check", &[("cmd", &cmd)])
                    },
                    "facing": if count > 1 {
                        tf("pause.facing_right_page_i_of_n", &[("page", &(page + 1)), ("count", &count)])
                    } else {
                        t("pause.facing_right").to_string()
                    },
                    "paged": count > 1 && panel == "moves",
                    "panel_open": panel != "moves",
                    "keys": self.keys_json(),
                })
            }
            UiKind::Title => {
                let mut menu: Vec<Value> = sys
                    .title
                    .items
                    .iter()
                    .filter_map(|(k, label)| {
                        let action = match k.as_str() {
                            "arcade" | "versus" | "training" | "watch" | "options" | "survival"
                            | "bossrush" | "timeattack" | "tournament" => format!("mode:{k}"),
                            "exit" => "quit".to_string(),
                            _ => return None,
                        };
                        Some(json!({ "id": k, "label": label, "action": action }))
                    })
                    .collect();
                let pos = |menu: &[Value], id: &str| {
                    menu.iter()
                        .position(|m| m["id"] == id)
                        .map(|i| i + 1)
                        .unwrap_or(menu.len())
                };
                // PRACTICE: one entry for TRAINING, WATCH and the debugger
                // where TRAINING was (a theme without the page keeps them)
                if UiScreen::available(&self.motif, UiKind::Practice) {
                    let at = menu
                        .iter()
                        .position(|m| m["id"] == "training" || m["id"] == "watch");
                    menu.retain(|m| m["id"] != "training" && m["id"] != "watch");
                    let at = at.unwrap_or_else(|| pos(&menu, "versus"));
                    menu.insert(
                        at,
                        json!({ "id": "practice", "label": t("practice.practice"), "action": "practice" }),
                    );
                } else if !UiScreen::available(&self.motif, UiKind::Pause) {
                    // no pause menu to hold the LESSONS: the tutorial keeps its entry
                    let at = pos(&menu, "training");
                    menu.insert(
                        at,
                        json!({ "id": "tutorial", "label": t("common.tutorial"), "action": "mode:tutorial" }),
                    );
                }
                // CHALLENGE (the runs against the CPU) right after arcade
                if UiScreen::available(&self.motif, UiKind::Challenge) {
                    let at = pos(&menu, "arcade");
                    menu.insert(
                        at,
                        json!({ "id": "challenge", "label": t("challenge.challenge"), "action": "challenge" }),
                    );
                }
                // TOURNAMENT (offline cup) right after CHALLENGE
                {
                    let at = pos(&menu, "challenge");
                    menu.insert(
                        at,
                        json!({ "id": "tournament", "label": t("cup.name"), "action": "mode:tournament" }),
                    );
                }
                // the SPECIAL modes (ARENA, DEPTH VERSUS) right after the
                // two-player mode; a theme without the page keeps ARENA
                let at = pos(&menu, "versus");
                menu.insert(
                    at,
                    if UiScreen::available(&self.motif, UiKind::Special) {
                        json!({ "id": "special", "label": t("special.special"), "action": "special" })
                    } else {
                        json!({ "id": "arena", "label": t("common.arena"), "action": "mode:arena" })
                    },
                );
                if !menu.iter().any(|m| m["id"] == "options") {
                    let at = menu
                        .iter()
                        .position(|m| m["id"] == "exit")
                        .unwrap_or(menu.len());
                    menu.insert(
                        at,
                        json!({ "id": "options", "label": t("options.options"), "action": "mode:options" }),
                    );
                }
                // always listed: the online screen explains what it needs when no server is set
                {
                    let at = menu
                        .iter()
                        .position(|m| m["id"] == "options")
                        .unwrap_or(menu.len());
                    menu.insert(
                        at,
                        json!({ "id": "online", "label": t("online.online"), "action": "online" }),
                    );
                    menu.insert(
                        at + 1,
                        json!({ "id": "profile", "label": t("title.profile"), "action": "profile" }),
                    );
                    if UiScreen::available(&self.motif, UiKind::Catalog) {
                        menu.insert(
                            at + 1,
                            json!({ "id": "catalog", "label": t("catalog.catalog"), "action": "catalog" }),
                        );
                    }
                }
                let can_try = self.feature().is_some();
                for m in &mut menu {
                    let id = m["id"].as_str().unwrap_or("").to_string();
                    m["desc"] = Value::from(menu_desc(&id));
                    m["icon"] = Value::from(if id == "special" { "star" } else { &id });
                    m["style"] = Value::from(if id == "exit" { "exit" } else { "main" });
                    m["exit"] = Value::from(id == "exit");
                    if can_try {
                        m["right"] = Value::from("try");
                    }
                }
                crate::control::dress(&mut menu, &crate::panel::get());
                let version = env!("CARGO_PKG_VERSION");
                let short: Vec<&str> = version.split('.').take(2).collect();
                let p = &self.profile;
                let rank = p.rank_card();
                json!({
                    "featured": self.featured_json(),
                    "arenas": self.arenas,
                    "vol": tf("title.vol_n", &[("n", &short.join("."))]),
                    "ranked": { "title": rank.0, "rating": rank.1, "line": rank.2 },
                    "keys": self.keys_json(),
                    "menu": menu,
                    "news": self.news,
                    "profile": self.profile_json(),
                    "version": env!("CARGO_PKG_VERSION"),
                    "update": crate::update::title_json(),
                    "event": self.event_json(),
                    "show": self.show_json(),
                    "player": crate::jukebox::json(self.player_open, self.player),
                })
            }
            UiKind::Debug => self.debug.clone(),
            UiKind::Teams(_) => {
                let mut d = self
                    .teamstep
                    .as_ref()
                    .map_or(Value::Null, crate::teamstep::TeamStep::data);
                if let Value::Object(m) = &mut d {
                    m.insert("keys".into(), self.keys_json());
                    m.insert("profile".into(), self.profile_json());
                }
                d
            }
            UiKind::Keep => self
                .keep
                .as_ref()
                .map_or(Value::Null, crate::keepscreen::KeepPage::data),
            UiKind::Build => self
                .build
                .as_ref()
                .map_or(Value::Null, crate::buildscreen::BuildPage::data),
            UiKind::Cup => {
                let mut d = self
                    .cup
                    .as_ref()
                    .map_or(Value::Null, crate::cupscreen::CupPage::data);
                if let Value::Object(m) = &mut d {
                    m.insert("keys".into(), self.keys_json());
                    m.insert("profile".into(), self.profile_json());
                }
                d
            }
            UiKind::Admin => {
                let mut d = self
                    .admin
                    .as_ref()
                    .map_or(Value::Null, crate::adminscreen::Page::data);
                if let Value::Object(m) = &mut d {
                    m.insert("keys".into(), self.keys_json());
                }
                d
            }
            UiKind::Catalog => {
                let mut d = self
                    .catalog
                    .as_ref()
                    .map_or(Value::Null, crate::catalogscreen::Page::data);
                if let Value::Object(m) = &mut d {
                    m.insert("keys".into(), self.keys_json());
                    m.insert("searching".into(), json!(self.ui.text_focused()));
                }
                d
            }
            UiKind::Practice => json!({
                "cards": crate::practice::cards(),
                "note": crate::practice::note(),
                "profile": self.profile_json(),
                "keys": self.keys_json(),
                "version": env!("CARGO_PKG_VERSION"),
            }),
            UiKind::Special => json!({
                "cards": crate::special::cards(&self.config.input, self.special),
                "rules": crate::special::rules(&self.config.game, self.special),
                "pick": match self.special {
                    "rules" => t("special.rules"),
                    "watch" => t("practice.watch"),
                    _ => t("special.pick"),
                },
                "profile": self.profile_json(),
                "keys": self.keys_json(),
                "version": env!("CARGO_PKG_VERSION"),
            }),
            UiKind::Challenge => json!({
                "cards": self.challenge,
                "profile": self.profile_json(),
                "keys": self.keys_json(),
                "version": env!("CARGO_PKG_VERSION"),
            }),
            UiKind::Options | UiKind::Controls => {
                let mut d = match &self.settings.controls {
                    Some(ctl) => ctl.data(&self.config, self.settings.ticks),
                    None => crate::settings::options_data(
                        self.settings.tab,
                        &self.config,
                        &self.themes,
                        self.ui.focused(),
                    ),
                };
                if let Value::Object(m) = &mut d {
                    let st = &self.settings;
                    m.insert(
                        "save".into(),
                        json!({
                            "unsaved": st.unsaved,
                            "clean": !st.unsaved,
                            "toast": st.toast > 0,
                            "confirm": st.confirm.is_some(),
                            "status": t(if st.unsaved { "options.unsaved_changes" } else { "options.all_saved" }),
                        }),
                    );
                    m.insert(
                        "mech".into(),
                        crate::settings::mech_data(st.info.as_ref().map(|i| i.0)),
                    );
                    m.insert("profile".into(), self.profile_json());
                    m.insert("version".into(), json!(env!("CARGO_PKG_VERSION")));
                    // where Esc goes: opened from the pause menu it resumes the match
                    let back = if self.from_pause {
                        t("options.back_to_the_match")
                    } else {
                        t("options.back_to_options")
                    };
                    m.insert("back_to".into(), json!(back));
                }
                d
            }
        };
        let mut data = data;
        if let Value::Object(m) = &mut data {
            m.insert("hint".into(), self.hint_json());
            // fighters and stages still converting in the background
            let prep = crate::prepare::get().map(|p| {
                let (cr, ct) = p.counts(false);
                let (sr, st) = p.counts(true);
                (cr + sr, ct + st)
            });
            m.insert(
                "preparing".into(),
                match prep {
                    Some((r, t)) if r < t => json!({
                        "on": true,
                        "line": tf("common.preparing_r_of_t", &[("r", &r), ("t", &t)]),
                        "progress": r as f32 / t.max(1) as f32,
                    }),
                    _ => json!({ "on": false, "line": "", "progress": 1.0 }),
                },
            );
            m.insert("waiting".into(), self.waiting.clone());
        }
        self.ui.set_data(data);
    }

    /// Follow the background preparation (crate::prepare): fighters and
    /// stages fill in as they become ready, rings and the PREPARING n / N
    /// line move, the title's facts count what is ready.
    fn watch_preparation(&mut self, sys: &SystemData) {
        let Some(p) = crate::prepare::get() else {
            return;
        };
        let moved = self.roster.as_ref().is_some_and(Roster::catalog_moved);
        if self.ticks % 6 != 0
            || self.prep_seen.is_none() && p.all_done() && self.ticks > 6 && !moved
        {
            return;
        }
        let (cr, ct) = p.counts(false);
        let (sr, st) = p.counts(true);
        let now = (cr + sr, ct + st);
        let mut changed = self.prep_seen != Some(now);
        if let Some(r) = self.roster.as_mut() {
            changed |= r.refresh_prepared();
        }
        if let (Some(s), Some(lib)) = (self.stages.as_mut(), self.lib.as_ref()) {
            changed |= s.refresh_prepared(lib);
        }
        if self.kind == UiKind::Title
            && self.prep_seen.is_some_and(|(r, _)| r != now.0)
            && let Some(lib) = self.lib.clone()
        {
            self.load_title_facts(&lib);
        }
        self.prep_seen = (now.0 < now.1).then_some(now);
        if changed {
            self.refresh_data(sys);
        }
    }

    /// The bar under the cards, percent, `left` ticks before the fight.
    fn meeting_pct(&self, left: i32) -> i32 {
        let (up, done) = self.meeting_from.unwrap_or_default();
        let from = (done * 100.0) as i32;
        if self.versus.is_none() {
            return from;
        }
        let total = (MEETING - up).max(MEETING_END);
        from + (total - left).clamp(0, total) * (100 - from) / total
    }

    /// The versus screen waits for `waits` (stage?, id, progress): a ring
    /// and PREPARING <NAME> until they are ready (empty: done waiting).
    pub fn set_waiting(&mut self, waits: &[(bool, String, f32)], sys: &SystemData) {
        let v = match waits.first() {
            None => Value::Null,
            Some((stage, id, _)) => {
                let progress = waits.iter().map(|w| w.2).sum::<f32>() / waits.len() as f32;
                let remote = crate::prepare::get().and_then(|p| p.remote(*stage, id));
                let name = remote
                    .as_ref()
                    .map_or_else(|| crate::prepare::name_until_ready(id), |r| r.name.clone())
                    .to_uppercase();
                json!({
                    "on": true,
                    "name": name,
                    "progress": progress,
                    "line": tf(
                        if remote.is_some() { "catalog.getting_name_pct" } else { "common.preparing_name_pct" },
                        &[
                            (
                                "name",
                                &if *stage {
                                    format!("{} {name}", t("stages.stage"))
                                } else {
                                    name.clone()
                                },
                            ),
                            ("pct", &(libm::roundf(progress * 100.0) as i32)),
                        ],
                    ),
                })
            }
        };
        if v != self.waiting {
            self.waiting = v;
            self.refresh_data(sys);
        }
    }

    /// The text input being edited (see [`rugen_ui::Ui::edited`]).
    #[cfg(target_os = "android")]
    pub fn edited(&self) -> Option<rugen_ui::Edited> {
        self.ui.edited()
    }

    pub fn capturing(&self) -> bool {
        self.ui.text_focused()
            || self
                .settings
                .controls
                .as_ref()
                .is_some_and(|c| c.listen.is_some())
    }

    // ------------------------------------------------------------ options / controls

    /// Open the options on tab `tab` with the focus on its tab slab.
    pub fn set_tab(&mut self, tab: usize, sys: &SystemData) {
        self.settings.tab = tab.min(crate::settings::TABS.len() - 1);
        self.ui
            .set_focus(Some(&format!("tabs[{}].tab", self.settings.tab)));
        self.refresh_data(sys);
    }

    /// Active options tab.
    pub fn options_tab(&self) -> usize {
        self.settings.tab
    }

    /// Key of the focused node, to restore it after a reload.
    pub fn focus_key(&self) -> Option<String> {
        self.ui.focused().map(str::to_string)
    }

    /// Focus `key` again (the options re-opened in another theme share keys).
    pub fn restore_focus(&mut self, key: &str) {
        self.ui.set_focus(Some(key));
    }

    /// Show `player`'s bindings on the controls page.
    pub fn set_player(&mut self, player: usize, sys: &SystemData) {
        if let Some(c) = self.settings.controls.as_mut() {
            c.player = player.min(1);
        }
        self.ui.set_focus(Some("binds[0].row"));
        self.refresh_data(sys);
    }

    /// Connected gamepads (name, held buttons) for the controls page device chip / test pad.
    pub fn set_pads(&mut self, pads: Vec<(String, crate::input::PadKind, u16)>, sys: &SystemData) {
        if let Some(c) = self.settings.controls.as_mut()
            && (c.pads != pads)
        {
            c.pads = pads;
            if c.device > c.pads.len() {
                c.device = 0;
            }
            self.refresh_data(sys);
        }
    }

    // ------------------------------------------------------------ save flow

    /// The host compares the edits with rugen.toml: true = unsaved changes.
    pub fn set_unsaved(&mut self, unsaved: bool, sys: &SystemData) {
        if self.settings.unsaved != unsaved {
            self.settings.unsaved = unsaved;
            self.refresh_data(sys);
        }
    }

    /// Controls opened from the pause menu (leaving returns to the match).
    /// SAVE / DISCARD asked this tick, for the host to carry out.
    pub fn take_request(&mut self) -> Option<SaveRequest> {
        self.settings.request.take()
    }

    /// The host wrote rugen.toml: show the SAVED toast.
    pub fn saved(&mut self, sys: &SystemData) {
        self.settings.unsaved = false;
        self.settings.toast = SAVED_TOAST;
        self.refresh_data(sys);
    }

    /// A transition out of the options / controls: with unsaved changes it
    /// opens the SAVE / DISCARD / CANCEL dialog instead (`None`) and goes
    /// once that is answered. Moving between the two pages is not leaving.
    fn guard(&mut self, t: Transition, sys: &SystemData) -> Option<Transition> {
        if !matches!(self.kind, UiKind::Options | UiKind::Controls) || !self.settings.unsaved {
            return Some(t);
        }
        let inside = match t {
            Transition::Controls(_) => true,
            Transition::Options => !(self.kind == UiKind::Controls && self.settings.from_pause),
            _ => false,
        };
        if inside {
            return Some(t);
        }
        self.settings.info = None;
        self.settings.confirm = Some(t);
        if let Some(c) = self.settings.controls.as_mut() {
            c.listen = None;
        }
        self.refresh_data(sys);
        self.ui.set_focus(Some("dlg_save"));
        None
    }

    /// Open the window that explains mechanic `id`.
    fn open_info(&mut self, id: &str, sys: &SystemData) {
        let Some(id) = crate::settings::mechanic(id) else {
            return;
        };
        if self.settings.confirm.is_some() {
            return;
        }
        let back = match self.settings.info.take() {
            Some((_, back)) => back,
            None => self.ui.focused().map(str::to_string),
        };
        self.settings.info = Some((id, back));
        self.refresh_data(sys);
        self.ui.set_focus(Some("mech_close"));
    }

    /// Explain the mechanic of the focused row (false: it is not one).
    fn explain_focused(&mut self, sys: &SystemData) -> bool {
        let id = self
            .ui
            .focused()
            .and_then(|f| crate::settings::mechanic_at(self.settings.tab, f));
        if let Some(id) = id {
            self.open_info(id, sys);
        }
        id.is_some()
    }

    /// Close it: the focus goes back to where it was.
    fn close_info(&mut self, sys: &SystemData) {
        if let Some((_, back)) = self.settings.info.take() {
            self.refresh_data(sys);
            self.ui.set_focus(back.as_deref());
        }
    }

    /// The window is being closed: with unsaved options / controls the
    /// SAVE / DISCARD / CANCEL dialog opens (true) and the game quits once
    /// SAVE or DISCARD is picked; false = nothing to ask, close now.
    pub fn ask_before_quit(&mut self, sys: &SystemData) -> bool {
        self.guard(Transition::Quit, sys).is_none()
    }

    /// `save`, `leave:save|discard|cancel`, `info:<mechanic>`, `mech:close`; None when `a` is not one of them.
    fn save_action(&mut self, a: &str, sys: &SystemData) -> Option<Option<Transition>> {
        if let Some(id) = a.strip_prefix("info:") {
            self.open_info(id, sys);
            return Some(None);
        }
        if a == "mech:close" {
            self.close_info(sys);
            return Some(None);
        }
        let st = &mut self.settings;
        let out = match a {
            "save" => {
                st.request = Some(SaveRequest::Save);
                None
            }
            "leave:save" => {
                st.request = Some(SaveRequest::Save);
                st.confirm.take()
            }
            "leave:discard" => {
                st.request = Some(SaveRequest::Discard);
                st.confirm.take()
            }
            "leave:cancel" => {
                st.confirm = None;
                None
            }
            _ => return None,
        };
        self.refresh_data(sys);
        Some(out)
    }

    /// Escape: `None` when the screen handled it (options content → tab column),
    /// else where to go.
    pub fn escape(&mut self, sys: &SystemData) -> Option<Transition> {
        if self.settings.confirm.is_some() {
            // Esc in the leave dialog: CANCEL
            self.settings.confirm = None;
            self.refresh_data(sys);
            return None;
        }
        if self.settings.info.is_some() {
            self.close_info(sys);
            return None;
        }
        match self.kind {
            UiKind::Options if self.settings.controls.is_none() => {
                let on_tabs = self.ui.focused().is_some_and(|f| f.starts_with("tabs["));
                if on_tabs || !self.ui.data()["tabs"].is_array() {
                    return self.guard(Transition::Title, sys);
                }
                self.set_tab(self.settings.tab, sys);
                None
            }
            UiKind::Controls => self.guard(Transition::Options, sys),
            // the page waits for one of its answers
            UiKind::Keep => None,
            UiKind::Build => self.build_action("back", sys),
            UiKind::Meeting if self.arranging() => Some(Transition::Online),
            // the setup and the podium leave; a cup in progress waits for LEAVE
            UiKind::Cup => {
                let out = self.cup.as_mut().and_then(|p| p.action("back"));
                if out.is_none() {
                    self.refresh_data(sys);
                }
                out
            }
            // back to the fighters, both picks still locked
            UiKind::Stages => self.stages.as_mut().map(|s| s.back()),
            // Esc is player 1's back: un-ready, else leave
            UiKind::Teams(mode) => {
                let back = Buttons {
                    b: true,
                    ..Default::default()
                };
                let out = self
                    .teamstep
                    .as_mut()
                    .map(|t| t.tick([back, Buttons::default()]));
                match out {
                    Some(crate::teamstep::StepOut::Leave) | None => {
                        Some(team_exit(mode, &self.motif))
                    }
                    _ => {
                        self.refresh_data(sys);
                        None
                    }
                }
            }
            UiKind::Select(mode) => {
                // Esc is player 1's: take back their pick (one cursor: the
                // last pick), leave when there is none
                let side = self.roster.as_ref().is_some_and(|r| r.dual()).then_some(0);
                if self.roster.as_mut().is_some_and(|r| r.cancel(side)) {
                    self.refresh_data(sys);
                    return None;
                }
                Some(select_exit(mode, &self.motif))
            }
            _ => Some(Transition::Title),
        }
    }

    /// Title: Esc first closes a notice, then moves the focus onto EXIT; true
    /// when it did (stay).
    pub fn focus_exit(&mut self, sys: Option<&SystemData>) -> bool {
        if self.kind != UiKind::Title {
            return false;
        }
        if self.close_player() {
            return true;
        }
        if let Some(sys) = sys.filter(|_| self.notice_open()) {
            self.close_notice();
            self.refresh_data(sys);
            return true;
        }
        let Some(i) = self.ui.data()["menu"]
            .as_array()
            .and_then(|m| m.iter().position(|m| m["id"] == "exit"))
        else {
            return false;
        };
        let key = format!("menu[{i}].exit");
        if self.ui.focused() == Some(key.as_str()) {
            return false;
        }
        self.ui.set_focus(Some(&key));
        true
    }

    /// A player's B button (pad East): cancel / back, per screen. `side` is the
    /// player on a two-cursor select screen.
    fn back(
        &mut self,
        side: Option<usize>,
        sys: &SystemData,
        sfx: &mut dyn FnMut(Option<(i32, i32)>),
    ) -> Option<Transition> {
        match self.kind {
            UiKind::Title if self.covered() && !self.notice_open() => {
                sfx(sys.title.cancel_snd);
                self.close_player();
                None
            }
            // (what the owner is looking at is the draft: back to it)
            UiKind::Title if crate::panel::looking() => {
                sfx(sys.title.cancel_snd);
                Some(Transition::Admin)
            }
            UiKind::Title if self.notice_open() => {
                sfx(sys.title.cancel_snd);
                self.close_notice();
                self.refresh_data(sys);
                None
            }
            UiKind::Select(mode) => {
                sfx(sys.select.cancel_snd);
                if self.roster.as_mut().is_some_and(|r| r.cancel(side)) {
                    self.refresh_data(sys);
                    return None;
                }
                Some(select_exit(mode, &self.motif))
            }
            UiKind::Pause => {
                // B inside a training panel: back to its menu entry
                let f = self.ui.focused().unwrap_or("").to_string();
                if let Some(at) = self.training_menu_at(&f) {
                    sfx(sys.title.cancel_snd);
                    self.ui.set_focus(Some(&format!("menu[{at}].slab")));
                    return None;
                }
                Some(Transition::Resume)
            }
            UiKind::Options | UiKind::Cup => self.escape(sys),
            // the page waits for an answer
            UiKind::Keep => None,
            UiKind::Build => {
                sfx(sys.title.cancel_snd);
                self.build_action("back", sys)
            }
            UiKind::Admin if self.admin.as_mut().is_some_and(|p| p.back()) => {
                sfx(sys.title.cancel_snd);
                self.ui.set_input("search", "");
                self.refresh_data(sys);
                None
            }
            UiKind::Admin => {
                sfx(sys.title.cancel_snd);
                Some(Transition::Catalog)
            }
            UiKind::Catalog
                if self
                    .catalog
                    .as_mut()
                    .is_some_and(crate::catalogscreen::Page::back) =>
            {
                sfx(sys.title.cancel_snd);
                if self.catalog.as_mut().is_some_and(|p| p.cleared()) {
                    self.ui.set_input("search", "");
                }
                self.refresh_data(sys);
                None
            }
            // from an arena's ways to fight back to the modes
            // (it was opened from PRACTICE)
            UiKind::Special if self.special == "watch" => {
                sfx(sys.title.cancel_snd);
                Some(Transition::Practice)
            }
            UiKind::Special if !self.special.is_empty() => {
                sfx(sys.title.cancel_snd);
                self.special = if self.special == "rules" { "brawl" } else { "" };
                self.refresh_data(sys);
                None
            }
            UiKind::Challenge | UiKind::Special | UiKind::Practice | UiKind::Catalog => {
                sfx(sys.title.cancel_snd);
                Some(Transition::Title)
            }
            // (nobody to fight yet: what can be done is on the ONLINE screen)
            UiKind::Meeting if self.arranging() => {
                sfx(sys.title.cancel_snd);
                Some(Transition::Online)
            }
            // B is a fight button: it must not quit the game, leave a result or the bindings page
            UiKind::Title
            | UiKind::Result
            | UiKind::Controls
            | UiKind::Versus
            | UiKind::Meeting
            | UiKind::Stages
            | UiKind::Teams(_)
            | UiKind::Debug => None,
        }
    }

    /// Raw keys on the controls page (held keys light the test pad; Tab, Backspace,
    /// Delete, F5, Enter are page keys). Returns a transition when Enter pressed a link.
    pub fn controls_key(
        &mut self,
        key: &Key,
        pressed: bool,
        sys: &SystemData,
    ) -> Option<Transition> {
        if self.settings.confirm.is_some() {
            // the leave dialog has the keys: Enter presses its focused button
            if pressed
                && *key == Key::Named(NamedKey::Enter)
                && let Some(a) = self.ui.focused_action()
            {
                return self.action(&a, sys);
            }
            return None;
        }
        let focused = self.ui.focused().map(str::to_string);
        let ctl = self.settings.controls.as_mut()?;
        let before = (self.config.input.p1.clone(), self.config.input.p2.clone());
        let out = ctl.key(&mut self.config, key, pressed, focused.as_deref());
        let changed = before.0.names() != self.config.input.p1.names()
            || before.1.names() != self.config.input.p2.names();
        if changed {
            self.dirty = true;
        }
        let mut t = None;
        if out && let Some(a) = self.ui.focused_action() {
            t = self.action(&a, sys);
        }
        self.refresh_data(sys);
        t
    }

    /// True for the keys `controls_key` keeps from the player mapping.
    pub fn controls_owns(&self, key: &Key) -> bool {
        self.settings.controls.is_some()
            && matches!(
                key,
                Key::Named(
                    NamedKey::Tab
                        | NamedKey::Backspace
                        | NamedKey::Delete
                        | NamedKey::F5
                        | NamedKey::Enter
                )
            )
    }

    /// Raw key while rebinding or editing a text input. Returns true when consumed.
    pub fn raw_key(&mut self, key: &Key, sys: &SystemData) -> bool {
        if self.ui.text_focused() {
            if self.roster.is_some() {
                match key {
                    // arrows (and Tab again) close the roster search and navigate:
                    // the filter stays, the cursor never gets stuck in the box
                    Key::Named(
                        NamedKey::ArrowUp
                        | NamedKey::ArrowDown
                        | NamedKey::ArrowLeft
                        | NamedKey::ArrowRight
                        | NamedKey::Tab,
                    ) => {
                        self.ui.stop_edit();
                        self.refresh_data(sys);
                        return matches!(key, Key::Named(NamedKey::Tab));
                    }
                    // Esc drops the filter as well
                    Key::Named(NamedKey::Escape) => {
                        self.ui.set_input("search", "");
                        self.ui.stop_edit();
                        self.action("query:", sys);
                        self.refresh_data(sys);
                        return true;
                    }
                    _ => {}
                }
            }
            if let Some(k) = text_key(key) {
                self.ui.text_key(k);
            }
            if !self.ui.text_focused() {
                self.refresh_data(sys);
            }
            return true;
        }
        if let Some(ctl) = self.settings.controls.as_mut()
            && ctl.listen.is_some()
        {
            let before = self.config.input.clone();
            ctl.bind(&mut self.config, key);
            if before.p1.names() != self.config.input.p1.names()
                || before.p2.names() != self.config.input.p2.names()
            {
                self.dirty = true;
            }
            self.refresh_data(sys);
            return true;
        }
        false
    }

    /// A scroller that follows the finger is there (window pixels).
    pub fn glides_at(&self, x: f32, y: f32) -> bool {
        let (x, y) = rugen_ui::window_to_virtual(self.window, x, y);
        // (the stages follow a finger wherever it swipes)
        self.stages.is_some() || self.ui.glides_at(x, y)
    }

    pub fn mouse(&mut self, ev: MouseEvent) {
        if let Some(st) = self.stages.as_mut() {
            match ev {
                MouseEvent::Grab(..) => return st.grab(),
                MouseEvent::Pull(x, _) => {
                    let at = |x: f32| rugen_ui::window_to_virtual(self.window, x, 0.0).0;
                    return st.pull(at(x) - at(0.0));
                }
                MouseEvent::Release => return st.let_go(),
                _ => {}
            }
        }
        match ev {
            MouseEvent::Move(x, y) => self.mouse_px = Some((x, y)),
            MouseEvent::Left => {
                self.mouse_px = None;
                self.ui.mouse_move(None);
            }
            MouseEvent::Button(down) => self.ui.mouse_button(down),
            // the stage select's strip steps with the wheel anywhere on it
            MouseEvent::Wheel(lines) if self.stages.is_some() => self.stage_wheel += lines,
            MouseEvent::Wheel(lines) => self.ui.mouse_wheel(lines),
            MouseEvent::Grab(x, y) => {
                let (x, y) = rugen_ui::window_to_virtual(self.window, x, y);
                self.ui.grab(x, y);
            }
            MouseEvent::Pinch(_) => {}
            MouseEvent::Pull(x, y) => {
                let from = rugen_ui::window_to_virtual(self.window, 0.0, 0.0);
                let to = rugen_ui::window_to_virtual(self.window, x, y);
                self.ui.pull(to.0 - from.0, to.1 - from.1);
            }
            MouseEvent::Release => self.ui.release(),
        }
    }

    fn adjust(&mut self, id: &str, dir: i32, wrap: bool) {
        if crate::settings::adjust(&mut self.config, id, dir, wrap) {
            self.dirty = true;
        }
    }

    /// What a button leads to, unless the project's owner closed it: then the
    /// title says why (a page of modes only stays where it is).
    fn action(&mut self, a: &str, sys: &SystemData) -> Option<Transition> {
        let to = self.act(a, sys)?;
        if !matches!(
            self.kind,
            UiKind::Title | UiKind::Challenge | UiKind::Special | UiKind::Practice
        ) {
            return Some(to);
        }
        match crate::control::stops(&to) {
            Some(stop) => {
                if self.kind == UiKind::Title {
                    self.tell(stop, sys);
                }
                None
            }
            None => Some(to),
        }
    }

    fn act(&mut self, a: &str, sys: &SystemData) -> Option<Transition> {
        // the debugger's buttons belong to the match under the panel
        if let Some(rest) = a.strip_prefix("dbg:") {
            self.debug_actions.push(rest.to_string());
            return None;
        }
        if let (Some(p), Some(rest)) = (self.admin.as_mut(), a.strip_prefix("adm:")) {
            p.action(rest);
            let fill = p.fill.take();
            let home = std::mem::take(&mut p.home);
            if std::mem::take(&mut p.clear) {
                self.ui.set_input("search", "");
            }
            let go = p.go.take();
            self.refresh_data(sys);
            if go.is_some() {
                return go.map(out);
            }
            if home {
                self.ui.set_focus(Some("tabs[0].tab"));
            }
            if let Some((id, text)) = fill {
                self.ui.set_input(id, &text);
                self.ui.edit(id);
            }
            return None;
        }
        if let (Some(p), Some(rest)) = (self.catalog.as_mut(), a.strip_prefix("cat:")) {
            if rest.strip_prefix("query:").is_some_and(crate::admin::opens) {
                return Some(Transition::Admin);
            }
            if rest == "search" {
                self.ui.edit("search");
            } else {
                p.action(rest);
            }
            if p.cleared() {
                self.ui.set_input("search", "");
            }
            self.refresh_data(sys);
            return None;
        }
        if self.build.is_some()
            && let Some(rest) = a.strip_prefix("build:")
        {
            return self.build_action(rest, sys);
        }
        // KEEP page: the ticks and the three answers
        if let (Some(p), Some(rest)) = (self.keep.as_mut(), a.strip_prefix("keep:")) {
            let out = p.action(rest);
            if out.is_none() {
                self.refresh_data(sys);
            }
            return out;
        }
        // TOURNAMENT page: its buttons, and BACK
        if let Some(p) = self.cup.as_mut()
            && let Some(rest) = a.strip_prefix("cup:").or((a == "back").then_some("back"))
        {
            let out = p.action(rest);
            if out.is_none() {
                self.refresh_data(sys);
            }
            return out;
        }
        // TEAM MODE step: a card or a size square
        if let Some(step) = self.teamstep.as_mut() {
            if step.action(a) {
                self.refresh_data(sys);
            }
            return None;
        }
        // a click on a stage strip tile
        if let (Some(st), Some(lib), Some(i)) = (
            self.stages.as_mut(),
            self.lib.as_ref(),
            a.strip_prefix("tile:")
                .and_then(|i| i.parse::<usize>().ok()),
        ) {
            let t = st.click(i, lib);
            self.refresh_data(sys);
            return t;
        }
        if let Some(r) = self.roster.as_mut() {
            if a.starts_with("universe:") || matches!(a, "sift:all" | "sift:starred" | "sift:here")
            {
                self.ui.set_input("search", "");
            }
            if a == "search" {
                self.ui.edit("search");
                self.refresh_data(sys);
                return None;
            }
            return match r.action(a) {
                Outcome::None => None,
                Outcome::Refresh => {
                    self.refresh_data(sys);
                    None
                }
                Outcome::Go(t) => Some(*t),
            };
        }
        if let Some((setup, _)) = &self.versus {
            return match a {
                "fight" | "skip" => Some(Transition::Fight(setup.clone())),
                "back" | "title" => Some(Transition::Title),
                _ => None,
            };
        }
        if let Some(r) = &self.result {
            return match a {
                // the same connection, once both want it
                "rematch" if crate::invite::is_match(&r.setup) => {
                    crate::invite::with(|r| r.tunnel.seat(true));
                    Some(Transition::Online)
                }
                "rematch" => Some(Transition::Fight(r.setup.clone())),
                "select" => Some(r.setup.pick_again().unwrap_or(Transition::Title)),
                "continue" => Some(Transition::Continue),
                "title" | "back" => Some(Transition::Title),
                "quit" => Some(Transition::Quit),
                _ => None,
            };
        }
        if matches!(self.kind, UiKind::Options | UiKind::Controls)
            && let Some(t) = self.save_action(a, sys)
        {
            return t;
        }
        if let Some(ctl) = self.settings.controls.as_mut() {
            let before = self.config.input.clone();
            if ctl.action(&mut self.config, a) {
                if before.p1.names() != self.config.input.p1.names()
                    || before.p2.names() != self.config.input.p2.names()
                {
                    self.dirty = true;
                }
                self.refresh_data(sys);
                return None;
            }
            return match a {
                "back" => self.guard(Transition::Options, sys),
                _ => None,
            };
        }
        if self.kind == UiKind::Pause {
            // (`arena:<row>`, or a value of it: `pick:<row>:<value>`)
            let row = |a: &str| ARENA_ROWS.into_iter().find(|r| *r == a);
            let hit = if let Some(id) = a.strip_prefix("arena:").and_then(row) {
                crate::settings::adjust(&mut self.config, id, 1, true)
            } else if let Some((id, value)) =
                a.strip_prefix("pick:").and_then(|a| a.split_once(':'))
                && let Some(id) = row(id)
            {
                let of = arena_rows(&self.config);
                let own = of.iter().find(|r| r["id"] == id);
                let at = own.and_then(|r| r["options"].as_array()?.iter().position(|o| o == value));
                at.is_some_and(|i| {
                    crate::settings::pick(&mut self.config, id, &i.to_string());
                    true
                })
            } else {
                false
            };
            if hit {
                self.refresh_data(sys);
                return None;
            }
            if let Some(t) = self.pause.as_mut().and_then(|p| p.training.as_mut()) {
                if t.cfg.action(a) {
                    self.refresh_data(sys);
                    return None;
                }
                let cmd = match a {
                    "rec:record" => Some(crate::training::Command::Record),
                    "rec:play" => Some(crate::training::Command::Play),
                    "rec:loop" => Some(crate::training::Command::Loop),
                    _ => None,
                };
                if let Some(c) = cmd {
                    let empty = t.slots[t.cfg.slot.min(crate::training::SLOTS - 1)] == 0;
                    // nothing to play yet: stay in the menu
                    if empty && c != crate::training::Command::Record {
                        return None;
                    }
                    return Some(Transition::Training(c));
                }
                if let Some(id) = a.strip_prefix("panel:")
                    && let Some(&id) = TRAINING_PANELS.iter().find(|p| **p == id)
                {
                    // into the panel, at its first row
                    self.panel = id;
                    self.refresh_data(sys);
                    self.ui.set_focus(Some(&format!("{id}[0].row")));
                    return None;
                }
            }
            return match a {
                "resume" | "back" => Some(Transition::Resume),
                "lessons" if self.pause.as_ref().is_some_and(|p| p.training.is_some()) => {
                    Some(Transition::Lessons)
                }
                "debugger" if self.pause.as_ref().is_some_and(|p| p.training.is_some()) => {
                    Some(Transition::Debugger)
                }
                "options" => Some(Transition::Options),
                "restart" => Some(Transition::Restart),
                "moves" | "page:1" | "page:-1" => {
                    let width = |font: i32, t: &str| {
                        // as drawn: the Steam Deck's font where it replaces this one
                        let font =
                            crate::deck::font_slot(font, 1.0, |s| sys.fonts.contains_key(&s));
                        sys.fonts
                            .get(&font)
                            .map_or(t.chars().count() as f32 * 9.0, |f| f.width(t, 1.0))
                    };
                    let count = self
                        .pause
                        .as_ref()
                        .map_or(1, |p| move_pages(&p.moves, &width).len().max(1));
                    let step = if a == "page:-1" { count - 1 } else { 1 };
                    self.moves_page = (self.moves_page % count + step) % count;
                    self.refresh_data(sys);
                    None
                }
                // a touch device has no keys to bind: its pad instead
                "controls" if crate::touch::enabled() => Some(Transition::TouchEdit),
                "controls" => Some(Transition::Controls(
                    self.pause.as_ref().map_or(0, |p| p.side),
                )),
                "select" => self
                    .pause
                    .as_ref()
                    .and_then(|p| p.mode)
                    .map(Transition::Select),
                "title" | "quit" => Some(Transition::Title),
                _ => None,
            };
        }
        if self.kind == UiKind::Title
            && let Some(what) = a.strip_prefix("player:")
        {
            match what {
                "open" => {
                    self.player_open = true;
                    crate::jukebox::scan();
                    self.show_player();
                    let first = self.ui.data()["player"]["some"] == true;
                    let first = if first { "player_play" } else { "player_get" };
                    self.ui.set_focus(Some(first));
                }
                "close" => {
                    self.player.list = false;
                    self.close_player();
                }
                "list" => {
                    self.player.list = !self.player.list;
                    if self.player.list {
                        // (it opens where the music is)
                        self.show_player();
                        let k = crate::jukebox::at();
                        self.ui.set_focus(Some(&format!("songs[{k}].song")));
                    }
                }
                "get" => {
                    crate::catalogscreen::songs_first();
                    return Some(Transition::Catalog);
                }
                _ => crate::jukebox::act(what),
            }
            self.show_player();
            return None;
        }
        if self.kind == UiKind::Title
            && let Some(what) = a.strip_prefix("event:")
        {
            match what {
                "open" => self.event_open = true,
                "next" => self.event_at += 1,
                "prev" => {
                    let now = rugen_fair::trust::now();
                    let n = crate::events::on_show(&crate::panel::get(), now).len();
                    self.event_at += n.max(1) - 1;
                }
                "update" => {
                    self.close_notice();
                    self.refresh_data(sys);
                    return if cfg!(target_os = "android") {
                        crate::update::action("now")
                    } else {
                        Some(Transition::OptionsTab(crate::settings::UPDATE_TAB))
                    };
                }
                _ => self.close_notice(),
            }
            self.refresh_data(sys);
            return None;
        }
        if self.kind == UiKind::Title && a == "try" {
            return self.try_featured();
        }
        if self.kind == UiKind::Title && a == "watch" {
            if let Some(e) = self.presented() {
                crate::update::browser(&crate::showcase::page(&e.show.youtube));
            }
            return None;
        }
        let mut parts = a.splitn(3, ':');
        let head = parts.next().unwrap_or("");
        let arg = parts.next().unwrap_or("");
        let arg2 = parts.next().unwrap_or("");
        match head {
            "arena" if self.kind == UiKind::Special => {
                self.special = match arg {
                    "brawl" => "brawl",
                    "rules" => "rules",
                    _ => "free",
                };
                self.refresh_data(sys);
                None
            }
            "rule" if self.kind == UiKind::Special => {
                if let Some(on) = self.config.game.brawl_rule(arg) {
                    *on = !*on;
                    self.dirty = true;
                }
                self.refresh_data(sys);
                None
            }
            "quit" => Some(Transition::Quit),
            "netplay" => Some(Transition::Netplay),
            "online" => Some(Transition::Online),
            "profile" => Some(Transition::Profile),
            "challenge" => Some(Transition::Challenge),
            "special" => Some(Transition::Special),
            "practice" => Some(Transition::Practice),
            // (a theme without the page has the plain one only)
            "watch" if UiScreen::available(&self.motif, UiKind::Special) => {
                Some(Transition::SpecialAt("watch"))
            }
            "watch" => Some(Transition::Select(Mode::Watch)),
            "catalog" => Some(Transition::Catalog),
            "look" => Some(Transition::Admin),
            "back" | "title" if matches!(self.kind, UiKind::Options) => {
                self.guard(Transition::Title, sys)
            }
            "back" | "title" => Some(Transition::Title),
            "mode" => Some(match arg {
                "arcade" => Transition::Select(Mode::Arcade),
                "versus" => Transition::Select(Mode::Versus),
                "training" => Transition::Select(Mode::Training),
                "debugger" => Transition::Select(Mode::Debugger),
                "arena" => Transition::Select(Mode::Arena),
                "depth" => Transition::Select(Mode::Depth),
                "free" => Transition::Select(Mode::Free),
                "brawl" => Transition::Select(Mode::Brawl),
                "free_arcade" => Transition::Select(Mode::FreeArcade),
                "brawl_arcade" => Transition::Select(Mode::BrawlArcade),
                "free_watch" => Transition::Select(Mode::FreeWatch),
                "brawl_watch" => Transition::Select(Mode::BrawlWatch),
                "tutorial" => Transition::Select(Mode::Tutorial),
                "watch" => Transition::Select(Mode::Watch),
                "survival" => Transition::Select(Mode::Survival),
                "bossrush" => Transition::Select(Mode::BossRush),
                "timeattack" => Transition::Select(Mode::TimeAttack),
                // the cup's setup first, when the theme has the page
                "tournament" if UiScreen::available(&self.motif, UiKind::Cup) => {
                    Transition::Cup(crate::cupscreen::View::Setup)
                }
                "tournament" => Transition::Select(Mode::Tournament),
                "options" => Transition::Options,
                _ => return None,
            }),
            // two against two in a 3D arena
            "duo" => Some(crate::special::duo(if arg == "brawl" {
                Mode::Brawl
            } else {
                Mode::Free
            })),
            "adjust" => {
                self.adjust(arg, arg2.parse().unwrap_or(1), false);
                self.refresh_data(sys);
                None
            }
            "cycle" => {
                self.adjust(arg, 1, true);
                self.refresh_data(sys);
                None
            }
            // a click (or drag) on a row's pips / choice / slider
            "pick" => {
                if crate::settings::pick(&mut self.config, arg, arg2) {
                    self.dirty = true;
                }
                self.refresh_data(sys);
                None
            }
            "open" => match arg {
                "keys1" | "controls" | "controls1" => Some(Transition::Controls(0)),
                "touch_edit" => Some(Transition::TouchEdit),
                "keys2" | "controls2" => Some(Transition::Controls(1)),
                // REGISTER RUGEN:// LINKS: the row's text says DONE / FAILED
                "links" => {
                    let _ = crate::link::register();
                    self.refresh_data(sys);
                    None
                }
                _ => match arg.strip_prefix("update_") {
                    Some(what) => {
                        let t = crate::update::action(what);
                        self.refresh_data(sys);
                        t
                    }
                    None => None,
                },
            },
            // the title pill: straight to OPTIONS › UPDATE
            "update" if arg == "open" => Some(Transition::OptionsTab(crate::settings::UPDATE_TAB)),
            "tab" => {
                let i = arg.parse::<usize>().unwrap_or(0);
                // (on a touch device the tab has rows of its own)
                if i == crate::settings::CONTROLS_TAB && !crate::touch::enabled() {
                    return Some(Transition::Controls(0));
                }
                self.settings.tab = i.min(crate::settings::TABS.len() - 1);
                self.refresh_data(sys);
                // into the tab: first row, or the first theme card
                let first = if self.ui.data()["show_rows"] == json!(true) {
                    "rows[0].row"
                } else {
                    "themes[0].card"
                };
                self.ui.set_focus(Some(first));
                None
            }
            "themes" => {
                if arg == "open" {
                    crate::themes::open_folder(&self.themes_dir);
                }
                None
            }
            "theme" => {
                if !arg.is_empty() && !self.config.video.theme.eq_ignore_ascii_case(arg) {
                    self.config.video.theme = arg.to_string();
                    self.dirty = true;
                }
                self.refresh_data(sys);
                None
            }
            _ => {
                log::warn!("ui: unknown action {a:?}");
                None
            }
        }
    }

    /// Title: jump into training with the featured fighter.
    fn try_featured(&self) -> Option<Transition> {
        let f = self.feature()?;
        // not on this device yet
        let Some(def) = &f.def else {
            return Some(Transition::Catalog);
        };
        let stage = self.try_stage.clone();
        let id = rugen_content::manifest_for(def)
            .map(|(_, m)| m.id)
            .unwrap_or_default();
        Some(Transition::Fight(FightSetup {
            sim: Default::default(),
            life: None,
            p1: def.clone(),
            p2: def.clone(),
            stage,
            ai: [0, 0],
            net: None,
            tutorial: false,
            ids: [id.clone(), id],
            mode: Some(Mode::Training),
            fighter_size: None,
            arena_ai: None,
            round_time: None,
            teams: None,
            run: None,
            seed: None,
        }))
    }

    /// One tick: navigation from both players, mouse, actions → transition.
    pub fn tick(
        &mut self,
        pressed: [Buttons; 2],
        sys: &mut SystemData,
        r: &mut Renderer,
        sfx: &mut dyn FnMut(Option<(i32, i32)>),
    ) -> Option<Transition> {
        if let Some(t) = self.pending.take() {
            return Some(t);
        }
        self.ticks += 1;
        self.watch_preparation(sys);
        if self.ticks % 6 == 0
            && let Some(p) = self.catalog.as_mut()
            && p.moved()
        {
            self.refresh_data(sys);
        }
        if self.ticks % 6 == 0
            && let Some(p) = self.admin.as_mut()
            && p.moved()
        {
            let go = p.go.take();
            self.refresh_data(sys);
            if go.is_some() {
                return go.map(out);
            }
        }
        if self.ticks % crate::film::EVERY == 0
            && let Some(p) = self.admin.as_mut()
        {
            let seen = p.paint_poll();
            if !seen.pics.is_empty() {
                let film = |k: &str| k.starts_with(crate::film::FILM);
                self.mem.retain(|k, _| !film(k));
                self.mem.extend(seen.pics);
            }
            if seen.moved {
                self.refresh_data(sys);
            } else if let Some(crop) = seen.crop {
                // (all that changes many times a second)
                self.ui.data_mut()["film"]["crop"] = json!(crop);
            }
        }
        if self.ticks % u64::from(crate::buildscreen::EVERY) == 0
            && let Some(p) = self.build.as_mut()
        {
            if p.tick() {
                self.refresh_data(sys);
            } else {
                // (all that changes many times a second)
                self.ui.data_mut()["fx"] = p.effects();
            }
        }
        // a day may begin with the game open: marks and launches follow
        if self.ticks % 600 == 0 {
            crate::panel::turn();
        }
        if let Some(p) = self.admin.as_mut()
            && p.fit(self.ui.glide_fits("shelf"), self.ui.glide_fits("rail"))
        {
            self.refresh_data(sys);
        }
        if let Some(p) = self.catalog.as_mut()
            && self.ui.has_glide("rows")
            && p.fit(self.ui.glide_fits("shelf"), self.ui.glide_fits("rail"))
        {
            self.refresh_data(sys);
        }
        // the updater moved (check done, download progress): pill and rows follow
        if matches!(self.kind, UiKind::Title | UiKind::Options) && self.ticks % 6 == 0 {
            let g = crate::update::notice_generation();
            if g != self.update_gen {
                self.update_gen = g;
                self.refresh_data(sys);
            }
        }
        if self.kind == UiKind::Title && self.ui.has("player") {
            self.tick_player();
        }
        if self.kind == UiKind::Title && self.ticks % FEATURE_TICKS == 0 && !self.covered() {
            self.event_at += 1;
            self.refresh_data(sys);
        }
        if self.kind == UiKind::Title && !self.covered() && self.take_turns() {
            self.refresh_data(sys);
        }
        self.tick_reel(r);
        // the owner published, or a day began: what the title tells changes
        if self.kind == UiKind::Title
            && self.ticks % 30 == 0
            && title_facts() != self.told
            && let Some(lib) = self.lib.clone()
        {
            self.load_title_facts(&lib);
            self.refresh_data(sys);
        }
        self.window = r.size();
        let (vw, vh) = viewport(self.window);
        self.ui.set_size(vw, vh);
        if let Some((px, py)) = self.mouse_px {
            self.ui
                .mouse_move(Some(rugen_ui::window_to_virtual(self.window, px, py)));
        }
        // A (and the other attack buttons, Start) accept; B backs out
        let of = |b: &Buttons| Nav {
            up: b.u,
            down: b.d,
            left: b.l,
            right: b.r,
            accept: b.a || b.c || b.x || b.y || b.z || b.s,
            back: b.b,
        };
        let dual = self.roster.as_ref().is_some_and(|r| r.dual());
        // the TEAM MODE step: the players drive it, the UI engine draws it
        let mut team_out = None;
        if let Some(step) = self.teamstep.as_mut()
            && !self.ui.leaving()
        {
            match step.tick(pressed) {
                crate::teamstep::StepOut::Nothing => {}
                crate::teamstep::StepOut::Changed(confirm) => {
                    sfx(if confirm {
                        sys.title.done_snd
                    } else {
                        sys.title.move_snd
                    });
                    self.refresh_data(sys);
                }
                crate::teamstep::StepOut::Done(t, cpu) => {
                    team_out = Some(Transition::SelectTeams(step.mode, t, cpu));
                }
                crate::teamstep::StepOut::Leave => {
                    sfx(sys.title.cancel_snd);
                    team_out = Some(team_exit(step.mode, &self.motif));
                }
            }
        }
        let listening = self
            .settings
            .controls
            .as_ref()
            .is_some_and(|c| c.listen.is_some());
        let (mut nav, mut nav2) = if listening {
            (Nav::default(), Nav::default())
        } else if dual {
            (of(&pressed[0]), of(&pressed[1]))
        } else {
            let merged = Buttons::from_bits(pressed[0].bits() | pressed[1].bits());
            (of(&merged), Nav::default())
        };
        if matches!(self.kind, UiKind::Options | UiKind::Controls) && self.settings.toast > 0 {
            self.settings.toast -= 1;
            if self.settings.toast == 0 {
                self.refresh_data(sys);
            }
        }
        if self.kind == UiKind::Controls {
            // fight buttons only light the test pad here; Enter / clicks press, Esc leaves
            nav.accept = false;
            nav.back = false;
            self.settings.ticks += 1;
            if self.settings.ticks % 10 == 0 {
                self.refresh_data(sys);
            }
        }
        // a pad's START on a MECHANICS row explains it (left / right are its value)
        if self.kind == UiKind::Options
            && pressed[0].s
            && matches!(self.devices[0], crate::input::Device::Pad(_))
            && self.settings.info.is_none()
            && self.explain_focused(sys)
        {
            nav = Nav::default();
            sfx(sys.title.done_snd);
        }
        if self.kind == UiKind::Options && (nav.up || nav.right) {
            let f = self.ui.focused().unwrap_or("").to_string();
            // the theme cards sit in rows of four
            let top_card = f
                .strip_prefix("themes[")
                .and_then(|r| r.split(']').next())
                .and_then(|i| i.parse::<usize>().ok())
                .is_some_and(|i| i < THEME_COLUMNS);
            if nav.up && (f == "rows[0].row" || top_card) {
                // up from the top of a tab goes back to the tab column
                self.ui
                    .set_focus(Some(&format!("tabs[{}].tab", self.settings.tab)));
                nav.up = false;
                sfx(sys.title.move_snd);
            } else if nav.right
                && f.starts_with("tabs[")
                && (self.settings.tab != crate::settings::CONTROLS_TAB || crate::touch::enabled())
            {
                // right from a tab enters it at the top
                let first = if self.ui.data()["show_rows"] == json!(true) {
                    "rows[0].row"
                } else {
                    "themes[0].card"
                };
                self.ui.set_focus(Some(first));
                nav.right = false;
                sfx(sys.title.move_snd);
            }
        }
        // VS screen: count down, any button skips
        let mut vs_done = None;
        let mut vs_refresh = false;
        if let Some((setup, left)) = self.versus.as_mut() {
            *left -= 1;
            if *left <= 0 || nav.accept || nav2.accept || nav.back || nav2.back {
                vs_done = Some(setup.clone());
            }
            // (the cards' page has a bar that fills)
            let every = if self.meeting.is_some() { 4 } else { 60 };
            vs_refresh = *left % every == 0;
        }
        if let Some(s) = vs_done {
            // a pick still being prepared in the background: stay on the
            // versus screen with a ring until it is ready
            let waits = crate::prepare::waiting_for(&s);
            // an online fight: until the other player is reached and the
            // files are read (the rest is quick)
            let left = self.versus.as_ref().map_or(0, |v| v.1);
            let net = self.next_online().is_some();
            let reading = net && left > -PATIENCE && crate::prepare::preloading();
            if waits.is_empty() && !reading && !crate::play::linking(&s) {
                return Some(Transition::Fight(s));
            }
            if waits.is_empty() {
                let line = t("watch.connecting_to_the_match");
                let on = json!({ "on": true, "line": line, "progress": 0.9 });
                if on != self.waiting {
                    self.waiting = on;
                    self.refresh_data(sys);
                }
            } else {
                self.set_waiting(&waits, sys);
            }
        }
        if vs_refresh {
            self.refresh_data(sys);
        }
        // stage select: the players drive the strip; the UI engine only draws it
        let mut stage_out = None;
        if self.stages.is_some() {
            let strip_w = self.ui.rect_of("strip").map(|r| r.w);
            if let (Some(st), Some(lib)) = (self.stages.as_mut(), self.lib.as_ref()) {
                if let Some(w) = strip_w {
                    st.set_strip_width(w);
                }
                st.upkeep(r, &mut self.textures);
                if !self.ui.leaving() {
                    let snd = &sys.select;
                    // one cursor: either player's keys drive it (the
                    // keyboard's arrows / Enter belong to P2 by default)
                    let any = |b: &[Buttons; 2]| Buttons::from_bits(b[0].bits() | b[1].bits());
                    stage_out = st.tick(any(&pressed), any(&self.held), lib, &mut |e| {
                        sfx(match e {
                            crate::stagesel::Sfx::Move => snd.stage_move_snd,
                            crate::stagesel::Sfx::Done => snd.stage_done_snd,
                            crate::stagesel::Sfx::Cancel => snd.cancel_snd,
                        })
                    });
                    if st.wheel(std::mem::take(&mut self.stage_wheel)) {
                        sfx(snd.stage_move_snd);
                    }
                }
            }
            nav = Nav::default();
            nav2 = Nav::default();
            self.refresh_data(sys);
        }
        if self.teamstep.is_some() {
            nav = Nav::default();
            nav2 = Nav::default();
        }
        // choosing a colour: that player's buttons turn and take it
        if !self.ui.leaving()
            && !self.ui.text_focused()
            && let Some(r) = self.roster.as_mut()
        {
            let mut changed = false;
            for (k, nav) in [&mut nav, &mut nav2].into_iter().enumerate() {
                let Some(side) = r.colouring(dual.then_some(k)).filter(|_| dual || k == 0) else {
                    continue;
                };
                let by = i32::from(nav.right) - i32::from(nav.left);
                if nav.back {
                    r.cancel(Some(side));
                    sfx(sys.select.cancel_snd);
                } else if nav.accept {
                    r.take_colour(side);
                    sfx(sys.title.done_snd);
                } else if by != 0 {
                    r.turn_colour(side, by);
                    sfx(sys.title.move_snd);
                }
                changed |= nav.back || nav.accept || by != 0;
                *nav = Nav::default();
            }
            if changed {
                self.refresh_data(sys);
            }
        }
        let accepts = [nav.accept, nav2.accept];
        // (on shelves a tap on the marked fighter takes it)
        let marked = self
            .roster
            .as_ref()
            .filter(|r| r.tap_takes())
            .and_then(|_| self.ui.focused().map(str::to_string));
        let events = {
            let mut host = Host {
                r,
                fonts: &mut sys.fonts,
                sheet: &mut sys.sheet,
                textures: &mut self.textures,
                motif: &self.motif,
                mem: Some(&self.mem),
                rot: None,
                stages: None,
            };
            crate::framestats::time(crate::framestats::Phase::Layout, || {
                self.ui.tick2(nav, nav2, &mut host)
            })
        };
        // any input on the screen restarts TRAINING's sparring partner wait
        let partner_active = pressed.iter().any(|b| b.bits() != 0)
            || events.iter().any(|e| {
                matches!(
                    e,
                    Event::Moved
                        | Event::Moved2
                        | Event::Action(_)
                        | Event::Action2(_)
                        | Event::Back
                )
            });
        let mut out = None;
        // the stage select: its keys never reach the UI focus, so a focus
        // move there is the mouse resting on a strip tile
        let hovered_tile =
            self.stages.is_some() && events.iter().any(|e| matches!(e, Event::Moved));
        for e in events {
            // (the buttons beside the shelves leave the mark where it was)
            if let (Event::Action(a), Some(m)) = (&e, &marked)
                && matches!(a.as_str(), "sort" | "search" | "random" | "favourite")
            {
                self.ui.set_focus(Some(m));
            }
            // a tap on a fighter only shows it, the button takes it
            let e = match e {
                Event::Action(a)
                    if !accepts[0]
                        && a.starts_with("look:")
                        && marked.is_some()
                        && marked.as_deref() == self.ui.focused() =>
                {
                    Event::Action("confirm".into())
                }
                Event::Action(a) if accepts[0] && a.starts_with("look:") => {
                    Event::Action(a.replacen("look:", "pick:", 1))
                }
                Event::Action2(a) if accepts[1] && a.starts_with("look:") => {
                    Event::Action2(a.replacen("look:", "pick:", 1))
                }
                e => e,
            };
            match e {
                Event::Moved if self.stages.is_some() => {}
                Event::Moved | Event::Moved2 => sfx(sys.title.move_snd),
                Event::Back => {
                    let side = dual.then_some(0);
                    if let Some(t) = self.back(side, sys, sfx) {
                        out = Some(t);
                    }
                }
                Event::Action(a) if a.starts_with("page:") => {
                    // "page:<grid id>:<+1 or -1>" from the ◀ ▶ buttons of a paged grid
                    let mut parts = a["page:".len()..].rsplitn(2, ':');
                    if let (Some(dir), Some(id)) = (parts.next(), parts.next())
                        && let Ok(dir) = dir.parse::<i32>()
                    {
                        self.ui.page_grid(id, dir);
                    }
                }
                Event::Action(a) => {
                    if !a.starts_with("query:") {
                        sfx(sys.title.done_snd);
                    }
                    if let Some(t) = self.action(&a, sys) {
                        out = Some(t);
                    }
                }
                Event::Action2(a) => {
                    // the second cursor only picks (and unpicks) on the roster
                    if let Some(rest) = a.strip_prefix("pick:") {
                        sfx(sys.title.done_snd);
                        if let Some(t) = self.action(&format!("pick2:{rest}"), sys) {
                            out = Some(t);
                        }
                    } else if a == "random" || a == "nosupport" {
                        sfx(sys.title.done_snd);
                        if let Some(t) = self.action(&format!("{a}2"), sys) {
                            out = Some(t);
                        }
                    } else if a == "confirm" || a.starts_with("universe:") {
                        // FIGHT!! answers either player
                        sfx(sys.title.done_snd);
                        if let Some(t) = self.action(&a, sys) {
                            out = Some(t);
                        }
                    }
                }
                Event::Input(id, text) => {
                    if id == "search" {
                        self.action(&format!("query:{text}"), sys);
                    }
                }
            }
        }
        if stage_out.is_some() {
            return stage_out;
        }
        if team_out.is_some() {
            return team_out;
        }
        if hovered_tile
            && let Some(i) = self
                .ui
                .focused_action()
                .and_then(|a| a.strip_prefix("tile:")?.parse::<usize>().ok())
            && let Some(st) = self.stages.as_mut()
            && st.hover(i)
        {
            sfx(sys.select.stage_move_snd);
            self.refresh_data(sys);
        }
        if out.is_none()
            && !self.ui.leaving()
            && let Some(r) = self.roster.as_mut()
        {
            match r.partner_idle_tick(partner_active) {
                Outcome::Go(t) => out = Some(*t),
                Outcome::Refresh => self.refresh_data(sys),
                Outcome::None => {}
            }
        }
        // everyone picked: after a beat, on to the stage select / VS screen
        if out.is_none()
            && !self.ui.leaving()
            && let Some(r) = self.roster.as_mut()
        {
            match r.tick() {
                Outcome::Go(t) => out = Some(*t),
                Outcome::Refresh => self.refresh_data(sys),
                Outcome::None => {}
            }
        }
        if dual
            && nav2.back
            && out.is_none()
            && let Some(t) = self.back(Some(1), sys, sfx)
        {
            out = Some(t);
        }
        // training pause menu: the focused entry's panel is the one on display
        if self.kind == UiKind::Pause && self.pause.as_ref().is_some_and(|p| p.training.is_some()) {
            let f = self.ui.focused().map(str::to_string);
            if f != self.pause_focus {
                let entry = f
                    .as_deref()
                    .and_then(|f| f.strip_prefix("menu["))
                    .and_then(|r| r.split(']').next())
                    .and_then(|i| i.parse::<usize>().ok())
                    .and_then(|i| self.ui.data()["menu"].get(i))
                    .and_then(|m| m["id"].as_str())
                    .map(str::to_string);
                if let Some(id) = entry {
                    let panel = TRAINING_PANELS
                        .iter()
                        .find(|p| **p == id)
                        .copied()
                        .unwrap_or("moves");
                    if panel != self.panel {
                        self.panel = panel;
                        self.refresh_data(sys);
                    }
                }
                self.pause_focus = f;
            }
        }
        // options: the focused tab is the tab on display; the help line follows the focus
        if self.kind == UiKind::Options {
            let f = self.ui.focused().map(str::to_string);
            if f != self.settings.last_focus {
                if let Some(i) = f
                    .as_deref()
                    .and_then(|f| f.strip_prefix("tabs["))
                    .and_then(|r| r.split(']').next())
                    .and_then(|i| i.parse::<usize>().ok())
                {
                    self.settings.tab = i.min(crate::settings::TABS.len() - 1);
                }
                self.settings.last_focus = f;
                self.refresh_data(sys);
            }
        }
        // the shelves are as wide as the screen lets them
        if let Some(r) = self.roster.as_mut().filter(|r| r.shelved())
            && let Some(n) = self.ui.glide_fits("rail")
            && r.shelve(n)
        {
            self.refresh_data(sys);
        }
        if !self.ui.text_focused()
            && let Some(k) = self.roster.as_mut().and_then(|r| r.take_refocus())
        {
            self.ui.set_focus(Some(&k));
            self.refresh_data(sys);
        }
        // roster: the focused cell is the character on display
        if let Some(r) = self.roster.as_mut()
            && let Some(i) = self.ui.focused().and_then(|f| r.slot_at(f))
            && r.hover_order(i)
        {
            self.refresh_data(sys);
        }
        if let Some(r) = self.roster.as_mut()
            && let Some(i) = self.ui.focused2().and_then(|f| r.slot_at(f))
            && r.hover2_order(i)
        {
            self.refresh_data(sys);
        }
        out
    }

    pub fn render(&mut self, r: &mut Renderer, sys: &mut SystemData) -> (Camera, [f64; 4]) {
        self.window = r.size();
        let (vw, vh) = viewport(self.window);
        self.ui.set_size(vw, vh);
        if self.build.is_some() {
            self.drop_films(r);
        }
        {
            let mut host = Host {
                r,
                fonts: &mut sys.fonts,
                sheet: &mut sys.sheet,
                textures: &mut self.textures,
                motif: &self.motif,
                mem: Some(&self.mem),
                rot: None,
                stages: self.stages.as_mut(),
            };
            self.ui.draw(&mut host);
            if let Some(e) = &self.theme_error {
                theme_error_strip(&mut host, e, vw);
            }
        }
        let bg = self.ui.background();
        (
            Camera {
                screen: [vw, vh],
                center: [vw / 2.0, vh / 2.0],
                zoom: 1.0,
            },
            [bg[0] as f64, bg[1] as f64, bg[2] as f64, 1.0],
        )
    }
}

/// A user theme's broken file, in a strip over the top of the screen.
pub(crate) fn theme_error_strip(p: &mut dyn rugen_ui::Painter, error: &str, width: f32) {
    let first = error.lines().next().unwrap_or(error);
    let line = tf("common.theme_error", &[("error", &first)]);
    let rect = rugen_ui::Rect {
        x: 0.0,
        y: 0.0,
        w: width,
        h: 34.0,
    };
    p.draw_rect(rect, [0.62, 0.05, 0.08, 0.94], 0.0, None);
    let h = p.text_height(2, 1.0);
    p.draw_text(2, &line, 16.0, 17.0 + h / 2.0, 0, 1, 1.0, 1.0, Some(rect));
}

/// Buttons under the result screen.
fn result_menu(r: &ResultInfo) -> Vec<Value> {
    let mut menu = Vec::new();
    let mut add = |id: &str, label: &str| {
        menu.push(json!({ "id": id, "label": label, "action": id, "style": "main" }));
    };
    if r.arcade {
        add("continue", t("result.continue"));
    }
    if !r.arcade {
        add("rematch", t("online.rematch"));
    }
    if !r.quick && !r.arcade && r.setup.mode.is_some() {
        add("select", t("common.character_select"));
    }
    if !r.quick {
        add("title", t("result.main_menu"));
    }
    if r.quick {
        add("quit", t("result.quit"));
    }
    menu
}

/// The theme's title has the music player.
pub fn has_player(motif: &Path) -> bool {
    motif_file(motif, "ui/title.toml")
        .and_then(|p| std::fs::read_to_string(p).ok())
        .is_some_and(|t| t.contains("id = \"player\""))
}

/// Resolve a relative screenpack file through the theme's chain
/// ([`crate::themes::chain`]: a bundled theme, then the flat `motif/`; a
/// user theme, its base, then the bundled `motif/`).
pub fn motif_file(motif: &Path, rel: &str) -> Option<std::path::PathBuf> {
    crate::themes::chain(motif)
        .into_iter()
        .map(|d| d.join(rel))
        .find(|p| p.exists())
}

/// Decode a WebP or PNG file to straight RGBA.
pub fn load_image(path: &Path) -> anyhow::Result<(u32, u32, Vec<u8>)> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "webp" => decode_webp(&std::fs::read(path)?)
            .map_err(|e| anyhow::anyhow!("{}: {e}", path.display())),
        "png" => {
            let img = rugen_content::read_png(path)?;
            Ok(if is_portrait(path) {
                bust(&img).unwrap_or(img)
            } else {
                img
            })
        }
        _ => anyhow::bail!("{}: unsupported image type", path.display()),
    }
}

/// A fighter's portrait as the preparation (`portrait_*.png`) or the
/// catalogue (its folder) writes it.
fn is_portrait(path: &Path) -> bool {
    let name = |p: Option<&std::ffi::OsStr>| p.map(|n| n.to_string_lossy().to_string());
    name(path.file_name()).is_some_and(|n| n.starts_with("portrait_"))
        || name(path.parent().and_then(Path::file_name)).is_some_and(|n| n == "catalog")
}

/// Some fighters have a whole screen of art for a portrait, two poses side
/// by side over the name. In a small cell it is noise: the face of the first
/// pose, at the size portraits have. `None` for an ordinary portrait.
fn bust(img: &MemImage) -> Option<MemImage> {
    const SIZE: [u32; 2] = [120, 140];
    let (w, h, px) = (img.0, img.1, &img.2);
    if w < 960 || w * 10 < h * 16 {
        return None;
    }
    // where the face is, as parts of the 1280x720 screen they are drawn for
    let (x0, y0) = (w * 13 / 128, h / 72);
    let (cw, ch) = (w / 4, h * 373 / 720);
    let mut out = Vec::with_capacity((SIZE[0] * SIZE[1] * 4) as usize);
    for y in 0..SIZE[1] {
        for x in 0..SIZE[0] {
            // the average of what each pixel covers
            let span = |k: u32, of: u32, n: u32| k * of / n..((k + 1) * of).div_ceil(n);
            let mut sum = [0u32; 4];
            let mut n = 0;
            for sy in span(y, ch, SIZE[1]) {
                for sx in span(x, cw, SIZE[0]) {
                    let i = (((y0 + sy) * w + x0 + sx) * 4) as usize;
                    let a = u32::from(px[i + 3]);
                    for c in 0..3 {
                        sum[c] += u32::from(px[i + c]) * a;
                    }
                    sum[3] += a;
                    n += 1;
                }
            }
            let a = sum[3].max(1);
            out.extend([sum[0] / a, sum[1] / a, sum[2] / a, sum[3] / n].map(|v| v as u8));
        }
    }
    Some((SIZE[0], SIZE[1], out))
}

/// Decode a WebP (file contents or a card portrait off the wire) to RGBA.
pub fn decode_webp(bytes: &[u8]) -> anyhow::Result<MemImage> {
    let mut dec = image_webp::WebPDecoder::new(std::io::Cursor::new(bytes))
        .map_err(|e| anyhow::anyhow!("webp: {e}"))?;
    let (w, h) = dec.dimensions();
    if w > 8192 || h > 8192 {
        anyhow::bail!("webp: {w}x{h} is too large");
    }
    let mut buf = vec![0u8; dec.output_buffer_size().unwrap_or(0)];
    dec.read_image(&mut buf)
        .map_err(|e| anyhow::anyhow!("webp: {e}"))?;
    if !dec.has_alpha() {
        // RGB → RGBA
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for px in buf.chunks_exact(3) {
            rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
        }
        buf = rgba;
    }
    Ok((w, h, buf))
}

/// Stage display name and thumbnail path for a prepared stage .def.
fn stage_card(def: &Path) -> (String, String) {
    // still being prepared: its id until then
    if let Some((_, id)) = crate::prepare::pending_of(def) {
        return (id.replace('_', " ").to_uppercase(), String::new());
    }
    let found = rugen_content::manifest_for(def);
    let dir = found.as_ref().map(|(d, _)| d.as_path());
    let mut man = found.as_ref().map(|(_, m)| m.clone());
    if let Some(m) = &mut man {
        crate::panel::dress(m);
    }
    let name = man
        .as_ref()
        .map(|m| m.display_name.clone())
        .or_else(|| def.file_stem().map(|s| s.to_string_lossy().to_string()))
        .unwrap_or_default()
        .to_uppercase();
    let thumb = man
        .as_ref()
        .and_then(|m| m.thumb.as_ref())
        .and_then(|t| dir.map(|d| d.join(&t.file).display().to_string()))
        .unwrap_or_default();
    (name, thumb)
}

/// The file of the picture `key`, and whether it is smooth art: two texels a
/// unit, blended (`name@2x.webp`; it also stands in for a missing `name.webp`,
/// so a smooth theme can draw the pictures the engine names).
fn art_file(motif: &Path, key: &str) -> (std::path::PathBuf, bool) {
    if let Some(path) = motif_file(motif, key) {
        return (path, key.contains("@2x."));
    }
    let twice = key.strip_suffix(".webp").map(|k| format!("{k}@2x.webp"));
    match twice.and_then(|k| motif_file(motif, &k)) {
        Some(path) => (path, true),
        None => (motif.join(key), false),
    }
}

/// Painter over the renderer, motif fonts and the system sprite sheet.
pub(crate) struct Host<'a> {
    pub(crate) r: &'a mut Renderer,
    pub(crate) fonts: &'a mut HashMap<i32, FontGpu>,
    pub(crate) sheet: &'a mut SpriteSheet,
    pub(crate) textures: &'a mut HashMap<String, Cached>,
    pub(crate) motif: &'a Path,
    /// `mem:<name>` images owned by the screen.
    pub(crate) mem: Option<&'a HashMap<String, MemImage>>,
    /// Rotation of the subtree being drawn (`angle` nodes).
    pub(crate) rot: Option<rugen_ui::Rot>,
    /// Stage select: draws the `stage_preview` slot.
    pub(crate) stages: Option<&'a mut crate::stagesel::StageSel>,
}

impl Host<'_> {
    /// The font slot `font` at `scale` draws with (the Steam Deck variant
    /// of 1:1 text, see [`crate::deck::font_slot`]).
    fn slot(&self, font: i32, scale: f32) -> i32 {
        crate::deck::font_slot(font, scale, |s| self.fonts.contains_key(&s))
    }

    /// The Japanese face that draws the kana and kanji of a text in `font`.
    fn ja_slot(&self, font: i32) -> Option<i32> {
        crate::lang::ja_slot(font, |s| self.fonts.contains_key(&s))
    }

    fn texture(&mut self, key: &str) -> Cached {
        if let Some(c) = self.textures.get(key) {
            return *c;
        }
        // stage thumbnails are registered by the stage select (and freed by it)
        if key.starts_with("stagethumb:") {
            return None;
        }
        // (the small ones come one by one)
        if key
            .strip_prefix("card:")
            .is_some_and(|s| !crate::cardframe::may_load(s))
        {
            return None;
        }
        let loaded: Cached = if let Some(name) = key.strip_prefix("mem:") {
            self.mem
                .and_then(|m| m.get(name))
                .filter(|(w, h, _)| *w > 0 && *h > 0)
                .map(|(w, h, rgba)| {
                    // (the owner's pictures are no pixel art)
                    let smooth = [crate::cardart::SIZE, crate::cardimage::SIZE];
                    let photo = name == crate::online::PHOTO;
                    let tex = if photo || smooth.contains(&[*w, *h]) {
                        self.r.add_smooth(*w, *h, rgba)
                    } else {
                        self.r.add_rgba(*w, *h, rgba)
                    };
                    (tex, *w, *h, None)
                })
        } else if let Some(spec) = key.strip_prefix("card:") {
            match crate::cardframe::load(spec) {
                Ok((w, h, rgba)) => Some((self.r.add_smooth(w, h, &rgba), w, h, None)),
                Err(e) => {
                    log::warn!("card frame {spec}: {e:#}");
                    None
                }
            }
        } else if let Some((rank, file)) = key.strip_prefix("tier:").and_then(|s| s.split_once(':'))
        {
            let (path, _) = art_file(self.motif, file);
            match load_image(&path) {
                Ok((w, h, mut rgba)) => {
                    crate::cardframe::dye(&mut rgba, rank);
                    let tex = self.r.add_smooth(w, h, &rgba);
                    Some((tex, w.div_ceil(2), h.div_ceil(2), None))
                }
                Err(e) => {
                    log::warn!("ui asset {file}: {e}");
                    None
                }
            }
        } else if let Some(spec) = key.strip_prefix("sff:") {
            let mut it = spec
                .split(',')
                .map(|s| s.trim().parse::<i32>().unwrap_or(0));
            let (g, n) = (it.next().unwrap_or(0), it.next().unwrap_or(0));
            self.sheet
                .get(self.r, g, n)
                .map(|p| (p.tex, p.size[0] as u32, p.size[1] as u32, p.pal))
        } else {
            let (path, smooth) = art_file(self.motif, key);
            match load_image(&path) {
                Ok((w, h, rgba)) if smooth => {
                    let tex = self.r.add_smooth(w, h, &rgba);
                    Some((tex, w.div_ceil(2), h.div_ceil(2), None))
                }
                Ok((w, h, rgba)) => Some((self.r.add_rgba(w, h, &rgba), w, h, None)),
                Err(e) => {
                    log::warn!("ui asset {key}: {e}");
                    None
                }
            }
        };
        self.textures.insert(key.to_string(), loaded);
        loaded
    }

    fn clip_of(c: Option<Rect>) -> Option<[f32; 4]> {
        c.map(|c| [c.x, c.y, c.x + c.w, c.y + c.h])
    }

    /// Window pixels per virtual unit (1.25 at 1600x900, 1.5 at 1080p).
    fn px_scale(&self) -> [f32; 2] {
        let win = self.r.size();
        let (vw, vh) = viewport(win);
        [win.0 as f32 / vw, win.1 as f32 / vh]
    }

    /// `r` with its edges on whole window pixels. At fractional scales a
    /// frame and the picture inside it otherwise round to different pixels
    /// (a picture a pixel too high / off-centre in its frame).
    fn snap(&self, r: Rect) -> Rect {
        let k = self.px_scale();
        let edge = |v: f32, k: f32| libm::roundf(v * k) / k;
        let (x0, y0) = (edge(r.x, k[0]), edge(r.y, k[1]));
        let (x1, y1) = (edge(r.x + r.w, k[0]), edge(r.y + r.h, k[1]));
        Rect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        }
    }

    /// `dst` as the renderer places a computed box (upright ones on whole
    /// window pixels, like the pictures).
    fn frame(&self, dst: Rect, skew: f32, clip: Option<Rect>) -> rugen_render::Frame {
        let still = self.rot.is_none() && skew == 0.0;
        let dst = if still { self.snap(dst) } else { dst };
        let (angle, pivot) = self.rot.map_or((0.0, [0.0; 2]), |r| (-r.deg, [r.cx, r.cy]));
        rugen_render::Frame {
            min: [dst.x, dst.y],
            max: [dst.x + dst.w, dst.y + dst.h],
            skew,
            angle,
            pivot,
            clip: Self::clip_of(clip),
        }
    }

    /// Rotate `d` around the current subtree pivot, keeping its unrotated placement.
    fn apply_rot(&self, d: &mut Draw) {
        let Some(rot) = self.rot else {
            return;
        };
        let (ax, ay) = (d.axis[0] * d.scale[0], d.axis[1] * d.scale[1]);
        let nax = if d.hflip {
            d.pos[0] + ax - rot.cx
        } else {
            rot.cx - d.pos[0] + ax
        };
        let nay = if d.vflip {
            d.pos[1] + ay - rot.cy
        } else {
            rot.cy - d.pos[1] + ay
        };
        d.axis = [
            nax / d.scale[0].max(f32::EPSILON),
            nay / d.scale[1].max(f32::EPSILON),
        ];
        d.pos = [rot.cx, rot.cy];
        d.angle = -rot.deg;
        d.clip_local = true;
    }
}

impl Painter for Host<'_> {
    fn image_size(&mut self, key: &str) -> Option<(u32, u32)> {
        self.texture(key).map(|(_, w, h, _)| (w, h))
    }

    fn draw_image(
        &mut self,
        key: &str,
        src: Option<[u32; 4]>,
        dst: Rect,
        skew: f32,
        alpha: f32,
        clip: Option<Rect>,
    ) {
        let fx = rugen_ui::ImageFx {
            skew,
            alpha,
            flip: false,
            grey: false,
            tint: None,
            add: false,
        };
        self.draw_image_fx(key, src, dst, &fx, clip);
    }

    fn draw_image_fx(
        &mut self,
        key: &str,
        src: Option<[u32; 4]>,
        dst: Rect,
        fx: &rugen_ui::ImageFx,
        clip: Option<Rect>,
    ) {
        let Some((tex, w, h, pal)) = self.texture(key) else {
            return;
        };
        let (sw, sh) = src.map_or((w, h), |s| (s[2], s[3]));
        if sw == 0 || sh == 0 {
            return;
        }
        // upright pictures land on whole pixels (rotated / slanted ones keep their maths)
        let (dst, clip) = if self.rot.is_none() && fx.skew == 0.0 {
            (self.snap(dst), clip.map(|c| self.snap(c)))
        } else {
            (dst, clip)
        };
        let mut d = Draw::new(tex, pal, [dst.x, dst.y], [0.0, 0.0]);
        // (texels of the file: two a unit in smooth art)
        let k = if self.r.texture_size(tex).0 > w { 2 } else { 1 };
        d.src = src.map(|s| s.map(|v| v * k));
        d.scale = [dst.w / (sw * k) as f32, dst.h / (sh * k) as f32];
        d.color = [1.0, 1.0, 1.0, fx.alpha];
        if fx.add {
            d.blend = rugen_render::Blend::Add { src: 255, dst: 255 };
        }
        if let Some(c) = fx.tint {
            // white everywhere, then the colour: only the shape is left
            d.tint.add = [1.0; 3];
            d.color = [c[0], c[1], c[2], c[3] * fx.alpha];
        }
        d.skew = fx.skew;
        d.clip = Self::clip_of(clip);
        if fx.flip {
            d.hflip = true;
            d.pos[0] = dst.x + dst.w;
        }
        if fx.grey {
            d.tint.color = 0.0;
        }
        self.apply_rot(&mut d);
        self.r.draw(d);
    }

    fn set_transform(&mut self, rot: Option<rugen_ui::Rot>) {
        self.rot = rot;
    }

    fn draw_slot(&mut self, id: &str, dst: Rect, _alpha: f32, _clip: Option<Rect>) {
        if id == "stage_preview" {
            let dst = self.snap(dst);
            if let Some(st) = self.stages.as_mut() {
                st.draw_preview(self.r, dst);
            }
        }
    }

    fn draw_rect(&mut self, dst: Rect, color: [f32; 4], skew: f32, clip: Option<Rect>) {
        let (dst, clip) = if self.rot.is_none() && skew == 0.0 {
            (self.snap(dst), clip.map(|c| self.snap(c)))
        } else {
            (dst, clip)
        };
        let tex = self.r.white();
        let mut d = Draw::new(tex, None, [dst.x, dst.y], [0.0, 0.0]);
        d.scale = [dst.w, dst.h];
        d.color = color;
        d.skew = skew;
        d.clip = Self::clip_of(clip);
        self.apply_rot(&mut d);
        self.r.draw(d);
    }

    fn draw_box(&mut self, dst: Rect, look: &rugen_ui::BoxLook, clip: Option<Rect>) {
        let shape = rugen_render::Shape {
            radius: look.radius,
            fill: look.fill,
            across: look.across,
            edge: look.edge,
            edge_w: look.edge_w,
            light: match look.light {
                rugen_ui::Light::Even => rugen_render::Light::Even,
                rugen_ui::Light::Top => rugen_render::Light::Top,
                rugen_ui::Light::Left => rugen_render::Light::Left,
                rugen_ui::Light::Right => rugen_render::Light::Right,
            },
            glow: look.glow,
            glow_w: look.glow_w,
            add: look.add,
        };
        let frame = self.frame(dst, look.skew, clip);
        self.r.shape(&frame, &shape);
    }

    fn draw_fx(&mut self, dst: Rect, fx: &rugen_ui::FxLook, clip: Option<Rect>) {
        use rugen_render::Effect;
        let effect = match fx.name {
            "clash" => Effect::Clash,
            "flow" => Effect::Flow,
            "burst" => Effect::Burst,
            "ring" => Effect::Ring,
            "edges" => Effect::Edges,
            "sheen" => Effect::Sheen,
            "dots" => Effect::Dots,
            "veil" => Effect::Veil,
            "rift" => Effect::Rift,
            "strike" => Effect::Strike,
            "trace" => Effect::Trace,
            _ => return,
        };
        let frame = self.frame(dst, fx.skew, clip);
        let look = rugen_render::Fx {
            effect,
            a: fx.a,
            b: [fx.b[0], fx.b[1], fx.b[2]],
            time: fx.time,
            n: fx.n,
            add: fx.add,
        };
        self.r.fx(&frame, &look);
    }

    fn draw_symbol(&mut self, name: &str, r: Rect, color: [f32; 4], clip: Option<Rect>) -> bool {
        let Some(c) = crate::fieldfont::icon(name) else {
            return false;
        };
        let turn = self.rot.map(|t| (-t.deg, [t.cx, t.cy]));
        let (x, y) = r.center();
        let side = r.w.min(r.h);
        self.fonts.get_mut(&1).is_some_and(|f| {
            f.smooth() && f.draw_icon(self.r, c, [x, y], side, color, Self::clip_of(clip), turn)
        })
    }

    fn smooth_font(&mut self, font: i32) -> bool {
        self.fonts.get(&font).is_some_and(FontGpu::smooth)
    }

    fn text_width(&mut self, font: i32, text: &str, scale: f32) -> f32 {
        let ja = self.ja_slot(font);
        let font = self.slot(font, scale);
        match ja {
            Some(ja) => crate::sprites::mixed_width(self.fonts, font, ja, text, scale),
            None => self
                .fonts
                .get(&font)
                .map_or(text.len() as f32 * 8.0 * scale, |f| f.width(text, scale)),
        }
    }

    fn text_height(&mut self, font: i32, scale: f32) -> f32 {
        let font = self.slot(font, scale);
        self.fonts
            .get(&font)
            .map_or(12.0 * scale, |f| f.height() * scale)
    }

    fn text_box_height(&mut self, font: i32, scale: f32) -> f32 {
        // the font the screen names, never the Deck's substitute: layouts
        // keep their rows and the bigger text is centred on them
        self.fonts
            .get(&font)
            .map_or(12.0 * scale, |f| f.height() * scale)
    }

    fn text_center_dy(&mut self, font: i32, scale: f32) -> f32 {
        let font = self.slot(font, scale);
        self.fonts.get(&font).map_or(0.0, |f| f.center_dy(scale))
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(
        &mut self,
        font: i32,
        text: &str,
        x: f32,
        y: f32,
        bank: i32,
        align: i32,
        scale: f32,
        alpha: f32,
        clip: Option<Rect>,
    ) {
        // start the text on a whole window pixel: pixel fonts scaled by a
        // fractional virtual-to-window factor (1.5 at 1080p) then keep every
        // font pixel the same width
        let win = self.r.size();
        let (vw, vh) = viewport(win);
        let k = [win.0 as f32 / vw, win.1 as f32 / vh];
        let ja = self.ja_slot(font);
        let font = self.slot(font, scale);
        let ja = ja.unwrap_or(font);
        crate::sprites::mixed_draw(
            self.fonts,
            self.r,
            font,
            ja,
            text,
            [x, y],
            bank,
            align,
            scale,
            Self::clip_of(clip),
            alpha,
            self.rot.map(|r| (-r.deg, [r.cx, r.cy])),
            Some(k),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Leaving a fighter select: Training and the Debugger go back to
    /// PRACTICE, VS MODE and WATCH to their TEAM MODE step, the rest to the
    /// title.
    /// The showcase, a few of the featured fighters, the showcase again; a
    /// pinned one leaves them no turn.
    #[test]
    fn the_title_takes_turns() {
        let run = |shows, fighters| -> Vec<Option<usize>> {
            let (mut now, mut passed) = (Some(0), 0);
            (0..7)
                .map(|_| {
                    now = next_turn(now, shows, fighters, &mut passed);
                    now
                })
                .collect()
        };
        let (a, b) = (Some(0), Some(1));
        assert_eq!(run(2, 9), [b, None, None, None, a, b, None]);
        assert_eq!(run(2, 1), [b, None, a, b, None, a, b]);
        assert_eq!(run(2, 0), [b, a, b, a, b, a, b]);
        assert_eq!(run(1, 0), [a; 7]);
        let mut passed = 0;
        assert_eq!(next_turn(None, 0, 9, &mut passed), None);
    }

    #[test]
    fn practice_modes_go_back_to_practice() {
        let ink = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../motif/themes/ink");
        for m in [Mode::Training, Mode::Debugger] {
            assert!(
                matches!(select_exit(m, &ink), Transition::Practice),
                "{m:?}"
            );
        }
        // VS MODE and WATCH: back to their TEAM MODE step, which leaves
        // for the title / PRACTICE
        for m in [Mode::Versus, Mode::Watch] {
            assert!(matches!(select_exit(m, &ink), Transition::Select(x) if x == m));
        }
        assert!(matches!(team_exit(Mode::Watch, &ink), Transition::Practice));
        assert!(matches!(team_exit(Mode::Versus, &ink), Transition::Title));
        assert!(matches!(select_exit(Mode::Arena, &ink), Transition::Title));
        assert!(matches!(
            select_exit(Mode::Online, &ink),
            Transition::Online
        ));
        let none = std::path::Path::new("/nonexistent-theme");
        assert!(matches!(
            select_exit(Mode::Training, none),
            Transition::Title
        ));
    }

    /// The DUMMY panel's recorder line follows the chosen slot.
    #[test]
    fn training_recorder_line() {
        let mut t = TrainingInfo {
            cfg: Default::default(),
            fighters: ["A".into(), "B".into()],
            slots: [0, 228, 600],
            start: "p".into(),
            debugger: false,
        };
        let r = t.rec_json();
        assert_eq!(r["title"], "RECORDING · SLOT 1 OF 3");
        assert_eq!(r["line"], "EMPTY · UP TO 10 S");
        assert_eq!(r["has"], false);
        assert!(r["help"].as_str().unwrap().contains("PRESS P TO STOP"));
        t.cfg.slot = 1;
        let r = t.rec_json();
        assert_eq!(r["title"], "RECORDING · SLOT 2 OF 3");
        assert_eq!(r["line"], "3.8 S OF 10 S · 228 FRAMES");
        assert_eq!(r["pct"], "38.0");
    }

    #[test]
    fn menu_hints_follow_the_device() {
        use crate::input::{Device, PadKind};
        let h = |d| menu_hints(d);
        assert_eq!(h(Device::Keyboard), ("ENTER".into(), "ESC".into()));
        assert_eq!(h(Device::Pad(PadKind::Xbox)), ("A".into(), "B".into()));
        assert_eq!(
            h(Device::Pad(PadKind::PlayStation)),
            ("X".into(), "O".into())
        );
        assert_eq!(h(Device::Pad(PadKind::Nintendo)), ("B".into(), "A".into()));
    }

    /// A group running into the next column is marked as continued, not repeated.
    #[test]
    fn continued_move_group_is_marked() {
        use crate::screeninfo::{Group, Move, Part};
        let moves: Vec<Move> = (0..20)
            .map(|i| Move {
                name: format!("MOVE {i}"),
                notation: "X".into(),
                parts: vec![Part::Button("X".into())],
                group: Group::Special,
                cost: None,
                note: None,
            })
            .collect();
        let pages = move_pages(&moves, &|_, t: &str| t.len() as f32 * 9.0);
        let [col1, col2] = &pages[0];
        assert_eq!(col1[0]["label"], "SPECIALS");
        assert_eq!(col2[0]["label"], "SPECIALS (CONT.)");
        assert_eq!(col2[0]["cont"], true);
    }

    /// Every language's mechanics fit the pause's two lines, in each theme.
    #[test]
    fn mechanics_fit_two_lines() {
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let lib = rugen_content::Library::discover(Some(&repo));
        let mut long = Vec::new();
        for theme in ["ink", "dojo", "beyond", "clash", "rift", "strike"] {
            let motif = lib.motif_dir_for(theme);
            let Ok(sys) = SystemData::load(&motif, &lib.data_dir()) else {
                return; // no MUGEN data (reference/ not fetched)
            };
            let scale = match theme {
                "clash" | "rift" | "strike" => 0.8,
                _ => 1.0,
            };
            for file in std::fs::read_dir(repo.join("motif/lang"))
                .unwrap()
                .flatten()
            {
                let text = std::fs::read_to_string(file.path()).unwrap();
                let table: toml::Table = text.parse().unwrap();
                let lang = file.file_name().to_string_lossy().to_string();
                if lang.starts_with("ja") {
                    continue; // its own font
                }
                for (k, v) in table["moves"].as_table().unwrap() {
                    let class = k.starts_with("m_class_");
                    if !k.ends_with("_desc") && !class {
                        continue;
                    }
                    let (mut lines, mut cur) = (1, String::new());
                    for word in v.as_str().unwrap().split_whitespace() {
                        let next = format!("{cur} {word}");
                        if sys.fonts[&2].width(next.trim(), scale) > MOVE_COL_W {
                            lines += 1;
                            cur = word.to_string();
                        } else {
                            cur = next.trim().to_string();
                        }
                    }
                    if lines > 2 {
                        long.push(format!("{theme} {lang} {k}"));
                    }
                }
            }
        }
        assert!(long.is_empty(), "over two lines: {long:#?}");
    }

    /// Closing the window with unsaved options asks SAVE / DISCARD /
    /// CANCEL like leaving the screen, and quits once it is answered.
    #[test]
    fn window_close_asks_before_dropping_unsaved_options() {
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let lib = rugen_content::Library::discover(Some(&repo));
        // the player profile is written under `root`: keep it out of the repo
        let root = std::env::temp_dir().join(format!("rugen-close-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&root);
        let config = Config::default();
        for theme in ["ink", "dojo", "beyond", "clash", "rift", "strike"] {
            let motif = lib.motif_dir_for(theme);
            let Ok(sys) = SystemData::load(&motif, &lib.data_dir()) else {
                return; // no MUGEN data (reference/ not fetched)
            };
            let mut ui = UiScreen::load(UiKind::Options, &motif, &root, &sys, &config, &lib)
                .unwrap_or_else(|e| panic!("{theme}: {e:#}"));
            assert!(!ui.ask_before_quit(&sys), "{theme}: nothing to save, close");
            ui.set_unsaved(true, &sys);
            assert!(ui.ask_before_quit(&sys), "{theme}: unsaved, ask first");
            assert!(matches!(ui.save_action("leave:cancel", &sys), Some(None)));
            assert!(ui.ask_before_quit(&sys));
            assert!(matches!(
                ui.save_action("leave:discard", &sys),
                Some(Some(Transition::Quit))
            ));
            assert_eq!(ui.take_request(), Some(SaveRequest::Discard));
            assert!(ui.ask_before_quit(&sys));
            assert!(matches!(
                ui.save_action("leave:save", &sys),
                Some(Some(Transition::Quit))
            ));
            assert_eq!(ui.take_request(), Some(SaveRequest::Save));
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The "?" of every MECHANICS row opens the window that explains it, and
    /// closing it gives the focus back.
    #[test]
    fn every_mechanic_is_explained() {
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let lib = rugen_content::Library::discover(Some(&repo));
        let root = std::env::temp_dir().join(format!("rugen-mech-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&root);
        let config = Config::default();
        let tab = crate::settings::TABS
            .iter()
            .position(|t| t.0 == "mechanics")
            .unwrap();
        for theme in ["ink", "dojo", "beyond", "clash", "rift", "strike"] {
            let motif = lib.motif_dir_for(theme);
            let Ok(sys) = SystemData::load(&motif, &lib.data_dir()) else {
                return; // no MUGEN data (reference/ not fetched)
            };
            let mut ui = UiScreen::load(UiKind::Options, &motif, &root, &sys, &config, &lib)
                .unwrap_or_else(|e| panic!("{theme}: {e:#}"));
            assert!(!ui.explain_focused(&sys), "{theme}: not on a mechanic");
            ui.set_tab(tab, &sys);
            let rows = ui.ui.data()["rows"].as_array().unwrap().clone();
            assert!(rows.len() > 20);
            for (i, r) in rows.iter().enumerate() {
                let key = format!("rows[{i}].row");
                ui.restore_focus(&key);
                ui.action(r["info"].as_str().unwrap(), &sys);
                let m = &ui.ui.data()["mech"];
                assert_eq!(m["open"], true, "{theme}: {}", r["id"]);
                assert_eq!(m["title"], r["label"]);
                for part in ["what", "how", "when", "note"] {
                    let text = m[part].as_str().unwrap();
                    assert!(!text.is_empty() && !text.contains("mech."), "{text}");
                }
                assert_eq!(ui.focus_key().as_deref(), Some("mech_close"));
                assert!(ui.escape(&sys).is_none(), "Esc only closes the window");
                assert_eq!(ui.ui.data()["mech"]["open"], false);
                assert_eq!(ui.focus_key(), Some(key));
            }
            // F1 opens and closes it too
            let f1 = Key::Named(NamedKey::F1);
            assert!(ui.hotkey(&f1, &sys) && ui.settings.info.is_some());
            assert!(ui.hotkey(&f1, &sys) && ui.settings.info.is_none());
            // the other tabs have no such button
            ui.set_tab(0, &sys);
            assert_eq!(ui.ui.data()["rows"][0]["has_info"], false);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Screen-sized art becomes a face the size of a portrait; an ordinary
    /// portrait and any other picture stay as they are.
    #[test]
    fn screen_sized_portraits_become_a_face() {
        let art = |w: u32, h: u32| {
            let px = (0..w * h).flat_map(|i| {
                let left = i % w < w / 2;
                [if left { 200 } else { 0 }, 50, 0, 255]
            });
            (w, h, px.collect::<Vec<u8>>())
        };
        let (w, h, px) = bust(&art(1280, 720)).expect("a screen of art");
        assert_eq!((w, h, px.len()), (120, 140, 120 * 140 * 4));
        assert!(px.chunks(4).all(|p| p == [200, 50, 0, 255]), "one pose");
        assert!(bust(&art(120, 140)).is_none());
        assert!(is_portrait(Path::new("cache/chars/x/portrait_big.png")));
        assert!(is_portrait(Path::new("cache/catalog/1fa6.png")));
        assert!(!is_portrait(Path::new("cache/stages/x/thumb.png")));
    }
}
