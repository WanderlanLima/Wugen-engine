//! `rugen.toml`: video, input and net settings. Written with defaults on first run.

use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub video: Video,
    pub camera: CameraCfg,
    pub audio: AudioCfg,
    pub input: Input,
    pub net: Net,
    pub game: GameCfg,
    pub content: ContentCfg,
    pub update: UpdateCfg,
    pub interface: InterfaceCfg,
    pub touch: TouchCfg,
    pub tournament: TournamentCfg,
}

/// `[interface]`: the menus' language (OPTIONS › INTERFACE).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InterfaceCfg {
    /// `auto` (the OS language), else a code from `motif/lang/` (`en`,
    /// `pt-BR`, `ja`, ...). English for anything unknown.
    pub lang: String,
}

impl Default for InterfaceCfg {
    fn default() -> Self {
        Self {
            lang: crate::lang::AUTO.into(),
        }
    }
}

/// `[touch]`: the on-screen controls of touch devices (see `touch.rs`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TouchCfg {
    /// Draw the pad in fights (off: gamepads only; the menus stay tappable).
    pub pad: bool,
    /// Size of the pad, 0.6..1.5.
    pub scale: f32,
    /// How solid the controls are drawn, 0.1..1.
    pub opacity: f32,
    /// An arena's buttons flash and glow (`touch::hud3d`).
    pub effects: bool,
    /// Controls the player moved, resized or hid, by name (`stick`, `a`,
    /// ... `start`, `tag`); the others keep their default place.
    pub places: std::collections::BTreeMap<String, TouchPlace>,
    /// The player's own buttons: several buttons at once, or a sequence.
    pub macros: Vec<TouchMacro>,
}

/// Where a control sits: its centre as shares of the window, its size next
/// to the default one (0.5..2).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TouchPlace {
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub hidden: bool,
    /// How solid this one is drawn; none: like the others.
    pub opacity: Option<f32>,
}

impl Default for TouchPlace {
    fn default() -> Self {
        Self {
            x: 0.5,
            y: 0.5,
            size: 1.0,
            hidden: false,
            opacity: None,
        }
    }
}

/// One `[[touch.macros]]`: `steps` are pressed one after the other, each a
/// list of buttons held together (`"forward+s"`, `"b+z"`; `forward` and
/// `back` follow the way the fighter faces).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TouchMacro {
    pub steps: Vec<String>,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    /// As in [`TouchPlace`].
    pub opacity: Option<f32>,
}

impl Default for TouchMacro {
    fn default() -> Self {
        Self {
            steps: Vec::new(),
            x: 0.5,
            y: 0.5,
            size: 1.0,
            opacity: None,
        }
    }
}

impl TouchCfg {
    /// How solid the control `name` (as in `places`) is drawn.
    pub fn opacity_of(&self, name: &str) -> f32 {
        let own = self.places.get(&name.to_lowercase());
        own.and_then(|p| p.opacity).unwrap_or(self.opacity)
    }

    /// Every control alike, those with an opacity of their own too.
    pub fn set_opacity(&mut self, to: f32) {
        self.opacity = to;
        for own in (self.places.values_mut().map(|p| &mut p.opacity))
            .chain(self.macros.iter_mut().map(|m| &mut m.opacity))
        {
            *own = None;
        }
    }
}

impl Default for TouchCfg {
    fn default() -> Self {
        Self {
            pad: true,
            scale: 1.0,
            opacity: 0.5,
            effects: true,
            places: Default::default(),
            macros: Vec::new(),
        }
    }
}

/// `[tournament]`: the cup of TOURNAMENT (see `tournament.rs`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TournamentCfg {
    /// Fighters in the cup: 4, 8, 16 or 32 (other values round down).
    pub size: usize,
    /// Rounds a fight takes to win, 1..5 (one fight a match).
    pub wins: u32,
    /// A third-place match after the semi-finals.
    pub third_place: bool,
    /// The CPU matches of a round: watched as fights (the cup screen offers
    /// WATCH / SKIP) instead of settled by the dice at once.
    pub watch_others: bool,
    /// `single`, `tag` or `turns`: the entrants are teams of `team_size`.
    pub team: String,
    /// Fighters a team, 2..4.
    pub team_size: usize,
    /// The cup (an id of `cups.rs`).
    pub cup: String,
    /// Rounds the final takes, 1..5; 0: like the other fights.
    pub final_wins: u32,
    /// The clock of a round: one of [`CUP_TIMES`].
    pub round_time: i32,
    /// The computer's level, 1..8; 0: the options'.
    pub ai: i32,
    /// The stage of every fight (an id); empty: the cup's, in turn.
    pub stage: String,
    /// Fighters marked as bosses may be drawn; `None`: as the cup says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bosses: Option<bool>,
    /// Fighters the player put in (ids); the dice draw the rest.
    pub entrants: Vec<String>,
    /// The strongest fighters far apart in the bracket (else a free draw).
    pub seeded: bool,
}

/// The clocks a cup offers: -1 the options', 0 none.
pub const CUP_TIMES: [i32; 5] = [-1, 30, 60, 99, 0];

/// The team modes a tournament offers.
pub const CUP_TEAMS: [&str; 3] = ["single", "tag", "turns"];

impl Default for TournamentCfg {
    fn default() -> Self {
        Self {
            size: 8,
            wins: 2,
            third_place: true,
            watch_others: true,
            team: "single".into(),
            team_size: 2,
            cup: "starcup".into(),
            final_wins: 0,
            round_time: -1,
            ai: 0,
            stage: String::new(),
            bosses: None,
            entrants: Vec::new(),
            seeded: false,
        }
    }
}

impl TournamentCfg {
    /// The values the cup can use: a size of 4..=32 (a power of two below
    /// it) and 1..=5 wins.
    pub fn clamped(&self) -> Self {
        let size = self.size.clamp(4, 32);
        let mut n = 4;
        while n * 2 <= size {
            n *= 2;
        }
        Self {
            size: n,
            wins: self.wins.clamp(1, 5),
            third_place: self.third_place,
            watch_others: self.watch_others,
            team: CUP_TEAMS
                .iter()
                .find(|t| t.eq_ignore_ascii_case(self.team.trim()))
                .unwrap_or(&"single")
                .to_string(),
            team_size: self.team_size.clamp(2, rugen_sim::team::MAX_MEMBERS),
            cup: self.cup.trim().to_lowercase(),
            final_wins: self.final_wins.min(5),
            round_time: if CUP_TIMES.contains(&self.round_time) {
                self.round_time
            } else {
                -1
            },
            ai: self.ai.clamp(0, 8),
            stage: self.stage.trim().to_string(),
            bosses: self.bosses,
            entrants: self.entrants.clone(),
            seeded: self.seeded,
        }
    }

    /// The entrants' team: mode and fighters (Single, 1 for single fighters).
    pub fn team_of(&self) -> (rugen_sim::team::TeamMode, usize) {
        let c = self.clamped();
        match rugen_sim::team::TeamMode::parse(&c.team) {
            Some(m) if m != rugen_sim::team::TeamMode::Single => (m, c.team_size),
            _ => (rugen_sim::team::TeamMode::Single, 1),
        }
    }
}

/// `[update]`: the in-game updater (OPTIONS › UPDATE, `rugen update`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateCfg {
    /// Ask GitHub for the latest release when the game starts, at most
    /// every six hours. `--no-update-check` skips it for one run.
    pub check: bool,
}

impl Default for UpdateCfg {
    fn default() -> Self {
        Self { check: true }
    }
}

/// `[content]`: how `chars/` and `stages/` are imported.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ContentCfg {
    /// After an archive (.zip / .rar) is converted to `.rgc` / `.rgs` and the
    /// new file reads back with the same fingerprint, move the archive to
    /// `chars/originals/` (`stages/originals/`). `false` deletes it instead.
    /// Folders are never moved or deleted.
    pub keep_originals: bool,
    /// Ask which temporary fighters stay (see `temp.rs`); `false`: they
    /// are deleted without asking.
    pub ask_keep: bool,
}

impl Default for ContentCfg {
    fn default() -> Self {
        Self {
            keep_originals: true,
            ask_keep: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameCfg {
    /// Computer opponent level 1..=8.
    pub ai_level: i32,
    /// Extra air jumps for every character (stages may override in `[Arena]`).
    pub air_jumps: i32,
    /// Double-tap forward/back in the air to dash.
    pub air_dash: bool,
    /// Hold down while falling to drop faster.
    pub fast_fall: bool,
    /// Free Arena and Arena Brawl: BEYOND's camera, which only the player
    /// turns, and attacks that turn to the enemy only a little
    /// (`rugen_sim::free::Feel`).
    pub arena_still: bool,
    pub arena_soft: bool,
    /// Arena Brawl's switches (`rugen_sim::free::Wild`), on SPECIAL's page.
    pub brawl_fly: bool,
    pub brawl_clash: bool,
    pub brawl_launch: bool,
    pub brawl_fast: bool,
    pub brawl_elements: bool,
    pub brawl_props: bool,
    /// Ikemen's dizzy (stun) in offline fights (`rugen_sim::stun`).
    pub dizzy: bool,
    /// Ikemen's guard break in offline fights.
    pub guard_break: bool,
    /// Just Defend: a block right as back is pressed, no chip damage.
    pub just_defend: bool,
    /// DOWN + TAG calls a Tag partner in for one move (offline fights).
    pub assist: bool,
    /// Single and Turns: a support fighter each side, picked after the
    /// fighter and called with DOWN + TAG (offline fights).
    pub support: bool,
    /// Tag: "Stardust Style" fighters switch in with their super dash.
    pub tag_dash: bool,
    /// The BEYOND JUMP mechanics in offline fights (`rugen_sim::arts`):
    /// combo breaker, Mega Burst and their dash gauge.
    pub burst: bool,
    /// Attacks that meet cancel each other.
    pub clash: bool,
    /// Slams against the end of the stage.
    pub wall_hit: bool,
    /// 12 % of hits do half as much more damage.
    pub critical: bool,
    /// Run out of an attack that connects (forward, forward).
    pub dash_cancel: bool,
    /// A held attack and two taps to a side: a dash.
    pub rush_dash: bool,
    pub rush_impact: bool,
    pub flow_grid: bool,
    pub vow: bool,
    pub excel_drive: bool,
    /// End an attack on the spot (forward + START).
    pub roman_cancel: bool,
    /// Hold back + START: quicker and stronger while the life burns.
    pub heat_drive: bool,
    /// Blood Rage, Critical Art, full power after a comeback.
    pub fury: bool,
    /// Slow motion when both nearly fall and attack at once.
    pub dramatic_zoom: bool,
    /// START in the deciding round's intro.
    pub duel: bool,
    /// Hold B + Z to parry.
    pub parry: bool,
    /// B + Z as a throw starts.
    pub throw_escape: bool,
    /// Hurt legs and arms (`rugen_sim::perks`).
    pub limbs: bool,
    /// A combo of a third of the life holds the victim's power.
    pub power_break: bool,
    /// START in a special: the shadow does it. Y + B: it strikes back.
    pub shadow: bool,
    /// Two items a round (back / forward + TAG).
    pub items: bool,
    /// Down + START: a Meta World.
    pub meta: bool,
    /// The arena's seasons.
    pub seasons: bool,
    /// Turns: the winner of a round picks a bonus.
    pub turns_bonus: bool,
    /// 10 hits of normals in one combo: a power bar (`rugen_sim::links`).
    pub chain_limit: bool,
    /// Light, medium, heavy in one combo: some dash gauge.
    pub chain_beat: bool,
    /// Heavy, medium, light.
    pub reverse_beat: bool,
    /// A normal, a special and a hyper in one combo: a power bar.
    pub chain_link: bool,
    /// A special straight out of a hit: dash gauge, and nothing hits it.
    pub wild_counter: bool,
    /// Out of a fall in time: some dash gauge.
    pub recovery: bool,
    /// A special or hyper turned into a hyper in mid combo is named (`rugen_sim::rush`).
    pub super_cancel: bool,
    /// A hit straight out of a run: some power.
    pub rush_chain: bool,
    /// At half life or less a hit now and then does double damage.
    pub lethal_hit: bool,
    /// Tag: START + TAG in a hit burns the red life for damage.
    pub baroque: bool,
    /// Y + C right before a hit: out of its way.
    pub dramatic_dodge: bool,
    /// A gauge that hits empty: three breaks a match, each a shorter life
    /// (`rugen_sim::breaks`).
    pub break_system: bool,
    /// Back + Z + C on somebody with three breaks, once a round.
    pub critical_blow: bool,
    /// Survival with a class, levels and upgrades.
    pub survival_rpg: bool,
    /// FIRST ATTACK, COUNTER HIT, DANGER ... under the life bars.
    pub fight_messages: bool,
    /// Arena AI: computer fighters on arena stages avoid the pit, recover
    /// and use platforms (their own AI still picks the attacks).
    pub arena_ai: bool,
    /// Seconds on the round clock in offline matches; 0 = no timer.
    pub round_time: i32,
    /// FIGHTER SIZE: fighters already inside the band keep their size, the
    /// rest get a round x1.1..x3.0 or /1.1../3.0 step (0.1 apart) into it (320x240 units: `normal`
    /// 58-82, `small` 62-78, `chibi` 44-56); `none` never scales.
    pub fighter_size: rugen_sim::scale::FighterSize,
    /// LIFE: every fighter's life (LifeMax) in offline matches, overriding
    /// their own `[Data] life`; 1000..=10000 in steps of [`LIFE_STEP`].
    /// Online rooms bring theirs (quick match and ranked: 5000,
    /// `rugen_proto::LIFE_DEFAULT`).
    pub life: i32,
    /// This file knows the default of 1000 (see [`Config::load`]).
    #[serde(default)]
    pub life_1000: bool,
    /// Rounds to win, from an online room's ROUNDS (never saved): set only
    /// by [`crate::online::match_config`], which also makes `round_time`
    /// the room's.
    #[serde(skip)]
    pub match_wins: Option<u8>,
}

/// The LIFE setting's default: what the fighters are made for (BEYOND
/// JUMP's too). Quick match and ranked keep the server's 5000.
pub const LIFE_DEFAULT: i32 = 1000;
/// The default until v0.8.0.
const OLD_LIFE_DEFAULT: i32 = 5000;

impl GameCfg {
    pub fn wild(&self) -> rugen_sim::free::Wild {
        rugen_sim::free::Wild {
            fly: self.brawl_fly,
            clash: self.brawl_clash,
            launch: self.brawl_launch,
            fast: self.brawl_fast,
            elements: self.brawl_elements,
            props: self.brawl_props,
        }
    }

    /// The switch of an Arena Brawl called `id`.
    pub fn brawl_rule(&mut self, id: &str) -> Option<&mut bool> {
        Some(match id {
            "fly" => &mut self.brawl_fly,
            "clash" => &mut self.brawl_clash,
            "launch" => &mut self.brawl_launch,
            "fast" => &mut self.brawl_fast,
            "elements" => &mut self.brawl_elements,
            "props" => &mut self.brawl_props,
            _ => return None,
        })
    }

    /// A file from before the default of 1000: the old one it still holds
    /// becomes the new one, once.
    fn migrate_life(&mut self) {
        if !self.life_1000 && self.life == OLD_LIFE_DEFAULT {
            self.life = LIFE_DEFAULT;
        }
        self.life_1000 = true;
    }
}

/// LIFE's range and step.
pub const LIFE_MIN: i32 = 1000;
pub const LIFE_MAX: i32 = 10000;
pub const LIFE_STEP: i32 = 500;

/// A LIFE value on the setting's grid (1000..=10000, steps of 500).
pub fn clamp_life(v: i32) -> i32 {
    ((v + LIFE_STEP / 2).div_euclid(LIFE_STEP) * LIFE_STEP).clamp(LIFE_MIN, LIFE_MAX)
}

impl Default for GameCfg {
    fn default() -> Self {
        Self {
            ai_level: 4,
            air_jumps: 0,
            air_dash: false,
            fast_fall: false,
            arena_still: false,
            arena_soft: false,
            brawl_fly: true,
            brawl_clash: true,
            brawl_launch: true,
            brawl_fast: true,
            brawl_elements: true,
            brawl_props: true,
            dizzy: true,
            guard_break: true,
            just_defend: true,
            assist: true,
            support: true,
            tag_dash: true,
            burst: true,
            clash: true,
            wall_hit: true,
            critical: true,
            dash_cancel: true,
            rush_dash: true,
            rush_impact: true,
            flow_grid: true,
            vow: true,
            excel_drive: true,
            roman_cancel: true,
            heat_drive: true,
            fury: true,
            dramatic_zoom: true,
            duel: true,
            parry: true,
            throw_escape: true,
            chain_limit: true,
            chain_beat: true,
            reverse_beat: true,
            chain_link: true,
            wild_counter: true,
            recovery: true,
            super_cancel: true,
            rush_chain: true,
            lethal_hit: true,
            baroque: true,
            dramatic_dodge: true,
            break_system: true,
            critical_blow: true,
            limbs: true,
            power_break: true,
            shadow: true,
            items: true,
            meta: true,
            seasons: true,
            turns_bonus: true,
            survival_rpg: true,
            fight_messages: true,
            arena_ai: true,
            round_time: 99,
            fighter_size: rugen_sim::scale::FighterSize::Normal,
            life: LIFE_DEFAULT,
            life_1000: true,
            match_wins: None,
        }
    }
}

/// Camera limits applied on top of every stage: players can separate until the
/// view has pulled back to `zoom_out`, and the view closes in up to `zoom_in`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CameraCfg {
    /// Smallest scale (1 = never pull back, 0.5 = twice the width visible).
    pub zoom_out: f32,
    /// Largest scale when players are close (1 = the stage's own screen,
    /// below 1 = always a wider view).
    pub zoom_in: f32,
    /// This file knows the phones' wider default (see [`Config::load`]).
    #[serde(default)]
    pub phone_view: bool,
    /// The player's own `zoom_in` in a match whose rules fix the camera: the
    /// picture still gets no closer than this (`play::pulled_back`).
    #[serde(skip)]
    pub view_in: Option<f32>,
}

/// `zoom_in` default. A phone's long screen shows the stage's width and cuts
/// its height, so the same scale looks a good deal closer there.
const DEFAULT_ZOOM_IN: f32 = 0.85;
const PHONE_ZOOM_IN: f32 = 0.7;

impl CameraCfg {
    /// A phone's file from before [`PHONE_ZOOM_IN`]: the default it still
    /// holds becomes the new one, once.
    fn migrate_phone(&mut self, phone: bool) {
        if !self.phone_view && phone && self.zoom_in == DEFAULT_ZOOM_IN {
            self.zoom_in = PHONE_ZOOM_IN;
        }
        self.phone_view = true;
    }
}

/// `zoom_in` default before v0.3.1; configs still holding it get the new one.
const OLD_DEFAULT_ZOOM_IN: f32 = 1.25;

impl Default for CameraCfg {
    fn default() -> Self {
        Self {
            zoom_out: 0.6,
            zoom_in: if cfg!(target_os = "android") {
                PHONE_ZOOM_IN
            } else {
                DEFAULT_ZOOM_IN
            },
            phone_view: true,
            view_in: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioCfg {
    /// 0..1
    pub master: f32,
    pub music: f32,
}

impl Default for AudioCfg {
    fn default() -> Self {
        Self {
            master: 1.0,
            music: 0.8,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Video {
    pub width: u32,
    pub height: u32,
    pub fullscreen: bool,
    /// UI theme: a folder under `motif/themes/` (`ink`, `dojo`, ...) or `classic` for the flat `motif/`.
    pub theme: String,
    /// Lowest-latency presentation: mailbox (or FIFO with one queued
    /// frame), a frame drawn right after each tick. Off: the driver's
    /// default vsync with frames drawn continuously (up to two queued).
    pub low_latency: bool,
    /// `auto` (a Steam Deck is detected), `deck` or `desktop`: see `deck.rs`.
    pub profile: String,
    /// Internal render scale: `auto`, `1.0`, `0.75` or `0.5`. Below 1 the
    /// fight is drawn at that fraction of the window and scaled up (low-spec
    /// mode); `auto` is 0.75 on a downlevel or GL-only integrated GPU, else 1.
    pub render_scale: String,
    /// Names, call-outs and combo counters over the fight.
    pub fight_text: TextSize,
    /// Closer view, ghosts and portrait on a super.
    pub super_zoom: bool,
    /// How far the fighters' own `Zoom` may close in.
    pub fighter_zoom: FighterZoom,
    /// Ink splashes on hits.
    pub ink_sparks: bool,
    /// A black outline around the fighters.
    pub ink_outline: bool,
    /// Blood on a fighter under half its life.
    pub blood: bool,
    /// The narrator's captions.
    pub narrator: bool,
    /// The fighters' speech bubbles.
    pub speech: bool,
    /// Portraits on the first intro and a flash at FIGHT.
    pub intro_cards: bool,
    /// Confetti after a won match.
    pub win_fx: bool,
    /// Both sides' numbers on the result screen.
    pub full_results: bool,
    /// The score board over the end of a fight ([`crate::board`]).
    pub board: bool,
    /// EXP and rank after offline matches.
    pub ranks: bool,
    /// The narrator's and the announcer's recorded voice.
    pub narrator_voice: bool,
    /// The sounds of the fight's own rules (parry, clash, items ...).
    pub rule_sounds: bool,
}

/// `[video] fighter_zoom`: what a fighter's own `Zoom` (supers, intros,
/// wins: often twice as close) does to the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FighterZoom {
    Off,
    #[default]
    Soft,
    Full,
}

impl FighterZoom {
    pub const ALL: [Self; 3] = [Self::Off, Self::Soft, Self::Full];

    /// The closest the picture may get, against the camera's own scale.
    pub fn limit(self, fighting: bool) -> f32 {
        match (self, fighting) {
            (Self::Full, _) => f32::INFINITY,
            (_, true) => 1.12,
            (_, false) => 1.3,
        }
    }
}

/// `[video] fight_text`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextSize {
    Small,
    Medium,
    Large,
}

impl TextSize {
    pub const ALL: [Self; 3] = [Self::Small, Self::Medium, Self::Large];

    /// Of the names, the combo counter and "... WINS", against the theme's own size.
    pub fn hud(self) -> f32 {
        [0.7, 0.85, 1.0][self as usize]
    }

    /// Of the call-outs, in 320ths of the screen's width.
    pub fn call_out(self) -> f32 {
        [0.45, 0.65, 1.0][self as usize]
    }
}

impl Default for TextSize {
    /// A phone's screen is small, but it is held close.
    fn default() -> Self {
        if cfg!(target_os = "android") {
            Self::Small
        } else {
            Self::Medium
        }
    }
}

/// `[video] render_scale` choices, as written in rugen.toml.
pub const RENDER_SCALES: [&str; 4] = ["auto", "1.0", "0.75", "0.5"];

impl Video {
    /// Index into [`RENDER_SCALES`] of the configured render scale (unknown
    /// values read as `auto`).
    pub fn render_scale_index(&self) -> usize {
        let v = self.render_scale.trim();
        RENDER_SCALES
            .iter()
            .position(|s| s.eq_ignore_ascii_case(v))
            .or_else(|| {
                let x: f32 = v.parse().ok()?;
                RENDER_SCALES
                    .iter()
                    .skip(1)
                    .position(|s| s.parse::<f32>().is_ok_and(|v| (v - x).abs() < 1e-3))
                    .map(|i| i + 1)
            })
            .unwrap_or(0)
    }

    /// The render scale to draw with: `auto` resolves with the renderer's
    /// low-spec hint (0.75 on such a GPU, else 1).
    pub fn render_scale_value(&self, lowspec_gpu: bool) -> f32 {
        match self.render_scale_index() {
            0 => {
                if lowspec_gpu {
                    0.75
                } else {
                    1.0
                }
            }
            i => RENDER_SCALES[i].parse().unwrap_or(1.0),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Input {
    pub p1: PlayerKeys,
    pub p2: PlayerKeys,
    /// Gamepad slots (connection order) for each side; -1 = none.
    pub gamepad_p1: i32,
    pub gamepad_p2: i32,
    /// Analog stick deadzone 0..1.
    pub deadzone: f32,
    /// Let the mouse hover and click menus (off: keyboard / pad only, cursor hidden).
    pub mouse: bool,
}

/// Keyboard mapping. Names are winit logical keys: single characters
/// (`"a"`, `","`) or named keys (`"ArrowUp"`, `"Enter"`, `"Space"`, `"Shift"`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerKeys {
    pub up: String,
    pub down: String,
    pub left: String,
    pub right: String,
    pub a: String,
    pub b: String,
    pub c: String,
    pub x: String,
    pub y: String,
    pub z: String,
    /// MUGEN's seventh button `s`: a fighter button (power charge, taunts).
    /// Missing in configs older than v0.6.1, where `start` was this button
    /// (see [`PlayerKeys::migrate`]).
    #[serde(default)]
    pub s: String,
    /// START: pause, menus, confirm. Never a fighter input (not sent online,
    /// not recorded in replays).
    pub start: String,
    /// TAG: swap partners in a Tag team match. Missing in configs older
    /// than v0.6.2 (see [`Input::migrate_tag`]).
    #[serde(default)]
    pub tag: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Net {
    /// Local UDP port for `--host` / `--join`.
    pub port: u16,
    /// Frames of local input delay: `"auto"` (picked from the measured
    /// round trip of the chosen path when the match starts, see
    /// `rugen_net::DelayPolicy`) or a number of frames.
    pub input_delay: InputDelay,
    /// Smallest automatic input delay (frames).
    pub min_delay: usize,
    /// Rollback window: frames the game may predict the opponent before it
    /// has to wait. Automatic input delay only covers latency beyond it.
    pub prediction_window: usize,
    /// Old name of the rollback window (read, never written: the old
    /// default of 8 frames is replaced by `prediction_window`).
    #[serde(skip_serializing)]
    pub max_prediction: Option<usize>,
    /// Online matches connect the two players directly (peer to peer, the
    /// fastest path; the opponent's game sees your IP address). Off: always
    /// relayed (TURN / the server), private. Off on either side = relayed.
    pub direct: bool,
    /// Quick match / ranked: only accept opponents with an estimated ping
    /// up to [`GOOD_PING_MS`] (the window never widens past it).
    pub good_connections_only: bool,
    /// LAN / explicit-IP peer `ip:port` used by the NETPLAY menu entry
    /// (empty = entry hidden). The address is typed by the players
    /// themselves; online play never exchanges addresses.
    pub remote: String,
    /// Which side this machine plays in the NETPLAY menu entry: 1 or 2.
    pub side: u8,
    /// Characters and stage for the NETPLAY menu entry (ids from chars/ and stages/).
    pub p1: String,
    /// The colour chosen for `p1` (0: its first).
    pub colour: u8,
    pub p2: String,
    pub stage: String,
    /// Room code pre-filled by JOIN A ROOM.
    pub room: String,
    /// Server selected by default in the ONLINE list: empty = the official
    /// server (built in, always listed first), else one of `servers`.
    pub server: String,
    /// Community servers (`https://host` or `host:port`) listed below the
    /// official one. The official server is never stored here.
    pub servers: Vec<String>,
    /// Skip the UDP fast path and relay over the WebSocket only.
    pub websocket_only: bool,
}

/// One row of the ONLINE server list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerEntry {
    pub addr: String,
    /// The built-in official server (pinned first, cannot be removed).
    pub official: bool,
}

impl Net {
    /// The automatic input delay policy of these settings.
    pub fn delay_policy(&self) -> rugen_net::DelayPolicy {
        let d = rugen_net::DelayPolicy::default();
        rugen_net::DelayPolicy {
            min_delay: self.min_delay.min(InputDelay::MAX),
            prediction_window: self.prediction_window.clamp(4, 16),
            headroom: d.headroom,
        }
    }

    /// Bring `server` / `servers` to the official + community layout:
    /// the official address leaves `servers` (and `server` becomes empty
    /// when it named it); a custom default server (older configs) joins the
    /// community list; duplicates go. True when anything changed.
    pub fn migrate_servers(&mut self, official: &str) -> bool {
        let same = crate::official::same_server;
        let before = (self.server.clone(), self.servers.clone());
        let mut community: Vec<String> = Vec::new();
        let default = self.server.trim().to_string();
        let extra = (!default.is_empty()).then_some(&default);
        for s in extra.into_iter().chain(&self.servers) {
            let s = s.trim();
            if s.is_empty() || same(s, official) || community.iter().any(|c| same(c, s)) {
                continue;
            }
            community.push(s.to_string());
        }
        self.servers = community;
        if same(&default, official) {
            self.server.clear();
        } else {
            self.server = default;
        }
        (self.server.clone(), self.servers.clone()) != before
    }

    /// What the ONLINE screen changes (and saves) by itself: the servers, the
    /// one in use and the fighters and stage brought there.
    pub fn take_online(&mut self, from: &Self) {
        self.servers.clone_from(&from.servers);
        self.server.clone_from(&from.server);
        self.p1.clone_from(&from.p1);
        self.colour = from.colour;
        self.p2.clone_from(&from.p2);
        self.stage.clone_from(&from.stage);
    }

    /// The server list: the official server first, then the community ones.
    pub fn server_list(&self, official: &str) -> Vec<ServerEntry> {
        let mut v = vec![ServerEntry {
            addr: official.to_string(),
            official: true,
        }];
        v.extend(
            self.servers
                .iter()
                .filter(|s| !s.trim().is_empty() && !crate::official::same_server(s, official))
                .map(|s| ServerEntry {
                    addr: s.trim().to_string(),
                    official: false,
                }),
        );
        v
    }

    /// Index in [`Net::server_list`] of the default selection.
    pub fn default_index(&self, official: &str) -> usize {
        if self.server.trim().is_empty() {
            return 0;
        }
        self.server_list(official)
            .iter()
            .position(|e| crate::official::same_server(&e.addr, &self.server))
            .unwrap_or(0)
    }

    /// The community server at `from` answers at `to` now: the entry keeps
    /// its place, and `to` is listed once.
    pub fn move_server(&mut self, from: &str, to: &str) {
        let same = crate::official::same_server;
        self.servers.retain(|s| !same(s, to));
        match self.servers.iter_mut().find(|s| same(s, from)) {
            Some(s) => *s = to.to_string(),
            None => self.servers.push(to.to_string()),
        }
        if same(&self.server, from) {
            self.server = to.to_string();
        }
    }

    /// Remove a community server (never the official one). True when removed.
    pub fn remove_server(&mut self, addr: &str, official: &str) -> bool {
        if crate::official::same_server(addr, official) {
            return false;
        }
        let n = self.servers.len();
        self.servers
            .retain(|s| !crate::official::same_server(s, addr));
        if crate::official::same_server(&self.server, addr) {
            self.server.clear();
        }
        self.servers.len() != n
    }
}

/// Estimated ping limit for `good_connections_only`.
pub const GOOD_PING_MS: u32 = 80;

/// `input_delay = "auto"` or `input_delay = 2` in rugen.toml.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct InputDelay(pub Option<usize>);

impl InputDelay {
    pub const MAX: usize = 8;

    /// Frames for a measured p95 round trip (auto, with `policy`) or the
    /// fixed setting.
    pub fn frames(self, rtt_p95_ms: Option<u32>, policy: &rugen_net::DelayPolicy) -> usize {
        match (self.0, rtt_p95_ms) {
            (Some(n), _) => n,
            (None, Some(rtt)) => policy.delay(rtt),
            // auto without a measurement: a safe middle
            (None, None) => 2usize.max(policy.min_delay),
        }
    }

    /// Cycle AUTO, 0 .. MAX (menus): `dir` +1 / -1.
    pub fn step(self, dir: i32, wrap: bool) -> Self {
        // AUTO is position 0, n frames is n + 1
        let pos = self.0.map_or(0, |n| n as i32 + 1);
        let last = Self::MAX as i32 + 1;
        let next = if wrap && pos + dir > last {
            0
        } else {
            (pos + dir).clamp(0, last)
        };
        Self((next > 0).then(|| next as usize - 1))
    }

    /// Menu position (0 = AUTO) and labels.
    pub fn choice(self) -> (Vec<String>, usize) {
        let mut v = vec!["AUTO".to_string()];
        v.extend((0..=Self::MAX).map(|n| format!("{n} F")));
        (v, self.0.map_or(0, |n| n + 1))
    }
}

impl std::fmt::Display for InputDelay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            Some(n) => write!(f, "{n} F"),
            None => f.write_str("AUTO"),
        }
    }
}

impl Serialize for InputDelay {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            Some(n) => s.serialize_u64(n as u64),
            None => s.serialize_str("auto"),
        }
    }
}

impl<'de> Deserialize<'de> for InputDelay {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            N(i64),
            S(String),
        }
        Ok(match Raw::deserialize(d)? {
            Raw::N(n) => InputDelay(Some(n.clamp(0, Self::MAX as i64) as usize)),
            Raw::S(s) => match s.trim().parse::<usize>() {
                Ok(n) => InputDelay(Some(n.min(Self::MAX))),
                Err(_) => InputDelay(None),
            },
        })
    }
}

impl Default for Video {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
            fullscreen: false,
            theme: "strike".into(),
            low_latency: true,
            profile: "auto".into(),
            render_scale: "auto".into(),
            fight_text: TextSize::default(),
            super_zoom: true,
            fighter_zoom: FighterZoom::default(),
            ink_sparks: true,
            ink_outline: true,
            blood: true,
            narrator: true,
            speech: true,
            intro_cards: true,
            win_fx: true,
            full_results: true,
            board: true,
            ranks: true,
            narrator_voice: true,
            rule_sounds: true,
        }
    }
}

impl Default for Input {
    fn default() -> Self {
        Self {
            p1: PlayerKeys::p1(),
            p2: PlayerKeys::p2(),
            gamepad_p1: 0,
            gamepad_p2: 1,
            deadzone: 0.5,
            mouse: true,
        }
    }
}

impl Default for PlayerKeys {
    fn default() -> Self {
        Self::p1()
    }
}

impl PlayerKeys {
    /// AZERTY ZQSD layout (player 1 default).
    pub fn p1() -> Self {
        Self {
            up: "z".into(),
            down: "s".into(),
            left: "q".into(),
            right: "d".into(),
            a: "j".into(),
            b: "k".into(),
            c: "l".into(),
            x: "u".into(),
            y: "i".into(),
            z: "o".into(),
            s: "m".into(),
            start: "p".into(),
            tag: "n".into(),
        }
    }
    /// Arrows + number keys (player 2 default).
    pub fn p2() -> Self {
        Self {
            up: "ArrowUp".into(),
            down: "ArrowDown".into(),
            left: "ArrowLeft".into(),
            right: "ArrowRight".into(),
            a: "1".into(),
            b: "2".into(),
            c: "3".into(),
            x: "4".into(),
            y: "5".into(),
            z: "6".into(),
            s: "7".into(),
            start: "Enter".into(),
            tag: "8".into(),
        }
    }
    /// Set the key for the button at `i` (order: u d l r a b c x y z s start tag).
    pub fn set(&mut self, i: usize, name: &str) {
        let slot = match i {
            0 => &mut self.up,
            1 => &mut self.down,
            2 => &mut self.left,
            3 => &mut self.right,
            4 => &mut self.a,
            5 => &mut self.b,
            6 => &mut self.c,
            7 => &mut self.x,
            8 => &mut self.y,
            9 => &mut self.z,
            10 => &mut self.s,
            11 => &mut self.start,
            _ => &mut self.tag,
        };
        *slot = name.to_string();
    }

    /// Mapping in order: u d l r a b c x y z s start tag (Buttons order +
    /// START + TAG).
    pub fn names(&self) -> [&str; 13] {
        [
            &self.up,
            &self.down,
            &self.left,
            &self.right,
            &self.a,
            &self.b,
            &self.c,
            &self.x,
            &self.y,
            &self.z,
            &self.s,
            &self.start,
            &self.tag,
        ]
    }

    /// START keys tried, in order, for a config from before START had its
    /// own binding: the new default first.
    fn start_candidates(player: usize) -> &'static [&'static str] {
        if player == 0 {
            &["p", "m", "Space", "Tab"]
        } else {
            &["Enter", "0", "8", "9", "Backspace"]
        }
    }

    /// The old default START key, which was also MUGEN's `s` button.
    fn old_default_start(player: usize) -> &'static str {
        if player == 0 { "m" } else { "Enter" }
    }
}

impl Input {
    /// Configs older than v0.6.2 have no TAG key: each player gets the new
    /// default, or the next free candidate when another binding has it.
    /// True when anything changed.
    pub fn migrate_tag(&mut self) -> bool {
        let mut changed = false;
        for p in 0..2 {
            let keys = if p == 0 { &self.p1 } else { &self.p2 };
            if !keys.tag.is_empty() {
                continue;
            }
            let taken = |k: &str| {
                [&self.p1, &self.p2]
                    .iter()
                    .any(|pk| pk.names().iter().any(|n| n.eq_ignore_ascii_case(k)))
            };
            let candidates: &[&str] = if p == 0 {
                &["n", "b", "h", "v"]
            } else {
                &["8", "9", "0", "Backspace"]
            };
            let tag = candidates
                .iter()
                .find(|c| !taken(c))
                .map_or(String::new(), |c| c.to_string());
            let keys = if p == 0 { &mut self.p1 } else { &mut self.p2 };
            keys.tag = tag;
            changed = true;
        }
        changed
    }

    /// Configs older than v0.6.1 had one `start` key for both MUGEN's `s`
    /// button and the menus. Split it: a player still on the old default
    /// gets the new default pair; a custom key stays the `s` button and START
    /// takes the new default, or the next free candidate when that key is
    /// already bound. True when anything changed.
    pub fn migrate_start(&mut self) -> bool {
        let mut changed = false;
        for p in 0..2 {
            let keys = if p == 0 { &self.p1 } else { &self.p2 };
            if !keys.s.is_empty() {
                continue;
            }
            let old = keys.start.clone();
            let fresh = if p == 0 {
                PlayerKeys::p1()
            } else {
                PlayerKeys::p2()
            };
            let (s, start) = if old.is_empty() || old == PlayerKeys::old_default_start(p) {
                (fresh.s, fresh.start)
            } else {
                let taken = |k: &str| {
                    [&self.p1, &self.p2]
                        .iter()
                        .any(|pk| pk.names().iter().any(|n| n.eq_ignore_ascii_case(k)))
                };
                let start = PlayerKeys::start_candidates(p)
                    .iter()
                    .find(|c| !c.eq_ignore_ascii_case(&old) && !taken(c))
                    .map_or(String::new(), |c| c.to_string());
                (old, start)
            };
            let keys = if p == 0 { &mut self.p1 } else { &mut self.p2 };
            keys.s = s;
            keys.start = start;
            changed = true;
        }
        changed
    }
}

impl Default for Net {
    fn default() -> Self {
        Self {
            port: 7000,
            input_delay: InputDelay(None),
            min_delay: 1,
            prediction_window: 12,
            max_prediction: None,
            direct: true,
            good_connections_only: false,
            remote: String::new(),
            side: 1,
            p1: "kfm".into(),
            colour: 0,
            p2: "kfm".into(),
            stage: String::new(),
            room: String::new(),
            server: String::new(),
            servers: Vec::new(),
            websocket_only: false,
        }
    }
}

impl Config {
    pub fn save(&self, root: &Path) -> anyhow::Result<()> {
        let text = toml::to_string_pretty(self)?;
        std::fs::write(root.join("rugen.toml"), text)?;
        Ok(())
    }

    /// Load `<root>/rugen.toml`, creating it with defaults when missing.
    pub fn load(root: &Path) -> Self {
        let path = root.join("rugen.toml");
        match std::fs::read_to_string(&path) {
            Ok(text) => match toml::from_str::<Config>(&text) {
                Ok(mut c) => {
                    if c.input.migrate_start() {
                        log::info!(
                            "rugen.toml: START split from the S button (P1 S {:?} START {:?}, P2 S {:?} START {:?})",
                            c.input.p1.s,
                            c.input.p1.start,
                            c.input.p2.s,
                            c.input.p2.start
                        );
                    }
                    if c.input.migrate_tag() {
                        log::info!(
                            "rugen.toml: TAG key added (P1 {:?}, P2 {:?})",
                            c.input.p1.tag,
                            c.input.p2.tag
                        );
                    }
                    if c.camera.zoom_in == OLD_DEFAULT_ZOOM_IN {
                        c.camera.zoom_in = CameraCfg::default().zoom_in;
                    }
                    c.camera.migrate_phone(cfg!(target_os = "android"));
                    c.game.migrate_life();
                    // official server built in: [net] servers = community only
                    if c.net.migrate_servers(crate::official::server()) {
                        log::info!(
                            "rugen.toml: [net] servers migrated (official server is built in)"
                        );
                    }
                    c
                }
                Err(e) => {
                    log::warn!("{}: {e}; using defaults", path.display());
                    Config::default()
                }
            },
            Err(_) => {
                let mut c = Config::default();
                // first launch on a Steam Deck: its screen, fullscreen
                if crate::deck::detected() {
                    (c.video.width, c.video.height) = (1280, 800);
                    c.video.fullscreen = true;
                }
                if let Ok(text) = toml::to_string_pretty(&c)
                    && let Err(e) = std::fs::write(&path, text)
                {
                    log::warn!("could not write {}: {e}", path.display());
                }
                c
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The old LIFE default moves once; a choice, and a later 5000, stay.
    #[test]
    fn the_old_life_default_moves_once() {
        let after = |text: &str| {
            let mut c: GameCfg = toml::from_str(text).unwrap();
            c.migrate_life();
            c.life
        };
        assert_eq!(after("life = 5000"), LIFE_DEFAULT);
        assert_eq!(after("life = 3000"), 3000);
        assert_eq!(after("life = 5000\nlife_1000 = true"), 5000);
        assert_eq!(after(""), LIFE_DEFAULT);
    }

    /// A phone's old default widens once; a choice, and a later 0.85, stay.
    #[test]
    fn a_phones_camera_default_moves_once() {
        let old: CameraCfg = toml::from_str("zoom_out = 0.6\nzoom_in = 0.85").unwrap();
        assert!(!old.phone_view);
        let after = |mut c: CameraCfg, phone| {
            c.migrate_phone(phone);
            c.zoom_in
        };
        assert_eq!(after(old.clone(), true), PHONE_ZOOM_IN);
        assert_eq!(after(old.clone(), false), DEFAULT_ZOOM_IN);
        let chosen = CameraCfg {
            zoom_in: 1.0,
            ..old.clone()
        };
        assert_eq!(after(chosen, true), 1.0);
        let again = CameraCfg {
            phone_view: true,
            ..old
        };
        assert_eq!(after(again, true), DEFAULT_ZOOM_IN);
    }

    #[test]
    fn defaults_round_trip() {
        let c = Config::default();
        let text = toml::to_string_pretty(&c).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.input.p1.up, "z");
        assert_eq!(back.net.port, 7000);
        assert!(back.update.check);
    }

    /// New installs open in Strike; a saved theme stays.
    #[test]
    fn strike_is_the_default_theme() {
        let c: Config = toml::from_str("[video]\nfullscreen = true\n").unwrap();
        assert_eq!(c.video.theme, "strike");
        let c: Config = toml::from_str("[video]\ntheme = \"ink\"\n").unwrap();
        assert_eq!(c.video.theme, "ink");
    }

    #[test]
    fn update_check_can_be_turned_off() {
        let c: Config = toml::from_str("[update]\ncheck = false\n").unwrap();
        assert!(!c.update.check);
        let c: Config = toml::from_str("[video]\nfullscreen = true\n").unwrap();
        assert!(c.update.check, "missing section keeps the default");
    }

    #[test]
    fn old_start_binding_becomes_s_and_start_gets_its_own_key() {
        let old = |p1: &str, p2: &str| {
            let text = format!(
                "[input.p1]\nup = \"z\"\ndown = \"s\"\nleft = \"q\"\nright = \"d\"\na = \"j\"\nb = \"k\"\nc = \"l\"\nx = \"u\"\ny = \"i\"\nz = \"o\"\nstart = \"{p1}\"\n\
                 [input.p2]\nup = \"ArrowUp\"\ndown = \"ArrowDown\"\nleft = \"ArrowLeft\"\nright = \"ArrowRight\"\na = \"1\"\nb = \"2\"\nc = \"3\"\nx = \"4\"\ny = \"5\"\nz = \"6\"\nstart = \"{p2}\"\n"
            );
            toml::from_str::<Config>(&text).unwrap().input
        };
        // untouched old defaults: the new default pair
        let mut i = old("m", "Enter");
        assert!(i.migrate_start());
        assert_eq!((i.p1.s.as_str(), i.p1.start.as_str()), ("m", "p"));
        assert_eq!((i.p2.s.as_str(), i.p2.start.as_str()), ("7", "Enter"));
        assert!(!i.migrate_start(), "idempotent");
        // a custom key stays the S button; START takes the new default...
        let mut i = old("h", "0");
        i.migrate_start();
        assert_eq!((i.p1.s.as_str(), i.p1.start.as_str()), ("h", "p"));
        assert_eq!((i.p2.s.as_str(), i.p2.start.as_str()), ("0", "Enter"));
        // ...or the next free key when the default is the old key itself
        let mut i = old("p", "Enter");
        i.migrate_start();
        assert_eq!((i.p1.s.as_str(), i.p1.start.as_str()), ("p", "m"));
        // a fresh config is left alone
        let mut d = Input::default();
        assert!(!d.migrate_start());
        let names = |k: &PlayerKeys| k.names().map(str::to_lowercase);
        let all: Vec<String> = names(&d.p1).into_iter().chain(names(&d.p2)).collect();
        let mut uniq = all.clone();
        uniq.sort();
        uniq.dedup();
        assert_eq!(uniq.len(), all.len(), "default keys never overlap: {all:?}");
    }

    /// Configs from before TAG: each player gets the default key, or the
    /// next free one when another binding has it.
    #[test]
    fn old_configs_get_a_tag_key() {
        let text = "[input.p1]\nup = \"z\"\ndown = \"s\"\nleft = \"q\"\nright = \"d\"\na = \"j\"\nb = \"k\"\nc = \"l\"\nx = \"u\"\ny = \"i\"\nz = \"n\"\ns = \"m\"\nstart = \"p\"\n";
        let mut i = toml::from_str::<Config>(text).unwrap().input;
        assert_eq!(i.p1.tag, "");
        assert!(i.migrate_tag());
        assert_eq!(i.p1.tag, "b", "n is P1's Z here");
        assert_eq!(i.p2.tag, "8", "P2 kept the defaults");
        assert!(!i.migrate_tag(), "idempotent");
        assert!(
            !Input::default().migrate_tag(),
            "a fresh config has TAG keys"
        );
        assert_eq!(Input::default().p1.names()[12], "n");
    }

    #[test]
    fn partial_file_fills_defaults() {
        let back: Config = toml::from_str("[net]\nport = 9000\n").unwrap();
        assert_eq!(back.net.port, 9000);
        assert_eq!(back.video.width, 1280);
    }

    #[test]
    fn render_scale_resolves() {
        let mut v = Video::default();
        assert_eq!(v.render_scale_index(), 0, "auto by default");
        assert_eq!(v.render_scale_value(false), 1.0);
        assert_eq!(
            v.render_scale_value(true),
            0.75,
            "auto lowers on a low-spec GPU"
        );
        v.render_scale = "0.5".into();
        assert_eq!(v.render_scale_value(true), 0.5);
        v.render_scale = ".75".into();
        assert_eq!(v.render_scale_index(), 2, "a number is matched by value");
        v.render_scale = "nonsense".into();
        assert_eq!(v.render_scale_value(false), 1.0, "unknown reads as auto");
        let back: Config = toml::from_str("[video]\nrender_scale = \"0.75\"\n").unwrap();
        assert_eq!(back.video.render_scale_value(false), 0.75);
    }

    const OFFICIAL: &str = "https://play.rugen.dev";

    #[test]
    fn server_config_migrates_to_official_plus_community() {
        // an old config: custom default, favourites incl. the official one
        let mut n: Net = toml::from_str::<Config>(
            "[net]\nserver = \"https://mine.example\"\nservers = [\"https://play.rugen.dev/\", \"10.0.0.2:8080\", \"https://MINE.example\"]\n",
        )
        .unwrap()
        .net;
        assert!(n.migrate_servers(OFFICIAL));
        assert_eq!(n.servers, vec!["https://mine.example", "10.0.0.2:8080"]);
        assert_eq!(
            n.server, "https://mine.example",
            "still the default selection"
        );
        assert!(!n.migrate_servers(OFFICIAL), "idempotent");
        // the official server as the old default: becomes the built-in default
        let mut o = Net {
            server: "HTTPS://play.rugen.dev".into(),
            servers: vec![],
            ..Net::default()
        };
        assert!(o.migrate_servers(OFFICIAL));
        assert!(o.server.is_empty() && o.servers.is_empty());
        let mut fresh = Net::default();
        assert!(!fresh.migrate_servers(OFFICIAL));
    }

    #[test]
    fn official_server_is_pinned_first_and_cannot_be_removed() {
        let mut n = Net {
            servers: vec!["https://a.example".into(), "b.example:8080".into()],
            server: "b.example:8080".into(),
            ..Net::default()
        };
        let list = n.server_list(OFFICIAL);
        assert_eq!(list.len(), 3);
        assert!(list[0].official && list[0].addr == OFFICIAL);
        assert!(list[1..].iter().all(|e| !e.official));
        assert_eq!(n.default_index(OFFICIAL), 2);
        assert!(!n.remove_server(OFFICIAL, OFFICIAL));
        assert!(!n.remove_server("https://play.rugen.dev/", OFFICIAL));
        assert!(n.remove_server("http://b.example:8080", OFFICIAL));
        assert!(
            n.server.is_empty(),
            "removed default falls back to official"
        );
        assert_eq!(n.default_index(OFFICIAL), 0);
        assert_eq!(n.server_list(OFFICIAL).len(), 2);
        assert!(Net::default().server_list(OFFICIAL)[0].official);
    }

    #[test]
    fn input_delay_auto_or_frames() {
        let c: Config = toml::from_str("[net]\ninput_delay = 3\n").unwrap();
        assert_eq!(c.net.input_delay, InputDelay(Some(3)));
        let c: Config = toml::from_str("[net]\ninput_delay = \"auto\"\n").unwrap();
        assert_eq!(c.net.input_delay, InputDelay(None));
        assert_eq!(Config::default().net.input_delay, InputDelay(None));
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(text.contains("input_delay = \"auto\""), "{text}");
        let p = Net::default().delay_policy();
        assert_eq!(InputDelay(None).frames(Some(10), &p), 1);
        assert_eq!(InputDelay(None).frames(Some(180), &p), 1);
        assert_eq!(InputDelay(None).frames(Some(300), &p), 1);
        assert_eq!(InputDelay(None).frames(Some(350), &p), 3);
        assert_eq!(InputDelay(None).frames(None, &p), 2);
        assert_eq!(InputDelay(Some(5)).frames(Some(10), &p), 5);
        // an old rugen.toml: max_prediction is read and dropped
        let c: Config = toml::from_str("[net]\nmax_prediction = 8\n").unwrap();
        assert_eq!(c.net.prediction_window, 12);
        assert!(c.net.direct);
        assert!(!toml::to_string(&c).unwrap().contains("max_prediction"));
        let c: Config = toml::from_str("[net]\ndirect = false\nmin_delay = 0\n").unwrap();
        assert!(!c.net.direct);
        assert_eq!(c.net.delay_policy().delay(10), 0);
        assert_eq!(InputDelay(None).step(1, false), InputDelay(Some(0)));
        assert_eq!(InputDelay(Some(0)).step(-1, false), InputDelay(None));
        assert_eq!(InputDelay(Some(8)).step(1, true), InputDelay(None));
        assert_eq!(InputDelay(Some(2)).to_string(), "2 F");
    }

    /// A server added on the ONLINE screen stays for the next screens, and
    /// their other settings stay theirs.
    #[test]
    fn the_online_screens_servers_carry_over() {
        let mut game = Net {
            port: 7123,
            ..Net::default()
        };
        let mut online = game.clone();
        online.servers = vec!["https://a.example".into()];
        online.server = "https://a.example".into();
        online.port = 1;
        game.take_online(&online);
        assert_eq!(game.servers, online.servers);
        assert_eq!(
            (game.server.as_str(), game.port),
            ("https://a.example", 7123)
        );
    }

    #[test]
    fn tournament_cup_is_a_power_of_two_in_range() {
        let c: Config = toml::from_str("[tournament]\nsize = 20\nwins = 9\n").unwrap();
        let t = c.tournament.clamped();
        assert_eq!((t.size, t.wins, t.third_place), (16, 5, true));
        let c: Config = toml::from_str("[tournament]\nsize = 2\n").unwrap();
        assert_eq!(c.tournament.clamped().size, 4);
        let d = Config::default().tournament;
        assert_eq!((d.size, d.wins, d.third_place), (8, 2, true));
    }
}
