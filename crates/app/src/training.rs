//! Training lab: tools for the TRAINING mode only. They draw over the fight
//! or (the dummy) choose the inputs P2 is fed; the few that change the world
//! itself (the LESSONS' clock, LIFE REFILL, POWER ALWAYS FULL, see [`Edits`])
//! do it between steps and a recording keeps them, so a training replay
//! plays back exactly. Nothing here reaches an online match.
//!
//! The pause menu edits a [`TrainingCfg`]; the shell keeps it between
//! matches of a session.

use rugen_render::Renderer;
use serde_json::{Value, json};

use crate::lang::{t, tf};

/// What the training tools show and do. Edited from the pause menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrainingCfg {
    /// Clsn1 (attack) boxes red, Clsn2 (hurt) boxes blue, over each sprite.
    pub hitboxes: bool,
    /// Startup / active / recovery and advantage of each fighter's last move,
    /// the damage it did and how it is guarded.
    pub frame_data: bool,
    /// A column per fighter with its inputs and how long each was held.
    pub inputs: bool,
    /// Who plays P2: the dummy's settings below, P1's controls or the computer.
    pub control: Control,
    /// The computer's level (1..=8) under [`Control::Cpu`].
    pub cpu: i32,
    /// P2 cannot be KO'd and gets its life back once a combo ends.
    pub immortal: bool,
    /// The button the dummy attacks with, over and over.
    pub attack: Attack,
    /// What the dummy (P2) holds when nothing else drives it.
    pub stance: Stance,
    /// When the dummy guards.
    pub block: Block,
    /// AFTER BLOCK / HIT: play the recording slot as a reversal.
    pub reversal: bool,
    /// Recording slot RECORD / PLAY / LOOP and the reversal use (0..SLOTS).
    pub slot: usize,
    /// LIFE REFILL: both fighters get their life back once a combo ends.
    pub life_refill: bool,
    /// POWER ALWAYS FULL: both fighters' power stays at the maximum.
    pub power_full: bool,
    /// DEPTH: the fight goes in and out of the screen (Depth Versus).
    pub depth: bool,
    /// FREE ARENA, in the same row: one or the other.
    pub free: bool,
    /// And ARENA BRAWL.
    pub brawl: bool,
}

impl Default for TrainingCfg {
    fn default() -> Self {
        Self {
            hitboxes: false,
            frame_data: false,
            inputs: false,
            control: Control::Dummy,
            cpu: 4,
            immortal: false,
            attack: Attack::None,
            stance: Stance::Stand,
            block: Block::None,
            reversal: false,
            slot: 0,
            life_refill: false,
            power_full: false,
            depth: false,
            free: false,
            brawl: false,
        }
    }
}

/// Who plays P2.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Control {
    #[default]
    Dummy,
    /// P1's controls; P1 stands still.
    Player,
    Cpu,
}

/// What the dummy attacks with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Attack {
    #[default]
    None,
    /// A B C X Y Z: 0..6.
    Button(u8),
    Random,
}

const ATTACKS: [&str; 6] = ["A", "B", "C", "X", "Y", "Z"];
/// Ticks a dummy able to act waits between two attacks, and holds the button.
const ATTACK_EVERY: u32 = 40;
const ATTACK_HOLD: u32 = 3;
/// RANDOM: the wait after a button that did nothing (in many fighters only
/// some of the six attack by themselves), before trying another.
const ATTACK_RETRY: u32 = 6;

/// The dummy's stance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stance {
    #[default]
    Stand,
    Crouch,
    Jump,
}

/// When the dummy guards.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Block {
    #[default]
    None,
    All,
    /// Takes the first hit, then guards until it has been left alone a moment.
    AfterFirstHit,
    /// Guards each attack or not, at random.
    Random,
}

/// Recording slots.
pub const SLOTS: usize = 3;
/// Longest recording: 10 s.
pub const RECORD_FRAMES: usize = 600;

/// One adjustable row of a training panel: `(id, label, options, selected)`.
type Row = (&'static str, &'static str, Vec<&'static str>, usize);

fn on_off() -> Vec<&'static str> {
    vec![t("training.off"), t("training.on")]
}

impl TrainingCfg {
    /// Only the rows that do something with who plays P2 now.
    fn dummy_rows(&self) -> Vec<Row> {
        let mut rows = vec![(
            "control",
            t("training.control"),
            vec![
                t("training.control_dummy"),
                t("training.control_you"),
                t("training.control_cpu"),
            ],
            self.control as usize,
        )];
        if self.control == Control::Cpu {
            rows.push((
                "cpu",
                t("training.cpu_level"),
                vec!["1", "2", "3", "4", "5", "6", "7", "8"],
                (self.cpu.clamp(1, 8) - 1) as usize,
            ));
        }
        rows.push((
            "immortal",
            t("training.immortal"),
            on_off(),
            usize::from(self.immortal),
        ));
        if self.control == Control::Dummy {
            let mut attacks = vec![t("training.none")];
            attacks.extend(ATTACKS);
            attacks.push(t("training.random"));
            rows.extend([
                (
                    "stance",
                    t("training.stance"),
                    vec![t("training.stand"), t("lessons.crouch"), t("common.jump")],
                    self.stance as usize,
                ),
                (
                    "attack",
                    t("training.attack"),
                    attacks,
                    match self.attack {
                        Attack::None => 0,
                        Attack::Button(k) => 1 + usize::from(k.min(5)),
                        Attack::Random => 7,
                    },
                ),
                (
                    "block",
                    t("training.block"),
                    vec![
                        t("training.none"),
                        t("training.all"),
                        t("training.after_first_hit"),
                        t("training.random"),
                    ],
                    self.block as usize,
                ),
                (
                    "reversal",
                    t("training.after_block_hit"),
                    vec![t("training.nothing"), t("training.reversal_slot")],
                    usize::from(self.reversal),
                ),
            ]);
        }
        rows.push((
            "slot",
            t("training.recording_slot"),
            vec!["1", "2", "3"],
            self.slot,
        ));
        rows
    }

    fn display_rows(&self) -> Vec<Row> {
        vec![
            (
                "hitboxes",
                t("training.hitboxes"),
                on_off(),
                usize::from(self.hitboxes),
            ),
            (
                "frame_data",
                t("training.frame_data"),
                on_off(),
                usize::from(self.frame_data),
            ),
            (
                "inputs",
                t("training.input_display"),
                on_off(),
                usize::from(self.inputs),
            ),
            (
                "life_refill",
                t("training.life_refill"),
                vec![t("training.off"), t("training.after_combo")],
                usize::from(self.life_refill),
            ),
            (
                "power_full",
                t("online.power"),
                vec![t("training.normal"), t("training.always_full")],
                usize::from(self.power_full),
            ),
            (
                "depth",
                t("training.depth"),
                vec![
                    t("training.off"),
                    t("special.depth"),
                    t("special.free"),
                    t("special.brawl"),
                ],
                if self.brawl {
                    3
                } else if self.free {
                    2
                } else {
                    usize::from(self.depth)
                },
            ),
        ]
    }

    /// Set row `id` to option `index` (clamped, cycling). False for an unknown row.
    fn set(&mut self, id: &str, index: usize) -> bool {
        match id {
            "hitboxes" => self.hitboxes = index % 2 == 1,
            "frame_data" => self.frame_data = index % 2 == 1,
            "inputs" => self.inputs = index % 2 == 1,
            "life_refill" => self.life_refill = index % 2 == 1,
            "power_full" => self.power_full = index % 2 == 1,
            "depth" => {
                (self.depth, self.free, self.brawl) =
                    (index % 4 == 1, index % 4 == 2, index % 4 == 3);
            }
            "control" => {
                self.control = [Control::Dummy, Control::Player, Control::Cpu][index.min(2)]
            }
            "cpu" => self.cpu = index.min(7) as i32 + 1,
            "immortal" => self.immortal = index % 2 == 1,
            "attack" => {
                self.attack = match index {
                    0 => Attack::None,
                    k @ 1..=6 => Attack::Button(k as u8 - 1),
                    _ => Attack::Random,
                }
            }
            "stance" => self.stance = [Stance::Stand, Stance::Crouch, Stance::Jump][index.min(2)],
            "block" => {
                self.block =
                    [Block::None, Block::All, Block::AfterFirstHit, Block::Random][index.min(3)]
            }
            "reversal" => self.reversal = index % 2 == 1,
            "slot" => self.slot = index.min(SLOTS - 1),
            _ => return false,
        }
        true
    }

    fn row(&self, id: &str) -> Option<Row> {
        self.display_rows()
            .into_iter()
            .chain(self.dummy_rows())
            .find(|r| r.0 == id)
    }

    /// Pause menu actions: `tr:<row>:<±1>` steps a row, `pick:<row>:<option
    /// label>` picks one (a click). True when the settings changed.
    pub fn action(&mut self, a: &str) -> bool {
        if let Some(rest) = a.strip_prefix("tr:") {
            let Some((id, d)) = rest.split_once(':') else {
                return false;
            };
            let (Some(r), Ok(d)) = (self.row(id), d.parse::<i64>()) else {
                return false;
            };
            let n = r.2.len() as i64;
            let to = (r.3 as i64 + d).rem_euclid(n.max(1)) as usize;
            return self.set(id, to);
        }
        if let Some(rest) = a.strip_prefix("pick:") {
            let Some((id, label)) = rest.split_once(':') else {
                return false;
            };
            let Some(r) = self.row(id) else {
                return false;
            };
            let Some(i) = r.2.iter().position(|o| o.eq_ignore_ascii_case(label)) else {
                return false;
            };
            return self.set(id, i);
        }
        false
    }

    /// The DUMMY panel's rows for the pause screen.
    pub fn dummy_json(&self) -> Value {
        Value::Array(self.dummy_rows().into_iter().map(row_json).collect())
    }

    /// The DISPLAY panel's rows for the pause screen.
    pub fn display_json(&self) -> Value {
        Value::Array(self.display_rows().into_iter().map(row_json).collect())
    }
}

fn row_json((id, label, options, sel): Row) -> Value {
    json!({
        "id": id,
        "label": label,
        "options": options,
        "sel": sel,
        "left": format!("tr:{id}:-1"),
        "right": format!("tr:{id}:1"),
        "press": format!("tr:{id}:1"),
    })
}

/// What the training lab changes in the world itself (the clock while the
/// LESSONS run, LIFE REFILL, POWER ALWAYS FULL, P2 immortal or played by the
/// computer), applied by the match right
/// before each step.
/// Offline Training only. A recording keeps every change with the frame it
/// took effect on, so a training replay plays back the same.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Edits {
    /// No round clock (the LESSONS run).
    pub no_clock: bool,
    /// Both fighters get their life back once they are out of a hit or
    /// guard state (a combo ended), and cannot be KO'd meanwhile (the sim's
    /// `Player::no_ko`: life stays at least 1).
    pub life: bool,
    /// Both fighters' power stays full.
    pub power: bool,
    /// [`Edits::life`] for P2 alone.
    pub immortal: bool,
    /// P2's computer level; 0: played by the recorded inputs.
    pub cpu: i32,
    /// Depth Versus' rules, switched on in the middle of a Training.
    pub depth: bool,
    /// And a Free Arena's, an Arena Brawl's.
    pub free: bool,
    pub brawl: bool,
}

impl Edits {
    /// Into depth or back to the line: only on a change, so a match without
    /// the switch keeps the rules it was built with.
    pub fn switch_depth(
        &self,
        was: &Edits,
        world: &mut rugen_sim::World,
        ground: impl FnOnce() -> Option<rugen_sim::ground::Ground>,
    ) {
        if self.depth != was.depth {
            world.depth = rugen_sim::depth::Depth::new(self.depth);
        }
        if (self.free, self.brawl) != (was.free, was.brawl) {
            let (builds, again) = (world.free.builds, world.free.again);
            let paint = std::mem::take(&mut world.free.paint);
            world.free = if self.brawl {
                rugen_sim::free::Free::brawl(None)
            } else {
                rugen_sim::free::Free::new(self.free)
            };
            if world.free.on {
                world.free.ground = ground().map(std::sync::Arc::new);
            }
            (world.free.builds, world.free.again) = (builds, again);
            world.free.paint = paint;
        }
    }

    /// The computer takes P2 over or lets go of it: only on a change, so a
    /// match without it keeps the levels it was built with.
    pub fn switch_cpu(&self, was: &Edits, world: &mut rugen_sim::World) {
        if self.cpu != was.cpu
            && let Some(p) = world.players.get_mut(1)
        {
            p.ai_level = self.cpu.clamp(0, 8);
        }
    }

    /// Put the edits on the world before a step.
    pub fn apply(&self, world: &mut rugen_sim::World) {
        if self.no_clock && world.round.time_left >= 0 {
            world.round.time_left = -1;
        }
        let fighting = world.round.round_state() == 2;
        for p in world
            .players
            .iter_mut()
            .filter(|p| p.helper_index == 0 && !p.removed)
        {
            // LIFE REFILL also keeps the fighter from being KO'd: the sim
            // leaves it at least 1 life during the combo
            let refill = self.life || self.immortal && p.team == 1;
            p.no_ko = refill;
            if self.power {
                p.power = p.power_max;
            }
            let hurt = p.move_type == rugen_cns::state::MoveType::H;
            if refill && fighting && p.alive() && !p.ko && !hurt && p.life < p.life_max {
                p.life = p.life_max;
            }
        }
    }

    /// The edits in force on frame `frame` of a recording's change list.
    pub fn at(plan: &[(u32, Edits)], frame: u32) -> Edits {
        plan.iter()
            .take_while(|(f, _)| *f <= frame)
            .last()
            .map_or_else(Edits::default, |(_, e)| *e)
    }
}

/// The training lab runs in local TRAINING matches only: never in another
/// mode, a tutorial or an online match.
pub fn applies(setup: &crate::play::FightSetup) -> bool {
    setup.mode == Some(crate::game::Mode::Training) && !setup.tutorial && setup.net.is_none()
}

/// How a move met the other fighter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contact {
    Hit,
    Block,
}

/// How an attack can be guarded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guard {
    /// Standing or crouching.
    Mid,
    /// Standing only.
    High,
    /// Crouching only.
    Low,
    /// In the air only.
    Air,
    /// Not at all: a throw, or another attack without a guard.
    Throw,
    Never,
}

impl Guard {
    /// From a HitDef's `guardflag` and `attr`.
    fn of(guardflag: u32, attr: u32) -> Self {
        use rugen_sim::hit::{attr as at, hf};
        let has = |f: u32| guardflag & f != 0;
        match (has(hf::H), has(hf::L), has(hf::A)) {
            (true, true, _) => Self::Mid,
            (true, false, _) => Self::High,
            (false, true, _) => Self::Low,
            (false, false, true) => Self::Air,
            (false, false, false) if attr & at::AT_AT != 0 => Self::Throw,
            (false, false, false) => Self::Never,
        }
    }

    fn text(self) -> &'static str {
        t(match self {
            Self::Mid => "training.guard_mid",
            Self::High => "training.guard_high",
            Self::Low => "training.guard_low",
            Self::Air => "training.guard_air",
            Self::Throw => "training.guard_throw",
            Self::Never => "training.guard_never",
        })
    }
}

/// An attack of the other side that met a fighter this tick, from its body, a
/// helper or a projectile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Struck {
    pub guarded: bool,
    pub guard: Guard,
}

/// One fighter as the frame meter sees it on one tick (read from the sim
/// after the step; see [`sample`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    pub state_no: i32,
    /// `MoveType = A`.
    pub attacking: bool,
    /// `MoveType = H` (hit or guarding).
    pub hurt: bool,
    pub ctrl: bool,
    /// The current animation frame has a Clsn1 (attack) box.
    pub active: bool,
    /// Frozen in hit pause / a Pause: the tick does not count as a move frame.
    pub frozen: bool,
    /// The last contact of the fighter's move (`MoveContact`).
    pub contact: Option<Contact>,
    pub life: i32,
    /// Where it stands, in stage units.
    pub x: f32,
    pub struck: Option<Struck>,
}

/// Root player `i` of `world` for the frame meter.
pub fn sample(world: &rugen_sim::World, i: usize) -> Option<Sample> {
    use rugen_cns::state::MoveType;
    use rugen_sim::hit::MoveContact;
    let p = world.players.get(i)?;
    let active = world
        .data
        .get(p.anim_owner)
        .and_then(|d| d.air.get(p.anim.action))
        .and_then(|a| p.anim.frame(a))
        .is_some_and(|f| !f.clsn1.is_empty());
    // (`gethit`: the tick of a hit)
    let struck = p
        .gethit
        .then(|| world.players.iter().find(|o| o.id == p.ghv.playerid))
        .flatten()
        .filter(|o| o.root != p.root)
        .map(|_| Struck {
            guarded: p.ghv.guarded,
            guard: Guard::of(p.ghv.guardflag, p.ghv.attr),
        });
    Some(Sample {
        state_no: p.state_no,
        attacking: p.move_type == MoveType::A,
        hurt: p.move_type == MoveType::H,
        ctrl: p.ctrl,
        active,
        frozen: p.hit_pause_time > 0 || p.pause_bool,
        contact: match p.mctype {
            MoveContact::Hit => Some(Contact::Hit),
            MoveContact::Guarded => Some(Contact::Block),
            MoveContact::None | MoveContact::Reversed => None,
        },
        life: p.life,
        x: p.pos[0] * world.local_scale(i),
        struck,
    })
}

/// Frame data of one move, as measured.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrameData {
    /// The move's state number.
    pub state: i32,
    /// Frames up to and including the first one with a Clsn1 (`None`: no attack box).
    pub startup: Option<u32>,
    /// Frames from the first to the last one with a Clsn1.
    pub active: Option<u32>,
    /// Frames after the last active one until control returns (`None`: cancelled).
    pub recovery: Option<u32>,
    /// Frames the attacker can act before the other fighter, after a hit / a block.
    pub on_hit: Option<i32>,
    pub on_block: Option<i32>,
}

/// The move being measured.
#[derive(Clone, Debug, Default)]
struct Track {
    state: i32,
    /// Move frames so far (frozen ticks do not count); 1 on the first frame.
    t: u32,
    first: Option<u32>,
    last: Option<u32>,
    /// Move frame on which control came back.
    end: Option<u32>,
    /// World frame on which the attacker / the defender could act again.
    free: Option<u32>,
    opp_free: Option<u32>,
    contact: Option<Contact>,
    /// The move hit or was blocked.
    touched: bool,
    /// World frames since the move started (gives up on endless moves).
    age: u32,
}

/// A side switch this many frames before a hit makes it a crossup.
const CROSSUP_FRAMES: u32 = 10;

/// What a fighter's attacks did to the other one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Blows {
    /// Life the last hit took, the last combo and the best one.
    pub hit: i32,
    pub combo: i32,
    pub best: i32,
    /// How the last attack can be guarded.
    pub guard: Option<Guard>,
    /// It met the other fighter right after they switched sides.
    pub crossup: bool,
    /// The combo goes on: the next damage adds to it.
    running: bool,
    /// The last hit is still taking life (it leaves a tick or more after).
    fresh: bool,
    /// Which side of the other fighter this one is on, and since when.
    right: Option<bool>,
    crossed: Option<u32>,
}

impl Blows {
    fn observe(&mut self, frame: u32, me: Sample, opp: Sample, was: Sample) {
        if me.x != opp.x {
            let right = me.x > opp.x;
            if self.right.is_some_and(|r| r != right) {
                self.crossed = Some(frame);
            }
            self.right = Some(right);
        }
        if !opp.hurt && opp.struck.is_none() {
            self.running = false;
        }
        if let Some(s) = opp.struck {
            // in a combo only the first hit can be a crossup
            if !was.hurt {
                self.crossup = !matches!(s.guard, Guard::Throw | Guard::Never)
                    && self
                        .crossed
                        .is_some_and(|f| frame.saturating_sub(f) < CROSSUP_FRAMES);
            }
            self.guard = Some(s.guard);
            self.fresh = true;
        }
        // (LIFE REFILL and a new round give life back: not damage)
        let lost = was.life - opp.life;
        let ours = opp.struck.is_some() || opp.hurt || was.hurt;
        if lost > 0 && ours {
            if !self.running {
                self.combo = 0;
                self.running = true;
            }
            self.hit = if self.fresh { lost } else { self.hit + lost };
            self.fresh = false;
            self.combo += lost;
            self.best = self.best.max(self.combo);
        }
    }

    /// The panel's lines: `DAMAGE 45  COMBO 120  BEST 230`, `GUARD: STANDING`.
    pub fn lines(&self) -> [String; 2] {
        let Some(guard) = self.guard else {
            return [String::new(), String::new()];
        };
        let mut how = tf("training.guard_is", &[("how", &guard.text())]);
        if self.crossup {
            how = format!("{how}  {}", t("training.crossup"));
        }
        [
            tf(
                "training.damage_combo_best",
                &[
                    ("damage", &self.hit),
                    ("combo", &self.combo),
                    ("best", &self.best),
                ],
            ),
            how,
        ]
    }
}

/// Longest a move (and the other fighter's recovery) is followed, in frames.
const TRACK_LIMIT: u32 = 600;

/// Measures one fighter's moves: when it attacks (`MoveType = A`), the
/// frames up to its first attack box, how long it has one, and how long
/// until it has control again; when the move hits or is blocked, who can
/// act first afterwards. Reads the sim, never writes it.
#[derive(Clone, Debug, Default)]
pub struct FrameMeter {
    track: Option<Track>,
    prev: Sample,
    prev_opp: Option<Sample>,
    /// The last move measured (what the panel shows).
    pub last: Option<FrameData>,
    pub blows: Blows,
}

impl FrameMeter {
    /// One simulated tick: `me` attacks, `opp` defends; `frame` is the world frame.
    pub fn observe(&mut self, frame: u32, me: Sample, opp: Sample) {
        let was = self.prev_opp.replace(opp).unwrap_or(opp);
        self.blows.observe(frame, me, opp, was);
        let prev = std::mem::replace(&mut self.prev, me);
        // a new move: the first attack frame, or a cancel into another attack state
        let starts = me.attacking
            && (!prev.attacking
                || (me.state_no != prev.state_no
                    && self.track.as_ref().is_some_and(|t| t.end.is_none())));
        if starts {
            self.finish();
            self.track = Some(Track {
                state: me.state_no,
                ..Default::default()
            });
        }
        let Some(t) = self.track.as_mut() else {
            return;
        };
        t.age += 1;
        if t.end.is_none() {
            if me.hurt {
                // hit out of it: no data
                self.track = None;
                return;
            }
            if !me.frozen || t.t == 0 {
                t.t += 1;
            }
            if me.active && !me.frozen {
                t.first.get_or_insert(t.t);
                t.last = Some(t.t);
            }
            // control back (not on the move's own first frame): it is over;
            // landing and other recovery states without control still count
            if me.ctrl && t.t > 1 {
                t.end = Some(t.t);
                t.free = Some(frame);
            }
        }
        // this move connected (its contact resets with every new state)
        if me.contact.is_some() {
            t.contact = me.contact;
            t.touched = true;
        } else if let Some(s) = opp.struck {
            // through a helper or a projectile: the fighter's own body may
            // have no attack box at all, the move lands when they do
            t.contact = Some(if s.guarded {
                Contact::Block
            } else {
                Contact::Hit
            });
            t.touched = true;
            if t.end.is_none() {
                t.first.get_or_insert(t.t);
                t.last = t.last.max(Some(t.t));
            }
        }
        if t.touched {
            if opp.hurt {
                t.opp_free = None;
            } else if t.opp_free.is_none() && opp.ctrl {
                t.opp_free = Some(frame);
            }
        }
        let opp_done = !t.touched || t.opp_free.is_some();
        if t.end.is_some() && opp_done || t.age > TRACK_LIMIT {
            self.finish();
        }
    }

    /// Publish the move being measured (complete or not).
    fn finish(&mut self) {
        let Some(t) = self.track.take() else {
            return;
        };
        let advantage = match (t.free, t.opp_free) {
            (Some(a), Some(b)) => Some(b as i32 - a as i32),
            _ => None,
        };
        let mut fd = FrameData {
            state: t.state,
            startup: t.first,
            active: t.first.zip(t.last).map(|(f, l)| l - f + 1),
            recovery: t.end.zip(t.last).map(|(e, l)| e.saturating_sub(l + 1)),
            on_hit: None,
            on_block: None,
        };
        // the same move again keeps what the other outcome measured
        if let Some(old) = self.last.as_ref().filter(|o| o.state == t.state) {
            fd.on_hit = old.on_hit;
            fd.on_block = old.on_block;
        }
        match (t.contact, advantage) {
            (Some(Contact::Hit), Some(a)) => fd.on_hit = Some(a),
            (Some(Contact::Block), Some(a)) => fd.on_block = Some(a),
            _ => {}
        }
        self.last = Some(fd);
    }
}

/// One line of the input display: a direction and buttons held together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    /// Numpad notation relative to facing: 6 forward, 4 back, 2 down, 5 neutral.
    pub dir: u8,
    /// A B C X Y Z S held.
    pub buttons: [bool; 7],
    /// Ticks this combination has been held.
    pub frames: u32,
}

impl Held {
    /// What a fighter's input buffer (the one its commands read) holds now.
    pub fn of(b: &rugen_sim::input::InputBuffer) -> Self {
        let (u, d) = (b.ub > 0, b.db > 0);
        let (back, fwd) = (b.bb > 0, b.fb > 0);
        let row = if u {
            6
        } else if d {
            0
        } else {
            3
        };
        let col = if back {
            1
        } else if fwd {
            3
        } else {
            2
        };
        Self {
            dir: row + col,
            buttons: [b.ab, b.btb, b.cb, b.xb, b.yb, b.zb, b.sb].map(|v| v > 0),
            frames: 1,
        }
    }

    fn same(&self, o: &Held) -> bool {
        self.dir == o.dir && self.buttons == o.buttons
    }
}

/// Lines the input display keeps per fighter.
pub const INPUT_LINES: usize = 10;

/// A fighter's recent inputs, newest first; a combination held on extends its line.
#[derive(Clone, Debug, Default)]
pub struct InputLog {
    pub lines: std::collections::VecDeque<Held>,
}

impl InputLog {
    pub fn push(&mut self, h: Held) {
        match self.lines.front_mut() {
            Some(top) if top.same(&h) => top.frames = top.frames.saturating_add(1),
            _ => {
                self.lines.push_front(h);
                self.lines.truncate(INPUT_LINES);
            }
        }
    }
}

/// Live training state of one match.
#[derive(Clone, Debug, Default)]
pub struct Training {
    pub cfg: TrainingCfg,
    /// Frame data of P1's and P2's moves.
    pub meters: [FrameMeter; 2],
    /// Inputs of P1 and P2, as their input buffers saw them.
    pub inputs: [InputLog; 2],
    /// What each player presses for A B C X Y Z S (their own keys or pad).
    pub labels: [[String; 7]; 2],
    /// What P1 presses for START (it ends a recording).
    pub start: String,
    /// The dummy's recordings: P2 inputs with forward as right (see [`mirror`]).
    pub slots: [Vec<u16>; SLOTS],
    pub rec: Rec,
    dummy: DummyMind,
    /// The LESSONS run: they need the dummy as its own settings have it,
    /// not attacking and not played by anyone.
    pub lessons: bool,
}

/// What the recorder is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rec {
    #[default]
    Idle,
    /// P1's controls drive the dummy; its inputs go into the slot.
    Recording,
    /// The slot drives the dummy, frame by frame.
    Playing { at: usize, looping: bool },
}

/// The pause menu's recorder buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Record,
    Play,
    Loop,
}

/// The dummy's memory between ticks (all of it outside the sim).
#[derive(Clone, Debug, Default)]
struct DummyMind {
    /// The other side was attacking last tick.
    threat: bool,
    /// Guard the current attack (BLOCK = RANDOM decides it per attack).
    guard: bool,
    /// AFTER FIRST HIT: hit once, guarding until left alone.
    armed: bool,
    /// Ticks with nothing happening (disarms AFTER FIRST HIT).
    calm: u32,
    /// Hit or guarding last tick (a reversal fires when that ends).
    hurt: bool,
    /// xorshift state for RANDOM (never the sim's random numbers).
    rng: u32,
    /// Ticks it could have attacked since its last one.
    idle: u32,
    /// The button of the attack under way and the ticks left holding it.
    swing: (u8, u32),
    /// The last press did nothing so far: it never stopped being free.
    dud: bool,
    /// Ticks of its intro so far.
    intro: u32,
}

impl DummyMind {
    fn roll(&mut self) -> u32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        self.rng
    }

    /// The button of ATTACK to hold this tick.
    fn attack(&mut self, what: Attack, view: &DummyView) -> Option<u8> {
        if what == Attack::None || view.hurt {
            self.idle = 0;
            self.swing.1 = 0;
            return None;
        }
        if self.swing.1 == 0 {
            // (jumping it is free too: air attacks)
            self.idle += u32::from(view.ctrl);
            self.dud &= view.ctrl;
            let wait = if self.dud && what == Attack::Random {
                ATTACK_RETRY
            } else {
                ATTACK_EVERY
            };
            if self.idle < wait {
                return None;
            }
            self.idle = 0;
            let k = match what {
                Attack::Button(k) => k,
                _ => (self.roll() % 6) as u8,
            };
            self.swing = (k, ATTACK_HOLD);
            self.dud = true;
        }
        self.dud &= view.ctrl;
        self.swing.1 -= 1;
        Some(self.swing.0)
    }
}

/// Ticks of calm after which AFTER FIRST HIT lets the next first hit through.
const CALM_TICKS: u32 = 40;

/// Swap left and right: recordings keep forward as right whichever way the
/// dummy faced, so they play back the same from either side.
pub fn mirror(b: rugen_sim::Buttons) -> rugen_sim::Buttons {
    rugen_sim::Buttons {
        l: b.r,
        r: b.l,
        ..b
    }
}

/// What the dummy's side of the world looks like this tick.
#[derive(Clone, Copy, Debug, Default)]
pub struct DummyView {
    /// The dummy faces right.
    pub facing_right: bool,
    /// P1 (or a helper or projectile of P1) is attacking.
    pub threat: bool,
    /// The attack must be guarded low (`guardflag` L without H) / high (H without L).
    pub low: bool,
    pub high: bool,
    /// The dummy is in a hit or guard state; `hit`: a get-hit state (not guarding).
    pub hurt: bool,
    pub hit: bool,
    pub ctrl: bool,
    /// It is in its intro (some wait there for START).
    pub intro: bool,
}

impl DummyView {
    pub fn of(world: &rugen_sim::World) -> Option<Self> {
        use rugen_cns::state::MoveType;
        use rugen_sim::hit::hf;
        let d = world.players.get(1)?;
        let mut v = DummyView {
            facing_right: d.facing >= 0.0,
            hurt: d.move_type == MoveType::H,
            hit: d.move_type == MoveType::H && d.state_no >= 5000,
            ctrl: d.ctrl,
            intro: world.round.round_state() < 2 && d.asserted(rugen_sim::player::assert::INTRO),
            ..Default::default()
        };
        let mut flags = 0;
        for p in world.players.iter().filter(|p| p.root == 0 && !p.removed) {
            if p.move_type == MoveType::A {
                v.threat = true;
                if let Some(h) = &p.hitdef {
                    flags |= h.guardflag;
                }
            }
        }
        for pr in world.projs.iter().filter(|p| !p.removed) {
            if world.players.get(pr.owner).is_some_and(|o| o.root == 0) {
                v.threat = true;
                flags |= pr.hitdef.guardflag;
            }
        }
        v.low = flags & hf::L != 0 && flags & hf::H == 0;
        v.high = flags & hf::H != 0 && flags & hf::L == 0;
        Some(v)
    }
}

impl Training {
    pub fn new(cfg: TrainingCfg) -> Self {
        Self {
            cfg,
            dummy: DummyMind {
                rng: 0x2545_f491,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    /// After every simulated tick: measure (reads the world only).
    pub fn observe(&mut self, world: &rugen_sim::World) {
        let (Some(a), Some(b)) = (sample(world, 0), sample(world, 1)) else {
            return;
        };
        self.meters[0].observe(world.frame, a, b);
        self.meters[1].observe(world.frame, b, a);
        for (log, p) in self.inputs.iter_mut().zip(&world.players) {
            log.push(Held::of(&p.input));
        }
    }

    /// The inputs the world steps with this tick: P1's own, and the dummy's
    /// (recording, playback, stance and guard, else P2's own). Input only:
    /// the replay records what this returns.
    pub fn inputs_for(
        &mut self,
        live: [rugen_sim::Buttons; 2],
        view: DummyView,
    ) -> [rugen_sim::Buttons; 2] {
        use rugen_sim::Buttons;
        let to_world = |b: Buttons| if view.facing_right { b } else { mirror(b) };
        let slot = self.cfg.slot.min(SLOTS - 1);
        let mind = &mut self.dummy;
        let was_hurt = std::mem::replace(&mut mind.hurt, view.hurt);
        // nobody holds P2's pad: START for it, or the intros that ask for it
        // (the BEYOND JUMP fighters choose their class there) wait half a minute
        if view.intro {
            mind.intro += 1;
            let tap = Buttons {
                s: mind.intro % 6 < 2,
                ..live[1]
            };
            return [live[0], tap];
        }
        mind.intro = 0;
        match self.rec {
            Rec::Recording => {
                // P1's controls play the dummy; P1 stands still
                let buf = &mut self.slots[slot];
                buf.push(to_world(live[0]).bits());
                if buf.len() >= RECORD_FRAMES {
                    self.rec = Rec::Idle;
                }
                return [Buttons::default(), live[0]];
            }
            Rec::Playing { at, looping } => {
                let buf = &self.slots[slot];
                if let Some(&f) = buf.get(at) {
                    self.rec = if at + 1 < buf.len() {
                        Rec::Playing {
                            at: at + 1,
                            looping,
                        }
                    } else if looping {
                        Rec::Playing { at: 0, looping }
                    } else {
                        Rec::Idle
                    };
                    return [live[0], to_world(Buttons::from_bits(f))];
                }
                self.rec = Rec::Idle;
            }
            Rec::Idle => {}
        }
        let control = if self.lessons {
            Control::Dummy
        } else {
            self.cfg.control
        };
        match control {
            Control::Dummy => {}
            Control::Player => return [Buttons::default(), live[0]],
            Control::Cpu => return live,
        }
        // AFTER BLOCK / HIT: the slot as a reversal, once the dummy can act again
        if self.cfg.reversal && was_hurt && !view.hurt && view.ctrl && !self.slots[slot].is_empty()
        {
            self.rec = Rec::Playing {
                at: 1,
                looping: false,
            };
            let f = Buttons::from_bits(self.slots[slot][0]);
            if self.slots[slot].len() == 1 {
                self.rec = Rec::Idle;
            }
            return [live[0], to_world(f)];
        }
        // guard: hold back (and down for a low), per BLOCK
        if view.threat && !mind.threat {
            mind.guard = mind.roll() & 1 == 1;
        }
        mind.threat = view.threat;
        if view.hit {
            mind.armed = true;
        }
        mind.calm = if view.threat || view.hurt {
            0
        } else {
            mind.calm.saturating_add(1)
        };
        if mind.calm > CALM_TICKS {
            mind.armed = false;
        }
        let guard = view.threat
            && match self.cfg.block {
                Block::None => false,
                Block::All => true,
                Block::AfterFirstHit => mind.armed,
                Block::Random => mind.guard,
            };
        let mut b = Buttons::default();
        match self.cfg.stance {
            Stance::Stand => {}
            Stance::Crouch => b.d = true,
            Stance::Jump => b.u = true,
        }
        let what = if self.lessons {
            Attack::None
        } else {
            self.cfg.attack
        };
        if let Some(k) = mind.attack(what, &view)
            && !guard
        {
            b = Buttons::from_bits(b.bits() | 1 << (4 + k));
        }
        if guard {
            b.u = false;
            // back, as seen from the dummy (to_world turns it around when it faces left)
            b.l = true;
            if view.low {
                b.d = true;
            } else if view.high {
                b.d = false;
            }
        }
        let own = Buttons::from_bits(to_world(b).bits() | live[1].bits());
        [live[0], own]
    }

    /// The world edits the settings ask for.
    pub fn edits(&self) -> Edits {
        let cpu = self.cfg.control == Control::Cpu && !self.lessons && self.rec == Rec::Idle;
        Edits {
            no_clock: self.lessons,
            life: self.cfg.life_refill,
            power: self.cfg.power_full,
            immortal: self.cfg.immortal,
            // (the recorder's inputs reach P2 only while the computer lets go)
            cpu: if cpu { self.cfg.cpu.clamp(1, 8) } else { 0 },
            depth: self.cfg.depth,
            free: self.cfg.free,
            brawl: self.cfg.brawl,
        }
    }

    /// A recorder button from the pause menu. False when there is nothing to play.
    pub fn command(&mut self, c: Command) -> bool {
        let slot = self.cfg.slot.min(SLOTS - 1);
        match c {
            Command::Record => {
                self.slots[slot].clear();
                self.rec = Rec::Recording;
            }
            Command::Play | Command::Loop if self.slots[slot].is_empty() => return false,
            Command::Play | Command::Loop => {
                self.rec = Rec::Playing {
                    at: 0,
                    looping: c == Command::Loop,
                };
            }
        }
        true
    }

    /// START during a recording ends it (true: START was used up).
    pub fn stop_recording(&mut self) -> bool {
        if self.rec == Rec::Recording {
            self.rec = Rec::Idle;
            return true;
        }
        false
    }

    /// Recorded frames per slot (the pause menu shows them).
    pub fn slot_frames(&self) -> [usize; SLOTS] {
        std::array::from_fn(|i| self.slots[i].len())
    }

    /// Button names as each player presses them (`J`, a pad's `A`...).
    pub fn set_labels(&mut self, labels: [&crate::keylabel::Labels; 2]) {
        for (out, l) in self.labels.iter_mut().zip(labels) {
            *out = std::array::from_fn(|i| l.text(4 + i));
        }
        self.start = labels[0].start().to_uppercase();
    }
}

/// Pixel text with its left edge (or right edge, `right`) at `x`.
fn text_at(r: &mut Renderer, t: &str, x: f32, y: f32, px: f32, right: bool, color: [f32; 4]) {
    let w = t.chars().count() as f32 * 4.0 * px;
    let cx = if right { x - w / 2.0 } else { x + w / 2.0 };
    crate::play::draw_text(r, t, [cx, y], px, color);
}

/// Where the training overlays sit, in the fight's HUD units.
pub struct Hud<'a> {
    /// Screen units (`0..screen_w`, `0..screen_h`) to drawing coordinates.
    pub at: &'a dyn Fn(f32, f32) -> [f32; 2],
    /// Drawing units per screen unit.
    pub u: f32,
    pub screen_w: f32,
    pub screen_h: f32,
}

const PANEL_BG: [f32; 4] = [0.0, 0.0, 0.0, 0.62];
const INK: [f32; 4] = [1.0, 1.0, 1.0, 0.96];
const DIM: [f32; 4] = [0.75, 0.78, 0.85, 0.9];
const KEYS: [f32; 4] = [1.0, 0.82, 0.3, 1.0];

/// 7x7 arrows: right and down-right; the others are mirrors.
const ARROW_RIGHT: [u8; 7] = [
    0b0001000, 0b0001100, 0b1111110, 0b1111111, 0b1111110, 0b0001100, 0b0001000,
];
const ARROW_DOWN_RIGHT: [u8; 7] = [
    0b0000000, 0b1000000, 0b0100010, 0b0010010, 0b0001010, 0b0000110, 0b0111110,
];

/// Numpad direction `dir` (relative to facing, 5 = neutral: a dot) as a
/// 7x7 pixel arrow with its top left at `(x, y)` (screen units).
fn draw_arrow(r: &mut Renderer, hud: &Hud, dir: u8, x: f32, y: f32, px: f32, c: [f32; 4]) {
    // (bitmap, mirror x, mirror y, transpose)
    let (bits, fx, fy, tr) = match dir {
        6 => (ARROW_RIGHT, false, false, false),
        4 => (ARROW_RIGHT, true, false, false),
        2 => (ARROW_RIGHT, false, false, true),
        8 => (ARROW_RIGHT, false, true, true),
        3 => (ARROW_DOWN_RIGHT, false, false, false),
        1 => (ARROW_DOWN_RIGHT, true, false, false),
        9 => (ARROW_DOWN_RIGHT, false, true, false),
        7 => (ARROW_DOWN_RIGHT, true, true, false),
        _ => {
            let a = (hud.at)(x + 2.0 * px, y + 2.0 * px);
            let b = (hud.at)(x + 5.0 * px, y + 5.0 * px);
            r.rect(a, b, [c[0], c[1], c[2], c[3] * 0.6]);
            return;
        }
    };
    for row in 0..7 {
        for col in 0..7 {
            let (br, bc) = if tr { (col, row) } else { (row, col) };
            if bits[br] & (0b1000000 >> bc) == 0 {
                continue;
            }
            let cx = if fx { 6 - col } else { col } as f32;
            let cy = if fy { 6 - row } else { row } as f32;
            let a = (hud.at)(x + cx * px, y + cy * px);
            let b = (hud.at)(x + (cx + 1.0) * px, y + (cy + 1.0) * px);
            r.rect(a, b, c);
        }
    }
}

impl Training {
    /// The overlays the settings ask for (drawing only).
    pub fn draw(&self, r: &mut Renderer, hud: &Hud) {
        if self.cfg.frame_data {
            self.draw_frame_data(r, hud);
        }
        if self.cfg.inputs {
            self.draw_inputs(r, hud);
        }
        self.draw_recorder(r, hud);
    }

    /// The displays the settings ask for, for a HUD screen.
    pub fn drill(&self) -> crate::hud::Drill {
        crate::hud::Drill {
            recorder: self.recorder(),
            inputs: [0, 1].map(|side| {
                if self.cfg.inputs {
                    self.input_rows(side)
                } else {
                    Vec::new()
                }
            }),
            meters: [0, 1].map(|side| self.cfg.frame_data.then(|| self.meter(side))),
        }
    }

    /// The recorder's line while it runs, and whether it records.
    fn recorder(&self) -> Option<(String, bool)> {
        let slot = self.cfg.slot.min(SLOTS - 1);
        Some(match self.rec {
            Rec::Idle => return None,
            Rec::Recording => (
                tf(
                    "training.rec_slot_secs_key_stops",
                    &[
                        ("slot", &(slot + 1)),
                        (
                            "secs",
                            &format!("{:.1}", self.slots[slot].len() as f32 / 60.0),
                        ),
                        (
                            "key",
                            &if self.start.is_empty() {
                                t("common.start")
                            } else {
                                self.start.as_str()
                            },
                        ),
                    ],
                ),
                true,
            ),
            Rec::Playing { looping, .. } => (
                tf(
                    "training.mode_slot_n",
                    &[
                        (
                            "mode",
                            &t(if looping { "pause.loop" } else { "pause.play" }),
                        ),
                        ("slot", &(slot + 1)),
                    ],
                ),
                false,
            ),
        })
    }

    /// A side's INPUT DISPLAY, newest first: frames held, direction, keys.
    fn input_rows(&self, side: usize) -> Vec<(String, u8, String)> {
        let labels = &self.labels[side];
        let row = |h: &Held| {
            let keys: Vec<&str> = h
                .buttons
                .iter()
                .zip(labels)
                .filter(|(on, _)| **on)
                .map(|(_, l)| l.as_str())
                .collect();
            (format!("{:>3}", h.frames.min(999)), h.dir, keys.join(" "))
        };
        self.inputs[side].lines.iter().map(row).collect()
    }

    /// A side's FRAME DATA: what was measured, and its lines.
    fn meter(&self, side: usize) -> [String; 5] {
        let p = side + 1;
        let [damage, guard] = self.meters[side].blows.lines();
        match &self.meters[side].last {
            Some(fd) => {
                let [moves, contact] = fd.lines();
                let title = tf("training.pn_state_n", &[("p", &p), ("state", &fd.state)]);
                [title, moves, contact, damage, guard]
            }
            None => [
                tf("training.pn_frame_data", &[("p", &p)]),
                t("training.attack_to_measure_a_move").to_string(),
                String::new(),
                damage,
                guard,
            ],
        }
    }

    /// While recording or playing: a tag under the clock.
    fn draw_recorder(&self, r: &mut Renderer, hud: &Hud) {
        let k = (hud.screen_h / 240.0).max(0.5);
        let Some((text, recording)) = self.recorder() else {
            return;
        };
        let color = if recording {
            [1.0, 0.25, 0.25, 1.0]
        } else {
            [0.5, 1.0, 0.6, 1.0]
        };
        let px = k;
        let w = text.chars().count() as f32 * 4.0 * px + 14.0 * k;
        let (top, h) = (50.0 * k, 11.0 * k);
        let x0 = hud.screen_w / 2.0 - w / 2.0;
        r.rect(
            (hud.at)(x0, top),
            (hud.at)(x0 + w, top + h),
            [0.0, 0.0, 0.0, 0.7],
        );
        // the dot: solid while recording, a play mark otherwise
        r.rect(
            (hud.at)(x0 + 4.0 * k, top + 3.0 * k),
            (hud.at)(x0 + 9.0 * k, top + 8.0 * k),
            color,
        );
        let p = (hud.at)(x0 + 12.0 * k, top + 3.0 * k);
        text_at(r, &text, p[0], p[1], px * hud.u, false, color);
    }

    /// INPUT DISPLAY: a column per fighter at the screen edge, newest on top.
    fn draw_inputs(&self, r: &mut Renderer, hud: &Hud) {
        let k = (hud.screen_h / 240.0).max(0.5);
        let px = k;
        let line = 8.5 * k;
        let pad = 3.0 * k;
        // under the combo counter and the frame data panel, above the power bars
        let top = 108.0 * k;
        for side in 0..2 {
            let rows = self.input_rows(side);
            let widest = rows
                .iter()
                .map(|(_, _, keys)| keys.chars().count())
                .max()
                .unwrap_or(0)
                .max(4) as f32;
            // frames, a gap, the arrow cell, a gap, the keys
            let w = (3.0 * 4.0 + 4.0 + 7.0 + 4.0 + widest * 4.0) * px + 2.0 * pad;
            let h = INPUT_LINES as f32 * line + 2.0 * pad;
            let (x0, x1) = if side == 0 {
                (6.0 * k, 6.0 * k + w)
            } else {
                (hud.screen_w - 6.0 * k - w, hud.screen_w - 6.0 * k)
            };
            r.rect((hud.at)(x0, top), (hud.at)(x1, top + h), PANEL_BG);
            for (n, (frames, dir, keys)) in rows.iter().enumerate() {
                let y = top + pad + n as f32 * line;
                // older lines fade
                let fade = 1.0 - n as f32 / (INPUT_LINES as f32 * 1.6);
                let col = |c: [f32; 4]| [c[0], c[1], c[2], c[3] * fade];
                let x = x0 + pad;
                let p = (hud.at)(x, y + px);
                text_at(r, frames, p[0], p[1], px * hud.u, false, col(DIM));
                let ax = x + 16.0 * px;
                draw_arrow(r, hud, *dir, ax, y, px, col(INK));
                let p = (hud.at)(ax + 11.0 * px, y + px);
                text_at(r, keys, p[0], p[1], px * hud.u, false, col(KEYS));
            }
        }
    }

    /// FRAME DATA: a small panel per fighter under the life bars.
    fn draw_frame_data(&self, r: &mut Renderer, hud: &Hud) {
        // pixel size: the same on screen whatever the stage's resolution
        let k = (hud.screen_h / 240.0).max(0.5);
        let px = k;
        // (five lines end above the combo counter)
        let line = 6.4 * k;
        let pad = 3.0 * k;
        for side in 0..2 {
            let lines = self.meter(side);
            let chars = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as f32;
            let w = chars * 4.0 * px + 2.0 * pad;
            let h = 5.0 * line + 2.0 * pad - 2.0 * k;
            let top = 50.0 * k;
            let (x0, x1) = if side == 0 {
                (6.0 * k, 6.0 * k + w)
            } else {
                (hud.screen_w - 6.0 * k - w, hud.screen_w - 6.0 * k)
            };
            r.rect((hud.at)(x0, top), (hud.at)(x1, top + h), PANEL_BG);
            let tx = |r: &mut Renderer, t: &str, row: f32, c: [f32; 4]| {
                let y = top + pad + row * line;
                let p = (hud.at)(if side == 0 { x0 + pad } else { x1 - pad }, y);
                text_at(r, t, p[0], p[1], px * hud.u, side == 1, c);
            };
            tx(r, &lines[0], 0.0, DIM);
            for (n, text) in lines.iter().enumerate().skip(1) {
                tx(r, text, n as f32, INK);
            }
        }
    }
}

/// Signed advantage: `+3`, `-2`, `0`.
fn signed(v: i32) -> String {
    if v > 0 {
        format!("+{v}")
    } else {
        v.to_string()
    }
}

impl FrameData {
    /// The panel's lines: `STARTUP 5  ACTIVE 3  RECOVERY 12`, `HIT +2  BLOCK -4`.
    pub fn lines(&self) -> [String; 2] {
        let n = |v: Option<u32>| v.map_or("-".to_string(), |v| v.to_string());
        let a = |v: Option<i32>| v.map_or("-".to_string(), signed);
        [
            tf(
                "training.startup_active_recovery",
                &[
                    ("startup", &n(self.startup)),
                    ("active", &n(self.active)),
                    ("recovery", &n(self.recovery)),
                ],
            ),
            tf(
                "training.on_hit_on_block",
                &[("hit", &a(self.on_hit)), ("block", &a(self.on_block))],
            ),
        ]
    }
}

#[cfg(test)]
mod edit_tests {
    use super::Edits;

    #[test]
    fn edits_follow_the_recorded_frames() {
        let on = Edits {
            no_clock: true,
            ..Default::default()
        };
        let plan = [(10, on), (25, Edits::default())];
        assert_eq!(Edits::at(&plan, 0), Edits::default());
        assert_eq!(Edits::at(&plan, 10), on);
        assert_eq!(Edits::at(&plan, 24), on);
        assert_eq!(Edits::at(&plan, 25), Edits::default());
        assert_eq!(Edits::at(&[], 99), Edits::default());
    }

    /// LIFE REFILL waits for the combo to end; POWER fills every step.
    #[test]
    fn refills_wait_for_the_combo() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/mugen-1.1b1");
        let kfm = root.join("chars/kfm/kfm.def");
        if !kfm.exists() {
            return;
        }
        let spec = rugen_sim::headless::MatchSpec {
            life: None,
            p1: &kfm,
            p2: &kfm,
            stage: None,
            data_dir: &root.join("data"),
            motif: &root.join("data/system.def"),
            zoom: (1.0, 1.0),
            movement: Default::default(),
            round_time: None,
            ai: [0, 0],
            fighter_size: Default::default(),
            seed: rugen_sim::headless::LEGACY_SEED,
        };
        let mut w = rugen_sim::headless::build_world(&spec).expect("KFM world");
        while w.round.round_state() != 2 {
            w.step(&[rugen_sim::Buttons::default(); 2]);
        }
        let both = Edits {
            life: true,
            power: true,
            ..Default::default()
        };
        w.players[1].life = 100;
        w.players[1].move_type = rugen_cns::state::MoveType::H;
        both.apply(&mut w);
        assert_eq!(w.players[1].life, 100, "still in the combo");
        assert_eq!(w.players[0].power, w.players[0].power_max);
        w.players[1].move_type = rugen_cns::state::MoveType::I;
        both.apply(&mut w);
        assert_eq!(
            w.players[1].life, w.players[1].life_max,
            "combo over: refilled"
        );
        // off: nothing changes
        w.players[0].power = 0;
        Edits::default().apply(&mut w);
        assert_eq!(w.players[0].power, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(mode: Option<crate::game::Mode>) -> crate::play::FightSetup {
        crate::play::FightSetup {
            sim: Default::default(),
            life: None,
            p1: "a.def".into(),
            p2: "b.def".into(),
            stage: None,
            ai: [0, 0],
            net: None,
            tutorial: false,
            ids: Default::default(),
            mode,
            fighter_size: None,
            arena_ai: None,
            round_time: None,
            teams: None,
            run: None,
            seed: None,
        }
    }

    /// Hitboxes and the other tools exist in TRAINING only.
    #[test]
    fn only_training_matches_get_the_lab() {
        use crate::game::Mode;
        assert!(applies(&setup(Some(Mode::Training))));
        for m in [
            None,
            Some(Mode::Versus),
            Some(Mode::Arcade),
            Some(Mode::Arena),
        ] {
            assert!(!applies(&setup(m)), "{m:?}");
        }
        let mut s = setup(Some(Mode::Training));
        s.tutorial = true;
        assert!(!applies(&s), "a tutorial");
        let mut s = setup(Some(Mode::Training));
        s.net = Some(crate::play::NetMode::SyncTest);
        assert!(!applies(&s), "any net session");
    }

    fn idle() -> Sample {
        Sample {
            ctrl: true,
            ..Default::default()
        }
    }

    fn attack(active: bool) -> Sample {
        Sample {
            state_no: 200,
            attacking: true,
            active,
            ..Default::default()
        }
    }

    /// Feed `me` / `opp` pairs from world frame `from`; returns the next frame.
    fn feed(m: &mut FrameMeter, from: u32, seq: &[(Sample, Sample)]) -> u32 {
        for (k, (a, b)) in seq.iter().enumerate() {
            m.observe(from + k as u32, *a, *b);
        }
        from + seq.len() as u32
    }

    /// A whiffed jab: two frames of startup, two active, five of recovery.
    #[test]
    fn a_whiff_gives_startup_active_recovery() {
        let mut m = FrameMeter::default();
        let mut seq = vec![(idle(), idle())];
        seq.push((attack(false), idle()));
        seq.push((attack(false), idle()));
        seq.push((attack(true), idle()));
        seq.push((attack(true), idle()));
        seq.extend(std::iter::repeat_n((attack(false), idle()), 5));
        seq.push((idle(), idle()));
        feed(&mut m, 100, &seq);
        let fd = m.last.clone().expect("measured");
        assert_eq!(fd.state, 200);
        assert_eq!(
            (fd.startup, fd.active, fd.recovery),
            (Some(3), Some(2), Some(5))
        );
        assert_eq!((fd.on_hit, fd.on_block), (None, None), "it touched nothing");
        assert_eq!(fd.lines()[0], "STARTUP 3  ACTIVE 2  RECOVERY 5");
        assert_eq!(fd.lines()[1], "ON HIT -  ON BLOCK -");
    }

    /// A hit: hit pause frames are not move frames, and the advantage is
    /// how much sooner the attacker acts than the defender.
    #[test]
    fn a_hit_and_a_block_give_the_advantage() {
        let mut m = FrameMeter::default();
        let hit = |active, frozen| Sample {
            contact: Some(Contact::Hit),
            frozen,
            ..attack(active)
        };
        let hurt = Sample {
            hurt: true,
            ..Default::default()
        };
        let mut seq = vec![(idle(), idle()), (attack(false), idle())];
        seq.push((attack(false), idle()));
        seq.push((hit(true, false), hurt));
        seq.extend(std::iter::repeat_n((hit(true, true), hurt), 4));
        seq.push((hit(true, false), hurt));
        seq.extend(std::iter::repeat_n((hit(false, false), hurt), 6));
        // the attacker acts again; the defender 3 frames later
        seq.push((idle(), hurt));
        seq.push((idle(), hurt));
        seq.push((idle(), hurt));
        seq.push((idle(), idle()));
        let next = feed(&mut m, 0, &seq);
        let fd = m.last.clone().expect("measured");
        assert_eq!(
            (fd.startup, fd.active, fd.recovery),
            (Some(3), Some(2), Some(6))
        );
        assert_eq!(fd.on_hit, Some(3));
        assert_eq!(fd.lines()[1], "ON HIT +3  ON BLOCK -");
        // the same move blocked: the defender acts 2 frames first; the hit stays
        let block = |active| Sample {
            contact: Some(Contact::Block),
            ..attack(active)
        };
        let guard = Sample {
            hurt: true,
            ..Default::default()
        };
        let mut seq = vec![(attack(false), idle()), (attack(false), idle())];
        seq.push((block(true), guard));
        seq.push((block(false), guard));
        seq.push((block(false), idle()));
        seq.push((block(false), idle()));
        seq.push((idle(), idle()));
        feed(&mut m, next, &seq);
        let fd = m.last.clone().expect("measured");
        assert_eq!(fd.on_block, Some(-2));
        assert_eq!(fd.on_hit, Some(3), "kept from the hit");
        assert_eq!(fd.lines()[1], "ON HIT +3  ON BLOCK -2");
    }

    /// A blow from a helper or a projectile: the attacker's own body shows
    /// neither an attack box nor a contact.
    #[test]
    fn a_helper_hits_for_the_move() {
        let mut m = FrameMeter::default();
        let struck = Sample {
            hurt: true,
            struck: Some(Struck {
                guarded: false,
                guard: Guard::Mid,
            }),
            ..Default::default()
        };
        let hurt = Sample {
            hurt: true,
            ..Default::default()
        };
        let mut seq = vec![(idle(), idle())];
        seq.extend(std::iter::repeat_n((attack(false), idle()), 3));
        seq.push((attack(false), struck));
        seq.extend(std::iter::repeat_n((attack(false), hurt), 4));
        seq.push((idle(), hurt));
        seq.push((idle(), hurt));
        seq.push((idle(), idle()));
        feed(&mut m, 0, &seq);
        let fd = m.last.clone().expect("measured");
        assert_eq!(
            (fd.startup, fd.active, fd.recovery),
            (Some(4), Some(1), Some(4))
        );
        assert_eq!(fd.on_hit, Some(2));
    }

    /// Damage per hit, per combo and the best combo; how it is guarded.
    #[test]
    fn blows_add_up_and_say_how_they_are_guarded() {
        let mut m = FrameMeter::default();
        let struck = |life, guard| Sample {
            hurt: true,
            life,
            struck: Some(Struck {
                guarded: false,
                guard,
            }),
            ..Default::default()
        };
        let at = |life, hurt| Sample {
            hurt,
            life,
            ctrl: !hurt,
            ..Default::default()
        };
        let me = idle();
        assert_eq!(m.blows.lines(), [String::new(), String::new()]);
        let next = feed(
            &mut m,
            0,
            &[
                (me, at(1000, false)),
                (me, struck(1000, Guard::Mid)),
                // the life leaves a tick later
                (me, at(950, true)),
                (me, struck(950, Guard::Low)),
                (me, at(920, true)),
                (me, at(920, false)),
                // LIFE REFILL
                (me, at(1000, false)),
            ],
        );
        let b = &m.blows;
        assert_eq!((b.hit, b.combo, b.best), (30, 80, 80));
        assert_eq!(b.guard, Some(Guard::Low));
        feed(
            &mut m,
            next,
            &[
                (me, struck(1000, Guard::Throw)),
                (me, at(940, true)),
                (me, at(940, false)),
            ],
        );
        let b = &m.blows;
        assert_eq!((b.hit, b.combo, b.best), (60, 60, 80), "a new combo");
        assert_eq!(b.lines()[0], "DAMAGE 60  COMBO 60  BEST 80");
        assert_eq!(b.lines()[1], "GUARD: NONE (THROW)");
    }

    #[test]
    fn a_hit_right_after_a_side_switch_is_a_crossup() {
        let me = |x| Sample { x, ..idle() };
        let struck = Sample {
            hurt: true,
            struck: Some(Struck {
                guarded: true,
                guard: Guard::Mid,
            }),
            ..Default::default()
        };
        for (wait, crossup) in [(3, true), (20, false)] {
            let mut m = FrameMeter::default();
            let mut seq = vec![(me(-5.0), idle())];
            seq.extend(std::iter::repeat_n((me(5.0), idle()), wait));
            seq.push((me(5.0), struck));
            feed(&mut m, 0, &seq);
            assert_eq!(m.blows.crossup, crossup, "{wait} frames after");
        }
    }

    /// Real fighters, one move at a time, on hit and guarded; then the other
    /// side answers the guarded ones on its first free frame, to see whether
    /// the measured advantage is what happens. The ids in `WUGEN_FIGHTERS`
    /// (commas) from the game folder `WUGEN_ROOT`.
    #[test]
    #[ignore = "needs fighters: WUGEN_ROOT=dir WUGEN_FIGHTERS=Goku,Ken"]
    fn measure_real_fighters() {
        use rugen_sim::Buttons;
        let root = std::env::var("WUGEN_ROOT").unwrap();
        let lib = rugen_content::Library::discover(Some(std::path::Path::new(&root)));
        let data = lib.data_dir();
        let motif = lib.motif_dir().join("system.def");
        for name in std::env::var("WUGEN_FIGHTERS").unwrap().split(',') {
            let (dir, m) = lib.prepare_char(&lib.find_char(name).unwrap()).unwrap();
            let def = m.def_path(&dir);
            let spec = rugen_sim::headless::MatchSpec {
                life: None,
                p1: &def,
                p2: &def,
                stage: None,
                data_dir: &data,
                motif: &motif,
                zoom: (1.0, 1.0),
                movement: Default::default(),
                round_time: None,
                ai: [0, 0],
                fighter_size: Default::default(),
                seed: 7,
            };
            let mut w = match rugen_sim::headless::build_world(&spec) {
                Ok(w) => w,
                Err(e) => {
                    println!("{name}: {e}");
                    continue;
                }
            };
            for _ in 0..3000 {
                w.step(&[Buttons::default(); 2]);
                if w.round.round_state() == 2 && w.players[0].ctrl && w.players[1].ctrl {
                    break;
                }
            }
            let gap = 34.0 / w.local_scale(0);
            w.players[0].pos[0] = -gap / 2.0;
            w.players[1].pos[0] = gap / 2.0;
            let press = |k: u32| Buttons::from_bits(1 << (4 + k));
            let down = Buttons {
                d: true,
                ..Default::default()
            };
            // one move of P1; `answer`: what P2 presses as soon as it can act
            let run = |k: u32, low: bool, block: bool, answer: Option<u32>| {
                let mut w = w.clone();
                let mut t = Training::new(TrainingCfg {
                    block: if block { Block::All } else { Block::None },
                    ..Default::default()
                });
                let mut hurt = false;
                let mut punished = None;
                let mut body = false;
                for f in 0..260u32 {
                    let mut b = [Buttons::default(); 2];
                    if low && f < 14 {
                        b[0] = down;
                    }
                    if (8..11).contains(&f) {
                        b[0] = Buttons::from_bits(b[0].bits() | press(k).bits());
                    }
                    let v = DummyView::of(&w).unwrap();
                    let mut b = t.inputs_for(b, v);
                    if let Some(a) = answer {
                        hurt |= v.hurt;
                        if hurt && !v.hurt && v.ctrl {
                            b[1] = press(a);
                        }
                    }
                    let busy = !w.players[0].ctrl;
                    w.step(&b);
                    t.observe(&w);
                    let me = sample(&w, 0).unwrap();
                    body |= me.contact.is_some();
                    // (the first blow back: later ones find it hurt anyway)
                    if punished.is_none() && me.struck.is_some() {
                        punished = Some(busy);
                    }
                }
                (t.meters[0].clone(), punished == Some(true), body)
            };
            let mut moves = Vec::new();
            for low in [false, true] {
                for k in 0..6 {
                    let (hit, _, body) = run(k, low, false, None);
                    let (block, ..) = run(k, low, true, None);
                    let Some(fd) = hit.last else { continue };
                    let on_block = block.last.and_then(|l| l.on_block);
                    moves.push((k, low, fd, on_block, hit.blows, body));
                }
            }
            // its fastest standing button that hits
            let fast = moves
                .iter()
                .filter(|m| !m.1 && m.2.on_hit.is_some())
                .min_by_key(|m| m.2.startup.unwrap_or(99))
                .map(|m| (m.0, m.2.startup.unwrap_or(99) as i32));
            for (k, low, fd, on_block, blows, body) in &moves {
                let answer = fast.zip(*on_block).map(|((a, s), adv)| {
                    let (_, hit, _) = run(*k, *low, true, Some(a));
                    format!("resposta {s} margem {} punido {hit}", -adv - s)
                });
                println!(
                    "MOVE {name} {}{} s{} {} | hit {:?} block {on_block:?} | dano {} combo {} {:?} corpo {body} | {}",
                    if *low { "2" } else { "5" },
                    ["A", "B", "C", "X", "Y", "Z"][*k as usize],
                    fd.state,
                    fd.lines()[0],
                    fd.on_hit,
                    blows.hit,
                    blows.combo,
                    blows.guard,
                    answer.unwrap_or_default(),
                );
            }
        }
    }

    /// Hit out of a move: nothing to show; a cancel shows the first move cut short.
    #[test]
    fn interrupted_moves() {
        let mut m = FrameMeter::default();
        let hurt = Sample {
            hurt: true,
            ..Default::default()
        };
        feed(
            &mut m,
            0,
            &[
                (idle(), idle()),
                (attack(false), idle()),
                (hurt, idle()),
                (hurt, idle()),
            ],
        );
        assert_eq!(m.last, None);
        let special = Sample {
            state_no: 1000,
            ..attack(false)
        };
        feed(
            &mut m,
            10,
            &[
                (idle(), idle()),
                (attack(true), idle()),
                (attack(false), idle()),
                (special, idle()),
            ],
        );
        let fd = m.last.clone().expect("the cancelled jab");
        assert_eq!(fd.state, 200);
        assert_eq!(
            (fd.startup, fd.active, fd.recovery),
            (Some(1), Some(1), None)
        );
    }

    /// The input display reads the sim's input buffer: directions relative
    /// to facing in numpad notation, a held combination extends its line.
    #[test]
    fn inputs_come_from_the_buffer_and_merge_while_held() {
        use rugen_sim::input::InputBuffer;
        let mut buf = InputBuffer::default();
        let mut log = InputLog::default();
        let tick = |buf: &mut InputBuffer, log: &mut InputLog, d: bool, f: bool, a: bool| {
            buf.update(
                false, d, false, f, a, false, false, false, false, false, false,
            );
            log.push(Held::of(buf));
        };
        for _ in 0..3 {
            tick(&mut buf, &mut log, false, false, false);
        }
        tick(&mut buf, &mut log, true, false, false);
        tick(&mut buf, &mut log, true, true, false);
        tick(&mut buf, &mut log, false, true, true);
        tick(&mut buf, &mut log, false, true, true);
        let got: Vec<(u8, bool, u32)> = log
            .lines
            .iter()
            .map(|h| (h.dir, h.buttons[0], h.frames))
            .collect();
        assert_eq!(
            got,
            vec![(6, true, 2), (3, false, 1), (2, false, 1), (5, false, 3)],
            "newest first: 6+A held 2, 3, 2, neutral 3"
        );
        for _ in 0..40 {
            tick(&mut buf, &mut log, true, false, false);
            tick(&mut buf, &mut log, false, false, false);
        }
        assert_eq!(log.lines.len(), INPUT_LINES, "a fixed number of lines");
    }

    fn press(f: impl Fn(&mut rugen_sim::Buttons)) -> rugen_sim::Buttons {
        let mut b = rugen_sim::Buttons::default();
        f(&mut b);
        b
    }

    fn view(facing_right: bool) -> DummyView {
        DummyView {
            facing_right,
            ctrl: true,
            ..Default::default()
        }
    }

    /// RECORD takes P1's controls for the dummy (P1 stands still), stores
    /// them with forward as right, and PLAY gives them back frame for frame,
    /// turned around when the dummy faces the other way.
    #[test]
    fn record_then_play_and_loop() {
        let mut t = Training::new(TrainingCfg::default());
        let none = rugen_sim::Buttons::default();
        assert!(!t.command(Command::Play), "nothing recorded yet");
        assert!(t.command(Command::Record));
        let left = press(|b| b.l = true);
        let punch = press(|b| b.a = true);
        // the dummy faces left: P1 walking left walks it forward
        let out = t.inputs_for([left, none], view(false));
        assert_eq!(out, [none, left], "P1 still, the dummy moves");
        t.inputs_for([punch, none], view(false));
        assert!(t.stop_recording());
        assert!(!t.stop_recording(), "only once");
        assert_eq!(t.slots[0].len(), 2);
        assert_eq!(
            rugen_sim::Buttons::from_bits(t.slots[0][0]),
            press(|b| b.r = true),
            "stored as forward"
        );
        // played facing right: forward is right
        assert!(t.command(Command::Play));
        let out = t.inputs_for([none, none], view(true));
        assert_eq!(out[1], press(|b| b.r = true));
        assert_eq!(t.inputs_for([none, none], view(true))[1], punch);
        assert_eq!(t.rec, Rec::Idle, "PLAY stops at the end");
        assert_eq!(t.inputs_for([none, none], view(true))[1], none);
        // LOOP starts over
        assert!(t.command(Command::Loop));
        for _ in 0..5 {
            t.inputs_for([none, none], view(true));
        }
        assert!(matches!(t.rec, Rec::Playing { looping: true, .. }));
        // a recording stops by itself after 10 s
        t.cfg.slot = 2;
        assert!(t.command(Command::Record));
        for _ in 0..RECORD_FRAMES + 30 {
            t.inputs_for([left, none], view(true));
        }
        assert_eq!(t.slots[2].len(), RECORD_FRAMES);
        assert_eq!(t.rec, Rec::Idle);
        assert_eq!(t.slot_frames(), [2, 0, RECORD_FRAMES]);
    }

    /// BLOCK: none, all (back, down for a low), after the first hit.
    #[test]
    fn the_dummy_guards_as_set() {
        let none = rugen_sim::Buttons::default();
        let threat = |facing_right: bool| DummyView {
            threat: true,
            ..view(facing_right)
        };
        let mut t = Training::new(TrainingCfg::default());
        assert_eq!(t.inputs_for([none, none], threat(true))[1], none, "NONE");
        t.cfg.block = Block::All;
        assert_eq!(
            t.inputs_for([none, none], threat(true))[1],
            press(|b| b.l = true),
            "back is left when facing right"
        );
        assert_eq!(
            t.inputs_for([none, none], threat(false))[1],
            press(|b| b.r = true)
        );
        let low = DummyView {
            low: true,
            ..threat(true)
        };
        assert_eq!(
            t.inputs_for([none, none], low)[1],
            press(|b| {
                b.l = true;
                b.d = true
            })
        );
        assert_eq!(t.inputs_for([none, none], view(true))[1], none, "no attack");
        // crouching: down held, guard crouching unless the attack is an overhead
        t.cfg.stance = Stance::Crouch;
        assert_eq!(
            t.inputs_for([none, none], view(true))[1],
            press(|b| b.d = true)
        );
        let high = DummyView {
            high: true,
            ..threat(true)
        };
        assert_eq!(t.inputs_for([none, none], high)[1], press(|b| b.l = true));
        // AFTER FIRST HIT: the first attack lands, then it guards
        let mut t = Training::new(TrainingCfg {
            block: Block::AfterFirstHit,
            ..Default::default()
        });
        assert_eq!(t.inputs_for([none, none], threat(true))[1], none);
        let hit = DummyView {
            hurt: true,
            hit: true,
            ctrl: false,
            ..threat(true)
        };
        t.inputs_for([none, none], hit);
        assert_eq!(
            t.inputs_for([none, none], threat(true))[1],
            press(|b| b.l = true)
        );
        // left alone a while: the next first hit lands again
        for _ in 0..CALM_TICKS + 2 {
            t.inputs_for([none, none], view(true));
        }
        assert_eq!(t.inputs_for([none, none], threat(true))[1], none);
    }

    /// P2 presses START through its intro, whoever plays it.
    #[test]
    fn the_dummy_gets_out_of_its_intro() {
        let none = rugen_sim::Buttons::default();
        let intro = DummyView {
            intro: true,
            ..view(true)
        };
        for control in [Control::Dummy, Control::Player, Control::Cpu] {
            let mut t = Training::new(TrainingCfg {
                control,
                ..Default::default()
            });
            let own = press(|b| b.a = true);
            let taps: Vec<_> = (0..12).map(|_| t.inputs_for([own, none], intro)).collect();
            assert!(taps.iter().all(|b| b[0] == own), "P1 keeps its own");
            // pressed and let go, again and again
            let edges = taps.windows(2).filter(|w| !w[0][1].s && w[1][1].s).count();
            assert!(edges >= 2, "{edges}");
            assert!(
                !t.inputs_for([none, none], view(true))[1].s,
                "not in the fight"
            );
        }
    }

    #[test]
    fn the_dummy_attacks_now_and_then() {
        let none = rugen_sim::Buttons::default();
        let free = DummyView {
            ctrl: true,
            ..view(true)
        };
        let mut t = Training::new(TrainingCfg {
            attack: Attack::Button(3),
            stance: Stance::Jump,
            ..Default::default()
        });
        let held: Vec<bool> = (0..130)
            .map(|_| {
                let b = t.inputs_for([none, none], free)[1];
                assert!(b.u, "it keeps jumping");
                b.x
            })
            .collect();
        assert_eq!(held.iter().filter(|x| **x).count() as u32, 3 * ATTACK_HOLD);
        // RANDOM tries again at once while its buttons do nothing
        let presses = |answers: bool| {
            let mut t = Training::new(TrainingCfg {
                attack: Attack::Random,
                ..Default::default()
            });
            let (mut n, mut last) = (0, false);
            for _ in 0..200 {
                let view = DummyView {
                    ctrl: !(answers && last),
                    ..free
                };
                let now = t.inputs_for([none, none], view)[1] != none;
                n += u32::from(now && !last);
                last = now;
            }
            n
        };
        assert!(presses(false) > 12 && presses(true) < 6);
        // it guards rather than attacks, and does neither in the LESSONS
        t.cfg.block = Block::All;
        let threat = DummyView {
            threat: true,
            ..free
        };
        assert!((0..100).all(|_| !t.inputs_for([none, none], threat)[1].x));
        t.lessons = true;
        assert!((0..100).all(|_| !t.inputs_for([none, none], free)[1].x));
    }

    /// CONTROL: P1's controls play P2, or the computer does.
    #[test]
    fn p2_is_played_by_whoever_is_chosen() {
        let none = rugen_sim::Buttons::default();
        let own = press(|b| b.a = true);
        let mut t = Training::new(TrainingCfg::default());
        let ids = |t: &Training| -> Vec<String> {
            let rows = t.cfg.dummy_json();
            let rows = rows.as_array().unwrap().iter();
            rows.map(|r| r["id"].as_str().unwrap().to_string())
                .collect()
        };
        assert!(t.cfg.action("tr:control:1"));
        assert_eq!(t.inputs_for([own, none], view(true)), [none, own]);
        assert_eq!(ids(&t), ["control", "immortal", "slot"]);
        assert_eq!(t.edits().cpu, 0);
        assert!(t.cfg.action("tr:control:1"));
        assert_eq!(t.inputs_for([own, none], view(true)), [own, none]);
        assert_eq!(ids(&t), ["control", "cpu", "immortal", "slot"]);
        assert!(t.cfg.action("pick:cpu:8"));
        assert_eq!(t.edits().cpu, 8);
        t.rec = Rec::Recording;
        assert_eq!(t.edits().cpu, 0, "the recorder drives it");
        t.rec = Rec::Idle;
        t.lessons = true;
        assert_eq!(t.edits().cpu, 0);
        assert_eq!(t.inputs_for([own, none], view(true)), [own, none]);
    }

    /// AFTER BLOCK / HIT = REVERSAL SLOT: the slot plays the tick the dummy
    /// can act again.
    #[test]
    fn a_reversal_plays_when_the_dummy_recovers() {
        let none = rugen_sim::Buttons::default();
        let mut t = Training::new(TrainingCfg {
            reversal: true,
            ..Default::default()
        });
        let up = press(|b| b.u = true);
        t.slots[0] = vec![up.bits(), up.bits()];
        let hurt = DummyView {
            hurt: true,
            ctrl: false,
            ..view(true)
        };
        assert_eq!(t.inputs_for([none, none], hurt)[1], none);
        assert_eq!(t.inputs_for([none, none], view(true))[1], up, "recovered");
        assert_eq!(t.inputs_for([none, none], view(true))[1], up);
        assert_eq!(t.rec, Rec::Idle);
        assert_eq!(t.inputs_for([none, none], view(true))[1], none);
    }

    #[test]
    fn rows_step_cycle_and_pick() {
        let mut c = TrainingCfg::default();
        assert!(!c.hitboxes, "off until asked for");
        assert!(c.action("tr:hitboxes:1"));
        assert!(c.hitboxes);
        assert!(c.action("tr:hitboxes:1"));
        assert!(!c.hitboxes, "cycles");
        assert!(c.action("tr:hitboxes:-1"));
        assert!(c.hitboxes, "and backwards");
        assert!(c.action("pick:hitboxes:OFF"));
        assert!(!c.hitboxes);
        assert!(!c.action("tr:nothing:1"));
        assert!(!c.action("pick:hitboxes:MAYBE"));
        let rows = c.display_json();
        assert_eq!(rows[0]["id"], "hitboxes");
        assert_eq!(rows[0]["sel"], 0);
        assert_eq!(rows[0]["right"], "tr:hitboxes:1");
    }
}
