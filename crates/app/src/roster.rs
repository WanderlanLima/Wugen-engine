//! Roster state behind the TOML-driven character select (`motif/ui/select.toml`):
//! the character list with search/sort, both players' picks and the data
//! context the screen binds to. Drawing is the UI engine's job.

use std::path::PathBuf;

use rugen_content::{Library, Manifest};
use rugen_sim::team::TeamMode;
use serde_json::{Value, json};

use crate::game::{Mode, Transition};
use crate::lang::{t, tf, tn};
use crate::play::FightSetup;
use crate::stagesel::StagePlan;
use crate::uiscreen::Profile;
use crate::versus::Portrait;

/// Cells per page of the select grid, unless the theme's screen has others.
pub const GRID_PAGE: usize = 60;

pub struct RosterCell {
    pub dir: PathBuf,
    pub manifest: Manifest,
    /// Still being converted / verified in the background
    /// ([`crate::prepare`]): `manifest` is a placeholder (the id as its
    /// name), drawn dimmed with a progress ring; a pick waits for it.
    pub pending: Option<f32>,
    /// Still in the catalogue only ([`crate::catalog`]): its size. A pick
    /// downloads it (`pending` is the download's progress).
    pub remote: Option<u64>,
}

pub fn load_universes(lib: &Library) -> crate::universe::Universes {
    let own = crate::catalog::get().map_or_else(Vec::new, |c| c.universes());
    crate::universe::Universes::load(&lib.root, own)
}

/// A fighter of the catalogue, with the portrait the catalogue brought.
fn remote_cell(item: &crate::catalog::Item, state: &crate::prepare::State) -> RosterCell {
    let entry = rugen_content::Entry {
        id: item.id.clone(),
        source: PathBuf::new(),
        kind: rugen_content::Kind::Content,
    };
    let dir = crate::catalog::get().map_or_else(PathBuf::new, |c| c.dir().to_path_buf());
    let mut manifest = crate::prepare::placeholder(&entry, false);
    manifest.display_name = item.name.clone();
    manifest.author = item.author.clone();
    manifest.portrait_big = item
        .portrait()
        .filter(|p| crate::catalog::get().is_some_and(|c| c.has_face(&p.file)));
    RosterCell {
        dir,
        manifest,
        pending: Some(state.progress()),
        remote: Some(item.size),
    }
}

/// How an entry of the background preparation shows (one that failed does not).
fn cell_of(l: crate::prepare::Listed) -> Option<RosterCell> {
    let (e, st, away) = l;
    if let Some(item) = away {
        return Some(remote_cell(&item, &st));
    }
    match st {
        crate::prepare::State::Ready(r) => Some(RosterCell {
            dir: r.0,
            manifest: r.1,
            pending: None,
            remote: None,
        }),
        crate::prepare::State::Failed(_) => None,
        st => Some(RosterCell {
            dir: PathBuf::new(),
            manifest: crate::prepare::placeholder(&e, false),
            pending: Some(st.progress()),
            remote: None,
        }),
    }
}

/// Matches with another player: those kept apart are never offered.
fn with_others(mode: Mode) -> bool {
    matches!(mode, Mode::Online | Mode::Netplay)
}

/// Ticks between the last pick and leaving for the stage select / VS screen.
const READY_TICKS: u32 = 30;

/// TRAINING: ticks (60 a second) without input on the screen while the
/// sparring partner is to be picked; then the partner is picked for the player.
const PARTNER_IDLE_TICKS: u32 = 5 * 60;

/// What a grid slot holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Char(usize),
    Random,
    Empty,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Universe,
    Name,
    Author,
    Recent,
}

/// Which fighters the roster shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sift {
    All,
    /// Those with the player's star.
    Starred,
    /// Those kept on this device.
    Here,
}

/// Each side's team: its mode and how many fighters it brings.
pub type Team = (TeamMode, usize);

/// The picks made so far (manifest ids, in pick order) and each side's
/// team, handed to the stage select and back.
#[derive(Clone, Debug, PartialEq)]
pub struct Picks {
    pub ids: [Vec<String>; 2],
    pub team: [Team; 2],
    /// The colour chosen for each pick (0: none).
    pub colours: [Vec<u8>; 2],
    /// The support each side chose: `Some("")` none, `None` not asked.
    pub support: [Option<String>; 2],
}

impl Default for Picks {
    fn default() -> Self {
        Self {
            ids: [Vec::new(), Vec::new()],
            team: [(TeamMode::Single, 1); 2],
            colours: Default::default(),
            support: Default::default(),
        }
    }
}

impl Picks {
    /// One fighter per side.
    pub fn single(p1: String, p2: String) -> Self {
        let id = |s: String| if s.is_empty() { vec![] } else { vec![s] };
        Self {
            ids: [id(p1), id(p2)],
            ..Default::default()
        }
    }
}

/// A fighter's colours ([`rugen_content::colour_looks`]): `dir/<n>.png`.
#[derive(Clone, Debug)]
struct Looks {
    dir: PathBuf,
    count: u8,
}

/// A side's fighter is chosen, its colour not yet.
struct Colouring {
    /// Index into `cells`.
    cell: usize,
    colour: u8,
    /// The colours are still being read (off the game's thread).
    reading: Option<std::sync::mpsc::Receiver<Looks>>,
}

/// Read the colours of the fighter `def`, once per version of it.
fn read_looks(def: &std::path::Path, dir: PathBuf) -> Looks {
    let note = dir.join("count");
    let known = std::fs::read_to_string(&note).ok();
    let count = known.and_then(|n| n.parse().ok()).unwrap_or_else(|| {
        let n = rugen_content::colour_looks(def, &dir).unwrap_or_else(|e| {
            log::warn!("{}: colours: {e}", def.display());
            0
        });
        let _ = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&note, n.to_string()));
        n
    });
    Looks { dir, count }
}

pub enum Outcome {
    None,
    /// Data changed; rebuild the bind context.
    Refresh,
    Go(Box<Transition>),
}

pub struct Roster {
    pub mode: Mode,
    /// Cells a page of the theme's grid holds.
    pub page: usize,
    cells: Vec<RosterCell>,
    /// Indices into `cells` after filter + sort.
    order: Vec<usize>,
    /// The slots of the grid or the shelves: `order`, then the random cell.
    slots: Vec<Slot>,
    lib: Library,
    /// Sides a player controls in the fight (the others are the CPU).
    human: [bool; 2],
    /// Sides whose fighter is chosen on this screen; a computer side that is
    /// not chosen gets a random fighter up front (the arcade opponent).
    chooses: [bool; 2],
    /// Each side's fighters so far (indices into `cells`), in pick order.
    picks: [Vec<usize>; 2],
    /// The colour chosen for each of `picks` (0: none).
    colours: [Vec<u8>; 2],
    colouring: [Option<Colouring>; 2],
    /// By `cells` index.
    looks: std::collections::HashMap<usize, Looks>,
    /// Each side's team mode and size (Single, 1 outside VS / WATCH).
    team: [Team; 2],
    /// Team modes may be chosen here (VS MODE and WATCH; offline only).
    teams_ok: bool,
    /// The fights have support fighters ([`rugen_sim::support`]).
    supports: bool,
    /// Each player's support: `None` not chosen yet, `Some(None)` goes
    /// without one, else an index into `cells`.
    support: [Option<Option<usize>>; 2],
    /// Which side the next pick goes to (2 = everyone picked).
    picking: usize,
    pub query: String,
    /// The list of the fighters kept apart is open: "jump force" was searched
    /// for, and ALL not tapped since.
    apart: bool,
    sort: Sort,
    sift: Sift,
    /// The window with what to show and in which order is open.
    sift_open: bool,
    starred: crate::favourites::Favourites,
    /// Cell under the cursor / focus (index into `cells`).
    hover: Option<usize>,
    /// Cell under the second player's cursor (dual select).
    hover2: Option<usize>,
    /// The slot under each cursor (an empty slot or the random cell show a
    /// blank card instead of the last fighter).
    hover_slot: [Slot; 2],
    ai_level: i32,
    seed: u32,
    /// Everyone picked: ticks left before the screen moves on (cleared by
    /// an unpick; not started when the picks came back from the stage select).
    ready_in: Option<u32>,
    /// TRAINING: ticks the sparring partner has waited without input.
    partner_idle: u32,
    /// Online: the opponent's name and their fighter once picked.
    foe: (String, Option<String>),
    /// A theme with shelves: the slots of each row, and what it is called.
    shelves: Vec<(String, std::ops::Range<usize>)>,
    /// Cards a row of theirs shows at once (0: the theme has a grid).
    shelf_fits: usize,
    /// Fighters drawn whole, by cell: `None` while it is read or when there
    /// is no such sprite (read off the game's thread, one at a time).
    bodies: std::collections::HashMap<usize, Option<PathBuf>>,
    body_job: Option<(usize, std::sync::mpsc::Receiver<Option<PathBuf>>)>,
    /// The fighter a cursor rests on, and for how many ticks.
    resting: [(Option<usize>, u32); 2],
    /// Which fighters are forms of one another, the cards that makes of
    /// `cells` and each cell's card.
    variants: crate::variants::Variants,
    cards: Vec<Vec<usize>>,
    card_of: Vec<usize>,
    /// The form a card shows, by its first cell (its first one else).
    form: std::collections::HashMap<usize, usize>,
    /// The panel with the forms of the fighter on display is open.
    forms_open: bool,
    /// Joining: the fighter whose card takes the ones ticked (cells).
    joining: Option<(usize, Vec<usize>)>,
    /// The support being chosen, last tick.
    was_supporting: Option<usize>,
    /// The cursor has to go where the fighter on display is now.
    refocus: bool,
    universes: crate::universe::Universes,
    /// Only the fighters of this universe are shown.
    universe: Option<usize>,
    /// [`crate::prepare::catalog_generation`] the cells were made at.
    catalog_gen: u64,
}

/// Why the official server blocks this fighter (cached, verified feed).
fn official_block(m: &Manifest) -> Option<String> {
    m.fingerprint.as_deref().and_then(crate::official::blocked)
}

fn verdict_of(m: &Manifest) -> (&'static str, String) {
    if official_block(m).is_some() {
        return (
            "ui/badge_bad.webp",
            t("select.blocked_by_the_official_server").into(),
        );
    }
    match m.verify.as_ref() {
        Some(v) if v.verdict == "verified" => ("ui/badge_ok.webp", t("online.verified").into()),
        Some(v) if v.verdict == "warn" => (
            "ui/badge_warn.webp",
            tf(
                "select.runs_with",
                &[(
                    "issues",
                    &tn(v.issues.len(), "select.issue", "select.issues"),
                )],
            ),
        ),
        Some(_) if crate::panel::is_paused(m) => ("ui/badge_warn.webp", t("select.paused").into()),
        Some(v) if v.verdict == "broken" => ("ui/badge_bad.webp", t("select.broken").into()),
        _ => ("", t("select.not_checked").into()),
    }
}

/// The letter a fighter still being prepared shows: the first letter of
/// its first word without digits ("G6 Boruto" → B, "Rock Lee" → R).
fn initial(name: &str) -> String {
    let words: Vec<&str> = name
        .split([' ', '_', '-'])
        .filter(|w| !w.is_empty())
        .collect();
    words
        .iter()
        .find(|w| !w.chars().any(|c| c.is_ascii_digit()))
        .or(words.first())
        .and_then(|w| w.chars().find(|c| c.is_alphanumeric()))
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default()
}

fn is_broken(m: &Manifest) -> bool {
    m.verify.as_ref().is_some_and(|v| v.is_broken())
}

impl Roster {
    pub fn new(mode: Mode, lib: &Library, ai_level: i32) -> Self {
        let t0 = std::time::Instant::now();
        let mut cells = Vec::new();
        let catalog_gen = crate::prepare::catalog_generation();
        if let Some(p) = crate::prepare::get() {
            p.forgive_downloads();
        }
        match crate::prepare::get() {
            // the game prepares in the background: what is not ready yet
            // shows as a placeholder that fills in
            Some(p) => {
                cells.extend(p.entries(false).into_iter().filter_map(cell_of));
                if !with_others(mode) {
                    cells.extend(p.extras().into_iter().filter_map(cell_of));
                }
            }
            None => {
                for e in lib.chars() {
                    match crate::verify::prepare_verified(lib, &e) {
                        Ok((dir, m)) => cells.push(RosterCell {
                            dir,
                            manifest: m,
                            pending: None,
                            remote: None,
                        }),
                        Err(err) => log::warn!("{}: {err}", e.id),
                    }
                }
            }
        }
        cells.retain(|c| !crate::panel::hidden(&c.manifest.id));
        for c in &mut cells {
            crate::panel::dress(&mut c.manifest);
        }
        crate::timing::took(
            &format!("the roster ({} fighters)", cells.len()),
            t0.elapsed(),
        );
        let human = match mode {
            Mode::Versus => [true, true],
            Mode::Arcade
            | Mode::Training
            | Mode::Debugger
            | Mode::Tutorial
            | Mode::Arena
            | Mode::Depth
            | Mode::Free
            | Mode::Brawl
            | Mode::FreeArcade
            | Mode::BrawlArcade
            | Mode::Online
            | Mode::Survival
            | Mode::BossRush
            | Mode::TimeAttack
            | Mode::Tournament
            | Mode::Netplay => [true, false],
            Mode::Watch | Mode::FreeWatch | Mode::BrawlWatch | Mode::Options | Mode::Exit => {
                [false, false]
            }
        };
        // training, arena and watch: the cursor also picks the other side
        let chooses = match mode {
            Mode::Versus
            | Mode::Training
            | Mode::Watch
            | Mode::FreeWatch
            | Mode::BrawlWatch
            | Mode::Arena
            | Mode::Depth
            | Mode::Free
            | Mode::Brawl
            | Mode::Debugger => [true, true],
            Mode::Arcade
            | Mode::FreeArcade
            | Mode::BrawlArcade
            | Mode::Tutorial
            | Mode::Online
            | Mode::Survival
            | Mode::BossRush
            | Mode::TimeAttack
            | Mode::Netplay
            | Mode::Tournament => [true, false],
            Mode::Options | Mode::Exit => [false, false],
        };
        let mut r = Self {
            mode,
            page: GRID_PAGE,
            cells,
            order: Vec::new(),
            slots: Vec::new(),
            lib: lib.clone(),
            human,
            chooses,
            picks: [Vec::new(), Vec::new()],
            colours: Default::default(),
            colouring: Default::default(),
            looks: Default::default(),
            team: [(TeamMode::Single, 1); 2],
            // a tournament's team comes from its setup
            teams_ok: matches!(
                mode,
                Mode::Versus | Mode::Watch | Mode::Tournament | Mode::Free | Mode::Brawl
            ),
            supports: false,
            support: [None; 2],
            picking: if chooses[0] { 0 } else { 1 },
            query: String::new(),
            apart: false,
            sort: Sort::Universe,
            sift: Sift::All,
            sift_open: false,
            starred: crate::favourites::Favourites::load(&lib.root),
            hover: None,
            hover2: None,
            hover_slot: [Slot::Empty; 2],
            ai_level,
            ready_in: None,
            partner_idle: 0,
            foe: (String::new(), None),
            variants: crate::variants::Variants::load(&lib.root),
            cards: Vec::new(),
            card_of: Vec::new(),
            form: Default::default(),
            forms_open: false,
            joining: None,
            was_supporting: None,
            refocus: false,
            universes: load_universes(lib),
            universe: None,
            shelves: Vec::new(),
            shelf_fits: 0,
            bodies: std::collections::HashMap::new(),
            body_job: None,
            resting: [(None, 0); 2],
            catalog_gen,
            // a fresh CPU opponent / random stage every visit
            seed: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0x2545_f491, |d| d.subsec_nanos() | 1),
        };
        r.reorder();
        // computer sides pick up front so the plates fill in (online: the
        // opponent brings their own, unknown until the matchup)
        for side in 0..2 {
            if !r.chooses[side] && !matches!(mode, Mode::Online | Mode::Netplay) {
                r.picks[side] = r.random_of(None, None).into_iter().collect();
            }
        }
        // Boss Rush: the first boss is the opponent
        if mode == Mode::BossRush
            && let Some(first) = crate::challenge::bosses(lib).0.first()
            && let Some(i) = r.cells.iter().position(|c| &c.manifest.id == first)
        {
            r.picks[1] = vec![i];
        }
        r.picking = r.next_picking();
        r.hover = r.order.first().copied();
        r.hover_slot = [r.hover.map_or(Slot::Random, Slot::Char); 2];
        r
    }

    /// Fill in fighters the background preparation finished (and move the
    /// rings of those still on their way). `true` when anything changed.
    pub fn refresh_prepared(&mut self) -> bool {
        let Some(p) = crate::prepare::get() else {
            return false;
        };
        let mut changed = self.refresh_catalog(p);
        let wanted = self
            .cells
            .iter()
            .enumerate()
            .filter(|(_, c)| c.pending.is_some())
            .map(|(i, c)| (c.manifest.id.as_str(), i))
            .collect();
        for (i, state) in p.states(false, &wanted) {
            let c = &mut self.cells[i];
            if c.remote.is_some() && matches!(state, crate::prepare::State::Failed(_)) {
                // the download failed: there to be picked again
                changed |= c.pending.replace(0.0) != Some(0.0);
                continue;
            }
            if c.remote.is_some() && state.local() {
                // the download ended: from here it is like any other
                c.remote = None;
                changed = true;
            }
            match state {
                crate::prepare::State::Ready(r) => {
                    c.dir = r.0;
                    c.manifest = r.1;
                    c.pending = None;
                    changed = true;
                }
                crate::prepare::State::Failed(e) => {
                    // shown as broken: verification never got to run
                    c.manifest.verify = Some(rugen_content::VerifyInfo {
                        engine_version: env!("CARGO_PKG_VERSION").into(),
                        schema: crate::verify::sim_schema().to_string(),
                        verdict: "broken".into(),
                        issues: vec![e],
                        when: 0,
                    });
                    c.pending = None;
                    changed = true;
                }
                st => {
                    let v = st.progress();
                    if c.pending.is_some_and(|old| (old - v).abs() > 0.01) {
                        c.pending = Some(v);
                        changed = true;
                    }
                }
            }
        }
        // picked fighters still on their way go first
        for side in 0..2 {
            for &i in &self.picks[side] {
                if let Some(c) = self.cells.get(i).filter(|c| c.pending.is_some()) {
                    p.prioritize(false, &c.manifest.id);
                }
            }
        }
        changed
    }

    /// [`Self::refresh_prepared`] has news of the catalogue to take.
    pub fn catalog_moved(&self) -> bool {
        self.catalog_gen != crate::prepare::catalog_generation()
    }

    /// Fighters that joined the catalogue, and portraits that came, since
    /// the cells were made. Cells only ever append: the picks are indices.
    fn refresh_catalog(&mut self, p: &crate::prepare::Preparer) -> bool {
        let now = crate::prepare::catalog_generation();
        if std::mem::replace(&mut self.catalog_gen, now) == now {
            return false;
        }
        // the open group stays open under its name
        let open = self.universe.map(|u| self.universes.names.get(u).cloned());
        let was = std::mem::replace(&mut self.universes, load_universes(&self.lib));
        self.universe = open.map(|name| {
            let names = &self.universes.names;
            name.and_then(|n| names.iter().position(|x| *x == n))
                .unwrap_or(names.len())
        });
        let had = self.cells.len();
        let at: std::collections::HashMap<String, usize> = self
            .cells
            .iter()
            .enumerate()
            .map(|(i, c)| (c.manifest.id.clone(), i))
            .collect();
        if !with_others(self.mode) {
            for l in p.extras() {
                let known = at.get(&l.0.id).copied();
                // (one here already is `refresh_prepared`'s)
                if known.is_some() && l.2.is_none() {
                    continue;
                }
                let Some(cell) = cell_of(l) else { continue };
                match known {
                    Some(i) => self.cells[i] = cell,
                    None => self.cells.push(cell),
                }
            }
        }
        for (e, st, away) in p.entries(false) {
            let Some(item) = away else {
                continue;
            };
            if crate::panel::hidden(&item.id) {
                continue;
            }
            let mut cell = remote_cell(&item, &st);
            crate::panel::dress(&mut cell.manifest);
            match at.get(&e.id) {
                Some(&i) => self.cells[i] = cell,
                None => self.cells.push(cell),
            }
        }
        for c in &mut self.cells {
            crate::panel::dress(&mut c.manifest);
        }
        // a finished download stays where the player sees it
        if self.cells.len() != had || self.universes != was {
            self.reorder();
        }
        true
    }

    /// The last pick went in: leave for the stage select after a beat.
    fn arm_ready(&mut self) {
        if self.all_picked() && self.mode != Mode::Online {
            self.ready_in = Some(READY_TICKS);
        }
    }

    fn rand(&mut self, n: usize) -> usize {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        if n == 0 { 0 } else { (self.seed as usize) % n }
    }

    /// A player's RANDOM: among the universe on display.
    fn random_shown(&mut self, side: usize) -> Option<usize> {
        let support = self.full(side).then_some(side);
        let extras = self.extras_on();
        let universe = self.universe.filter(|_| !extras);
        // (when none of those can fight now: anyone)
        if self.sifted() != Sift::All {
            let ok = |&i: &usize| {
                !is_broken(&self.cells[i].manifest)
                    && self.cells[i].pending.is_none()
                    && support.is_none_or(|s| !self.taken(s, i))
            };
            let pool: Vec<usize> = self.order.iter().copied().filter(ok).collect();
            if !pool.is_empty() {
                let k = self.rand(pool.len());
                return Some(pool[k]);
            }
        }
        self.random_among(extras, universe, support)
    }

    /// The computer's support.
    fn random_support(&mut self, side: usize) -> Option<usize> {
        self.random_of(None, Some(side))
    }

    /// Two forms of one fighter, or the same one.
    fn kin(&self, a: usize, b: usize) -> bool {
        a == b || (self.card_of.get(a).is_some() && self.card_of.get(a) == self.card_of.get(b))
    }

    /// `cell` fights for `side` already: it cannot be its support too.
    fn taken(&self, side: usize, cell: usize) -> bool {
        self.picks[side].iter().any(|&p| self.kin(p, cell))
    }

    /// `support`: for that side's support, none of its fighters.
    fn random_of(&mut self, universe: Option<usize>, support: Option<usize>) -> Option<usize> {
        self.random_among(false, universe, support)
    }

    /// `extras`: among those kept apart, else none of them.
    fn random_among(
        &mut self,
        extras: bool,
        universe: Option<usize>,
        support: Option<usize>,
    ) -> Option<usize> {
        let free =
            |i: &usize| self.is_extra(*i) == extras && support.is_none_or(|s| !self.taken(s, *i));
        let ok: Vec<usize> = (0..self.cells.len())
            .filter(|&i| {
                universe.is_none_or(|u| u == self.universes.of(&self.cells[i].manifest.id))
            })
            .filter(|&i| !is_broken(&self.cells[i].manifest) && self.cells[i].pending.is_none())
            .filter(free)
            .collect();
        let pool = if ok.is_empty() {
            (0..self.cells.len()).filter(free).collect()
        } else {
            ok
        };
        if pool.is_empty() {
            return None;
        }
        let k = self.rand(pool.len());
        Some(pool[k])
    }

    fn is_extra(&self, cell: usize) -> bool {
        rugen_content::is_extra(&self.cells[cell].manifest.id)
    }

    /// The fighters kept apart are on show, and only them.
    fn extras_on(&self) -> bool {
        self.apart
    }

    /// What is on show is one list, not the universes.
    fn one_list(&self) -> bool {
        self.apart || !self.query.is_empty() || self.sifted() == Sift::Starred
    }

    /// What the fighters are sifted by now: a search looks at all of them.
    fn sifted(&self) -> Sift {
        if self.apart || !self.query.is_empty() {
            Sift::All
        } else {
            self.sift
        }
    }

    fn passes(&self, cell: usize, sift: Sift) -> bool {
        let c = &self.cells[cell];
        match sift {
            Sift::All => true,
            Sift::Starred => self.starred.has(&c.manifest.id),
            Sift::Here => c.remote.is_none(),
        }
    }

    /// Fighters of the list on show, before the search.
    fn total(&self) -> usize {
        let on = self.extras_on();
        let all = 0..self.cells.len();
        all.filter(|&i| self.is_extra(i) == on).count()
    }

    /// What the search line says.
    fn filter_line(&self) -> String {
        if self.query.is_empty() {
            return String::new();
        }
        tf(
            "select.search_query",
            &[("query", &self.query.to_uppercase())],
        )
    }

    /// In the place of the cards: why there are none.
    fn notice(&self) -> &'static str {
        if self.order.is_empty() {
            match self.sifted() {
                Sift::Starred => return t("select.no_favourites"),
                Sift::Here => return t("select.no_downloads"),
                Sift::All => {}
            }
        }
        let none = self.apart && self.total() == 0;
        let c = crate::catalog::get().filter(|_| none);
        c.map_or("", |c| c.extras_notice())
    }

    /// Forms share a card: on shelves with one cursor (a second player has no
    /// button to open them). What a search finds shares one too: the card
    /// shows the form that was found.
    /// (Every favourite has a card of its own.)
    fn stacks(&self) -> bool {
        self.shelved() && !self.dual() && self.sifted() != Sift::Starred
    }

    /// Sort the cells into cards again.
    fn deal(&mut self) {
        // (one kept apart has a card of its own)
        let (apart, usual): (Vec<usize>, Vec<usize>) =
            (0..self.cells.len()).partition(|&i| self.is_extra(i));
        let ids: Vec<(&str, usize)> = usual
            .iter()
            .map(|&i| {
                let id = self.cells[i].manifest.id.as_str();
                (id, self.universes.of(id))
            })
            .collect();
        self.cards = self.variants.cards(&ids);
        for i in self.cards.iter_mut().flatten() {
            *i = usual[*i];
        }
        self.cards.extend(apart.into_iter().map(|i| vec![i]));
        self.card_of = vec![0; self.cells.len()];
        for (k, card) in self.cards.iter().enumerate() {
            for &i in card {
                self.card_of[i] = k;
            }
        }
    }

    /// The fighters on `cell`'s card, the first one in front.
    fn card(&self, cell: usize) -> &[usize] {
        match self.card_of.get(cell) {
            Some(&k) => &self.cards[k],
            None => &[],
        }
    }

    /// The form the card of `cell` shows: the one last looked at, else the
    /// first that is on the device.
    fn front(&self, cell: usize) -> usize {
        let card = self.card(cell);
        let Some(&first) = card.first() else {
            return cell;
        };
        self.form.get(&first).copied().unwrap_or_else(|| {
            let here = |i: &&usize| self.cells[**i].remote.is_none();
            card.iter().find(here).copied().unwrap_or(first)
        })
    }

    /// The card of `cell` shows that form.
    fn turn_card(&mut self, cell: usize) {
        if let Some(&first) = self.card(cell).first() {
            self.form.insert(first, cell);
            if self.stacks() {
                self.lay_out();
            }
        }
    }

    /// Look at `cell`, wherever its card is; the cursor goes there.
    fn show(&mut self, cell: usize) {
        self.turn_card(cell);
        self.hover = Some(cell);
        self.hover_slot[0] = Slot::Char(cell);
        self.refocus = true;
    }

    /// The focus key of the fighter on display, when the cursor has to go
    /// there (its card moved, or another one was put on display).
    pub fn take_refocus(&mut self) -> Option<String> {
        if !std::mem::take(&mut self.refocus) {
            return None;
        }
        if self.sift_open {
            let on = match self.sift {
                Sift::All => "sift_all",
                Sift::Starred => "sift_starred",
                Sift::Here => "sift_here",
            };
            return Some(on.into());
        }
        if self.forms_open {
            let c = self.hover?;
            let k = self.card(c).iter().position(|&i| i == c)?;
            return Some(format!("forms[{k}].form"));
        }
        let i = self.slots.iter().position(|s| *s == self.hover_slot[0])?;
        let r = self.shelves.iter().position(|(_, w)| w.contains(&i))?;
        let c = i - self.shelves[r].1.start;
        Some(format!("rows[{r}].row.rail[{c}].card"))
    }

    fn reorder(&mut self) {
        self.deal();
        let extras = self.extras_on();
        let q = self.query.to_ascii_lowercase();
        let q = if extras {
            crate::catalog::extra_filter(&q)
        } else {
            &q
        };
        let sift = self.sifted();
        let mut order: Vec<usize> = (0..self.cells.len())
            .filter(|&i| {
                if !self.passes(i, sift) {
                    return false;
                }
                if self.is_extra(i) != extras {
                    return false;
                }
                let m = &self.cells[i].manifest;
                let world = self.universes.of(&m.id);
                if q.is_empty() {
                    return extras || self.universe.is_none_or(|u| u == world);
                }
                m.display_name.to_ascii_lowercase().contains(q)
                    || m.id.to_ascii_lowercase().contains(q)
                    || m.author.to_ascii_lowercase().contains(q)
                    || self
                        .universes
                        .names
                        .get(world)
                        .is_some_and(|n| n.to_ascii_lowercase().contains(q))
            })
            .collect();
        // what is on the device first, the catalogue after it
        let away = |i: usize| self.cells[i].remote.is_some();
        let panel = crate::panel::get();
        match self.sort {
            Sort::Universe => order.sort_by_key(|&i| {
                let m = &self.cells[i].manifest;
                (
                    self.universes.of(&m.id),
                    panel.place(&m.id),
                    away(i),
                    m.display_name.to_ascii_lowercase(),
                )
            }),
            Sort::Name => order.sort_by_key(|&i| {
                (
                    away(i),
                    self.cells[i].manifest.display_name.to_ascii_lowercase(),
                )
            }),
            Sort::Author => order.sort_by_key(|&i| {
                (
                    away(i),
                    self.cells[i].manifest.author.to_ascii_lowercase(),
                    self.cells[i].manifest.display_name.to_ascii_lowercase(),
                )
            }),
            Sort::Recent => order.sort_by_key(|&i| {
                (
                    away(i),
                    std::cmp::Reverse(self.cells[i].manifest.verify.as_ref().map_or(0, |v| v.when)),
                )
            }),
        }
        self.order = order;
        self.lay_out();
        // its card may be somewhere else now
        self.refocus = self.shelved();
    }

    /// The theme shows shelves, `fits` cards of each at once: a row that
    /// scrolls sideways per universe. True when that changed the rows.
    pub fn shelve(&mut self, fits: usize) -> bool {
        let fits = fits.max(1);
        let news = self.shelf_fits != fits;
        if news {
            self.shelf_fits = fits;
            self.lay_out();
            self.refocus = true;
        }
        news
    }

    pub fn shelved(&self) -> bool {
        self.shelf_fits > 0
    }

    /// A tap on the marked fighter takes it (while joining cards it ticks).
    pub fn tap_takes(&self) -> bool {
        self.shelved() && self.joining.is_none()
    }

    /// What the focus key `f` is on: a slot of the grid or of a shelf.
    pub fn slot_at(&self, f: &str) -> Option<usize> {
        let number = |s: &str| s.split(']').next()?.parse::<usize>().ok();
        if let Some(rest) = f.strip_prefix("rows[") {
            let (_, card) = rest.split_once(".rail[")?;
            let (_, range) = self.shelves.get(number(rest)?)?;
            return Some(range.start + number(card)?);
        }
        let rest = f.strip_prefix("cells[").or_else(|| f.strip_prefix("grid["));
        number(rest?)
    }

    /// The slots in shelves. Fighters of no known universe, and an order
    /// with no groups, make plain rows that need no sideways scrolling.
    fn shelve_slots(
        &self,
        world_of: &dyn Fn(usize) -> usize,
    ) -> Vec<(String, std::ops::Range<usize>)> {
        if self.shelf_fits == 0 {
            return Vec::new();
        }
        let named = |c: usize| self.universes.names.get(world_of(c));
        let stacks = self.stacks();
        // (a card stands where its first fighter does)
        let named = |c: usize| {
            let first = self.card(c).first().filter(|_| stacks);
            named(first.copied().unwrap_or(c))
        };
        let label = |c: usize| match self.sort {
            _ if self.one_list() => String::new(),
            Sort::Universe => named(c)
                .map_or(t("select.universe_others"), String::as_str)
                .to_uppercase(),
            _ => String::new(),
        };
        let mut rows: Vec<(String, std::ops::Range<usize>)> = Vec::new();
        for (i, slot) in self.slots.iter().enumerate() {
            let (name, plain) = match *slot {
                Slot::Char(c) => {
                    let name = label(c);
                    // (one universe alone fills the screen: all of it at once)
                    let world = self.sort == Sort::Universe
                        && named(c).is_some()
                        && self.universe.is_none();
                    let plain = name.is_empty() || (self.sort == Sort::Universe && !world);
                    (name, plain)
                }
                // the random cell ends the last row, while there is room
                _ => match rows.last_mut() {
                    Some(r) if r.1.len() != self.shelf_fits => {
                        r.1.end = i + 1;
                        continue;
                    }
                    r => (r.map_or(String::new(), |r| r.0.clone()), true),
                },
            };
            match rows.last_mut() {
                Some(r) if r.0 == name && !(plain && r.1.len() >= self.shelf_fits) => {
                    r.1.end = i + 1;
                }
                _ => rows.push((name, i..i + 1)),
            }
        }
        // by name: from which initial to which
        if self.sort == Sort::Name && !self.one_list() {
            for (name, range) in &mut rows {
                let mut of = range.clone().filter_map(|i| match self.slots[i] {
                    Slot::Char(c) => Some(initial(&self.cells[c].manifest.display_name)),
                    _ => None,
                });
                let Some(first) = of.next() else { continue };
                *name = match of.next_back() {
                    Some(last) if last != first => format!("{first}-{last}"),
                    _ => first,
                };
            }
        }
        rows
    }

    fn world_of(&self, cell: usize) -> usize {
        self.universes.of(&self.cells[cell].manifest.id)
    }

    fn lay_out(&mut self) {
        let worlds: Vec<usize> = (0..self.cells.len()).map(|c| self.world_of(c)).collect();
        self.lay_out_by(|c| worlds[c]);
        // a cursor on a form that is behind another now: on that card
        if self.stacks()
            && let Slot::Char(c) = self.hover_slot[0]
            && !self.slots.contains(&Slot::Char(c))
        {
            let kin = |s: &&Slot| matches!(s, Slot::Char(o) if self.kin(*o, c));
            if let Some(&s) = self.slots.iter().find(kin) {
                self.hover_slot[0] = s;
                if let Slot::Char(o) = s {
                    self.hover = Some(o);
                }
            }
        }
    }

    fn lay_out_by(&mut self, world_of: impl Fn(usize) -> usize) {
        let mut slots: Vec<Slot> = if self.stacks() {
            let mut seen = std::collections::HashSet::new();
            let mut heads: Vec<(usize, usize)> = Vec::new();
            for &c in &self.order {
                let first = self.card(c).first().copied().unwrap_or(c);
                if seen.insert(first) {
                    let found = !self.query.is_empty() && !self.form.contains_key(&first);
                    heads.push((first, if found { c } else { self.front(c) }));
                }
            }
            if self.sort == Sort::Universe && self.universe.is_none() {
                // (stable: by name within one)
                heads.sort_by_key(|h| world_of(h.0));
            }
            heads.into_iter().map(|h| Slot::Char(h.1)).collect()
        } else {
            self.order.iter().map(|&c| Slot::Char(c)).collect()
        };
        slots.push(Slot::Random);
        self.slots = slots;
        self.shelves = self.shelve_slots(&world_of);
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// What grid slot `i` holds: a fighter (`cells` index), the random
    /// cell or an empty filler.
    fn slot_of(&self, i: usize) -> Slot {
        self.slots.get(i).copied().unwrap_or(Slot::Empty)
    }

    /// Focus moved onto grid slot `i`: remember what to show on the card.
    pub fn hover_order(&mut self, i: usize) -> bool {
        self.set_hover(0, i)
    }

    /// The second player's focus moved onto grid slot `i`.
    pub fn hover2_order(&mut self, i: usize) -> bool {
        self.set_hover(1, i)
    }

    fn set_hover(&mut self, side: usize, i: usize) -> bool {
        let slot = self.slot_of(i);
        let cell = match slot {
            Slot::Char(c) => Some(c),
            Slot::Random | Slot::Empty => None,
        };
        let (hover, at) = if side == 0 {
            (&mut self.hover, &mut self.hover_slot[0])
        } else {
            (&mut self.hover2, &mut self.hover_slot[1])
        };
        let changed = *hover != cell || *at != slot;
        *hover = cell;
        *at = slot;
        changed
    }

    /// `side` has all the fighters its team brings, and its support.
    fn done(&self, side: usize) -> bool {
        self.full(side) && (!self.asks_support(side) || self.support[side].is_some())
    }

    fn full(&self, side: usize) -> bool {
        self.picks[side].len() >= self.team[side].1
    }

    /// Supports in this mode's fights, or none (`[game] support`).
    pub fn set_supports(&mut self, on: bool) {
        self.supports = on
            && matches!(
                self.mode,
                Mode::Versus
                    | Mode::Watch
                    | Mode::Training
                    | Mode::Arcade
                    | Mode::Survival
                    | Mode::BossRush
                    | Mode::TimeAttack
                    | Mode::Tournament
            );
        self.picking = self.next_picking();
    }

    /// `side` may bring a support: Simul and Tag have partners instead.
    fn has_support(&self, side: usize) -> bool {
        self.supports && matches!(self.team[side].0, TeamMode::Single | TeamMode::Turns)
    }

    /// `side`'s player chooses its support here (the computer's is drawn).
    fn asks_support(&self, side: usize) -> bool {
        self.has_support(side) && self.human[side] && self.chooses[side]
    }

    /// The side choosing its support now.
    fn supporting(&self, side: Option<usize>) -> Option<usize> {
        (0..2).find(|&s| {
            side.is_none_or(|w| w == s) && self.full(s) && self.asks_support(s) && !self.done(s)
        })
    }

    /// `side` brings `cell` as its support, or nobody.
    fn lock_support(&mut self, side: usize, cell: Option<usize>) {
        self.support[side] = Some(cell);
        self.picking = self.next_picking();
        self.arm_ready();
    }

    fn all_picked(&self) -> bool {
        if self.mode == Mode::Online {
            return !self.picks[0].is_empty();
        }
        // LAN: the other player brings their own
        (0..2).all(|s| self.done(s) || (s == 1 && self.mode == Mode::Netplay))
    }

    fn next_picking(&self) -> usize {
        (0..2)
            .find(|&s| self.chooses[s] && !self.done(s))
            .unwrap_or(2)
    }

    /// Sides whose fighters are still to be picked on this screen.
    pub fn open_picks(&self) -> [bool; 2] {
        [0, 1].map(|s| self.chooses[s] && !self.done(s))
    }

    /// VS MODE: the sides the computer plays (the TEAM MODE step's HUMAN /
    /// CPU). A CPU side's fighters are picked by the other cursor, as the
    /// opponent is in TRAINING; the computer plays it at COMPUTER LEVEL.
    pub fn set_cpu(&mut self, cpu: [bool; 2]) {
        if self.mode == Mode::Versus {
            let had = std::mem::replace(&mut self.human, [!cpu[0], !cpu[1]]);
            self.picking = self.next_picking();
            // with one cursor left the forms share their cards again
            if self.human != had {
                self.reorder();
            }
        }
    }

    /// The teams the TEAM MODE step chose (each side's mode and size);
    /// picks beyond a size are dropped. False when teams are not offered
    /// here (only VS MODE and WATCH have them).
    pub fn set_teams(&mut self, teams: [Team; 2]) -> bool {
        if !self.teams_ok {
            return false;
        }
        for (side, t) in teams.into_iter().enumerate() {
            let size = t.1.clamp(1, rugen_sim::team::MAX_MEMBERS);
            self.team[side] = if t.0 == TeamMode::Single {
                (t.0, 1)
            } else {
                (t.0, size.max(2))
            };
            self.picks[side].truncate(self.team[side].1);
            self.colours[side].truncate(self.team[side].1);
            self.colouring[side] = None;
            self.support[side] = None;
        }
        self.picking = self.next_picking();
        self.ready_in = None;
        self.arm_ready();
        true
    }

    /// Online: the team the room asks for.
    pub fn set_online_team(&mut self, team: Team) {
        if self.mode == Mode::Online {
            self.team[0] = (team.0, team.1.max(1));
        }
    }

    /// Team modes can be chosen on this screen.
    pub fn teams_ok(&self) -> bool {
        self.teams_ok
    }

    /// Both humans pick at the same time (each with their own cursor).
    pub fn dual(&self) -> bool {
        self.human[0] && self.human[1]
    }

    /// Back / Esc: take back `side`'s pick (None: the last pick made on this
    /// screen). False when there was nothing to take back (leave the screen).
    pub fn cancel(&mut self, side: Option<usize>) -> bool {
        if std::mem::take(&mut self.sift_open)
            || self.joining.take().is_some()
            || std::mem::take(&mut self.forms_open)
        {
            self.refocus = true;
            return true;
        }
        // back from the colours to the fighters
        if let Some(s) = self.colouring(side.filter(|_| self.dual())) {
            self.colouring[s] = None;
            return true;
        }
        let side = match side {
            // two cursors: each player's back only touches their own pick
            Some(s) if self.dual() => Some(s).filter(|&s| !self.picks[s].is_empty()),
            // one cursor picks everything: back always undoes the last pick
            _ => (0..2)
                .rev()
                .find(|&s| self.chooses[s] && !self.picks[s].is_empty()),
        };
        match side {
            // the support first, then the fighter
            Some(s) if self.support[s].take().is_some() => {
                self.picking = self.next_picking();
                self.ready_in = None;
                true
            }
            Some(s) => {
                self.picks[s].pop();
                self.colours[s].truncate(self.picks[s].len());
                self.picking = self.next_picking();
                self.ready_in = None;
                true
            }
            // nothing of theirs locked: leave
            None => false,
        }
    }

    /// Open with the cursor on fighter `id` (one press away from the pick).
    pub fn light(&mut self, id: &str) {
        if let Some(i) = self.cells.iter().position(|c| c.manifest.id == id) {
            self.show(i);
        }
    }

    /// Picks handed back by the stage select (manifest ids): locked again,
    /// no countdown; one more back changes just that fighter.
    pub fn restore(&mut self, picks: &Picks) {
        for side in 0..2 {
            if self.teams_ok {
                self.team[side] = picks.team[side];
            }
            let ids = &picks.ids[side];
            if ids.is_empty() {
                continue;
            }
            self.picks[side].clear();
            self.colours[side].clear();
            for (k, id) in ids.iter().take(self.team[side].1).enumerate() {
                if let Some(i) = self.cells.iter().position(|c| &c.manifest.id == id) {
                    self.picks[side].push(i);
                    let colour = picks.colours[side].get(k).copied().unwrap_or(0);
                    self.colours[side].push(colour);
                    if side == 0 || !self.dual() {
                        self.hover = Some(i);
                    } else {
                        self.hover2 = Some(i);
                    }
                }
            }
        }
        self.support = [0, 1].map(|s| {
            let id = picks.support[s].as_ref()?;
            let cell = self.cells.iter().position(|c| &c.manifest.id == id);
            // (one that is gone is asked for again)
            (id.is_empty() || cell.is_some()).then_some(cell)
        });
        if let Some(h) = self.hover {
            self.show(h);
        }
        self.picking = self.next_picking();
        self.ready_in = None;
    }

    /// TRAINING: the sparring partner waits for the player's pick. Any input
    /// on the screen (`active`) restarts the wait; after [`PARTNER_IDLE_TICKS`]
    /// without any, the partner is picked: the highlighted fighter, else a
    /// random one (never the player's own).
    pub fn partner_idle_tick(&mut self, active: bool) -> Outcome {
        let waiting = self.mode == Mode::Training
            && self.picking == 1
            && !self.done(1)
            && self.colouring[1].is_none()
            && !self.sift_open;
        if !waiting || active {
            self.partner_idle = 0;
            return Outcome::None;
        }
        self.partner_idle += 1;
        if self.partner_idle < PARTNER_IDLE_TICKS {
            return Outcome::None;
        }
        self.partner_idle = 0;
        let ok: Vec<usize> = (0..self.cells.len())
            .filter(|&i| {
                !is_broken(&self.cells[i].manifest)
                    && self.cells[i].pending.is_none()
                    && !self.picks[0].contains(&i)
            })
            .collect();
        let cell = match self.hover.filter(|h| ok.contains(h)) {
            Some(h) => h,
            None if ok.is_empty() => return Outcome::None,
            None => ok[self.rand(ok.len())],
        };
        self.lock(1, cell, 0);
        Outcome::Refresh
    }

    /// `cell` is `side`'s next fighter, in `colour` (0: none chosen).
    fn lock(&mut self, side: usize, cell: usize, colour: u8) {
        self.colouring[side] = None;
        self.colours[side].resize(self.picks[side].len(), 0);
        self.picks[side].push(cell);
        self.colours[side].push(colour);
        self.picking = self.next_picking();
        self.arm_ready();
    }

    /// RANDOM: `cell` is `side`'s next fighter, or its support.
    fn lock_random(&mut self, side: usize, cell: Option<usize>) {
        match cell {
            Some(_) if self.full(side) => self.lock_support(side, cell),
            Some(c) => self.lock(side, c, 0),
            None => {}
        }
    }

    /// `side` chose the fighter `cell`: its colour comes next, when it has
    /// more than one.
    fn choose(&mut self, side: usize, cell: usize) {
        // (the official server's matches have no colours, the tutorial no
        // opponent to tell apart)
        let asks = !matches!(self.mode, Mode::Online | Mode::Tutorial);
        let c = &self.cells[cell];
        let def = c.manifest.def_path(&c.dir);
        if !asks || c.pending.is_some() || !rugen_formats::vfs::exists(&def) {
            return self.lock(side, cell, 0);
        }
        let reading = match self.looks.get(&cell) {
            Some(l) if l.count < 2 => return self.lock(side, cell, 0),
            Some(_) => None,
            None => {
                let dir = self.looks_dir(cell);
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(read_looks(&def, dir));
                });
                Some(rx)
            }
        };
        self.colouring[side] = Some(Colouring {
            cell,
            colour: 1,
            reading,
        });
        self.first_free(side);
    }

    /// Start on a colour no other copy of the fighter wears.
    fn first_free(&mut self, side: usize) {
        let Some(c) = self.colouring[side].as_ref() else {
            return;
        };
        let count = self.looks.get(&c.cell).map_or(1, |l| l.count);
        let worn: Vec<u8> = (0..2)
            .flat_map(|s| self.picks[s].iter().zip(&self.colours[s]))
            .filter(|(p, _)| **p == c.cell)
            .map(|(_, &n)| n.max(1))
            .collect();
        let free = (1..=count).find(|n| !worn.contains(n)).unwrap_or(1);
        if let Some(c) = self.colouring[side].as_mut() {
            c.colour = free;
        }
    }

    /// The side choosing a colour now: `side` itself, or with one cursor
    /// (`None`) whichever is.
    pub fn colouring(&self, side: Option<usize>) -> Option<usize> {
        (0..2).find(|&s| side.is_none_or(|w| w == s) && self.colouring[s].is_some())
    }

    /// ◀ ▶ while choosing a colour.
    pub fn turn_colour(&mut self, side: usize, by: i32) {
        if let Some(c) = self.colouring[side].as_mut()
            && let Some(l) = self.looks.get(&c.cell)
        {
            let n = i32::from(l.count.max(1));
            c.colour = ((i32::from(c.colour) - 1 + by).rem_euclid(n) + 1) as u8;
        }
    }

    /// CONFIRM while choosing a colour (not before they are read).
    pub fn take_colour(&mut self, side: usize) {
        if let Some(c) = self.colouring[side].take_if(|c| c.reading.is_none()) {
            self.lock(side, c.cell, c.colour);
        }
    }

    /// Colours that have been read; `true` when there is news.
    fn poll_looks(&mut self) -> bool {
        let mut news = false;
        for side in 0..2 {
            let Some(c) = self.colouring[side].as_mut() else {
                continue;
            };
            let looks = match c.reading.as_ref().map(|rx| rx.try_recv()) {
                None | Some(Err(std::sync::mpsc::TryRecvError::Empty)) => continue,
                Some(l) => l.unwrap_or(Looks {
                    dir: PathBuf::new(),
                    count: 0,
                }),
            };
            c.reading = None;
            let (cell, count) = (c.cell, looks.count);
            self.looks.insert(cell, looks);
            if count < 2 {
                self.lock(side, cell, 0);
            } else {
                self.first_free(side);
            }
            news = true;
        }
        news
    }

    /// Everyone picked: count down, then move on. `Go` when it is time.
    pub fn tick(&mut self) -> Outcome {
        if self.poll_looks() | self.poll_bodies() | self.start_support() {
            return Outcome::Refresh;
        }
        let Some(left) = self.ready_in.as_mut() else {
            return Outcome::None;
        };
        *left = left.saturating_sub(1);
        if *left > 0 {
            return Outcome::None;
        }
        self.ready_in = None;
        if self.all_picked() {
            self.go()
        } else {
            Outcome::Refresh
        }
    }

    /// The support comes next: the cursor leaves the fighter just taken, on
    /// a theme that can move it. True when that changed something.
    fn start_support(&mut self) -> bool {
        let now = self.supporting(None).filter(|_| !self.dual());
        let begins = now.is_some() && now != self.was_supporting;
        self.was_supporting = now;
        let Some(side) = now.filter(|_| begins && self.shelved()) else {
            return false;
        };
        let at = self.slots.iter().position(|s| *s == self.hover_slot[0]);
        let at = at.unwrap_or(0);
        let free = (0..self.slots.len())
            .filter_map(|i| match self.slots[i] {
                Slot::Char(c) if !self.taken(side, c) && !is_broken(&self.cells[c].manifest) => {
                    Some((i.abs_diff(at), c))
                }
                _ => None,
            })
            .min();
        if let Some((_, c)) = free {
            self.show(c);
        }
        true
    }

    /// Online: who the opponent card shows.
    pub fn set_foe(&mut self, name: String, fighter: Option<String>) {
        self.foe = (name, fighter);
    }

    /// Online: the opponent card's name and fighter.
    pub fn foe(&self) -> (&String, &Option<String>) {
        (&self.foe.0, &self.foe.1)
    }

    /// Everyone picked: start (VS screen or straight into the fight).
    fn go(&mut self) -> Outcome {
        match self.setup() {
            Some(t) => Outcome::Go(Box::new(t)),
            None => Outcome::Refresh,
        }
    }

    /// Search text from the input widget.
    pub fn set_query(&mut self, q: &str) {
        let q = q.to_ascii_lowercase();
        if self.query != q && !q.is_empty() {
            // (the cards show what is found, not what was looked at before)
            self.form.clear();
        }
        self.query = q;
        let asked = crate::catalog::extra_query(&self.query).is_some();
        self.apart |= asked && !with_others(self.mode);
        if self.apart
            && let Some(c) = crate::catalog::get()
        {
            c.want_extras();
        }
        self.reorder();
    }

    /// `side` picks the `i`th cell of the filtered list (None: whoever is next).
    /// Once everyone has picked, a pick press from either side starts the fight;
    /// a side that already picked keeps its fighter until it backs out.
    fn pick(&mut self, i: usize, side: Option<usize>) -> Outcome {
        if self.all_picked() {
            return self.go();
        }
        let Slot::Char(cell) = self.slot_of(i) else {
            return Outcome::None;
        };
        if self.joining.is_some() {
            self.tick_joined(cell);
            return Outcome::Refresh;
        }
        if is_broken(&self.cells[cell].manifest) {
            return Outcome::None;
        }
        if self.cells[cell].pending.is_some() {
            if self.mode != Mode::Online || self.cells[cell].remote.is_some() {
                if let Some(p) = crate::prepare::get() {
                    p.prioritize(false, &self.cells[cell].manifest.id);
                }
            }
            // matches with another player only bring finished, verified
            // fighters: the first pick downloads, the next one takes it
            if self.mode == Mode::Online
                || (self.mode == Mode::Netplay && self.cells[cell].remote.is_some())
            {
                return Outcome::Refresh;
            }
        }
        if side.is_none_or(|s| s == 0) {
            self.hover = Some(cell);
        }
        let target = match side {
            Some(s) if self.chooses[s] && !self.done(s) => Some(s),
            Some(_) => None,
            None if self.picking < 2 => Some(self.picking),
            None => None,
        };
        if let Some(s) = target.filter(|&s| self.full(s)) {
            // (its card says that this one fights already)
            if !self.taken(s, cell) {
                self.lock_support(s, Some(cell));
            }
        } else if let Some(s) = target {
            // the same fighter again takes the colour, another starts over
            match &self.colouring[s] {
                Some(c) if c.cell == cell => self.take_colour(s),
                _ => self.choose(s, cell),
            }
        }
        // online: one pick (or the team's) and back to the matchup
        if self.mode == Mode::Online && self.full(0) {
            return self.go();
        }
        Outcome::Refresh
    }

    /// Joining: tick a fighter's card, or take the tick off.
    fn tick_joined(&mut self, cell: usize) {
        let Some((to, mut ticked)) = self.joining.take() else {
            return;
        };
        if ticked.iter().any(|&t| self.kin(t, cell)) {
            ticked.retain(|&t| !self.kin(t, cell));
        } else if !self.kin(to, cell) {
            ticked.push(cell);
        }
        self.joining = Some((to, ticked));
    }

    /// The ids on the card of `cell`.
    fn card_ids(&self, cell: usize) -> Vec<String> {
        let id = |&i: &usize| self.cells[i].manifest.id.clone();
        self.card(cell).iter().map(id).collect()
    }

    /// The buttons of the forms: open and close the panel, look at one,
    /// split it off, join others.
    fn forms(&mut self, head: &str, arg: &str) -> Outcome {
        match (head, arg) {
            ("form", _) => {
                let Some(cell) = arg.parse().ok().filter(|&c| c < self.cells.len()) else {
                    return Outcome::None;
                };
                if self.forms_open && self.hover == Some(cell) {
                    // the one on display again takes it
                    self.forms_open = false;
                    self.refocus = true;
                    return self.action("confirm");
                }
                self.colouring[self.picking.min(1)] = None;
                self.show(cell);
            }
            ("forms", "open") => {
                self.colouring[self.picking.min(1)] = None;
                self.forms_open = self.hover.is_some() && self.stacks();
                self.refocus = true;
            }
            ("forms", _) => {
                self.forms_open = false;
                self.refocus = true;
            }
            ("split", _) => {
                let Some(cell) = self.hover else {
                    return Outcome::None;
                };
                let ids = self.card_ids(cell);
                if ids.len() < 2 {
                    return Outcome::None;
                }
                let card: Vec<&str> = ids.iter().map(String::as_str).collect();
                let id = self.cells[cell].manifest.id.clone();
                // the panel goes on with the ones that stay together
                let stay = self.card(cell).iter().copied().find(|&i| i != cell);
                self.variants.split(&id, &card);
                self.deal_again(stay.filter(|_| ids.len() > 2).unwrap_or(cell));
                self.forms_open = ids.len() > 2;
            }
            ("join", "start") => {
                self.joining = self.hover.map(|h| (h, Vec::new()));
                self.forms_open = false;
                self.refocus = true;
            }
            ("join", "done") => {
                let Some((to, ticked)) = self.joining.take() else {
                    return Outcome::None;
                };
                if !ticked.is_empty() {
                    let ids: Vec<String> = std::iter::once(to)
                        .chain(ticked)
                        .flat_map(|c| self.card_ids(c))
                        .collect();
                    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
                    self.variants.join(&ids);
                    self.forms_open = true;
                }
                self.deal_again(to);
            }
            _ => {
                self.joining = None;
                self.refocus = true;
            }
        }
        Outcome::Refresh
    }

    /// The player changed the cards: keep it, and look at `cell`.
    fn deal_again(&mut self, cell: usize) {
        self.variants.save(&self.lib.root);
        self.form.clear();
        self.reorder();
        self.show(cell);
    }

    /// The list changed: the fighter on display stays when it is one of it,
    /// else CONFIRM takes the first one there.
    fn land(&mut self) {
        let there = |s: &Slot| self.shelved() && *s == self.hover_slot[0];
        if self.slots.iter().any(there) {
            return;
        }
        self.hover = self.slots.iter().find_map(|s| match s {
            Slot::Char(c) => Some(*c),
            _ => None,
        });
        self.hover2 = self.hover;
        self.hover_slot = [self.hover.map_or(Slot::Random, Slot::Char); 2];
    }

    /// The window of what to show and in which order: a choice closes it.
    fn sift_by(&mut self, what: &str) -> Outcome {
        self.sift_open = what == "open" && self.joining.is_none();
        self.refocus = true;
        let (sift, sort) = match what {
            "all" => (Some(Sift::All), None),
            "starred" => (Some(Sift::Starred), None),
            "here" => (Some(Sift::Here), None),
            "universe" => (None, Some(Sort::Universe)),
            "name" => (None, Some(Sort::Name)),
            "author" => (None, Some(Sort::Author)),
            "recent" => (None, Some(Sort::Recent)),
            _ => return Outcome::Refresh,
        };
        self.colouring = Default::default();
        if let Some(s) = sift {
            self.sift = s;
            self.universe = None;
            self.query.clear();
            self.apart = false;
            // (the cards show what is kept, not what was looked at before)
            self.form.clear();
        }
        self.sort = sort.unwrap_or(self.sort);
        self.reorder();
        self.land();
        self.refocus = true;
        Outcome::Refresh
    }

    /// The window, its counts, and what its button says.
    fn sift_json(&self) -> Value {
        let of = |s: Sift| {
            (0..self.cells.len())
                .filter(|&i| !self.is_extra(i) && self.passes(i, s))
                .count()
        };
        let now = self.sifted();
        json!({
            "open": self.sift_open,
            "line": match now {
                Sift::All => self.sort_label(),
                Sift::Starred => t("select.favourites"),
                Sift::Here => t("select.downloaded"),
            },
            "on": now != Sift::All,
            "all": now == Sift::All,
            "starred": now == Sift::Starred,
            "here": now == Sift::Here,
            "n_all": of(Sift::All),
            "n_starred": of(Sift::Starred),
            "n_here": of(Sift::Here),
            "universe": self.sort == Sort::Universe,
            "name": self.sort == Sort::Name,
            "author": self.sort == Sort::Author,
            "recent": self.sort == Sort::Recent,
        })
    }

    fn sort_label(&self) -> &'static str {
        t(match self.sort {
            Sort::Universe => "select.sort_universe",
            Sort::Name => "select.sort_name",
            Sort::Author => "select.sort_author",
            Sort::Recent => "select.sort_recent",
        })
    }

    pub fn action(&mut self, a: &str) -> Outcome {
        let (head, arg) = a.split_once(':').unwrap_or((a, ""));
        match head {
            "pick" => match arg.parse::<usize>() {
                Ok(i) => self.pick(i, if self.dual() { Some(0) } else { None }),
                Err(_) => Outcome::None,
            },
            "look" => match arg.parse::<usize>() {
                Ok(i) if self.joining.is_some() => self.pick(i, None),
                Ok(i) => {
                    // a tap on another fighter while choosing a colour
                    let side = self.dual().then_some(0);
                    if let Some(s) = self.colouring(side)
                        && self.slot_of(i)
                            != Slot::Char(self.colouring[s].as_ref().map_or(0, |c| c.cell))
                    {
                        self.colouring[s] = None;
                    }
                    self.set_hover(0, i);
                    Outcome::Refresh
                }
                Err(_) => Outcome::None,
            },
            "pick2" => match arg.parse::<usize>() {
                Ok(i) if self.dual() => self.pick(i, Some(1)),
                _ => Outcome::None,
            },
            "universe" => {
                self.universe = arg.parse().ok();
                self.query.clear();
                self.apart = false;
                self.reorder();
                self.land();
                Outcome::Refresh
            }
            "sift" => self.sift_by(arg),
            // the star of the fighter on display
            "favourite" => {
                if let Some(c) = self.hover {
                    let id = self.cells[c].manifest.id.clone();
                    self.starred.turn(&id, &self.lib.root);
                    if self.sifted() == Sift::Starred {
                        self.reorder();
                        self.land();
                    }
                }
                Outcome::Refresh
            }
            "unpick" => {
                if self.cancel(None) {
                    Outcome::Refresh
                } else {
                    Outcome::None
                }
            }
            "query" => {
                self.set_query(arg);
                Outcome::Refresh
            }
            "colour" => {
                let mut n = arg.split(':').map(str::parse::<i32>);
                if let (Some(Ok(side @ 0..=1)), Some(Ok(by))) = (n.next(), n.next()) {
                    self.turn_colour(side as usize, by);
                }
                Outcome::Refresh
            }
            "form" | "forms" | "split" | "join" => self.forms(head, arg),
            // (nothing is taken while cards are being joined)
            "confirm" | "random" | "nosupport" if self.joining.is_some() => Outcome::None,
            "confirm" => {
                if let Some(s) = self.colouring(None) {
                    self.take_colour(s);
                    Outcome::Refresh
                } else if self.all_picked() {
                    self.go()
                } else if let Some(h) = self.hover {
                    let shown = |s: &Slot| *s == Slot::Char(h);
                    let i = self.slots.iter().position(shown).unwrap_or(0);
                    self.action(&format!("pick:{i}"))
                } else {
                    Outcome::None
                }
            }
            _ if head.starts_with("random") && self.all_picked() => self.go(),
            "random2" => {
                if self.dual() && !self.done(1) {
                    let r = self.random_shown(1);
                    self.lock_random(1, r);
                    self.hover2 = r;
                }
                Outcome::Refresh
            }
            "random" if self.dual() => {
                if !self.done(0) {
                    let r = self.random_shown(0);
                    self.lock_random(0, r);
                    self.hover = r;
                }
                Outcome::Refresh
            }
            "random" => {
                if self.picking < 2 {
                    let r = self.random_shown(self.picking);
                    self.lock_random(self.picking, r);
                    if let Some(c) = r.filter(|_| self.shelved()) {
                        self.show(c);
                    }
                    self.hover = r.or(self.hover);
                }
                Outcome::Refresh
            }
            // the fight goes on without a support
            "nosupport" | "nosupport2" => {
                let side = self.dual().then_some(usize::from(head == "nosupport2"));
                if let Some(s) = self.supporting(side) {
                    self.lock_support(s, None);
                }
                Outcome::Refresh
            }
            // an empty slot: nothing to pick
            "search" | "empty" => Outcome::None,
            "sort" if self.shelved() => self.sift_by("open"),
            "sort" => {
                self.sort = match self.sort {
                    Sort::Universe => Sort::Name,
                    Sort::Name => Sort::Author,
                    Sort::Author => Sort::Recent,
                    Sort::Recent => Sort::Universe,
                };
                self.reorder();
                Outcome::Refresh
            }
            "back" | "title" if matches!(self.mode, Mode::Online | Mode::Netplay) => {
                Outcome::Go(Box::new(Transition::Online))
            }
            "back" | "title" => Outcome::Go(Box::new(Transition::Title)),
            _ => Outcome::None,
        }
    }

    /// ALL, then every universe with a fighter here.
    fn universes_json(&self) -> Vec<Value> {
        let mut count = vec![0usize; self.universes.others() + 1];
        let usual = self.cells.iter();
        for c in usual.filter(|c| !rugen_content::is_extra(&c.manifest.id)) {
            count[self.universes.of(&c.manifest.id)] += 1;
        }
        let shown = self.universe.filter(|_| !self.one_list());
        let row = |label: &str, n: usize, press: String, on: bool| json!({ "label": label, "count": n, "press": press, "on": on, "off": !on });
        let mut out = vec![row(
            t("select.universe_all"),
            count.iter().sum(),
            "universe:all".into(),
            shown.is_none() && !self.apart,
        )];
        if self.apart {
            // (either brings the universes back)
            let name = crate::catalog::EXTRAS_NAME;
            out.push(row(name, self.total(), "universe:all".into(), true));
            return out;
        }
        for (i, &n) in count.iter().enumerate().filter(|(_, n)| **n > 0) {
            let name = self.universes.names.get(i).map(String::as_str);
            out.push(row(
                name.unwrap_or(t("select.universe_others")),
                n,
                format!("universe:{i}"),
                shown == Some(i),
            ));
        }
        out
    }

    fn portrait(&self, side: usize) -> Portrait {
        let c = self.picks[side].first().and_then(|&i| self.cells.get(i));
        let img = c.and_then(|c| {
            let p = c.manifest.portrait_big.as_ref()?;
            let (w, h, rgba) = crate::cardart::read(&c.dir.join(&p.file)).ok()?;
            Some((w, h, rgba, p.axis))
        });
        Portrait::new(
            c.map(|c| c.manifest.display_name.clone())
                .unwrap_or_default(),
            img,
        )
    }

    fn setup(&mut self) -> Option<Transition> {
        if self.mode == Mode::Online {
            // the host picks the stage on its own screen next
            // (a team: a line each, see `matchup::team_ids`)
            let id = |&i: &usize| Some(self.cells.get(i)?.manifest.id.clone());
            let ids: Option<Vec<String>> = self.picks[0].iter().map(id).collect();
            let ids = ids.filter(|ids| !ids.is_empty())?;
            return Some(Transition::OnlineFighter(ids.join("\n")));
        }
        let of_cell = |me: &Self, cell: usize| -> Option<(PathBuf, String)> {
            let c = me.cells.get(cell)?;
            // not ready yet: the versus screen waits for it (crate::prepare)
            if c.pending.is_some() {
                return Some((
                    crate::prepare::pending_path(false, &c.manifest.id),
                    c.manifest.id.clone(),
                ));
            }
            Some((c.manifest.def_path(&c.dir), c.manifest.id.clone()))
        };
        let def = |me: &Self, side: usize, k: usize| of_cell(me, *me.picks[side].get(k)?);
        let (p1, id1) = def(self, 0, 0)?;
        let (p2, id2) = match def(self, 1, 0) {
            None if self.mode == Mode::Netplay => (p1.clone(), id1.clone()),
            p2 => p2?,
        };
        // a team on either side: the partners after the first picks
        let supports = [0, 1].map(|side| {
            let cell = if self.asks_support(side) {
                self.support[side].flatten()
            } else if self.has_support(side) && self.mode != Mode::Training {
                self.random_support(side)
            } else {
                None
            };
            Some(of_cell(self, cell?)?.0)
        });
        let some = supports.iter().any(Option::is_some);
        let teams = (some || self.team.iter().any(|t| t.0 != TeamMode::Single)).then(|| {
            let mut t = crate::play::TeamSetup {
                mode: self.team.map(|t| t.0),
                supports,
                quick_supports: some && self.mode == Mode::Training,
                ..Default::default()
            };
            for side in 0..2 {
                for k in 1..self.picks[side].len() {
                    if let Some((path, id)) = def(self, side, k) {
                        t.partners[side].push(path);
                        t.ids[side].push(id);
                    }
                }
            }
            t
        });
        // arcade ladders: the ladder decides (a random first stage), no stage select
        let stage = if self.mode.is_ladder() {
            self.arcade_stage()
        } else {
            None
        };
        let ai = |human: bool, lvl: i32| if human { 0 } else { lvl };
        let tutorial = self.mode == Mode::Tutorial;
        let mut picked = crate::play::Colours::default();
        for (to, from) in picked.iter_mut().zip(&self.colours) {
            to.iter_mut().zip(from).for_each(|(to, &c)| *to = c);
        }
        let setup = FightSetup {
            sim: crate::play::SimRules {
                picked: (picked != crate::play::Colours::default()).then_some(picked),
                depth: self.mode == Mode::Depth,
                free: matches!(self.mode, Mode::Free | Mode::FreeArcade | Mode::FreeWatch),
                brawl: matches!(
                    self.mode,
                    Mode::Brawl | Mode::BrawlArcade | Mode::BrawlWatch
                ),
                ..Default::default()
            },
            life: None,
            p1: p1.clone(),
            p2: if tutorial { p1 } else { p2 },
            stage,
            ai: match self.mode {
                Mode::Training | Mode::Tutorial | Mode::Debugger => [0, 0],
                _ => [
                    ai(self.human[0], self.ai_level),
                    ai(self.human[1], self.ai_level),
                ],
            },
            net: None,
            tutorial,
            ids: [id1.clone(), if tutorial { id1 } else { id2 }],
            mode: Some(self.mode),
            fighter_size: None,
            arena_ai: None,
            round_time: None,
            teams,
            run: None,
            seed: None,
        };
        if tutorial {
            let mut setup = setup;
            setup.stage = self.lib.default_stage();
            return Some(Transition::Fight(setup));
        }
        let portraits = [self.portrait(0), self.portrait(1)];
        if self.mode.is_ladder() {
            return Some(Transition::Versus(setup, portraits));
        }
        let name = |me: &Self, s: usize| {
            if s == 1 && me.mode == Mode::Netplay {
                return t("select.opponent").to_string();
            }
            me.picks[s]
                .first()
                .and_then(|&i| me.cells.get(i))
                .map(|c| c.manifest.display_name.clone())
                .unwrap_or_default()
        };
        let picks = Picks {
            ids: [0, 1].map(|s| {
                self.picks[s]
                    .iter()
                    .filter_map(|&i| self.cells.get(i))
                    .map(|c| c.manifest.id.clone())
                    .collect()
            }),
            team: self.team,
            colours: self.colours.clone(),
            support: self.support.map(|s| {
                let id = |c: usize| self.cells.get(c).map(|c| c.manifest.id.clone());
                s.map(|c| c.and_then(id).unwrap_or_default())
            }),
        };
        Some(Transition::StageSelect(Box::new(StagePlan {
            mode: self.mode,
            list: self.mode,
            names: [name(self, 0), name(self, 1)],
            picks,
            setup,
            portraits,
            online: None,
        })))
    }

    /// Arcade's first stage: any installed one (only that one is prepared).
    fn arcade_stage(&mut self) -> Option<PathBuf> {
        if let Some(floor) = self.mode.floor() {
            let all = crate::challenge::floor_stages(&self.lib, floor);
            let k = self.rand(all.len());
            return all.get(k).cloned().or_else(|| self.lib.default_stage());
        }
        if self.mode.avoids_arenas() {
            // Arcade and CHALLENGE runs: any stage but the arenas
            let all = crate::challenge::fight_stages(&self.lib);
            let k = self.rand(all.len());
            return all.get(k).cloned().or_else(|| self.lib.default_stage());
        }
        let all = self.lib.stages();
        let pick = (!all.is_empty()).then(|| self.rand(all.len()));
        pick.and_then(|i| all.get(i))
            .and_then(|e| self.lib.prepare_stage(e).ok())
            .map(|(d, m)| m.def_path(&d))
            .or_else(|| self.lib.default_stage())
    }

    fn cell_json(&self, order_i: usize, cell: usize) -> Value {
        let c = &self.cells[cell];
        let (badge, _) = verdict_of(&c.manifest);
        let thumb = c
            .manifest
            .portrait_small
            .as_ref()
            .map(|p| c.dir.join(&p.file).display().to_string())
            .unwrap_or_default();
        json!({
            "index": order_i,
            "id": c.manifest.id,
            "name": c.manifest.display_name,
            "thumb": thumb,
            "badge": badge,
            "broken": is_broken(&c.manifest),
            "p1": self.picks[0].contains(&cell),
            "p2": self.picks[1].contains(&cell),
            "hover": self.hover == Some(cell),
        })
    }

    /// The select grid: one cell per filtered character, a random cell, then
    /// empty fillers up to a whole page of `page` cells.
    fn grid_json(&self) -> Vec<Value> {
        let empty = |i: usize| {
            json!({
                "index": i, "kind": "empty", "press": "empty", "name": "",
                "face": "", "has_face": false, "warn": false, "broken": false,
            })
        };
        let panel = crate::panel::get();
        let now = rugen_fair::trust::now();
        let week = crate::events::week(&panel, now);
        let mut grid: Vec<Value> = self
            .slots
            .iter()
            .enumerate()
            .map(|(i, &slot)| {
                let c = match slot {
                    Slot::Char(c) => c,
                    Slot::Empty => return empty(i),
                    Slot::Random => {
                        return json!({
                            "index": i, "kind": "random", "press": "random", "name": "RANDOM",
                            "face": "", "has_face": false, "warn": false, "broken": false,
                        });
                    }
                };
                let mut v = self.cell_json(i, c);
                let m = &self.cells[c].manifest;
                let face = m
                    .portrait_big
                    .as_ref()
                    .or(m.portrait_small.as_ref())
                    .map(|p| self.cells[c].dir.join(&p.file).display().to_string())
                    .unwrap_or_default();
                v["face"] = Value::from(face.clone());
                v["has_face"] = Value::from(!face.is_empty());
                v["face_ok"] = Value::from(!face.is_empty() && !is_broken(m));
                v["face_grey"] = Value::from(!face.is_empty() && is_broken(m));
                let pending = self.cells[c].pending;
                let away = self.cells[c].remote.is_some();
                let waits = away && pending.is_none_or(|p| p <= 0.0);
                v["remote"] = Value::from(waits);
                // a download shows over its portrait, a conversion its initial
                v["initials"] = Value::from(pending.is_some() && !away);
                v["no_face"] = Value::from(away && face.is_empty());
                v["preparing"] = Value::from(pending.is_some() && !waits);
                v["progress"] = Value::from(pending.unwrap_or(1.0));
                v["initial"] = Value::from(initial(&m.display_name));
                v["warn"] = Value::from(m.verify.as_ref().is_some_and(|v| v.verdict == "warn"));
                // a tap only shows the fighter; CONFIRM (action "confirm") picks it
                v["press"] = Value::from(format!("look:{i}"));
                v["kind"] = Value::from(if is_broken(m) { "broken" } else { "char" });
                v["fighter"] = Value::from(true);
                let said = panel.fighter(&m.id);
                v["paused"] = Value::from(crate::panel::is_paused(m));
                v["bad"] = Value::from(is_broken(m) && !crate::panel::is_paused(m));
                // (one mark at a time)
                let event = crate::events::takes_part(&panel, &m.id, now);
                let star = !event
                    && (said.is_some_and(|f| f.star)
                        || week == Some(crate::panel::id_key(&m.id).as_str()));
                v["event"] = Value::from(event);
                v["fav"] = Value::from(self.passes(c, Sift::Starred));
                v["star"] = Value::from(star);
                v["new"] = Value::from(!event && !star && said.is_some_and(|f| f.new));
                v["name_up"] = Value::from(m.display_name.to_uppercase());
                // the side choosing its support has this one already
                // (both do: only what neither may bring)
                let one = self.supporting(None).filter(|_| !self.dual());
                let mut sides = (0..2).filter(|&s| match one {
                    Some(o) => s == o,
                    None => self.supporting(Some(s)).is_some(),
                });
                let first = sides.next();
                let taken =
                    first.is_some_and(|s| self.taken(s, c)) && sides.all(|s| self.taken(s, c));
                v["taken"] = Value::from(taken);
                let ticked = |(_, t): &(usize, Vec<usize>)| t.iter().any(|&t| self.kin(t, c));
                v["ticked"] = Value::from(self.joining.as_ref().is_some_and(ticked));
                if self.stacks() && self.card(c).len() > 1 {
                    v["stacked"] = Value::from(true);
                    v["forms"] = Value::from(format!("×{}", self.card(c).len()));
                    for (side, k) in ["p1", "p2"].into_iter().enumerate() {
                        v[k] = Value::from(self.taken(side, c));
                    }
                }
                v
            })
            .collect();
        // going without a support, in reach of a pad's cursor
        if self.supporting(None).is_some() {
            grid.push(json!({
                "index": grid.len(), "kind": "empty", "press": "nosupport", "name": "",
                "face": "", "has_face": false, "warn": false, "broken": false,
                "initial": "X", "initials": true,
            }));
        }
        let total = grid.len().div_ceil(self.page).max(1) * self.page;
        while grid.len() < total {
            grid.push(empty(grid.len()));
        }
        grid
    }

    /// The shelves: a row per group, its cards in it.
    fn rows_json(&self) -> Vec<Value> {
        let mut cells = self.grid_json();
        cells.truncate(self.slots.len() + usize::from(self.supporting(None).is_some()));
        let last = self.shelves.len().saturating_sub(1);
        let mut seen: Option<&str> = None;
        let mut rows = Vec::with_capacity(self.shelves.len());
        for (k, (name, range)) in self.shelves.iter().enumerate() {
            let (from, mut to) = (range.start, range.end);
            // going without a support comes after the random cell
            if k == last {
                to = cells.len();
            }
            // (a group on several rows is named on its first)
            let again = seen == Some(name.as_str());
            seen = Some(name);
            let of = self.shelves.iter().filter(|s| s.0 == *name).map(|s| &s.1);
            let fighters = |i: &usize| matches!(self.slots[*i], Slot::Char(_));
            let count = of.flat_map(|r| r.clone()).filter(fighters).count();
            // a tap on the name: that universe alone, or all of them again
            let press = match self.slots[from] {
                Slot::Char(_) if self.sort != Sort::Universe || name.is_empty() => String::new(),
                Slot::Char(_) if self.universe.is_some() => "universe:all".into(),
                Slot::Char(c) => {
                    let first = self.card(c).first().filter(|_| self.stacks());
                    format!("universe:{}", self.world_of(*first.unwrap_or(&c)))
                }
                _ => String::new(),
            };
            rows.push(json!({
                "press": press,
                "world": if again { "" } else { name.as_str() },
                "named": !again && !name.is_empty(),
                "count": count,
                "cells": cells[from.min(to)..to],
            }));
        }
        rows
    }

    /// The forms of the fighter on display, for the strip beside it and the
    /// panel.
    fn forms_json(&self) -> Value {
        let on = self.hover.filter(|_| !self.dual() && self.shelved());
        let Some(cell) = on else {
            return json!({"open": false, "strip": false, "can": false, "cells": []});
        };
        let card = self.card(cell);
        let name = |c: usize| self.cells[c].manifest.display_name.to_uppercase();
        let cells: Vec<Value> = card
            .iter()
            .map(|&c| {
                let RosterCell { dir, manifest, .. } = &self.cells[c];
                let of = |p: &Option<rugen_content::PortraitInfo>| {
                    p.as_ref().map(|p| dir.join(&p.file).display().to_string())
                };
                let face = of(&manifest.portrait_small).or_else(|| of(&manifest.portrait_big));
                let body = self.figure(c);
                let whole = body.is_some();
                let plate = self.is_plate(c);
                json!({
                    "name_up": name(c),
                    "initial": initial(&manifest.display_name),
                    "face": face.clone().unwrap_or_default(),
                    "has_face": face.is_some(),
                    "no_face": face.is_none(),
                    "body": body.map(|b| b.display().to_string()).unwrap_or_default(),
                    "whole": whole,
                    "plate": whole && plate,
                    "cutout": whole && !plate,
                    "part": !whole && face.is_some(),
                    "on": c == cell,
                    "remote": self.cells[c].remote.is_some(),
                    "press": format!("form:{c}"),
                })
            })
            .collect();
        let many = card.len() > 1;
        let picking = self.joining.is_none() && self.picking < 2;
        json!({
            "open": self.forms_open,
            "strip": many && picking && !self.forms_open && self.stacks(),
            "can": picking && self.supporting(None).is_none() && self.stacks(),
            "many": many,
            "name": card.first().map_or(String::new(), |&c| name(c)),
            "count": tf("select.n_variants", &[("n", &card.len())]),
            "cells": cells,
        })
    }

    /// Joining: whose card takes how many.
    fn join_json(&self) -> Value {
        let Some((to, ticked)) = &self.joining else {
            return json!({"on": false});
        };
        let name = self.cells[*to].manifest.display_name.to_uppercase();
        json!({
            "on": true,
            "line": tf("select.join_with", &[("name", &name)]),
            "done": tf("select.join_n", &[("n", &ticked.len())]),
            "some": !ticked.is_empty(),
        })
    }

    /// Whose colour the step on now wears, one at a time: `p1`, `p2`, both
    /// cursors at once (`duo`) or a side filling a `team`. `none` when nobody
    /// picks a fighter (all chosen, a support, cards being joined).
    fn mark_json(&self, lead: Option<usize>) -> Value {
        let on = !self.all_picked() && self.supporting(None).is_none() && self.joining.is_none();
        let teams = |s: usize| self.team[s].0 != TeamMode::Single;
        let team = on && lead.map_or(teams(0) || teams(1), teams);
        let p1 = on && !team && lead == Some(0);
        let p2 = on && !team && lead == Some(1);
        let duo = on && !team && lead.is_none();
        json!({
            "p1": p1,
            "p2": p2,
            "duo": duo,
            "team": team,
            "one_team": team && lead.is_some(),
            "red": p1 || duo,
            "none": !on && self.supporting(None).is_none() && self.joining.is_none(),
        })
    }

    /// The support being chosen, on a theme with one fighter large: whose it
    /// is, and the fighter it helps.
    fn help_json(&self) -> Value {
        let side = self.supporting(None);
        let mate = side.and_then(|s| self.picks[s].first()).copied();
        let mut v = json!({
            "on": side.is_some() && self.joining.is_none(),
            "one": side.is_some() && !self.dual(),
            "side": side.map_or(String::new(), |s| format!("P{}", s + 1)),
        });
        if let Some(c) = mate {
            let RosterCell { dir, manifest, .. } = &self.cells[c];
            let face = manifest.portrait_small.as_ref();
            let face = face.or(manifest.portrait_big.as_ref());
            v["name_up"] = Value::from(manifest.display_name.to_uppercase());
            v["face"] = Value::from(
                face.map_or(String::new(), |p| dir.join(&p.file).display().to_string()),
            );
            let body = self.figure(c);
            v["body"] = Value::from(body.map_or(String::new(), |b| b.display().to_string()));
            let whole = v["body"] != "";
            let plate = self.is_plate(c);
            v["whole"] = Value::from(whole);
            v["plate"] = Value::from(whole && plate);
            v["cutout"] = Value::from(whole && !plate);
        }
        v
    }

    /// Where the leading cursor is: its row of how many, the row's name and
    /// its place in the row.
    fn place_json(&self, side: usize) -> Value {
        let slot = self.hover_slot[usize::from(side == 1 && self.dual())];
        let i = self.slots.iter().position(|s| *s == slot).unwrap_or(0);
        let Some(r) = self.shelves.iter().position(|(_, w)| w.contains(&i)) else {
            return json!({"row": "", "world": "", "at": ""});
        };
        let (name, range) = &self.shelves[r];
        json!({
            "row": format!("{:02} / {:02}", r + 1, self.shelves.len()),
            "world": name,
            "at": format!("{:03} / {:03}", i - range.start + 1, range.len()),
        })
    }

    /// The large picture of a fighter: its own art or select portrait, as its
    /// author drew it. The standing sprite only when it brings neither.
    fn figure(&self, cell: usize) -> Option<PathBuf> {
        let c = self.cells.get(cell)?;
        drawn(&c.manifest)
            .map(|f| c.dir.join(f))
            .or_else(|| self.bodies.get(&cell).cloned().flatten())
    }

    /// Its large picture has a background of its own.
    fn is_plate(&self, cell: usize) -> bool {
        self.shelved()
            && self.cells.get(cell).is_some_and(|c| {
                drawn(&c.manifest).is_some_and(|f| crate::cardart::is_plate(&c.dir.join(f)))
            })
    }

    /// Fighters with no portrait: read the standing sprite of the one a
    /// cursor rests on. True when one came.
    fn poll_bodies(&mut self) -> bool {
        // (ticks a cursor stays before its fighter's sprites are opened)
        const REST: u32 = 8;
        if self.shelf_fits == 0 {
            return false;
        }
        let mut news = false;
        if let Some((cell, rx)) = &self.body_job {
            match rx.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                got => {
                    self.bodies.insert(*cell, got.ok().flatten());
                    self.body_job = None;
                    news = true;
                }
            }
        }
        let on = [self.hover, if self.dual() { self.hover2 } else { None }];
        for (rest, now) in self.resting.iter_mut().zip(on) {
            if rest.0 == now {
                rest.1 = rest.1.saturating_add(1);
            } else {
                *rest = (now, 0);
            }
        }
        let picked = self.picks.iter().flat_map(|p| p.first().copied());
        let rested = self.resting.iter().filter(|r| r.1 >= REST);
        let forms = self.hover.filter(|_| self.forms_open);
        let forms = forms.map_or(&[][..], |h| self.card(h)).iter().copied();
        let want = rested
            .filter_map(|r| r.0)
            .chain(picked)
            .chain(forms)
            .find(|c| {
                let cell = &self.cells[*c];
                !self.bodies.contains_key(c)
                    && cell.pending.is_none()
                    && drawn(&cell.manifest).is_none()
            });
        if self.body_job.is_none()
            && let Some(cell) = want
        {
            let dir = self.looks_dir(cell);
            let c = &self.cells[cell];
            let def = c.manifest.def_path(&c.dir);
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let file = dir.join("stand.png");
                let there = file.exists()
                    || rugen_content::standing_look(&def, &dir).unwrap_or_else(|e| {
                        log::warn!("{}: standing: {e}", def.display());
                        false
                    });
                let _ = tx.send(there.then_some(file));
            });
            self.body_job = Some((cell, rx));
        }
        news
    }

    /// The pictures read of the fighter `cell`, by version of it.
    fn looks_dir(&self, cell: usize) -> PathBuf {
        let m = &self.cells[cell].manifest;
        let of = m.fingerprint.as_ref().unwrap_or(&m.source_hash);
        let key: String = format!("{}-{of}", m.id)
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        self.lib.cache_dir().join("colours").join(key)
    }

    /// A player's card: their pick, else what their cursor is on. With a
    /// team mode on, the team panel takes the facts' place (`facts_*` are
    /// the facts' flags, false then).
    fn card_json(&self, side: usize, profile: &Profile) -> Value {
        let mut v = self.card_json_inner(side, profile);
        let team = v["team_on"] == json!(true);
        for (out, flag) in [
            ("facts", "present"),
            ("facts_blank", "blank"),
            ("facts_ok", "ok"),
            ("facts_bad", "bad"),
            ("facts_picked", "picked"),
            ("facts_cpu", "cpu"),
            ("slab_big", "name_big"),
            ("slab_small", "name_small"),
        ] {
            let on = v[flag] == json!(true);
            v[out] = Value::from(on && !team);
        }
        // choosing the colour: it takes the place of the facts and the team
        v["colour"] = Value::from(false);
        if let Some(c) = &self.colouring[side] {
            for off in [
                "facts",
                "facts_ok",
                "facts_bad",
                "facts_picked",
                "facts_cpu",
                "team_on",
            ] {
                v[off] = Value::from(false);
            }
            v["colour"] = Value::from(true);
            let count = self.looks.get(&c.cell).map(|l| l.count);
            v["colour_n"] =
                Value::from(count.map_or("...".into(), |n| format!("{} / {n}", c.colour)));
        }
        v
    }

    fn card_json_inner(&self, side: usize, profile: &Profile) -> Value {
        // one cursor picks every side; two cursors each fill their own card
        let (hover, slot) = if self.dual() && side == 1 {
            (self.hover2, self.hover_slot[1])
        } else {
            (self.hover, self.hover_slot[0])
        };
        let cursor = if self.dual() {
            true
        } else {
            self.picking == side
        };
        // a side still picking shows what its cursor is on, else its first pick
        let picking = cursor && !self.done(side);
        let colouring = self.colouring[side].as_ref();
        let picking = picking && colouring.is_none();
        let cell = if let Some(c) = colouring {
            Some(c.cell)
        } else if picking {
            hover
        } else {
            self.picks[side].first().copied()
        };
        let mut v = self.char_json(cell, profile);
        // a cursor on an empty slot / the random cell: a blank card
        let blank = match (picking, slot) {
            (true, Slot::Empty) if self.supporting(Some(side)).is_some() => t("select.no_support"),
            (true, Slot::Empty) => "NO FIGHTER",
            (true, Slot::Random) => "RANDOM",
            _ => "",
        };
        self.team_json(side, picking, &mut v);
        v["blank"] = Value::from(!blank.is_empty());
        v["blank_text"] = Value::from(blank);
        let Some(c) = cell.and_then(|i| self.cells.get(i)) else {
            let online_foe = matches!(self.mode, Mode::Online | Mode::Netplay) && side == 1;
            v["status"] = Value::from(if self.human[side] {
                String::new()
            } else if online_foe {
                // their fighter once they picked, else a waiting line
                match &self.foe.1 {
                    Some(f) => tf("select.brings", &[("fighter", &f)]),
                    None => t("select.they_are_picking").to_string(),
                }
            } else {
                t("common.cpu").to_string()
            });
            if online_foe {
                let name = if self.foe.0.is_empty() {
                    t("select.opponent").to_string()
                } else {
                    self.foe.0.to_uppercase()
                };
                let long = name.chars().count() > 12;
                v["name_up"] = Value::from(name);
                v["name_big"] = Value::from(!long);
                v["name_small"] = Value::from(long);
                v["ok"] = Value::from(true);
                v["bad"] = Value::from(false);
            }
            v["picked"] = Value::from(false);
            v["cpu"] = Value::from(!self.human[side] && !online_foe);
            v["portrait"] = Value::from("");
            return v;
        };
        let m = &c.manifest;
        let portrait = drawn(m)
            .map(|f| c.dir.join(f).display().to_string())
            .unwrap_or_default();
        let (status, ok) = match m.verify.as_ref() {
            Some(v) if v.verdict == "verified" => (t("select.verified_ok").to_string(), true),
            Some(v) if v.verdict == "warn" => (
                format!(
                    "⚠ {}",
                    tn(v.issues.len(), "select.known_issue", "select.known_issues")
                ),
                false,
            ),
            Some(v) if v.verdict == "broken" => (t("select.broken_warn").to_string(), false),
            _ => match c.pending {
                Some(p) if c.remote.is_some() && p <= 0.0 => (
                    tf(
                        "catalog.tap_to_get",
                        &[("size", &crate::catalog::size(c.remote.unwrap_or(0)))],
                    ),
                    true,
                ),
                Some(p) if c.remote.is_some() => (
                    tf(
                        "catalog.getting_pct",
                        &[("pct", &(libm::roundf(p * 100.0) as i32))],
                    ),
                    true,
                ),
                Some(p) => (
                    tf(
                        "select.preparing_pct",
                        &[("pct", &(libm::roundf(p * 100.0) as i32))],
                    ),
                    true,
                ),
                None => (t("select.not_checked").to_string(), true),
            },
        };
        // its support, once chosen
        let (status, ok) = match self.support[side].flatten().and_then(|c| self.cells.get(c)) {
            Some(s) => {
                let name = s.manifest.display_name.to_uppercase();
                (tf("fight.support_is", &[("name", &name)]), true)
            }
            None => (status, ok),
        };
        // the official blocklist wins: this fighter is refused online everywhere
        let (status, ok) = match official_block(m) {
            Some(why) => (tf("select.official_block", &[("why", &why)]), false),
            None => (status, ok),
        };
        // it fights already: another one has to help it
        let (status, ok) = match cell {
            Some(c) if picking && self.full(side) && self.taken(side, c) => {
                (t("select.taken_help").to_string(), false)
            }
            _ => (status, ok),
        };
        v["helping"] = Value::from(picking && self.full(side));
        let st = profile.chars.get(&m.id);
        let (plays, wins) = st.map_or((0, 0), |s| (s.plays, s.wins));
        // while a colour is being chosen: the fighter wearing it (a portrait
        // has only its own colours)
        let look = colouring
            .zip(cell.and_then(|i| self.looks.get(&i)))
            .map(|(c, l)| l.dir.join(format!("{}.png", c.colour)))
            .map(|p| p.display().to_string());
        // for a theme that shows one fighter as tall as the screen
        let body = look.clone().or_else(|| {
            let b = self.figure(cell?)?;
            Some(b.display().to_string())
        });
        let waits = body.is_none()
            && self.shelf_fits > 0
            && c.pending.is_none()
            && cell.is_some_and(|i| !self.bodies.contains_key(&i));
        // one that fills its rectangle is drawn on the theme's slant
        let plate = look.is_none() && cell.is_some_and(|i| self.is_plate(i));
        v["plate"] = Value::from(!waits && plate);
        v["cutout"] = Value::from(!waits && !plate);
        v["body_waits"] = Value::from(waits);
        v["body_shows"] = Value::from(!waits);
        v["body"] = Value::from(body.unwrap_or_else(|| portrait.clone()));
        v["portrait"] = Value::from(look.unwrap_or(portrait));
        v["name_up"] = Value::from(m.display_name.to_uppercase());
        // long names drop a size so they stay on the card
        let long = m.display_name.chars().count() > 12;
        v["name_big"] = Value::from(!long);
        v["name_small"] = Value::from(long);
        v["status"] = Value::from(status);
        v["ok"] = Value::from(ok);
        v["bad"] = Value::from(!ok);
        v["record"] = Value::from(format!(
            "{} · {}",
            tn(plays as usize, "select.play", "select.plays"),
            tn(wins as usize, "select.win", "select.wins")
        ));
        v["picked"] = Value::from(self.done(side));
        v["cpu"] = Value::from(!self.human[side] && self.mode != Mode::Netplay);
        v
    }

    /// The team panel of a card (shown instead of the facts while a team
    /// mode is on): the mode and size segments, a row per fighter.
    fn team_json(&self, side: usize, picking: bool, v: &mut Value) {
        let (mode, size) = self.team[side];
        let on = mode != TeamMode::Single;
        let modes: Vec<Value> = TeamMode::ALL
            .into_iter()
            .map(|m| json!({ "label": m.as_str().to_uppercase(), "on": m == mode, "off": m != mode }))
            .collect();
        let sizes: Vec<Value> = (2..=rugen_sim::team::MAX_MEMBERS)
            .map(|n| json!({ "label": n.to_string(), "on": n == size, "off": n != size }))
            .collect();
        let mut slots = Vec::new();
        for k in 0..size {
            let c = self.picks[side].get(k).and_then(|&i| self.cells.get(i));
            let next = k == self.picks[side].len() && picking;
            let face = c
                .and_then(|c| {
                    let m = &c.manifest;
                    let p = m.portrait_small.as_ref().or(m.portrait_big.as_ref())?;
                    Some(c.dir.join(&p.file).display().to_string())
                })
                .unwrap_or_default();
            slots.push(json!({
                "label": match c {
                    Some(c) => format!("{} · {}", k + 1, c.manifest.display_name.to_uppercase()),
                    None if next => tf("select.n_picking", &[("n", &(k + 1))]),
                    None => format!("{}", k + 1),
                },
                "picked": c.is_some(),
                "face": face,
                "has_face": c.is_some() && !face.is_empty(),
                "next": next,
                "empty": c.is_none() && !next,
            }));
        }
        v["team_on"] = Value::from(on);
        v["team_off"] = Value::from(!on);
        v["modes"] = Value::from(modes);
        v["sizes"] = Value::from(sizes);
        v["slots"] = Value::from(slots);
        v["team_hint"] = Value::from(match mode {
            TeamMode::Single => "",
            TeamMode::Turns => "TURNS: THE WINNER STAYS AND KEEPS ITS LIFE",
            TeamMode::Simul => "SIMUL: PARTNERS FIGHT SIDE BY SIDE",
            TeamMode::Tag => "TAG: SWAP PARTNERS MID-FIGHT WITH TAG",
        });
    }

    fn char_json(&self, cell: Option<usize>, profile: &Profile) -> Value {
        let Some(c) = cell.and_then(|i| self.cells.get(i)) else {
            return json!({
                "name": "", "author": "", "art": "", "verdict": "",
                "badge": "", "stats": "", "present": false
            });
        };
        let (badge, verdict) = verdict_of(&c.manifest);
        let art = c
            .manifest
            .art
            .as_deref()
            .or(c.manifest.portrait_big.as_ref().map(|p| p.file.as_str()))
            .map(|f| c.dir.join(f).display().to_string())
            .unwrap_or_default();
        let st = profile.chars.get(&c.manifest.id);
        let (plays, wins) = st.map_or((0, 0), |s| (s.plays, s.wins));
        let author = if c.manifest.author.is_empty() {
            t("select.unknown").to_string()
        } else {
            c.manifest.author.to_uppercase()
        };
        json!({
            "name": c.manifest.display_name,
            "author": author,
            "art": art,
            "verdict": verdict,
            "badge": badge,
            "stats": format!(
                "{}   {}",
                tn(plays as usize, "select.play", "select.plays"),
                tn(wins as usize, "select.win", "select.wins")
            ),
            "present": true,
        })
    }

    pub fn data(&self, profile: &Profile, room: &str) -> Value {
        let cells: Vec<Value> = self
            .order
            .iter()
            .enumerate()
            .map(|(i, &c)| self.cell_json(i, c))
            .collect();
        let title = self.mode.label();
        let next = if self.mode.is_ladder() {
            t("select.confirm_to_fight")
        } else {
            t("select.confirm_for_the_stage")
        };
        let prompt = if self.mode == Mode::Online {
            t("select.bring_your_fighter").to_string()
        } else if let (Some(s), false) = (self.colouring(None), self.dual()) {
            tf("select.pn_choose_the_colour", &[("p", &(s + 1))])
        } else if let Some(s) = self
            .supporting(None)
            .filter(|&s| self.dual() || s == self.picking)
        {
            tf("select.pn_choose_the_support", &[("p", &(s + 1))])
        } else if self.all_picked() && self.ready_in.is_some() {
            t("select.ready").to_string()
        } else if self.all_picked() {
            tf("select.ready_next", &[("next", &next)])
        } else if self.team.iter().any(|t| t.0 != TeamMode::Single) && self.dual() {
            t("select.pick_your_teams").to_string()
        } else if self.picking < 2 && self.team[self.picking].1 > 1 {
            tf(
                "select.pn_fighter_i_of_n",
                &[
                    ("p", &(self.picking + 1)),
                    ("i", &(self.picks[self.picking].len() + 1)),
                    ("n", &self.team[self.picking].1),
                ],
            )
        } else if self.dual() {
            match (self.done(0), self.done(1)) {
                (false, false) => t("select.p1_and_p2_choose_your_fighters").to_string(),
                (true, false) => t("select.p2_choose_your_fighter").to_string(),
                _ => t("select.p1_choose_your_fighter").to_string(),
            }
        } else if self.picking < 2 && !self.human[self.picking] {
            match (self.mode, self.picking) {
                (Mode::Watch | Mode::FreeWatch | Mode::BrawlWatch, 0) => {
                    t("select.choose_the_1p_fighter_cpu").to_string()
                }
                (Mode::Watch | Mode::FreeWatch | Mode::BrawlWatch, _) => {
                    t("select.choose_the_2p_fighter_cpu").to_string()
                }
                (Mode::Versus, 0) => t("select.choose_the_1p_fighter_cpu").to_string(),
                (Mode::Versus, _) if !self.human[0] => {
                    t("select.choose_the_2p_fighter_cpu").to_string()
                }
                (Mode::Training, _) => t("select.p1_choose_your_sparring_partner").to_string(),
                (Mode::Debugger, _) => t("select.opponent_or_the_same_again").to_string(),
                _ => t("select.p1_choose_your_opponent").to_string(),
            }
        } else if self.picking == 0 && self.mode == Mode::Debugger {
            t("select.choose_the_fighter_to_debug").to_string()
        } else if self.picking < 2 {
            tf(
                "select.pn_choose_your_fighter",
                &[("p", &(self.picking + 1))],
            )
        } else {
            tf("select.ready_next", &[("next", &next)])
        };
        // the side being chosen has the stage to itself (a theme that shows
        // one fighter large); two cursors, or everyone chosen: both
        let lead = (!self.dual() && self.picking < 2).then_some(self.picking);
        let first = |s: usize| self.picks[s].first().copied();
        let shown = self.char_json(self.hover.or(first(0)).or(first(1)), profile);
        let warns = self
            .cells
            .iter()
            .filter(|c| {
                c.manifest
                    .verify
                    .as_ref()
                    .is_some_and(|v| v.verdict == "warn")
            })
            .count();
        let broken = self.cells.iter().filter(|c| is_broken(&c.manifest)).count();
        json!({
            "title": title,
            "prompt": prompt,
            "room": room,
            "cells": cells,
            "count": tf("select.n_of_total_fighters", &[("n", &self.order.len()), ("total", &self.total())]),
            "grid": if self.shelf_fits == 0 { self.grid_json() } else { Vec::new() },
            "rows": self.rows_json(),
            "place": self.place_json(self.picking.min(1)),
            "forms": self.forms_json(),
            "join": self.join_json(),
            "help": self.help_json(),
            "world_on": self.apart.then(|| crate::catalog::EXTRAS_NAME.to_string()).or_else(|| {
                let u = self.universe.filter(|_| !self.one_list())?;
                let name = self.universes.names.get(u);
                Some(name.map_or(t("select.universe_others"), String::as_str).to_uppercase())
            }),
            "plain": self.supporting(None).is_none() && self.joining.is_none(),
            "mark": self.mark_json(lead),
            "takes": !self.all_picked() && self.supporting(None).is_none() && self.joining.is_none(),
            "solo1": lead == Some(0) && self.supporting(None).is_none(),
            "solo2": lead == Some(1) && self.supporting(None).is_none(),
            "aid1": lead == Some(0) && self.supporting(None).is_some(),
            "aid2": lead == Some(1) && self.supporting(None).is_some(),
            // (then the way out of the list kept apart takes the place of the order)
            "apart_aside": self.apart
                && (self.supporting(None).is_some() || self.joining.is_some()),
            "loose": !self.all_picked() && self.joining.is_none(),
            // (the prompts of these two need its place)
            "world_chip": (self.apart || self.universe.is_some() && !self.one_list())
                && self.supporting(None).is_none()
                && self.joining.is_none(),
            "roster_line": tf(
                "select.roster_line",
                &[
                    ("fighters", &tn(self.total(), "online.fighter", "online.fighters")),
                    ("warns", &warns),
                    ("broken", &broken),
                ],
            ),
            "filter": self.filter_line(),
            "notice": self.notice(),
            "card1": self.card_json(0, profile),
            "card2": self.card_json(1, profile),
            "shown": shown,
            "p1": self.char_json(first(0), profile),
            "p2": self.char_json(first(1), profile),
            "versus": self.human[1] || !self.picks[1].is_empty(),
            "teams_ok": self.teams_ok(),
            "team_any": self.team.iter().any(|t| t.0 != TeamMode::Single),
            "team_note": self.team.iter().any(|t| t.0 != TeamMode::Single) && !self.all_picked(),
            "ready": self.all_picked(),
            "supporting": self.supporting(None).is_some(),
            "dual": self.dual(),
            "lead1": lead == Some(0),
            "lead2": lead == Some(1),
            "pair": lead.is_none(),
            // the other side, while one has the stage
            "beside1": lead == Some(1),
            "beside2": lead == Some(0) && self.mode != Mode::Online,
            "query": self.query,
            "universes": self.universes_json(),
            "sort": self.sort_label(),
            "sift": self.sift_json(),
            "starred": self.hover.is_some_and(|c| self.passes(c, Sift::Starred)),
            "can_star": self.hover.is_some()
                && self.supporting(None).is_none()
                && self.joining.is_none(),
            "profile": serde_json::to_value(profile).unwrap_or(Value::Null),
            "rating": profile.rating_text(),
        })
    }
}

/// The file of the large picture a fighter brings: its art, else its portrait.
fn drawn(m: &Manifest) -> Option<&str> {
    let big = m.portrait_big.as_ref().map(|p| p.file.as_str());
    m.art.as_deref().or(big)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pick a fighter and take the colour offered, once they are read.
    fn choose(r: &mut Roster, a: &str) {
        assert!(matches!(r.action(a), Outcome::Refresh));
        while let Some(s) = r.colouring(None) {
            r.poll_looks();
            r.take_colour(s);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    fn copy_dir(src: &std::path::Path, dst: &std::path::Path) {
        std::fs::create_dir_all(dst).unwrap();
        for e in std::fs::read_dir(src).unwrap().flatten() {
            if e.path().is_dir() {
                copy_dir(&e.path(), &dst.join(e.file_name()));
            } else {
                std::fs::copy(e.path(), dst.join(e.file_name())).unwrap();
            }
        }
    }

    /// Cursors may rest on empty slots and the random cell: blank card, no pick.
    #[test]
    fn empty_slots_show_a_blank_card() {
        let reference =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference/mugen-1.1b1");
        if !reference.join("chars/kfm/kfm.def").exists() {
            return;
        }
        let root = std::env::temp_dir().join(format!("rugen-roster-empty-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        copy_dir(&reference.join("chars/kfm"), &root.join("chars/kfm"));
        copy_dir(&reference.join("data"), &root.join("data"));
        let lib = Library::discover(Some(&root));
        let mut r = Roster::new(Mode::Versus, &lib, 4);
        let p = Profile::default();
        assert_eq!(r.data(&p, "")["card1"]["present"], true);
        // slot 0 = kfm, 1 = random, 2.. = empty
        assert!(r.hover_order(5));
        assert!(r.hover2_order(1));
        let d = r.data(&p, "");
        assert_eq!(d["card1"]["present"], false);
        assert_eq!(d["card1"]["blank_text"], "NO FIGHTER");
        assert_eq!(d["card2"]["blank_text"], "RANDOM");
        assert_eq!(d["grid"][5]["press"], "empty");
        assert!(matches!(r.action("empty"), Outcome::None));
        assert!(
            r.picks.iter().all(Vec::is_empty),
            "an empty slot picks nobody"
        );
        // back onto the fighter: the card fills in again
        assert!(r.hover_order(0));
        assert_eq!(r.data(&p, "")["card1"]["present"], true);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The universes group the fighters, and a LAN player picks one of them.
    #[test]
    fn a_universe_shows_its_own_fighters() {
        let reference =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference/mugen-1.1b1");
        if !reference.join("chars/kfm/kfm.def").exists() {
            return;
        }
        let root = std::env::temp_dir().join(format!("rugen-roster-uni-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        copy_dir(&reference.join("data"), &root.join("data"));
        for id in ["kfm", "Naruto", "Goku", "Sasuke"] {
            copy_dir(&reference.join("chars/kfm"), &root.join("chars").join(id));
            let dir = root.join("chars").join(id);
            if id != "kfm" {
                std::fs::rename(dir.join("kfm.def"), dir.join(format!("{id}.def"))).unwrap();
            }
        }
        let lib = Library::discover(Some(&root));
        let mut r = Roster::new(Mode::Netplay, &lib, 4);
        let p = Profile::default();
        let ids = |r: &Roster| -> Vec<String> {
            r.order
                .iter()
                .map(|&i| r.cells[i].manifest.id.clone())
                .collect()
        };
        assert_eq!(ids(&r)[0], "Goku");
        assert_eq!(ids(&r)[3], "kfm", "OTHERS come last");
        let d = r.data(&p, "");
        let rows = d["universes"].as_array().unwrap();
        let labels: Vec<&str> = rows.iter().filter_map(|r| r["label"].as_str()).collect();
        assert_eq!(labels, ["ALL", "DRAGON BALL", "NARUTO", "OTHERS"]);
        assert_eq!(rows[2]["count"], 2);
        let press = rows[2]["press"].as_str().unwrap().to_string();
        r.action(&press);
        let mut shown = ids(&r);
        shown.sort();
        assert_eq!(shown, ["Naruto", "Sasuke"]);
        assert_eq!(r.data(&p, "")["universes"][2]["on"], true);
        // a search looks everywhere, by universe too
        r.set_query("dragon");
        assert_eq!(ids(&r), ["Goku"]);
        r.set_query("");
        // RANDOM stays inside, one pick is enough, the other side is theirs
        r.action("random");
        assert!(r.all_picked() && r.picks[1].is_empty());
        let picked = r.cells[r.picks[0][0]].manifest.id.clone();
        assert!(["Naruto", "Sasuke"].contains(&picked.as_str()));
        match r.go() {
            Outcome::Go(t) => match *t {
                Transition::StageSelect(plan) => assert_eq!(plan.setup.ids[0], picked),
                other => panic!("{other:?}"),
            },
            _ => panic!("picked"),
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A theme with shelves: a row per universe, and what the focus is on.
    #[test]
    fn shelves_hold_a_universe_each() {
        let empty = Library::discover(Some(&std::env::temp_dir().join("rugen-no-roster")));
        let mut r = Roster::new(Mode::Arcade, &empty, 1);
        r.universes.names = vec!["Alpha".into(), "Beta".into()];
        r.order = (0..14).collect();
        // three of Alpha, one of Beta, ten of nowhere
        let worlds = |c: usize| match c {
            0..3 => 0,
            3 => 1,
            _ => 2,
        };
        r.shelf_fits = 5;
        r.card_of = (0..14).collect();
        r.cards = (0..14).map(|c| vec![c]).collect();
        r.human = [true; 2];
        r.lay_out_by(worlds);
        let rows: Vec<(&str, usize)> = r
            .shelves
            .iter()
            .map(|s| (s.0.as_str(), s.1.len()))
            .collect();
        let others = t("select.universe_others").to_uppercase();
        let o = others.as_str();
        // (those need no sideways scrolling; the random cell comes last)
        assert_eq!(rows, [("ALPHA", 3), ("BETA", 1), (o, 5), (o, 5), (o, 1)]);
        assert_eq!(r.slot_at("rows[2].rail[4].card"), Some(8));
        assert_eq!(r.slot_of(8), Slot::Char(8));
        assert_eq!(r.slot_at("grid[7].card"), Some(7));
        assert_eq!(r.slot_at("confirm"), None);
        // a search: plain rows
        r.query = "x".into();
        r.lay_out_by(worlds);
        assert!(r.shelves.iter().all(|s| s.0.is_empty() && s.1.len() <= 5));
    }

    /// A roster of fighters that are not there: ids and names alone.
    fn paper(mode: Mode, ids: &[&str], tag: &str) -> Roster {
        let root = std::env::temp_dir().join(format!("rugen-{tag}-{}", std::process::id()));
        // (without a chars/ of its own the library is looked for elsewhere,
        // and that can be this repository)
        std::fs::create_dir_all(root.join("chars")).unwrap();
        let lib = Library::discover(Some(&root));
        assert_eq!(lib.root, root);
        let mut r = Roster::new(mode, &lib, 1);
        r.cells = ids
            .iter()
            .map(|id| {
                let e = rugen_content::Entry {
                    id: id.to_string(),
                    source: PathBuf::new(),
                    kind: rugen_content::Kind::Content,
                };
                RosterCell {
                    dir: PathBuf::new(),
                    manifest: crate::prepare::placeholder(&e, false),
                    pending: None,
                    remote: None,
                }
            })
            .collect();
        r.reorder();
        r.shelve(5);
        r
    }

    fn clear_paper(r: &Roster) {
        assert!(r.lib.root.starts_with(std::env::temp_dir()));
        let _ = std::fs::remove_dir_all(&r.lib.root);
    }

    fn rows(r: &Roster) -> Vec<(String, Vec<String>)> {
        let name = |s: &Slot| match s {
            Slot::Char(c) => r.cells[*c].manifest.id.clone(),
            _ => "?".into(),
        };
        let row = |(n, w): &(String, std::ops::Range<usize>)| {
            (n.clone(), r.slots[w.clone()].iter().map(name).collect())
        };
        r.shelves.iter().map(row).collect()
    }

    /// Forms share a card that turns, splits and joins; a universe alone.
    #[test]
    fn forms_share_a_card_and_a_universe_shows_alone() {
        let ids = ["Goku", "Naruto", "GokuSSB", "GokuUI", "Sasuke", "Piccolo"];
        let mut r = paper(Mode::Arcade, &ids, "forms");
        let of = |v: &[(&str, &[&str])]| -> Vec<(String, Vec<String>)> {
            let ids = |w: &[&str]| w.iter().map(|i| i.to_string()).collect();
            v.iter().map(|(n, w)| (n.to_string(), ids(w))).collect()
        };
        let all = |goku: &str| {
            of(&[
                ("DRAGON BALL", &[goku, "Piccolo"]),
                ("NARUTO", &["Naruto", "Sasuke", "?"]),
            ])
        };
        assert_eq!(rows(&r), all("Goku"));
        // the card turns, the cursor stays with it
        r.action("look:0");
        r.take_refocus();
        r.action("form:3");
        assert_eq!(rows(&r), all("GokuUI"));
        assert_eq!(
            r.take_refocus().as_deref(),
            Some("rows[0].row.rail[0].card")
        );
        // a tap on the universe's name, and another
        let d = r.data(&Profile::default(), "");
        let press = d["rows"][1]["press"].as_str().unwrap().to_string();
        r.action(&press);
        assert_eq!(rows(&r), of(&[("NARUTO", &["Naruto", "Sasuke", "?"])]));
        assert_eq!(r.hover, Some(1));
        let d = r.data(&Profile::default(), "");
        assert_eq!(d["rows"][0]["press"], "universe:all");
        assert_eq!(d["world_on"], "NARUTO");
        r.action("universe:all");
        assert_eq!(rows(&r), all("GokuUI"));
        // split off, then joined to somebody else
        r.action("form:3");
        r.action("forms:open");
        assert_eq!(r.take_refocus().as_deref(), Some("forms[2].form"));
        r.action("split");
        assert_eq!(rows(&r)[0].1, ["Goku", "GokuUI", "Piccolo"]);
        assert!(r.forms_open, "two are left on the card");
        assert!(r.cancel(None) && !r.forms_open);
        let at = |r: &Roster, id: &str| {
            let here = |s: &Slot| matches!(s, Slot::Char(c) if r.cells[*c].manifest.id == id);
            r.slots.iter().position(here).unwrap()
        };
        r.action(&format!("look:{}", at(&r, "Piccolo")));
        r.action("join:start");
        r.action(&format!("look:{}", at(&r, "GokuUI")));
        r.action(&format!("look:{}", at(&r, "Goku")));
        r.action(&format!("pick:{}", at(&r, "Goku")));
        assert!(r.picks[0].is_empty(), "nothing is taken meanwhile");
        r.action("join:done");
        assert_eq!(rows(&r)[0].1, ["Goku", "Piccolo"]);
        assert_eq!(r.card(5), [5, 3]);
        // kept for the next visit
        let again = paper(Mode::Arcade, &ids, "forms");
        assert_eq!(rows(&again), rows(&r));
        // a second player's cursor finds every one of them
        let mut two = paper(Mode::Versus, &ids, "forms");
        assert_eq!(two.slots.len(), 7);
        // the computer has no cursor: one card for each fighter again
        two.set_cpu([false, true]);
        assert_eq!(rows(&two), rows(&r));
        two.set_cpu([false, false]);
        assert_eq!(two.slots.len(), 7);
        clear_paper(&r);
    }

    /// The window sifts the roster, and a star is kept.
    #[test]
    fn a_window_sifts_and_sorts() {
        let ids = ["Goku", "Naruto", "GokuSSB", "GokuUI", "Sasuke", "Piccolo"];
        let mut r = paper(Mode::Arcade, &ids, "sift");
        r.cells[1].remote = Some(1);
        r.cells[2].remote = Some(1);
        let flat = |r: &Roster| -> Vec<String> { rows(r).into_iter().flat_map(|w| w.1).collect() };
        // its button opens it, BACK shuts it and leaves the rest alone
        r.action("sort");
        assert!(r.sift_open);
        assert_eq!(r.take_refocus().as_deref(), Some("sift_all"));
        assert!(r.cancel(None) && !r.sift_open);
        // nobody has a star yet
        r.action("sift:starred");
        assert!(!r.sift_open, "a choice shuts it");
        assert_eq!(flat(&r), ["?"]);
        assert_eq!(r.hover, None);
        assert!(!r.notice().is_empty());
        // two forms of one fighter: both show
        r.action("sift:all");
        for c in [0, 3, 4] {
            r.show(c);
            r.action("favourite");
        }
        r.action("sift:starred");
        assert_eq!(flat(&r), ["Goku", "GokuUI", "Sasuke", "?"]);
        assert_eq!(r.hover, Some(4), "the one on display stays");
        r.action("forms:open");
        assert!(!r.forms_open);
        // taking the star back takes it off the list, CONFIRM has another
        r.action("favourite");
        assert_eq!(flat(&r), ["Goku", "GokuUI", "?"]);
        assert_eq!(r.hover, Some(0));
        // kept for the next visit
        let again = paper(Mode::Arcade, &ids, "sift");
        assert!(again.passes(3, Sift::Starred) && !again.passes(4, Sift::Starred));
        // what is on the device, in its universes, its forms on one card
        r.action("sift:here");
        assert_eq!(flat(&r), ["Goku", "Piccolo", "Sasuke", "?"]);
        let d = r.data(&Profile::default(), "");
        assert_eq!(d["sift"]["here"], true);
        assert_eq!(d["sift"]["n_here"], 4);
        for _ in 0..40 {
            let c = r.random_shown(0).unwrap();
            assert!(r.cells[c].remote.is_none());
        }
        r.action("sift:name");
        assert_eq!(r.sort_label(), t("select.sort_name"));
        assert_eq!(flat(&r), ["Goku", "Piccolo", "Sasuke", "?"]);
        r.action("sift:all");
        assert_eq!(flat(&r).len(), 5);
        clear_paper(&r);
    }

    /// Those kept apart: only for who searches for them, never online nor
    /// drawn for the computer.
    #[test]
    fn jump_force_shows_only_when_searched_for() {
        use crate::catalog::{extra_filter, extra_query};
        assert_eq!(extra_query("jump force"), Some(""));
        assert_eq!(extra_query("jumpforce zoro"), Some("zoro"));
        assert_eq!(extra_query("jump-force  goku b"), Some("goku b"));
        for q in ["jump", "jump forced", "force", "super jump force"] {
            assert_eq!(extra_query(q), None, "{q}");
        }
        for (q, f) in [
            ("jump force zoro", "zoro"),
            ("jump for", ""),
            ("zoro ", "zoro"),
            ("ju", "ju"),
        ] {
            assert_eq!(extra_filter(q), f);
        }
        let ids = ["Zoro", "Kaito", "jf-Zoro", "jf-Zoro-2", "jf-Luffy"];
        let seen = |r: &Roster| -> Vec<String> {
            let mut v: Vec<String> = rows(r).into_iter().flat_map(|r| r.1).collect();
            v.sort();
            v
        };
        let mut r = paper(Mode::Versus, &ids, "extras");
        let usual = seen(&r);
        assert!(!usual.iter().any(|n| n.starts_with("jf-")), "{usual:?}");
        assert_eq!(r.total(), 2);
        for _ in 0..40 {
            let i = r.random_of(None, None).unwrap();
            assert!(!r.is_extra(i));
        }
        r.set_query("zoro");
        assert!(!r.order.iter().any(|&i| r.is_extra(i)));
        r.set_query("JUMP FORCE");
        assert_eq!((r.order.len(), r.total()), (3, 3));
        assert!(r.order.iter().all(|&i| r.is_extra(i)));
        let i = r.random_shown(0).unwrap();
        assert!(r.is_extra(i));
        r.set_query("jump force zoro");
        assert_eq!(r.order.len(), 2);
        // its name deleted: still that list, until ALL is tapped
        r.set_query("luf");
        assert_eq!(r.order.len(), 1);
        r.set_query("");
        assert_eq!((r.order.len(), r.total()), (3, 3));
        assert!(r.universes_json().iter().any(|u| u["on"] == true));
        r.action("universe:all");
        assert_eq!(seen(&r), usual);
        assert_eq!(r.total(), 2);
        clear_paper(&r);
        for mode in [Mode::Online, Mode::Netplay] {
            let mut r = paper(mode, &ids, "extras-online");
            r.set_query("jump force");
            assert!(r.order.is_empty());
            clear_paper(&r);
        }
    }

    /// A search finds the fighter once, as the form that was looked for.
    #[test]
    fn a_search_shows_one_card_for_all_forms() {
        let mut r = paper(Mode::Arcade, &["Kaito", "Kaito-3", "Mia"], "find");
        let found = |r: &Roster| {
            let mut all: Vec<String> = rows(r).into_iter().flat_map(|w| w.1).collect();
            all.retain(|i| i != "?");
            all
        };
        r.set_query("kaito");
        assert_eq!(found(&r), ["Kaito"]);
        assert_eq!(
            r.data(&Profile::default(), "")["rows"][0]["cells"][0]["forms"],
            "×2"
        );
        r.set_query("kaito-3");
        assert_eq!(found(&r), ["Kaito-3"]);
        // the other one is on the card still
        r.action("look:0");
        r.action("form:0");
        assert_eq!(found(&r), ["Kaito"]);
        assert_eq!(r.hover, Some(0));
        clear_paper(&r);
    }

    /// The support is somebody else than the fighter, and not another form.
    #[test]
    fn a_support_is_never_the_fighter() {
        let ids = ["Goku", "GokuSSB", "Naruto", "Sasuke"];
        let mut r = paper(Mode::Arcade, &ids, "nosame");
        r.set_supports(true);
        r.hover_order(0);
        r.lock(0, 0, 0);
        assert!(matches!(r.tick(), Outcome::Refresh));
        assert_eq!(r.hover, Some(2), "the cursor moves on");
        for _ in 0..40 {
            assert!(r.random_shown(0).unwrap() >= 2);
        }
        let d = r.data(&Profile::default(), "");
        assert_eq!((&d["aid1"], &d["solo1"]), (&json!(true), &json!(false)));
        assert!(d["mark"].as_object().unwrap().values().all(|v| v == false));
        assert_eq!(d["rows"][0]["cells"][0]["taken"], true);
        r.action("form:1");
        r.action("confirm");
        assert_eq!(r.support[0], None);
        r.action("look:1");
        r.action("confirm");
        assert_eq!(r.support[0], Some(Some(2)));
        clear_paper(&r);
    }

    #[test]
    fn online_mode_picks_one_fighter() {
        let reference =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference/mugen-1.1b1");
        if !reference.join("chars/kfm/kfm.def").exists() {
            return;
        }
        let root = std::env::temp_dir().join(format!("rugen-roster-online-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        copy_dir(&reference.join("chars/kfm"), &root.join("chars/kfm"));
        copy_dir(&reference.join("data"), &root.join("data"));
        std::fs::create_dir_all(root.join("stages/stage0")).unwrap();
        for f in ["stage0.def", "stage0.sff"] {
            std::fs::copy(
                reference.join("stages").join(f),
                root.join("stages/stage0").join(f),
            )
            .unwrap();
        }
        let lib = Library::discover(Some(&root));
        let mut r = Roster::new(Mode::Online, &lib, 4);
        assert!(!r.dual());
        assert!(r.picks[1].is_empty(), "no CPU opponent online");
        let d = r.data(&Profile::default(), "ONLINE");
        assert_eq!(d["title"], "ONLINE");
        assert_eq!(d["card2"]["cpu"], false);
        // the opponent card names them and waits for their pick
        assert_eq!(d["card2"]["name_up"], "OPPONENT");
        assert_eq!(d["card2"]["status"], "THEY ARE PICKING...");
        r.set_foe("Ayame".into(), Some("SASUKE".into()));
        let d = r.data(&Profile::default(), "ONLINE");
        assert_eq!(d["card2"]["name_up"], "AYAME");
        assert_eq!(d["card2"]["name_big"], true);
        assert_eq!(d["card2"]["status"], "BRINGS SASUKE");
        assert!(d.get("stage").is_none(), "the stage has its own screen");
        match r.action("pick:0") {
            Outcome::Go(t) => match *t {
                Transition::OnlineFighter(id) => assert_eq!(id, "kfm"),
                other => panic!("{other:?}"),
            },
            _ => panic!("one pick goes back to the matchup"),
        }
        match r.action("back") {
            Outcome::Go(t) => assert!(matches!(*t, Transition::Online)),
            _ => panic!("back returns to the online screen"),
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// TRAINING: after the player's fighter, the sparring partner is picked
    /// for them when nothing happens on the screen for five seconds; any input
    /// restarts the wait, and the partner is never the player's own fighter.
    #[test]
    fn training_partner_picks_itself_after_five_idle_seconds() {
        let reference =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference/mugen-1.1b1");
        if !reference.join("chars/kfm/kfm.def").exists() {
            return;
        }
        let root = std::env::temp_dir().join(format!("rugen-roster-train-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        copy_dir(&reference.join("chars/kfm"), &root.join("chars/kfm"));
        // (somebody else to be the partner)
        copy_dir(&reference.join("chars/kfm720"), &root.join("chars/kfm720"));
        copy_dir(&reference.join("data"), &root.join("data"));
        std::fs::create_dir_all(root.join("stages/stage0")).unwrap();
        for f in ["stage0.def", "stage0.sff"] {
            std::fs::copy(
                reference.join("stages").join(f),
                root.join("stages/stage0").join(f),
            )
            .unwrap();
        }
        let lib = Library::discover(Some(&root));
        let mut r = Roster::new(Mode::Training, &lib, 4);
        choose(&mut r, "pick:0");
        assert_eq!(r.picking, 1, "the partner is the next pick");
        for _ in 0..PARTNER_IDLE_TICKS - 1 {
            assert!(matches!(r.partner_idle_tick(false), Outcome::None));
        }
        // any input restarts the wait
        assert!(matches!(r.partner_idle_tick(true), Outcome::None));
        assert_eq!(r.partner_idle, 0);
        for _ in 0..PARTNER_IDLE_TICKS - 1 {
            assert!(matches!(r.partner_idle_tick(false), Outcome::None));
        }
        assert!(matches!(r.partner_idle_tick(false), Outcome::Refresh));
        assert!(r.done(1), "the partner was picked");
        assert_ne!(
            r.picks[1][0], r.picks[0][0],
            "never the player's own fighter"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// VS MODE with teams: X / Y step a side's team (mode and size), the
    /// side then picks that many fighters; the fight gets the partners.
    #[test]
    fn versus_picks_teams() {
        let reference =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference/mugen-1.1b1");
        if !reference.join("chars/kfm/kfm.def").exists() {
            return;
        }
        let root = std::env::temp_dir().join(format!("rugen-roster-teams-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        copy_dir(&reference.join("chars/kfm"), &root.join("chars/kfm"));
        copy_dir(&reference.join("data"), &root.join("data"));
        let lib = Library::discover(Some(&root));
        let p = Profile::default();
        let mut r = Roster::new(Mode::Versus, &lib, 4);
        assert!(r.teams_ok());
        assert_eq!(r.data(&p, "")["card1"]["team_on"], false);
        // the TEAM MODE step chose TURNS for 2 for P1, P2 stays single
        assert!(r.set_teams([(TeamMode::Turns, 2), (TeamMode::Single, 1)]));
        assert_eq!(r.team[0], (TeamMode::Turns, 2));
        let d = r.data(&p, "");
        assert_eq!(d["card1"]["team_on"], true);
        assert_eq!(
            d["card1"]["facts"], false,
            "the team panel takes the facts' place"
        );
        assert_eq!(d["card1"]["slots"].as_array().unwrap().len(), 2);
        assert_eq!(d["card1"]["slots"][0]["next"], true);
        assert_eq!(d["prompt"], "PICK YOUR TEAMS");
        assert_eq!(
            (&d["mark"]["team"], &d["mark"]["duo"]),
            (&json!(true), &json!(false))
        );
        choose(&mut r, "pick:0");
        assert!(!r.done(0));
        choose(&mut r, "pick2:0");
        assert!(r.done(1));
        choose(&mut r, "pick:0");
        assert!(r.all_picked());
        let d = r.data(&p, "");
        assert_eq!(d["card1"]["slots"][1]["label"], "2 · KUNG FU MAN");
        // a smaller team drops the extra pick, back takes one pick away
        assert!(r.set_teams([(TeamMode::Single, 1); 2]));
        assert_eq!(r.team[0], (TeamMode::Single, 1));
        assert_eq!(r.picks[0].len(), 1);
        assert!(r.set_teams([(TeamMode::Turns, 2), (TeamMode::Single, 1)]));
        assert!(r.cancel(Some(0)));
        assert!(r.picks[0].is_empty());
        choose(&mut r, "pick:0");
        choose(&mut r, "pick:0");
        match r.go() {
            Outcome::Go(t) => match *t {
                Transition::StageSelect(plan) => {
                    let t = plan.setup.teams.expect("a team match");
                    assert_eq!(t.mode, [TeamMode::Turns, TeamMode::Single]);
                    assert_eq!(t.partners[0].len(), 1);
                    assert!(t.partners[1].is_empty());
                    assert_eq!(plan.picks.team[0], (TeamMode::Turns, 2));
                    assert_eq!(plan.picks.ids[0].len(), 2);
                    // back from the stage select: the team comes back locked
                    let mut again = Roster::new(Mode::Versus, &lib, 4);
                    again.restore(&plan.picks);
                    assert_eq!(again.team[0], (TeamMode::Turns, 2));
                    assert_eq!(again.picks[0].len(), 2);
                    assert!(again.all_picked());
                }
                other => panic!("{other:?}"),
            },
            _ => panic!("everyone picked"),
        }
        // WATCH takes teams too; a single team is one fighter
        let mut c = Roster::new(Mode::Watch, &lib, 4);
        assert!(c.set_teams([(TeamMode::Tag, 9), (TeamMode::Single, 3)]));
        assert_eq!(c.team, [(TeamMode::Tag, 4), (TeamMode::Single, 1)]);
        // a 3D arena: two a side
        let mut f = Roster::new(Mode::Free, &lib, 4);
        assert!(f.set_teams([(TeamMode::Simul, 2); 2]));
        // modes without teams never take them (ARENA, the CHALLENGE runs)
        for m in [Mode::Arcade, Mode::Arena, Mode::Survival, Mode::Training] {
            let mut a = Roster::new(m, &lib, 4);
            assert!(!a.teams_ok());
            assert!(!a.set_teams([(TeamMode::Turns, 2); 2]));
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// After the fighter, each player's support or none; back undoes one
    /// step at a time. The computer's is drawn, a sparring partner has none.
    #[test]
    fn a_support_is_chosen_after_the_fighter() {
        let reference =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference/mugen-1.1b1");
        if !reference.join("chars/kfm/kfm.def").exists() {
            return;
        }
        let root =
            std::env::temp_dir().join(format!("rugen-roster-support-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        copy_dir(&reference.join("chars/kfm"), &root.join("chars/kfm"));
        copy_dir(&reference.join("chars/kfm"), &root.join("chars/rival"));
        let def = |n: &str| root.join("chars/rival").join(n);
        std::fs::rename(def("kfm.def"), def("rival.def")).unwrap();
        copy_dir(&reference.join("data"), &root.join("data"));
        let lib = Library::discover(Some(&root));
        let p = Profile::default();
        let new = |mode| {
            let mut r = Roster::new(mode, &lib, 4);
            r.set_supports(true);
            r
        };
        let go = |r: &mut Roster| match r.go() {
            Outcome::Go(t) => match *t {
                Transition::StageSelect(plan) => (plan.setup.teams, Some(plan.picks)),
                Transition::Versus(setup, _) => (setup.teams, None),
                other => panic!("{other:?}"),
            },
            _ => panic!("everyone picked"),
        };
        // two players: one brings a support, the other goes without
        let mut r = new(Mode::Versus);
        choose(&mut r, "pick:0");
        choose(&mut r, "pick2:0");
        assert!(!r.all_picked());
        assert_eq!(r.data(&p, "")["supporting"], true);
        let d = r.data(&p, "");
        assert_eq!(d["grid"][3]["press"], "nosupport", "next to RANDOM");
        assert_eq!(d["grid"].as_array().unwrap().len(), GRID_PAGE);
        // not the fighter itself
        assert_eq!(d["grid"][0]["taken"], true);
        r.action("pick:0");
        assert!(!r.done(0));
        assert_eq!(r.data(&p, "")["card1"]["status"], t("select.taken_help"));
        choose(&mut r, "pick:1");
        assert!(r.done(0) && !r.done(1));
        r.action("nosupport2");
        assert!(r.all_picked());
        assert_eq!(r.data(&p, "")["grid"][3]["press"], "empty");
        assert!(r.cancel(Some(0)), "back: the support first");
        assert_eq!((r.support[0], r.picks[0].len()), (None, 1));
        choose(&mut r, "random");
        assert_eq!(r.support[0], Some(Some(1)), "RANDOM neither");
        let (teams, picks) = go(&mut r);
        let teams = teams.expect("a support");
        assert!(teams.supports[0].is_some() && teams.supports[1].is_none());
        assert!(!teams.is_team(), "still a 1v1");
        let mut again = new(Mode::Versus);
        again.restore(&picks.unwrap());
        assert!(again.all_picked());
        assert_eq!(again.support, r.support);
        // Tag has partners instead
        assert!(r.set_teams([(TeamMode::Tag, 2), (TeamMode::Turns, 2)]));
        assert!(!r.asks_support(0) && r.asks_support(1));
        // the computer's is drawn, also against a player without one
        let mut a = new(Mode::Arcade);
        choose(&mut a, "pick:0");
        assert!(!a.all_picked());
        a.action("nosupport");
        let teams = go(&mut a).0.expect("the computer's");
        assert!(teams.supports[0].is_none() && teams.supports[1].is_some());
        let helper = a.random_support(1).unwrap();
        assert!(!a.taken(1, helper));
        // Training: the player's alone, ready at once
        let mut t = new(Mode::Training);
        for a in ["pick:0", "pick:1", "pick:0"] {
            choose(&mut t, a);
        }
        let teams = go(&mut t).0.expect("the player's");
        assert!(teams.supports[0].is_some() && teams.supports[1].is_none());
        assert!(teams.quick_supports);
        // arenas, online and the option off: nobody is asked
        for mode in [Mode::Arena, Mode::Online, Mode::Netplay] {
            assert!(!new(mode).asks_support(0), "{mode:?}");
        }
        r.set_supports(false);
        assert!(!r.asks_support(1));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Chosen, a fighter with colours asks for one: ◀ ▶ go round, back
    /// drops it, the same fighter again takes it, and the fight gets it.
    #[test]
    fn colours_are_chosen_after_the_fighter() {
        let reference =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference/mugen-1.1b1");
        if !reference.join("chars/kfm/kfm.def").exists() {
            return;
        }
        let root = std::env::temp_dir().join(format!("rugen-colours-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        copy_dir(&reference.join("chars/kfm"), &root.join("chars/kfm"));
        copy_dir(&reference.join("data"), &root.join("data"));
        let lib = Library::discover(Some(&root));
        let mut r = Roster::new(Mode::Watch, &lib, 4);
        let step = |r: &mut Roster| {
            r.looks.insert(
                0,
                Looks {
                    dir: PathBuf::from("looks"),
                    count: 3,
                },
            );
            let side = r.picking;
            r.colouring[side] = Some(Colouring {
                cell: 0,
                colour: 1,
                reading: None,
            });
            r.first_free(side);
            side
        };
        let colour = |r: &Roster, s: usize| r.colouring[s].as_ref().map(|c| c.colour);
        let at = r.order.iter().position(|&c| c == 0).unwrap();
        let s = step(&mut r);
        assert_eq!((s, colour(&r, 0)), (0, Some(1)));
        r.action("colour:0:-1");
        assert_eq!(colour(&r, 0), Some(3), "round the end");
        assert!(r.cancel(None), "back only drops the colour");
        assert!(r.picks[0].is_empty() && r.colouring(None).is_none());
        step(&mut r);
        r.action("colour:0:1");
        let d = r.data(&Profile::default(), "");
        assert_eq!(d["card1"]["colour"], true);
        assert_eq!(d["card1"]["colour_n"], "2 / 3");
        assert_eq!(d["card1"]["portrait"], "looks/2.png");
        r.action(&format!("pick:{at}"));
        assert_eq!((&r.picks[0], &r.colours[0]), (&vec![0], &vec![2]));
        // taken: its portrait again, as every other fighter's, never the sprite
        r.shelve(5);
        r.bodies.insert(0, Some(PathBuf::from("looks/stand.png")));
        let d = r.data(&Profile::default(), "");
        for of in ["portrait", "body"] {
            let shown = d["card1"][of].as_str().unwrap();
            assert!(shown.ends_with("portrait_big.png"), "{of}: {shown}");
        }
        // one that brings no portrait stands there instead
        r.cells[0].manifest.portrait_big = None;
        let d = r.data(&Profile::default(), "");
        assert_eq!(d["card1"]["body"], "looks/stand.png");
        // the other side starts on the first colour left
        assert_eq!(step(&mut r), 1);
        assert_eq!(colour(&r, 1), Some(1));
        r.action("confirm");
        assert!(r.all_picked());
        let Some(Transition::StageSelect(plan)) = r.setup() else {
            panic!("no fight");
        };
        let (setup, picks) = (plan.setup, plan.picks);
        assert_eq!(setup.sim.picked, Some([[2, 0, 0, 0], [1, 0, 0, 0]]));
        assert_eq!(picks.colours, [vec![2], vec![1]]);
        // back from the stages, a pick taken back takes its colour along
        let mut r = Roster::new(Mode::Watch, &lib, 4);
        r.restore(&picks);
        assert_eq!(r.colours, [vec![2], vec![1]]);
        r.cancel(None);
        assert_eq!(r.colours, [vec![2], vec![]]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
