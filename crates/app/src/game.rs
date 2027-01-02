//! The application shell: window, input, audio and the screen state machine
//! (title → select → match → title). Also hosts the `--shot` / `--frames` /
//! `--script` harness used for automated screenshots.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use rugen_audio::{Audio, SoundKey};
use rugen_content::Library;
use rugen_sim::Buttons;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::{Key, NamedKey};
use winit::window::WindowId;

use crate::config::Config;
use crate::gpu::Gpu;
use crate::input::{Device, InputState, PadKind};
use crate::lang::t;
use crate::online::{OnlineAuto, OnlineMatch, OnlineScreen};
use crate::options::OptionsScreen;
use crate::play::{FightSetup, Match};
use crate::select::SelectScreen;
use crate::system::SystemData;
use crate::title::TitleScreen;
use crate::uiscreen::{MouseEvent, UiKind, UiScreen};
use crate::versus::{Portrait, VersusScreen};

/// The theme the owner's page belongs to, whatever theme is on.
const OWNER_THEME: &str = "strike";
const TICK: Duration = Duration::from_nanos(1_000_000_000 / 60);

/// Win lines for characters without `[Quotes]`.
fn stock_quotes() -> [&'static str; 4] {
    [
        t("result.quote_1"),
        t("result.quote_2"),
        t("result.quote_3"),
        t("result.quote_4"),
    ]
}
const SYSTEM_SND: u32 = rugen_audio::SYSTEM_BANK;
/// Ticks between the last options change and writing rugen.toml.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Arcade,
    Versus,
    Training,
    Tutorial,
    Watch,
    /// Smash-style fight on an `[Arena]` stage: stocks, blast zones, ring-out.
    Arena,
    /// DEPTH VERSUS: a fight against the computer that also goes in and out
    /// of the screen (`rugen_sim::depth`).
    Depth,
    /// FREE ARENA: a fight against the computer that walks anywhere on a
    /// floor (`rugen_sim::free`).
    Free,
    /// A Free Arena with hills, flight and wilder physics
    /// ([`rugen_sim::brawl`]).
    Brawl,
    /// The arcade ladder in a Free Arena, and in an Arena Brawl.
    FreeArcade,
    BrawlArcade,
    /// Two computers in a Free Arena or an Arena Brawl, for whoever watches.
    FreeWatch,
    BrawlWatch,
    Netplay,
    Options,
    Exit,
    /// Pick the fighter you bring to an online matchup (one cursor, local roster).
    Online,
    /// CHALLENGE: one life bar against an endless line of random CPU
    /// opponents, one round each, a little life back between fights.
    Survival,
    /// CHALLENGE: the bosses (`boss = 1` in select.def, else the five
    /// strongest fighters by the balance verdict) back to back.
    BossRush,
    /// CHALLENGE: the arcade ladder against a run timer.
    TimeAttack,
    /// TOURNAMENT: a single-elimination cup (8 fighters) against the CPU
    /// teams; P1 fights its own matches, the rest of the bracket is settled
    /// by the dice (see `tournament.rs`).
    Tournament,
    /// PRACTICE → DEBUGGER: one or two fighters and a stage, then the
    /// fighter debugger around the match (offline).
    Debugger,
}

impl Mode {
    /// Screen title of the mode (`""` for entries that are not modes).
    pub fn label(self) -> &'static str {
        match self {
            Mode::Arcade => t("common.arcade"),
            Mode::Versus => t("common.vs_mode"),
            Mode::Training => t("practice.training"),
            Mode::Tutorial => t("common.tutorial"),
            Mode::Watch => t("practice.watch"),
            Mode::Arena => t("common.arena"),
            Mode::Depth => t("special.depth"),
            Mode::Free => t("special.free"),
            Mode::Brawl => t("special.brawl"),
            Mode::FreeArcade => t("special.free_arcade"),
            Mode::BrawlArcade => t("special.brawl_arcade"),
            Mode::FreeWatch | Mode::BrawlWatch => t("practice.watch"),
            Mode::Online => t("online.online"),
            Mode::Survival => t("common.survival"),
            Mode::BossRush => t("common.boss_rush"),
            Mode::TimeAttack => t("common.time_attack"),
            Mode::Tournament => t("cup.name"),
            Mode::Debugger => t("practice.debugger"),
            Mode::Netplay => "LAN",
            Mode::Options | Mode::Exit => "",
        }
    }

    /// A ladder of CPU opponents the shell lines up one after another
    /// (P1 picks alone, no stage select, CONTINUE after a win).
    pub fn is_ladder(self) -> bool {
        matches!(
            self,
            Mode::Arcade
                | Mode::FreeArcade
                | Mode::BrawlArcade
                | Mode::Survival
                | Mode::BossRush
                | Mode::TimeAttack
                | Mode::Tournament
        )
    }

    /// The 3D arena a ladder is fought in ([`Mode::Free`], [`Mode::Brawl`]).
    pub fn floor(self) -> Option<Mode> {
        match self {
            Mode::FreeArcade => Some(Mode::Free),
            Mode::BrawlArcade => Some(Mode::Brawl),
            _ => None,
        }
    }

    /// The 3D arena two computers are watched in.
    pub fn watched_floor(self) -> Option<Mode> {
        match self {
            Mode::FreeWatch => Some(Mode::Free),
            Mode::BrawlWatch => Some(Mode::Brawl),
            _ => None,
        }
    }

    /// An arcade ladder, wherever it is fought.
    pub fn is_arcade(self) -> bool {
        self == Mode::Arcade || self.floor().is_some()
    }

    /// One of the CHALLENGE modes (records in the profile).
    pub fn is_challenge(self) -> bool {
        matches!(self, Mode::Survival | Mode::BossRush | Mode::TimeAttack)
    }

    /// Never fought on an `[Arena]` stage: the ladders (Arcade and the
    /// CHALLENGE runs) play classic rounds; stocks and blast zones belong
    /// to ARENA.
    pub fn avoids_arenas(self) -> bool {
        self.is_ladder()
    }
}

#[derive(Debug)]
pub enum Transition {
    Title,
    Select(Mode),
    /// The TEAM MODE step is done: the fighter select with these teams.
    SelectTeams(Mode, [crate::roster::Team; 2], [bool; 2]),
    /// Back from the stage select: the fighter select with these picks
    /// (manifest ids) locked again.
    SelectAgain(Mode, Box<crate::roster::Picks>),
    /// Both fighters picked: choose the stage (`ui/stages.toml`).
    StageSelect(Box<crate::stagesel::StagePlan>),
    /// Online match from the `[net]` section of rugen.toml.
    Netplay,
    /// ONLINE menu: rooms, ranked, leaderboard (needs `[net] server`).
    Online,
    /// PROFILE: accounts on the online servers (the ONLINE screen's page).
    Profile,
    /// A `rugen://watch/<code>` link: WATCH of that room on the official
    /// server (the ONLINE screen joins it as a spectator).
    OnlineWatch(String),
    /// A `rugen://server/<host>` link: the host, and the room to join.
    OnlineServer(String, Option<String>),
    /// The online screen wants the fighter pick (select screen in online mode).
    OnlineSelect,
    /// The online screen wants both fighters and the stage of a LAN match.
    LanSelect,
    /// The online fighter pick came back with this character: the host goes
    /// on to the stage select, the other side straight back to the matchup.
    OnlineFighter(String),
    /// Back to the matchup with the character id and the host's stage choice.
    OnlinePicked(String, Option<String>),
    Options,
    /// The options open on that tab (the title's UPDATE pill).
    OptionsTab(usize),
    /// Key bindings page for player 0 / 1 (`ui/controls.toml`).
    Controls(usize),
    /// Show the VS screen, then fight.
    Versus(FightSetup, [Portrait; 2]),
    Fight(FightSetup),
    /// Post-match screen.
    Result(Box<ResultInfo>),
    /// Result screen "continue": next arcade opponent or the title.
    Continue,
    /// TOURNAMENT page on that view (`ui/cup.toml`).
    Cup(crate::cupscreen::View),
    /// The KEEP page answered: save DO NOT ASK AGAIN, then go on.
    KeepDone(crate::keepscreen::KeepDone),
    /// The cup's setup is done: keep it, then the fighter select.
    CupStart(crate::config::TournamentCfg),
    /// WATCH: the round's next CPU match as a CPU-vs-CPU fight.
    CupWatch,
    /// SKIP: the dice settle the CPU matches left.
    CupSkip,
    /// After the round's reveal: the bracket, or the podium.
    CupContinue,
    /// The bracket's FIGHT: P1's next match.
    CupFight,
    /// LEAVE the cup in progress.
    CupQuit,
    /// The podium is closed: the cup is over.
    CupDone,
    /// Go on with the cup of the last time ([`crate::cupsave`]).
    CupResume,
    /// Draw the bracket again, before its first fight.
    CupRedraw,
    /// CHALLENGE menu: a card per challenge mode (`ui/challenge.toml`).
    Challenge,
    /// The SPECIAL modes' page: ARENA, DEPTH VERSUS (`ui/special.toml`).
    Special,
    /// The same, with one of its pages open (`free`, `brawl`, `watch`).
    SpecialAt(&'static str),
    /// PRACTICE page: TRAINING, WATCH, DEBUGGER (`ui/practice.toml`).
    Practice,
    /// The content catalogue ([`crate::catalog`]).
    Catalog,
    /// A practice fight with this fighter, asked for on the owner's page: it
    /// ends there again.
    TryFighter(String),
    /// The owner's page ([`crate::adminscreen`]).
    Admin,
    /// Play a storyboard (cutscene), then go on with the transition.
    Story(PathBuf, Box<Transition>),
    /// Pause menu: back to the match.
    Resume,
    /// Pause menu: restart the current round.
    Restart,
    /// Training pause menu: back to the match and RECORD / PLAY / LOOP.
    Training(crate::training::Command),
    /// Training pause menu: back to the match with the LESSONS running.
    Lessons,
    /// Training pause menu (or F12): open / close the fighter debugger on
    /// the current match.
    Debugger,
    /// The editor of the on-screen pad, over the screen that asked.
    TouchEdit,
    Quit,
}

/// What the result screen shows after a match.
#[derive(Debug)]
pub struct ResultInfo {
    pub setup: FightSetup,
    pub winner: Option<usize>,
    pub wins: [u8; 2],
    pub names: [String; 2],
    pub arts: [Option<crate::uiscreen::MemImage>; 2],
    /// Launched with `rugen play`: offer Rematch / Quit only.
    pub quick: bool,
    pub arcade: bool,
    pub rating: String,
    /// Winner's victory quote (or a stock line).
    pub quote: String,
    /// Winner's match report rows.
    pub stats: Vec<(String, String)>,
    /// Both sides' numbers, the winner's first (empty: `stats` instead).
    pub full: Vec<(String, [String; 2])>,
    /// EXP earned and the fight rank (empty: none).
    pub rank: String,
}

/// Raw result data pulled out of a finished match: setup, winner, wins, names, arts, quick, arcade.
type ResultCard = (
    FightSetup,
    Option<usize>,
    [u8; 2],
    [String; 2],
    [Option<crate::uiscreen::MemImage>; 2],
    bool,
    bool,
);

trait ResultSource {
    fn result_card(&self, quick: bool, arcade: bool) -> ResultCard;
}

impl ResultSource for Match {
    fn result_card(&self, quick: bool, arcade: bool) -> ResultCard {
        let setup = self.setup().clone();
        let (n1, a1) = char_card(&setup.p1);
        let (n2, a2) = char_card(&setup.p2);
        (
            setup,
            self.winner(),
            self.world.round.wins,
            [n1, n2],
            [a1, a2],
            quick,
            arcade,
        )
    }
}

/// Display name and big art for a prepared character .def (from its cache manifest).
/// A catalogue fighter's portrait before its download: the face from the
/// portrait pack, when that pack is unpacked (else `None`).
fn catalog_face(id: &str) -> Option<crate::uiscreen::MemImage> {
    if let Some(own) = crate::cardart::full(id) {
        return crate::uiscreen::load_image(&own).ok();
    }
    let c = crate::catalog::get()?;
    let face = c
        .list(crate::catalog::Kind::Char)
        .into_iter()
        .find(|(i, _, _)| i.id.eq_ignore_ascii_case(id))?
        .0
        .face
        .clone()?;
    if !c.has_face(&face.file) {
        return None;
    }
    crate::uiscreen::load_image(&c.dir().join(&face.file)).ok()
}

pub(crate) fn char_card(def: &std::path::Path) -> (String, Option<crate::uiscreen::MemImage>) {
    // still being prepared: its id until then, and its catalogue portrait
    // once the portrait pack is unpacked
    if let Some((_, id)) = crate::prepare::pending_of(def) {
        return (crate::prepare::name_until_ready(&id), catalog_face(&id));
    }
    let found = rugen_content::manifest_for(def);
    let Some((dir, mut man)) = found else {
        return (
            def.file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default(),
            None,
        );
    };
    crate::panel::dress(&mut man);
    let file = man
        .art
        .clone()
        .or_else(|| man.portrait_big.as_ref().map(|p| p.file.clone()));
    let img = file.and_then(|f| {
        let got = crate::uiscreen::load_image(&dir.join(&f));
        got.inspect_err(|e| log::warn!("the picture of {}: {e:#}", man.id))
            .ok()
    });
    (man.display_name, img)
}

enum Screen {
    Blank,
    Title(Box<TitleScreen>),
    Options(Box<OptionsScreen>),
    /// TOML-driven screen from `motif/ui/`.
    Ui(Box<UiScreen>),
    Online(Box<OnlineScreen>),
    Select(Box<SelectScreen>),
    Versus(Box<VersusScreen>),
    Match(Box<Match>),
    /// A storyboard, and where to go once it ends.
    Story(Box<crate::storyboard::StoryScreen>, Box<Transition>),
}

/// A wall-clock gap longer than this between two frames is a suspend or a
/// stall: the game carries on instead of running the missed ticks.
const RESUME_GAP: Duration = Duration::from_millis(250);

/// Automated-run options.
#[derive(Default)]
pub struct Harness {
    pub shot: Option<PathBuf>,
    pub frames: Option<u32>,
    pub script: Option<Vec<Buttons>>,
    /// Second player's scripted inputs.
    pub script2: Option<Vec<Buttons>>,
    /// Write a replay of every match here (quick play) or into `replays/`.
    pub record: Option<PathBuf>,
    /// Raw keys to press: `(tick, key name, ticks held)` (`--keys 90:Enter,120:k*40`).
    pub keys: Vec<(u32, String, u32)>,
    /// Mouse actions at ticks (`--mouse 60:640,360,90:click`), window pixels.
    pub mouse: Vec<(u32, MouseAct)>,
    /// Online runs: scripts and `--frames` count only once the fight is on
    /// screen (the matchup before it takes as long as it takes), and the
    /// end of a script never quits (leaving mid-match would be a flee).
    pub in_match: bool,
    /// `rugen debug`: every local match runs with the fighter debugger.
    pub debug: bool,
    /// `--window WxH`: draw (and screenshot) at exactly this size, whatever
    /// size the window manager gives the window.
    pub window: Option<(u32, u32)>,
}

/// A point of the debugger panel (virtual units) in the fight's drawing
/// coordinates: the inverse of `Renderer::remap_since` for `cam` in `rect`.
fn debug_unmap(cam: &rugen_render::Camera, rect: [f32; 4], p: [f32; 2]) -> [f32; 2] {
    let (w, h) = (rect[2] - rect[0], rect[3] - rect[1]);
    let k = cam.zoom * (w / cam.screen[0]).max(h / cam.screen[1]);
    let mid = [(rect[0] + rect[2]) / 2.0, (rect[1] + rect[3]) / 2.0];
    [
        cam.center[0] + (p[0] - mid[0]) / k.max(1e-6),
        cam.center[1] + (p[1] - mid[1]) / k.max(1e-6),
    ]
}

/// One scripted mouse action (`--mouse`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MouseAct {
    Move(f32, f32),
    /// Press, released 3 ticks later.
    Click,
    Wheel(f32),
}

/// `--mouse "60:640,360,90:click,120:wheel=-1"`: the cursor moves to window
/// pixel `x,y`, clicks or turns the wheel at shell ticks.
pub fn parse_mouse(s: &str) -> Vec<(u32, MouseAct)> {
    let mut out = Vec::new();
    let mut parts = s.split(',').map(str::trim).peekable();
    while let Some(p) = parts.next() {
        let Some((n, what)) = p.split_once(':') else {
            continue;
        };
        let Ok(t) = n.trim().parse::<u32>() else {
            continue;
        };
        let act = if what == "click" {
            MouseAct::Click
        } else if let Some(w) = what.strip_prefix("wheel=") {
            match w.parse() {
                Ok(v) => MouseAct::Wheel(v),
                Err(_) => continue,
            }
        } else {
            match (what.parse::<f32>(), parts.next().map(str::parse::<f32>)) {
                (Ok(x), Some(Ok(y))) => MouseAct::Move(x, y),
                _ => continue,
            }
        };
        out.push((t, act));
    }
    out
}

/// `--keys "90:Enter,120:k*40"`: raw key presses at shell ticks, released
/// 3 ticks later (or after `*n` ticks: a held key).
pub fn parse_keys(s: &str) -> Vec<(u32, String, u32)> {
    s.split(',')
        .filter_map(|t| {
            let (n, k) = t.trim().split_once(':')?;
            let (k, hold) = match k.rsplit_once('*') {
                Some((k, h)) => (k, h.trim().parse().ok()?),
                None => (k, 3),
            };
            Some((n.trim().parse().ok()?, k.trim().to_string(), hold))
        })
        .collect()
}

pub struct Shell {
    config: Config,
    lib: Library,
    data_dir: PathBuf,
    /// The online match the current fight belongs to.
    online_match: Option<OnlineMatch>,
    /// The fight on screen is against a bot of an online bracket.
    bot_fight: Option<crate::botfight::BotFight>,
    /// ONLINE screen parked while its fighter pick (select screen) is open.
    parked_online: Option<Box<OnlineScreen>>,
    /// `rugen play --server`: the ONLINE screen drives itself.
    online_auto: Option<OnlineAuto>,
    /// Result reports in flight: (request, we won).
    reports: Vec<(
        rugen_net::online::Pending<rugen_net::online::ResultAck>,
        bool,
    )>,
    motif_dir: PathBuf,
    /// The owner's page is on: it is always [`OWNER_THEME`]'s.
    owner_page: bool,
    /// The active user theme's files, watched for live reload.
    theme_watch: Option<crate::themes::Watch>,
    /// `motif/lang/`, watched so a saved translation shows at once.
    lang_watch: crate::themes::Watch,
    /// `rugen debug`: the panel around the match (`ui/debug.toml`) and
    /// where the fight was drawn last frame (its camera, the view rectangle).
    debug_ui: Option<Box<UiScreen>>,
    debug_view: Option<(rugen_render::Camera, [f32; 4])>,
    gpu: Option<Gpu>,
    input: InputState,
    prev: [Buttons; 2],
    /// START held last tick, per player.
    prev_start: [bool; 2],
    audio: Option<Audio>,
    system: Option<SystemData>,
    screen: Screen,
    start: Option<Transition>,
    /// Quit when the match ends (launched with `rugen play`).
    quick: bool,
    tick_acc: Duration,
    last: Instant,
    harness: Harness,
    shot_armed: bool,
    ticks: u32,
    quit: bool,
    /// Replay to feed into the next match.
    replay: Option<crate::replay::Replay>,
    /// Arcade ladder or CHALLENGE run in progress.
    run: Option<crate::challenge::Run>,
    /// The last session's temporary fighters were looked at (first title).
    keep_checked: bool,
    fullscreen: bool,
    /// Black overlay alpha for screen fades (1 = black).
    fade: f32,
    /// Pause menu shown over a local match.
    pause: Option<Box<UiScreen>>,
    /// Match parked while its pause menu opened the options.
    parked: Option<Box<Match>>,
    /// Transition waiting for a TOML screen's leave animation.
    deferred: Option<Transition>,
    /// Options tab to open next (back from the controls page).
    reopen_tab: Option<usize>,
    /// Shell ticks for `--keys`, and harness key releases due.
    key_ticks: u32,
    key_releases: Vec<(u32, Key)>,
    /// The menu mouse beside the keyboard and pads (see [`crate::mouse`]).
    mouse: crate::mouse::MouseGate,
    /// Scripted mouse button releases (`--mouse` clicks).
    mouse_releases: Vec<u32>,
    /// Fingers and controls of a touch screen (see [`crate::touch`]).
    touch: crate::touch::Touch,
    /// The on-screen pad is what fingers drive right now.
    touch_pad: bool,
    /// The mouse over a fight that is watched: where it was, and 1 while its
    /// button is down.
    mouse_drag: Option<[f32; 3]>,
    /// The pad's editor, over everything else while it is open.
    touch_edit: Option<crate::touchedit::Editor>,
    /// The text box Android's dialog was opened for.
    #[cfg(target_os = "android")]
    text_dialog: Option<String>,
    /// A newer build waits for the title to be offered (once per build).
    #[cfg(target_os = "android")]
    offer_update: bool,
    /// Held menu directions per player (see [`crate::repeat`]).
    menu_repeat: [crate::repeat::Repeat; 2],
    /// Stats of the match being played (read-only observer).
    match_stats: crate::screeninfo::MatchStats,
    /// TRAINING tool settings, kept from one training match to the next.
    training_cfg: crate::training::TrainingCfg,
    /// The settings as rugen.toml holds them: the options screens preview
    /// edits live and only SAVE writes them (DISCARD goes back to these).
    saved: Config,
    /// Menu base keys held (arrows, Enter) that no player mapping claims.
    menu_keys: Buttons,
    /// Menu base keys pressed since the last tick (a quick tap still counts).
    menu_taps: Buttons,
    /// Ctrl (or Cmd) held: Ctrl+V pastes a room code.
    ctrl: bool,
    /// Mouse cursor visibility last applied to the window.
    cursor_shown: Option<bool>,
    /// Something changed since the last frame was drawn (a tick ran, a
    /// window event arrived): low-latency mode draws only then.
    dirty: bool,
    /// `RUGEN_LATENCY=1`: input-to-display latency measurements.
    latency: crate::latency::Probe,
    /// Low latency on a FIFO swapchain: ticks run inside the redraw, right
    /// after the vsync wait (acquire, simulate, draw, present).
    vsync_paced: bool,
    last_redraw: Instant,
    /// `RUGEN_FRAMESTATS=1`: per-phase frame timings.
    frame_stats: crate::framestats::Reporter,
    /// The screenpack's logo / intro storyboards were offered (first title).
    booted: bool,
    /// The TEAM MODE step's last choice per mode (VS MODE, WATCH).
    last_teams: Vec<(Mode, crate::teamstep::Choice)>,
    /// A fight whose fighter or stage is still being prepared in the
    /// background: the versus screen stays up (with a ring) until it is ready.
    waiting_fight: Option<FightSetup>,
    /// The fight on is the owner's test of a fighter.
    trying: bool,
    /// Harness: a mid-run screenshot due this frame (RUGEN_HARNESS_SHOTS).
    extra_shot: Option<PathBuf>,
    /// Harness: fights still to play again once this one ends (RUGEN_HARNESS_REMATCH).
    rematches_left: u32,
    /// The window title last set (the debug HUD's, set only when it changes).
    last_title: Option<String>,
    /// The next fight, loaded as the versus screen came up so its sprites
    /// go to the GPU while the screen shows (keyed by the setup it is for).
    warm_fight: Option<(String, Config, Box<Match>)>,
}

/// What a fight loaded ahead on the versus screen is good for: this setup
/// (plain data; its debug form is the key) with the settings it was loaded with.
fn warm_key(setup: &FightSetup) -> String {
    format!("{setup:?}")
}

/// `RUGEN_HARNESS_FAST=n`: ticks per drawn frame instead of the wall clock.
fn harness_fast() -> Option<u32> {
    static V: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    *V.get_or_init(|| {
        std::env::var("RUGEN_HARNESS_FAST")
            .ok()
            .and_then(|v| v.parse().ok())
            .filter(|n| *n > 0)
    })
}

/// `RUGEN_HARNESS_SHOTS=t1,t2,...`: extra screenshots at those ticks.
fn harness_shots() -> &'static [u32] {
    static V: std::sync::OnceLock<Vec<u32>> = std::sync::OnceLock::new();
    V.get_or_init(|| {
        std::env::var("RUGEN_HARNESS_SHOTS")
            .unwrap_or_default()
            .split(',')
            .filter_map(|t| t.trim().parse().ok())
            .collect()
    })
}

impl Shell {
    /// Start on a self-driving ONLINE screen (`rugen play --server --room`).
    pub fn with_online_auto(mut self, auto: OnlineAuto) -> Self {
        self.online_auto = Some(auto);
        self
    }

    pub fn new(
        config: Config,
        lib: Library,
        start: Transition,
        quick: bool,
        harness: Harness,
        replay: Option<crate::replay::Replay>,
    ) -> Self {
        let mut lib = lib;
        lib.keep_originals = config.content.keep_originals;
        crate::themes::init(&lib);
        crate::lang::load(&lib.assets, &config.interface.lang);
        crate::cardframe::start(&lib.assets);
        // convert and verify what is new in chars/ and stages/ in the
        // background while the title shows (crate::prepare); menus show
        // what is not ready yet and wait only for a fighter that is picked
        crate::paint::start(&lib);
        if !quick {
            lib.tidy();
            crate::prepare::start(&lib);
            crate::panel::read_kept(&lib);
            crate::catalog::start(&lib);
        }
        let data_dir = lib.data_dir();
        let motif_dir = lib.motif_dir_for(&config.video.theme);
        let lang_watch = crate::themes::Watch::new(&crate::lang::dir(&lib.assets));
        crate::jukebox::open(&lib.root, crate::uiscreen::has_player(&motif_dir));
        let config_fullscreen = config.video.fullscreen;
        let mut touch = crate::touch::Touch::default();
        touch.dress(&motif_dir);
        let system = match SystemData::load(&motif_dir, &data_dir) {
            Ok(s) => Some(s),
            Err(e) => {
                log::warn!("system.def not loaded: {e:#}");
                None
            }
        };
        let audio = match Audio::new() {
            Ok(mut a) => {
                a.set_master_volume(config.audio.master);
                a.set_music_volume(config.audio.music);
                Some(a)
            }
            Err(e) => {
                log::warn!("audio disabled: {e}");
                None
            }
        };
        Self {
            input: {
                let mut i = InputState::new(&config.input);
                let deck = crate::deck::active(&config.video.profile);
                i.set_deck(deck);
                crate::deck::set_ui(deck);
                i
            },
            saved: config.clone(),
            config,
            lib,
            data_dir,
            owner_page: false,
            theme_watch: crate::themes::is_user(&motif_dir)
                .then(|| crate::themes::Watch::new(&motif_dir)),
            lang_watch,
            debug_ui: None,
            debug_view: None,
            motif_dir,
            gpu: None,
            prev: [Buttons::default(); 2],
            prev_start: [false; 2],
            audio,
            system,
            screen: Screen::Blank,
            start: Some(start),
            quick,
            tick_acc: Duration::ZERO,
            last: Instant::now(),
            harness,
            shot_armed: false,
            ticks: 0,
            quit: false,
            replay,
            run: None,
            keep_checked: false,
            fullscreen: config_fullscreen,
            online_match: None,
            bot_fight: None,
            parked_online: None,
            online_auto: None,
            reports: Vec::new(),
            fade: 1.0,
            pause: None,
            parked: None,
            deferred: None,
            reopen_tab: None,
            key_ticks: 0,
            key_releases: Vec::new(),
            mouse: crate::mouse::MouseGate::default(),
            mouse_releases: Vec::new(),
            touch,
            touch_pad: false,
            mouse_drag: None,
            touch_edit: None,
            #[cfg(target_os = "android")]
            text_dialog: None,
            #[cfg(target_os = "android")]
            offer_update: false,
            menu_repeat: Default::default(),
            match_stats: Default::default(),
            training_cfg: Default::default(),
            menu_keys: Buttons::default(),
            menu_taps: Buttons::default(),
            ctrl: false,
            cursor_shown: None,
            dirty: true,
            latency: crate::latency::Probe::new(),
            vsync_paced: false,
            last_redraw: Instant::now(),
            frame_stats: crate::framestats::Reporter::default(),
            booted: false,
            last_teams: Vec::new(),
            waiting_fight: None,
            trying: false,
            extra_shot: None,
            rematches_left: std::env::var("RUGEN_HARNESS_REMATCH")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
            last_title: None,
            warm_fight: None,
        }
    }

    /// A menu is on screen (everything but a running fight; the pause menu counts).
    fn in_menu(&self) -> bool {
        !matches!(self.screen, Screen::Match(_)) || self.pause.is_some()
    }

    /// Show the mouse cursor only where it does something: menus with
    /// `[input] mouse` on, while the mouse (not a key or pad) drives them.
    fn update_cursor(&mut self) {
        let want = self.config.input.mouse
            && (self.in_menu() || self.debug_ui.is_some())
            && self.harness.script.is_none()
            && self.mouse.visible();
        if self.cursor_shown == Some(want) {
            return;
        }
        let Some(g) = &self.gpu else { return };
        g.window.set_cursor_visible(want);
        self.cursor_shown = Some(want);
        if !want {
            // forget the last position so a still cursor cannot hold a hover
            match &mut self.screen {
                Screen::Ui(u) => u.mouse(MouseEvent::Left),
                Screen::Online(o) => o.mouse(MouseEvent::Left),
                _ => {}
            }
            if let Some(p) = self.pause.as_mut() {
                p.mouse(MouseEvent::Left);
            }
        }
    }

    /// Hand a mouse event to the screen that takes it: the pause menu over
    /// a match, a UI screen or the online screen.
    fn mouse_to_screen(&mut self, ev: MouseEvent) {
        let mut watching = None;
        match &mut self.screen {
            Screen::Match(_) => {
                if let Some(p) = self.pause.as_mut() {
                    p.mouse(ev);
                } else if let Some(du) = self.debug_ui.as_mut() {
                    du.mouse(ev);
                } else {
                    watching = Some(ev);
                }
            }
            Screen::Ui(u) => u.mouse(ev),
            Screen::Online(o) => o.mouse(ev),
            _ => {}
        }
        if let Some(ev) = watching {
            self.mouse_watches(ev);
        }
    }

    /// The mouse over a fight that is only watched: dragging turns an arena's
    /// camera, the wheel brings it nearer.
    fn mouse_watches(&mut self, ev: MouseEvent) {
        use crate::touch::glance::Seen;
        let h = self.gpu.as_ref().map_or(1, |g| g.renderer.size().1).max(1) as f32;
        let Screen::Match(m) = &mut self.screen else {
            return;
        };
        match ev {
            MouseEvent::Move(x, y) => {
                if let Some(from) = self.mouse_drag.as_mut().filter(|d| d[2] > 0.0) {
                    m.look(Seen::Turn([(x - from[0]) / h, (y - from[1]) / h]));
                }
                let down = self.mouse_drag.map_or(0.0, |d| d[2]);
                self.mouse_drag = Some([x, y, down]);
            }
            MouseEvent::Button(down) => {
                let [x, y, _] = self.mouse_drag.unwrap_or_default();
                self.mouse_drag = Some([x, y, f32::from(down)]);
            }
            MouseEvent::Wheel(l) => m.look(Seen::Near(libm::powf(1.1, l))),
            _ => self.mouse_drag = None,
        }
    }

    /// The cursor moved (window pixels); it hovers only once it really moves.
    fn mouse_moved(&mut self, x: f32, y: f32) {
        if self.mouse.moved(x, y, u64::from(self.key_ticks)) {
            self.mouse_to_screen(MouseEvent::Move(x, y));
        }
    }

    /// A click or a wheel turn wakes the mouse where it rests.
    fn mouse_wake(&mut self) {
        if let Some((x, y)) = self.mouse.pressed(u64::from(self.key_ticks)) {
            self.mouse_to_screen(MouseEvent::Move(x, y));
        }
    }

    fn mouse_button(&mut self, down: bool) {
        if down {
            self.mouse_wake();
        }
        self.mouse_to_screen(MouseEvent::Button(down));
    }

    fn mouse_wheel(&mut self, lines: f32) {
        self.mouse_wake();
        self.mouse_to_screen(MouseEvent::Wheel(lines));
    }

    /// A key or pad press: the keyboard takes the focus back from the mouse.
    fn mouse_yields(&mut self) {
        if self.mouse.keyboard() {
            self.mouse_to_screen(MouseEvent::Left);
        }
    }

    /// A scroller that follows the finger is at this spot of the screen.
    fn glides_at(&self, x: f32, y: f32) -> bool {
        match &self.screen {
            Screen::Ui(u) => u.glides_at(x, y),
            Screen::Online(o) => o.glides_at(x, y),
            _ => false,
        }
    }

    /// Fingers drive the on-screen pad here; elsewhere they tap the menus.
    /// What TAG's button is in the fight on screen, when up and down walk
    /// there (in depth, on a free floor): it jumps.
    fn depth_fight(&self) -> Option<&'static str> {
        match &self.screen {
            Screen::Match(m) if m.world.in_depth() || m.world.in_free() => Some(t("special.jump")),
            _ => None,
        }
    }

    /// The pad follows the fight on screen: an arena has buttons of its own.
    fn sync_fight(&mut self) {
        self.touch.depth = self.depth_fight();
        self.touch.look = self.config.game.arena_still;
        self.touch.arena = match &mut self.screen {
            Screen::Match(m) if !m.watched() => {
                let i = m.own_fighter();
                m.world.pad_view(i)
            }
            _ => None,
        };
    }

    fn wants_pad(&self) -> bool {
        self.pause.is_none()
            && self.debug_ui.is_none()
            && !matches!(self.screen, Screen::Ui(_) | Screen::Online(_))
    }

    /// The menu fingers tap (see [`crate::touch::Menu`]).
    fn touch_menu(&self) -> crate::touch::Menu {
        use crate::touch::Menu;
        // (Strike's headings make way for it)
        let strike = self.motif_dir.ends_with("strike");
        match &self.screen {
            _ if (self.pause.is_some() || self.debug_ui.is_some()) && strike => Menu::Aside,
            _ if self.pause.is_some() => Menu::Pause,
            // (over a notice the corner button closes it)
            Screen::Ui(u) if u.kind == UiKind::Title && !u.covered() => Menu::Title,
            Screen::Ui(u) if matches!(u.kind, UiKind::Select(_)) => Menu::Select,
            // (Strike has a picture where the others have it)
            Screen::Ui(u) if u.kind == UiKind::Versus && strike => Menu::Build,
            Screen::Ui(u) if strike && u.kind != UiKind::Title && u.kind != UiKind::Build => {
                Menu::Aside
            }
            Screen::Ui(u) if u.kind == UiKind::Stages => Menu::Stages,
            Screen::Ui(u) if u.kind == UiKind::Build => Menu::Build,
            Screen::Online(o) => {
                let (w, h) = self.gpu.as_ref().map_or((16, 9), |g| g.renderer.size());
                match o.touch_menu() {
                    // (on a wide screen the names leave the corner free)
                    Menu::Matchup if strike && w * 9 >= h * 18 => Menu::Aside,
                    Menu::Matchup => Menu::Matchup,
                    _ if strike => Menu::Aside,
                    menu => menu,
                }
            }
            _ => Menu::Other,
        }
    }

    /// A finger on a touch screen (window pixels).
    fn finger(&mut self, f: crate::touch::Finger) {
        use crate::touch::MenuAct;
        let Some((w, h)) = self.gpu.as_ref().map(|g| g.renderer.size()) else {
            return;
        };
        let (w, h) = (w as f32, h as f32);
        if let Some(e) = self.touch_edit.as_mut() {
            let done = e.event(f, w, h);
            self.close_touch_edit(done);
            return;
        }
        self.sync_touch();
        // the score board is up: any finger is START, which goes on
        if self.touch_pad && matches!(&self.screen, Screen::Match(m) if m.board_up()) {
            let down = f.phase != crate::touch::Phase::Up;
            self.input
                .set_touch(if down { crate::input::START_BIT } else { 0 });
            return;
        }
        if self.touch_pad
            && let Screen::Match(m) = &mut self.screen
            && m.watched()
        {
            self.touch.arena = None;
            let l = self.touch.layout(w, h, &self.config.touch);
            let start = crate::touch::Touch::start_disc(&l);
            let on = start.is_some_and(|d| libm::hypotf(f.x - d.x, f.y - d.y) <= d.r * 1.3);
            let now = Instant::now();
            if let Some(seen) = self.touch.glance.event(f, h, on, now) {
                m.look(seen);
            }
            let start = self.touch.glance.start_held();
            self.input
                .set_touch(if start { crate::input::START_BIT } else { 0 });
            return;
        }
        if self.touch_pad {
            if !self.config.touch.pad {
                return;
            }
            self.sync_fight();
            let l = self.touch.layout(w, h, &self.config.touch);
            self.touch.pad.event(f, &l);
            let ([dx, dy], back) = self.touch.pad.look();
            if let Screen::Match(m) = &mut self.screen {
                if back {
                    m.feel.reset();
                } else {
                    m.feel.drag([dx / h, dy / h]);
                }
            }
            self.touch.macros.hold(self.touch.pad.macros(&l));
            self.input.set_touch(self.touch.pad.mask(&l));
            return;
        }
        let menu = self.touch_menu();
        if f.phase == crate::touch::Phase::Down {
            self.touch.gesture.down(self.glides_at(f.x, f.y));
        }
        for act in self.touch.gesture.event(f, w, h, menu) {
            match act {
                MenuAct::Hover(x, y) => self.mouse_moved(x, y),
                MenuAct::Click(x, y) => {
                    self.mouse_moved(x, y);
                    self.mouse_button(true);
                    self.mouse_releases.push(self.key_ticks + 3);
                }
                MenuAct::Wheel(lines) => self.mouse_wheel(lines),
                MenuAct::Grab(x, y) => self.mouse_to_screen(MouseEvent::Grab(x, y)),
                MenuAct::Pull(x, y) => self.mouse_to_screen(MouseEvent::Pull(x, y)),
                MenuAct::Pinch(k) => self.mouse_to_screen(MouseEvent::Pinch(k)),
                MenuAct::Release => self.mouse_to_screen(MouseEvent::Release),
                MenuAct::Back => self.escape(),
                // Android keeps chars/ and stages/ out of most apps' reach
                MenuAct::Import => {
                    #[cfg(target_os = "android")]
                    crate::android::import();
                    #[cfg(not(target_os = "android"))]
                    crate::themes::open_folder(&self.lib.chars_dir());
                }
            }
        }
    }

    /// Open the pad's editor over the current screen.
    fn open_touch_edit(&mut self) {
        self.touch.release();
        self.input.release_all();
        self.touch_edit = Some(crate::touchedit::Editor::new(self.config.touch.clone()));
    }

    /// The editor is done: SAVE writes `[touch]` alone (other settings being
    /// tried out in the options stay unsaved).
    fn close_touch_edit(&mut self, done: crate::touchedit::Outcome) {
        use crate::touchedit::Outcome;
        if done == Outcome::Stay {
            return;
        }
        let Some(e) = self.touch_edit.take() else {
            return;
        };
        self.touch.release();
        if let Some(g) = self.gpu.as_mut() {
            self.touch.drop_words(&mut g.renderer);
        }
        if done == Outcome::Cancel {
            return;
        }
        self.config.touch = e.cfg;
        self.saved.touch = self.config.touch.clone();
        if let Screen::Ui(u) = &mut self.screen {
            u.config.touch = self.config.touch.clone();
            if let Some(sys) = self.system.as_ref() {
                u.refresh_data(sys);
            }
        }
        match self.saved.save(&self.lib.root) {
            Ok(()) => log::info!("touch controls saved to rugen.toml"),
            Err(e) => log::warn!("touch controls not saved: {e}"),
        }
    }

    /// Macros of several steps are for local play: online they would throw
    /// a special at one touch.
    fn macro_sequences(&self) -> bool {
        !matches!(&self.screen, Screen::Match(m) if m.is_net())
    }

    /// Switching between pad and menu forgets the fingers: the one that
    /// opened a menu must not press what is under it there.
    fn sync_touch(&mut self) {
        let pad = self.wants_pad();
        if pad != self.touch_pad {
            self.touch_pad = pad;
            self.touch.release();
            self.input.set_touch(0);
        }
    }

    /// Hand over what the Android activity reported since the last loop.
    #[cfg(target_os = "android")]
    fn host_events(&mut self) {
        use crate::android::{HostEvent, take_events};
        for e in take_events() {
            self.dirty = true;
            match e {
                HostEvent::Finger(f) => self.finger(f),
                HostEvent::Key(k, down) => self.key(&k, down),
                HostEvent::PadKey {
                    id,
                    name,
                    code,
                    pressed,
                } => self.input.native_key(id, &name, code, pressed),
                HostEvent::PadAxes { id, name, axes } => self.input.native_axes(id, &name, axes),
                HostEvent::PadGone(id) => self.input.native_gone(id),
                HostEvent::Text(t) => self.dialog_text(t),
                HostEvent::Imported => {
                    let n = crate::prepare::add_new(&self.lib);
                    log::info!("import: {n} new fighters and stages");
                }
                // never out of a fight
                HostEvent::Link(url) if !self.is_match() => match crate::link::parse(&url) {
                    Ok(crate::link::Link::Watch(code)) => {
                        self.follow(Transition::OnlineWatch(code));
                    }
                    Ok(crate::link::Link::Server { host, room }) => {
                        self.follow(Transition::OnlineServer(host, room));
                    }
                    Err(e) => log::warn!("{url}: {e}"),
                },
                HostEvent::Link(url) => log::info!("{url}: ignored during a match"),
                HostEvent::Update(v) => {
                    log::info!("update: {v} is out");
                    self.offer_update |= crate::update::found(v);
                }
                HostEvent::Destroyed => self.quit = true,
            }
        }
        // never over a fight or a half-filled screen
        if self.offer_update && matches!(&self.screen, Screen::Ui(u) if u.kind == UiKind::Title) {
            self.offer_update = false;
            crate::android::show_update();
        }
        // a text box started (or moved on to another one): ask for its text
        let edited = self.edited();
        if edited.as_ref().map(|e| &e.id) != self.text_dialog.as_ref() {
            if let Some(e) = &edited {
                crate::android::edit_text(&e.text, e.secret);
            }
            self.text_dialog = edited.map(|e| e.id);
        }
    }

    /// The text box being edited on screen.
    #[cfg(target_os = "android")]
    fn edited(&self) -> Option<rugen_ui::Edited> {
        match &self.screen {
            Screen::Ui(u) => u.edited(),
            Screen::Online(o) => o.edited(),
            _ => None,
        }
    }

    /// The text dialog closed: type its text over the box's and confirm, as a
    /// keyboard would; cancelled, leave the box as it was.
    #[cfg(target_os = "android")]
    fn dialog_text(&mut self, text: Option<String>) {
        let Some(old) = self.edited() else {
            return;
        };
        let mut tap = |k: Key| {
            self.key(&k, true);
            self.key(&k, false);
        };
        let Some(text) = text else {
            tap(Key::Named(NamedKey::ArrowDown));
            return;
        };
        for _ in old.text.chars() {
            tap(Key::Named(NamedKey::Backspace));
        }
        for c in text.chars() {
            tap(Key::Character(c.to_string().into()));
        }
        // a box may have confirmed itself on its last character
        if self.edited().is_some_and(|e| e.id == old.id) {
            let enter = Key::Named(NamedKey::Enter);
            self.key(&enter, true);
            self.key(&enter, false);
        }
        self.text_dialog = None;
    }

    /// The window lost the focus (the Steam button, another window, a
    /// suspend): a local fight pauses instead of running on unattended.
    /// Never in a scripted harness run (its window may lose the focus).
    fn pause_on_focus_loss(&mut self) {
        let h = &self.harness;
        if h.frames.is_some() || h.script.is_some() || !h.keys.is_empty() || self.pause.is_some() {
            return;
        }
        let Screen::Match(m) = &mut self.screen else {
            return;
        };
        if m.is_net() || m.is_watch() {
            return;
        }
        if self.debug_ui.is_some() {
            m.hold();
            return;
        }
        if !m.is_tutorial() && !m.world.round.match_over && m.world.round.round_state() == 2 {
            log::info!("window lost the focus: match paused");
            self.open_pause(0);
        }
    }

    /// Open the pause menu over the current match (local matches only); `side` paused.
    fn open_pause(&mut self, side: usize) {
        let Screen::Match(m) = &mut self.screen else {
            return;
        };
        if m.is_net() || !UiScreen::available(&self.motif_dir, UiKind::Pause) {
            return;
        }
        let Some(sys) = self.system.as_ref() else {
            return;
        };
        // freeze the current frame under the menu
        let scene = self.gpu.as_mut().map(|g| {
            let r = &mut g.renderer;
            m.refresh_gpu(r);
            r.begin();
            // the menu covers the fight, not the bars: freeze it without them
            m.hud_hidden = true;
            let (cam, clear) = m.render(r);
            m.hud_hidden = false;
            let (w, h) = r.size();
            (w, h, r.end_to_image(&cam, clear, w, h))
        });
        let setup = m.setup().clone();
        let def = if side == 0 { &setup.p1 } else { &setup.p2 };
        let (name, art) = char_card(def);
        let (cmd, mut moves) = crate::screeninfo::move_list(def);
        // buttons as this player presses them: `[A]` → `[J]` (or the pad's)
        let keys =
            crate::keylabel::Labels::new(&self.config.input, side, self.input.devices()[side]);
        crate::screeninfo::relabel(&mut moves, |b| keys.button(b));
        // the menu stops a recording (what was recorded stays)
        if let Some(t) = m.training.as_mut() {
            t.stop_recording();
        }
        let start =
            crate::keylabel::Labels::new(&self.config.input, 0, self.input.devices()[0]).start();
        let training = m.training.as_ref().map(|t| crate::uiscreen::TrainingInfo {
            cfg: t.cfg.clone(),
            slots: t.slot_frames(),
            start: start.clone(),
            debugger: m.debugger.is_some(),
            fighters: [0, 1].map(|i| {
                let w = &m.world;
                w.players
                    .get(i)
                    .and_then(|p| w.data.get(p.data))
                    .map(|d| d.display_name.clone())
                    .unwrap_or_default()
            }),
        });
        let info = crate::uiscreen::PauseInfo {
            side,
            name,
            art,
            cmd,
            moves,
            scene,
            mode: setup.mode.filter(|_| !setup.tutorial),
            training,
            counts: self.bot_fight.is_some(),
            arena: m.world.in_free(),
        };
        match UiScreen::load_pause(
            &self.motif_dir,
            &self.lib.root,
            sys,
            &self.config,
            &self.lib,
            info,
        ) {
            Ok(u) => self.pause = Some(Box::new(u)),
            Err(e) => log::warn!("ui/pause.toml: {e:#}"),
        }
    }

    pub fn run(mut self) -> anyhow::Result<()> {
        let event_loop = crate::gpu::event_loop()?;
        event_loop.set_control_flow(ControlFlow::Poll);
        event_loop.run_app(&mut self)?;
        Ok(())
    }

    /// Leaving the options: apply what is left, then carry out a SAVE /
    /// DISCARD picked on the way out.
    fn apply_options(&mut self) {
        if let Some(c) = self.take_options_config()
            && self.apply_config(c)
        {
            self.reload_motif();
        }
        self.settings_request();
    }

    /// SAVE writes the edited settings to rugen.toml; DISCARD puts the live
    /// settings back to what rugen.toml holds.
    fn settings_request(&mut self) {
        let Screen::Ui(u) = &mut self.screen else {
            return;
        };
        let Some(req) = u.take_request() else {
            return;
        };
        let edited = u.config.clone();
        let theme_changed = match req {
            crate::uiscreen::SaveRequest::Save => {
                u.dirty = false;
                let changed = self.apply_config(edited);
                self.save_config();
                self.saved = self.config.clone();
                if let (Screen::Ui(u), Some(sys)) = (&mut self.screen, self.system.as_ref()) {
                    u.saved(sys);
                }
                changed
            }
            crate::uiscreen::SaveRequest::Discard => {
                let back = self.saved.clone();
                u.config = back.clone();
                u.dirty = false;
                log::info!("settings: unsaved changes discarded");
                self.apply_config(back)
            }
        };
        if theme_changed {
            self.reload_motif();
        }
    }

    /// Options / controls on screen: whether their edits differ from rugen.toml.
    fn track_unsaved(&mut self) {
        if let (Screen::Ui(u), Some(sys)) = (&mut self.screen, self.system.as_ref())
            && matches!(u.kind, UiKind::Options | UiKind::Controls)
        {
            let unsaved = u.config != self.saved;
            u.set_unsaved(unsaved, sys);
        }
    }

    /// Classic (flat motif) options: no save button, leaving saves.
    fn save_classic_options(&mut self) {
        if matches!(self.screen, Screen::Options(_)) {
            self.apply_options();
            self.save_config();
            self.saved = self.config.clone();
        }
    }

    /// The options screen's config when it changed since the last call.
    fn take_options_config(&mut self) -> Option<Config> {
        match &mut self.screen {
            Screen::Options(o) if o.dirty => {
                o.dirty = false;
                Some(o.config.clone())
            }
            Screen::Ui(u) if matches!(u.kind, UiKind::Options | UiKind::Controls) && u.dirty => {
                u.dirty = false;
                Some(u.config.clone())
            }
            _ => None,
        }
    }

    /// Options screens: every change takes effect the tick it is made (theme,
    /// window, audio, bindings; gameplay values on the next fight) as a
    /// preview; SAVE writes it to rugen.toml.
    fn live_options(&mut self) {
        if let Some(config) = self.take_options_config()
            && self.apply_config(config)
        {
            self.reload_motif();
            self.reopen_options();
        }
        // an Arena Brawl's switches are kept as they are pressed
        if let Screen::Ui(u) = &mut self.screen
            && u.kind == UiKind::Special
            && std::mem::take(&mut u.dirty)
        {
            for id in crate::special::RULES {
                let mut to = u.config.game.clone();
                let on = to.brawl_rule(id).is_some_and(|b| *b);
                for c in [&mut self.config.game, &mut self.saved.game] {
                    if let Some(b) = c.brawl_rule(id) {
                        *b = on;
                    }
                }
            }
            if let Err(e) = self.saved.save(&self.lib.root) {
                log::warn!("the arena's switches not saved: {e}");
            }
        }
        self.settings_request();
        self.track_unsaved();
    }

    /// Re-open the options in the theme just switched to, on the same tab and row.
    fn reopen_options(&mut self) {
        let (tab, focus) = match &self.screen {
            Screen::Ui(u) => (u.options_tab(), u.focus_key()),
            _ => (crate::settings::INTERFACE_TAB, None),
        };
        self.reopen_tab = Some(tab);
        self.transition(Transition::Options);
        self.fade = 0.0;
        if let (Screen::Ui(u), Some(key)) = (&mut self.screen, focus) {
            u.restore_focus(&key);
        }
        self.play_system_music("title");
    }

    /// Make `config` the live one: bindings, volumes, window size and
    /// fullscreen follow at once. True when the UI theme or the Steam Deck
    /// profile changed (the screens reload: fonts and layouts follow it).
    fn apply_config(&mut self, config: Config) -> bool {
        let theme_changed = !self
            .config
            .video
            .theme
            .trim()
            .eq_ignore_ascii_case(config.video.theme.trim());
        let lang_changed = crate::lang::resolve(&self.config.interface.lang)
            != crate::lang::resolve(&config.interface.lang);
        self.config = config;
        if lang_changed {
            crate::lang::load(&self.lib.assets, &self.config.interface.lang);
        }
        self.input.rebind(&self.config.input);
        let deck = crate::deck::active(&self.config.video.profile);
        self.input.set_deck(deck);
        let deck_changed = crate::deck::ui() != deck;
        crate::deck::set_ui(deck);
        if let Some(a) = self.audio.as_mut() {
            a.set_master_volume(self.config.audio.master);
            a.set_music_volume(self.config.audio.music);
        }
        if let Some(g) = self.gpu.as_mut()
            && !self.fullscreen
            && !self.config.video.fullscreen
        {
            // logical pixels, like the size the window was created with
            let want = winit::dpi::LogicalSize::new(
                self.config.video.width.max(320),
                self.config.video.height.max(240),
            );
            let have: winit::dpi::LogicalSize<u32> =
                g.window.inner_size().to_logical(g.window.scale_factor());
            if have != want {
                // applied at once (Wayland): no Resized event follows
                if let Some(s) = g.window.request_inner_size(want) {
                    g.renderer.resize(s.width, s.height);
                    crate::machine::set_display(s.width, s.height);
                }
            }
        }
        if let Some(g) = self.gpu.as_mut() {
            let scale = self
                .config
                .video
                .render_scale_value(g.renderer.lowspec_hint());
            g.renderer.set_render_scale(scale);
        }
        if self.fullscreen != self.config.video.fullscreen {
            self.fullscreen = self.config.video.fullscreen;
            if let Some(g) = &self.gpu {
                g.window.set_fullscreen(
                    self.fullscreen
                        .then_some(winit::window::Fullscreen::Borderless(None)),
                );
            }
        }
        theme_changed || deck_changed || lang_changed
    }

    fn save_config(&self) {
        match self.config.save(&self.lib.root) {
            Ok(()) => log::info!("settings saved to rugen.toml"),
            Err(e) => log::warn!("settings not saved: {e}"),
        }
    }

    /// Switch to the configured UI theme: new motif dir, screenpack and fonts.
    fn reload_motif(&mut self) {
        let theme = if self.owner_page {
            OWNER_THEME
        } else {
            &self.config.video.theme
        };
        self.motif_dir = self.lib.motif_dir_for(theme);
        match SystemData::load(&self.motif_dir, &self.data_dir) {
            Ok(s) => self.system = Some(s),
            Err(e) => log::warn!("system.def not loaded: {e:#}"),
        }
        self.theme_watch = crate::themes::is_user(&self.motif_dir)
            .then(|| crate::themes::Watch::new(&self.motif_dir));
        self.touch.dress(&self.motif_dir);
        self.open_jukebox();
        log::info!("ui theme: {}", self.motif_dir.display());
    }

    /// A file of the active user theme was saved: reload `system.def` (fonts,
    /// sprites) and the screens on display in place.
    fn live_reload_theme(&mut self) {
        log::info!("theme: {} changed, reloading", self.motif_dir.display());
        self.touch.dress(&self.motif_dir);
        match SystemData::load(&self.motif_dir, &self.data_dir) {
            Ok(s) => self.system = Some(s),
            Err(e) => log::warn!("theme: system.def not loaded: {e:#}"),
        }
        let Some(sys) = self.system.as_ref() else {
            return;
        };
        let mut r = self.gpu.as_mut().map(|g| &mut g.renderer);
        if let Screen::Ui(u) = &mut self.screen {
            u.reload_theme(r.as_deref_mut(), sys, &self.lib);
        }
        if let Some(p) = self.pause.as_mut() {
            p.reload_theme(r.as_deref_mut(), sys, &self.lib);
        }
        if let Screen::Online(o) = &mut self.screen {
            o.reload_theme(r);
        }
    }

    /// The songs of the menus, when the player's theme can work them.
    fn open_jukebox(&self) {
        let motif = self.lib.motif_dir_for(&self.config.video.theme);
        crate::jukebox::open(&self.lib.root, crate::uiscreen::has_player(&motif));
    }

    /// system.def `[Music]`: `<screen>.bgm`, `<screen>.bgm.volume`, `<screen>.bgm.loop`.
    fn play_system_music(&mut self, screen: &str) {
        let own = crate::music::for_screen(&self.lib.root, screen).is_some();
        if crate::jukebox::enter(own) {
            return;
        }
        let Some(sys) = self.system.as_ref() else {
            return;
        };
        let Some(audio) = self.audio.as_mut() else {
            return;
        };
        if let Some(p) = crate::music::for_screen(&self.lib.root, screen) {
            audio.play_music(Some(&p), 1.0, true);
            return;
        }
        let def = rugen_formats::def::Def::open(&sys.def_path).ok();
        let music = def.as_ref().and_then(|d| d.section("music"));
        let name = music
            .and_then(|m| m.raw(&format!("{screen}.bgm")))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if name.is_empty() {
            audio.stop_music();
            return;
        }
        let volume = music
            .and_then(|m| m.f32(&format!("{screen}.bgm.volume")))
            .unwrap_or(100.0)
            / 100.0;
        let looping = music
            .and_then(|m| m.i32(&format!("{screen}.bgm.loop")))
            .unwrap_or(1)
            != 0;
        let root = self.data_dir.parent().unwrap_or(&self.data_dir);
        let path = [root.join(&name), self.data_dir.join(&name)]
            .into_iter()
            .find(|p| p.exists());
        audio.play_music(path.as_deref(), volume, looping);
    }

    /// A ladder mode's fighter select is done: the run starts with P1's
    /// pick. The select's opponent is the first one, except in Boss Rush,
    /// where the first boss is.
    /// Returns the transition to take instead of the select's own (its
    /// fight with the run's rules).
    fn start_run(&mut self, mode: Mode, next: Transition) -> Transition {
        let Transition::Versus(setup, sides) = next else {
            return next;
        };
        let name = rugen_content::manifest_for(&setup.p1)
            .map(|(_, m)| m.display_name)
            .unwrap_or_default();
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0x9e37_79b9, |d| d.subsec_nanos());
        let mut run =
            crate::challenge::Run::new(mode, setup.p1.clone(), setup.ids[0].clone(), name, seed);
        run.p1_colours = setup.sim.picked.map_or([0; 4], |c| c[0]);
        // (the select draws from everybody, P1's own fighter too)
        let mirror = mode.is_arcade() && setup.ids[0].eq_ignore_ascii_case(&setup.ids[1]);
        if !mirror {
            run.met(&setup.ids[1]);
        }
        run.keep_fight(&setup);
        run.p1_support = setup.teams.as_ref().and_then(|t| t.supports[0].clone());
        if mode == Mode::Survival && self.config.game.survival_rpg {
            run.rpg = Some(Default::default());
        }
        if mode == Mode::Tournament {
            // the cup's field: P1 (and P1's team) and the ready fighters the
            // dice pick from, in teams of P1's size
            use rugen_sim::team::TeamMode;
            let cup = self.config.tournament.clamped();
            let team_mode = setup.teams.as_ref().map_or(TeamMode::Single, |t| t.mode[0]);
            let (p1_partners, p1_partner_ids) = match (&setup.teams, team_mode) {
                (Some(t), m) if m != TeamMode::Single => (t.partners[0].clone(), t.ids[0].clone()),
                _ => (Vec::new(), Vec::new()),
            };
            let per = 1 + p1_partner_ids.len();
            let mut p1_team = vec![setup.ids[0].clone()];
            p1_team.extend(p1_partner_ids);
            // the cup's rules (cups.rs): its bosses, its listed entrants, its stages
            let cups = crate::cups::all(&self.lib.root);
            let def = crate::cups::find(&cups, &cup.cup);
            let (boss_line, flagged) = crate::challenge::bosses(&self.lib);
            let boss = match def.as_ref().map(|d| &d.final_) {
                Some(crate::cups::Final::Boss(Some(id))) => Some(id.clone()),
                Some(crate::cups::Final::Boss(None)) => boss_line.last().cloned(),
                _ => None,
            }
            .filter(|b| !p1_team.iter().any(|m| m.eq_ignore_ascii_case(b)));
            let bosses = cup.bosses.or(def.as_ref().map(|d| d.bosses));
            let no_bosses = flagged && bosses != Some(true);
            let left_out = |id: &str| {
                p1_team.iter().any(|m| m.eq_ignore_ascii_case(id))
                    || boss.as_ref().is_some_and(|b| b.eq_ignore_ascii_case(id))
                    || (no_bosses && boss_line.iter().any(|b| b.eq_ignore_ascii_case(id)))
            };
            let mine = |id: &str| left_out(id);
            let want = (cup.size - 1) * per;
            // the cup's own, then the player's (a boss they put in is in)
            let mut listed: Vec<String> = def
                .as_ref()
                .map(|d| d.entrants.clone())
                .unwrap_or_default()
                .into_iter()
                .filter(|id| !left_out(id))
                .collect();
            for id in &cup.entrants {
                let same = |x: &String| x.eq_ignore_ascii_case(id);
                if !listed.iter().chain(&p1_team).chain(&boss).any(same) {
                    listed.push(id.clone());
                }
            }
            let only_listed = def.as_ref().is_some_and(|d| d.only_listed);
            let ready: Vec<String> = self
                .lib
                .chars()
                .into_iter()
                .filter(|e| {
                    !mine(&e.id)
                        && crate::prepare::get().is_none_or(|p| {
                            p.state(false, &e.id)
                                .is_none_or(|s| matches!(s, crate::prepare::State::Ready(_)))
                        })
                })
                .map(|e| e.id.clone())
                .collect();
            // the listed ones that are here come first; listed ones still in
            // the catalogue are downloaded like the fillers
            let here = |id: &str| ready.iter().find(|r| r.eq_ignore_ascii_case(id)).cloned();
            let mut first: Vec<String> = listed.iter().filter_map(|id| here(id)).collect();
            let away: Vec<String> = listed
                .iter()
                .filter(|id| here(id).is_none())
                .cloned()
                .collect();
            let mut others: Vec<String> = if only_listed {
                Vec::new()
            } else {
                ready
                    .iter()
                    .filter(|r| !first.iter().any(|f| f.eq_ignore_ascii_case(r)))
                    .cloned()
                    .collect()
            };
            // the dice draw who is in (and the teams)
            let shuffle = |v: &mut Vec<String>, salt: u32| {
                let mut r = (seed ^ salt) | 1;
                for i in (1..v.len()).rev() {
                    r ^= r << 13;
                    r ^= r >> 17;
                    r ^= r << 5;
                    v.swap(i, r as usize % (i + 1));
                }
            };
            shuffle(&mut others, 0x5bd1_e995);
            first.extend(others);
            let mut others = first;
            others.truncate(want);
            // listed fighters not here yet: downloaded first
            if others.len() < want
                && let Some(p) = crate::prepare::get()
            {
                for id in away.iter().take(want - others.len()) {
                    p.prioritize_for(false, id, crate::temp::Origin::Cup);
                    run.fillers += 1;
                    others.push(id.clone());
                }
            }
            // too few here: the catalogue's fighters fill the cup, drawn at
            // random and downloaded as temporary ones (asked about at the end)
            let short = want.saturating_sub(others.len());
            if short > 0
                && !only_listed
                && let Some(p) = crate::prepare::get()
            {
                let mut remote: Vec<String> = p
                    .entries(false)
                    .into_iter()
                    .filter(|(e, st, item)| {
                        item.is_some()
                            && matches!(st, crate::prepare::State::Remote)
                            && crate::panel::plays(&e.id)
                            && !mine(&e.id)
                    })
                    .map(|(e, ..)| e.id)
                    .collect();
                shuffle(&mut remote, 0x2545_f491);
                remote.truncate(short);
                for id in &remote {
                    p.prioritize_for(false, id, crate::temp::Origin::Cup);
                }
                log::info!("tournament: {} fighters from the catalogue", remote.len());
                run.fillers += remote.len();
                others.extend(remote);
            }
            // entrants: P1's team, then the others in teams of `per`
            let mut teams: Vec<Vec<String>> = vec![p1_team.clone()];
            teams.extend(
                others
                    .chunks(per)
                    .filter(|c| c.len() == per)
                    .map(<[String]>::to_vec),
            );
            let ids: Vec<String> = teams.iter().map(|t| t[0].clone()).collect();
            // each team's balance strength (the sum of its fighters'): the
            // CPU matches follow it
            let lib = &self.lib;
            let chars = lib.chars();
            let power = |id: &str| {
                chars
                    .iter()
                    .find(|e| e.id.eq_ignore_ascii_case(id))
                    .and_then(|e| crate::prepare::ready_char(lib, e))
                    .and_then(|(_, m)| m.profile.as_ref().map(|p| p.power_score))
                    .unwrap_or(0.0)
            };
            let powers: Vec<f32> = teams
                .iter()
                .map(|t| t.iter().map(|id| power(id)).sum())
                .collect();
            // "sim": "random": a coin for every CPU match
            let coin = def.as_ref().is_some_and(|d| !d.tier);
            // the cup's stages (ids), when it names any
            run.cup_stage_ids = if cup.stage.is_empty() {
                def.as_ref().map(|d| d.stages.clone()).unwrap_or_default()
            } else {
                vec![cup.stage.clone()]
            };
            run.cup_stages = self.stages_by_id(&run.cup_stage_ids);
            if let Some(b) = &boss
                && let Some(p) = crate::prepare::get()
                && matches!(p.state(false, b), Some(crate::prepare::State::Remote))
            {
                p.prioritize_for(false, b, crate::temp::Origin::Cup);
            }
            run.boss = boss;
            run.team_mode = team_mode;
            run.p1_partners = p1_partners;
            if team_mode != TeamMode::Single {
                run.cup_teams = teams;
            }
            // the cup screen reveals the CPU matches: they wait for it
            let page = UiScreen::available(&self.motif_dir, UiKind::Cup);
            run.bracket = crate::tournament::Bracket::new(&ids, cup.size, cup.third_place, seed)
                .map(|b| {
                    let mut b = b.with_wins(1).with_powers(&powers).with_defer(page);
                    if cup.seeded {
                        b = b.with_seeding();
                    }
                    if coin {
                        b = b.with_powers(&vec![0.0; powers.len()]);
                    }
                    b
                });
            // `wins` is the rounds a fight takes: one fight a match
            run.cup_wins = cup.wins.clamp(1, 9) as u8;
            if run.bracket.is_none() {
                return Transition::Title;
            }
            // (a stage of the setup is every fight's)
            run.first_stage = setup.stage.clone().filter(|_| cup.stage.is_empty());
            run.cup = cup;
            self.run = Some(run);
            self.save_cup();
            if page {
                // the draw first: the bracket, P1's first match marked
                return Transition::Cup(crate::cupscreen::View::Bracket);
            }
            // the first fight is the bracket's, not the select's opponent
            return self
                .run_fight(setup.stage.clone())
                .unwrap_or(Transition::Title);
        }
        let chars = self.lib.chars();
        run.first_foe(
            chars
                .iter()
                .position(|e| e.id.eq_ignore_ascii_case(&setup.ids[1])),
        );
        if mode == Mode::BossRush {
            run.bosses = crate::challenge::bosses(&self.lib).0;
            let first_is_boss = run.next_boss() == Some(setup.ids[1].as_str());
            self.run = Some(run);
            if !first_is_boss {
                // the classic select's random opponent: the first boss instead
                return self
                    .run_fight(setup.stage.clone())
                    .unwrap_or(Transition::Title);
            }
        } else {
            self.run = Some(run);
        }
        let (mut setup, mut sides) = (setup, sides);
        if mirror
            && let Some(Transition::Versus(drawn, faces)) = self.run_fight(setup.stage.clone())
        {
            (setup, sides) = (drawn, faces);
        }
        setup.mode = Some(mode);
        setup.run = self.run.as_ref().and_then(|r| r.rules());
        // ARCADE: the fighter's intro before the first fight
        if mode.is_arcade()
            && let Some(p) = crate::storyboard::char_storyboard(&setup.p1, "intro.storyboard")
        {
            return Transition::Story(p, Box::new(Transition::Versus(setup, sides)));
        }
        // a screenpack select may have drawn an arena stage: not for a ladder
        if mode.avoids_arenas() && mode.floor().is_none() {
            let stages = crate::challenge::fight_stages(&self.lib);
            if setup.stage.as_ref().is_none_or(|s| !stages.contains(s)) {
                setup.stage = stages.first().cloned().or(setup.stage);
            }
        }
        Transition::Versus(setup, sides)
    }

    /// The stages here with these ids.
    fn stages_by_id(&self, ids: &[String]) -> Vec<PathBuf> {
        let stages = self.lib.stages();
        stages
            .iter()
            .filter(|e| ids.iter().any(|w| w.eq_ignore_ascii_case(&e.id)))
            .filter_map(|e| crate::prepare::ready_stage(&self.lib, e).map(|(d, m)| m.def_path(&d)))
            .collect()
    }

    /// Keep the cup in progress on disk; one that is over leaves it.
    fn save_cup(&self) {
        let Some(run) = self.run.as_ref().filter(|r| r.mode == Mode::Tournament) else {
            return;
        };
        let id = |p: &std::path::Path| {
            let known = crate::prepare::pending_of(p).map(|x| x.1);
            Some(known.unwrap_or_else(|| manifest_id(p))).filter(|s| !s.is_empty())
        };
        match crate::cupsave::Saved::of(run, &id) {
            Some(s) => crate::cupsave::store(&self.lib.root, &s),
            None => crate::cupsave::clear(&self.lib.root),
        }
    }

    /// The saved cup as the setup offers it: the cup, its stage, P1.
    fn saved_cup_line(&self, s: &crate::cupsave::Saved) -> String {
        let cups = crate::cups::all(&self.lib.root);
        let cup = crate::cups::find(&cups, &s.cfg.cup).map_or(String::new(), |c| c.name);
        let b = &s.bracket;
        let stage = crate::cupscreen::stage_name(b, b.round.min(b.total_rounds() - 1), false);
        format!("{cup} · {stage} · {}", s.p1_name.to_uppercase())
    }

    /// RESUME: the saved cup's run again. Fighters that are gone (neither
    /// here nor in the catalogue) are replaced by some that are here; with
    /// P1's own gone there is nothing to go on with.
    fn resume_cup(&mut self) -> Option<Transition> {
        let mut s = crate::cupsave::load(&self.lib.root)?;
        let chars = self.lib.chars();
        let here = |id: &str| chars.iter().any(|e| e.id.eq_ignore_ascii_case(id));
        let gone = |id: &str| {
            !here(id) && crate::prepare::get().is_none_or(|p| p.state(false, id).is_none())
        };
        if s.teams[0].iter().any(|id| gone(id)) {
            log::warn!("tournament: P1's fighter is gone, the saved cup cannot go on");
            return None;
        }
        s.support = s.support.filter(|id| !gone(id));
        s.boss = s.boss.filter(|id| !gone(id) || s.boss_done.is_some());
        let used: Vec<String> = s.fighters().map(str::to_lowercase).collect();
        let mut spare = chars
            .iter()
            .filter(|e| !used.contains(&e.id.to_lowercase()))
            .map(|e| e.id.clone());
        for id in s.teams.iter_mut().skip(1).flatten() {
            if gone(id)
                && let Some(other) = spare.next()
            {
                log::info!("tournament: {id} is gone, {other} takes the place");
                *id = other;
            }
        }
        for (e, team) in s.bracket.entrants.iter_mut().zip(&s.teams) {
            e.id.clone_from(&team[0]);
        }
        let mode = rugen_sim::team::TeamMode::parse(&s.team_mode).unwrap_or_default();
        let single = mode == rugen_sim::team::TeamMode::Single;
        let (p1, p1_id) = self.cup_member(&s.teams[0][0]);
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0x9e37_79b9, |d| d.subsec_nanos());
        let mut run = crate::challenge::Run::new(Mode::Tournament, p1, p1_id, s.p1_name, seed);
        run.wins = s.wins;
        run.cup = s.cfg.clamped();
        run.cup_wins = run.cup.wins as u8;
        run.fillers = s.fillers;
        run.team_mode = mode;
        run.p1_partners = s.teams[0][1..]
            .iter()
            .map(|i| self.cup_member(i).0)
            .collect();
        run.p1_support = s.support.map(|i| self.cup_member(&i).0);
        run.p1_colours = s.colours;
        run.cup_stages = self.stages_by_id(&s.stages);
        run.cup_stage_ids = s.stages;
        run.first_stage = self.stages_by_id(s.first_stage.as_slice()).pop();
        run.boss = s.boss;
        run.boss_done = s.boss_done;
        run.reveal_round = s.reveal_round;
        run.bracket = Some(s.bracket);
        if !single {
            run.cup_teams = s.teams;
        }
        // the other matches of a round P1 had finished, when nobody watches
        if !run.cup.watch_others && run.bracket.as_ref().is_some_and(|b| b.cpu_next().is_some()) {
            run.cup_skip();
        }
        self.run = Some(run);
        Some(Transition::CupContinue)
    }

    /// A cleared arcade ladder: P1's ending storyboard, if it has one.
    fn arcade_ending(&self) -> Option<PathBuf> {
        let r = self
            .run
            .as_ref()
            .filter(|r| r.mode.is_arcade() && r.over == Some(true))?;
        crate::storyboard::char_storyboard(&r.p1, "ending.storyboard")
    }

    /// After a win in a run: the next opponent (None once the run is over).
    fn run_next(&mut self) -> Option<Transition> {
        let run = self.run.as_ref()?;
        if run.over.is_some() {
            return None;
        }
        self.run_fight(None)
    }

    /// The run's next fight on `stage` (else the ladder's next stage).
    fn run_fight(&mut self, stage: Option<PathBuf>) -> Option<Transition> {
        // opponents among the fighters ready to fight (crate::prepare)
        let chars: Vec<_> = crate::panel::chars(&self.lib)
            .into_iter()
            .filter(|e| {
                crate::prepare::get().is_none_or(|p| {
                    p.state(false, &e.id)
                        .is_none_or(|s| matches!(s, crate::prepare::State::Ready(_)))
                })
            })
            .collect();
        let run = self.run.as_mut()?;
        if chars.is_empty() {
            return None;
        }
        let pick = if run.mode == Mode::BossRush {
            let id = run.next_boss()?;
            chars
                .iter()
                .find(|e| e.id.eq_ignore_ascii_case(id))?
                .clone()
        } else if run.mode == Mode::Tournament {
            // the cup builds its fights (teams, fighters still downloading)
            let opp = run.bracket.as_ref()?.player_opponent()?;
            return self.cup_versus(0, opp, false, stage);
        } else if run.mode.is_arcade() {
            // (a lost fight again: against the same one)
            match run.again().and_then(|(id, _)| {
                chars
                    .iter()
                    .find(|e| e.id.eq_ignore_ascii_case(&id))
                    .cloned()
            }) {
                Some(e) => e,
                None => {
                    // one that does not work is drawn over, while there are others
                    let ids: Vec<String> = chars.iter().map(|e| e.id.clone()).collect();
                    let mut k = run.draw_foe(&ids);
                    for _ in 0..8 {
                        let works = crate::prepare::ready_char(&self.lib, &chars[k]).is_some_and(
                            |(_, m)| !m.verify.as_ref().is_some_and(|v| v.is_broken()),
                        );
                        if works {
                            break;
                        }
                        k = run.draw_foe(&ids);
                    }
                    chars[k].clone()
                }
            }
        } else {
            chars[run.next_foe(chars.len())].clone()
        };
        let sim = run.dressed();
        let mine = run.p1_support.clone();
        let p1 = run.p1.clone();
        let mode = run.mode;
        let rules = run.rules();
        let level = run.level(self.config.game.ai_level);
        let floor = mode.floor().map(|f| {
            let again = run.again().and_then(|(_, stage)| stage);
            again.or_else(|| run.draw_stage(&crate::challenge::floor_stages(&self.lib, f)))
        });
        let (dir, man) = crate::prepare::ready_char(&self.lib, &pick)?;
        let p2 = man.def_path(&dir);
        let stage = match stage {
            Some(s) => Some(s),
            None if floor.is_some() => floor.flatten().or_else(|| self.lib.default_stage()),
            // the ladders walk every stage but the arenas
            None if mode.avoids_arenas() => {
                let stages = crate::challenge::fight_stages(&self.lib);
                let at = self.run.as_ref().map_or(0, |r| r.next_stage(stages.len()));
                stages.get(at).cloned().or_else(|| self.lib.default_stage())
            }
            None => {
                let at = self
                    .run
                    .as_ref()
                    .map_or(0, |r| r.next_stage(self.lib.stages().len()));
                self.lib
                    .stages()
                    .get(at)
                    .and_then(|e| self.lib.prepare_stage(e).ok().map(|(d, m)| m.def_path(&d)))
                    .or_else(|| self.lib.default_stage())
            }
        };
        // (nobody brings a support to a 3D arena)
        let teams = match mode.floor() {
            Some(_) => None,
            None => crate::play::TeamSetup::with_supports([mine, self.draw_support()]),
        };
        let side = |def: &PathBuf| {
            let (name, img) = char_card(def);
            Portrait::new(name, img.map(|(w, h, rgba)| (w, h, rgba, [0, 0])))
        };
        let setup = FightSetup {
            sim,
            life: None,
            p1: p1.clone(),
            p2: p2.clone(),
            stage,
            ai: [0, level],
            net: None,
            tutorial: false,
            ids: [manifest_id(&p1), man.id.clone()],
            mode: Some(mode),
            fighter_size: None,
            arena_ai: None,
            round_time: None,
            teams,
            run: rules,
            seed: None,
        };
        if let Some(run) = self.run.as_mut() {
            run.keep_fight(&setup);
        }
        Some(Transition::Versus(setup, [side(&p1), side(&p2)]))
    }

    /// The computer's support for a fight: any fighter ready to fight (none
    /// with the option off).
    fn draw_support(&self) -> Option<PathBuf> {
        if !self.config.game.support {
            return None;
        }
        let mut dice = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.subsec_nanos() as usize);
        let mut chars = crate::panel::chars(&self.lib);
        while !chars.is_empty() {
            let e = chars.swap_remove(dice % chars.len());
            dice = dice.rotate_right(7) ^ 0x9e37_79b9;
            // (a fighter not ready yet is passed over, never waited for)
            let ready = crate::prepare::get().is_none_or(|p| {
                matches!(
                    p.state(false, &e.id),
                    None | Some(crate::prepare::State::Ready(_))
                )
            });
            if ready
                && let Some((dir, m)) = crate::prepare::ready_char(&self.lib, &e)
                && !m.verify.as_ref().is_some_and(|v| v.is_broken())
            {
                return Some(m.def_path(&dir));
            }
        }
        None
    }

    /// Ask which of `temps` (temporary fighters) stay: the KEEP page, or
    /// with `[content] ask_keep = false` delete them. `true` when the page
    /// opened (it goes on with [`Transition::KeepDone`]).
    fn ask_keep(
        &mut self,
        reason: crate::keepscreen::Reason,
        temps: Vec<crate::temp::Temp>,
    ) -> bool {
        // a cup to go on with still needs its fighters
        let mut temps = temps;
        if let Some(s) = crate::cupsave::load(&self.lib.root) {
            temps.retain(|t| !s.fighters().any(|id| id.eq_ignore_ascii_case(&t.id)));
        }
        if temps.is_empty() {
            return false;
        }
        if !self.config.content.ask_keep {
            // the player said DO NOT ASK AGAIN: temporary ones go
            let ids: Vec<String> = temps.into_iter().map(|t| t.id).collect();
            crate::temp::discard(&self.lib.root, &ids);
            if let Some(c) = crate::catalog::get() {
                c.look_installed();
            }
            return false;
        }
        // no page (a theme without one): nothing is deleted, the next
        // launch asks again
        if !UiScreen::available(&self.motif_dir, UiKind::Keep) {
            return false;
        }
        let Some(sys) = self.system.as_ref() else {
            return false;
        };
        let page = crate::keepscreen::KeepPage::new(&self.lib.root, reason, temps);
        match UiScreen::load_keep(
            &self.motif_dir,
            &self.lib.root,
            sys,
            &self.config,
            &self.lib,
            page,
        ) {
            Ok(u) => {
                self.screen = Screen::Ui(Box::new(u));
                true
            }
            Err(e) => {
                log::error!("keep page: {e:#}");
                false
            }
        }
    }

    /// The BUILD page before a fight in an arena; it goes on with the fight.
    fn open_build(&mut self, setup: FightSetup, sides: [Portrait; 2]) {
        let Some(sys) = self.system.as_ref() else {
            return;
        };
        let page =
            crate::buildscreen::BuildPage::new(&self.lib.root, &self.lib.cache_dir(), setup, sides);
        match UiScreen::load_build(
            &self.motif_dir,
            &self.lib.root,
            sys,
            &self.config,
            &self.lib,
            page,
        ) {
            Ok(u) => self.screen = Screen::Ui(Box::new(u)),
            Err(e) => {
                log::error!("ui/build.toml: {e:#}");
                self.transition(Transition::Title);
            }
        }
    }

    /// One fighter's name and portrait for the TOURNAMENT page (the
    /// catalogue's while it is not here yet).
    fn cup_card(&self, chars: &[rugen_content::Entry], id: &str) -> (String, String) {
        let found = chars
            .iter()
            .find(|c| c.id.eq_ignore_ascii_case(id))
            .and_then(|c| crate::prepare::ready_char(&self.lib, c));
        if let Some((dir, m)) = found {
            let face = m
                .portrait_small
                .as_ref()
                .or(m.portrait_big.as_ref())
                .map(|p| dir.join(&p.file).display().to_string())
                .unwrap_or_default();
            return (m.display_name, face);
        }
        let item = crate::catalog::get().and_then(|c| {
            let i = c.char_item(id)?;
            let name = crate::panel::name(id).unwrap_or_else(|| i.name.clone());
            Some((name, c.face_path(&i)))
        });
        (
            item.as_ref()
                .map_or_else(|| id.replace('_', " "), |(n, _)| n.clone()),
            item.and_then(|(_, f)| f)
                .map(|f| f.display().to_string())
                .unwrap_or_default(),
        )
    }

    /// The cup's entrants for the TOURNAMENT page: names (a team's joined)
    /// and the (leader's) portrait.
    fn cup_fighters(&self) -> Vec<crate::cupscreen::Fighter> {
        let Some(run) = self.run.as_ref() else {
            return Vec::new();
        };
        let Some(b) = run.bracket.as_ref() else {
            return Vec::new();
        };
        let chars = self.lib.chars();
        b.entrants
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let members = run
                    .cup_teams
                    .get(i)
                    .cloned()
                    .unwrap_or_else(|| vec![e.id.clone()]);
                let cards: Vec<(String, String)> =
                    members.iter().map(|id| self.cup_card(&chars, id)).collect();
                crate::cupscreen::Fighter {
                    name: cards
                        .iter()
                        .map(|c| c.0.clone())
                        .collect::<Vec<_>>()
                        .join(" · "),
                    face: cards.first().map(|c| c.1.clone()).unwrap_or_default(),
                }
            })
            .collect()
    }

    /// The TOURNAMENT page on `view` (SETUP from the config, the rest from
    /// the run's bracket).
    fn open_cup(&mut self, view: crate::cupscreen::View) {
        use crate::cupscreen::{CupPage, View};
        if view == View::Setup {
            self.run = None;
        }
        let bracket = self
            .run
            .as_ref()
            .and_then(|r| r.bracket.clone())
            .filter(|_| view != View::Setup);
        if view != View::Setup && bracket.is_none() {
            self.transition(Transition::Title);
            return;
        }
        let mut page = CupPage::new(
            view,
            self.config.tournament.clone(),
            bracket,
            self.cup_fighters(),
        );
        page.fillers = self.run.as_ref().map_or(0, |r| r.fillers);
        page.cups = crate::cups::all(&self.lib.root);
        if let Some(run) = self.run.as_ref() {
            page.boss_next = run.boss_next();
            page.cfg = run.cup.clone();
            page.boss_done = run.boss_done;
            page.boss = run.boss.as_ref().map(|id| {
                let (name, face) = self.cup_card(&self.lib.chars(), id);
                crate::cupscreen::Fighter { name, face }
            });
        }
        if view == View::Setup {
            // the fighters ready here: a bigger cup is filled from the catalogue
            page.have = Some(
                self.lib
                    .chars()
                    .iter()
                    .filter(|e| {
                        crate::prepare::get().is_none_or(|p| {
                            p.state(false, &e.id)
                                .is_none_or(|s| matches!(s, crate::prepare::State::Ready(_)))
                        })
                    })
                    .count(),
            );
            page.roster = self.cup_roster();
            page.stages = self.cup_stage_names();
            page.saved = crate::cupsave::load(&self.lib.root).map(|s| self.saved_cup_line(&s));
        }
        self.screen = match self.system.as_ref() {
            Some(sys) if UiScreen::available(&self.motif_dir, UiKind::Cup) => {
                match UiScreen::load_cup(
                    &self.motif_dir,
                    &self.lib.root,
                    sys,
                    &self.config,
                    &self.lib,
                    page,
                ) {
                    Ok(u) => Screen::Ui(Box::new(u)),
                    Err(e) => {
                        log::error!("cup page: {e:#}");
                        self.transition(Transition::Title);
                        return;
                    }
                }
            }
            _ => {
                self.transition(Transition::Select(Mode::Tournament));
                return;
            }
        };
    }

    /// The fighters here by name: SETUP's ENTRANTS (one still being prepared
    /// is waited for on the versus screen).
    fn cup_roster(&self) -> Vec<(String, crate::cupscreen::Fighter)> {
        let chars = crate::panel::chars(&self.lib);
        let mut v: Vec<_> = chars
            .iter()
            .map(|e| {
                let (name, face) = self.cup_card(std::slice::from_ref(e), &e.id);
                (e.id.clone(), crate::cupscreen::Fighter { name, face })
            })
            .collect();
        v.sort_by_key(|(_, f)| f.name.to_lowercase());
        v
    }

    /// The stages a cup can be fought on: id and name.
    fn cup_stage_names(&self) -> Vec<(String, String)> {
        let fit = crate::challenge::fight_stages(&self.lib);
        let stages = self.lib.stages();
        stages
            .iter()
            .filter_map(|e| {
                let (d, m) = crate::prepare::ready_stage(&self.lib, e)?;
                fit.contains(&m.def_path(&d))
                    .then(|| (e.id.clone(), m.display_name.clone()))
            })
            .collect()
    }

    /// The computer's level and the clock of the cup's fights.
    fn cup_rules(&self) -> (i32, Option<i32>) {
        let own = self.config.game.ai_level;
        self.run.as_ref().map_or((own, None), |r| {
            let ai = if r.cup.ai > 0 { r.cup.ai } else { own };
            (ai, (r.cup.round_time >= 0).then_some(r.cup.round_time))
        })
    }

    /// A cup fighter: its def, or a pending path the versus screen waits for
    /// (a filler still downloading or being prepared), and its id.
    fn cup_member(&self, id: &str) -> (PathBuf, String) {
        self.lib
            .chars()
            .iter()
            .find(|e| e.id.eq_ignore_ascii_case(id))
            .and_then(|e| crate::prepare::ready_char(&self.lib, e))
            .map(|(dir, m)| (m.def_path(&dir), m.id.clone()))
            .unwrap_or_else(|| {
                if let Some(p) = crate::prepare::get() {
                    p.prioritize_for(false, id, crate::temp::Origin::Cup);
                }
                (crate::prepare::pending_path(false, id), id.to_string())
            })
    }

    /// Entrant `e`'s side of a cup fight: leader def and id, partners' defs
    /// and ids (none for single fighters).
    fn cup_side(&self, e: usize) -> Option<(PathBuf, String, Vec<PathBuf>, Vec<String>)> {
        let run = self.run.as_ref()?;
        let b = run.bracket.as_ref()?;
        let members: Vec<String> = match run.cup_teams.get(e) {
            Some(t) => t.clone(),
            None => vec![b.entrants.get(e)?.id.clone()],
        };
        if e == 0 {
            // P1: the select's fighters (their defs, maybe still pending)
            let id = members
                .first()
                .cloned()
                .unwrap_or_else(|| manifest_id(&run.p1));
            return Some((
                run.p1.clone(),
                id,
                run.p1_partners.clone(),
                members.iter().skip(1).cloned().collect(),
            ));
        }
        let mut sides = members.iter().map(|id| self.cup_member(id));
        let (lead, lead_id) = sides.next()?;
        let (paths, ids) = sides.unzip();
        Some((lead, lead_id, paths, ids))
    }

    /// A cup fight between entrants `a` (side 0) and `b`: P1's (`watch`
    /// false: `a` is P1) or a watched CPU match.
    fn cup_versus(
        &mut self,
        a: usize,
        b: usize,
        watch: bool,
        stage: Option<PathBuf>,
    ) -> Option<Transition> {
        use rugen_sim::team::TeamMode;
        let (sa, sb) = (self.cup_side(a)?, self.cup_side(b)?);
        let run = self.run.as_ref()?;
        let rules = run.rules();
        let sim = if a == 0 {
            run.dressed()
        } else {
            Default::default()
        };
        let team_mode = run.team_mode;
        let stage = stage.or_else(|| {
            let stages = if run.cup_stages.is_empty() {
                crate::challenge::fight_stages(&self.lib)
            } else {
                run.cup_stages.clone()
            };
            stages
                .get(run.next_stage(stages.len()))
                .cloned()
                .or_else(|| self.lib.default_stage())
        });
        let mine = run.p1_support.clone().filter(|_| a == 0);
        let supports = if matches!(team_mode, TeamMode::Single | TeamMode::Turns) {
            let drawn = self.draw_support();
            [if a == 0 { mine } else { self.draw_support() }, drawn]
        } else {
            [None, None]
        };
        let teams = if team_mode == TeamMode::Single {
            crate::play::TeamSetup::with_supports(supports)
        } else {
            Some(crate::play::TeamSetup {
                mode: [team_mode; 2],
                partners: [sa.2.clone(), sb.2.clone()],
                ids: [sa.3.clone(), sb.3.clone()],
                supports,
                ..Default::default()
            })
        };
        let side = |me: &Self, def: &PathBuf, id: &str| {
            if crate::prepare::pending_of(def).is_some() {
                return Portrait::new(me.cup_name(id), None);
            }
            let (name, img) = char_card(def);
            Portrait::new(name, img.map(|(w, h, rgba)| (w, h, rgba, [0, 0])))
        };
        let (level, clock) = self.cup_rules();
        let sides = [side(self, &sa.0, &sa.1), side(self, &sb.0, &sb.1)];
        Some(Transition::Versus(
            FightSetup {
                sim,
                life: None,
                p1: sa.0,
                p2: sb.0,
                stage,
                ai: if watch { [level.max(1); 2] } else { [0, level] },
                net: None,
                tutorial: false,
                ids: [sa.1, sb.1],
                mode: Some(Mode::Tournament),
                fighter_size: None,
                arena_ai: None,
                round_time: clock,
                teams,
                run: rules,
                seed: None,
            },
            sides,
        ))
    }

    /// A boss cup's last fight: P1 (and P1's team) against the boss alone.
    fn boss_versus(&mut self) -> Option<Transition> {
        use rugen_sim::team::TeamMode;
        let boss = self.run.as_ref()?.boss.clone()?;
        let mine = self.cup_side(0)?;
        let (def, id) = self.cup_member(&boss);
        let run = self.run.as_ref()?;
        let rules = run.rules();
        let sim = run.dressed();
        let team_mode = run.team_mode;
        let stages = if run.cup_stages.is_empty() {
            crate::challenge::fight_stages(&self.lib)
        } else {
            run.cup_stages.clone()
        };
        let stage = stages.last().cloned().or_else(|| self.lib.default_stage());
        // (a support is for Single and Turns: a Tag team has none)
        let supports = [run.p1_support.clone(), self.draw_support()];
        let teams = if team_mode == TeamMode::Single {
            crate::play::TeamSetup::with_supports(supports)
        } else {
            Some(crate::play::TeamSetup {
                mode: [team_mode, TeamMode::Single],
                partners: [mine.2.clone(), Vec::new()],
                ids: [mine.3.clone(), Vec::new()],
                supports,
                ..Default::default()
            })
        };
        let side = |me: &Self, def: &PathBuf, id: &str| {
            if crate::prepare::pending_of(def).is_some() {
                return Portrait::new(me.cup_name(id), None);
            }
            let (name, img) = char_card(def);
            Portrait::new(name, img.map(|(w, h, rgba)| (w, h, rgba, [0, 0])))
        };
        let sides = [side(self, &mine.0, &mine.1), side(self, &def, &id)];
        let (level, clock) = self.cup_rules();
        let setup = FightSetup {
            sim,
            life: None,
            p1: mine.0,
            p2: def,
            stage,
            ai: [0, level.max(1)],
            net: None,
            tutorial: false,
            ids: [mine.1, id],
            mode: Some(Mode::Tournament),
            fighter_size: None,
            arena_ai: None,
            round_time: clock,
            teams,
            run: rules,
            seed: None,
        };
        self.run.as_mut()?.boss_fighting = true;
        Some(Transition::Versus(setup, sides))
    }

    /// A cup fighter's name: its manifest's, else the catalogue's.
    fn cup_name(&self, id: &str) -> String {
        self.lib
            .find_char(id)
            .and_then(|e| crate::prepare::ready_char(&self.lib, &e))
            .map(|(_, m)| m.display_name)
            .or_else(|| crate::panel::name(id))
            .or_else(|| crate::catalog::get()?.char_item(id).map(|i| i.name.clone()))
            .unwrap_or_else(|| id.replace('_', " "))
    }

    /// WATCH: the round's next CPU match, both sides on the CPU.
    fn cup_watch(&mut self) -> Option<Transition> {
        let (third, k, a, b) = self.run.as_ref()?.bracket.as_ref()?.cpu_next()?;
        let t = self.cup_versus(a, b, true, None)?;
        self.run.as_mut()?.watching = Some((third, k));
        Some(t)
    }

    /// The result screen's CONTINUE in a cup with the TOURNAMENT page: the
    /// rest of P1's match, the round's reveal or the podium.
    fn cup_after_fight(&mut self) -> Transition {
        use crate::cupscreen::View;
        let Some(run) = self.run.as_mut() else {
            return Transition::Title;
        };
        let watch = run.cup.watch_others;
        let Some(b) = run.bracket.as_ref() else {
            return Transition::Title;
        };
        // P1's match goes on (best of N): the next fight right away
        if !run.watched
            && !b.finished()
            && b.round == run.reveal_round
            && b.player_opponent().is_some()
        {
            return self.run_fight(None).unwrap_or(Transition::Title);
        }
        if !watch {
            run.cup_skip();
        }
        let view = if run.over.is_some() {
            View::Podium
        } else {
            View::Round(run.reveal_round)
        };
        self.save_cup();
        Transition::Cup(view)
    }

    /// A run's fight ended (P1 `won` with `life` of `life_max` left): count
    /// it, keep an ended CHALLENGE run's best in the profile, and return
    /// the result screen's run rows.
    fn finish_run_fight(&mut self, won: bool, life: i32, life_max: i32) -> Vec<(String, String)> {
        let Some(run) = self.run.as_mut() else {
            return Vec::new();
        };
        run.finish(won, life, life_max);
        let lib = &self.lib;
        run.note_names(&|id| {
            lib.chars()
                .into_iter()
                .find(|e| e.id.eq_ignore_ascii_case(id))
                .and_then(|e| crate::prepare::ready_char(lib, &e))
                .map(|(_, m)| m.display_name)
                .unwrap_or_else(|| id.to_string())
        });
        let mut profile = crate::uiscreen::Profile::load(&self.lib.root);
        let mut best = profile
            .challenge
            .get(&run.p1_id)
            .cloned()
            .unwrap_or_default();
        if run.over.is_some() && run.mode.is_challenge() && !run.p1_id.is_empty() {
            run.record(&mut best);
            if run.new_best {
                profile.challenge.insert(run.p1_id.clone(), best.clone());
                profile.save(&self.lib.root);
            }
        }
        let rows = run.rows(&best);
        self.save_cup();
        rows
    }

    /// Finished match → profile stats for P1's character (local, non-tutorial matches).
    fn record_result(&mut self) {
        let Screen::Match(m) = &mut self.screen else {
            return;
        };
        if !m.world.round.match_over || m.stats_recorded || m.is_tutorial() {
            return;
        }
        m.stats_recorded = true;
        // a watched CPU match of a cup: not P1's fight
        if self.run.as_ref().is_some_and(|r| r.watched) {
            return;
        }
        let won = m.world.round.wins[0] > m.world.round.wins[1];
        let mut p = crate::uiscreen::Profile::load(&self.lib.root);
        p.record(&m.setup_ids()[0], won);
        p.save(&self.lib.root);
    }

    /// Write the current match's recording (quick play: to `--record`, else `replays/`).
    fn save_replay(&mut self) {
        let Screen::Match(m) = &mut self.screen else {
            return;
        };
        let Some(mut rec) = m.record.take() else {
            return;
        };
        // LAN: every frame both players confirmed (rollbacks corrected)
        if rec.mode.as_deref() == Some("lan") {
            // the session failed: nothing reliable to keep
            if !m.is_netplay_seat() {
                return;
            }
            rec.inputs = m.net_inputs();
            if let Some(o) = rec.online.as_mut() {
                o.peer = m.peer_machine();
            }
        }
        if rec.inputs.len() < 60 {
            return;
        }
        let path = match &self.harness.record {
            Some(p) => p.clone(),
            // `G6_Obito-vs-G6_Sakura-Forest-3f9a2c.json`
            None => crate::replay::free_path(&self.lib.root.join("replays"), &rec.file_stem()),
        };
        match rec.save(&path, &self.lib.root) {
            Ok(()) => log::info!("replay saved to {}", path.display()),
            Err(e) => log::warn!("replay not saved: {e}"),
        }
    }

    fn system_sfx(&mut self, snd: Option<(i32, i32)>) {
        let Some((g, n)) = snd else { return };
        let (Some(audio), Some(sys)) = (self.audio.as_mut(), self.system.as_ref()) else {
            return;
        };
        let key = SoundKey {
            bank: SYSTEM_SND,
            group: g,
            number: n,
        };
        if !audio.is_loaded(key) {
            let Some(bytes) = sys.snd.as_ref().and_then(|s| s.get(g, n)) else {
                return;
            };
            audio.load(key, &bytes);
        }
        audio.play(key, 0, -1, 100, 0.0, false);
    }

    /// Close the pause menu and give back its textures.
    fn drop_pause(&mut self) {
        if let Some(mut p) = self.pause.take()
            && let Some(g) = self.gpu.as_mut()
        {
            p.release_gpu(&mut g.renderer);
        }
    }

    /// A fight loaded ahead on the versus screen is not wanted after all
    /// (back to the select, another pick): its textures go with it.
    fn drop_warm_fight(&mut self) {
        if let Some((_, _, mut m)) = self.warm_fight.take() {
            if let Some(g) = self.gpu.as_mut() {
                m.release_gpu(&mut g.renderer);
            }
            log::debug!("the fight loaded ahead is dropped");
        }
    }

    /// The fight `setup` describes, if it was loaded ahead on the versus
    /// screen (the same setup and settings), else loaded now.
    fn load_fight(&mut self, setup: &FightSetup, cfg: &Config) -> anyhow::Result<Match> {
        if let Some((key, loaded_with, _)) = &self.warm_fight
            && *key == warm_key(setup)
            && loaded_with == cfg
        {
            let (_, _, m) = self.warm_fight.take().expect("checked");
            log::info!("the fight was loaded ahead on the versus screen");
            return Ok(*m);
        }
        self.drop_warm_fight();
        Match::load(setup, &self.motif_dir, &self.data_dir, cfg)
    }

    /// The settings `setup` is played with. Online both sides must simulate
    /// with the same ones.
    fn fight_config(&self, setup: &FightSetup) -> Config {
        match (&setup.net, &self.online_match) {
            (Some(_), Some(om)) => {
                let mut c = crate::online::match_config(&self.config, &om.rules);
                om.fight.moves(&mut c.game);
                c
            }
            _ => self.config.clone(),
        }
    }

    /// The versus screen of an online fight is up: reach the other player and
    /// read the files at the same time, away from this thread.
    fn start_ahead(&mut self, setup: &FightSetup) {
        crate::prepare::preload(setup, &self.data_dir);
        crate::play::link_ahead(setup, &self.fight_config(setup));
    }

    /// ... and once both are done, put the fight together: its pictures go to
    /// the GPU in what is left of the versus screen.
    fn finish_ahead(&mut self) {
        let Screen::Ui(u) = &self.screen else { return };
        let Some(setup) = u.next_online().cloned() else {
            return;
        };
        if self.warm_fight.is_some() || crate::play::linking(&setup) || crate::prepare::preloading()
        {
            return;
        }
        let cfg = self.fight_config(&setup);
        let t = Instant::now();
        match Match::load(&setup, &self.motif_dir, &self.data_dir, &cfg) {
            Ok(m) => {
                crate::timing::took("loading the online fight ahead", t.elapsed());
                self.warm_fight = Some((warm_key(&setup), cfg, Box::new(m)));
            }
            Err(e) => {
                log::error!("could not start the match: {e:#}");
                self.transition(Transition::Title);
            }
        }
    }

    /// The cards' page of a match being arranged: the ONLINE screen under it
    /// goes on, and says what came of it.
    fn arrange_match(&mut self) {
        let Screen::Ui(u) = &mut self.screen else {
            return;
        };
        if !u.arranging() || u.leaving() {
            return;
        }
        let (Some(mut o), Some(sys)) = (self.parked_online.take(), self.system.as_ref()) else {
            return;
        };
        match o.brisk_tick() {
            crate::online::Brisk::Wait => {
                if u.has_cards() < o.cards_here()
                    && let Some(m) = o.brisk_cards()
                {
                    u.set_cards(m);
                }
                if let Some(w) = o.brisk_wait(u.meeting_has()) {
                    u.set_meeting(w, sys);
                }
                self.parked_online = Some(o);
            }
            crate::online::Brisk::Fight(setup, sides) => {
                self.config.net.take_online(o.net());
                self.saved.net.take_online(o.net());
                self.online_match = o.started.take();
                u.begin_fight((*setup).clone(), sides, sys);
                self.start_ahead(&setup);
            }
            crate::online::Brisk::Back => {
                self.screen = Screen::Online(o);
                self.play_system_music("title");
            }
        }
    }

    /// Where a link leads, or the title and why it does not.
    #[cfg(target_os = "android")]
    fn follow(&mut self, to: Transition) {
        let Some(stop) = crate::control::stops(&to) else {
            self.transition(to);
            return;
        };
        self.transition(Transition::Title);
        if let (Screen::Ui(u), Some(sys)) = (&mut self.screen, &self.system) {
            u.tell(stop, sys);
        }
    }

    fn transition(&mut self, t: Transition) {
        // a bot's fight given up (or that could not start) is lost: back
        // to its room
        let t = match t {
            Transition::Title if self.bot_fight.take().is_some() => {
                self.save_replay();
                self.drop_pause();
                Transition::Online
            }
            Transition::Online | Transition::OnlineWatch(_) | Transition::OnlineServer(..) => {
                self.bot_fight = None;
                t
            }
            // (the owner's test of a fighter ends where it began)
            Transition::Title
            | Transition::Select(_)
            | Transition::SelectAgain(..)
            | Transition::Practice
            | Transition::Result(_)
            | Transition::Continue
                if std::mem::take(&mut self.trying) =>
            {
                self.save_replay();
                self.drop_pause();
                Transition::Admin
            }
            t => t,
        };
        let owner_page = matches!(t, Transition::Admin);
        if std::mem::replace(&mut self.owner_page, owner_page) != owner_page
            && !self
                .config
                .video
                .theme
                .trim()
                .eq_ignore_ascii_case(OWNER_THEME)
        {
            self.reload_motif();
        }
        if !matches!(t, Transition::Fight(_)) {
            self.drop_warm_fight();
            // leaving gives the fight that waited up
            self.waiting_fight = None;
        }
        // the ONLINE screen saved its servers itself: the next screens (that
        // one again after a match, the options) go on from them
        if let Screen::Online(o) = &self.screen {
            self.config.net.take_online(o.net());
            self.saved.net.take_online(o.net());
        }
        if let Some(o) = &self.parked_online {
            self.config.net.take_online(o.net());
            self.saved.net.take_online(o.net());
        }
        // back at the title no online copy is in use
        if matches!(t, Transition::Title) {
            self.lib.drop_copies();
        }
        self.transition_inner(t);
        // no match left (on screen or parked under the options): its fighters'
        // voices stop and their samples go, so nothing carries into the next fight
        if !matches!(self.screen, Screen::Match(_)) && self.parked.is_none() {
            if let Some(a) = self.audio.as_mut() {
                a.release_fight();
            }
            self.close_debugger();
        }
    }

    fn transition_inner(&mut self, t: Transition) {
        // every new screen fades in from black
        self.fade = 1.0;
        // the screen being left gives back its textures (a pause menu keeps
        // the match underneath, so only replaced UI screens)
        if let (Screen::Ui(u), Some(g)) = (&mut self.screen, self.gpu.as_mut())
            && !matches!(
                t,
                Transition::Controls(_)
                    | Transition::Resume
                    | Transition::Restart
                    | Transition::Training(_)
                    | Transition::Lessons
                    | Transition::Debugger
            )
        {
            u.release_gpu(&mut g.renderer);
        }
        if let (Screen::Story(st, _), Some(g)) = (&mut self.screen, self.gpu.as_mut()) {
            st.release_gpu(&mut g.renderer);
        }
        // a match being left (result, quit, rematch, online screen, the
        // title) gives back its fighters', stage's and lifebar's textures;
        // the pause menu's transitions keep it on screen
        if let (Screen::Match(m), Some(g)) = (&mut self.screen, self.gpu.as_mut())
            && !matches!(
                t,
                Transition::Resume
                    | Transition::Restart
                    | Transition::Training(_)
                    | Transition::Lessons
                    | Transition::Debugger
            )
        {
            m.release_gpu(&mut g.renderer);
        }
        // BUTTON CONFIG opened from the pause menu: leaving it goes straight
        // back to the paused match, not through the options
        let t = match t {
            Transition::Options
                if self.parked.is_some()
                    && matches!(&self.screen, Screen::Ui(u) if u.kind == UiKind::Controls) =>
            {
                self.reopen_tab = None;
                Transition::Title
            }
            t => t,
        };
        match t {
            Transition::TouchEdit => self.open_touch_edit(),
            Transition::Quit => {
                log::info!("quit requested");
                // the temporary fighters first: which stay
                let temps = crate::temp::all(&self.lib.root);
                if !self.quick && self.ask_keep(crate::keepscreen::Reason::Quit, temps) {
                    return;
                }
                self.quit = true;
            }
            Transition::KeepDone(done) => {
                if done.dont_ask {
                    self.config.content.ask_keep = false;
                    self.saved.content.ask_keep = false;
                    self.save_config();
                }
                if let Some(c) = crate::catalog::get() {
                    c.look_installed();
                }
                match done.reason {
                    crate::keepscreen::Reason::Quit => self.quit = true,
                    _ => self.transition(Transition::Title),
                }
            }
            Transition::Netplay => {
                let n = self.config.net.clone();
                let resolve = |me: &Self, id: &str| -> Option<PathBuf> {
                    let e = me.lib.find_char(id)?;
                    me.lib
                        .prepare_char(&e)
                        .map(|(d, m)| m.def_path(&d))
                        .map_err(|err| log::error!("{id}: {err}"))
                        .ok()
                };
                let side = usize::from(n.side == 2);
                let net = match n.remote.parse::<std::net::SocketAddr>() {
                    Ok(remote) => crate::play::NetMode::P2P {
                        port: n.port,
                        remote,
                        side,
                    },
                    Err(e) => {
                        log::error!("[net] remote {:?}: {e}", n.remote);
                        self.transition(Transition::Title);
                        return;
                    }
                };
                let (Some(p1), Some(p2)) = (resolve(self, &n.p1), resolve(self, &n.p2)) else {
                    self.transition(Transition::Title);
                    return;
                };
                let stage = self
                    .lib
                    .stages()
                    .into_iter()
                    .find(|e| e.id.eq_ignore_ascii_case(&n.stage))
                    .or_else(|| self.lib.stages().into_iter().next())
                    .and_then(|e| self.lib.prepare_stage(&e).ok().map(|(d, m)| m.def_path(&d)))
                    .or_else(|| self.lib.default_stage());
                self.transition(Transition::Fight(FightSetup {
                    sim: Default::default(),
                    life: None,
                    p1,
                    p2,
                    stage,
                    ai: [0, 0],
                    net: Some(net),
                    tutorial: false,
                    ids: [String::new(), String::new()],
                    mode: None,
                    fighter_size: None,
                    arena_ai: None,
                    round_time: None,
                    teams: None,
                    run: None,
                    seed: None,
                }));
            }
            Transition::TryFighter(id) => {
                let k = crate::panel::id_key(&id);
                let ready = |e: &rugen_content::Entry| {
                    let (d, m) = crate::prepare::ready_char(&self.lib, e)?;
                    Some((m.def_path(&d), m.id))
                };
                let all = self.lib.chars();
                let is = |e: &&rugen_content::Entry| crate::panel::id_key(&e.id) == k;
                let Some((p1, id1)) = all.iter().find(is).and_then(ready) else {
                    self.transition(Transition::Admin);
                    return;
                };
                // (somebody else to hit, when there is one)
                let other = all.iter().filter(|e| !is(e)).find_map(ready);
                let (p2, id2) = other.unwrap_or_else(|| (p1.clone(), id1.clone()));
                self.trying = true;
                self.transition(Transition::Fight(FightSetup {
                    sim: Default::default(),
                    life: None,
                    p1,
                    p2,
                    stage: self.lib.default_stage(),
                    ai: [0, 0],
                    net: None,
                    tutorial: false,
                    ids: [id1, id2],
                    mode: Some(Mode::Training),
                    fighter_size: None,
                    arena_ai: None,
                    round_time: None,
                    teams: None,
                    run: None,
                    seed: None,
                }));
            }
            Transition::Resume => {
                self.drop_pause();
                self.fade = 0.0;
            }
            Transition::Training(cmd) => {
                self.drop_pause();
                self.fade = 0.0;
                if let Screen::Match(m) = &mut self.screen
                    && let Some(t) = m.training.as_mut()
                {
                    t.command(cmd);
                }
            }
            Transition::Debugger => {
                self.drop_pause();
                self.fade = 0.0;
                self.toggle_debugger();
            }
            Transition::Lessons => {
                self.drop_pause();
                self.fade = 0.0;
                let keys =
                    crate::keylabel::Labels::new(&self.config.input, 0, self.input.devices()[0]);
                if let Screen::Match(m) = &mut self.screen {
                    m.start_lessons(&keys);
                }
            }
            Transition::Restart => {
                self.drop_pause();
                self.fade = 0.0;
                if let Some(a) = self.audio.as_mut() {
                    a.stop_fight_voices();
                }
                if let Screen::Match(m) = &mut self.screen {
                    m.world.start_round();
                    // the recording no longer replays from the first frame
                    m.record = None;
                }
            }
            Transition::Continue
                if self.run.as_ref().is_some_and(|r| {
                    r.mode == Mode::Tournament && r.bracket.as_ref().is_some_and(|b| b.defer)
                }) =>
            {
                let t = self.cup_after_fight();
                self.transition(t);
            }
            Transition::Cup(view) => self.open_cup(view),
            Transition::CupStart(cfg) => {
                self.config.tournament = cfg.clone();
                self.saved.tournament = cfg.clone();
                self.save_config();
                // by teams: P1 picks a team of the setup's size
                let team = cfg.team_of();
                if team.1 > 1 {
                    self.transition(Transition::SelectTeams(
                        Mode::Tournament,
                        [team, (rugen_sim::team::TeamMode::Single, 1)],
                        [false, true],
                    ));
                } else {
                    self.transition(Transition::Select(Mode::Tournament));
                }
            }
            Transition::CupWatch => {
                let t = self.cup_watch().unwrap_or(Transition::CupSkip);
                self.transition(t);
            }
            Transition::CupSkip => {
                let lib = &self.lib;
                if let Some(run) = self.run.as_mut() {
                    run.cup_skip();
                    run.note_names(&|id| {
                        lib.chars()
                            .into_iter()
                            .find(|e| e.id.eq_ignore_ascii_case(id))
                            .and_then(|e| crate::prepare::ready_char(lib, &e))
                            .map(|(_, m)| m.display_name)
                            .unwrap_or_else(|| id.to_string())
                    });
                }
                self.save_cup();
                let r = self.run.as_ref().map_or(0, |r| r.reveal_round);
                self.transition(Transition::Cup(crate::cupscreen::View::Round(r)));
            }
            Transition::CupContinue => {
                use crate::cupscreen::View;
                let boss = self.run.as_ref().is_some_and(|r| r.boss_next());
                let view = match self.run.as_ref().and_then(|r| r.bracket.as_ref()) {
                    None => None,
                    // the bracket won in a boss cup: the boss fight from the bracket
                    Some(b) if b.finished() && boss => Some(View::Bracket),
                    Some(b) if b.finished() => Some(View::Podium),
                    // P1 out: the next round's reveal (WATCH / SKIP)
                    Some(b) if !b.alive() || b.cpu_next().is_some() => Some(View::Round(b.round)),
                    Some(_) => Some(View::Bracket),
                };
                if let Some(run) = self.run.as_mut() {
                    run.cup_update();
                }
                self.save_cup();
                match view {
                    Some(v) => self.transition(Transition::Cup(v)),
                    None => self.transition(Transition::Title),
                }
            }
            Transition::CupFight => {
                // the bracket won in a boss cup: the boss
                let t = if self.run.as_ref().is_some_and(|r| r.boss_next()) {
                    self.boss_versus()
                } else {
                    let stage = self.run.as_mut().and_then(|r| r.first_stage.take());
                    self.run_fight(stage)
                };
                self.transition(t.unwrap_or(Transition::Title));
            }
            Transition::CupResume => {
                let t = self.resume_cup();
                // (its fighter is gone: the setup again, without the offer)
                if t.is_none() {
                    crate::cupsave::clear(&self.lib.root);
                }
                self.transition(t.unwrap_or(Transition::Cup(crate::cupscreen::View::Setup)));
            }
            Transition::CupRedraw => {
                let seed = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0x9e37_79b9, |d| d.subsec_nanos());
                if let Some(b) = self.run.as_mut().and_then(|r| r.bracket.as_mut())
                    && b.untouched()
                    && let Some(new) = b.redrawn(seed)
                {
                    *b = new;
                }
                self.save_cup();
                self.transition(Transition::Cup(crate::cupscreen::View::Bracket));
            }
            // LEAVE: the cup stays on disk, SETUP offers it again
            Transition::CupQuit => {
                self.save_cup();
                self.transition(Transition::Title);
            }
            Transition::CupDone => {
                self.run = None;
                crate::cupsave::clear(&self.lib.root);
                // the fighters drawn to fill the cup: which stay
                let temps =
                    crate::temp::this_session(&self.lib.root, Some(crate::temp::Origin::Cup));
                if !self.ask_keep(crate::keepscreen::Reason::Cup, temps) {
                    self.transition(Transition::Title);
                }
            }
            Transition::Continue => match self.run_next() {
                Some(t) => self.transition(t),
                // a cleared arcade ladder: the fighter's ending
                None if self.arcade_ending().is_some() => {
                    if let Some(p) = self.arcade_ending() {
                        self.transition(Transition::Story(p, Box::new(Transition::Title)));
                    }
                }
                // an ended CHALLENGE run goes back to its menu (the new best on it)
                None if self.run.as_ref().is_some_and(|r| r.mode.is_challenge())
                    && UiScreen::available(&self.motif_dir, UiKind::Challenge) =>
                {
                    self.transition(Transition::Challenge)
                }
                None if self.run.as_ref().is_some_and(|r| r.mode.floor().is_some())
                    && UiScreen::available(&self.motif_dir, UiKind::Special) =>
                {
                    self.transition(Transition::Special)
                }
                None => self.transition(Transition::Title),
            },
            Transition::Story(path, then) => {
                match crate::storyboard::StoryScreen::load(&path, &self.data_dir) {
                    Ok(st) => {
                        log::info!("storyboard {}", path.display());
                        self.screen = Screen::Story(Box::new(st), then);
                    }
                    Err(e) => {
                        log::warn!("storyboard not played: {e:#}");
                        self.transition(*then);
                    }
                }
            }
            Transition::SpecialAt(page) => {
                self.transition(Transition::Special);
                if let (Screen::Ui(u), Some(sys)) = (&mut self.screen, self.system.as_ref()) {
                    u.open_special(page, sys);
                }
            }
            Transition::Challenge
            | Transition::Special
            | Transition::Practice
            | Transition::Catalog
            | Transition::Admin => {
                self.run = None;
                let kind = match t {
                    Transition::Challenge => UiKind::Challenge,
                    Transition::Special => UiKind::Special,
                    Transition::Catalog => UiKind::Catalog,
                    Transition::Admin => UiKind::Admin,
                    _ => UiKind::Practice,
                };
                self.screen = match self.system.as_ref() {
                    Some(sys) if UiScreen::available(&self.motif_dir, kind) => {
                        match UiScreen::load(
                            kind,
                            &self.motif_dir,
                            &self.lib.root,
                            sys,
                            &self.config,
                            &self.lib,
                        ) {
                            Ok(u) => Screen::Ui(Box::new(u)),
                            Err(e) => {
                                log::error!("{kind:?} page: {e:#}");
                                self.transition(Transition::Title);
                                return;
                            }
                        }
                    }
                    _ => {
                        self.transition(Transition::Title);
                        return;
                    }
                };
            }
            Transition::Result(info) => {
                log::info!(
                    "match over: winner {:?} rounds {:?}",
                    info.winner,
                    info.wins
                );
                // harness: `RUGEN_HARNESS_REMATCH=n` plays the same fight
                // again n times in one process (texture / memory checks)
                if self.quick && self.rematches_left > 0 {
                    self.rematches_left -= 1;
                    self.transition(Transition::Fight(info.setup));
                    return;
                }
                if self.rematches_left > 0 && crate::invite::is_match(&info.setup) {
                    self.rematches_left -= 1;
                    crate::invite::with(|r| r.tunnel.seat(true));
                    self.transition(Transition::Online);
                    return;
                }
                self.screen = match self.system.as_ref() {
                    Some(sys) if UiScreen::available(&self.motif_dir, UiKind::Result) => {
                        match UiScreen::load_result(
                            &self.motif_dir,
                            &self.lib.root,
                            sys,
                            &self.config,
                            &self.lib,
                            *info,
                        ) {
                            Ok(u) => Screen::Ui(Box::new(u)),
                            Err(e) => {
                                log::error!("ui/result.toml: {e:#}");
                                self.transition(Transition::Continue);
                                return;
                            }
                        }
                    }
                    _ => {
                        self.transition(if self.quick {
                            Transition::Quit
                        } else {
                            Transition::Continue
                        });
                        return;
                    }
                };
            }
            Transition::Online if self.parked_online.is_some() => {
                // back from the fighter pick without a pick
                if let Some(mut o) = self.parked_online.take() {
                    o.pick_cancelled();
                    self.screen = Screen::Online(o);
                }
            }
            Transition::LanSelect => match std::mem::replace(&mut self.screen, Screen::Blank) {
                Screen::Online(o) => {
                    self.parked_online = Some(o);
                    self.open_select(Mode::Netplay);
                }
                other => self.screen = other,
            },
            // who joins a LAN match brings a fighter, not a stage
            Transition::StageSelect(plan)
                if plan.mode == Mode::Netplay
                    && self.parked_online.as_ref().is_some_and(|o| o.joins()) =>
            {
                let colour = plan.setup.sim.picked.map_or(0, |c| c[0][0]);
                self.lan_chosen(plan.setup.ids[0].clone(), colour, None);
            }
            // the LAN pick ends where the fight would start
            Transition::Versus(setup, _)
                if setup.mode == Some(Mode::Netplay) && setup.net.is_none() =>
            {
                let id = |p: &std::path::Path| {
                    crate::prepare::pending_of(p).map_or_else(|| manifest_id(p), |(_, id)| id)
                };
                let stage = setup.stage.as_deref().map(id).unwrap_or_default();
                let colour = setup.sim.picked.map_or(0, |c| c[0][0]);
                self.lan_chosen(id(&setup.p1), colour, Some(stage));
            }
            Transition::OnlineFighter(id) => match self.parked_online.as_ref() {
                Some(o) if o.hosts_stage() && !o.brisk() => {
                    let names = o.stage_names(&id);
                    let plan = crate::stagesel::StagePlan::online(id, o.room_mode(), names);
                    self.transition(Transition::StageSelect(Box::new(plan)));
                }
                Some(_) => self.transition(Transition::OnlinePicked(id, None)),
                None => self.transition(Transition::Online),
            },
            Transition::OnlinePicked(id, stage) => match self.parked_online.take() {
                Some(mut o) => {
                    let stage = stage.or_else(|| {
                        let draws = o.brisk() && o.hosts_stage();
                        draws.then(|| o.drawn_stage()).flatten()
                    });
                    o.picked(&id, stage);
                    // the cards from here to the fight, the ONLINE screen under them
                    if o.brisk()
                        && let Some(sys) = self.system.as_ref()
                        && UiScreen::available(&self.motif_dir, UiKind::Meeting)
                        && let Ok(u) = UiScreen::load_meeting(
                            &self.motif_dir,
                            &self.lib.root,
                            sys,
                            &self.config,
                            &self.lib,
                        )
                    {
                        self.parked_online = Some(o);
                        self.screen = Screen::Ui(Box::new(u));
                        self.play_system_music("vs");
                        return;
                    }
                    self.screen = Screen::Online(o);
                }
                None => self.transition(Transition::Online),
            },
            Transition::OnlineSelect => {
                // from the online screen, or back from the host's stage pick
                let mut o = match self.parked_online.take() {
                    Some(o) => o,
                    None => match std::mem::replace(&mut self.screen, Screen::Blank) {
                        Screen::Online(o) => o,
                        other => {
                            self.screen = other;
                            return;
                        }
                    },
                };
                let ui = self
                    .system
                    .as_ref()
                    .filter(|_| UiScreen::available(&self.motif_dir, UiKind::Select(Mode::Online)))
                    .and_then(|sys| {
                        UiScreen::load(
                            UiKind::Select(Mode::Online),
                            &self.motif_dir,
                            &self.lib.root,
                            sys,
                            &self.config,
                            &self.lib,
                        )
                        .map_err(|e| log::warn!("ui/select.toml: {e:#}"))
                        .ok()
                    });
                match ui {
                    Some(mut u) => {
                        if let Some(sys) = self.system.as_ref() {
                            let (name, fighter) = o.opponent();
                            u.set_online_foe(name, fighter, sys);
                            if let Some(team) = o.room_team() {
                                u.set_online_team(team, sys);
                            }
                            if o.brisk() {
                                u.light_fighter(&o.usual(), sys);
                            }
                        }
                        self.parked_online = Some(o);
                        self.screen = Screen::Ui(Box::new(u));
                    }
                    None => {
                        // no pick screen in this theme: bring the main fighter
                        o.pick_default();
                        self.screen = Screen::Online(o);
                    }
                }
            }
            Transition::Online => {
                let r = match self.online_auto.take() {
                    Some(auto) => OnlineScreen::load_auto(
                        &self.motif_dir,
                        &self.lib.root,
                        &self.lib,
                        &self.config,
                        auto,
                    ),
                    None => {
                        OnlineScreen::load(&self.motif_dir, &self.lib.root, &self.lib, &self.config)
                    }
                };
                self.screen = match r {
                    Ok(mut o) => {
                        o.resume_invite();
                        Screen::Online(Box::new(o))
                    }
                    Err(e) => {
                        log::error!("online: {e:#}");
                        self.transition(Transition::Title);
                        return;
                    }
                };
            }
            Transition::Profile => {
                let r = OnlineScreen::load_profile(
                    &self.motif_dir,
                    &self.lib.root,
                    &self.lib,
                    &self.config,
                );
                self.screen = match r {
                    Ok(o) => Screen::Online(Box::new(o)),
                    Err(e) => {
                        log::error!("profile: {e:#}");
                        self.transition(Transition::Title);
                        return;
                    }
                };
            }
            Transition::OnlineServer(host, room) => {
                let r = OnlineScreen::load_server(
                    &self.motif_dir,
                    &self.lib.root,
                    &self.lib,
                    &self.config,
                    &host,
                    room,
                );
                self.screen = match r {
                    Ok(o) => Screen::Online(Box::new(o)),
                    Err(e) => {
                        log::error!("server link: {e:#}");
                        self.transition(Transition::Title);
                        return;
                    }
                };
            }
            Transition::OnlineWatch(code) => {
                let r = OnlineScreen::load_watch(
                    &self.motif_dir,
                    &self.lib.root,
                    &self.lib,
                    &self.config,
                    &code,
                );
                self.screen = match r {
                    Ok(o) => Screen::Online(Box::new(o)),
                    Err(e) => {
                        log::error!("watch link: {e:#}");
                        self.transition(Transition::Title);
                        return;
                    }
                };
            }
            Transition::Title if self.parked.is_some() => {
                // the options were opened from the pause menu: back to the match
                if let Some(m) = self.parked.take() {
                    self.screen = Screen::Match(m);
                    self.open_pause(0);
                }
            }
            Transition::Title if !self.booted && !self.quick => {
                // the screenpack's logo and intro once, before the first title
                self.booted = true;
                let stories = self
                    .system
                    .as_ref()
                    .map(|sys| crate::storyboard::system_storyboards(&sys.def_path, &self.data_dir))
                    .unwrap_or_default();
                let t = stories
                    .into_iter()
                    .rev()
                    .fold(Transition::Title, |then, p| {
                        Transition::Story(p, Box::new(then))
                    });
                self.transition(t);
            }
            Transition::Title if !self.keep_checked && !self.quick => {
                // the last session's temporary fighters (closed without QUIT)
                self.keep_checked = true;
                let temps = crate::temp::left_over(&self.lib.root);
                if !self.ask_keep(crate::keepscreen::Reason::LastTime, temps) {
                    self.transition(Transition::Title);
                }
            }
            Transition::Title => {
                crate::invite::close();
                // leaving the online flow drops a parked matchup (the worker leaves it)
                self.parked_online = None;
                self.online_match = None;
                self.save_replay();
                self.drop_pause();
                self.run = None;
                self.play_system_music("title");
                let netplay = !self.config.net.remote.trim().is_empty();
                // the LESSONS live in the Training pause menu (a theme with one)
                let lessons = UiScreen::available(&self.motif_dir, UiKind::Pause);
                self.screen = match self.system.as_ref() {
                    Some(sys) if UiScreen::available(&self.motif_dir, UiKind::Title) => {
                        match UiScreen::load(
                            UiKind::Title,
                            &self.motif_dir,
                            &self.lib.root,
                            sys,
                            &self.config,
                            &self.lib,
                        ) {
                            Ok(u) => Screen::Ui(Box::new(u)),
                            Err(e) => {
                                log::error!("ui/title.toml: {e:#}");
                                Screen::Title(Box::new(TitleScreen::new(sys, netplay, lessons)))
                            }
                        }
                    }
                    Some(sys) => Screen::Title(Box::new(TitleScreen::new(sys, netplay, lessons))),
                    None => {
                        log::error!("no system.def: cannot show the title screen");
                        self.quit = true;
                        Screen::Blank
                    }
                };
            }
            Transition::Options => {
                self.screen = match self.system.as_ref() {
                    Some(sys) if UiScreen::available(&self.motif_dir, UiKind::Options) => {
                        match UiScreen::load(
                            UiKind::Options,
                            &self.motif_dir,
                            &self.lib.root,
                            sys,
                            &self.config,
                            &self.lib,
                        ) {
                            Ok(u) => Screen::Ui(Box::new(u)),
                            Err(e) => {
                                log::error!("ui/options.toml: {e:#}");
                                Screen::Options(Box::new(OptionsScreen::new(
                                    self.config.clone(),
                                    sys,
                                    self.lib.themes(),
                                )))
                            }
                        }
                    }
                    Some(sys) => Screen::Options(Box::new(OptionsScreen::new(
                        self.config.clone(),
                        sys,
                        self.lib.themes(),
                    ))),
                    None => Screen::Blank,
                };
                if let (Some(tab), Screen::Ui(u), Some(sys)) = (
                    self.reopen_tab.take(),
                    &mut self.screen,
                    self.system.as_ref(),
                ) {
                    u.set_tab(tab, sys);
                }
            }
            Transition::OptionsTab(tab) => {
                self.reopen_tab = Some(tab);
                self.transition(Transition::Options);
            }
            Transition::Controls(player) => {
                let loaded = match self.system.as_ref() {
                    Some(sys) if UiScreen::available(&self.motif_dir, UiKind::Controls) => {
                        match UiScreen::load(
                            UiKind::Controls,
                            &self.motif_dir,
                            &self.lib.root,
                            sys,
                            &self.config,
                            &self.lib,
                        ) {
                            Ok(mut u) => {
                                u.set_player(player, sys);
                                u.set_from_pause(self.parked.is_some(), sys);
                                Some(u)
                            }
                            Err(e) => {
                                log::error!("ui/controls.toml: {e:#}");
                                None
                            }
                        }
                    }
                    _ => None,
                };
                match loaded {
                    Some(u) => self.screen = Screen::Ui(Box::new(u)),
                    None => {
                        log::warn!("no ui/controls.toml in this theme");
                        self.transition(Transition::Options);
                    }
                }
            }
            Transition::SelectAgain(mode, picks) => {
                self.open_select(mode);
                if let (Screen::Ui(u), Some(sys)) = (&mut self.screen, self.system.as_ref()) {
                    u.restore_picks(&picks, sys);
                }
            }
            Transition::StageSelect(mut plan) => {
                if let Some(floor) = plan.mode.watched_floor() {
                    plan.list = floor;
                }
                if plan.mode == Mode::Training {
                    if self.training_cfg.brawl {
                        plan.list = Mode::Brawl;
                    } else if self.training_cfg.free {
                        plan.list = Mode::Free;
                    } else if self.training_cfg.depth {
                        plan.list = Mode::Depth;
                    }
                }
                self.screen = match self.system.as_ref() {
                    Some(sys) if UiScreen::available(&self.motif_dir, UiKind::Stages) => {
                        match UiScreen::load_stages(
                            &self.motif_dir,
                            &self.lib.root,
                            sys,
                            &self.config,
                            &self.lib,
                            *plan,
                        ) {
                            Ok(u) => Screen::Ui(Box::new(u)),
                            Err(e) => {
                                log::error!("ui/stages.toml: {e:#}");
                                self.transition(Transition::Title);
                                return;
                            }
                        }
                    }
                    // a theme without a stage screen: a random stage, straight to the VS screen
                    _ => {
                        let mut plan = *plan;
                        let stages: Vec<PathBuf> =
                            crate::stagesel::load_stages(&self.lib, plan.list)
                                .iter()
                                .filter_map(crate::stagesel::StageItem::def)
                                .collect();
                        let k = (self.ticks as usize) % stages.len().max(1);
                        plan.setup.stage =
                            stages.get(k).cloned().or_else(|| self.lib.default_stage());
                        self.transition(Transition::Versus(plan.setup, plan.portraits));
                        return;
                    }
                };
            }
            // VS MODE and WATCH: the TEAM MODE step first (a theme with it)
            Transition::Select(mode)
                if matches!(mode, Mode::Versus | Mode::Watch)
                    && UiScreen::available(&self.motif_dir, UiKind::Teams(mode))
                    && UiScreen::available(&self.motif_dir, UiKind::Select(mode)) =>
            {
                self.run = None;
                self.play_system_music("select");
                let last = self
                    .last_teams
                    .iter()
                    .find(|(m, _)| *m == mode)
                    .map(|(_, t)| *t);
                let devices = self.input.devices();
                let tag = [0, 1].map(|i| {
                    crate::keylabel::cap(&self.config.input, i, crate::keylabel::TAG, devices[i])
                        .plain()
                });
                let loaded = self.system.as_ref().map(|sys| {
                    UiScreen::load_teams(
                        &self.motif_dir,
                        &self.lib.root,
                        sys,
                        &self.config,
                        &self.lib,
                        mode,
                        last,
                        tag,
                    )
                });
                match loaded {
                    Some(Ok(u)) => self.screen = Screen::Ui(Box::new(u)),
                    Some(Err(e)) => {
                        log::error!("ui/teams.toml: {e:#}");
                        self.open_select(mode);
                    }
                    None => self.screen = Screen::Blank,
                }
            }
            Transition::SelectTeams(mode, teams, cpu) => {
                self.last_teams.retain(|(m, _)| *m != mode);
                self.last_teams.push((mode, (teams, cpu)));
                self.open_select(mode);
                if let (Screen::Ui(u), Some(sys)) = (&mut self.screen, self.system.as_ref()) {
                    u.set_teams(teams, cpu, sys);
                }
            }
            Transition::Select(mode) => self.open_select(mode),
            // the debugger has no VS screen: straight into its match
            Transition::Versus(setup, _) if setup.mode == Some(Mode::Debugger) => {
                self.transition(Transition::Fight(setup));
            }
            Transition::Versus(setup, sides)
                if self.system.is_some()
                    && UiScreen::available(&self.motif_dir, UiKind::Build)
                    && crate::buildscreen::wanted(
                        &setup,
                        self.training_cfg.free || self.training_cfg.brawl,
                    ) =>
            {
                self.open_build(setup, sides);
            }
            Transition::Versus(setup, sides) => {
                // the build taken to a ladder is the whole ladder's
                if let Some(run) = self.run.as_mut() {
                    run.builds = setup.sim.builds.or(run.builds);
                }
                self.play_system_music("vs");
                // load both fighters and the stage while the versus screen shows
                if matches!(setup.net, Some(crate::play::NetMode::Relay { .. })) {
                    self.start_ahead(&setup);
                } else {
                    crate::prepare::preload(&setup, &self.data_dir);
                }
                // a local fight whose content is ready loads now: the versus
                // screen's idle frames put its sprites on the GPU
                // (`Match::prefetch`), so the first fight frame uploads nothing
                if setup.net.is_none() && crate::prepare::waiting_for(&setup).is_empty() {
                    let mut ready = setup.clone();
                    if crate::prepare::resolve_pending(&mut ready) {
                        let t = Instant::now();
                        match Match::load(&ready, &self.motif_dir, &self.data_dir, &self.config) {
                            Ok(m) => {
                                crate::timing::took("loading the fight ahead", t.elapsed());
                                self.warm_fight =
                                    Some((warm_key(&ready), self.config.clone(), Box::new(m)));
                            }
                            Err(e) => log::warn!("loading the fight ahead: {e:#}"),
                        }
                    }
                }
                self.screen = match self.system.as_ref() {
                    Some(sys) if UiScreen::available(&self.motif_dir, UiKind::Versus) => {
                        match UiScreen::load_versus(
                            &self.motif_dir,
                            &self.lib.root,
                            sys,
                            &self.config,
                            &self.lib,
                            setup.clone(),
                            sides,
                        ) {
                            Ok(u) => Screen::Ui(Box::new(u)),
                            Err(e) => {
                                log::error!("ui/vs.toml: {e:#}");
                                self.transition(Transition::Fight(setup));
                                return;
                            }
                        }
                    }
                    Some(sys) => Screen::Versus(Box::new(VersusScreen::new(setup, sides, sys))),
                    None => {
                        self.transition(Transition::Fight(setup));
                        return;
                    }
                };
            }
            Transition::Fight(setup) => {
                // a pick still converting in the background: wait on the
                // versus screen (or wherever we are), then fight
                if !crate::prepare::waiting_for(&setup).is_empty() {
                    if self.waiting_fight.is_none() {
                        log::info!("the fight waits for a fighter or stage being prepared");
                    }
                    self.waiting_fight = Some(setup);
                    return;
                }
                let mut setup = setup;
                if !crate::prepare::resolve_pending(&mut setup) {
                    log::error!("a fighter or stage of this fight could not be prepared");
                    #[cfg(target_os = "android")]
                    crate::android::toast(crate::lang::t("catalog.fight_not_ready"));
                    self.transition(Transition::Title);
                    return;
                }
                self.drop_pause();
                if let Some(mut parked) = self.parked.take()
                    && let Some(g) = self.gpu.as_mut()
                {
                    parked.release_gpu(&mut g.renderer);
                }
                // the fight being replaced (rematch, next arcade stage, online
                // rematch) takes its voices and samples with it
                if let Some(a) = self.audio.as_mut() {
                    a.release_fight();
                }
                self.match_stats = Default::default();
                // online: both sides must simulate with the same settings
                let cfg = self.fight_config(&setup);
                crate::timing::fight_requested();
                let load_start = Instant::now();
                let loaded = self.load_fight(&setup, &cfg);
                crate::timing::took("loading the fight", load_start.elapsed());
                match loaded {
                    Ok(mut m) => {
                        m.start_label = crate::keylabel::Labels::new(
                            &self.config.input,
                            0,
                            self.input.devices()[0],
                        )
                        .start();
                        // Tag teams: what each side presses for TAG
                        for side in 0..2 {
                            m.tag_labels[side] = crate::keylabel::cap(
                                &self.config.input,
                                side,
                                crate::keylabel::TAG,
                                self.input.devices()[side],
                            )
                            .plain();
                            // arena hints: X jumps off a ledge, B grabs an item
                            m.arena_caps[side] = [7, 5].map(|slot| {
                                crate::keylabel::cap(
                                    &self.config.input,
                                    side,
                                    slot,
                                    self.input.devices()[side],
                                )
                                .plain()
                            });
                        }
                        if setup.tutorial {
                            let keys = crate::keylabel::Labels::new(
                                &self.config.input,
                                0,
                                self.input.devices()[0],
                            );
                            m.tutorial =
                                Some(crate::tutorial::Tutorial::new(&m.world.data[0], &keys));
                        }
                        if let Some(a) = self.audio.as_mut() {
                            let own = || {
                                crate::music::for_fight(
                                    &self.lib.root,
                                    m.bgm_missing.as_deref(),
                                    crate::play::fresh_seed(),
                                )
                            };
                            let song = m.bgm.clone().or_else(own);
                            a.play_music(song.as_deref(), m.bgm_volume, true);
                        }
                        if setup.net.is_some() {
                            m.ranked = self.online_match.as_ref().map(|om| om.ranked);
                            log::info!(
                                "online fight: ranked {:?}, life {:?}",
                                m.ranked,
                                [0, 1].map(|i| m.world.players[i].life_max)
                            );
                        }
                        // the training lab: local TRAINING matches only
                        if crate::training::applies(&setup) {
                            let mut t = crate::training::Training::new(self.training_cfg.clone());
                            let devices = self.input.devices();
                            let labels = [0, 1].map(|i| {
                                crate::keylabel::Labels::new(&self.config.input, i, devices[i])
                            });
                            t.set_labels([&labels[0], &labels[1]]);
                            m.training = Some(t);
                        }
                        // never a recording of a replay being played
                        if setup.net.is_none() && self.replay.is_none() {
                            let mut rec = crate::replay::Replay::new(
                                &setup,
                                m.world.fighter_size,
                                m.world.arena_ai,
                                m.world.round.config.round_time,
                                m.world.seed(),
                                m.world.life,
                            );
                            // the camera and movement it is played with
                            rec.sim = m.sim_rules;
                            m.record = Some(rec);
                        } else if let Some(crate::play::NetMode::P2P { side, .. }) = &setup.net {
                            // LAN: the header now, the session's inputs when
                            // it is saved (`save_replay`)
                            m.record = Some(m.lan_recording(*side));
                        }
                        if let Some(r) = self.replay.take() {
                            m.playback = Some((r.inputs, 0));
                            m.edit_plan = r.edits;
                            m.feel_plan = r.feels;
                        }
                        let initial = m.world.events.clone();
                        m.handle_events(initial, &mut self.audio);
                        if let Some(g) = self.gpu.as_mut() {
                            m.init_gpu(&mut g.renderer);
                        }
                        // scripted screenshots start once the round is live
                        if self.harness.script.is_some()
                            && self.harness.frames.is_none()
                            && setup.net.is_none()
                        {
                            let mut guard = 0;
                            while m.world.round.round_state() != 2 && guard < 2000 {
                                m.world.step(&[Buttons::default(), Buttons::default()]);
                                guard += 1;
                            }
                            let p = &mut m.world.players[0];
                            p.power = p.power_max;
                        }
                        // `rugen debug`, PRACTICE → DEBUGGER (offline only)
                        let debug = self.harness.debug || setup.mode == Some(Mode::Debugger);
                        if debug && setup.net.is_none() {
                            self.open_debugger(&mut m);
                        } else {
                            self.close_debugger();
                        }
                        self.screen = Screen::Match(Box::new(m));
                    }
                    Err(e) => {
                        log::error!("could not start the match: {e:#}");
                        if self.quick {
                            self.quit = true;
                        } else {
                            self.transition(Transition::Title);
                        }
                    }
                }
            }
        }
    }

    /// Training: open the debugger on the running match, or close it (F12,
    /// the pause menu's DEBUGGER). Never online.
    fn toggle_debugger(&mut self) {
        let Screen::Match(m) = std::mem::replace(&mut self.screen, Screen::Blank) else {
            return;
        };
        let mut m = m;
        if m.debugger.is_some() {
            m.detach_debugger();
            self.screen = Screen::Match(m);
            self.close_debugger();
        } else if !m.is_net() {
            log::info!("debugger opened on the training match");
            self.open_debugger(&mut m);
            self.screen = Screen::Match(m);
        } else {
            self.screen = Screen::Match(m);
        }
    }

    /// Drop the debugger's panel (its match is gone or no longer debugged).
    fn close_debugger(&mut self) {
        self.debug_view = None;
        if let Some(mut u) = self.debug_ui.take()
            && let Some(g) = self.gpu.as_mut()
        {
            u.release_gpu(&mut g.renderer);
        }
    }

    /// The fighter select for `mode` (the UI screen, else the screenpack's).
    /// Our side of a LAN match is chosen: back to where it is arranged.
    fn lan_chosen(&mut self, fighter: String, colour: u8, stage: Option<String>) {
        let Some(mut o) = self.parked_online.take() else {
            self.transition(Transition::Online);
            return;
        };
        self.config.net.p1.clone_from(&fighter);
        self.config.net.colour = colour;
        if let Some(stage) = &stage {
            self.config.net.stage.clone_from(stage);
        }
        self.saved.net.clone_from(&self.config.net);
        o.lan_picked(fighter, colour, stage);
        self.screen = Screen::Online(o);
        self.play_system_music("title");
    }

    fn open_select(&mut self, mode: Mode) {
        // a run ends where its fighter select opens again
        self.run = None;
        self.play_system_music("select");
        self.screen = match self.system.as_ref() {
            Some(sys) if UiScreen::available(&self.motif_dir, UiKind::Select(mode)) => {
                match UiScreen::load(
                    UiKind::Select(mode),
                    &self.motif_dir,
                    &self.lib.root,
                    sys,
                    &self.config,
                    &self.lib,
                ) {
                    Ok(u) => Screen::Ui(Box::new(u)),
                    Err(e) => {
                        log::warn!("ui/select.toml: {e:#}; using the screenpack select");
                        Screen::Select(Box::new(SelectScreen::new(
                            mode,
                            sys,
                            &self.lib,
                            self.config.game.ai_level,
                        )))
                    }
                }
            }
            Some(sys) => Screen::Select(Box::new(SelectScreen::new(
                mode,
                sys,
                &self.lib,
                self.config.game.ai_level,
            ))),
            None => Screen::Blank,
        };
    }

    /// `rugen debug`: attach the debugger to a new match and open its panel.
    fn open_debugger(&mut self, m: &mut Match) {
        m.attach_debugger(&self.data_dir);
        let Some(sys) = self.system.as_ref() else {
            return;
        };
        match UiScreen::load(
            UiKind::Debug,
            &self.motif_dir,
            &self.lib.root,
            sys,
            &self.config,
            &self.lib,
        ) {
            Ok(u) => {
                if let Some(mut old) = self.debug_ui.replace(Box::new(u))
                    && let Some(g) = self.gpu.as_mut()
                {
                    old.release_gpu(&mut g.renderer);
                }
            }
            Err(e) => log::warn!("ui/debug.toml: {e:#}"),
        }
    }

    /// The debugger panel's tick: new data, its buttons, a click on the fight.
    fn tick_debugger(&mut self) {
        if self.pause.is_some() {
            return;
        }
        let (Screen::Match(m), Some(du), Some(sys), Some(g)) = (
            &mut self.screen,
            self.debug_ui.as_mut(),
            self.system.as_mut(),
            self.gpu.as_mut(),
        ) else {
            return;
        };
        if let Some(d) = m.debug_data() {
            du.set_debug_data(d, sys);
        }
        // the mouse only: the keys belong to the fighters
        let _ = du.tick([Buttons::default(); 2], sys, &mut g.renderer, &mut |_| {});
        let actions = du.take_debug_actions();
        for a in &actions {
            if a == "view" {
                if let (Some((x, y)), Some((cam, rect))) = (du.mouse_virtual(), self.debug_view) {
                    m.debug_pick(debug_unmap(&cam, rect, [x, y]));
                }
            } else {
                m.debug_action(a);
            }
        }
        if !actions.is_empty()
            && let Some(d) = m.debug_data()
        {
            du.set_debug_data(d, sys);
        }
    }

    /// One shell tick (menus or a match), measured by the latency probe.
    fn tick(&mut self) {
        let start = Instant::now();
        // a fight waiting for a fighter or stage being prepared
        if let Some(setup) = self.waiting_fight.as_ref() {
            let waits = crate::prepare::waiting_for(setup);
            if waits.is_empty() {
                if let Some(setup) = self.waiting_fight.take() {
                    self.transition(Transition::Fight(setup));
                }
            } else if let (Screen::Ui(u), Some(sys)) = (&mut self.screen, self.system.as_ref()) {
                u.set_waiting(&waits, sys);
            }
        }
        self.tick_inner();
        if let Some(a) = self.audio.as_mut() {
            let c = &self.config.audio;
            crate::jukebox::drive(a, c.master <= 0.0 || c.music <= 0.0);
        }
        if crate::framestats::enabled() {
            crate::framestats::add(crate::framestats::Phase::Update, start.elapsed());
        }
        self.dirty = true;
        self.latency
            .ticked(start, self.harness.script.is_some() && self.is_match());
    }

    /// Run the ticks that are due by the wall clock.
    fn run_ticks(&mut self) {
        let now = Instant::now();
        let gap = now - self.last;
        self.last = now;
        // a suspend (or any long stall) resumes where it stopped: one tick,
        // not a burst catching up on the time away
        // (online the rollback session catches up on its own terms)
        let online = matches!(&self.screen, Screen::Match(m) if m.is_net());
        if gap > RESUME_GAP && !online {
            log::info!("resumed after {:.1} s: no catching up", gap.as_secs_f32());
            self.tick_acc = self.tick_len();
        } else {
            self.tick_acc += gap;
        }
        // the tick length can stretch a little during online matches
        // (time sync); it is read again before every tick
        let mut len = self.tick_len();
        // harness: RUGEN_HARNESS_FAST=n runs n ticks per drawn frame
        if let Some(n) = harness_fast() {
            self.tick_acc = len * n;
        }
        while self.tick_acc >= len {
            self.tick_acc -= len;
            self.tick();
            len = self.tick_len();
            // a harness screenshot shows exactly frame N, even after a slow frame
            if self.quit
                || (self.shot_armed && self.harness.shot.is_some())
                || self.extra_shot.is_some()
            {
                break;
            }
        }
        if self.tick_acc > len * 4 {
            self.tick_acc = Duration::ZERO;
        }
    }

    fn is_match(&self) -> bool {
        matches!(self.screen, Screen::Match(_))
    }

    /// Length of the current tick: 1/60 s, stretched slightly by an online
    /// match's time sync while this side runs ahead of the other player.
    fn tick_len(&self) -> Duration {
        match &self.screen {
            Screen::Match(m) if self.pause.is_none() => m.tick_duration(),
            _ => TICK,
        }
    }

    fn tick_inner(&mut self) {
        if self.fade > 0.0 {
            self.fade -= 1.0 / 12.0;
        }
        let lang_saved = self.lang_watch.poll();
        if lang_saved {
            crate::lang::load(&self.lib.assets, &self.config.interface.lang);
        }
        if lang_saved
            || self
                .theme_watch
                .as_mut()
                .is_some_and(crate::themes::Watch::poll)
        {
            self.live_reload_theme();
        }
        if self.debug_ui.is_some() {
            self.tick_debugger();
        }
        self.input.poll();
        self.key_ticks += 1;
        let due: Vec<(String, u32)> = self
            .harness
            .keys
            .iter()
            .filter(|(t, _, _)| *t == self.key_ticks)
            .map(|(_, k, hold)| (k.clone(), *hold))
            .collect();
        for (name, hold) in due {
            let key = crate::input::parse_key(&name);
            self.key(&key, true);
            self.key_releases.push((self.key_ticks + hold.max(1), key));
        }
        let t = self.key_ticks;
        let (up, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.key_releases)
            .into_iter()
            .partition(|(at, _)| *at <= t);
        self.key_releases = keep;
        for (_, key) in up {
            self.key(&key, false);
        }
        self.sync_touch();
        for (_, f) in crate::touch::harness().iter().filter(|(at, _)| *at == t) {
            self.finger(*f);
        }
        // scripted mouse (`--mouse`)
        let acts: Vec<MouseAct> = self
            .harness
            .mouse
            .iter()
            .filter(|(at, _)| *at == t)
            .map(|(_, a)| *a)
            .collect();
        for a in acts {
            match a {
                MouseAct::Move(x, y) => self.mouse_moved(x, y),
                MouseAct::Click => {
                    self.mouse_button(true);
                    self.mouse_releases.push(t + 3);
                }
                MouseAct::Wheel(l) => self.mouse_wheel(l),
            }
        }
        if self.mouse_releases.contains(&t) {
            self.mouse_releases.retain(|at| *at != t);
            self.mouse_button(false);
        }
        if self.mouse.tick(u64::from(t)) {
            self.mouse_to_screen(MouseEvent::Left);
        }
        let (right, sequences) = (
            !matches!(&self.screen, Screen::Match(m) if !m.faces_right()),
            self.macro_sequences(),
        );
        let macros = &self.config.touch.macros;
        let mut mask = self.touch.macros.tick(macros, right, sequences);
        // an arena's letters: what the fingers on them came to
        if self.touch_pad
            && self.touch.arena.is_some()
            && let Some((w, h)) = self.gpu.as_ref().map(|g| g.renderer.size())
        {
            let l = self.touch.layout(w as f32, h as f32, &self.config.touch);
            mask |= self.touch.pad.tick(&l);
            self.input.set_touch(self.touch.pad.mask(&l));
        }
        self.input.set_touch_macro(mask);
        let mut raw = self.input.raw();
        // the pad's editor covers the screen: nothing reaches it
        if self.touch_edit.is_some() {
            raw = [0; 2];
        }
        let mut now = raw.map(Buttons::from_bits);
        // START: pause / menus, never a fighter input (see `input::START_BIT`)
        let mut start_now = raw.map(|b| b & crate::input::START_BIT != 0);
        self.input.end_tick();
        let menu_taps = std::mem::take(&mut self.menu_taps);
        let pad_pause = self.input.take_pause();
        let scripting = !self.harness.in_match || self.is_match();
        if let Some(script) = self.harness.script.as_mut().filter(|_| scripting) {
            if script.is_empty() {
                self.harness.script = None;
                if self.harness.frames.is_none() && !self.harness.in_match {
                    self.shot_armed = true;
                    if self.harness.shot.is_none() {
                        self.quit = true;
                    }
                }
            } else {
                now[0] = script.remove(0);
            }
        }
        if let Some(script) = self.harness.script2.as_mut().filter(|_| scripting) {
            if script.is_empty() {
                self.harness.script2 = None;
            } else {
                now[1] = script.remove(0);
            }
        }
        if self.in_menu() {
            // menu base keys (arrows / Enter no player claims) and pads with no
            // player slot drive the menu focus as player 1
            let spare = self.input.spare_pads();
            start_now[0] |= spare & crate::input::START_BIT != 0;
            let extra = self.menu_keys.bits() | menu_taps.bits() | spare;
            now[0] = Buttons::from_bits(now[0].bits() | extra);
            // START confirms in menus as A does (the pause menu is the
            // exception: there START resumes); S (a pad's L1) stays itself,
            // the stage strip pages with it
            if self.pause.is_none() {
                for (b, start) in now.iter_mut().zip(start_now) {
                    b.a |= start;
                }
            }
        }
        let start_pressed = [
            start_now[0] && !self.prev_start[0],
            start_now[1] && !self.prev_start[1],
        ];
        self.prev_start = start_now;
        let start_side = start_pressed.iter().position(|&p| p);
        let mut pressed = [
            Buttons::from_bits(now[0].bits() & !self.prev[0].bits()),
            Buttons::from_bits(now[1].bits() & !self.prev[1].bits()),
        ];
        self.prev = now;
        // a pad (or a mapped key) pressed: the mouse lets go of the focus
        if pressed.iter().any(|b| b.bits() != 0) || start_pressed.iter().any(|&p| p) {
            self.mouse_yields();
        }
        // held directions repeat in menus (the stage strip runs its own,
        // faster one)
        let strip = matches!(&self.screen, Screen::Ui(u) if u.kind == UiKind::Stages);
        let repeats = self.in_menu() && !strip;
        for (i, r) in self.menu_repeat.iter_mut().enumerate() {
            if repeats {
                let rep = r.tick(now[i]);
                pressed[i] = Buttons::from_bits(pressed[i].bits() | rep.bits());
            } else {
                r.clear();
            }
        }
        let mut sfx_queue: Vec<Option<(i32, i32)>> = Vec::new();
        let mut next: Option<Transition> = None;
        let mut advanced = true;
        let mut open_pause: Option<usize> = None;
        let mut edit_touch = false;
        // the match a fighter is being picked for is gone
        let mut lost = false;
        let mut run_end: Option<(bool, i32, i32)> = None;
        let mut result: Option<ResultCard> = None;
        self.arrange_match();
        self.finish_ahead();
        match &mut self.screen {
            Screen::Blank => {}
            Screen::Title(t) => {
                if let Some(sys) = self.system.as_ref() {
                    next = t.tick(pressed, sys, &mut |s| sfx_queue.push(s));
                }
            }
            Screen::Options(o) => {
                if let Some(sys) = self.system.as_ref() {
                    next = o.tick(pressed, sys, &mut |snd| sfx_queue.push(snd));
                }
                if next.is_some() {
                    self.save_classic_options();
                }
            }
            Screen::Ui(u) => {
                if u.kind == UiKind::Controls
                    && let Some(sys) = self.system.as_ref()
                {
                    u.set_pads(self.input.pads(), sys);
                }
                u.set_held(self.prev);
                // the online fighter pick: the opponent card follows the matchup
                if let (Some(o), Some(sys)) = (self.parked_online.as_mut(), self.system.as_ref())
                    && u.kind == UiKind::Select(Mode::Online)
                {
                    o.refresh_snapshot();
                    let (name, fighter) = o.opponent();
                    u.set_online_foe(name, fighter, sys);
                    lost = o.lost_match();
                }
                if let Some(sys) = self.system.as_ref() {
                    u.set_devices(self.input.devices(), sys);
                }
                if let (Some(sys), Some(g)) = (self.system.as_mut(), self.gpu.as_mut()) {
                    next = u.tick(pressed, sys, &mut g.renderer, &mut |snd| {
                        sfx_queue.push(snd)
                    });
                }
                // play the leave animation before switching screens
                if matches!(next, Some(Transition::TouchEdit)) {
                    next = None;
                    edit_touch = true;
                }
                if let Some(t) = next.take() {
                    if u.leaving() {
                        next = Some(t);
                    } else {
                        u.leave();
                        self.deferred = Some(t);
                    }
                }
                if self.deferred.is_some() && u.left() {
                    next = self.deferred.take();
                }
                let is_options = matches!(u.kind, UiKind::Options | UiKind::Controls);
                if u.kind == UiKind::Controls && matches!(next, Some(Transition::Options)) {
                    self.reopen_tab = Some(crate::settings::CONTROLS_TAB);
                }
                let run_mode = match (&next, u.mode()) {
                    (Some(Transition::Versus(..)), Some(m)) if m.is_ladder() => Some(m),
                    _ => None,
                };
                if next.is_some() && is_options {
                    self.apply_options();
                }
                if let Some(m) = run_mode
                    && let Some(t) = next.take()
                {
                    next = Some(self.start_run(m, t));
                }
            }
            Screen::Online(o) => {
                // `rugen play --server --shot`: the matchup screen is the picture
                let auto_shot =
                    self.harness.shot.is_some() && self.harness.frames.is_none() && o.is_auto();
                o.hold_for_shot = auto_shot;
                if let (Some(sys), Some(g)) = (self.system.as_mut(), self.gpu.as_mut()) {
                    next = o.tick(pressed, sys, &mut g.renderer, &mut |snd| {
                        sfx_queue.push(snd)
                    });
                }
                if matches!(next, Some(Transition::Fight(_) | Transition::Versus(..))) {
                    self.online_match = o.started.take();
                    self.bot_fight = o.bot_started.take();
                }
                // `--shot` of the matchup screen once its verdict settled
                if auto_shot && o.shot_ready() {
                    self.shot_armed = true;
                }
            }
            Screen::Select(s) => {
                if let Some(sys) = self.system.as_ref() {
                    next = s.tick(pressed, sys, &mut |snd| sfx_queue.push(snd));
                }
                let mode = s.mode();
                if mode.is_ladder()
                    && let Some(t @ Transition::Versus(..)) = next.take()
                {
                    next = Some(self.start_run(mode, t));
                }
            }
            Screen::Versus(v) => next = v.tick(pressed),
            Screen::Story(st, then) => {
                // START skips the storyboard, a fight button the scene
                if start_side.is_some() {
                    st.skip();
                } else if pressed
                    .iter()
                    .any(|b| b.a || b.b || b.c || b.x || b.y || b.z)
                {
                    st.next_scene();
                }
                st.tick(&mut self.audio);
                if st.done() {
                    next = Some(std::mem::replace(then.as_mut(), Transition::Title));
                }
            }
            Screen::Match(_) if self.pause.is_some() => {
                // the pause menu runs instead of the simulation
                let mut resume = None;
                if let (Some(p), Some(sys), Some(g)) =
                    (self.pause.as_mut(), self.system.as_mut(), self.gpu.as_mut())
                {
                    p.set_devices(self.input.devices(), sys);
                    resume = p.tick(pressed, sys, &mut g.renderer, &mut |snd| {
                        sfx_queue.push(snd)
                    });
                    // training settings edited in the menu apply at once
                    if let Some(cfg) = p.training_cfg() {
                        if let Screen::Match(m) = &mut self.screen
                            && let Some(t) = m.training.as_mut()
                        {
                            t.cfg = cfg.clone();
                        }
                        self.training_cfg = cfg;
                    }
                    // so do an arena's camera and aim, and they are kept
                    let (own, new) = (&mut self.config.game, &p.config.game);
                    let new = (new.arena_still, new.arena_soft);
                    if (own.arena_still, own.arena_soft) != new {
                        (own.arena_still, own.arena_soft) = new;
                        let saved = &mut self.saved.game;
                        (saved.arena_still, saved.arena_soft) = new;
                        if let Err(e) = self.saved.save(&self.lib.root) {
                            log::warn!("camera and aim not saved: {e}");
                        }
                    }
                    // START, Esc and a pad's Select / Back resume
                    if resume.is_none() && (pad_pause.is_some() || start_side.is_some()) {
                        resume = Some(Transition::Resume);
                    }
                }
                advanced = false;
                match resume {
                    Some(t @ (Transition::Options | Transition::Controls(_))) => {
                        if let Screen::Match(m) = std::mem::replace(&mut self.screen, Screen::Blank)
                        {
                            self.parked = Some(m);
                        }
                        self.drop_pause();
                        next = Some(t);
                    }
                    Some(Transition::TouchEdit) => edit_touch = true,
                    other => next = other,
                }
            }
            Screen::Match(m) => {
                let game = &self.config.game;
                (m.feel.still, m.feel.soft) = (game.arena_still, game.arena_soft);
                m.feel.wild = game.wild();
                if let Some(def) = m.wants_build() {
                    m.build = Some(crate::buildscreen::kept(&self.lib.root, def));
                }
                // START, Esc or a pad's Select/Back opens the pause menu in
                // local matches (S is the fighters' button: power charge, taunts)
                // START ending a training recording does nothing else
                let used = start_side.is_some_and(|s| m.start_pressed(s));
                // the LESSONS: a pad's Select / Back leaves them (START skips a step)
                if pad_pause.is_some() && m.in_lessons() {
                    m.end_lessons();
                }
                let pause_req = if used { None } else { start_side.or(pad_pause) };
                if let Some(side) = pause_req
                    && !m.is_net()
                    && !m.is_watch()
                    && !m.is_tutorial()
                    && !m.world.round.match_over
                    && m.world.round.round_state() == 2
                {
                    open_pause = Some(side);
                }
                // netplay: Select/Back opens the online menu instead (the
                // match keeps running under it)
                if pause_req.is_some() && m.is_netplay_seat() {
                    m.toggle_flee_menu();
                }
                let mut now = now;
                if m.watched() {
                    m.look_keys(now[0]);
                }
                if m.is_netplay_seat() {
                    // one local fighter: every local control drives it,
                    // whichever seat the server gave us
                    now = crate::input::seat_inputs(now);
                    harness_flee(m);
                    if m.flee_menu.is_some() {
                        m.flee_menu_input(crate::input::seat_inputs(pressed)[0]);
                        // the menu has the controls: the fighter stands still
                        now = [Buttons::default(); 2];
                    }
                }
                if m.is_watch() {
                    // a viewer never plays: START / Esc / Select leave
                    if pause_req.is_some() {
                        m.leave = true;
                    }
                    // buffered, caught up (many frames, silent, not drawn) or followed
                    advanced = false;
                    let n = m.stream_steps();
                    for i in 0..n {
                        let mut silent = None;
                        let audio = if i + 1 == n {
                            &mut self.audio
                        } else {
                            &mut silent
                        };
                        if m.tick([Buttons::default(); 2], audio) {
                            advanced = true;
                            self.match_stats.observe(&m.world);
                        }
                    }
                } else {
                    advanced = m.tick(now, &mut self.audio);
                    if advanced {
                        self.match_stats.observe(&m.world);
                    }
                }
                // a run: the strip over the fight (and Time Attack's clock)
                if let Some(run) = self.run.as_mut() {
                    if advanced && !m.world.round.match_over {
                        run.tick();
                    }
                    m.run_hud = run.hud();
                }
                // F1 toggles a training tool in the match: the next one keeps it
                if let Some(t) = m.training.as_ref() {
                    self.training_cfg = t.cfg.clone();
                }
                if m.leave {
                    if let Some(bot) = self.bot_fight.take() {
                        // a draw goes to the player, the higher seed
                        let won = m.world.round.match_over && m.winner() != Some(1);
                        bot.finish(won, m.world.round.wins.map(Into::into));
                        next = Some(Transition::Online);
                    } else if let Some(om) = self.online_match.take() {
                        // a match played out, or ended early by a flee /
                        // disconnect (`Match::winner` knows both)
                        let winner = m.winner();
                        let side = om.stands();
                        let won = winner == Some(side);
                        crate::online::fight_over(&om, winner, m.world.round.wins.map(Into::into));
                        // REPLAYS can share it (players only)
                        if !om.spectator {
                            let w = m.world.round.wins;
                            let secs = m.world.frame / 60;
                            let names = [0, 1].map(|i| {
                                m.world
                                    .data
                                    .get(i)
                                    .map_or(String::new(), |d| d.name.to_uppercase())
                            });
                            let ev = m.evidence();
                            let setup = m.setup();
                            if winner.is_some() && !om.together() {
                                let foe = 1 - om.my_side;
                                crate::online::note_history(
                                    &self.lib.root,
                                    &om,
                                    won,
                                    [names[om.my_side].clone(), names[foe].clone()],
                                    [w[om.my_side].into(), w[foe].into()],
                                    ev.ending,
                                );
                            }
                            crate::online::note_played(
                                &self.lib.root,
                                crate::online::Played {
                                    server: om.server.clone(),
                                    match_id: om.match_id,
                                    title: format!(
                                        "{} VS {} · {}-{}",
                                        names[0], names[1], w[0], w[1]
                                    ),
                                    line: format!(
                                        "{} · {}:{:02}",
                                        if om.ranked { "RANKED" } else { "CASUAL" },
                                        secs / 60,
                                        secs % 60
                                    ),
                                    p1: setup.p1.clone(),
                                    p2: setup.p2.clone(),
                                    stage: setup.stage.clone(),
                                    teams: setup.teams.clone(),
                                    seed: setup.seed.unwrap_or(rugen_sim::headless::LEGACY_SEED),
                                    rules: om.rules.clone(),
                                    inputs: rugen_proto::stream::inputs_from_bytes(&ev.inputs),
                                    side: om.my_side as u8,
                                    peer: m.peer_machine(),
                                    recorded_at: Some(crate::machine::now_rfc3339()),
                                    mine: Some(crate::machine::summary()),
                                    sim: Some(m.sim_rules),
                                },
                            );
                        }
                        if let Some(p) = crate::online::report_result(
                            &self.lib.root,
                            &self.config,
                            &om,
                            winner,
                            m.evidence(),
                        ) {
                            self.reports.push((p, won));
                        }
                        // back to the online screen after an online match
                        next = Some(if self.quick && crate::online::harness_room().is_none() {
                            Transition::Quit
                        } else {
                            Transition::Online
                        });
                    } else if m.is_tutorial() {
                        next = Some(if self.quick {
                            Transition::Quit
                        } else {
                            Transition::Title
                        });
                    } else {
                        let p = &m.world.players[0];
                        run_end = Some((m.winner() == Some(0), p.life, p.life_max));
                        // Survival: the sheet as the fight left it, and its EXP
                        if let (Some(run), Some(mut sheet)) = (self.run.as_mut(), m.world.perks.rpg)
                        {
                            if m.winner() == Some(0) {
                                let s = &self.match_stats;
                                let exp = crate::show::exp_earned(s.lives(0), s.max_combo[0], true);
                                sheet.earn(exp);
                            }
                            run.rpg = Some(sheet);
                        }
                        result = Some(m.result_card(self.quick, self.run.is_some()));
                    }
                }
            }
        }
        if edit_touch {
            self.open_touch_edit();
        }
        if let Some(side) = open_pause {
            self.open_pause(side);
        }
        let run_rows = match run_end {
            Some((won, life, max)) => self.finish_run_fight(won, life, max),
            None => Vec::new(),
        };
        if let Some((setup, winner, wins, names, arts, quick, arcade)) = result {
            let profile = crate::uiscreen::Profile::load(&self.lib.root);
            let rating = if setup.net.is_some() {
                String::new()
            } else {
                profile.rating_text()
            };
            let side = winner.unwrap_or(0);
            let quote = {
                let def = if side == 0 { &setup.p1 } else { &setup.p2 };
                let quotes = crate::screeninfo::victory_quotes(def);
                match quotes.len() {
                    0 => stock_quotes()[self.match_stats.ticks as usize % 4].to_string(),
                    n => quotes[self.match_stats.ticks as usize % n].clone(),
                }
            };
            let mut stats = self.match_stats.rows(side, wins);
            // a CHALLENGE run: its rows instead of the time and supers
            if !run_rows.is_empty() {
                stats.truncate(3);
                stats.extend(run_rows);
            }
            // a watched CPU match of a cup is not P1's fight
            let watched = self.run.as_ref().is_some_and(|r| r.watched);
            let mine = setup.net.is_none() && setup.ai[0] == 0 && !watched;
            let mut full = Vec::new();
            if self.config.video.full_results && self.run.is_none() {
                full = self.match_stats.full_rows(side, wins);
                stats.clear();
            }
            let mut rank = String::new();
            if self.config.video.ranks && mine {
                let s = &self.match_stats;
                let exp = crate::show::exp_earned(s.lives(0), s.max_combo[0], winner == Some(0));
                let mut p = crate::uiscreen::Profile::load(&self.lib.root);
                rank = p.earn(exp);
                p.save(&self.lib.root);
            }
            next = Some(Transition::Result(Box::new(ResultInfo {
                setup,
                winner,
                wins,
                names,
                arts,
                quick,
                arcade,
                rating,
                quote,
                stats,
                full,
                rank,
            })));
        }
        if next.is_some() {
            self.record_result();
        }
        // finished result reports
        let root = self.lib.root.clone();
        self.reports.retain_mut(|(p, won)| match p.take() {
            Some(ack) => {
                crate::online::apply_result(&root, &ack, *won);
                false
            }
            None => true,
        });
        if matches!(next, Some(Transition::Result(_)) | Some(Transition::Quit)) {
            self.save_replay();
        }
        for s in sfx_queue {
            self.system_sfx(s);
        }
        if next.is_none() {
            self.live_options();
        }
        if lost
            && next.is_none()
            && let Some(o) = self.parked_online.take()
        {
            self.screen = Screen::Online(o);
            self.play_system_music("title");
        }
        if let Some(t) = next {
            self.transition(t);
        }
        // a pause menu (or the debugger, paused) holds the match but still
        // counts toward `--frames` (so a harness run can screenshot it)
        let counted = !self.harness.in_match || self.is_match();
        let held = self.pause.is_some() || (self.debug_ui.is_some() && self.is_match());
        if (advanced || held) && counted {
            self.ticks += 1;
            // harness: RUGEN_HARNESS_SHOTS=t1,t2,... also writes <shot>-<t>.png
            if harness_shots().contains(&self.ticks)
                && let Some(base) = &self.harness.shot
            {
                let stem = base.with_extension("");
                self.extra_shot = Some(PathBuf::from(format!(
                    "{}-{}.png",
                    stem.display(),
                    self.ticks
                )));
            }
            if let Some(n) = self.harness.frames
                && self.ticks >= n
            {
                self.shot_armed = true;
                if self.harness.shot.is_none() {
                    self.quit = true;
                }
            }
        }
    }

    fn render(&mut self) {
        if let Screen::Match(m) = &mut self.screen
            && let Some(g) = self.gpu.as_mut()
        {
            m.refresh_gpu(&mut g.renderer);
        }
        let menu = self.touch_menu();
        let size = self.gpu.as_ref().map(|g| g.renderer.size());
        rugen_ui::make_way(match size {
            Some((w, h)) if crate::touch::enabled() && !self.touch_pad => {
                crate::touch::way(w as f32, h as f32, menu)
            }
            _ => 0.0,
        });
        self.sync_fight();
        let sequences = self.macro_sequences();
        // a real gamepad in player 1's hands clears the glass until it is touched
        let show_pad = matches!(
            self.input.devices()[0],
            Device::Keyboard | Device::Pad(PadKind::Touch)
        );
        if let Screen::Match(m) = &mut self.screen {
            let pad = self.config.touch.pad && show_pad && !m.watched();
            m.on_glass = crate::touch::enabled() && pad;
        }
        let Some(gpu) = self.gpu.as_mut() else { return };
        let r = &mut gpu.renderer;
        // the options' RENDER SCALE shows at once (SAVE / DISCARD settle it)
        if let Screen::Ui(u) = &self.screen
            && u.kind == UiKind::Options
        {
            r.set_render_scale(u.config.video.render_scale_value(r.lowspec_hint()));
        }
        // the versus screen: the next fight's sprites go up meanwhile
        if let Some((_, _, m)) = self.warm_fight.as_mut()
            && (matches!(&self.screen, Screen::Versus(_))
                || matches!(&self.screen, Screen::Ui(u) if matches!(u.kind, UiKind::Versus | UiKind::Meeting)))
        {
            m.prefetch(r, crate::play::versus_upload_budget());
        }
        let build_start = Instant::now();
        r.begin();
        let (cam, clear) = match (&mut self.screen, self.system.as_mut()) {
            (Screen::Match(_), Some(sys)) if self.pause.is_some() => match self.pause.as_mut() {
                Some(p) => p.render(r, sys),
                None => unreachable!(),
            },
            (Screen::Title(t), Some(sys)) => t.render(r, sys),
            (Screen::Select(s), Some(sys)) => s.render(r, sys),
            (Screen::Options(o), Some(sys)) => o.render(r, sys),
            (Screen::Ui(u), Some(sys)) => u.render(r, sys),
            (Screen::Online(o), Some(sys)) => o.render(r, sys),
            (Screen::Versus(v), Some(sys)) => v.render(r, sys),
            (Screen::Story(st, _), _) => st.render(r),
            // the debugger: the fight in the panel's view, the panel around it
            (Screen::Match(m), Some(sys)) if self.debug_ui.is_some() => {
                let mark = r.vertex_mark();
                let (cam, _) = m.render(r);
                let du = self.debug_ui.as_mut().expect("checked");
                let rect = du.view_rect().map_or([14.0, 46.0, 734.0, 656.0], |v| {
                    [v.x, v.y, v.x + v.w, v.y + v.h]
                });
                r.remap_since(mark, &cam, rect);
                self.debug_view = Some((cam, rect));
                du.render(r, sys)
            }
            (Screen::Match(m), _) => {
                // (as of the last picture)
                m.aura = self.touch.aura.filter(|_| self.touch.arena.is_some());
                m.render(r)
            }
            _ => (
                rugen_render::Camera {
                    screen: [320.0, 240.0],
                    center: [0.0, 120.0],
                    zoom: 1.0,
                },
                [0.0, 0.0, 0.0, 1.0],
            ),
        };
        // only when it changed: on Wayland a new title redraws the client-side
        // decoration in software (sampled as the top waste of a debug match)
        if let Screen::Match(m) = &self.screen
            && let Some(t) = m.debug_title()
            && self.last_title.as_deref() != Some(t.as_str())
        {
            gpu.window.set_title(&t);
            self.last_title = Some(t);
        }
        if self.fade > 0.0 {
            r.rect(
                [-100_000.0, -100_000.0],
                [100_000.0, 100_000.0],
                [0.0, 0.0, 0.0, self.fade.min(1.0)],
            );
        }
        if let Some(e) = &self.touch_edit {
            e.draw(r, &cam, &mut self.touch);
        } else if crate::touch::enabled() {
            let cfg = &self.config.touch;
            if !self.touch_pad {
                self.touch.draw_corner(r, &cam, menu);
            } else if matches!(&self.screen, Screen::Match(m) if m.board_up()) {
                // (nothing over the score board)
            } else if matches!(&self.screen, Screen::Match(m) if m.watched()) {
                self.touch.draw_watched(r, &cam, cfg);
            } else if cfg.pad && show_pad {
                self.touch.under = match &self.screen {
                    Screen::Match(m) if self.touch.arena.is_some() => m.bodies(),
                    _ => Vec::new(),
                };
                crate::touch::to_glass(r, &cam, &mut self.touch.under);
                let mut body: Vec<_> = match &self.screen {
                    Screen::Match(m) if self.touch.arena.is_some() => {
                        m.body().into_iter().collect()
                    }
                    _ => Vec::new(),
                };
                crate::touch::to_glass(r, &cam, &mut body);
                self.touch.body = body.pop();
                self.touch.draw_pad(r, &cam, cfg, sequences);
            }
        }
        let profiling = crate::framestats::enabled();
        if profiling {
            crate::framestats::add(crate::framestats::Phase::Build, build_start.elapsed());
        }
        if let Some(path) = self.extra_shot.take() {
            let (w, h) = r.size();
            let rgba = r.end_to_image(&cam, clear, w, h);
            match crate::play::write_png(&path, w, h, &rgba) {
                Ok(()) => log::info!("wrote {}", path.display()),
                Err(e) => log::error!("shot {}: {e}", path.display()),
            }
            return;
        }
        if self.shot_armed
            && let Some(path) = self.harness.shot.take()
        {
            let (w, h) = r.size();
            let rgba = r.end_to_image(&cam, clear, w, h);
            match crate::play::write_png(&path, w, h, &rgba) {
                Ok(()) => log::info!("wrote {}", path.display()),
                Err(e) => log::error!("--shot {}: {e}", path.display()),
            }
            self.quit = true;
            return;
        }
        let submit_start = Instant::now();
        let ended = r.end(&cam, clear);
        if profiling {
            // the swapchain wait (acquire + present) is its own phase, so a
            // vsync block on GL is not read as encode / submit cost
            let present = r.timing().present;
            crate::framestats::add(
                crate::framestats::Phase::Submit,
                submit_start.elapsed().saturating_sub(present),
            );
            crate::framestats::add(crate::framestats::Phase::Present, present);
            let name = match &self.screen {
                Screen::Blank => "blank".to_string(),
                Screen::Title(_) => "title(legacy)".into(),
                Screen::Options(_) => "options(legacy)".into(),
                Screen::Ui(u) => format!("{:?}", u.kind).to_lowercase(),
                Screen::Online(_) => "online".into(),
                Screen::Select(_) => "select(legacy)".into(),
                Screen::Versus(_) => "versus(legacy)".into(),
                Screen::Match(_) => "match".into(),
                Screen::Story(..) => "storyboard".into(),
            };
            self.frame_stats.frame(&name, r);
        }
        crate::timing::presented(matches!(self.screen, Screen::Match(_)) && self.pause.is_none());
        match ended {
            Ok(()) => {
                let t = r.timing();
                if let Some(at) = t.presented {
                    self.latency.presented(at, t.acquire, t.acquired);
                }
            }
            Err(rugen_render::SurfaceError::Lost | rugen_render::SurfaceError::Outdated) => {
                let s = gpu.window.inner_size();
                let (w, h) = self.harness.window.unwrap_or((s.width, s.height));
                gpu.renderer.resize(w, h);
                crate::machine::set_display(w, h);
            }
            Err(e) => log::warn!("render: {e}"),
        }
    }

    fn key(&mut self, key: &Key, pressed: bool) {
        // a key press takes the focus back from the mouse (modifiers alone do not)
        if pressed
            && !matches!(
                key,
                Key::Named(NamedKey::Shift | NamedKey::Control | NamedKey::Alt | NamedKey::Super)
            )
        {
            self.mouse_yields();
        }
        // a release always reaches the held-key state, whatever screen (text
        // capture, key listening, a page that owns the key) takes the press:
        // a lost release would leave the key held and eat its next press
        if !pressed {
            let lower = lowercase(key);
            self.input.key(&lower, false);
            if let Some(bit) = menu_bit(&lower) {
                self.menu_keys = set_menu_bit(self.menu_keys, bit, false);
            }
        }
        // controls page: held keys light the test pad, page keys act
        let mut page = None;
        if let Screen::Ui(u) = &mut self.screen
            && u.kind == UiKind::Controls
            && !u.capturing()
            && let Some(sys) = self.system.as_ref()
        {
            let owns = u.controls_owns(key);
            let t = u.controls_key(key, pressed, sys);
            page = Some((owns, t));
        }
        if let Some((owns, t)) = page {
            if let Some(t) = t {
                self.apply_options();
                self.transition(t);
                return;
            }
            if owns {
                return;
            }
        }
        if let Screen::Options(o) = &mut self.screen
            && o.capturing()
        {
            if pressed {
                o.raw_key(key);
            }
            return;
        }
        if let Screen::Ui(u) = &mut self.screen
            && u.capturing()
        {
            // keys the capture hands back (arrows leave the roster search) go on
            let consumed = match self.system.as_ref() {
                Some(sys) if pressed => u.raw_key(key, sys),
                _ => true,
            };
            if consumed {
                return;
            }
        }
        // Ctrl+S: save on the options / controls pages (F2 too)
        if pressed
            && self.ctrl
            && lowercase(key) == Key::Character("s".into())
            && let Screen::Ui(u) = &mut self.screen
            && matches!(u.kind, UiKind::Options | UiKind::Controls)
            && let Some(sys) = self.system.as_ref()
        {
            u.hotkey(&Key::Named(NamedKey::F2), sys);
            self.settings_request();
            return;
        }
        // Ctrl+V: paste a room code
        if pressed
            && self.ctrl
            && lowercase(key) == Key::Character("v".into())
            && let Screen::Online(o) = &mut self.screen
            && o.paste()
        {
            return;
        }
        if let Screen::Online(o) = &mut self.screen
            && o.capturing()
            && (!pressed || o.raw_key(key))
        {
            return;
        }
        let lower = lowercase(key);
        // Esc backs out of every screen whatever the bindings say
        if key == &Key::Named(NamedKey::Escape) {
            if pressed {
                self.escape();
            }
            if !self.input.bound(&lower) {
                return;
            }
        }
        // arrows / Enter work in every menu; a player mapping that uses them keeps them
        if let Some(bit) = menu_bit(&lower)
            && !self.input.bound(&lower)
        {
            self.menu_keys = set_menu_bit(self.menu_keys, bit, pressed);
            if pressed {
                self.menu_taps = set_menu_bit(self.menu_taps, bit, true);
            }
        }
        if self.input.key(&lower, pressed) {
            return;
        }
        if let Screen::Match(m) = &mut self.screen
            && self.pause.is_none()
            && m.key(key, pressed)
        {
            return;
        }
        if pressed
            && let Screen::Ui(u) = &mut self.screen
            && let Some(sys) = self.system.as_ref()
            && u.hotkey(key, sys)
        {
            return;
        }
        // ONLINE: letter keys no player binding uses (P PROFILE, W WATCH...)
        if pressed
            && let Screen::Online(o) = &mut self.screen
            && o.hotkey(&lower)
        {
            return;
        }
        // Training: F12 opens / closes the fighter debugger on the match
        if pressed
            && key == &Key::Named(NamedKey::F12)
            && self.pause.is_none()
            && matches!(&self.screen, Screen::Match(m) if m.training.is_some() && !m.is_net())
        {
            self.toggle_debugger();
            return;
        }
        if pressed && key == &Key::Named(NamedKey::F11) {
            self.fullscreen = !self.fullscreen;
            if let Some(g) = &self.gpu {
                g.window.set_fullscreen(
                    self.fullscreen
                        .then_some(winit::window::Fullscreen::Borderless(None)),
                );
            }
            // keep an open options screen from switching it back on its next change
            self.config.video.fullscreen = self.fullscreen;
            match &mut self.screen {
                Screen::Options(o) => o.config.video.fullscreen = self.fullscreen,
                Screen::Ui(u) if matches!(u.kind, UiKind::Options | UiKind::Controls) => {
                    u.config.video.fullscreen = self.fullscreen;
                }
                _ => {}
            }
        }
    }

    /// Esc: back / cancel on every screen, the pause menu in a fight.
    fn escape(&mut self) {
        if let Some(e) = self.touch_edit.as_mut() {
            let done = e.back();
            self.close_touch_edit(done);
            return;
        }
        match self.screen {
            Screen::Title(_) | Screen::Blank => self.quit = true,
            // the first Esc on the title only moves to EXIT
            Screen::Ui(ref mut u) if u.kind == UiKind::Title => {
                if !u.focus_exit(self.system.as_ref()) {
                    self.quit = true;
                }
            }
            Screen::Ui(ref mut u) => {
                let kind = u.kind;
                let t = match self.system.as_ref() {
                    Some(sys) => u.escape(sys),
                    None => Some(Transition::Title),
                };
                if let Some(t) = t {
                    if kind == UiKind::Controls {
                        self.reopen_tab = Some(crate::settings::CONTROLS_TAB);
                    }
                    self.apply_options();
                    self.transition(t);
                }
            }
            Screen::Online(ref mut o) => {
                if o.back() {
                    self.transition(Transition::Title);
                }
            }
            Screen::Select(_) => {
                let snd = self.system.as_ref().and_then(|s| s.select.cancel_snd);
                self.system_sfx(snd);
                self.transition(Transition::Title);
            }
            Screen::Options(_) => {
                self.save_classic_options();
                self.transition(Transition::Title);
            }
            // a viewer goes back to the room, or the list, it came from
            Screen::Match(ref mut m) if m.is_watch() => m.leave = true,
            Screen::Match(ref m) if self.pause.is_some() => {
                let _ = m;
                self.drop_pause();
            }
            // the LESSONS: Esc leaves them, free training goes on
            Screen::Match(ref mut m) if m.in_lessons() => m.end_lessons(),
            // netplay: the online menu (RESUME / FLEE); once the match is
            // over, Esc leaves the normal way (the result is reported)
            Screen::Match(ref mut m) if m.is_netplay_seat() => {
                if m.world.round.match_over || m.early_end().is_some() {
                    m.leave = true;
                } else {
                    m.toggle_flee_menu();
                }
            }
            Screen::Match(ref m)
                if !m.is_net()
                    && !m.is_tutorial()
                    && !m.world.round.match_over
                    && UiScreen::available(&self.motif_dir, UiKind::Pause) =>
            {
                self.open_pause(0);
            }
            Screen::Story(ref mut st, _) => st.skip(),
            Screen::Versus(_) | Screen::Match(_) => {
                if self.quick {
                    self.quit = true;
                } else {
                    self.transition(Transition::Title);
                }
            }
        }
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        self.save_replay();
        // the renderer goes with the shell; released all the same so a
        // dropped match never counts as a leak
        if let Some(g) = self.gpu.as_mut() {
            if let Screen::Match(m) = &mut self.screen {
                m.release_gpu(&mut g.renderer);
            }
            if let Some(m) = self.parked.as_mut() {
                m.release_gpu(&mut g.renderer);
            }
        }
    }
}

impl ApplicationHandler for Shell {
    /// The native window is going away (Android, in the background): its
    /// surface must be gone when this returns. Everything else stays loaded.
    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(g) = self.gpu.as_mut() {
            g.renderer.drop_surface();
        }
        if let Some(a) = self.audio.as_mut() {
            a.suspend();
        }
        crate::jukebox::keep();
        self.input.release_all();
        self.touch.release();
        if let Some(e) = self.touch_edit.as_mut() {
            e.release();
        }
        self.pause_on_focus_loss();
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(g) = self.gpu.as_mut() {
            if !g.renderer.has_surface() {
                if let Err(msg) = g.reattach() {
                    log::error!("{msg}");
                    self.quit = true;
                    event_loop.exit();
                    return;
                }
                if let Some(a) = self.audio.as_mut() {
                    a.resume();
                }
                // files may have been put into the folders meanwhile
                #[cfg(target_os = "android")]
                {
                    crate::prepare::add_new(&self.lib);
                    if self.config.update.check {
                        crate::android::check_update(false);
                    }
                }
                self.dirty = true;
            }
            return;
        }
        let size = (
            self.config.video.width.max(320),
            self.config.video.height.max(240),
        );
        let presentation = if self.config.video.low_latency {
            rugen_render::Presentation::LowLatency
        } else {
            rugen_render::Presentation::Vsync
        };
        let mut gpu =
            match Gpu::create(event_loop, size, self.config.video.fullscreen, presentation) {
                Ok(g) => g,
                Err(msg) => {
                    log::error!("{msg}");
                    eprintln!("{msg}");
                    self.quit = true;
                    event_loop.exit();
                    return;
                }
            };
        if let Some((w, h)) = self.harness.window {
            gpu.renderer.resize(w, h);
            crate::machine::set_display(w, h);
        }
        let scale = self
            .config
            .video
            .render_scale_value(gpu.renderer.lowspec_hint());
        gpu.renderer.set_render_scale(scale);
        log::info!(
            "render: render scale {scale} ({}, low-spec GPU: {})",
            self.config.video.render_scale.trim(),
            if gpu.renderer.lowspec_hint() {
                "yes"
            } else {
                "no"
            }
        );
        self.latency.set_mode(
            format!("{:?}", gpu.renderer.present_mode()),
            gpu.renderer.frame_latency(),
        );
        self.vsync_paced = self.config.video.low_latency
            && gpu.renderer.acquire_blocks()
            && std::env::var_os("RUGEN_NO_VSYNC_PACING").is_none();
        if let Screen::Match(m) = &mut self.screen {
            m.init_gpu(&mut gpu.renderer);
        }
        self.gpu = Some(gpu);
        if let Some(t) = self.start.take() {
            self.transition(t);
        }
        self.last = Instant::now();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if !matches!(event, WindowEvent::RedrawRequested) {
            self.dirty = true;
        }
        match event {
            WindowEvent::CloseRequested => {
                // unsaved options / controls: ask SAVE / DISCARD / CANCEL
                // first, as leaving the screen does (the classic options
                // screen saves on the way out, as leaving it does)
                self.track_unsaved();
                let ask = match (&mut self.screen, self.system.as_ref()) {
                    (Screen::Ui(u), Some(sys)) => u.ask_before_quit(sys),
                    _ => false,
                };
                if !ask {
                    self.save_classic_options();
                    event_loop.exit();
                }
            }
            WindowEvent::Resized(s) => {
                let (w, h) = self.harness.window.unwrap_or((s.width, s.height));
                if let Some(g) = &mut self.gpu {
                    g.renderer.resize(w, h);
                    crate::machine::set_display(w, h);
                }
            }
            WindowEvent::RedrawRequested => {
                #[cfg(target_os = "android")]
                self.host_events();
                if self.vsync_paced {
                    // wait for the vblank first, then simulate: the frame
                    // drawn next carries the newest input to the screen
                    let ok = self
                        .gpu
                        .as_mut()
                        .is_some_and(|g| g.renderer.acquire().is_ok());
                    if ok {
                        self.run_ticks();
                    }
                    self.last_redraw = Instant::now();
                }
                self.render();
                if self.quit {
                    event_loop.exit();
                }
            }
            // keys released while another window has the focus never send their
            // release here: forget them all instead of leaving them held
            WindowEvent::ModifiersChanged(m) => {
                self.ctrl = m.state().control_key() || m.state().super_key();
            }
            WindowEvent::Focused(false) => {
                self.ctrl = false;
                self.input.release_all();
                self.menu_keys = Buttons::default();
                self.menu_taps = Buttons::default();
                self.touch.release();
                self.pause_on_focus_loss();
            }
            WindowEvent::KeyboardInput { event, .. } if !event.repeat => {
                if event.state == ElementState::Pressed {
                    self.latency.key();
                }
                let key = event.logical_key.clone();
                self.key(&key, event.state == ElementState::Pressed);
                if self.quit && self.harness.shot.is_none() {
                    event_loop.exit();
                }
            }
            // a scripted run is driven by the script alone; a stray cursor would steal
            // focus. `[input] mouse = false` (the default) keeps the mouse out entirely.
            WindowEvent::CursorMoved { .. }
            | WindowEvent::MouseInput { .. }
            | WindowEvent::MouseWheel { .. }
                if self.harness.script.is_some() || !self.config.input.mouse => {}
            WindowEvent::Touch(t) if crate::touch::enabled() => {
                use crate::touch::{Finger, Phase};
                self.finger(Finger {
                    id: t.id,
                    phase: match t.phase {
                        winit::event::TouchPhase::Started => Phase::Down,
                        winit::event::TouchPhase::Moved => Phase::Move,
                        winit::event::TouchPhase::Ended => Phase::Up,
                        winit::event::TouchPhase::Cancelled => Phase::Cancel,
                    },
                    x: t.location.x as f32,
                    y: t.location.y as f32,
                });
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse_moved(position.x as f32, position.y as f32);
            }
            WindowEvent::CursorLeft { .. } => {
                self.mouse.left();
                self.mouse_to_screen(MouseEvent::Left);
            }
            WindowEvent::MouseInput {
                state,
                button: winit::event::MouseButton::Left,
                ..
            } => self.mouse_button(state == ElementState::Pressed),
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    winit::event::MouseScrollDelta::LineDelta(_, y) => y,
                    winit::event::MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.0,
                };
                self.mouse_wheel(lines);
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(target_os = "android")]
        self.host_events();
        let now = Instant::now();
        if self.gpu.as_ref().is_some_and(|g| !g.renderer.has_surface()) {
            // in the background: only an online match goes on (the other
            // player is waiting), the rest sleeps until the window is back
            if self.quit {
                event_loop.exit();
            } else if matches!(&self.screen, Screen::Match(m) if m.is_net()) {
                self.run_ticks();
                event_loop.set_control_flow(ControlFlow::WaitUntil(now + Duration::from_millis(8)));
            } else {
                event_loop.set_control_flow(ControlFlow::Wait);
            }
            return;
        }
        if self.vsync_paced && self.gpu.is_some() {
            // ticks run in the redraw; keep them going when the compositor
            // stops sending frames (minimised window: an online match must
            // not stall)
            if now.duration_since(self.last_redraw) > Duration::from_millis(50) {
                self.run_ticks();
            }
            if self.quit && self.harness.shot.is_none() {
                event_loop.exit();
            }
            self.update_cursor();
            if let Some(g) = &self.gpu {
                g.window.request_redraw();
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(now + Duration::from_millis(20)));
            return;
        }
        self.run_ticks();
        let len = self.tick_len();
        if self.quit && self.harness.shot.is_none() {
            event_loop.exit();
        }
        self.update_cursor();
        let low_latency = self.config.video.low_latency;
        // low latency: draw right after a tick (newest state, nothing
        // queued behind it) instead of spinning frames between ticks
        if let Some(g) = &self.gpu
            && (self.dirty || !low_latency)
        {
            self.dirty = false;
            g.window.request_redraw();
        }
        if low_latency {
            // sleep until shortly before the next tick, then poll to hit it
            let left = len.saturating_sub(self.tick_acc);
            if left > Duration::from_millis(2) {
                event_loop.set_control_flow(ControlFlow::WaitUntil(
                    now + left - Duration::from_millis(1),
                ));
            } else {
                // the last two milliseconds: short naps between polls rather
                // than a hot loop, which a dual-core cannot spare a core for.
                // Windows' Sleep is a millisecond at best, so it yields there.
                if left > Duration::from_micros(300) {
                    if cfg!(windows) {
                        std::thread::yield_now();
                    } else {
                        std::thread::sleep(Duration::from_micros(100));
                    }
                } else {
                    std::thread::yield_now();
                }
                event_loop.set_control_flow(ControlFlow::Poll);
            }
        }
    }
}

/// Harness: `RUGEN_HARNESS_FLEE_MENU=n` opens the online menu at match
/// frame `n` (`nc`: straight on its flee question); `RUGEN_HARNESS_FLEE=n`
/// flees at frame `n`.
fn harness_flee(m: &mut Match) {
    let frame = m.world.frame;
    let var = |name: &str| std::env::var(name).ok();
    if let Some(v) = var("RUGEN_HARNESS_FLEE_MENU") {
        let confirm = v.ends_with('c');
        if v.trim_end_matches('c').parse::<u32>().ok() == Some(frame) && m.flee_menu.is_none() {
            m.toggle_flee_menu();
            if confirm && let Some(menu) = m.flee_menu.as_mut() {
                menu.confirm = true;
                menu.sel = 1;
            }
        }
    }
    if var("RUGEN_HARNESS_FLEE").and_then(|v| v.parse::<u32>().ok()) == Some(frame) {
        m.flee();
    }
}

/// Menu base key → bit (0..3 = up, down, left, right; 4 = confirm).
fn menu_bit(key: &Key) -> Option<u8> {
    match key {
        Key::Named(NamedKey::ArrowUp) => Some(0),
        Key::Named(NamedKey::ArrowDown) => Some(1),
        Key::Named(NamedKey::ArrowLeft) => Some(2),
        Key::Named(NamedKey::ArrowRight) => Some(3),
        Key::Named(NamedKey::Enter) => Some(4),
        _ => None,
    }
}

/// Set one menu base key bit (see [`menu_bit`]).
fn set_menu_bit(mut b: Buttons, bit: u8, on: bool) -> Buttons {
    match bit {
        0 => b.u = on,
        1 => b.d = on,
        2 => b.l = on,
        3 => b.r = on,
        _ => b.a = on,
    }
    b
}

/// Character keys compare lower-case (Shift or Caps Lock must not unbind them).
fn lowercase(key: &Key) -> Key {
    match key {
        Key::Character(c) => Key::Character(c.to_lowercase().into()),
        k => k.clone(),
    }
}

/// Cache manifest id for a prepared character .def (empty when unknown).
fn manifest_id(def: &std::path::Path) -> String {
    rugen_content::manifest_for(def)
        .map(|(_, m)| m.id)
        .unwrap_or_default()
}
