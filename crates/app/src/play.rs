//! The match screen: runs a [`World`] (locally or through rollback netplay),
//! draws players, explods, projectiles, the stage and the fight.def HUD.
//!
//! Player keys come from `rugen.toml` (see [`crate::config`]); gamepads work
//! out of the box. Debug keys: Space pause, `.` step, F2 boxes, F1 debug
//! (TRAINING: F1 hitboxes), +/- zoom.

use rugen_proto::MachineSummary;
use rugen_sim::scale::FighterSize;
use rugen_sim::team::TeamMode;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use anyhow::Context;
use rugen_audio::{Audio, BankId, SoundKey};
use rugen_formats::sff::Pixels;
use rugen_net::{Netplay, Options as NetOptions};
use rugen_render::{Blend, Camera, Draw, PaletteId, Renderer, TextureId, Tint};
use rugen_sim::explod::{AnimSrc, PosType, Trans};
use rugen_sim::fx::PalFxOut;
use rugen_sim::world::Event;
use rugen_sim::{Buttons, CharData, World};
use winit::keyboard::{Key, NamedKey};

use crate::config::Config;
use crate::lang::{t, tf};

/// How the match is driven.
#[derive(Clone, Debug)]
pub enum NetMode {
    /// Online: our UDP port, the peer, and which side we play (0 = P1, 1 = P2).
    P2P {
        port: u16,
        remote: SocketAddr,
        side: usize,
    },
    /// Online through a `rugen-server` relay session: every datagram goes
    /// through the server (nobody learns the other player's address).
    /// `server` is the base URL, `ticket` comes from the lobby.
    Relay {
        server: String,
        ticket: rugen_net::online::SessionTicket,
        /// Skip the UDP probe and relay over the WebSocket.
        websocket_only: bool,
    },
    /// Local two-player game that rolls back every frame to prove determinism.
    SyncTest,
    /// Watching an online match from the server's input log (a live match,
    /// even mid-match): simulated locally like the players did, with the
    /// online rules (camera, bundled fight.def, the room's rounds).
    Stream(crate::watch::Feed),
}

/// Rules the LAN host sends in the handshake (`HandshakeRules::Send`): the
/// simulation settings that are not part of the match setup, so two players
/// with different `[game]` options still simulate the same match.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LanRules {
    pub fighter_size: FighterSize,
    pub movement: rugen_sim::world::Movement,
    /// The match seed (LAN protocol 3); a protocol 2 host sends none.
    pub seed: Option<u64>,
    /// The LIFE setting (LAN protocol 4; <= 0: each fighter's own); an
    /// older host sends none.
    pub life: Option<i32>,
    /// The host's camera limits, in hundredths (LAN protocol 5): the camera
    /// is part of the simulation. An older host sends none.
    pub zoom: Option<[u16; 2]>,
    /// Every fighter starts in its first colour (LAN protocol 7,
    /// [`SimRules::colours`]); an older host sends nothing.
    pub colours: bool,
    /// Helpers use their root's power (LAN protocol 9,
    /// [`CombatRules::root_power`]); an older host sends nothing.
    pub root_power: bool,
    /// START ends a presentation (LAN protocol 10, [`SimRules::skip`]).
    pub skip: bool,
    /// The colour the host chose for its fighter (LAN protocol 8), 0: none.
    pub colour: u8,
}

/// `[camera]` as a match rule: `zoom_out`, `zoom_in` in hundredths.
pub fn camera_rule(c: &crate::config::CameraCfg) -> [u16; 2] {
    [c.zoom_out, c.zoom_in].map(|z| libm::roundf(z.clamp(0.2, 2.0) * 100.0) as u16)
}

/// The camera limits of a LAN match: the host's when both know the rule,
/// else the fixed online ones.
pub(crate) fn lan_zoom(
    side: usize,
    peer_protocol: Option<u32>,
    mine: [u16; 2],
    agreed: Option<&LanRules>,
) -> (f32, f32) {
    let rule = if side == 0 {
        peer_protocol
            .is_some_and(|v| v >= rugen_net::LAN_PROTOCOL_ZOOM)
            .then_some(mine)
    } else {
        agreed.and_then(|r| r.zoom)
    };
    rule.map_or(rugen_sim::headless::ONLINE_ZOOM, |[o, i]| {
        (f32::from(o) / 100.0, f32::from(i) / 100.0)
    })
}

/// Does a LAN match play [`SimRules::colours`]? When both know the rule.
pub(crate) fn lan_colours(
    side: usize,
    peer_protocol: Option<u32>,
    agreed: Option<&LanRules>,
) -> bool {
    if side == 0 {
        peer_protocol.is_some_and(|v| v >= rugen_net::LAN_PROTOCOL_COLOURS)
    } else {
        agreed.is_some_and(|r| r.colours)
    }
}

/// Does a LAN match play [`CombatRules::root_power`]? When both know the rule.
pub(crate) fn lan_root_power(
    side: usize,
    peer_protocol: Option<u32>,
    agreed: Option<&LanRules>,
) -> bool {
    if side == 0 {
        peer_protocol.is_some_and(|v| v >= rugen_net::LAN_PROTOCOL_POWER)
    } else {
        agreed.is_some_and(|r| r.root_power)
    }
}

/// Does START end a presentation in a LAN match? When both know the rule.
pub(crate) fn lan_skip(side: usize, peer_protocol: Option<u32>, agreed: Option<&LanRules>) -> bool {
    if side == 0 {
        peer_protocol.is_some_and(|v| v >= rugen_net::LAN_PROTOCOL_SKIP)
    } else {
        agreed.is_some_and(|r| r.skip)
    }
}

impl LanRules {
    /// `fighter_size=normal;air_jumps=1;air_dash=0;fast_fall=1;seed=123`
    /// (no spaces). Protocol 2 peers skip the `seed` they do not know.
    pub fn encode(&self) -> String {
        let m = &self.movement;
        let mut s = format!(
            "fighter_size={};air_jumps={};air_dash={};fast_fall={}",
            self.fighter_size.as_str(),
            m.air_jumps,
            u8::from(m.air_dash),
            u8::from(m.fast_fall)
        );
        if let Some(seed) = self.seed {
            s.push_str(&format!(";seed={seed}"));
        }
        if let Some(life) = self.life {
            s.push_str(&format!(";life={life}"));
        }
        if let Some([o, i]) = self.zoom {
            s.push_str(&format!(";zoom={o}-{i}"));
        }
        if self.colours {
            s.push_str(";colours=1");
        }
        if self.root_power {
            s.push_str(";root_power=1");
        }
        if self.skip {
            s.push_str(";skip=1");
        }
        if self.colour > 0 {
            s.push_str(&format!(";colour={}", self.colour));
        }
        s
    }

    /// `None` unless every field is there (0.6.1 hosts send the size only).
    pub fn decode(s: &str) -> Option<Self> {
        let (mut size, mut jumps, mut dash, mut fall) = (None, None, None, None);
        let mut seed = None;
        let mut life = None;
        let mut zoom = None;
        let mut colours = false;
        let mut root_power = false;
        let mut skip = false;
        let mut colour = 0;
        for kv in s.split(';') {
            let (k, v) = kv.split_once('=')?;
            let flag = || match v {
                "0" => Some(false),
                "1" => Some(true),
                _ => None,
            };
            match k {
                "fighter_size" => size = FighterSize::parse(v),
                "air_jumps" => jumps = v.parse::<i32>().ok().filter(|n| (0..=9).contains(n)),
                "air_dash" => dash = flag(),
                "fast_fall" => fall = flag(),
                "seed" => seed = v.parse::<u64>().ok(),
                "life" => life = v.parse::<i32>().ok().map(|l| l.clamp(0, 99_999)),
                "zoom" => {
                    let limit = |v: &str| v.parse().ok().filter(|z| (20..=200).contains(z));
                    zoom = v
                        .split_once('-')
                        .and_then(|(o, i)| Some([limit(o)?, limit(i)?]));
                }
                "colours" => colours = flag() == Some(true),
                "root_power" => root_power = flag() == Some(true),
                "skip" => skip = flag() == Some(true),
                "colour" => colour = v.parse().unwrap_or(0),
                _ => {} // a newer host's extra rule
            }
        }
        Some(Self {
            fighter_size: size?,
            movement: rugen_sim::world::Movement {
                air_jumps: jumps?,
                air_dash: dash?,
                fast_fall: fall?,
            },
            seed,
            life,
            zoom,
            colours,
            root_power,
            skip,
            colour,
        })
    }
}

/// A fresh seed for an offline match (so arena item drops and everything
/// else seeded differ from one match to the next); replays record it.
pub fn fresh_seed() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    h.write_u128(nanos);
    h.write_u64(COUNT.fetch_add(1, Ordering::Relaxed));
    // never the legacy seed: a fresh match is told apart from an old replay
    match h.finish() {
        0 | rugen_sim::headless::LEGACY_SEED => 2,
        s => s,
    }
}

/// The seed a LAN match plays with: the host's own when the guest can take
/// it (protocol 3), the one the host sent for the guest, and seed 1 when
/// either side is a protocol 2 peer that cannot agree on one.
pub(crate) fn lan_seed(
    side: usize,
    peer_protocol: Option<u32>,
    mine: u64,
    agreed: Option<&LanRules>,
) -> u64 {
    let legacy = rugen_sim::headless::LEGACY_SEED;
    if side == 0 {
        if peer_protocol.is_some_and(|v| v >= rugen_net::LAN_PROTOCOL_SEED) {
            mine
        } else {
            legacy
        }
    } else {
        agreed.and_then(|r| r.seed).unwrap_or(legacy)
    }
}

/// The LIFE of a LAN match: the host's own when the guest knows the setting
/// (protocol 4), else each fighter's own (0) on both sides; the guest takes
/// what the host sent (none from an older host: their own).
pub(crate) fn lan_life(
    side: usize,
    peer_protocol: Option<u32>,
    mine: i32,
    agreed: Option<&LanRules>,
) -> i32 {
    if side == 0 {
        if peer_protocol.is_some_and(|v| v >= rugen_net::LAN_PROTOCOL_LIFE) {
            mine
        } else {
            0
        }
    } else {
        agreed.and_then(|r| r.life).unwrap_or(0)
    }
}

/// What a LAN peer agreed to after the handshake: the host keeps its own
/// rules (`None`), the guest takes the host's. A peer older than
/// [`rugen_net::LAN_PROTOCOL_MIN`] (0.6.1 and earlier: it would simulate
/// with its own movement settings) is refused.
pub(crate) fn lan_agreement(
    side: usize,
    peer_protocol: Option<u32>,
    rules: Option<&str>,
) -> anyhow::Result<Option<LanRules>> {
    if peer_protocol.is_none_or(|v| v < rugen_net::LAN_PROTOCOL_MIN) {
        anyhow::bail!("the other player runs an older rugen; both players need the same version");
    }
    if side == 0 {
        return Ok(None);
    }
    match rules.and_then(LanRules::decode) {
        Some(r) => Ok(Some(r)),
        None => anyhow::bail!("the host sent no match rules; both players need the same version"),
    }
}

/// Camera limits of a match: the player's own settings offline (and in a
/// local sync test), [`rugen_sim::headless::ONLINE_ZOOM`] in every online
/// session (relay rooms, quick match, ranked, spectating; LAN netplay plays
/// the host's, [`lan_zoom`], when both can), since
/// the camera is part of the simulation and must match the peer's and the
/// server's re-simulation.
pub fn match_zoom(net: Option<&NetMode>, cam: &crate::config::CameraCfg) -> (f32, f32) {
    match net {
        None | Some(NetMode::SyncTest) => (cam.zoom_out, cam.zoom_in),
        Some(NetMode::P2P { .. } | NetMode::Relay { .. } | NetMode::Stream(_)) => {
            rugen_sim::headless::ONLINE_ZOOM
        }
    }
}

/// Simulation rules of a match that are not part of its setup otherwise:
/// the camera limits (the camera moves the screen edges, so it is part of
/// the simulation), the engine movement, the online rules (round timings
/// from the bundled fight.def) and the rounds of an online room. A replay
/// records the values the match really used and plays with them instead of
/// the player's own settings; `None` / `false`: the settings (replays from
/// before they were recorded).
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SimRules {
    /// `[zoom_out, zoom_in]` the match was built with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zoom: Option<[f32; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub movement: Option<MovementRules>,
    /// Played under the online rules (LAN, online rooms, quick match,
    /// ranked): the bundled fight.def's round timings, whatever the theme.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub online: bool,
    /// Rounds to win of an online room (the room's ROUNDS, or the bundled
    /// fight.def's on LAN); `None`: the match's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub match_wins: Option<u8>,
    /// COMPUTER LEVEL the team partners played at (offline team matches).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ai_level: Option<i32>,
    /// Every fighter starts in its first colour, one picked again in its
    /// next (`World::first_colours`); a recording without it, and the
    /// official server's matches, give P2 the second.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub colours: bool,
    /// Depth Versus: the fight goes in and out of the screen
    /// ([`rugen_sim::depth`]); never online.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub depth: bool,
    /// Free Arena: the fight walks anywhere on a floor
    /// ([`rugen_sim::free`]); never online.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub free: bool,
    /// Arena Brawl, a Free Arena with hills ([`rugen_sim::brawl`]).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub brawl: bool,
    /// An arena between devices ([`rugen_sim::seat`]): 1, 2 or 4 as
    /// [`rugen_proto::Rules::arena`] says it; 0: none.
    #[serde(skip_serializing_if = "is_none_seated")]
    pub seats: u8,
    /// START ends a presentation ([`rugen_sim::skip`]); in a fight of two
    /// devices when both ask for it. Recordings made before it: no.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub skip: bool,
    /// What the players took to an arena ([`crate::buildscreen`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub builds: Option<[Option<rugen_sim::skills::Build>; 2]>,
    /// Training: their items come back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub again: bool,
    /// The colours chosen on the select, per side and member (0: none; see
    /// `World::set_colours`), with `colours`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picked: Option<Colours>,
    /// Dizzy, guard break and Just Defend (`rugen_sim::stun`); a recording
    /// without it played with none of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub combat: Option<CombatRules>,
    /// Life, attack, defence and power by data slot, as the project's owner
    /// had them ([`crate::tune`]); `None`: each fighter's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tuned: Option<crate::tune::Tuned>,
    /// What each fighter's moves leave on an Arena Brawl's ground, where the
    /// owner said it ([`crate::paint`]); `None`: all is found out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub painted: Option<crate::paint::Painted>,
}

fn is_none_seated(n: &u8) -> bool {
    *n == 0
}

impl SimRules {
    /// The room's 3D arena, if it is one.
    pub fn in_room(mut self, rules: &rugen_proto::Rules) -> Self {
        if let Some((kind, n)) = rules.arena() {
            self.seats = n as u8;
            (self.free, self.brawl) = (kind == "free", kind == "brawl");
        }
        self
    }

    /// Who sits where, as fighters of the fight: the two against the
    /// computer's stand on the same side.
    fn sits(&self) -> &'static [usize] {
        match self.seats {
            2 => &[0, 2],
            4 => &[0, 1, 2, 3],
            _ => &[0, 1],
        }
    }

    /// Rows of two inputs a frame has.
    fn rows(&self) -> usize {
        if self.seats == 4 { 2 } else { 1 }
    }
}

/// Everybody who fights, as the room's match brings them: P1, P2 and the
/// teams. Against the computer both players stand on the first side.
pub fn room_sides(
    rules: &rugen_proto::Rules,
    [p1, p2]: [PathBuf; 2],
    partners: &[Vec<PathBuf>; 2],
) -> (PathBuf, PathBuf, Option<TeamSetup>) {
    let Some((_, n)) = rules.arena() else {
        return (p1, p2, room_teams(rules, partners));
    };
    let [Some(a), Some(b)] = [0, 1].map(|s| partners[s].first().cloned()) else {
        return (p1, p2, None);
    };
    let (foe, partners) = match n {
        1 => return (p1, p2, None),
        2 => (a, [vec![p2], vec![b]]),
        _ => (p2, [vec![a], vec![b]]),
    };
    let teams = TeamSetup {
        mode: [TeamMode::Simul; 2],
        partners,
        ..Default::default()
    };
    (p1, foe, Some(teams))
}

/// The colour each side chose for each of its fighters, 0: none.
pub type Colours = [[u8; rugen_sim::team::MAX_MEMBERS]; 2];

/// [`rugen_sim::stun::Combat`] as a replay writes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CombatRules {
    pub dizzy: bool,
    pub guard_break: bool,
    pub just_defend: bool,
    /// Tag assists (a recording made before them has none).
    #[serde(default)]
    pub assist: bool,
    /// Assists that open with a wind-up (a recording made before them: no).
    #[serde(default)]
    pub assist_wide: bool,
    /// `BindToTarget` / `AttackDist` (a recording made before them: no).
    #[serde(default)]
    pub more_ctrls: bool,
    /// Helpers use their root's power (a recording made before it: no).
    #[serde(default)]
    pub root_power: bool,
    /// A Tag side has one power bar (a recording made before it: no).
    #[serde(default)]
    pub power_share: bool,
    /// The BEYOND JUMP mechanics (`rugen_sim::arts`); older recordings: none.
    #[serde(default)]
    pub burst: bool,
    /// The answers to a combo breaker; recordings made before them: none.
    #[serde(default)]
    pub counter: bool,
    #[serde(default)]
    pub clash: bool,
    #[serde(default)]
    pub wall_hit: bool,
    #[serde(default)]
    pub critical: bool,
    #[serde(default)]
    pub dash_cancel: bool,
    #[serde(default)]
    pub rush_dash: bool,
    pub rush_impact: bool,
    pub flow_grid: bool,
    pub vow: bool,
    pub excel_drive: bool,
    #[serde(default)]
    pub roman_cancel: bool,
    #[serde(default)]
    pub heat_drive: bool,
    #[serde(default)]
    pub fury: bool,
    #[serde(default)]
    pub dramatic_zoom: bool,
    #[serde(default)]
    pub duel: bool,
    #[serde(default)]
    pub parry: bool,
    #[serde(default)]
    pub throw_escape: bool,
    #[serde(default)]
    pub tag_dash: bool,
    /// `rugen_sim::perks`.
    #[serde(default)]
    pub limbs: bool,
    #[serde(default)]
    pub power_break: bool,
    #[serde(default)]
    pub shadow: bool,
    #[serde(default)]
    pub items: bool,
    #[serde(default)]
    pub meta: bool,
    #[serde(default)]
    pub seasons: bool,
    #[serde(default)]
    pub turns_bonus: bool,
    /// `rugen_sim::links`.
    #[serde(default)]
    pub chain_limit: bool,
    #[serde(default)]
    pub chain_beat: bool,
    #[serde(default)]
    pub reverse_beat: bool,
    #[serde(default)]
    pub chain_link: bool,
    #[serde(default)]
    pub wild_counter: bool,
    #[serde(default)]
    pub recovery: bool,
    #[serde(default)]
    pub super_cancel: bool,
    #[serde(default)]
    pub rush_chain: bool,
    #[serde(default)]
    pub lethal_hit: bool,
    #[serde(default)]
    pub baroque: bool,
    #[serde(default)]
    pub dramatic_dodge: bool,
    #[serde(default)]
    pub break_system: bool,
    #[serde(default)]
    pub critical_blow: bool,
    /// Long combos weaken (balanced servers only).
    #[serde(default)]
    pub combo_ease: bool,
    /// Its limits (older recordings: the usual ones).
    #[serde(default)]
    pub ease_from: u16,
    #[serde(default)]
    pub scene_most: u16,
    /// The camera and the pause of a new round (older recordings: neither).
    #[serde(default)]
    pub round_ready: bool,
}

impl From<CombatRules> for rugen_sim::stun::Combat {
    fn from(c: CombatRules) -> Self {
        Self {
            dizzy: c.dizzy,
            guard_break: c.guard_break,
            just_defend: c.just_defend,
            assist: c.assist,
            assist_wide: c.assist_wide,
            tag_dash: c.tag_dash,
            more_ctrls: c.more_ctrls,
            root_power: c.root_power,
            power_share: c.power_share,
            burst: c.burst,
            counter: c.counter,
            clash: c.clash,
            wall_hit: c.wall_hit,
            critical: c.critical,
            dash_cancel: c.dash_cancel,
            rush_dash: c.rush_dash,
            rush_impact: c.rush_impact,
            flow_grid: c.flow_grid,
            vow: c.vow,
            excel_drive: c.excel_drive,
            roman_cancel: c.roman_cancel,
            heat_drive: c.heat_drive,
            fury: c.fury,
            dramatic_zoom: c.dramatic_zoom,
            duel: c.duel,
            parry: c.parry,
            throw_escape: c.throw_escape,
            combo_ease: c.combo_ease,
            ease_from: c.ease_from,
            scene_most: c.scene_most,
            limbs: c.limbs,
            power_break: c.power_break,
            shadow: c.shadow,
            items: c.items,
            meta: c.meta,
            seasons: c.seasons,
            turns_bonus: c.turns_bonus,
            chain_limit: c.chain_limit,
            chain_beat: c.chain_beat,
            reverse_beat: c.reverse_beat,
            chain_link: c.chain_link,
            wild_counter: c.wild_counter,
            recovery: c.recovery,
            super_cancel: c.super_cancel,
            rush_chain: c.rush_chain,
            lethal_hit: c.lethal_hit,
            baroque: c.baroque,
            dramatic_dodge: c.dramatic_dodge,
            break_system: c.break_system,
            critical_blow: c.critical_blow,
            round_ready: c.round_ready,
            // (a run's rules bring it)
            rpg: false,
        }
    }
}

impl SimRules {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// What every online room match (not arena) is played with: the fixed
    /// online camera, the default movement, the online rules (replays
    /// saved before the rules were recorded).
    pub fn online_room(rounds: u8) -> Self {
        let g = crate::config::GameCfg::default();
        let (o, i) = rugen_sim::headless::ONLINE_ZOOM;
        Self {
            seats: 0,
            zoom: Some([o, i]),
            movement: Some(MovementRules {
                air_jumps: g.air_jumps,
                air_dash: g.air_dash,
                fast_fall: g.fast_fall,
            }),
            online: true,
            colours: false,
            depth: false,
            free: false,
            brawl: false,
            builds: None,
            skip: false,
            again: false,
            picked: None,
            match_wins: Some(rounds.clamp(1, 9)),
            ai_level: None,
            combat: None,
            tuned: None,
            painted: None,
        }
    }
}

/// [`rugen_sim::world::Movement`] as a replay writes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MovementRules {
    pub air_jumps: i32,
    pub air_dash: bool,
    pub fast_fall: bool,
}

impl From<MovementRules> for rugen_sim::world::Movement {
    fn from(m: MovementRules) -> Self {
        Self {
            air_jumps: m.air_jumps,
            air_dash: m.air_dash,
            fast_fall: m.fast_fall,
        }
    }
}

impl From<rugen_sim::world::Movement> for MovementRules {
    fn from(m: rugen_sim::world::Movement) -> Self {
        Self {
            air_jumps: m.air_jumps,
            air_dash: m.air_dash,
            fast_fall: m.fast_fall,
        }
    }
}

/// Everything needed to start a match.
#[derive(Clone, Debug)]
pub struct FightSetup {
    pub p1: PathBuf,
    pub p2: PathBuf,
    pub stage: Option<PathBuf>,
    /// Computer level per side (0 = human).
    pub ai: [i32; 2],
    pub net: Option<NetMode>,
    /// Guided tutorial for P1 (P2 stands still, no clock).
    pub tutorial: bool,
    /// Cache manifest ids of both characters (for per-character stats); may be empty.
    pub ids: [String; 2],
    /// Game mode the match was started from (for "character select" after the result).
    pub mode: Option<crate::game::Mode>,
    /// FIGHTER SIZE to simulate with instead of the config's (a replay's
    /// recorded one); LAN matches take the host's from the handshake.
    pub fighter_size: Option<FighterSize>,
    /// Arena AI plugin for CPU fighters instead of the config's (a replay's
    /// recorded value, or `rugen play --arena-ai`). Never on online.
    pub arena_ai: Option<bool>,
    /// Round clock (seconds, <= 0 = no clock) instead of the options' (a
    /// replay's recorded one).
    pub round_time: Option<i32>,
    /// Team modes (offline only): each side's mode and partners; `None` is
    /// a classic 1v1.
    pub teams: Option<TeamSetup>,
    /// CHALLENGE run rules for this fight (offline 1v1 only): `None` plays
    /// the motif's rounds with full life.
    pub run: Option<RunRules>,
    /// The match seed: `None` draws a fresh one offline ([`fresh_seed`]);
    /// replays carry the recorded one, online matches
    /// [`rugen_sim::headless::online_seed`] of the match id. LAN matches
    /// agree on one in the handshake.
    pub seed: Option<u64>,
    /// A replay's recorded camera, movement and online rules (default: the
    /// settings, or the online rules of a net match).
    pub sim: SimRules,
    /// LIFE every fighter gets instead of its own: `None` takes the
    /// options' (offline) or the room's (online), `Some(0)` each fighter's
    /// own (replays from before the setting), `Some(n)` n.
    pub life: Option<i32>,
}

impl FightSetup {
    /// The fighter select this fight came from, two a side in a 3D arena
    /// included.
    pub fn pick_again(&self) -> Option<crate::game::Transition> {
        use crate::game::{Mode, Transition};
        let mode = self.mode?;
        let duo = self.teams.as_ref().is_some_and(TeamSetup::is_team);
        Some(if duo && matches!(mode, Mode::Free | Mode::Brawl) {
            crate::special::duo(mode)
        } else {
            Transition::Select(mode)
        })
    }
}

/// What a CHALLENGE run changes in one of its fights. Applied to the world
/// right after it is built (before the first frame), so a replay that
/// records them plays the fight again exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RunRules {
    /// Round wins needed (Survival: 1, a draw ends the fight).
    pub match_wins: u8,
    /// P1's life at the start (Survival carries it from fight to fight);
    /// `None` = full.
    #[serde(default)]
    pub p1_life: Option<i32>,
    /// Survival's character sheet at the start of the fight.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rpg: Option<rugen_sim::perks::Rpg>,
}

impl RunRules {
    /// Set the rules on a freshly built world.
    pub fn apply(&self, world: &mut World) {
        world.round.config.match_wins = self.match_wins.max(1);
        if self.match_wins <= 1 {
            // one round: a draw ends the fight instead of replaying the round
            world.round.config.max_drawgames = 0;
        }
        if let Some(r) = self.rpg {
            world.rpg_begin(r);
        }
        if let (Some(life), Some(p)) = (self.p1_life, world.players.first_mut()) {
            p.life = life.clamp(1, p.life_max.max(1));
        }
    }
}

/// The level of a team's partners online, if the computer ever moves one.
const ONLINE_PARTNERS: i32 = 4;

/// The teams of a room that plays in them (`rules`), with the partners each
/// player brought.
pub fn room_teams(rules: &rugen_proto::Rules, partners: &[Vec<PathBuf>; 2]) -> Option<TeamSetup> {
    let (kind, _) = rules.team()?;
    Some(TeamSetup {
        mode: [TeamMode::parse(kind)?; 2],
        partners: partners.clone(),
        ..Default::default()
    })
}

/// The teams of a team match: `FightSetup::p1` / `p2` are each
/// side's first fighter, `partners` the others in pick order.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TeamSetup {
    #[serde(with = "team_modes")]
    pub mode: [TeamMode; 2],
    pub partners: [Vec<PathBuf>; 2],
    /// Cache manifest ids of the partners (per-character stats; may be empty).
    #[serde(default)]
    pub ids: [Vec<String>; 2],
    /// Each side's support fighter ([`rugen_sim::support`]), Single and
    /// Turns only. A match with nothing but supports is still a 1v1.
    #[serde(default, skip_serializing_if = "no_supports")]
    pub supports: [Option<PathBuf>; 2],
    /// The supports are ready again almost at once (Training).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quick_supports: bool,
}

fn no_supports(s: &[Option<PathBuf>; 2]) -> bool {
    s.iter().all(Option::is_none)
}

impl TeamSetup {
    /// A 1v1 with supports; `None` when neither side brings one.
    pub fn with_supports(supports: [Option<PathBuf>; 2]) -> Option<Self> {
        (!no_supports(&supports)).then(|| Self {
            supports,
            ..Default::default()
        })
    }

    /// Either side brings more than one fighter.
    pub fn is_team(&self) -> bool {
        self.mode.iter().any(|m| *m != TeamMode::Single)
    }

    /// Every fighter's def but the first of each side.
    pub fn others(&self) -> impl Iterator<Item = &PathBuf> {
        let supports = self.supports.iter().flatten();
        self.partners.iter().flatten().chain(supports)
    }

    /// [`others`](Self::others), to change.
    pub fn others_mut(&mut self) -> impl Iterator<Item = &mut PathBuf> {
        let supports = self.supports.iter_mut().flatten();
        self.partners.iter_mut().flatten().chain(supports)
    }

    /// `TURNS · WITH GOKU, KUNG FU MAN`: a side's mode, partners and support
    /// for the VS screen (empty for a single fighter).
    pub fn line(&self, side: usize) -> String {
        let name = |p: &PathBuf| match rugen_content::manifest_for(p) {
            Some((_, m)) => m.display_name.to_uppercase(),
            None => match crate::prepare::pending_of(p) {
                Some((_, id)) => crate::prepare::name_until_ready(&id).to_uppercase(),
                None => p
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_uppercase())
                    .unwrap_or_default(),
            },
        };
        let support = self.supports[side]
            .as_ref()
            .map(|p| tf("fight.support_is", &[("name", &name(p))]));
        if self.mode[side] == TeamMode::Single {
            return support.unwrap_or_default();
        }
        let names: Vec<String> = self.partners[side].iter().map(name).collect();
        let team = tf(
            "fight.mode_with_names",
            &[
                ("mode", &self.mode[side].as_str().to_uppercase()),
                ("names", &names.join(", ")),
            ],
        );
        match support {
            Some(s) => format!("{team} · {s}"),
            None => team,
        }
    }

    /// `turns:kfm,goku` (a mode, then the partners after the first fighter).
    pub fn parse_side(s: &str) -> Option<(TeamMode, Vec<String>)> {
        let (mode, rest) = s.split_once(':').unwrap_or((s, ""));
        let mode = TeamMode::parse(mode)?;
        let names = rest
            .split(',')
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(String::from)
            .collect();
        Some((mode, names))
    }
}

/// Computer level of each side's Simul partners: a computer side's own,
/// COMPUTER LEVEL for a human side's (its partners are computer players).
pub fn partner_ai(side_ai: [i32; 2], ai_level: i32) -> [i32; 2] {
    side_ai.map(|a| if a > 0 { a } else { ai_level.clamp(1, 8) })
}

/// Team modes as their names in replays (`"turns"`).
mod team_modes {
    use rugen_sim::team::TeamMode;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(m: &[TeamMode; 2], s: S) -> Result<S::Ok, S::Error> {
        [m[0].as_str(), m[1].as_str()].serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[TeamMode; 2], D::Error> {
        let [a, b] = <[String; 2]>::deserialize(d)?;
        let parse = |v: &str| {
            TeamMode::parse(v)
                .ok_or_else(|| serde::de::Error::custom(format!("unknown team mode {v:?}")))
        };
        Ok([parse(&a)?, parse(&b)?])
    }
}

/// GPU texture for a sprite plus the SFF palette index it was authored with.
type Loaded = (TextureId, Option<usize>);

/// The sheet behind a sprite key's slot (a fighter's data, or the fightfx).
fn sff_of(world: &World, slot: usize) -> Option<&rugen_formats::sff::Sff> {
    match world.data.get(slot) {
        Some(d) => Some(&d.sff),
        None if slot == world.data.len() => world.fx.as_ref().map(|f| &f.sff),
        None => None,
    }
}

/// What [`Match::prefetch`] may upload per fight frame at most (the GL
/// driver pays for each texture at submit, outside the time cap: the
/// texture count is what keeps a fight at 60 fps there).
pub fn fight_upload_budget() -> crate::sprites::Budget {
    crate::sprites::Budget::new(2 << 20, 3, std::time::Duration::from_micros(1500))
}

/// ... and per frame of the versus screen (nothing else to do there).
pub fn versus_upload_budget() -> crate::sprites::Budget {
    crate::sprites::Budget::new(8 << 20, 48, std::time::Duration::from_millis(8))
}

struct CharGpu {
    textures: HashMap<(u16, u16), Option<Loaded>>,
    shared: crate::sprites::Shared,
    /// Per SFF palette slot, uploaded on first use.
    palettes: Vec<Option<PaletteId>>,
}

impl CharGpu {
    /// Free the uploaded textures and palettes and forget them.
    fn free_gpu(&mut self, r: &mut Renderer) {
        crate::sprites::free_uploads(r, &mut self.textures, &mut self.shared);
        r.free_palettes(self.palettes.iter_mut().filter_map(Option::take));
    }
}

impl Drop for Match {
    fn drop(&mut self) {
        if let Some((_, stop)) = &self.reload {
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        // every exit path of the shell calls `release_gpu`; a new one that
        // forgets is a texture leak per match, so say so
        if !self.chars.is_empty() {
            log::warn!("match dropped with its GPU textures still uploaded (leak)");
        }
    }
}

/// What a draw needs of an AIR frame, copied out: the draw build then
/// clones no frame (its collision boxes are two Vecs each).
#[derive(Clone, Copy, Debug)]
struct FrameView {
    group: i32,
    number: i32,
    x: i32,
    y: i32,
    hflip: bool,
    vflip: bool,
    blend: rugen_formats::air::Blend,
    src_alpha: u8,
    dst_alpha: u8,
    xscale: f32,
    yscale: f32,
}

impl From<&rugen_formats::air::Frame> for FrameView {
    fn from(f: &rugen_formats::air::Frame) -> Self {
        Self {
            group: f.group,
            number: f.number,
            x: f.x,
            y: f.y,
            hflip: f.hflip,
            vflip: f.vflip,
            blend: f.blend,
            src_alpha: f.src_alpha,
            dst_alpha: f.dst_alpha,
            xscale: f.xscale,
            yscale: f.yscale,
        }
    }
}

/// The blend an AIR frame asks for (see [`crate::sprites::air_blend`]).
fn view_blend(f: &FrameView) -> Blend {
    match f.blend {
        rugen_formats::air::Blend::None => Blend::Alpha,
        rugen_formats::air::Blend::Add => Blend::Add {
            src: f.src_alpha,
            dst: f.dst_alpha,
        },
        rugen_formats::air::Blend::Sub | rugen_formats::air::Blend::SubAdd => Blend::Sub {
            src: f.src_alpha,
            dst: f.dst_alpha,
        },
    }
}

/// One sprite to draw this frame, in stage coordinates.
struct Item {
    spr: Option<(TextureId, Option<PaletteId>, [f32; 2])>,
    pos: [f32; 2],
    facing: f32,
    vfacing: f32,
    scale: [f32; 2],
    frame: FrameView,
    /// Draw its collision boxes when boxes are shown: the frame to read
    /// them from as (data slot, action, element).
    boxes: Option<(usize, i32, usize)>,
    layer: i32,
    prio: i32,
    seq: usize,
    blend: Blend,
    angle: f32,
    tint: Tint,
    /// Screen space: `pos` is a screen position (stage units at zoom 1, x
    /// from the centre, y from the top), drawn unzoomed and unshaken; the
    /// value is its edge anchor (-1 = left, 1 = right, 0 = centred), kept
    /// for the draw log: the screen is the stage's width, so no shift.
    screen: Option<f32>,
    /// Depth Versus: the lane it stands on, and what that lowers it on
    /// screen (stage units).
    z: f32,
    lift: f32,
    /// Free Arena: where its floor is drawn, [x, lift] and the size there.
    floor: Option<[f32; 3]>,
    /// What it is, for the `RUGEN_HARNESS_DRAWLOG` dump: kind (P player,
    /// I afterimage, E explod, J projectile), player / explod index, action.
    who: (char, usize, i32, usize),
}

/// Final blend for a sprite: the `Trans` controller wins over the AIR frame.
fn resolve_blend(frame: &FrameView, trans: Trans, alpha: [i32; 2]) -> Blend {
    let a = |v: i32, def: u8| if v < 0 { def } else { v.min(255) as u8 };
    match trans {
        Trans::Default => view_blend(frame),
        Trans::None => Blend::Alpha,
        Trans::Add => Blend::Add { src: 255, dst: 255 },
        Trans::Add1 => Blend::Add { src: 255, dst: 128 },
        Trans::AddAlpha => Blend::Add {
            src: a(alpha[0], 255),
            dst: a(alpha[1], 0),
        },
        Trans::Sub => Blend::Sub { src: 255, dst: 255 },
    }
}

/// Order of two draws at the same layer and sprpriority, from the draw's
/// kind (`who.0`) and its push index: Ikemen queues projectiles, then
/// players, then explods, and draws what was queued later behind.
fn queue_order(kind: char, seq: usize) -> std::cmp::Reverse<(u8, usize)> {
    let group = match kind {
        'J' => 0,
        'P' | 'I' => 1,
        _ => 2,
    };
    std::cmp::Reverse((group, seq))
}

/// Depth Versus: who stands clearly further in is drawn first, whatever the
/// priorities of the fighters say. What a move lays behind or over the whole
/// fight (its low and high priorities) stays there.
fn lane_order(prio: i32, z: f32, front: f32) -> (i32, i32) {
    let back = ((front - z) / 4.0).max(0.0) as i32;
    match prio {
        ..-1 => (-1, 0),
        -1..=5 => (0, -back),
        _ => (1, 0),
    }
}

/// `blend` drawn at `opacity` (0..=1): a plain draw becomes a translucent
/// one (MUGEN addalpha src = a, dst = 1 - a), an additive or subtractive
/// one weakens its source.
fn fade(blend: Blend, opacity: f32) -> Blend {
    if opacity >= 1.0 {
        return blend;
    }
    let a = libm::roundf(opacity.clamp(0.0, 1.0) * 255.0) as u8;
    let k = |src: u8| ((u16::from(src) * u16::from(a)) / 255) as u8;
    match blend {
        Blend::Alpha => Blend::Add {
            src: a,
            dst: 255 - a,
        },
        Blend::Add { src, dst } => Blend::Add { src: k(src), dst },
        Blend::Sub { src, dst } => Blend::Sub { src: k(src), dst },
    }
}

/// PalFX multiply for a subtractive draw (Ikemen `toShader`, `useNeg`).
pub(crate) fn sub_mul(m: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|i| (m[(i + 1) % 3] + m[(i + 2) % 3]) / 2.0)
}

fn tint(p: PalFxOut) -> Tint {
    Tint {
        mul: p.mul,
        add: p.add,
        color: p.color,
        invert: p.invert,
    }
}

/// The online match menu (Esc / a pad's Select): RESUME or FLEE, with a
/// confirmation. The simulation keeps running under it (an online match
/// cannot pause); the local fighter gets neutral input while it is open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FleeMenu {
    /// Focused row: 0 = RESUME / NO, 1 = FLEE / YES.
    pub sel: u8,
    /// Showing the "flee the match?" question.
    pub confirm: bool,
}

/// What a menu input did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    Stay,
    Close,
    Flee,
}

impl FleeMenu {
    /// One tick of newly pressed buttons (the local player's).
    pub fn input(&mut self, p: Buttons) -> MenuAction {
        if p.u || p.d {
            self.sel ^= 1;
        }
        if p.b {
            if self.confirm {
                *self = FleeMenu::default();
                return MenuAction::Stay;
            }
            return MenuAction::Close;
        }
        if p.a || p.c || p.x || p.s {
            return match (self.confirm, self.sel) {
                (false, 0) => MenuAction::Close,
                (false, _) => {
                    // FLEE asks first, focused on NO
                    *self = FleeMenu {
                        sel: 0,
                        confirm: true,
                    };
                    MenuAction::Stay
                }
                (true, 0) => {
                    *self = FleeMenu::default();
                    MenuAction::Stay
                }
                (true, _) => MenuAction::Flee,
            };
        }
        MenuAction::Stay
    }
}

/// An online match that ended before its last round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EarlyEnd {
    /// We fled (forfeit): a loss.
    Fled,
    /// The other player fled, quit or lost its connection: a win.
    PeerGone(rugen_net::PeerExit),
}

impl EarlyEnd {
    /// The `ending` a result report carries.
    pub fn ending(self) -> rugen_proto::Ending {
        match self {
            EarlyEnd::PeerGone(rugen_net::PeerExit::Lost) => rugen_proto::Ending::Disconnect,
            _ => rugen_proto::Ending::Flee,
        }
    }

    /// The line the winner reads.
    pub fn message(self) -> &'static str {
        match self {
            EarlyEnd::Fled => t("fight.you_fled_the_match"),
            EarlyEnd::PeerGone(rugen_net::PeerExit::Lost) => t("fight.opponent_disconnected"),
            EarlyEnd::PeerGone(_) => t("fight.your_opponent_fled"),
        }
    }
}

/// How strong the computer's fighters are in an arena between devices.
const ARENA_CPU: i32 = 4;

/// Ticks START is held for the fighters once it is pressed before the fight.
const START_HELD: u8 = 3;

/// The camera of who only watches an arena: where it looks from once it was
/// turned, how near, and where it was in the last picture. Nothing of it
/// reaches the fight.
#[derive(Clone, Copy, Debug)]
struct Viewer {
    from: Option<[f32; 2]>,
    near: f32,
    cam: Option<rugen_sim::free::Cam>,
    /// Pictures of the fight that still say how.
    told: u16,
}

impl Default for Viewer {
    fn default() -> Self {
        Self {
            from: None,
            near: 1.0,
            cam: None,
            told: 360,
        }
    }
}

impl Viewer {
    fn look(&mut self, fight: &rugen_sim::free::Cam, seen: crate::touch::glance::Seen) {
        use crate::touch::glance::Seen;
        use std::f32::consts::PI;
        self.told = 0;
        let now = self.cam.as_ref().unwrap_or(fight);
        let from = self.from.get_or_insert([now.yaw, now.pitch]);
        match seen {
            Seen::Turn([x, y]) => {
                from[0] += x * PI;
                from[1] = (from[1] + y * PI / 3.0).clamp(0.1, PI / 3.0);
            }
            Seen::Near(k) => self.near = (self.near * k).clamp(0.5, 4.0),
            Seen::Back => (self.from, self.near) = (None, 1.0),
        }
    }

    /// The camera of the next picture; `None`: the fight's own.
    fn next(&mut self, w: &rugen_sim::World) -> Option<rugen_sim::free::Cam> {
        if w.round.round_state() == 2 {
            self.told = self.told.saturating_sub(1);
        }
        let to = self
            .from
            .and_then(|[yaw, pitch]| w.free_watch(yaw, pitch, self.near));
        self.cam = to.map(|to| self.cam.unwrap_or(w.free.cam).eased(&to, 0.25));
        self.cam
    }
}

/// Ticks the "opponent fled" victory stays up (skippable after a second).
const EARLY_LINGER: u32 = 300;

/// Sound banks of one fight: each loaded fighter, the common sounds and the
/// announcer own their samples, so nothing cached by an earlier fight (or an
/// earlier version of a hot-reloaded fighter) answers this fight's PlaySnd.
#[derive(Debug)]
pub struct SoundBanks {
    common: BankId,
    announcer: BankId,
    narrator: BankId,
    /// [`crate::sfx`].
    rules: BankId,
    /// One per `world.data` slot.
    chars: Vec<BankId>,
}

impl SoundBanks {
    pub fn new() -> Self {
        Self {
            common: rugen_audio::new_bank(),
            announcer: rugen_audio::new_bank(),
            narrator: rugen_audio::new_bank(),
            rules: rugen_audio::new_bank(),
            chars: Vec::new(),
        }
    }

    /// The bank of data slot `d` (fresh on first use).
    fn char_bank(&mut self, d: usize) -> BankId {
        while self.chars.len() <= d {
            self.chars.push(rugen_audio::new_bank());
        }
        self.chars[d]
    }

    /// Slot `d` now holds different data (hot reload).
    fn renew(&mut self, d: usize) {
        self.char_bank(d);
        self.chars[d] = rugen_audio::new_bank();
    }
}

impl Default for SoundBanks {
    fn default() -> Self {
        Self::new()
    }
}

/// Which bank and bytes a sound event refers to: the announcer's fight.snd,
/// the player's own `.snd` (`own`, PlaySnd without `F`), or common.snd.
pub fn resolve_sound<'w>(
    world: &'w World,
    banks: &mut SoundBanks,
    player: usize,
    own: bool,
    announcer: bool,
    group: i32,
    number: i32,
) -> (SoundKey, Option<&'w rugen_formats::snd::Sound>) {
    let (bank, bytes) = if announcer {
        (
            banks.announcer,
            world
                .fx
                .as_ref()
                .and_then(|f| f.fight_snd.as_ref())
                .and_then(|s| s.sounds.get(&(group, number))),
        )
    } else if own {
        let d = world.players[player].data;
        (
            banks.char_bank(d),
            world.data[d]
                .snd
                .as_ref()
                .and_then(|s| s.sounds.get(&(group, number))),
        )
    } else {
        (
            banks.common,
            world
                .fx
                .as_ref()
                .and_then(|f| f.snd.as_ref())
                .and_then(|s| s.sounds.get(&(group, number))),
        )
    };
    (
        SoundKey {
            bank,
            group,
            number,
        },
        bytes,
    )
}

/// How far to the left an arena is drawn under a touch pad, whose buttons
/// cover the right (shares of the screen's width).
const ASIDE: f32 = 0.07;

pub struct Match {
    pub world: World,
    /// Who owns which sounds (see [`SoundBanks`]).
    banks: SoundBanks,
    /// The fighters' sounds were handed to the audio decode thread.
    prefetched: bool,
    /// Draw the fight without its HUD (the pause menu's frozen backdrop).
    pub hud_hidden: bool,
    /// `rugen debug`: the fighter debugger (history, selection, panel data).
    pub debugger: Option<crate::debugger::Debugger>,
    /// Online menu over the running match (see [`FleeMenu`]).
    pub flee_menu: Option<FleeMenu>,
    /// Online: the match ended early, and ticks since.
    early: Option<(EarlyEnd, u32)>,
    /// Online: the match is ranked (the flee question says what it costs).
    pub ranked: Option<bool>,
    /// One per `world.data`, plus one for fightfx at the end (filled by `init_gpu`).
    chars: Vec<CharGpu>,
    /// Sprites decoding off the main thread ([`Match::prefetch`]).
    decoder: crate::sprites::Decoder,
    /// Sprites to put on the GPU ahead of their first draw (common actions
    /// of every fighter, the fightfx), consumed a budget per frame.
    warm_queue: std::collections::VecDeque<crate::sprites::SpriteKey>,
    net: Option<Netplay>,
    net_status: String,
    /// Eases rollback corrections on screen (display only).
    smooth: crate::smooth::Smoother,
    paused: bool,
    /// The camera of who only watches an arena.
    viewer: Viewer,
    /// Ticks START still counts as the fighters' own (S), per side.
    start_held: [u8; 2],
    step: bool,
    zoom: f32,
    pub show_boxes: bool,
    debug: bool,
    /// Announcement text and ticks left to show it (fallback when fight.def is missing).
    banner: Option<(String, i32)>,
    /// Each side's call-outs under its life bar, newest last (text, ticks
    /// left): DIZZY!, FIRST ATTACK, DANGER ...
    announce: [Vec<(String, i32)>; 2],
    /// Follows the fight for them (`None`: the option is off).
    fight_msgs: Option<crate::fightmsg::FightMsgs>,
    /// Ink, blood and the super zoom (display only).
    fx: crate::fightfx::FightFx,
    /// Narrator, bubbles, intro cards, confetti (display only).
    show: crate::show::Show,
    /// The score board of the end (none: switched off).
    board: Option<crate::board::Board>,
    /// The announcer and the sounds of the rules (heard only).
    cues: crate::sfx::Cues,
    /// The first FIGHT was called.
    fight_called: bool,
    text_size: crate::config::TextSize,
    /// The closest the camera is drawn ([`pulled_back`]).
    view_in: f32,
    /// `[video] fighter_zoom`.
    fighter_zoom: crate::config::FighterZoom,
    /// Buttons are drawn over the right of the picture ([`ASIDE`]).
    pub on_glass: bool,
    /// What glows behind the first side's fighter while it charges.
    pub aura: Option<crate::touch::Aura>,
    /// How far the arena is moved to the left now (shares of the width).
    aside: f32,
    stage_visual: Option<crate::stage::StageVisual>,
    lifebar: Option<crate::lifebar::Lifebar>,
    /// Ticks since the match ended.
    over_ticks: i32,
    /// Start pressed after the match ended.
    pub leave: bool,
    /// Inputs recorded this match (local play only).
    pub record: Option<crate::replay::Replay>,
    /// Camera, movement and online rules the match was built with (what a
    /// replay of it records).
    pub sim_rules: SimRules,
    /// Inputs to replay instead of live input, with a cursor.
    pub playback: Option<(Vec<[u16; 2]>, usize)>,
    /// Watching from the server's input log: the feed, the next frame, and
    /// whether the picture started (after the start buffer).
    stream: Option<(crate::watch::Feed, usize, bool)>,
    /// Frames simulated without drawing this frame (catching up).
    catching: bool,
    /// F3: state / frame data / input history overlay.
    overlay: bool,
    input_history: [Vec<Buttons>; 2],
    setup: FightSetup,
    /// Hot reload (creator workflow, folder fighters only): a watcher thread
    /// sends the reloaded data of a slot whose source files changed; the
    /// flag stops it when the match goes.
    reload: Option<ReloadWatcher>,
    /// Data slots whose textures must be re-uploaded (after a reload).
    gpu_dirty: Vec<usize>,
    /// Stage music file, if any.
    pub bgm: Option<PathBuf>,
    /// The song the stage names but does not bring (see [`crate::music`]).
    pub bgm_missing: Option<String>,
    /// The stage's `bgmvolume` as a gain (1 = as recorded).
    pub bgm_volume: f32,
    pub tutorial: Option<crate::tutorial::Tutorial>,
    /// What this player presses for START (hints in the fight overlays).
    pub start_label: String,
    /// What each side presses for TAG (Tag teams: the HUD hint).
    pub tag_labels: [String; 2],
    /// Arena hints: what each side presses for X (jump off a ledge) and B
    /// (pick up / throw an item).
    pub arena_caps: [[String; 2]; 2],
    /// Profile stats already written for this match.
    pub stats_recorded: bool,
    /// TRAINING tools (hitboxes, ...): drawing and the dummy's inputs only.
    pub training: Option<crate::training::Training>,
    /// Both players' two taps to a side.
    dash_taps: [Option<crate::dashtap::DashTap>; 2],
    /// A CHALLENGE run's strip over the fight (left, right), set by the shell.
    pub run_hud: Option<(String, String)>,
    /// The training lab's world edits in force (see [`crate::training::Edits`]).
    edits: crate::training::Edits,
    /// The round clock when the LESSONS stopped it (round number, ticks
    /// left), put back once they end.
    clock_before: Option<(i32, i32)>,
    /// A training replay: the recorded edits and the frame each took effect on.
    pub edit_plan: Vec<(u32, crate::training::Edits)>,
    /// An arena's camera and aim: as the player has them now, and a
    /// replay's ([`crate::replay::Replay::feels`]).
    pub feel: rugen_sim::free::Feel,
    pub feel_plan: Vec<(u32, rugen_sim::free::Feel)>,
    /// An arena between devices: what we take along (from
    /// [`crate::buildscreen`]), our own camera, and its steps still on their
    /// way to the fight.
    pub build: Option<rugen_sim::skills::Build>,
    own_cam: Option<rugen_sim::free::Cam>,
    turns: std::collections::VecDeque<u8>,
    /// Ticks since the LESSONS were completed (free training follows).
    lessons_over: u32,
}

impl Match {
    pub fn load(
        setup: &FightSetup,
        motif: &Path,
        data_dir: &Path,
        cfg: &Config,
    ) -> anyhow::Result<Self> {
        let visual = setup
            .stage
            .as_ref()
            .and_then(|p| match crate::stage::StageVisual::load(p) {
                Ok(mut v) => {
                    v.load_model(false);
                    v.lit = setup.sim.depth && setup.net.is_none();
                    Some(v)
                }
                Err(e) => {
                    log::warn!("stage background not loaded: {e:#}");
                    None
                }
            });
        // a replay's recorded size, else the config's (online: the room's rules)
        let mut fighter_size = setup.fighter_size.unwrap_or(cfg.game.fighter_size);
        // a replay's recorded movement, else the config's (online: the
        // room's through `match_config`; LAN: the host's, below)
        let mut movement = setup.sim.movement.map_or(
            rugen_sim::world::Movement {
                air_jumps: cfg.game.air_jumps,
                air_dash: cfg.game.air_dash,
                fast_fall: cfg.game.fast_fall,
            },
            Into::into,
        );
        // LIFE: a replay's recorded one, else the options' (online: the
        // room's, through `match_config`); 0 = each fighter's own
        let mut life = setup.life.unwrap_or(cfg.game.life);
        let mut seed = match &setup.net {
            None | Some(NetMode::SyncTest) => setup.seed.unwrap_or_else(fresh_seed),
            // set from the match id; a setup without one plays the legacy seed
            Some(NetMode::Relay { .. } | NetMode::Stream(_)) => {
                setup.seed.unwrap_or(rugen_sim::headless::LEGACY_SEED)
            }
            Some(NetMode::P2P { .. }) => setup.seed.unwrap_or_else(fresh_seed),
        };
        // LAN: the host's camera limits, agreed on below
        let mut camera = camera_rule(&cfg.camera);
        let mut net_zoom = None;
        // offline: always, but a recording plays its own
        let mut colours = match &setup.net {
            None => setup.sim.movement.is_none() || setup.sim.colours,
            Some(NetMode::SyncTest) => true,
            // (an arena: two of the same fighter never wear the same)
            Some(_) => setup.sim.seats > 0,
        };
        // a net match: when both sides know the rule (the server's: never)
        let mut root_power = match &setup.net {
            None => setup.sim.combat.is_some_and(|c| c.root_power),
            Some(NetMode::SyncTest) => true,
            Some(_) => false,
        };
        // (the server's matches: [`crate::fightrules::FightRules::online`])
        let mut skip = match &setup.net {
            None => setup.sim.movement.is_none() || setup.sim.skip,
            Some(NetMode::SyncTest) => true,
            Some(_) => setup.sim.skip,
        };
        let mut picked = setup.sim.picked;
        let net = match &setup.net {
            Some(NetMode::P2P { port, remote, side }) => {
                // the host's FIGHTER SIZE and movement ride the handshake:
                // both sides simulate with them
                let (socket, shake) = match crate::lan::take(*remote) {
                    // the ONLINE screen met the peer already
                    Some(link) => {
                        if let Some(r) = link.sent {
                            (fighter_size, movement) = (r.fighter_size, r.movement);
                            seed = r.seed.unwrap_or(seed);
                            life = r.life.unwrap_or(life);
                            camera = r.zoom.unwrap_or(camera);
                        }
                        let [a, b] = link.colours;
                        picked = (a | b > 0).then_some([[a, 0, 0, 0], [b, 0, 0, 0]]);
                        (link.socket, link.shake)
                    }
                    // LAN / explicit IP: wait for the peer, measure the round trip
                    None => {
                        let mut socket = rugen_net::Socket::bind(*port)
                            .with_context(|| format!("netplay on port {port}"))?;
                        let mine = LanRules {
                            fighter_size,
                            movement,
                            seed: Some(seed),
                            life: Some(life),
                            zoom: Some(camera),
                            colours: true,
                            root_power: true,
                            skip: true,
                            colour: 0,
                        }
                        .encode();
                        let rules = if *side == 0 {
                            rugen_net::HandshakeRules::Send(&mine)
                        } else {
                            rugen_net::HandshakeRules::Receive
                        };
                        let hello = crate::machine::summary().encode();
                        let shake = socket
                            .handshake_full(
                                *remote,
                                std::time::Duration::from_secs(60),
                                rules,
                                Some(&hello),
                                &mut |s| log::info!("netplay: {s}"),
                            )
                            .with_context(|| format!("netplay with {remote}"))?;
                        (socket, shake)
                    }
                };
                let agreed = lan_agreement(*side, shake.peer_protocol, shake.rules.as_deref())
                    .with_context(|| format!("netplay with {remote}"))?;
                seed = lan_seed(*side, shake.peer_protocol, seed, agreed.as_ref());
                life = lan_life(*side, shake.peer_protocol, life, agreed.as_ref());
                colours = lan_colours(*side, shake.peer_protocol, agreed.as_ref());
                root_power = lan_root_power(*side, shake.peer_protocol, agreed.as_ref());
                skip = lan_skip(*side, shake.peer_protocol, agreed.as_ref());
                net_zoom = Some(lan_zoom(
                    *side,
                    shake.peer_protocol,
                    camera,
                    agreed.as_ref(),
                ));
                if let Some(r) = agreed {
                    fighter_size = r.fighter_size;
                    movement = r.movement;
                }
                let p95 = shake.rtt.map(|r| r.p95).or(shake.rtt_ms);
                let policy = cfg.net.delay_policy();
                let o = NetOptions {
                    input_delay: cfg.net.input_delay.frames(p95, &policy),
                    max_prediction: policy.prediction_window,
                    ..Default::default()
                };
                log::info!(
                    "netplay: port {port}, playing P{}, rtt {:?} ms (p95 {:?}), input delay {}",
                    side + 1,
                    shake.rtt_ms,
                    p95,
                    o.input_delay
                );
                if let Some(m) = shake.peer_hello.as_deref().and_then(MachineSummary::decode) {
                    log::info!("netplay: the other player runs {}", m.line());
                }
                let mut n = Netplay::p2p_with_socket(socket, *remote, *side, &o)?;
                n.set_peer_machine(shake.peer_hello);
                Some(n)
            }
            Some(NetMode::Relay {
                server,
                ticket,
                websocket_only,
            }) => {
                let link = match take_link(ticket.session) {
                    Some(l) => l?,
                    None => relay_link(server, ticket, *websocket_only, seats_of(setup), cfg)?,
                };
                Some(link.session(ticket)?)
            }
            Some(NetMode::SyncTest) => Some(Netplay::synctest(7, &NetOptions::default())?),
            Some(NetMode::Stream(_)) | None => None,
        };
        // round timings come from fight.def: a user theme's only offline
        // (a replay of an online match: the online rules as it was played)
        let online_rules = setup.sim.online
            || matches!(
                setup.net,
                Some(NetMode::P2P { .. } | NetMode::Relay { .. } | NetMode::Stream(_))
            );
        let sim_motif = crate::themes::sim_motif(motif, online_rules);
        // a replay's recorded camera, else the settings (online: fixed)
        let zoom = setup.sim.zoom.map_or_else(
            || net_zoom.unwrap_or_else(|| match_zoom(setup.net.as_ref(), &cfg.camera)),
            |[o, i]| (o, i),
        );
        // harness: RUGEN_HARNESS_NETCAM=1 plays with a server match's camera
        let zoom = match std::env::var_os("RUGEN_HARNESS_NETCAM") {
            Some(_) => rugen_sim::headless::ONLINE_ZOOM,
            None => zoom,
        };
        let spec = rugen_sim::headless::MatchSpec {
            life: (life > 0).then_some(life),
            p1: &setup.p1,
            p2: &setup.p2,
            stage: setup.stage.as_deref(),
            data_dir,
            motif: &sim_motif,
            zoom,
            movement,
            // a replay's recorded clock; offline: the options' round time;
            // online rooms: the room's (both sides run `match_config`); LAN
            // peers keep the motif's
            round_time: harness_round().or(setup.round_time).or_else(|| {
                (setup.net.is_none() || cfg.game.match_wins.is_some())
                    .then_some(cfg.game.round_time)
            }),
            ai: if setup.net.is_none() {
                setup.ai
            } else {
                [0, 0]
            },
            fighter_size,
            seed,
        };
        // (online: the room's, without supports)
        let teams = setup.teams.as_ref();
        let supports = [0, 1].map(|s| teams.and_then(|t| t.supports[s].as_deref()));
        let quick_supports = teams.is_some_and(|t| t.quick_supports);
        let teams = teams.filter(|t| t.is_team());
        // a replay's recorded partner level, else the options'
        // (online: the same for everybody)
        let partner_level = setup.sim.ai_level.unwrap_or(match setup.net {
            None => cfg.game.ai_level,
            Some(_) => ONLINE_PARTNERS,
        });
        let team = teams.map(|t| rugen_sim::headless::TeamSpec {
            mode: t.mode,
            partners: [0, 1].map(|s| t.partners[s].iter().map(PathBuf::as_path).collect()),
            partner_ai: partner_ai(setup.ai, partner_level),
        });
        let mut world = rugen_sim::headless::build_supported_world(&spec, team.as_ref(), supports)
            .with_context(|| format!("{} vs {}", setup.p1.display(), setup.p2.display()))?;
        if quick_supports {
            world.quick_supports();
        }
        let picked = picked.filter(|_| colours);
        if colours {
            world.set_colours(picked.unwrap_or_default());
        }
        // the room's ROUNDS (online; the same on both sides and in the server's re-simulation)
        if let Some(w) = cfg.game.match_wins.filter(|_| setup.net.is_some()) {
            world.round.config.match_wins = w;
        }
        // a replay of an online match: the room's ROUNDS as it was played
        if let Some(w) = setup.sim.match_wins.filter(|_| setup.net.is_none()) {
            world.round.config.match_wins = w;
        }
        // dizzy, guard break, Just Defend: a recording's own (none for one
        // made before them), offline the options'; online the server's (the
        // official one, and LAN, play without: see `fightrules`)
        let combat = if setup.net.is_some() || online_rules {
            let c = setup.sim.combat.unwrap_or_default();
            CombatRules {
                root_power: root_power || c.root_power,
                ..c
            }
        } else if setup.sim.movement.is_some() {
            setup.sim.combat.unwrap_or_default()
        } else {
            CombatRules {
                dizzy: cfg.game.dizzy,
                guard_break: cfg.game.guard_break,
                just_defend: cfg.game.just_defend,
                assist: cfg.game.assist,
                assist_wide: true,
                tag_dash: cfg.game.tag_dash,
                more_ctrls: true,
                root_power: true,
                power_share: true,
                burst: cfg.game.burst,
                counter: cfg.game.burst,
                clash: cfg.game.clash,
                wall_hit: cfg.game.wall_hit,
                critical: cfg.game.critical,
                dash_cancel: cfg.game.dash_cancel,
                rush_dash: cfg.game.rush_dash,
                rush_impact: cfg.game.rush_impact,
                flow_grid: cfg.game.flow_grid,
                vow: cfg.game.vow,
                excel_drive: cfg.game.excel_drive,
                roman_cancel: cfg.game.roman_cancel,
                heat_drive: cfg.game.heat_drive,
                fury: cfg.game.fury,
                dramatic_zoom: cfg.game.dramatic_zoom,
                duel: cfg.game.duel,
                parry: cfg.game.parry,
                combo_ease: false,
                ease_from: 0,
                scene_most: 0,
                throw_escape: cfg.game.throw_escape,
                limbs: cfg.game.limbs,
                power_break: cfg.game.power_break,
                shadow: cfg.game.shadow,
                items: cfg.game.items,
                meta: cfg.game.meta,
                seasons: cfg.game.seasons,
                turns_bonus: cfg.game.turns_bonus,
                chain_limit: cfg.game.chain_limit,
                chain_beat: cfg.game.chain_beat,
                reverse_beat: cfg.game.reverse_beat,
                chain_link: cfg.game.chain_link,
                wild_counter: cfg.game.wild_counter,
                recovery: cfg.game.recovery,
                super_cancel: cfg.game.super_cancel,
                rush_chain: cfg.game.rush_chain,
                lethal_hit: cfg.game.lethal_hit,
                baroque: cfg.game.baroque,
                dramatic_dodge: cfg.game.dramatic_dodge,
                break_system: cfg.game.break_system,
                critical_blow: cfg.game.critical_blow,
                round_ready: true,
            }
        };
        world.combat = combat.into();
        world.skip.rule = match (skip, online_rules) {
            (false, _) => rugen_sim::skip::Rule::Nobody,
            (true, false) => rugen_sim::skip::Rule::Anybody,
            (true, true) => rugen_sim::skip::Rule::Both,
        };
        // (an arena's items are those the players took along, never drawn by lot)
        if setup.sim.free || setup.sim.brawl {
            let kits = setup.sim.builds.iter().flatten().flatten();
            world.combat.items = kits.clone().any(|b| b.items != [None; 2]);
        }
        world.depth.on = setup.sim.depth && setup.net.is_none();
        // (between devices only as the room says it)
        let seated = setup.sim.seats > 0;
        let floor = setup.net.is_none() || seated;
        world.free = rugen_sim::free::Free::new(setup.sim.free && floor);
        if (setup.sim.brawl || setup.sim.free) && floor {
            let ground = visual.as_ref().and_then(|v| v.ground(world.stage.width));
            let ground = ground.map(std::sync::Arc::new);
            if setup.sim.brawl {
                world.free = rugen_sim::free::Free::brawl(ground);
            } else {
                world.free.ground = ground;
            }
        }
        let [a, b] = setup.sim.builds.unwrap_or_default();
        world.free.builds = [a, b, None, None];
        if seated {
            world.sit(setup.sim.sits(), ARENA_CPU);
            let own = match &setup.net {
                Some(NetMode::Relay { ticket, .. }) => world.seated(usize::from(ticket.slot)),
                _ => None,
            };
            world.free.seat = own;
        }
        let again = setup.sim.again || crate::training::applies(setup);
        world.free.again = again;
        // stronger and weaker fighters: a recording's own, else the panel's;
        // never online, where the server simulates the fight again
        let tuned = if setup.sim.movement.is_some() {
            setup.sim.tuned
        } else if setup.net.is_none() && !online_rules {
            crate::tune::of_panel(&world)
        } else {
            None
        };
        if let Some(t) = &tuned {
            crate::tune::apply(&mut world, t);
        }
        let painted = if setup.sim.movement.is_some() {
            setup.sim.painted
        } else if setup.net.is_none() && !online_rules {
            crate::paint::of_world(&world)
        } else {
            None
        };
        world.free.paint = painted.map(|p| p.to_vec()).unwrap_or_default();
        // what a recording of this match must play with
        let sim_rules = SimRules {
            zoom: Some([zoom.0, zoom.1]),
            movement: Some(movement.into()),
            online: online_rules,
            match_wins: online_rules.then_some(world.round.config.match_wins),
            ai_level: teams.is_some().then_some(partner_level),
            colours,
            depth: world.depth.on,
            free: world.free.on,
            brawl: world.free.brawl,
            builds: setup.sim.builds,
            seats: setup.sim.seats,
            skip,
            again,
            picked,
            combat: (combat != CombatRules::default()).then_some(combat),
            tuned,
            painted,
        };
        // a CHALLENGE run's fight: its rounds and P1's carried life
        if let Some(rules) = setup.run.filter(|_| setup.net.is_none() && teams.is_none()) {
            rules.apply(&mut world);
        }
        harness_perks(&mut world);
        // a match rule for CPU sides; online rooms are human vs human
        world.arena_ai =
            seated || setup.net.is_none() && setup.arena_ai.unwrap_or(cfg.game.arena_ai);
        for d in &world.data {
            for w in &d.warnings {
                log::debug!("{}: {w}", d.name);
            }
        }
        if setup.tutorial {
            world.round.time_left = -1;
        }
        log::info!("{} vs {}", world.data[0].name, world.data[1].name);

        // stage music (Ikemen `parseMusicSection`): the stage's folder, the
        // game root (`sound/x.mp3`), `sound/`; a converted stage keeps its
        // files at its root, so `stages/x.mp3` is also looked for by name
        let mut bgm_missing = None;
        let (bgm, bgm_volume) = setup
            .stage
            .as_ref()
            .and_then(|p| {
                let def = rugen_formats::def::Def::open(p).ok()?;
                let music = def.section("music")?;
                let name = music.raw("bgmusic")?.trim().replace('\\', "/");
                if name.is_empty() {
                    return None;
                }
                // percent (Ikemen `bgmvolume`, 100 = as recorded), never louder
                let volume = music
                    .f32("bgmvolume")
                    .map_or(1.0, |v| (v / 100.0).clamp(0.0, 1.0));
                let root = data_dir.parent().unwrap_or(data_dir);
                let stage_dir = p.parent().unwrap_or(Path::new("."));
                let base = Path::new(&name).file_name().map(PathBuf::from);
                let mut tries = vec![
                    stage_dir.join(&name),
                    root.join(&name),
                    root.join("sound").join(&name),
                ];
                tries.extend(base.map(|b| stage_dir.join(b)));
                let Some(path) = tries.into_iter().find(|c| rugen_formats::vfs::exists(c)) else {
                    log::info!("stage music {name:?} not found");
                    bgm_missing = Some(name);
                    return None;
                };
                log::debug!("stage music {}", path.display());
                Some((Some(path), volume))
            })
            .unwrap_or((None, 1.0));
        let lifebar = match crate::lifebar::Lifebar::load(motif, data_dir) {
            Ok(mut lb) => {
                lb.text_scale = cfg.video.fight_text.hud();
                Some(lb)
            }
            Err(e) => {
                log::warn!("fight.def HUD not loaded: {e:#}");
                None
            }
        };
        Ok(Self {
            sim_rules,
            world,
            banks: SoundBanks::new(),
            prefetched: false,
            flee_menu: None,
            early: None,
            ranked: None,
            chars: Vec::new(),
            decoder: Default::default(),
            warm_queue: Default::default(),
            net,
            net_status: String::new(),
            smooth: Default::default(),
            paused: false,
            start_held: [0; 2],
            viewer: Viewer::default(),
            step: false,
            zoom: 1.0,
            show_boxes: false,
            hud_hidden: false,
            debugger: None,
            debug: true,
            banner: None,
            announce: Default::default(),
            fight_msgs: cfg.game.fight_messages.then(Default::default),
            fx: crate::fightfx::FightFx::new(&cfg.video),
            show: crate::show::Show::new(&cfg.video),
            board: cfg.video.board.then(Default::default),
            cues: crate::sfx::Cues::new(
                cfg.video.narrator_voice,
                cfg.video.rule_sounds,
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.subsec_millis()),
            ),
            fight_called: false,
            text_size: cfg.video.fight_text,
            view_in: cfg.camera.view_in.unwrap_or(cfg.camera.zoom_in),
            fighter_zoom: cfg.video.fighter_zoom,
            on_glass: false,
            aura: None,
            aside: 0.0,
            stage_visual: visual,
            lifebar,
            over_ticks: 0,
            leave: false,
            record: None,
            playback: None,
            stream: match &setup.net {
                Some(NetMode::Stream(f)) => Some((f.clone(), 0, false)),
                _ => None,
            },
            catching: false,
            overlay: std::env::var_os("RUGEN_OVERLAY").is_some(),
            input_history: [Vec::new(), Vec::new()],
            reload: match setup.net {
                // online: both sides must keep the data they agreed on
                Some(_) => None,
                None => {
                    let watch: Vec<(usize, Watch)> = [(0usize, &setup.p1), (1, &setup.p2)]
                        .into_iter()
                        .filter(|(i, _)| *i == 0 || setup.p2 != setup.p1)
                        .filter_map(|(i, p)| Watch::of(p).map(|w| (i, w)))
                        .collect();
                    (!watch.is_empty()).then(|| {
                        spawn_reload_watcher(
                            watch,
                            [setup.p1.clone(), setup.p2.clone()],
                            data_dir.to_path_buf(),
                        )
                    })
                }
            },
            setup: setup.clone(),
            gpu_dirty: Vec::new(),
            bgm,
            bgm_missing,
            bgm_volume,
            tutorial: None,
            start_label: t("common.start").into(),
            tag_labels: ["TAG".into(), "TAG".into()],
            arena_caps: [["X".into(), "B".into()], ["X".into(), "B".into()]],
            stats_recorded: false,
            training: None,
            dash_taps: [None, None],
            run_hud: None,
            edits: Default::default(),
            clock_before: None,
            edit_plan: Vec::new(),
            feel: Default::default(),
            feel_plan: Vec::new(),
            build: None,
            own_cam: None,
            turns: Default::default(),
            lessons_over: 0,
        })
    }

    /// An arena fight (`[Arena]` stage rules or ARENA mode): the HUD shows
    /// fighter cards along the bottom instead of the long life bars.
    pub fn is_arena(&self) -> bool {
        let a = &self.world.stage.arena;
        self.setup.mode == Some(crate::game::Mode::Arena) || a.stocks > 0 || a.blastzone.is_some()
    }

    pub fn is_tutorial(&self) -> bool {
        self.tutorial.is_some()
    }

    /// Training: the LESSONS are running (Esc leaves them, not the match).
    pub fn in_lessons(&self) -> bool {
        self.tutorial.as_ref().is_some_and(|t| t.lessons)
    }

    /// Training pause menu → LESSONS: the tutorial's steps for P1's fighter
    /// against the dummy, `keys` naming P1's buttons. The recorder stops.
    pub fn start_lessons(&mut self, keys: &crate::keylabel::Labels) {
        let Some(t) = self.training.as_mut() else {
            return;
        };
        t.stop_recording();
        t.rec = crate::training::Rec::Idle;
        let Some(data) = self
            .world
            .players
            .first()
            .and_then(|p| self.world.data.get(p.data))
        else {
            return;
        };
        let mut lessons = crate::tutorial::Tutorial::new(data, keys);
        lessons.lessons = true;
        log::info!("training: lessons started");
        self.tutorial = Some(lessons);
        self.lessons_over = 0;
    }

    /// The LESSONS' clock edit turning on or off (`stop`): note the round
    /// clock before it stops; when it ends, Training's own clock again (the
    /// time that was left, or a full clock if the round changed meanwhile;
    /// infinite stays infinite). Runs on the edit's change, so a training
    /// replay does the same.
    fn lessons_clock(&mut self, stop: bool) {
        let r = &mut self.world.round;
        if stop && !self.edits.no_clock {
            self.clock_before = Some((r.round_no, r.time_left));
        } else if !stop
            && self.edits.no_clock
            && let Some((round, left)) = self.clock_before.take()
            && r.time_left < 0
        {
            let full = if r.config.round_time > 0 {
                r.config.round_time * r.config.frames_per_count
            } else {
                -1
            };
            r.time_left = if round == r.round_no { left } else { full };
        }
    }

    /// Leave the LESSONS: free training again.
    pub fn end_lessons(&mut self) {
        if self.in_lessons() {
            self.tutorial = None;
            self.lessons_over = 0;
        }
    }

    pub fn setup_ids(&self) -> [String; 2] {
        self.setup.ids.clone()
    }

    /// Re-upload palettes/textures for data slots touched by a hot reload.
    pub fn refresh_gpu(&mut self, r: &mut Renderer) {
        if self.chars.is_empty() {
            self.init_gpu(r);
            return;
        }
        for i in std::mem::take(&mut self.gpu_dirty) {
            let Some(d) = self.world.data.get(i) else {
                continue;
            };
            let palettes = vec![None; d.sff.palettes.len().max(1)];
            if let Some(cg) = self.chars.get_mut(i) {
                cg.free_gpu(r);
                cg.palettes = palettes;
            }
            self.decoder.forget(i);
        }
    }

    /// Give back everything the match uploaded: the fighters' and fightfx
    /// sprites and palettes, the stage's, the lifebar's sheet and fonts.
    /// Drawing again after this uploads again (`init_gpu`), so a match left
    /// by any path frees its GPU memory and none of it outlives the fight.
    pub fn release_gpu(&mut self, r: &mut Renderer) {
        for cg in self.chars.iter_mut() {
            cg.free_gpu(r);
        }
        self.chars.clear();
        self.gpu_dirty.clear();
        if let Some(sv) = self.stage_visual.as_mut() {
            sv.free_gpu(r);
        }
        if let Some(lb) = self.lifebar.as_mut() {
            lb.release_gpu(r);
        }
    }

    /// Take in a character the watcher thread reloaded because its source
    /// files changed on disk (creator workflow); the main thread never
    /// walks or hashes a folder itself.
    fn check_reload(&mut self) {
        let Some((rx, _)) = &self.reload else {
            return;
        };
        while let Ok((slot, loaded)) = rx.try_recv() {
            match loaded {
                Ok(d) => {
                    for w in &d.warnings {
                        log::debug!("{}: {w}", d.name);
                    }
                    log::info!("reloaded {}", d.name);
                    // both slots share data when the same character fights itself
                    for (i, slot_data) in self.world.data.iter_mut().enumerate() {
                        if i == slot || (self.setup.p1 == self.setup.p2 && i < 2) {
                            *slot_data = d.clone();
                            self.gpu_dirty.push(i);
                            self.banks.renew(i);
                        }
                    }
                }
                Err(e) => log::error!("reload failed: {e}"),
            }
        }
    }

    /// Upload palettes once the renderer exists.
    pub fn init_gpu(&mut self, r: &mut Renderer) {
        if !self.chars.is_empty() {
            return;
        }
        let mut sffs: Vec<&rugen_formats::sff::Sff> =
            self.world.data.iter().map(|d| &d.sff).collect();
        if let Some(fx) = &self.world.fx {
            sffs.push(&fx.sff);
        }
        self.chars = sffs
            .iter()
            .map(|sff| CharGpu {
                textures: HashMap::new(),
                shared: Default::default(),
                // uploaded when a sprite first needs one: a G6 fighter
                // carries hundreds, a fight uses a few
                palettes: vec![None; sff.palettes.len().max(1)],
            })
            .collect();
        if let Some(sv) = self.stage_visual.as_mut() {
            sv.init_gpu(r);
        }
        self.warm_queue = self.common_sprites();
    }

    /// AIR actions every fight is likely to show: the standard ones (0–199:
    /// stand, walk, jump, guard, hit...), 5000–5999 (hit, fall, lie,
    /// dizzy...), 9000–9999 (portraits, win poses, taunt).
    fn is_common_action(no: i32) -> bool {
        matches!(no, 0..=199 | 5000..=5999 | 9000..=9999)
    }

    /// The sprites of each fighter's common actions, then the whole fightfx
    /// (hit sparks come with the first hit), in action order, each once.
    fn common_sprites(&self) -> std::collections::VecDeque<crate::sprites::SpriteKey> {
        let mut seen = std::collections::HashSet::new();
        let mut out = std::collections::VecDeque::new();
        let mut push = |slot: usize, sff: &rugen_formats::sff::Sff, g: i32, n: i32| {
            if let (Ok(g), Ok(n)) = (u16::try_from(g), u16::try_from(n))
                && sff.get(g, n).is_some()
                && seen.insert((slot, g, n))
            {
                out.push_back((slot, g, n));
            }
        };
        for (slot, d) in self.world.data.iter().enumerate() {
            for (no, a) in &d.air.actions {
                if !Self::is_common_action(*no) {
                    continue;
                }
                for f in &a.frames {
                    push(slot, &d.sff, f.group, f.number);
                }
            }
        }
        if let Some(fx) = &self.world.fx {
            let slot = self.world.data.len();
            for a in fx.air.actions.values() {
                for f in &a.frames {
                    push(slot, &fx.sff, f.group, f.number);
                }
            }
        }
        out
    }

    /// Put decoded pixels of `key` on the GPU unless its sprite is there
    /// already (needed and decoded on the spot meanwhile).
    fn adopt(
        &mut self,
        r: &mut Renderer,
        key: crate::sprites::SpriteKey,
        px: &Pixels,
        budget: &mut crate::sprites::Budget,
    ) {
        let (slot, g, n) = key;
        let Some(cg) = self.chars.get(slot) else {
            return;
        };
        if cg.textures.contains_key(&(g, n)) {
            return;
        }
        let Some(spr) = sff_of(&self.world, slot).and_then(|s| s.get(g, n)) else {
            return;
        };
        let cg = &mut self.chars[slot];
        let up = match crate::sprites::shared_upload(spr, &cg.shared) {
            Some(up) => up,
            None => {
                budget.spent(crate::sprites::texture_bytes(spr));
                crate::sprites::upload_pixels(r, spr, px, &mut cg.shared)
            }
        };
        cg.textures.insert((g, n), Some(up));
    }

    /// Get `key` onto the GPU ahead of its draw: packed sprites go to the
    /// decoder thread (uploaded later by [`Match::prefetch`]), the rest
    /// (shared data, folder fighters' decoded pixels) go up now when
    /// `budget` allows.
    fn request(
        &mut self,
        r: &mut Renderer,
        key: crate::sprites::SpriteKey,
        budget: &mut crate::sprites::Budget,
    ) {
        let (slot, g, n) = key;
        let Some(cg) = self.chars.get(slot) else {
            return;
        };
        if cg.textures.contains_key(&(g, n)) || self.decoder.knows(key) {
            return;
        }
        let Some(spr) = sff_of(&self.world, slot).and_then(|s| s.get(g, n)) else {
            return;
        };
        if let Some(up) = crate::sprites::shared_upload(spr, &cg.shared) {
            self.chars[slot].textures.insert((g, n), Some(up));
            return;
        }
        if matches!(spr.pixels, Pixels::Packed(_)) {
            self.decoder.request(key, spr);
            return;
        }
        if !budget.left() {
            return;
        }
        budget.spent(crate::sprites::texture_bytes(spr));
        let cg = &mut self.chars[slot];
        let up = crate::sprites::upload_pixels(r, spr, &spr.pixels, &mut cg.shared);
        cg.textures.insert((g, n), Some(up));
    }

    /// Ask for every sprite of `action` (from `air_slot`'s AIR, drawn with
    /// `slot`'s sheet): what a fighter, explod or projectile shows next.
    fn request_action(
        &mut self,
        r: &mut Renderer,
        slot: usize,
        air_slot: usize,
        action: i32,
        budget: &mut crate::sprites::Budget,
    ) {
        let air = match self.world.data.get(air_slot) {
            Some(d) => &d.air,
            None => match &self.world.fx {
                Some(fx) if air_slot == self.world.data.len() => &fx.air,
                _ => return,
            },
        };
        let Some(a) = air.get(action) else {
            return;
        };
        let keys: Vec<crate::sprites::SpriteKey> = a
            .frames
            .iter()
            .filter_map(|f| {
                Some((
                    slot,
                    u16::try_from(f.group).ok()?,
                    u16::try_from(f.number).ok()?,
                ))
            })
            .collect();
        for key in keys {
            self.request(r, key, budget);
        }
    }

    /// Sprite uploads ahead of their draw, as far as `budget` goes this
    /// frame: what the decoder thread finished, then the rest of the
    /// animations on screen (the next frames of a super are decoded while
    /// its first ones show), the stage and HUD, then the common actions.
    /// A sprite drawn before its pixels are back is decoded on the spot
    /// (`sprite_from`), as before: nothing is ever skipped.
    pub fn prefetch(&mut self, r: &mut Renderer, mut budget: crate::sprites::Budget) {
        self.init_gpu(r);
        while budget.left() {
            let Some((key, px)) = self.decoder.take() else {
                break;
            };
            self.adopt(r, key, &px, &mut budget);
        }
        // look ahead: the whole action of everything on screen
        let mut wanted: Vec<(usize, usize, i32)> = Vec::new();
        for p in &self.world.players {
            if !p.removed && !p.anim_none {
                wanted.push((p.data, p.anim_owner, p.anim.action));
            }
        }
        let fx_slot = self.world.data.len();
        for e in &self.world.explods {
            if !e.removed {
                let slot = match e.src {
                    AnimSrc::Player(d) => d,
                    AnimSrc::Fx => fx_slot,
                };
                wanted.push((slot, slot, e.anim.action));
            }
        }
        for pr in &self.world.projs {
            if !pr.removed && pr.anim_no >= 0 {
                let d = self.world.players[pr.owner].data;
                wanted.push((d, d, pr.anim_no));
            }
        }
        wanted.dedup();
        for (slot, air_slot, action) in wanted {
            self.request_action(r, slot, air_slot, action, &mut budget);
        }
        if let Some(sv) = self.stage_visual.as_mut() {
            sv.warm(r, &mut budget);
        }
        if let Some(lb) = self.lifebar.as_mut() {
            lb.warm(r, &mut budget);
        }
        // the common actions trickle behind: the decoder keeps a little
        // ahead of the uploads so a sprite needed now is not queued behind
        // a long list
        while budget.left() && self.decoder.in_flight() < Self::WARM_AHEAD {
            let Some(key) = self.warm_queue.pop_front() else {
                break;
            };
            self.request(r, key, &mut budget);
        }
    }

    /// Decoded bytes the common-action trickle keeps in flight at most.
    const WARM_AHEAD: usize = 4 << 20;

    /// Advance one tick with both players' inputs. Returns false when the
    /// frame did not advance (paused, or netplay waiting on the peer).
    pub fn tick(&mut self, inputs: [Buttons; 2], audio: &mut Option<Audio>) -> bool {
        if let Some(a) = audio.as_mut()
            && !self.prefetched
        {
            self.prefetched = true;
            self.prefetch_sounds(a);
        }
        if self.paused && !self.step {
            return false;
        }
        // the debugger's slow motion: only every nth tick moves (a STEP always)
        if !self.step && self.debugger.as_mut().is_some_and(|d| !d.gate()) {
            return false;
        }
        self.step = false;
        // the other player left: the victory over the frozen fight, then out
        if let Some((_, t)) = self.early.as_mut() {
            *t += 1;
            let skip = inputs.iter().any(|b| b.a || b.s);
            if *t > EARLY_LINGER || (*t > 60 && skip) {
                self.leave = true;
            }
            return true;
        }
        self.check_reload();
        let rows = self.sim_rules.rows();
        let mut second = [Buttons::default(); 2];
        let pair = |f: [u16; 2]| f.map(Buttons::from_bits);
        let mut inputs = inputs;
        for (b, held) in inputs.iter_mut().zip(&mut self.start_held) {
            b.s |= *held > 0;
            *held = held.saturating_sub(1);
        }
        if let Some((feed, cursor, started)) = self.stream.as_mut() {
            // (every row of the frame has to be there)
            let at = *cursor * rows;
            let all = feed.frame(at).zip(feed.frame(at + rows - 1));
            match all {
                Some((f, g)) => {
                    (inputs, second) = (pair(f), pair(g));
                    *cursor += 1;
                    *started = true;
                }
                None if feed.status().1 => {
                    self.leave = true;
                    return false;
                }
                None => return false,
            }
        }
        if let Some((frames, cursor)) = self.playback.as_mut() {
            let at = *cursor * rows;
            match frames.get(at).copied().zip(frames.get(at + rows - 1)) {
                Some((f, g)) => {
                    (inputs, second) = (pair(f), pair(*g));
                    *cursor += 1;
                }
                None => self.leave = true,
            }
        }
        // (an arena's floor has runs of its own)
        if self.stream.is_none() && self.playback.is_none() && !self.world.in_free() {
            for (i, (b, taps)) in inputs.iter_mut().zip(&mut self.dash_taps).enumerate() {
                let p = self.world.side_leader(i).unwrap_or(i);
                let data = &self.world.data[self.world.players[p].data];
                let taps = taps.get_or_insert_with(|| crate::dashtap::DashTap::new(&data.cmd));
                *b = taps.feed(*b);
            }
        }
        // TRAINING: the dummy's inputs (recording, playback, guard); never
        // while a replay plays (it holds what this produced)
        if self.playback.is_none()
            && self.net.is_none()
            && let Some(t) = self.training.as_mut()
            && let Some(view) = crate::training::DummyView::of(&self.world)
        {
            t.lessons = self.tutorial.is_some();
            inputs = t.inputs_for(inputs, view);
        }
        // TAG belongs to offline Tag teams: never on the wire (an arena jumps
        // with it, and its buttons say how our camera is turned)
        if let Some(b) = self.seat_word(inputs[0]) {
            inputs = [b; 2];
        } else if self.net.is_some() {
            for b in &mut inputs {
                b.t = false;
            }
        }
        // the training lab's world edits (offline): its settings, or a
        // training replay's; a recording notes every change with its frame
        if self.net.is_none() {
            let want = match (&self.playback, &self.training) {
                (Some((_, cursor)), _) => {
                    crate::training::Edits::at(&self.edit_plan, cursor.saturating_sub(1) as u32)
                }
                (None, Some(t)) => t.edits(),
                (None, None) => crate::training::Edits::default(),
            };
            if want != self.edits {
                if let Some(rec) = self.record.as_mut() {
                    rec.edits.push((rec.inputs.len() as u32, want));
                }
                self.lessons_clock(want.no_clock);
                want.switch_cpu(&self.edits, &mut self.world);
                let width = self.world.stage.width;
                let ground = || self.stage_visual.as_ref().and_then(|v| v.ground(width));
                want.switch_depth(&self.edits, &mut self.world, ground);
                self.edits = want;
            }
            self.edits.apply(&mut self.world);
            let want = match &self.playback {
                Some((_, cursor)) => {
                    let now = cursor.saturating_sub(1) as u32;
                    let on = self.feel_plan.iter().rev().find(|(at, _)| *at <= now);
                    on.map_or_else(Default::default, |(_, f)| *f)
                }
                None => self.feel,
            };
            if self.world.in_free() && !self.world.free.is_net() && want != self.world.free.feel {
                if let Some(rec) = self.record.as_mut() {
                    rec.feels.push((rec.inputs.len() as u32, want));
                }
                self.world.free.feel = want;
            }
        }
        if let Some(rec) = self.record.as_mut() {
            rec.inputs.push([inputs[0].bits(), inputs[1].bits()]);
        }
        for (h, b) in self.input_history.iter_mut().zip(inputs) {
            h.push(b);
            if h.len() > 24 {
                h.remove(0);
            }
        }
        let advanced = match self.net.as_mut() {
            Some(net) => {
                net.poll();
                let shown = crate::smooth::positions(&self.world);
                match net.advance(&mut self.world, inputs) {
                    Ok(adv) => {
                        let corrected = adv.corrected.as_deref().map(crate::smooth::positions);
                        if adv.new_frames > 0 {
                            self.turns.push_back(inputs[0].v);
                        }
                        // (a floor has places of its own)
                        if !self.world.in_free() && (adv.new_frames > 0 || corrected.is_some()) {
                            self.smooth.tick(&shown, corrected.as_deref());
                        }
                        for n in &adv.notices {
                            // once per episode: a stall says "waiting for
                            // remote" every tick until it ends
                            if *n != self.net_status {
                                log::info!("netplay: {n}");
                            }
                            self.net_status = n.clone();
                        }
                        let st = net.stats();
                        if st.synchronized && adv.notices.is_empty() {
                            self.net_status = format!(
                                "{} ping {} ms  delay {}  rollbacks {}  ahead {}",
                                st.path.label(),
                                st.ping_ms,
                                st.input_delay,
                                st.rollbacks,
                                st.frames_ahead
                            );
                        }
                        let moved = adv.new_frames > 0;
                        let gone = net.peer_exit();
                        self.handle_events(adv.events, audio);
                        if let Some(e) = gone {
                            if self.world.round.match_over {
                                // it left after the end: nothing to wait for
                                self.over_ticks = self.over_ticks.max(150);
                                self.leave = true;
                            } else if self.can_flee() {
                                log::info!("netplay: the other player is gone ({e:?})");
                                self.flee_menu = None;
                                self.early = Some((EarlyEnd::PeerGone(e), 0));
                                self.net_status.clear();
                            }
                        }
                        moved
                    }
                    Err(e) => {
                        log::error!("netplay: {e}");
                        self.net_status = format!("netplay error: {e}");
                        self.net = None;
                        false
                    }
                }
            }
            None => {
                // a panicking character is disabled instead of taking the match down
                let all = [inputs[0], inputs[1], second[0], second[1]];
                if let Some(culprit) = self.world.step_checked(&all[..2 * rows]) {
                    log::error!(
                        "P{} crashed the simulation and was disabled; see `rugen verify`",
                        culprit + 1
                    );
                }
                let ev = self.world.events.clone();
                self.handle_events(ev, audio);
                true
            }
        };
        if !advanced {
            return false;
        }
        if let Some(me) = self.world.free.seat {
            self.own_cam = Some(self.world.free_own(self.own_cam, me, &self.feel));
        }
        if let Some(d) = self.debugger.as_mut() {
            d.record(&self.world);
        }
        // the training lab measures what the step did (reads the world only)
        if let Some(t) = self.training.as_mut() {
            t.observe(&self.world);
        }
        if let Some(sv) = self.stage_visual.as_mut() {
            sv.round_started(self.world.round.round_no);
            // the stage stands still under a Pause / SuperPause (pausebg)
            if self.world.pausetime <= 0 && self.world.supertime <= 0 {
                sv.step();
            }
        }
        if let Some(lb) = self.lifebar.as_mut() {
            lb.step();
        }
        if let Some((_, t)) = self.banner.as_mut() {
            *t -= 1;
        }
        if self.banner.as_ref().is_some_and(|(_, t)| *t <= 0) {
            self.banner = None;
        }
        for a in &mut self.announce {
            a.retain_mut(|(_, t)| {
                *t -= 1;
                *t > 0
            });
        }
        if self.training.is_none()
            && self.tutorial.is_none()
            && let Some(b) = self.board.as_mut()
        {
            b.observe(&self.world);
            if b.lands() {
                self.cues.rule(crate::board::Board::SOUND);
            }
        }
        self.fx.observe(&self.world);
        self.cues.step(!self.fight_called);
        for (side, key) in self.show.observe(&self.world) {
            self.call_out(side, t(key));
        }
        if let Some(f) = self.fight_msgs.as_mut() {
            for (side, key) in f.observe(&self.world) {
                self.cues.call_out(key);
                self.call_out(side, t(key));
            }
        }
        self.narrate(audio);
        self.play_cues(audio);
        if harness_lowlife()
            && self.world.round.round_state() == 2
            && let Some(p2) = self.world.side_leader(1)
            && self.world.players[p2].life > 1
        {
            self.world.players[p2].life = 1;
        }
        harness_states(&mut self.world);
        if self.world.round.match_over {
            self.over_ticks += 1;
            // linger on the win pose, then hand over to the result screen
            let linger = if self.board_up() { 240 } else { 150 };
            if self.over_ticks > linger || (self.over_ticks > 30 && (inputs[0].s || inputs[1].s)) {
                self.leave = true;
            }
        }
        if let Some(t) = self.tutorial.as_mut() {
            // a tutorial match has no clock (the LESSONS stop it through the
            // training edits, which a replay records)
            if !t.lessons && self.world.round.time_left >= 0 {
                self.world.round.time_left = -1;
            }
            t.tick(&self.world);
            // completed LESSONS: free training again after a moment
            if t.lessons && t.finished {
                self.lessons_over += 1;
            }
        }
        if self.lessons_over > LESSONS_LINGER {
            self.end_lessons();
        }
        // content warnings (a character asking for a missing action, ...):
        // debug level, a normal session log stays readable
        for w in self.world.warnings.drain(..) {
            log::debug!("{w}");
        }
        true
    }

    /// What goes to the other devices in an arena between them: what we bring
    /// at first, then the buttons and the next step of our camera. The word
    /// counts a few ticks from now (the input delay).
    fn seat_word(&mut self, b: Buttons) -> Option<Buttons> {
        use rugen_sim::seat;
        let net = self.net.as_ref().filter(|n| !n.is_spectator())?;
        if !self.world.free.is_net() {
            return None;
        }
        let (k, delay) = (net.local_handle(), net.stats().input_delay);
        let at = self.world.frame + delay as u32;
        if at < seat::OPENING {
            let brings = seat::Brings {
                build: self.build.unwrap_or_default(),
                feel: self.feel,
            };
            return Some(brings.word(at));
        }
        while self.turns.len() > delay {
            self.turns.pop_front();
        }
        let known = self.world.seat_known(k);
        let known = self.turns.iter().fold(known, |n, v| seat::turned(n, *v));
        let yaw = self.own_cam.map_or(0.0, |c| c.yaw);
        Some(seat::honest(Buttons {
            v: seat::turn(known, yaw),
            ..b
        }))
    }

    /// The fighter of who plays here (the first side's, offline).
    pub fn own_fighter(&self) -> usize {
        let seat = self.world.free.seat;
        seat.or_else(|| self.world.side_leader(0)).unwrap_or(0)
    }

    /// Our own fighter's file, in an arena between devices whose build we
    /// were not told yet.
    pub fn wants_build(&self) -> Option<&Path> {
        let seat = self.world.free.seat.filter(|_| self.build.is_none())?;
        let s = &self.setup;
        let teams = s.teams.as_ref();
        Some(match seat {
            0 => &s.p1,
            1 => &s.p2,
            n => teams?.partners[n % 2].first()?,
        })
    }

    /// A player pressed START (not a fighter button): skips a tutorial
    /// step / leaves a finished tutorial, skips the win pose and the
    /// early-end linger.
    /// Returns true when START was used up (it ended a training recording,
    /// or a tutorial / the LESSONS took it).
    pub fn start_pressed(&mut self, side: usize) -> bool {
        if self.training.as_mut().is_some_and(|t| t.stop_recording()) {
            return true;
        }
        // a tutorial (or the LESSONS) takes START: skip a step, leave at the end
        if self
            .tutorial
            .as_ref()
            .is_some_and(|t| t.finished && t.lessons)
        {
            self.end_lessons();
            return true;
        } else if let Some(t) = self.tutorial.as_mut() {
            if t.finished {
                self.leave = true;
            } else {
                t.skip();
            }
            return true;
        }
        if self.playback.is_none() && self.stream.is_none() && self.before_fight() {
            // (online every control here is the one seat's)
            let mine = |s: usize| self.net.is_some() || s == side.min(1);
            self.start_held = [0, 1].map(|s| if mine(s) { START_HELD } else { 0 });
            return true;
        }
        if self.world.round.match_over && self.over_ticks > 30 {
            self.leave = true;
        }
        if self.early.as_ref().is_some_and(|(_, t)| *t > 60) {
            self.leave = true;
        }
        false
    }

    /// Does START mean something to the fighters before the fight: a colour
    /// to confirm, or a presentation to end?
    fn before_fight(&self) -> bool {
        self.world.presented().is_some() || (0..2).any(|s| self.world.choosing(s))
    }

    pub fn setup(&self) -> &FightSetup {
        &self.setup
    }

    pub fn is_net(&self) -> bool {
        self.net.is_some()
    }

    /// The fighter this device plays looks right (the pad's macros turn
    /// "forward" into a direction with it).
    pub fn faces_right(&self) -> bool {
        if let Some(i) = self.world.free.seat {
            return self.world.players.get(i).is_none_or(|p| p.facing >= 0.0);
        }
        let side = self.net.as_ref().map_or(0, |n| n.local_handle()).min(1);
        let teams = &self.world.teams;
        let i = if teams.members[side].is_empty() {
            side
        } else {
            teams.leader[side]
        };
        self.world.players.get(i).is_none_or(|p| p.facing >= 0.0)
    }

    /// The score board covers the fight: the buttons make room for it.
    pub fn board_up(&self) -> bool {
        self.board.as_ref().is_some_and(|b| b.up() > 0)
            && self.lifebar.as_ref().is_some_and(|l| l.has_board())
    }

    /// Nobody here plays: a match followed, a replay, or the computer against
    /// itself. The glass stays clear.
    pub fn watched(&self) -> bool {
        let alone = self.net.is_none() && self.training.is_none() && self.tutorial.is_none();
        self.is_watch()
            || self.playback.is_some()
            || self.net.as_ref().is_some_and(|n| n.is_spectator())
            || (alone && self.setup.ai.iter().all(|a| *a > 0))
    }

    /// Turn, tilt or bring nearer the camera of who watches an arena.
    pub fn look(&mut self, seen: crate::touch::glance::Seen) {
        if self.world.in_free() && self.watched() {
            self.viewer.look(&self.world.free.cam, seen);
        }
    }

    /// The same with keys or a pad: the stick turns it, A and B go nearer
    /// and further, C puts it back.
    pub fn look_keys(&mut self, b: Buttons) {
        use crate::touch::glance::Seen;
        let axis = |plus: bool, minus: bool| f32::from(plus) - f32::from(minus);
        let by = [axis(b.r, b.l) * 0.012, axis(b.d, b.u) * 0.016];
        if by != [0.0; 2] {
            self.look(Seen::Turn(by));
        }
        if b.a != b.b {
            self.look(Seen::Near(if b.a { 1.02 } else { 1.0 / 1.02 }));
        }
        if b.c {
            self.look(Seen::Back);
        }
    }

    /// Watching a match from the server's input log.
    pub fn is_watch(&self) -> bool {
        self.stream.is_some()
    }

    /// Watching: frames to simulate this drawn frame ([`crate::watch::steps`]);
    /// 1 otherwise.
    pub fn stream_steps(&mut self) -> usize {
        let Some((feed, cursor, started)) = self.stream.as_ref() else {
            return 1;
        };
        let (have, complete) = feed.status();
        let have = have / self.sim_rules.rows();
        let n = crate::watch::steps(*cursor, have, complete, *started);
        self.catching = n > 1;
        // the stream is over and fully played: the end screen as usual
        if complete && *cursor >= have {
            return 1;
        }
        n
    }

    /// We play one side of a netplay match against a remote player (not a
    /// spectator, not a local sync test).
    pub fn is_netplay_seat(&self) -> bool {
        self.net
            .as_ref()
            .is_some_and(|n| !n.is_synctest() && !n.is_spectator())
    }

    /// The online menu may open / a flee may happen: a netplay seat in a
    /// match still being fought.
    pub fn can_flee(&self) -> bool {
        self.is_netplay_seat() && !self.world.round.match_over && self.early.is_none()
    }

    /// Esc / pad Select in a netplay match: open or close the menu.
    pub fn toggle_flee_menu(&mut self) {
        self.flee_menu = match self.flee_menu {
            None if self.can_flee() => Some(FleeMenu::default()),
            _ => None,
        };
    }

    /// Newly pressed buttons of the local player while the menu is open.
    pub fn flee_menu_input(&mut self, pressed: Buttons) {
        let Some(menu) = self.flee_menu.as_mut() else {
            return;
        };
        match menu.input(pressed) {
            MenuAction::Stay => {}
            MenuAction::Close => self.flee_menu = None,
            MenuAction::Flee => self.flee(),
        }
    }

    /// Forfeit: tell the other player (every path), then leave at once.
    pub fn flee(&mut self) {
        if !self.can_flee() {
            return;
        }
        if let Some(net) = self.net.as_mut() {
            net.flee();
        }
        log::info!("netplay: fled the match at frame {}", self.world.frame);
        self.flee_menu = None;
        self.early = Some((EarlyEnd::Fled, 0));
        self.leave = true;
    }

    /// How the match ended early, if it did.
    pub fn early_end(&self) -> Option<EarlyEnd> {
        self.early.map(|(e, _)| e)
    }

    /// Length of the next tick (online: stretched while ahead of the peer).
    pub fn tick_duration(&self) -> std::time::Duration {
        self.net
            .as_ref()
            .map_or(rugen_net::TICK, Netplay::tick_duration)
    }

    /// What a result report carries: last frame, world checksum and both
    /// players' inputs (the server compares the two reports).
    /// A LAN match's replay header (`side`: ours); the inputs come from the
    /// session when it is saved ([`Match::net_inputs`]). It plays back with
    /// the match's own rules: the host's fighter size, movement, seed and
    /// life, the fixed online camera and the bundled fight.def.
    pub fn lan_recording(&self, side: usize) -> crate::replay::Replay {
        let mut rec = crate::replay::Replay::new(
            &self.setup,
            self.world.fighter_size,
            false,
            self.world.round.config.round_time,
            self.world.seed(),
            self.world.life,
        );
        rec.ai = [0, 0];
        rec.sim = self.sim_rules;
        rec.mode = Some("lan".into());
        rec.online = Some(crate::replay::OnlineMeta {
            server: "lan".into(),
            match_id: 0,
            side: side as u8,
            peer: self.peer_machine(),
        });
        rec
    }

    /// Both players' inputs of every frame simulated so far (rollbacks
    /// corrected), for a netplay seat's replay; empty offline.
    pub fn net_inputs(&self) -> Vec<[u16; 2]> {
        self.net
            .as_ref()
            .map(|n| rugen_proto::stream::inputs_from_bytes(&n.input_log_bytes()))
            .unwrap_or_default()
    }

    /// The other player's machine summary (online / LAN), once it sent one.
    pub fn peer_machine(&self) -> Option<MachineSummary> {
        self.net
            .as_ref()
            .and_then(|n| n.peer_machine())
            .and_then(|s| MachineSummary::decode(&s))
    }

    pub fn evidence(&self) -> rugen_net::online::Evidence {
        let turn = self.net.as_ref().and_then(|n| n.turn_stats());
        rugen_net::online::Evidence {
            frames: self.world.frame,
            checksum: Some(self.world.checksum()),
            inputs: self
                .net
                .as_ref()
                .map(|n| n.input_log_bytes())
                .unwrap_or_default(),
            checksums: self
                .net
                .as_ref()
                .map(|n| n.checksum_log().to_vec())
                .unwrap_or_default(),
            compact: turn.is_some(),
            turn_bytes: turn
                .filter(|s| s.tx_packets > 0)
                .map(|s| (s.rx_wire, s.tx_wire)),
            ending: self.early.map(|(e, _)| e.ending()),
            rounds: Some(self.world.round.wins),
        }
    }

    /// The online menu (RESUME / FLEE, then the question) or the victory
    /// over a fight the other player left.
    fn online_menu(&self) -> Option<crate::hud::Ask> {
        use crate::hud::Ask;
        if let Some((e @ EarlyEnd::PeerGone(_), ticks)) = self.early {
            let key = tf("fight.press_key", &[("key", &self.start_label)]);
            return Some(Ask {
                title: t("fight.you_win").into(),
                line: e.message().into(),
                note: if ticks > 60 { key } else { String::new() },
                won: true,
                ..Default::default()
            });
        }
        let menu = self.flee_menu?;
        let (title, rows, note) = if menu.confirm {
            let note = match self.ranked {
                Some(true) => t("fight.ranked_you_lose_rating"),
                Some(false) => t("fight.casual_recorded_as_a_flee"),
                None => t("fight.it_counts_as_a_loss"),
            };
            (
                t("fight.flee_the_match"),
                [t("common.no"), t("fight.yes_flee")],
                note,
            )
        } else {
            (
                t("fight.match_menu"),
                [t("pause.resume"), t("fight.flee")],
                t("fight.the_fight_goes_on"),
            )
        };
        Some(Ask {
            title: title.into(),
            rows: rows.map(|row| [row.into(), String::new()]).to_vec(),
            at: menu.sel as usize,
            note: note.into(),
            warn: menu.confirm,
            ..Default::default()
        })
    }

    /// [`Match::online_menu`] with the fight.def's fonts when it has them,
    /// else the built-in 3x5 font.
    fn draw_flee_overlay(
        &self,
        r: &mut Renderer,
        hud: &dyn Fn(f32, f32) -> [f32; 2],
        u: f32,
        screen_w: f32,
        screen_h: f32,
        mut lifebar: Option<&mut crate::lifebar::Lifebar>,
    ) {
        let Some(menu) = self.online_menu() else {
            return;
        };
        let cx = screen_w / 2.0;
        let (w, h) = (210.0, if menu.won { 76.0 } else { 92.0 });
        let top = screen_h * 0.5 - h / 2.0;
        // one line centred on `y` (HUD units), shrunk to fit the panel
        let mut text = |r: &mut Renderer, line: &str, y: f32, kind: usize, col: [f32; 4]| {
            // (fight.def font, bank, 3x5 pixel size) per kind: title, row, small
            let (index, bank, px) = [(4, 0, 2.0), (3, 1, 1.4), (1, 5, 1.0)][kind];
            let room = w - 16.0;
            if let Some(lb) = lifebar.as_deref_mut()
                && let Some([tw, th]) = lb.text_size(index, line)
            {
                let k = if tw > room { room / tw } else { 1.0 };
                lb.text_at(r, index, line, hud(cx, y + th * k / 2.0), bank, 0, u * k);
                return;
            }
            let tw = line.chars().count() as f32 * 4.0 * px;
            let px = if tw > room { px * room / tw } else { px };
            draw_text(r, line, hud(cx, y - 2.5 * px), px * u, col);
        };
        // dim the fight, an ink panel with a hard red shadow
        r.rect(hud(0.0, 0.0), hud(screen_w, screen_h), [0.0, 0.0, 0.0, 0.5]);
        r.rect(
            hud(cx - w / 2.0 + 5.0, top + 5.0),
            hud(cx + w / 2.0 + 5.0, top + h + 5.0),
            [0.86, 0.12, 0.12, 1.0],
        );
        r.rect(
            hud(cx - w / 2.0, top),
            hud(cx + w / 2.0, top + h),
            [0.04, 0.04, 0.05, 0.96],
        );
        r.rect_outline(
            hud(cx - w / 2.0, top),
            hud(cx + w / 2.0, top + h),
            1.5 * u,
            [0.95, 0.94, 0.89, 1.0],
        );
        let white = [1.0, 1.0, 1.0, 1.0];
        let grey = [0.7, 0.7, 0.72, 1.0];
        let red = [1.0, 0.3, 0.25, 1.0];
        if menu.won {
            text(r, &menu.title, top + 20.0, 0, [1.0, 0.85, 0.3, 1.0]);
            text(r, &menu.line, top + 42.0, 1, white);
            if !menu.note.is_empty() {
                text(r, &menu.note, top + 62.0, 2, grey);
            }
            return;
        }
        text(r, &menu.title, top + 15.0, 1, white);
        r.rect(
            hud(cx - w / 2.0 + 10.0, top + 26.0),
            hud(cx + w / 2.0 - 10.0, top + 27.0),
            [0.95, 0.94, 0.89, 0.5],
        );
        for (i, [row, _]) in menu.rows.iter().enumerate() {
            let y = top + 41.0 + i as f32 * 18.0;
            let on = menu.at == i;
            if on {
                r.rect(
                    hud(cx - 64.0, y - 8.0),
                    hud(cx + 64.0, y + 8.0),
                    [0.86, 0.12, 0.12, 1.0],
                );
            }
            text(r, row, y, 1, if on { white } else { grey });
        }
        let col = if menu.warn { red } else { grey };
        text(r, &menu.note, top + h - 11.0, 2, col);
    }

    /// Put a call-out up on a side: at most [`CALL_OUTS`] at once, the
    /// oldest gives way; one already up starts over.
    fn call_out(&mut self, side: usize, text: &str) {
        let Some(a) = self.announce.get_mut(side) else {
            return;
        };
        a.retain(|(t, _)| t != text);
        if a.len() >= CALL_OUTS {
            a.remove(0);
        }
        a.push((text.to_string(), ANNOUNCE_TICKS));
    }

    /// The intro's cards: each side's name and portrait sliding in, 1P's
    /// from the left, 2P's from the right.
    fn draw_intro_cards(
        &mut self,
        r: &mut Renderer,
        hud: &dyn Fn(f32, f32) -> [f32; 2],
        u: f32,
        [w, h]: [f32; 2],
        lb: &mut crate::lifebar::Lifebar,
    ) {
        let k = self.show.cards();
        if k <= 0.0 {
            return;
        }
        let (ink, paper, bank) = lb.card_colors();
        let size = 0.9 + 0.9 * self.text_size.call_out();
        for side in 0..2 {
            let Some((data, name, palmap)) = self.world.side_leader(side).map(|i| {
                let p = &self.world.players[i];
                let name = crate::panel::fight_name(&self.world.data[p.data]).to_uppercase();
                (p.data, name, p.palmap.clone())
            }) else {
                continue;
            };
            let dir = if side == 0 { 1.0 } else { -1.0 };
            // from the outer edge: x(0) is the edge, x(1) the inner end
            let edge = if side == 0 { 0.0 } else { w };
            let wide = w * 0.4;
            let slide = (1.0 - k) * wide * 1.1;
            let x = |f: f32| edge + dir * (f * wide - slide);
            let mid = h * if side == 0 { 0.42 } else { 0.6 };
            let half = h * 0.075;
            let bar = |r: &mut Renderer, x0: f32, y0: f32, x1: f32, y1: f32, c: [f32; 4]| {
                r.rect(hud(x0.min(x1), y0), hud(x0.max(x1), y1), c);
            };
            let line = h * 0.008;
            bar(r, x(0.0), mid - half - line, x(1.0), mid + half + line, ink);
            bar(r, x(0.0), mid - half, x(0.985), mid + half, paper);
            let spr = self
                .sprite_from(r, Some(data), 9000, 1, &palmap)
                .or_else(|| self.sprite_from(r, Some(data), 9000, 0, &palmap));
            if let Some((tex, pal, _)) = spr {
                let (tw, th) = r.texture_size(tex);
                let (tw, th) = (tw.max(1) as f32, th.max(1) as f32);
                let pw = wide * 0.24;
                let s = (pw / tw).max(half * 2.0 / th);
                let (sw, sh) = ((pw / s).min(tw), (half * 2.0 / s).min(th));
                let mut d = Draw::new(tex, pal, hud(x(0.12), mid), [sw / 2.0, sh / 2.0]);
                d.src = Some([
                    ((tw - sw) / 2.0) as u32,
                    ((th - sh) * 0.15) as u32,
                    sw as u32,
                    sh as u32,
                ]);
                d.scale = [s * u, s * u];
                d.hflip = side == 1;
                r.draw(d);
            }
            // the name fits what is left of the card
            let Some([tw, th]) = lb.text_size(1, &name) else {
                continue;
            };
            let room = wide * 0.66;
            let s = (size * w / 320.0).min(room / tw.max(1.0));
            let at = hud(x(0.61), mid + th * s * 0.45);
            lb.text_at(r, 1, &name, at, bank, 0, s * u);
        }
    }

    /// The narrator's caption and the fighters' speech bubbles.
    fn draw_talk(
        &self,
        r: &mut Renderer,
        hud: &dyn Fn(f32, f32) -> [f32; 2],
        u: f32,
        [w, h]: [f32; 2],
        floor: f32,
        lb: &mut crate::lifebar::Lifebar,
    ) {
        let s = self.text_size.call_out() * w / 320.0;
        let (ink, paper, bank) = lb.card_colors();
        if let Some(c) = self.show.caption.as_ref() {
            let k = c.fade();
            if let Some([tw, th]) = lb.text_size(1, &c.text) {
                // never wider than the room between the power bars
                let s = s.min(w * 0.42 / tw.max(1.0));
                let (cx, cy) = (w / 2.0, h * 0.86);
                let (hw, hh) = ((tw / 2.0 + 7.0) * s, 7.0 * s * k);
                r.rect(
                    hud(cx - hw, cy - hh),
                    hud(cx + hw, cy + hh),
                    [0.05, 0.05, 0.06, 0.85 * k],
                );
                if k > 0.8 {
                    lb.text_at(r, 1, &c.text, hud(cx, cy + th * s * 0.45), 0, 0, s * u);
                }
            }
        }
        // bubbles sit over the heads, inside the screen
        let origin = hud(0.0, 0.0);
        for side in 0..2 {
            let Some(c) = &self.show.bubbles[side] else {
                continue;
            };
            let Some(p) = self.world.side_leader(side).map(|i| &self.world.players[i]) else {
                continue;
            };
            let Some([tw, th]) = lb.text_size(1, &c.text) else {
                continue;
            };
            let k = c.fade();
            let head = self.over_head(p, floor);
            let head = [(head[0] - origin[0]) / u, (head[1] - origin[1]) / u];
            let (hw, hh) = ((tw / 2.0 + 6.0) * s, 7.0 * s);
            let cx = head[0].clamp(hw + 2.0 * s, (w - hw - 2.0 * s).max(hw + 2.0 * s));
            // (the two of a close fight, one over the other)
            let lift = if side == 1 && self.show.bubbles[0].is_some() {
                2.6 * hh
            } else {
                0.0
            };
            let cy = (head[1] - hh - 5.0 * s - lift).max(h * 0.2 + hh);
            let b = 1.2 * s;
            let (ink, paper) = (
                [ink[0], ink[1], ink[2], k],
                [paper[0], paper[1], paper[2], k],
            );
            r.rect(
                hud(cx - hw - b, cy - hh - b),
                hud(cx + hw + b, cy + hh + b),
                ink,
            );
            // the tail, in steps
            let tx = head[0].clamp(cx - hw + 5.0 * s, cx + hw - 5.0 * s);
            for (n, half) in [3.0, 2.0, 1.0].into_iter().enumerate() {
                let y = cy + hh + (n as f32 * 1.5) * s;
                r.rect(
                    hud(tx - half * s - b, y),
                    hud(tx + half * s + b, y + 1.5 * s + b),
                    ink,
                );
            }
            r.rect(hud(cx - hw, cy - hh), hud(cx + hw, cy + hh), paper);
            for (n, half) in [3.0, 2.0, 1.0].into_iter().enumerate() {
                let y = cy + hh + (n as f32 * 1.5) * s;
                r.rect(
                    hud(tx - half * s, y),
                    hud(tx + half * s, y + 1.5 * s),
                    paper,
                );
            }
            if k > 0.8 {
                lb.text_at(r, 1, &c.text, hud(cx, cy + th * s * 0.45), bank, 0, s * u);
            }
        }
    }

    /// Free Arena: how near a place on the floor is and where it is drawn.
    fn floor_at(&self, at: [f32; 3]) -> (Option<f32>, Option<[f32; 3]>) {
        if !self.world.in_free() {
            return (None, None);
        }
        let [x, lift, s, near] = self.world.free_point(at);
        (Some(near / self.world.depth_unit()), Some([x, lift, s]))
    }

    /// The spot over a fighter's head, in the world as it is drawn.
    fn over_head(&self, p: &rugen_sim::player::Player, floor: f32) -> [f32; 2] {
        let ds = self.world.data_scale(p.data);
        // a standing sprite is taller than `size.height`
        let data = &self.world.data[p.data];
        let tall = data.konst("size.height").unwrap_or(60.0).abs() * 1.7;
        let head_y = data.konst("size.head.pos.y").unwrap_or(0.0).abs() + 18.0;
        let tall = tall.max(head_y);
        let z = self
            .world
            .player_by_id(p.id)
            .map_or(0.0, |i| self.world.lane(i));
        if self.world.in_free() {
            let i = self.world.player_by_id(p.id).unwrap_or(0);
            let at = self.world.free_spot(i);
            let [x, lift, s, _] = self.world.free_point([at.x, at.z, at.y]);
            return [x, floor + lift + (p.pos[1] - tall) * ds * s];
        }
        let (s, x) = (rugen_sim::depth::scale_at(z), self.world.cam_x);
        [
            x + (p.pos[0] * ds - x) * s,
            floor + z * self.world.depth_unit() + (p.pos[1] - tall) * ds * s,
        ]
    }

    /// Behind the fighters while a super starts: a dark band with its owner's
    /// big portrait sliding in from its side. How much of the super's own
    /// dimming it takes over (a theme's band darkens the stage itself).
    fn draw_super_card(
        &mut self,
        r: &mut Renderer,
        c: crate::fightfx::Close,
        hud: &dyn Fn(f32, f32) -> [f32; 2],
        u: f32,
        [w, h]: [f32; 2],
        lifebar: Option<&mut crate::lifebar::Lifebar>,
    ) -> f32 {
        let Some((side, data)) = self
            .world
            .players
            .get(c.who)
            .map(|p| (p.team as usize, p.data))
        else {
            return 0.0;
        };
        let palmap = self.world.drawn_palmap(c.who).clone();
        let k = c.amount.clamp(0.0, 1.0);
        let art = self.sprite_from(r, Some(data), 9000, 1, &palmap);
        if let Some(lb) = lifebar {
            let ([left, top], [right, bottom]) = (hud(0.0, 0.0), hud(w, h));
            let name = crate::panel::fight_name(&self.world.data[data]).to_uppercase();
            if lb.draw_super(r, side, &name, art, k, [left, top, right, bottom]) {
                return 0.8 * k;
            }
        }
        let (mid, half) = (h * 0.45, h * 0.24 * k);
        let red = [0.78, 0.06, 0.1, 0.9 * k];
        r.rect(
            hud(0.0, mid - half),
            hud(w, mid + half),
            [0.05, 0.05, 0.06, 0.6 * k],
        );
        let line = h * 0.008;
        r.rect(hud(0.0, mid - half - line), hud(w, mid - half), red);
        r.rect(hud(0.0, mid + half), hud(w, mid + half + line), red);
        let Some((tex, pal, _)) = art else {
            return 0.0;
        };
        let (tw, th) = r.texture_size(tex);
        if tw < 40 || th < 40 || k < 0.05 {
            return 0.0;
        }
        let (tw, th) = (tw as f32, th as f32);
        // the whole portrait's width fits a third of the screen; the band
        // cuts its height
        let s = (w / 3.0 / tw).max(half * 2.0 / th);
        let seen = (half * 2.0 / s).min(th).max(1.0);
        let x = w * if side == 0 { 0.2 } else { 0.8 }
            + (1.0 - k) * w * if side == 0 { -0.4 } else { 0.4 };
        let mut d = Draw::new(tex, pal, hud(x, mid), [tw / 2.0, seen / 2.0]);
        d.src = Some([0, ((th - seen) * 0.2) as u32, tw as u32, seen as u32]);
        d.scale = [s * u, s * u];
        d.hflip = side == 1;
        d.color[3] = 0.9 * k;
        r.draw(d);
        0.0
    }

    /// The call-outs (DIZZY!, FIRST ATTACK, DANGER ...) under each side's
    /// life bar: red plates in the HUD's small font that slide in and fade
    /// out, one below the other.
    fn draw_announce(
        &self,
        r: &mut Renderer,
        hud: &dyn Fn(f32, f32) -> [f32; 2],
        u: f32,
        screen_w: f32,
        mut lifebar: Option<&mut crate::lifebar::Lifebar>,
    ) {
        let lines = self
            .announce
            .iter()
            .enumerate()
            .flat_map(|(side, a)| a.iter().enumerate().map(move |(n, c)| (side, n, c)));
        for (side, n, (text, left)) in lines {
            let shown = ANNOUNCE_TICKS - left;
            let slide = (1.0 - shown as f32 / 8.0).max(0.0);
            let alpha = (*left as f32 / 12.0).min(1.0);
            let dir = if side == 0 { -1.0 } else { 1.0 };
            // in 320ths of the screen, whatever the stage's own units
            let (size, s) = (self.text_size.call_out(), screen_w / 320.0);
            let top = if self.world.teams.active() {
                58.0
            } else {
                46.0
            };
            let (px, py) = (
                screen_w * if side == 0 { 0.22 } else { 0.78 } + dir * slide * 40.0 * s,
                (top + 14.0 * size * n as f32) * s,
            );
            let (cx, y) = (0.0, 0.0);
            let screen = hud;
            let hud = |x: f32, y: f32| screen(px + x * size * s, py + y * size * s);
            let u = u * size * s;
            let raw = lifebar
                .as_deref_mut()
                .and_then(|lb| lb.text_size(1, text))
                .map(|[w, _]| w);
            let tw = raw.unwrap_or(text.chars().count() as f32 * 4.0) + 14.0;
            r.rect(
                hud(cx - tw / 2.0 + 2.0, y - 5.0 + 2.0),
                hud(cx + tw / 2.0 + 2.0, y + 6.0 + 2.0),
                [0.08, 0.07, 0.06, 0.8 * alpha],
            );
            r.rect(
                hud(cx - tw / 2.0, y - 5.0),
                hud(cx + tw / 2.0, y + 6.0),
                [0.78, 0.06, 0.1, 0.95 * alpha],
            );
            match lifebar.as_deref_mut() {
                Some(lb) if raw.is_some() => {
                    let th = lb.text_size(1, text).map_or(8.0, |[_, h]| h);
                    lb.text_at(r, 1, text, hud(cx, y + th / 2.0), 0, 0, u);
                }
                _ => draw_text(r, text, hud(cx, y - 2.5), u, [1.0, 1.0, 1.0, alpha]),
            }
        }
    }

    /// Watching: a LIVE tag with both players over the fight, "CATCHING
    /// UP" with the progress while fast-forwarding, a wait line while the
    /// players are ahead of the stream.
    fn watching(&self) -> Option<crate::hud::Watch> {
        let (feed, cursor, started) = self.stream.as_ref()?;
        let (have, complete) = feed.status();
        let names = feed
            .header()
            .map(|h| {
                tf(
                    "fight.p1_vs_p2",
                    &[
                        ("p1", &h.players[0].name.to_uppercase()),
                        ("p2", &h.players[1].name.to_uppercase()),
                    ],
                )
            })
            .unwrap_or_default();
        // LIVE (a running match) or REPLAY
        let live = !complete || self.catching;
        let tag = if live {
            let behind = have.saturating_sub(*cursor) as f32 / 60.0;
            tf(
                "fight.live_names_secs_behind",
                &[
                    ("names", &names),
                    ("secs", &format!("{:.0}", behind.max(0.0))),
                ],
            )
        } else {
            tf("fight.replay_names", &[("names", &names)])
        };
        let wait = if self.catching {
            let done = (*cursor as f32 / have.max(1) as f32).clamp(0.0, 1.0);
            Some((t("fight.catching_up").to_string(), Some(done)))
        } else if !*started || (have <= *cursor && !complete) {
            Some((t("fight.waiting_for_the_players").to_string(), None))
        } else {
            None
        };
        Some(crate::hud::Watch { tag, live, wait })
    }

    /// [`Match::watching`] over a fight whose HUD is not a screen.
    /// What START does before the fight, for who plays here.
    fn before_line(&self) -> Option<String> {
        let told = self.world.round.round_state() != 2 || self.viewer.told == 0;
        if !told && self.world.in_free() && self.watched() {
            return Some(t("fight.watch_hint").into());
        }
        if self.playback.is_some() || self.stream.is_some() || self.tutorial.is_some() {
            return None;
        }
        let key = [("key", &self.start_label as &dyn std::fmt::Display)];
        let mine: Vec<usize> = match &self.net {
            Some(n) => vec![n.local_handle().min(1)],
            None => vec![0, 1],
        };
        // (the computer chooses none)
        if mine.iter().any(|&s| self.world.choosing(s)) {
            return Some(tf("fight.choose_colour", &key));
        }
        self.world.presented()?;
        let asked = self.world.skip.asked;
        if self.net.is_none() {
            return Some(tf("fight.skip_intro", &key));
        }
        let n = asked.iter().filter(|a| **a).count();
        let line = if asked[mine[0]] {
            t("fight.skip_wait").to_string()
        } else {
            tf("fight.skip_intro", &key)
        };
        Some(format!("{line}  {n}/2"))
    }

    fn draw_before_line(
        &self,
        r: &mut Renderer,
        hud: &dyn Fn(f32, f32) -> [f32; 2],
        u: f32,
        [w, h]: [f32; 2],
        lb: &mut crate::lifebar::Lifebar,
    ) {
        let Some(line) = self.before_line() else {
            return;
        };
        let Some([tw, th]) = lb.text_size(1, &line) else {
            return;
        };
        let s = (1.1 * self.text_size.call_out() * w / 320.0).min(w * 0.6 / tw.max(1.0));
        // (under the thumbs before a fight, so up where the bars are yet to
        // come; who watches has no buttons)
        let high = if self.before_fight() && !self.watched() {
            0.09
        } else {
            0.9
        };
        let (cx, cy) = (w / 2.0, h * high);
        let (hw, hh) = (
            tw * s / 2.0 + 9.0 * w / 320.0,
            th * s / 2.0 + 4.0 * w / 320.0,
        );
        r.rect(
            hud(cx - hw, cy - hh),
            hud(cx + hw, cy + hh),
            [0.03, 0.03, 0.05, 0.82],
        );
        let edge = 1.2 * w / 320.0;
        r.rect(
            hud(cx - hw, cy + hh - edge),
            hud(cx + hw, cy + hh),
            [0.93, 0.09, 0.25, 1.0],
        );
        lb.text_at(r, 1, &line, hud(cx, cy + th * s / 2.0), 0, 0, s * u);
    }

    fn draw_watch_overlay(
        &self,
        r: &mut Renderer,
        hud: &dyn Fn(f32, f32) -> [f32; 2],
        u: f32,
        screen_w: f32,
        screen_h: f32,
        mut lifebar: Option<&mut crate::lifebar::Lifebar>,
    ) {
        let Some(crate::hud::Watch { tag, wait, .. }) = self.watching() else {
            return;
        };
        let cx = screen_w / 2.0;
        // a red strip under the clock, in the HUD's small font, kept narrow
        let y = 46.0;
        let raw = lifebar
            .as_deref_mut()
            .and_then(|lb| lb.text_size(1, &tag))
            .map(|[w, _]| w);
        let k = raw.map_or(1.0, |w| (130.0 / w.max(1.0)).min(1.0));
        let tw = raw.map_or(tag.chars().count() as f32 * 4.0, |w| w * k) + 12.0;
        r.rect(
            hud(cx - tw / 2.0, y - 5.0),
            hud(cx + tw / 2.0, y + 5.0),
            [0.78, 0.06, 0.1, 0.92],
        );
        match lifebar.as_deref_mut() {
            Some(lb) if raw.is_some() => {
                let th = lb.text_size(1, &tag).map_or(8.0, |[_, h]| h) * k;
                lb.text_at(r, 1, &tag, hud(cx, y + th / 2.0), 0, 0, u * k);
            }
            _ => draw_text(r, &tag, hud(cx, y - 2.5), u, [1.0, 1.0, 1.0, 1.0]),
        }
        let mut text = |r: &mut Renderer, line: &str, y: f32, kind: usize, col: [f32; 4]| {
            let (index, bank, px) = [(4, 0, 2.0), (3, 1, 1.4), (1, 5, 1.0)][kind];
            if let Some(lb) = lifebar.as_deref_mut()
                && let Some([_, th]) = lb.text_size(index, line)
            {
                lb.text_at(r, index, line, hud(cx, y + th / 2.0), bank, 0, u);
                return;
            }
            draw_text(r, line, hud(cx, y - 2.5 * px), px * u, col);
        };
        let Some((line, done)) = wait else {
            return;
        };
        let (w, h) = (210.0, 54.0);
        let top = screen_h * 0.5 - h / 2.0;
        r.rect(
            hud(0.0, 0.0),
            hud(screen_w, screen_h),
            [0.0, 0.0, 0.0, 0.45],
        );
        r.rect(
            hud(cx - w / 2.0 + 5.0, top + 5.0),
            hud(cx + w / 2.0 + 5.0, top + h + 5.0),
            [0.86, 0.12, 0.12, 1.0],
        );
        r.rect(
            hud(cx - w / 2.0, top),
            hud(cx + w / 2.0, top + h),
            [0.04, 0.04, 0.05, 0.96],
        );
        let white = [1.0, 1.0, 1.0, 1.0];
        if let Some(frac) = done {
            text(r, &line, top + 18.0, 1, white);
            r.rect(
                hud(cx - 80.0, top + 34.0),
                hud(cx + 80.0, top + 40.0),
                [0.25, 0.25, 0.28, 1.0],
            );
            r.rect(
                hud(cx - 80.0, top + 34.0),
                hud(cx - 80.0 + 160.0 * frac, top + 40.0),
                [0.86, 0.12, 0.12, 1.0],
            );
        } else {
            text(r, &line, top + 22.0, 1, white);
        }
    }

    /// The connection of an online match: 1-4 bars from the ping, its type,
    /// ping and input delay (e.g. "DIRECT 182 MS D1").
    fn link(&self) -> Option<crate::hud::Link> {
        let st = self.net.as_ref().filter(|n| !n.is_synctest())?.stats();
        st.synchronized.then(|| crate::hud::Link {
            bars: st.bars(),
            label: format!("{} {} MS D{}", st.path.label(), st.ping_ms, st.input_delay),
            unstable: st.unstable,
        })
    }

    /// Tiny connection indicator for online matches, and a warning while the
    /// connection is unstable.
    fn draw_net_quality(
        &self,
        r: &mut Renderer,
        hud: &dyn Fn(f32, f32) -> [f32; 2],
        u: f32,
        screen_w: f32,
    ) {
        let Some(crate::hud::Link {
            bars,
            label,
            unstable,
        }) = self.link()
        else {
            return;
        };
        let color = match bars {
            4 => [0.3, 0.9, 0.4, 0.9],
            3 => [0.7, 0.9, 0.3, 0.9],
            2 => [1.0, 0.7, 0.2, 0.9],
            _ => [1.0, 0.3, 0.2, 0.9],
        };
        // in 320ths of the screen, whatever the stage's own size
        let s = screen_w / 320.0;
        let hud = |x: f32, y: f32| hud(x * s, y * s);
        let (u, screen_w) = (u * s, 320.0);
        // top right, under the name plate and the portrait
        let x0 = screen_w - 22.0;
        let y1 = 32.0;
        for i in 0..4u8 {
            let h = 2.0 + f32::from(i) * 1.5;
            let x = x0 + f32::from(i) * 4.0;
            let c = if i < bars {
                color
            } else {
                [0.2, 0.2, 0.2, 0.6]
            };
            r.rect(hud(x, y1 - h), hud(x + 3.0, y1), c);
        }
        draw_text(
            r,
            &label,
            hud(screen_w - 25.0 - label.len() as f32 * 1.4, 28.5),
            0.7 * u,
            [0.9, 0.9, 0.9, 0.8],
        );
        if unstable {
            draw_text(
                r,
                t("fight.connection_unstable"),
                hud(screen_w / 2.0, 56.0),
                1.5 * u,
                [1.0, 0.5, 0.3, 0.95],
            );
        }
    }

    /// Winning side (0/1) once the match is over, None for a draw or unfinished match.
    pub fn winner(&self) -> Option<usize> {
        // (the match goes on without who left it)
        if self.sim_rules.seats > 1 && self.early.is_some() {
            return None;
        }
        if let (Some(e), Some(net)) = (self.early_end(), self.net.as_ref()) {
            let me = net.local_handle().min(1);
            return Some(if e == EarlyEnd::Fled { 1 - me } else { me });
        }
        if self.world.teams.active() {
            return self.world.match_winner();
        }
        let w = self.world.round.wins;
        if !self.world.round.match_over || w[0] == w[1] {
            None
        } else {
            Some(usize::from(w[1] > w[0]))
        }
    }

    /// `rugen debug`: trace the simulation and keep the frames for STEP
    /// BACK; the fight's own HUD makes room for the debugger's panel.
    pub fn attach_debugger(&mut self, data_dir: &Path) {
        self.debugger = Some(crate::debugger::Debugger::new(&mut self.world, data_dir));
        self.hud_hidden = true;
        // stepping back rewinds the world under the recording: no replay
        self.record = None;
    }

    /// Close the debugger (Training): the match runs on as before.
    pub fn detach_debugger(&mut self) {
        if self.debugger.take().is_some() {
            self.world.trace = None;
            self.hud_hidden = false;
            self.paused = false;
        }
    }

    /// A debugger button or key (`play`, `step`, `back`, `speed`, `boxes`,
    /// `next`). True when it changed something.
    pub fn debug_action(&mut self, a: &str) -> bool {
        let Some(d) = self.debugger.as_mut() else {
            return false;
        };
        match a {
            "play" => self.paused = !self.paused,
            "step" => {
                self.paused = true;
                self.step = true;
            }
            "back" => {
                self.paused = true;
                match d.back() {
                    Some(w) => self.world = w,
                    None => return false,
                }
            }
            "speed" => d.cycle_speed(),
            "boxes" => self.show_boxes = !self.show_boxes,
            "next" => d.select_next(&self.world),
            _ => return false,
        }
        log::debug!("debugger: {a} at frame {}", self.world.frame);
        true
    }

    /// Freeze the match (the debugger's PAUSE).
    pub fn hold(&mut self) {
        self.paused = true;
    }

    /// The debugger panel's data (`ui/debug.toml`).
    pub fn debug_data(&mut self) -> Option<serde_json::Value> {
        let (paused, boxes) = (self.paused, self.show_boxes);
        let d = self.debugger.as_mut()?;
        Some(d.data(&self.world, paused, boxes))
    }

    /// Where the fighters are in the picture: left, top, right, bottom
    /// (drawing coordinates of [`render`](Self::render)).
    pub fn bodies(&self) -> Vec<[f32; 4]> {
        (0..self.world.players.len())
            .filter(|&i| {
                let p = &self.world.players[i];
                p.helper_index == 0 && p.player_type && !p.standby
            })
            .filter_map(|i| self.player_view(i))
            .map(|([x, y], top, half)| [x - half, top, x + half, y])
            .collect()
    }

    /// Where the first side's fighter is, as big as it stands: a picture with
    /// a light of its own, or one lying down, does not change that.
    pub fn body(&self) -> Option<[f32; 4]> {
        let i = self.own_fighter();
        let ([x, y], _, half) = self.player_view(i)?;
        let p = &self.world.players[i];
        let stands = self.world.data[p.data].air.get(0);
        let top = stands
            .and_then(|a| a.frames.first())
            .and_then(|f| f.clsn2.iter().map(|b| b[1].min(b[3])).min())
            .map_or(p.size.height, |top| -top as f32)
            .clamp(20.0, 2.0 * p.size.height.max(20.0));
        let at = self.world.free_spot(i);
        let near = match self.world.in_free() {
            true => self.world.free_point([at.x, at.z, at.y])[2],
            false => 1.0,
        };
        let tall = top * self.world.data_scale(p.data) * near;
        Some([x - half, y - tall, x + half, y])
    }

    /// Where player `i` stands on screen (drawing coordinates of
    /// [`render`](Self::render)): its feet and the top of its hurt boxes.
    fn player_view(&self, i: usize) -> Option<([f32; 2], f32, f32)> {
        let p = self.world.players.get(i).filter(|p| !p.removed)?;
        let scale = self.world.data_scale(p.anim_owner);
        let ground = self.world.stage.zoffset;
        let cam_y = self.world.cam_y + self.world.envshake.offset[1];
        let mut feet = [p.pos[0] * scale, ground + p.pos[1] * scale - cam_y];
        if self.world.in_free() {
            let at = self.world.free_spot(i);
            let [x, lift, s, _] = self.world.free_point([at.x, at.z, at.y]);
            feet = [x, ground + lift + p.pos[1] * scale * s - cam_y];
        }
        let frame = self.world.data[p.anim_owner]
            .air
            .get(p.anim.action)
            .and_then(|a| p.anim.frame(a));
        let boxes = frame.map(|f| f.clsn2.clone()).unwrap_or_default();
        let (top, half) = if boxes.is_empty() {
            (-60.0 * scale, 20.0 * scale)
        } else {
            let top = boxes.iter().map(|b| b[1].min(b[3])).min().unwrap_or(-60) as f32;
            let half = boxes
                .iter()
                .map(|b| b[0].abs().max(b[2].abs()))
                .max()
                .unwrap_or(20) as f32;
            (top * scale, half * scale)
        };
        Some((feet, feet[1] + top, half.max(8.0 * scale)))
    }

    /// The debugger's pick: the player under `at` (drawing coordinates),
    /// the smallest one when they overlap, else the nearest within reach.
    pub fn debug_pick(&mut self, at: [f32; 2]) -> bool {
        let mut best: Option<(f32, usize)> = None;
        for i in 0..self.world.players.len() {
            let Some((feet, top, half)) = self.player_view(i) else {
                continue;
            };
            let inside = (at[0] - feet[0]).abs() <= half && at[1] <= feet[1] + 4.0 && at[1] >= top;
            let mid = [feet[0], (feet[1] + top) / 2.0];
            let (dx, dy) = (at[0] - mid[0], at[1] - mid[1]);
            let dist = libm::sqrtf(dx * dx + dy * dy);
            let score = if inside { half } else { 1000.0 + dist };
            if dist < 120.0 && best.is_none_or(|(s, _)| score < s) {
                best = Some((score, i));
            }
        }
        match (best, self.debugger.as_mut()) {
            (Some((_, i)), Some(d)) => {
                d.selected = i;
                true
            }
            _ => false,
        }
    }

    /// Debug keys. Returns true when consumed.
    pub fn key(&mut self, key: &Key, pressed: bool) -> bool {
        if !pressed {
            return false;
        }
        if self.debugger.is_some() {
            let a = match key.as_ref() {
                Key::Character(",") => "back",
                Key::Named(NamedKey::Tab) => "next",
                Key::Named(NamedKey::F4) => "speed",
                Key::Character(".") => "step",
                _ => "",
            };
            if !a.is_empty() {
                self.debug_action(a);
                return true;
            }
        }
        match key.as_ref() {
            // a netplay match cannot pause (the peer would stall)
            Key::Named(NamedKey::Space) | Key::Character(".") if self.net.is_some() => {
                return false;
            }
            Key::Named(NamedKey::Space) => self.paused = !self.paused,
            Key::Character(".") => self.step = true,
            Key::Named(NamedKey::F2) => self.show_boxes = !self.show_boxes,
            // TRAINING: F1 is the HITBOXES switch of the pause menu
            Key::Named(NamedKey::F1) if self.training.is_some() => {
                if let Some(t) = self.training.as_mut() {
                    t.cfg.hitboxes = !t.cfg.hitboxes;
                }
            }
            Key::Named(NamedKey::F1) => self.debug = !self.debug,
            Key::Named(NamedKey::F3) => self.overlay = !self.overlay,
            Key::Character("+") | Key::Character("=") => self.zoom = (self.zoom * 1.25).min(8.0),
            Key::Character("-") => self.zoom = (self.zoom / 1.25).max(0.25),
            _ => return false,
        }
        true
    }

    pub fn debug_title(&self) -> Option<String> {
        if !self.debug {
            return None;
        }
        let p = &self.world.players[0];
        let d = &self.world.data[p.data];
        let anim = self.world.data[p.anim_owner].air.get(p.anim.action);
        Some(format!(
            "rugen — {} — state {} t={} anim {} elem {} animtime {} pos ({:.1},{:.1}) vel ({:.2},{:.2}) ctrl {} life {}/{}{}",
            d.name,
            p.state_no,
            p.state_time,
            p.anim.action,
            p.anim.elem + 1,
            anim.map_or(0, |a| p.anim.anim_time(a)),
            p.pos[0],
            p.pos[1],
            p.vel[0],
            p.vel[1],
            p.ctrl as u8,
            p.life,
            self.world.players[1].life,
            if self.paused { " [paused]" } else { "" }
        ))
    }

    /// Play one sound event through the audio crate.
    /// Hand the fight's sounds to the audio decode thread, the ones the
    /// fighters' states play first (see `CharData::sound_order`), so the
    /// first hits find their samples ready and no decode runs on this thread.
    fn prefetch_sounds(&mut self, audio: &mut Audio) {
        for d in 0..self.world.data.len() {
            let data = &self.world.data[d];
            if let Some(snd) = &data.snd {
                let bank = self.banks.char_bank(d);
                audio.prefetch(bank, snd, data.sound_order());
            }
        }
        if let Some(fx) = &self.world.fx {
            if let Some(snd) = &fx.snd {
                audio.prefetch(self.banks.common, snd, []);
            }
            if let Some(snd) = &fx.fight_snd {
                audio.prefetch(self.banks.announcer, snd, []);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn play_sound(
        &mut self,
        audio: &mut Option<Audio>,
        player: usize,
        own: bool,
        group: i32,
        number: i32,
        channel: i32,
        volume: i32,
        announcer: bool,
    ) {
        let Some(audio) = audio.as_mut() else {
            return;
        };
        let (key, bytes) = resolve_sound(
            &self.world,
            &mut self.banks,
            player,
            own,
            announcer,
            group,
            number,
        );
        if !audio.is_loaded(key) {
            match bytes {
                // decoded off this thread; the play below waits for it
                Some(s) => {
                    audio.load_sound(key, s);
                }
                None => return,
            }
        }
        let root = self.world.players[player].root;
        let pan = ((self.world.players[player].pos[0] - self.world.cam_x)
            / (self.world.stage.width / 2.0))
            .clamp(-1.0, 1.0)
            * 0.5;
        audio.play(key, root, channel, volume, pan, false);
    }

    /// The announcer and the sounds of the rules that are due.
    fn play_cues(&mut self, audio: &mut Option<Audio>) {
        let due = self.cues.take();
        if !due.is_empty() {
            log::debug!("tick {}: sounds {due:?}", self.world.frame);
        }
        let Some(audio) = audio.as_mut() else {
            return;
        };
        for ((group, number), volume) in due {
            let key = SoundKey {
                bank: self.banks.rules,
                group,
                number,
            };
            if !audio.is_loaded(key) {
                let Some(s) = crate::sfx::sound((group, number)) else {
                    continue;
                };
                audio.load_sound(key, s);
            }
            audio.play(key, 0, -1, volume, 0.0, false);
        }
    }

    /// The narrator's recording for the caption just shown, if it has one.
    fn narrate(&mut self, audio: &mut Option<Audio>) {
        static VOICE: std::sync::LazyLock<Option<rugen_formats::snd::Snd>> =
            std::sync::LazyLock::new(|| {
                let bytes = include_bytes!("../../../motif/sound/narrator.snd");
                rugen_formats::snd::Snd::parse(bytes)
                    .map_err(|e| log::warn!("narrator.snd: {e:#}"))
                    .ok()
            });
        let (Some(number), Some(audio)) = (self.show.voice.take(), audio.as_mut()) else {
            return;
        };
        if !self.cues.free() {
            return;
        }
        let key = SoundKey {
            bank: self.banks.narrator,
            group: 1,
            number,
        };
        if !audio.is_loaded(key) {
            let Some(s) = VOICE.as_ref().and_then(|v| v.sounds.get(&(1, number))) else {
                return;
            };
            audio.load_sound(key, s);
        }
        audio.play(key, 0, -1, 75, 0.0, false);
    }

    pub fn handle_events(&mut self, events: Vec<Event>, audio: &mut Option<Audio>) {
        if let Some(lb) = self.lifebar.as_mut() {
            for e in &events {
                lb.event(&self.world, e);
            }
        }
        for e in events {
            match e {
                Event::Sound {
                    player,
                    own,
                    group,
                    number,
                    channel,
                    volume,
                } => self.play_sound(audio, player, own, group, number, channel, volume, false),
                Event::StopSound { player, channel } => {
                    if let Some(a) = audio.as_mut() {
                        a.stop_channel(player, channel);
                    }
                }
                Event::RoundStart(n) => {
                    self.banner = Some((tf("fight.round_n", &[("n", &n)]), 90));
                    self.play_sound(audio, 0, false, 0, n, -1, 100, true);
                }
                Event::Fight => {
                    self.fight_called = true;
                    self.banner = Some((t("fight.fight").into(), 45));
                    self.play_sound(audio, 0, false, 1, 0, -1, 100, true);
                }
                Event::KO => {
                    self.banner = Some((t("fight.ko").into(), 90));
                    self.play_sound(audio, 0, false, 2, 0, -1, 100, true);
                }
                Event::TimeOver => {
                    self.banner = Some((t("fight.time_over").into(), 90));
                    self.play_sound(audio, 0, false, 2, 2, -1, 100, true);
                }
                Event::RoundWon(_) => {}
                Event::MatchOver(t) => {
                    let name = if t >= 0 {
                        crate::panel::fight_name(
                            &self.world.data[self.world.players[t as usize].data],
                        )
                    } else {
                        crate::lang::t("result.draw").into()
                    };
                    self.banner = Some((tf("fight.name_wins", &[("name", &name)]), 100_000));
                }
                Event::Spark { .. } => {}
                Event::Announce { side, kind } => {
                    use rugen_sim::stun::Announce;
                    self.cues.rule(kind);
                    self.fx.rush(&self.world, side, kind);
                    if let Announce::Season(n) = kind {
                        self.banner = Some((crate::perkhud::season_name(n), 90));
                        continue;
                    }
                    if let Some(text) = crate::perkhud::call_out(kind) {
                        self.call_out(side, &text);
                        continue;
                    }
                    let key = match kind {
                        Announce::Dizzy => "fight.dizzy",
                        Announce::GuardBreak => "fight.guard_break",
                        Announce::JustDefend => "fight.just_defend",
                        Announce::Assist => "fight.assist",
                        Announce::Breaker => "fight.combo_breaker",
                        Announce::CounterBreaker => "fight.counter_breaker",
                        Announce::PsychicBreaker => "fight.psychic_breaker",
                        Announce::MegaReady => "fight.mega_ready",
                        Announce::MegaBurst => "fight.mega_burst",
                        Announce::Clash => "fight.clash",
                        Announce::WallHit => "fight.wall_hit",
                        Announce::WallBreak => "fight.wall_break",
                        Announce::Critical => "fight.critical",
                        Announce::Burnout => "fight.burnout",
                        Announce::GaugeReady => "fight.gauge_ready",
                        Announce::DashCancel => "fight.dash_cancel",
                        Announce::DashCancelEx => "fight.dash_cancel_ex",
                        Announce::DashCounter => "fight.dash_counter",
                        Announce::Dash => "fight.rush_dash",
                        Announce::HeatDash => "fight.heat_dash",
                        Announce::RushImpact => "fight.rush_impact",
                        Announce::RushPunish => "fight.rush_punish",
                        Announce::ImpactCounter => "fight.impact_counter",
                        Announce::Vow => "fight.vow",
                        Announce::FlowReady => "fight.flow_ready",
                        Announce::FlowState => "fight.flow_state",
                        Announce::RomanCancel => "fight.roman_cancel",
                        Announce::HeatDrive => "fight.heat_drive",
                        Announce::ExcelDrive => "fight.excel_drive",
                        Announce::HeatOver => "fight.heat_over",
                        Announce::BloodRage => "fight.blood_rage",
                        Announce::CriticalArt => "fight.critical_art",
                        Announce::Comeback => "fight.comeback",
                        Announce::DuelAccepted => "fight.duel_accepted",
                        Announce::SuddenDeath => "fight.sudden_death",
                        Announce::Parry => "fight.parry",
                        Announce::PerfectParry => "fight.perfect_parry",
                        Announce::ThrowEscape => "fight.throw_escape",
                        Announce::ChainLimit => "fight.chain_limit",
                        Announce::ChainBeat => "fight.chain_beat",
                        Announce::ReverseBeat => "fight.reverse_beat",
                        Announce::ChainLink => "fight.chain_link",
                        Announce::WildCounter => "fight.wild_counter",
                        Announce::SuperCancel => "fight.super_cancel",
                        Announce::HyperCancel => "fight.hyper_cancel",
                        Announce::DreamCancel => "fight.dream_cancel",
                        Announce::MeteorCancel => "fight.meteor_cancel",
                        Announce::RushChain => "fight.rush_chain",
                        Announce::LethalHit => "fight.lethal_hit",
                        Announce::Baroque => "fight.baroque",
                        Announce::DramaticDodge => "fight.dramatic_dodge",
                        Announce::BreakSystem => "fight.break_system",
                        Announce::CriticalBlow => "fight.critical_blow",
                        // (said above)
                        _ => continue,
                    };
                    self.cues.call_out(key);
                    self.call_out(side, t(key));
                }
            }
        }
        if let Some(a) = audio.as_mut() {
            a.gc();
        }
    }

    /// The AIR frame an item's collision boxes come from (see [`Item::boxes`]).
    fn boxes_frame(
        &self,
        (slot, action, elem): (usize, i32, usize),
    ) -> Option<&rugen_formats::air::Frame> {
        let a = self.world.data.get(slot)?.air.get(action)?;
        a.frames.get(elem.min(a.frames.len().saturating_sub(1)))
    }

    /// GPU sprite from a data slot (`None` = fightfx).
    fn sprite_from(
        &mut self,
        r: &mut Renderer,
        src: Option<usize>,
        group: i32,
        number: i32,
        palmap: &rugen_sim::fx::PalMap,
    ) -> Option<(TextureId, Option<PaletteId>, [f32; 2])> {
        let key = (u16::try_from(group).ok()?, u16::try_from(number).ok()?);
        let (sff, slot) = match src {
            Some(d) => (&self.world.data[d].sff, d),
            None => (&self.world.fx.as_ref()?.sff, self.world.data.len()),
        };
        let cg = self.chars.get_mut(slot)?;
        let spr = sff.get(key.0, key.1)?;
        let shared = &mut cg.shared;
        let decoder = &mut self.decoder;
        let entry = cg.textures.entry(key).or_insert_with(|| {
            // decoded on the worker already: no decode on this frame
            Some(match decoder.take_ready((slot, key.0, key.1)) {
                Some(px) => crate::sprites::upload_pixels(r, spr, &px, shared),
                None => crate::sprites::upload_sprite(r, spr, shared),
            })
        });
        let (tex, pal) = (*entry)?;
        let pal = pal.map(|p| {
            let k = palmap.get(p).min(cg.palettes.len() - 1);
            *cg.palettes[k].get_or_insert_with(|| match sff.palettes.get(k) {
                Some(colors) => r.add_palette(colors),
                None => r.add_palette(&[[0; 4]; 256]),
            })
        });
        Some((tex, pal, [spr.offset[0] as f32, spr.offset[1] as f32]))
    }

    fn collect_items(&mut self, r: &mut Renderer) -> Vec<Item> {
        let all_pfx = self.world.allpalfx.sample();
        let mut items: Vec<Item> = Vec::new();
        for i in 0..self.world.players.len() {
            let p = &self.world.players[i];
            if p.removed {
                continue;
            }
            let scale = self.world.data_scale(p.anim_owner);
            let d = &self.world.data[p.anim_owner];
            let Some(frame) = d
                .air
                .get(p.anim.action)
                .and_then(|a| p.anim.frame(a))
                .map(FrameView::from)
            else {
                continue;
            };
            let p_boxes = Some((p.anim_owner, p.anim.action, p.anim.elem));
            let sprite_data = p.data;
            let palmap = self.world.drawn_palmap(i).clone();
            let invisible = p.asserted(rugen_sim::player::assert::INVISIBLE);
            let p_action = p.anim.action;
            let p_owner = p.anim_owner;
            let p_none = p.anim_none;
            // rollback corrections ease in on screen (display only)
            let off = self.smooth.offset(crate::smooth::Key::Player(p.id));
            // (one that flies is that much over the ground its shadow is on)
            let air = self.world.flight(i);
            let (pos, facing, prio) = (
                [
                    (p.pos[0] + off[0]) * scale,
                    (p.pos[1] + off[1]) * scale - air,
                ],
                p.facing,
                p.spr_priority,
            );
            let spot = self.world.free_spot(i);
            let foot = [pos[0], spot.z, spot.y - air];
            // a Tag fighter leaving the screen fades out in steps
            let blend = fade(resolve_blend(&frame, p.trans, p.alpha), p.tag_opacity());
            let angle = if p.angle_drawn {
                p.angle * p.facing
            } else {
                0.0
            };
            // AngleDraw scale times the player's [Size] xscale / yscale (explods never take it)
            let ascale = [
                p.angle_scale[0] * p.size.xscale,
                p.angle_scale[1] * p.size.yscale,
            ];
            let pfx = tint(self.world.drawn_palfx(i).sample().stacked(all_pfx));
            // afterimages first so they sit behind the player
            let aimg = p
                .afterimage
                .as_ref()
                .map(|ai| (ai.visible(p.spr_priority), ai.trans, ai.alpha));
            if let Some((visible, ai_trans, ai_alpha)) = aimg {
                for (img, img_pfx, img_prio) in visible {
                    let d = &self.world.data[img.anim_owner];
                    let Some(f) = d
                        .air
                        .get(img.action)
                        .and_then(|a| a.frames.get(img.elem))
                        .map(FrameView::from)
                    else {
                        continue;
                    };
                    let spr =
                        self.sprite_from(r, Some(img.sprite_data), f.group, f.number, &palmap);
                    let blend = resolve_blend(&f, ai_trans, ai_alpha);
                    items.push(Item {
                        spr,
                        pos: [img.pos[0] * scale, img.pos[1] * scale - air],
                        facing: img.facing,
                        vfacing: 1.0,
                        scale: [scale * img.scale[0], scale * img.scale[1]],
                        frame: f,
                        boxes: None,
                        layer: 0,
                        prio: img_prio,
                        seq: items.len(),
                        blend,
                        angle: img.angle * img.facing,
                        tint: tint(img_pfx.stacked(all_pfx)),
                        screen: None,
                        z: self.floor_at(foot).0.unwrap_or(self.world.lane(i)),
                        lift: 0.0,
                        floor: self.floor_at(foot).1,
                        who: ('I', i, img.action, img.anim_owner),
                    });
                }
            }
            // AssertSpecial invisible hides the body; its afterimages stay
            // (Ikemen); a helper never given an animation draws nothing
            if invisible || p_none {
                continue;
            }
            let spr = self.sprite_from(r, Some(sprite_data), frame.group, frame.number, &palmap);
            items.push(Item {
                spr,
                pos,
                facing,
                vfacing: 1.0,
                scale: [scale * ascale[0], scale * ascale[1]],
                frame,
                boxes: p_boxes,
                layer: 0,
                prio,
                seq: items.len(),
                blend,
                angle,
                tint: pfx,
                screen: None,
                z: self.floor_at(foot).0.unwrap_or(self.world.lane(i)),
                lift: 0.0,
                floor: self.floor_at(foot).1,
                who: ('P', i, p_action, p_owner),
            });
        }
        // by index: `sprite_from` needs the whole match mutably, so what an
        // explod contributes is copied out first instead of cloning the list
        for ei in 0..self.world.explods.len() {
            let e = &self.world.explods[ei];
            if e.removed {
                continue;
            }
            // screen-space explods: the owner's localcoord without its
            // FIGHTER SIZE, like their positions (World::screen_scale)
            let screen = e.on_screen().then_some(match e.postype {
                PosType::Left | PosType::None => -1.0,
                PosType::Right => 1.0,
                _ => 0.0,
            });
            let (src, scale) = match (e.src, screen.is_some()) {
                (AnimSrc::Player(d), false) => (Some(d), self.world.data_scale(d)),
                (AnimSrc::Player(d), true) => (Some(d), self.world.screen_scale(d)),
                (AnimSrc::Fx, false) => (None, self.world.fx_scale(e.owner)),
                (AnimSrc::Fx, true) => (
                    None,
                    self.world.stage.width
                        / self.world.fx.as_ref().map_or(320.0, |f| f.localcoord[0]),
                ),
            };
            let Some(frame) = e
                .air(&self.world)
                .and_then(|a| a.get(e.anim.action))
                .and_then(|a| e.anim.frame(a))
                .map(FrameView::from)
            else {
                continue;
            };
            let blend = resolve_blend(&frame, e.trans, e.alpha);
            // ownpal: the explod's own PalFX; else its owner's, as it is now
            // (MUGEN: "affected by subsequent execution of the player's PalFX")
            let owner_pfx = if e.ownpal {
                e.palfx.sample()
            } else if e.owner < self.world.players.len() {
                self.world.drawn_palfx(e.owner).sample()
            } else {
                PalFxOut::default()
            };
            // palette slots are those of the creator's sprites
            let palmap = match (src, self.world.players.get(e.owner)) {
                (Some(_), _) if e.ownpal => e.palmap.clone(),
                (Some(d), Some(p)) if p.data == d => self.world.drawn_palmap(e.owner).clone(),
                _ => Default::default(),
            };
            let (pos, facing, vfacing, escale, layer, prio, angle, owner, action) = (
                e.draw_pos(),
                e.facing,
                e.vfacing,
                e.scale,
                if e.ontop {
                    1
                } else if e.under {
                    -1
                } else {
                    0
                },
                e.sprpriority,
                e.angle * e.facing,
                e.owner,
                e.anim.action,
            );
            let foot = self.world.free_fx(ei).place(pos[0]);
            // on the lane of who it follows, else of who made it
            let at = self.world.explods[ei].bind_id;
            let at = self.world.player_by_id(at).unwrap_or(owner);
            let spr = self.sprite_from(r, src, frame.group, frame.number, &palmap);
            items.push(Item {
                spr,
                pos,
                facing,
                vfacing,
                scale: [scale * escale[0], scale * escale[1]],
                frame,
                boxes: None,
                layer,
                prio,
                seq: items.len(),
                blend,
                angle,
                tint: tint(owner_pfx.stacked(all_pfx)),
                screen,
                z: self.floor_at(foot).0.unwrap_or(self.world.lane(at)),
                lift: 0.0,
                floor: self.floor_at(foot).1,
                who: ('E', owner, action, src.unwrap_or(usize::MAX)),
            });
        }
        let keys = crate::smooth::proj_keys(&self.world);
        for (pi, key) in keys.into_iter().enumerate() {
            let pr = &self.world.projs[pi];
            if pr.removed || pr.anim_no < 0 {
                continue;
            }
            let off = self.smooth.offset(key);
            let d = self.world.players[pr.owner].data;
            let scale = self.world.data_scale(d);
            let Some(frame) = self.world.data[d]
                .air
                .get(pr.anim_no)
                .and_then(|a| pr.anim.frame(a))
                .map(FrameView::from)
            else {
                continue;
            };
            let blend = resolve_blend(&frame, Trans::Default, [255, 0]);
            let owner_pfx = self.world.drawn_palfx(pr.owner).sample();
            let palmap = pr.palmap.clone();
            let (pos, facing, pscale, prio, owner, anim_no, elem) = (
                [pr.pos[0] + off[0], pr.pos[1] + off[1]],
                pr.facing,
                pr.scale,
                pr.sprpriority,
                pr.owner,
                pr.anim_no,
                pr.anim.elem,
            );
            let foot = self.world.free_shot(pi).place(pos[0]);
            let spr = self.sprite_from(r, Some(d), frame.group, frame.number, &palmap);
            items.push(Item {
                spr,
                pos,
                facing,
                vfacing: 1.0,
                scale: [scale * pscale[0], scale * pscale[1]],
                frame,
                boxes: Some((d, anim_no, elem)),
                layer: 0,
                prio,
                seq: items.len(),
                blend,
                angle: 0.0,
                tint: tint(owner_pfx.stacked(all_pfx)),
                screen: None,
                z: self.floor_at(foot).0.unwrap_or(self.world.shot_lane(pi)),
                lift: 0.0,
                floor: self.floor_at(foot).1,
                who: ('J', owner, anim_no, d),
            });
        }
        // equal sprpriority: what is queued later is drawn behind (Ikemen
        // `DrawList.draw`), queued as projectiles, players (afterimages
        // before their player), then explods. Two copies of one sprite at the
        // same priority, an additive glow over a subtractive shade (Goku's
        // ki blasts), stack as their author saw them
        let front = items
            .iter()
            .filter(|it| it.who.0 == 'P')
            .map(|it| it.z)
            .fold(f32::MIN, f32::max);
        let deep = self.world.in_depth() || self.world.in_free();
        items.sort_by_key(|it| {
            let lane = if deep {
                lane_order(it.prio, it.z, front)
            } else {
                (0, 0)
            };
            (it.layer, lane, it.prio, queue_order(it.who.0, it.seq))
        });
        // subtractive draws use PalFX's "negative" multiply (Ikemen
        // `toShader` under TT_sub): each channel takes the mean of the other
        // two, so a palfx that keeps blue subtracts red
        for it in items.iter_mut() {
            if matches!(it.blend, Blend::Sub { .. }) {
                it.tint.mul = sub_mul(it.tint.mul);
            }
        }
        if harness_drawlog().is_some_and(|(a, b)| (a..=b).contains(&self.world.frame)) {
            for it in &items {
                log::info!(
                    "draw f{} {}{} d{} st {} action {} spr {},{} pos {:?} fac {} scale {:?} screen {:?} blend {:?} tint {:?} prio {} layer {}",
                    self.world.frame,
                    it.who.0,
                    it.who.1,
                    it.who.3,
                    self.world.players.get(it.who.1).map_or(-1, |p| p.state_no),
                    it.who.2,
                    it.frame.group,
                    it.frame.number,
                    it.pos,
                    it.facing,
                    it.scale,
                    it.screen,
                    it.blend,
                    it.tint,
                    it.prio,
                    it.layer
                );
            }
        }
        items
    }

    /// F3 overlay: state and frame data per player plus recent inputs.
    fn draw_overlay(
        &self,
        r: &mut Renderer,
        hud: &dyn Fn(f32, f32) -> [f32; 2],
        u: f32,
        screen_w: f32,
    ) {
        let w = &self.world;
        let roots: Vec<usize> = w
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.helper_index == 0)
            .map(|(i, _)| i)
            .take(2)
            .collect();
        for (side, &pi) in roots.iter().enumerate() {
            let p = &w.players[pi];
            let d = &w.data[p.anim_owner];
            let anim = d.air.get(p.anim.action);
            let lines = [
                format!(
                    "P{} ST {} T {} {:?} {:?} CTRL {}",
                    side + 1,
                    p.state_no,
                    p.state_time,
                    p.state_type,
                    p.move_type,
                    p.ctrl as u8
                ),
                format!(
                    "ANIM {} EL {}/{} AT {}",
                    p.anim.action,
                    p.anim.elem + 1,
                    anim.map_or(0, |a| a.frames.len()),
                    anim.map_or(0, |a| p.anim.anim_time(a))
                ),
                format!(
                    "POS {:.1} {:.1} VEL {:.2} {:.2}",
                    p.pos[0], p.pos[1], p.vel[0], p.vel[1]
                ),
                format!(
                    "LIFE {} POW {} HIT {} JUG {}",
                    p.life, p.power, p.hit_count, p.juggle
                ),
            ];
            let x = if side == 0 { 6.0 } else { screen_w - 6.0 };
            for (k, line) in lines.iter().enumerate() {
                let y = 40.0 + k as f32 * 7.0;
                let wpx = line.len() as f32 * 4.0;
                let cx = if side == 0 {
                    x + wpx / 2.0
                } else {
                    x - wpx / 2.0
                };
                draw_text(r, line, hud(cx, y), u, [1.0, 1.0, 0.6, 0.95]);
            }
            // input history, newest at the bottom
            let hist = &self.input_history[side];
            for (k, b) in hist.iter().rev().take(12).enumerate() {
                let mut s = String::new();
                for (on, ch) in [
                    (b.u, 'U'),
                    (b.d, 'D'),
                    (b.l, 'L'),
                    (b.r, 'R'),
                    (b.a, 'A'),
                    (b.b, 'B'),
                    (b.c, 'C'),
                    (b.x, 'X'),
                    (b.y, 'Y'),
                    (b.z, 'Z'),
                    (b.s, 'S'),
                ] {
                    s.push(if on { ch } else { '.' });
                }
                let y = 160.0 - k as f32 * 6.0;
                let wpx = s.len() as f32 * 4.0;
                let cx = if side == 0 {
                    x + wpx / 2.0
                } else {
                    x - wpx / 2.0
                };
                let alpha = 1.0 - k as f32 * 0.07;
                draw_text(r, &s, hud(cx, y), u, [0.8, 0.9, 1.0, alpha]);
            }
        }
    }

    /// Two a side in an arena: what life the others have left, over their
    /// heads, and a mark on the enemy the player is at.
    fn draw_foes(&self, r: &mut Renderer, u: f32) {
        let w = &self.world;
        if !w.free_team() || w.round.round_state() != 2 || w.free_scene_on() {
            return;
        }
        let Some(main) = w.free_main() else { return };
        let foe = w.free_foe(main);
        let own = w.foes_own();
        for (i, p) in w.players.iter().enumerate() {
            let there = !p.removed && !p.standby && p.helper_index == 0 && p.player_type;
            if !there || !p.alive() {
                continue;
            }
            let Some((feet, top, _)) = self.player_view(i) else {
                continue;
            };
            let color = if own == Some(i) {
                crate::elements::OWN
            } else if p.team == w.players[main].team {
                [0.35, 0.8, 1.0, 1.0]
            } else {
                [1.0, 0.27, 0.2, 1.0]
            };
            let ink = [0.04, 0.04, 0.06, 0.85];
            // (the further it stands the smaller it is drawn)
            let at = w.free_spot(i);
            let [.., k, _] = w.free_point([at.x, at.z, at.y]);
            let head = feet[1] + (top - feet[1]) * k;
            let (x, y, half) = (feet[0], head - 6.0 * u, 16.0 * u);
            let part = (p.life as f32 / p.life_max.max(1) as f32).clamp(0.0, 1.0);
            r.rect([x - half - u, y - u], [x + half + u, y + 4.0 * u], ink);
            let end = x - half + half * 2.0 * part;
            r.rect([x - half, y], [end, y + 3.0 * u], color);
            if foe != Some(i) && own != Some(i) {
                continue;
            }
            // an arrowhead that points down at it, the player's own bigger
            let (mark, big) = if own == Some(i) {
                (color, 1.5)
            } else {
                ([1.0, 0.85, 0.2, 1.0], 1.0)
            };
            let tex = r.white();
            for (g, color) in [(1.4 * u, ink), (0.0, mark)] {
                let (up, low) = (y - (3.0 + 11.0 * big) * u - g, y - 3.0 * u + g);
                let wide = 8.0 * big * u + g;
                r.draw_quad(&rugen_render::Quad {
                    tex,
                    pal: None,
                    corners: [[x - wide, up], [x + wide, up], [x, low], [x, low]],
                    color,
                    tint: Tint::default(),
                    blend: Blend::Alpha,
                    clip: None,
                    strips: 1,
                });
            }
        }
    }

    /// An arena's floor is wider than the picture: an arrow by its edge
    /// for everybody who is out of it, and how far away that is.
    fn draw_whereabouts(
        &self,
        r: &mut Renderer,
        hud: &dyn Fn(f32, f32) -> [f32; 2],
        u: f32,
        size: [f32; 2],
    ) {
        let w = &self.world;
        if !w.in_free() || w.round.round_state() != 2 || w.free_scene_on() {
            return;
        }
        let Some(main) = w.free_main() else { return };
        let origin = hud(0.0, 0.0);
        for (i, p) in w.players.iter().enumerate() {
            let there = !p.removed && !p.standby && p.helper_index == 0 && p.player_type;
            if i == main || !there || !p.alive() {
                continue;
            }
            let Some((feet, top, _)) = self.player_view(i) else {
                continue;
            };
            let at = [feet[0], (feet[1] + top) / 2.0];
            let at = [0, 1].map(|k| (at[k] - origin[k]) / u);
            let floor = w.free_spot(i);
            let [x, _, _, near] = w.free_point([floor.x, floor.z, floor.y]);
            let Some((tip, way)) = whereabouts(at, [x - w.cam_x, near], size) else {
                continue;
            };
            let far = w.free_dist(main, i) / w.depth_unit();
            let k = size[1] * 0.05 * (1.25 - far / 4000.0).clamp(0.8, 1.2);
            let ink = [0.04, 0.04, 0.06, 0.9];
            let color = if p.team == w.players[main].team {
                [0.35, 0.8, 1.0, 1.0]
            } else {
                [1.0, 0.27, 0.2, 1.0]
            };
            let tex = r.white();
            // along the way it points, and to its side
            let spot = |along: f32, side: f32| {
                hud(
                    tip[0] + way[0] * along * k - way[1] * side * k,
                    tip[1] + way[1] * along * k + way[0] * side * k,
                )
            };
            let mut arrow = |g: f32, color: [f32; 4]| {
                let (point, notch) = (spot(1.0 + g * 1.6, 0.0), spot(-0.45 - g, 0.0));
                for side in [-1.0, 1.0] {
                    let back = spot(-0.9 - g, side * (0.8 + g * 1.2));
                    r.draw_quad(&rugen_render::Quad {
                        tex,
                        pal: None,
                        corners: [point, back, notch, notch],
                        color,
                        tint: Tint::default(),
                        blend: Blend::Alpha,
                        clip: None,
                        strips: 1,
                    });
                }
            };
            arrow(0.18, ink);
            arrow(0.0, color);
            let px = size[1] / 240.0;
            let mid = [
                tip[0] - way[0] * k * 2.0,
                tip[1] - way[1] * k * 2.0 - 2.5 * px,
            ];
            let far = format!("{:.0} M", (far / 20.0).max(1.0));
            draw_text(r, &far, hud(mid[0] + px, mid[1] + px), px * u, ink);
            draw_text(r, &far, hud(mid[0], mid[1]), px * u, [1.0; 4]);
        }
    }

    /// The debugger's selected player: a bar over its head and its name.
    fn draw_debug_marker(&self, r: &mut Renderer, u: f32) {
        let Some(d) = self.debugger.as_ref() else {
            return;
        };
        let Some((feet, top, half)) = self.player_view(d.selected) else {
            return;
        };
        let yellow = [1.0, 0.82, 0.25, 1.0];
        let y = top - 6.0 * u;
        r.rect(
            [feet[0] - half, y - 2.0 * u],
            [feet[0] + half, y + 1.0 * u],
            yellow,
        );
        let label = tf(
            "debug.selected_dash_who",
            &[(
                "who",
                &crate::debugger::Debugger::who(&self.world, d.selected),
            )],
        );
        let w = label.chars().count() as f32 * 4.0 * u + 6.0 * u;
        let (x0, y0) = (feet[0] - w / 2.0, y - 13.0 * u);
        r.rect([x0, y0], [x0 + w, y0 + 9.0 * u], [0.08, 0.07, 0.06, 0.92]);
        draw_text(r, &label, [feet[0], y0 + 2.0 * u], u, yellow);
    }

    /// Queue this frame's draws; the shell calls `begin` before and `end` after.
    pub fn render(&mut self, r: &mut Renderer) -> (Camera, [f64; 4]) {
        // who watches sees it from a camera of its own; the fight goes on
        // from the other (what the stick means depends on it)
        let seen = self.viewer.next(&self.world).filter(|_| self.watched());
        let seen = seen.or(self.own_cam);
        let was = seen.map(|cam| self.world.free_lend(cam));
        let out = self.render_fight(r);
        if let Some(cam) = was {
            self.world.free_lend(cam);
        }
        out
    }

    fn render_fight(&mut self, r: &mut Renderer) -> (Camera, [f64; 4]) {
        self.prefetch(r, fight_upload_budget());
        let (ground, stage_w, stage_h) = (
            self.world.stage.zoffset,
            self.world.stage.width,
            self.world.stage.height,
        );
        let items = self.collect_items(r);
        let show_boxes = self.show_boxes || self.training.as_ref().is_some_and(|t| t.cfg.hitboxes);
        // the fighters' own Zoom (supers, intros, wins); an arena stage keeps
        // its wide view, where the pit and the platforms matter
        let arena = self.is_arena();
        // (a Free Arena has a camera of its own)
        let free = self.world.in_free().then(|| self.world.free_view());
        let still = arena || free.is_some();
        let sim = rugen_sim::view::View {
            x: self.world.cam_x,
            y: self.world.cam_y,
            zoom: self.world.cam_zoom,
        };
        let cam = pulled_back(sim, self.view_in.max(self.world.zoom_out_limit()));
        let cam = self.world.held_view(cam);
        let mut view = cam;
        if self.fighter_zoom != crate::config::FighterZoom::Off && !still {
            view = self.world.view();
            view.zoom *= cam.zoom / sim.zoom;
        }
        let close = self.fx.close().filter(|_| !still && !self.hud_hidden);
        if close.is_some() {
            // (one that already moves the view itself is left alone)
            let own = (view.zoom - cam.zoom).abs() > 0.01;
            if !own {
                (view.x, view.zoom) = self.fx.view(&self.world, view.x, view.zoom, stage_w);
            }
        }
        if free.is_some() {
            // (a super made for the screen's middle stays there)
            let to = if self.on_glass && !self.world.free_scene_on() {
                ASIDE
            } else {
                0.0
            };
            self.aside += (to - self.aside) * 0.1;
            let aside = self.aside * self.world.stage.width;
            (view.x, view.y, view.zoom) = (sim.x + aside, 0.0, 1.0);
        } else if !arena {
            let fighting = self.world.round.round_state() == 2;
            view = no_closer(view, cam, self.fighter_zoom.limit(fighting));
            view = self.world.held_view(view);
        }
        let cam_x = view.x;
        let shake = self.world.envshake.offset;
        let cam_x = cam_x + shake[0];
        let cam_y = view.y + shake[1];
        let zoom = view.zoom * self.zoom;
        // (two a side nothing darkens the floor: four are to be told apart)
        let bg_tint = if self.world.free_team() {
            Tint::default()
        } else {
            tint(self.world.bgpalfx.sample())
        };
        // every root player's 9000,0 (team partners get small faces)
        let portraits: Vec<_> = (0..self.world.players.len())
            .map(|i| {
                let (root, data) = (
                    self.world.players[i].helper_index == 0,
                    self.world.players[i].data,
                );
                // (a portrait in the fighter's palette wears its colour)
                let palmap = self.world.players[i].palmap.clone();
                root.then(|| self.sprite_from(r, Some(data), 9000, 0, &palmap))
                    .flatten()
            })
            .collect();
        let mut stage_visual = self.stage_visual.take();
        let mut lifebar = self.lifebar.take();
        let (w, h) = r.size();
        let aspect = w as f32 / h as f32;
        // the stage's width fills the window's (MUGEN, Ikemen GO): the
        // simulation keeps fighters inside exactly that width, so a wider
        // view would show them stopped short of the edge. The height follows
        // the window, cut or overdrawn by the stage's cuthigh / cutlow /
        // overdrawlow; the ground line stays put on screen at any zoom.
        // HUD coordinates are "screen" units mapped back into the zoomed
        // world so bars never scale with the camera
        let (screen_w, screen_h) = if arena {
            // rugen's [Arena] stages have no walls and need the whole
            // height: the window's width at the stage's height
            (stage_h * aspect, stage_h)
        } else {
            (stage_w, stage_w / aspect.max(0.1))
        };
        let framing = stage_visual.as_ref().map_or(
            crate::stage::Framing {
                zoffset: ground,
                height: stage_h,
                ..Default::default()
            },
            |sv| sv.framing,
        );
        // arena stages lift the ground toward two thirds of the screen as
        // the camera pulls back, so the pit below shows as well as the sky
        let ground_level = if arena {
            arena_ground_frac(ground / stage_h, zoom) * stage_h
        } else {
            framing.ground_level(screen_h)
        };
        let center_y = ground - (ground_level - screen_h / 2.0) / zoom;
        let u = 1.0 / zoom;
        let hud_left = cam_x - screen_w * u / 2.0;
        let hud_w = screen_w * u;
        let hud_top = center_y - screen_h * u / 2.0;
        let hud = |sx: f32, sy: f32| [hud_left + sx * u, hud_top + sy * u];
        if let Some(sv) = stage_visual.as_mut() {
            sv.set_platform_offsets(
                rugen_sim::hazards::platform_views(&self.world)
                    .iter()
                    .map(|v| (v.platform, v.offset))
                    .collect(),
            );
        }
        // AssertSpecial nobg / nofg / nobardisplay from any fighter (a super's
        // cut-in hides the stage and the bars)
        let asserted = |f: u32| {
            self.world
                .players
                .iter()
                .any(|p| !p.removed && p.asserted(f))
        };
        let (no_bg, no_fg, no_bars) = (
            asserted(rugen_sim::player::assert::NOBG),
            asserted(rugen_sim::player::assert::NOFG),
            asserted(rugen_sim::player::assert::NOBARDISPLAY),
        );
        let bg_view = crate::stage::BgView {
            // Ikemen keeps the camera's y multiplied by its zoom
            pos: [cam_x, view.y * zoom],
            zoom,
            screen: [screen_w, screen_h],
            stage: true,
            ground_level,
            shake_y: shake[1],
            origin: [hud_left, hud_top],
            k: u,
            clip: None,
        };
        // EnvColor: instead of the stage, and over the fighters too unless
        // it is `under`
        let env = Some(self.world.envcolor).filter(|e| e.time > 0);
        let env_rect = |r: &mut Renderer, e: rugen_sim::view::EnvColor| {
            let [cr, cg, cb] = e.rgb.map(|v| f32::from(v) / 255.0);
            r.rect([-8000.0, -8000.0], [8000.0, 8000.0], [cr, cg, cb, 1.0]);
        };
        let (no_bg, no_fg) = (no_bg || env.is_some(), no_fg || env.is_some());
        match stage_visual.as_mut().filter(|_| !no_bg) {
            Some(sv) => match &free {
                Some(v) => {
                    sv.free_floor(self.world.free_walls(), self.world.depth_unit());
                    let half = [screen_w * u / 2.0, screen_h * u / 2.0];
                    let aim = [self.world.cam_x - cam_x, ground + v.lift - cam_y - center_y];
                    sv.draw_free(r, v, half, aim, bg_tint, &self.world);
                }
                None => sv.draw_bg(r, 0, &bg_view, bg_tint),
            },
            None if env.is_some() => env_rect(r, env.unwrap_or_default()),
            None if no_bg => r.rect([-8000.0, -8000.0], [8000.0, 8000.0], [0.0, 0.0, 0.0, 1.0]),
            None => r.rect(
                [-4000.0, ground],
                [4000.0, ground + 1.0],
                [0.35, 0.35, 0.35, 1.0],
            ),
        }
        let mut brightness = self.world.superbrightness;
        if self.world.free_team() {
            brightness = brightness.max(0.8);
        }
        if let Some(c) = close.filter(|_| !no_bg) {
            let size = [screen_w, screen_h];
            let taken = self.draw_super_card(r, c, &hud, u, size, lifebar.as_mut());
            brightness += (1.0 - brightness) * taken;
        }
        let floor = ground - cam_y;
        let fx_unit = stage_w / 320.0;
        if !no_bg {
            self.fx.draw_floor(r, floor, fx_unit);
        }
        // screen space (Ikemen draws it with camera scale 1 and no shake):
        // into world units around the unshaken view, `u` world units per
        // screen unit
        let mut items = items;
        let screen_left = view.x - screen_w * u / 2.0;
        for it in items.iter_mut() {
            if it.screen.is_some() {
                it.pos = [
                    screen_left + (screen_w / 2.0 + it.pos[0]) * u,
                    hud_top + it.pos[1] * u - ground + cam_y,
                ];
                it.scale = [it.scale[0] * u, it.scale[1] * u];
            } else if let Some([x, lift, s]) = it.floor {
                it.pos = [x, it.pos[1] * s];
                it.scale = [it.scale[0] * s, it.scale[1] * s];
                it.lift = lift;
            } else if self.world.in_depth() {
                // further in: smaller, closer to the middle, higher up
                let s = rugen_sim::depth::scale_at(it.z);
                it.pos = [view.x + (it.pos[0] - view.x) * s, it.pos[1] * s];
                it.scale = [it.scale[0] * s, it.scale[1] * s];
                it.lift = it.z * self.world.depth_unit();
            }
        }
        if let Some(sv) = stage_visual.as_ref().filter(|_| !no_bg) {
            self.draw_floor_fx(r, &items, ground - cam_y, sv.reflection, true);
            crate::elements::draw(&self.world, r, ground - cam_y);
            crate::elements::rings(&self.world, r, ground - cam_y);
            if !self.world.props().is_empty() {
                let me = (!self.watched())
                    .then(|| Some(self.own_fighter()))
                    .flatten();
                let near = me.and_then(|i| self.world.prop_near(i));
                crate::props::Pen::new(&self.world, r, ground - cam_y, bg_tint).floor(near);
            }
            let shadow = crate::stage::FloorFx {
                soft: sv.shadow.soft || free.is_some(),
                ..sv.shadow
            };
            self.draw_floor_fx(r, &items, ground - cam_y, shadow, false);
        }
        let glows = Some(self.own_fighter());
        // what stands about goes between the fighters, by how near it is
        let mut props = crate::props::in_order(&self.world);
        props.reverse();
        let is_body = |it: &Item| it.who.0 == 'P' && it.layer >= 0;
        let last = items.iter().rposition(is_body);
        for (n, it) in items.iter().enumerate() {
            // (in front of every fighter: before what is in front of them all)
            let all = last.is_none_or(|l| n > l);
            while !no_bg
                && (all || is_body(it))
                && props.last().is_some_and(|q| all || q.0 < it.z)
                && let Some((_, q)) = props.pop()
            {
                crate::props::Pen::new(&self.world, r, ground - cam_y, bg_tint).draw(&q);
            }
            let frame = &it.frame;
            let origin = [it.pos[0], ground + it.lift + it.pos[1] - cam_y];
            if let Some((tex, pal, axis)) = it.spr {
                let mut d = Draw::new(
                    tex,
                    pal,
                    [
                        origin[0] + frame.x as f32 * it.scale[0] * it.facing,
                        origin[1] + frame.y as f32 * it.scale[1] * it.vfacing,
                    ],
                    axis,
                );
                d.hflip = (it.facing < 0.0) != frame.hflip;
                d.vflip = (it.vfacing < 0.0) != frame.vflip;
                d.scale = [frame.xscale * it.scale[0], frame.yscale * it.scale[1]];
                d.blend = it.blend;
                d.angle = it.angle;
                d.tint = it.tint;
                if it.angle != 0.0 {
                    // rotate about the player's axis, not the sprite's
                    let (dx, dy) = (d.pos[0] - origin[0], d.pos[1] - origin[1]);
                    let rad = it.angle * (std::f32::consts::PI / 180.0);
                    let (sn, cs) = (libm::sinf(rad), libm::cosf(rad));
                    d.pos = [origin[0] + dx * cs + dy * sn, origin[1] - dx * sn + dy * cs];
                }
                let body = it.who.0 == 'P'
                    && it.blend == Blend::Alpha
                    && self.world.players[it.who.1].helper_index == 0;
                if body
                    && glows == Some(it.who.1)
                    && let (Some(a), Some([x0, y0, x1, y1])) = (self.aura, self.body())
                {
                    let side = (y1 - y0) * crate::touch::AURA_SIDE;
                    let cell = a.src[2] as f32;
                    let axis = crate::touch::AURA_FEET.map(|v| v * cell);
                    let mut g = Draw::new(a.tex, None, [(x0 + x1) / 2.0, y1], axis);
                    g.scale = [side / cell; 2];
                    g.src = Some(a.src);
                    g.color = [1.0, 1.0, 1.0, a.alpha];
                    r.draw(g);
                }
                if body
                    && close.is_some()
                    && let Some((away, a)) = self.fx.ghosts(it.who.1, fx_unit)
                {
                    for dir in [-1.0, 1.0] {
                        let mut g = d;
                        g.pos[0] += dir * away;
                        g.color[3] *= a;
                        r.draw(g);
                    }
                }
                if body && self.fx.outline {
                    let o = 0.9 * fx_unit;
                    for (dx, dy) in [(-o, 0.0), (o, 0.0), (0.0, -o), (0.0, o)] {
                        let mut g = d;
                        g.pos = [d.pos[0] + dx, d.pos[1] + dy];
                        g.tint = Tint {
                            mul: [0.0; 3],
                            ..Default::default()
                        };
                        r.draw(g);
                    }
                }
                r.draw(d);
            }
            if show_boxes && let Some(boxes) = it.boxes.and_then(|b| self.boxes_frame(b)) {
                let frame = boxes;
                for pl in self.world.stage.platforms.iter().filter(|p| !p.gone) {
                    r.rect(
                        [pl.x1, ground + pl.y - cam_y - 1.0],
                        [pl.x2, ground + pl.y - cam_y + 1.0],
                        [0.2, 1.0, 0.4, 0.9],
                    );
                }
                for (boxes, color) in [
                    (&frame.clsn2, [0.2, 0.4, 1.0, 0.9]),
                    (&frame.clsn1, [1.0, 0.2, 0.2, 0.9]),
                ] {
                    for b in boxes {
                        let (x1, x2) = (
                            b[0] as f32 * it.scale[0] * it.facing,
                            b[2] as f32 * it.scale[0] * it.facing,
                        );
                        let min = [
                            origin[0] + x1.min(x2),
                            origin[1] + b[1] as f32 * it.scale[1],
                        ];
                        let max = [
                            origin[0] + x1.max(x2),
                            origin[1] + b[3] as f32 * it.scale[1],
                        ];
                        r.rect_outline(min, max, 1.0, color);
                        r.rect(min, max, [color[0], color[1], color[2], 0.15]);
                    }
                }
            }
        }
        self.fx.draw(r, floor, fx_unit);
        if !self.hud_hidden && !no_bars {
            self.draw_foes(r, u);
            self.draw_whereabouts(r, &hud, u, [screen_w, screen_h]);
        }
        self.draw_debug_marker(r, u);
        self.draw_hazards(r, ground, cam_y, cam_x, screen_w * u);
        while !no_bg && let Some((_, q)) = props.pop() {
            crate::props::Pen::new(&self.world, r, ground - cam_y, bg_tint).draw(&q);
        }
        self.draw_arena_items(r, ground, cam_y);
        if let Some(sv) = stage_visual
            .as_mut()
            .filter(|_| !no_bg && !no_fg && free.is_none())
        {
            sv.draw_bg(r, 1, &bg_view, bg_tint);
        }
        if let Some(e) = env.filter(|e| !e.under) {
            env_rect(r, e);
        }
        if self.overlay {
            self.draw_overlay(r, &hud, u, screen_w);
        }
        // a theme that draws its HUD as a screen has everything there
        let on_screen = !self.hud_hidden && lifebar.as_ref().is_some_and(|lb| lb.has_screen());
        let coded = !self.hud_hidden && !on_screen;
        if let Some(t) = self.training.as_ref().filter(|_| coded) {
            t.draw(
                r,
                &crate::training::Hud {
                    at: &hud,
                    u,
                    screen_w,
                    screen_h,
                },
            );
        }
        if let Some(t) = self.tutorial.as_ref().filter(|_| !on_screen) {
            let lines = t.text();
            // screenpack fonts when the fight.def has them, else the built-in
            // 3x5 font; lines stack by their real height so a big title
            // never runs into the hint below it
            let fonts = [(4, 0), (3, 1), (1, 5)];
            let builtin = [
                (2.0, [1.0, 0.9, 0.3, 1.0]),
                (1.2, [1.0, 1.0, 1.0, 1.0]),
                (1.0, [0.7, 0.8, 1.0, 1.0]),
            ];
            let ink = |k: usize| {
                lifebar
                    .as_ref()
                    .and_then(|lb| lb.text_ink(fonts[k].0, &lines[k]))
                    .unwrap_or_else(|| {
                        // the built-in font draws down from the given top
                        let px = builtin[k].0;
                        [lines[k].chars().count() as f32 * 4.0 * px, 0.0, 5.0 * px]
                    })
            };
            let inks = [ink(0), ink(1), ink(2)];
            let layout = tutorial_layout(&inks);
            let half = layout.width / 2.0;
            r.rect(
                hud(screen_w / 2.0 - half, layout.top),
                hud(screen_w / 2.0 + half, layout.bottom),
                [0.0, 0.0, 0.0, 0.55],
            );
            for (k, (index, bank)) in fonts.iter().enumerate() {
                let base = layout.baselines[k];
                let drawn = lifebar.as_mut().is_some_and(|lb| {
                    lb.text_at(r, *index, &lines[k], hud(screen_w / 2.0, base), *bank, 0, u)
                });
                if !drawn {
                    let (px, col) = builtin[k];
                    draw_text(r, &lines[k], hud(screen_w / 2.0, base), px * u, col);
                }
            }
        }
        if !on_screen {
            self.draw_flee_overlay(r, &hud, u, screen_w, screen_h, lifebar.as_mut());
            self.draw_watch_overlay(r, &hud, u, screen_w, screen_h, lifebar.as_mut());
            self.draw_announce(r, &hud, u, screen_w, lifebar.as_mut());
        }
        if let Some(lb) = lifebar.as_mut() {
            self.draw_before_line(r, &hud, u, [screen_w, screen_h], lb);
        }
        if !self.hud_hidden && self.training.is_none() && self.tutorial.is_none() {
            let size = [screen_w, screen_h];
            if let Some(lb) = lifebar.as_mut().filter(|_| !on_screen) {
                self.draw_intro_cards(r, &hud, u, size, lb);
                self.draw_talk(r, &hud, u, size, floor, lb);
            }
            self.show.draw(r, &hud, size);
        }
        if coded
            && let Some(lb) = lifebar.as_mut()
            && self.world.combat.perks()
        {
            crate::perkhud::Ctx {
                hud: &hud,
                u,
                size: [screen_w, screen_h],
                scale: self.text_size.hud(),
            }
            .draw(r, lb, &self.world);
        }
        if brightness < 1.0 {
            r.rect(
                [-4000.0, -4000.0],
                [4000.0, 4000.0],
                [0.0, 0.0, 0.0, 1.0 - brightness],
            );
        }
        // from one round to the next through black, under the bars and ROUND n
        let dark = round_fade(&self.world);
        if dark > 0.0 {
            r.rect([-8000.0, -8000.0], [8000.0, 8000.0], [0.0, 0.0, 0.0, dark]);
        }
        // many fighters hide the bars until the fight starts, and with
        // them ROUND n and FIGHT never showed (the first round's name
        // stays under the intros)
        let round = &self.world.round;
        let calling = round.finish == rugen_sim::round::Finish::NotYet
            && (round.round_no > 1 || round.intro <= round.config.ctrl_time);
        if self.hud_hidden {
        } else if let Some(lb) = lifebar.as_mut().filter(|_| on_screen) {
            let ([left, top], [right, bottom]) = (hud(0.0, 0.0), hud(screen_w, screen_h));
            let view = [left, top, right, bottom];
            let more = self.hud_extras(r, view, floor);
            let shown = [!no_bars, !no_bars || calling];
            lb.draw_screen(r, &self.world, view, &portraits, shown, &more);
            if arena && !no_bars {
                let anchor = hud(screen_w / 2.0, 140.0 * screen_h / 720.0);
                let px = u * screen_h / lb.localcoord[1].max(1.0);
                self.draw_arena_hints(r, lb, px, [ground, cam_y, hud_top], anchor);
            }
        } else if no_bars {
            if let Some(lb) = lifebar.as_mut().filter(|_| calling) {
                let lc = lb.localcoord;
                let ratio = (screen_h / lc[1].max(1.0)).min(screen_w / lc[0].max(1.0));
                let x_off = (screen_w - lc[0] * ratio) / 2.0;
                let lb_hud = |x: f32, y: f32| hud(x * ratio + x_off, y * ratio);
                lb.draw_shown(r, &lb_hud, u * ratio);
            }
        } else if let Some(lb) = lifebar.as_mut() {
            // fight.def space (usually 320x240) scaled to the stage height and centred
            let lc = lb.localcoord;
            // never wider than the window: narrow windows shrink the HUD instead of cutting it
            let ratio = (screen_h / lc[1].max(1.0)).min(screen_w / lc[0].max(1.0));
            let x_off = (screen_w - lc[0] * ratio) / 2.0;
            let lb_hud = |x: f32, y: f32| hud(x * ratio + x_off, y * ratio);
            // wider than the fight.def: each side's bars move out to its edge
            let tag_keys = self.tag_keys();
            lb.draw(
                r,
                &self.world,
                &lb_hud,
                u * ratio,
                &portraits,
                x_off / ratio,
                arena,
                &tag_keys,
            );
            if let Some((left, right)) = &self.run_hud {
                lb.draw_run_strip(r, &lb_hud, u * ratio, left, right);
            }
            let cpu = self.cpu_sides();
            for side in (0..2).filter(|&s| cpu[s]) {
                lb.draw_side_tag(r, &lb_hud, u * ratio, x_off / ratio, side, t("common.cpu"));
            }
            if arena {
                let anchor = lb_hud(lc[0] / 2.0, 140.0 * lc[1] / 720.0);
                self.draw_arena_hints(r, lb, u * ratio, [ground, cam_y, hud_top], anchor);
            }
        } else {
            // life bars (screen units via `hud`)
            for (i, p) in self
                .world
                .players
                .iter()
                .enumerate()
                .filter(|(i, p)| p.helper_index == 0 && !self.world.is_support(*i))
            {
                let frac = (p.life.max(0) as f32 / p.life_max.max(1) as f32).clamp(0.0, 1.0);
                let bar_w = screen_w * 0.4;
                let (x0, x1) = if i == 0 {
                    (10.0, 10.0 + bar_w)
                } else {
                    (screen_w - 10.0 - bar_w, screen_w - 10.0)
                };
                r.rect(hud(x0, 8.0), hud(x1, 16.0), [0.1, 0.1, 0.1, 0.9]);
                let (fx0, fx1) = if i == 0 {
                    (x1 - bar_w * frac, x1)
                } else {
                    (x0, x0 + bar_w * frac)
                };
                r.rect(hud(fx0, 8.0), hud(fx1, 16.0), [0.9, 0.8, 0.2, 1.0]);
                let pf = (p.power as f32 / p.power_max.max(1) as f32).clamp(0.0, 1.0);
                let (px0, px1) = if i == 0 {
                    (x0, x0 + bar_w * pf)
                } else {
                    (x1 - bar_w * pf, x1)
                };
                r.rect(
                    hud(x0, screen_h - 14.0),
                    hud(x1, screen_h - 10.0),
                    [0.1, 0.1, 0.1, 0.9],
                );
                r.rect(
                    hud(px0, screen_h - 14.0),
                    hud(px1, screen_h - 10.0),
                    [0.3, 0.6, 1.0, 1.0],
                );
            }
            // round clock, win marks, announcements
            let clock = self.world.round.clock();
            if clock >= 0 {
                draw_number(
                    r,
                    clock,
                    hud(screen_w / 2.0, 8.0),
                    2.0 * u,
                    [1.0, 1.0, 1.0, 1.0],
                );
            }
            for (i, wins) in self.world.round.wins.iter().enumerate() {
                for k in 0..*wins {
                    let x = if i == 0 {
                        10.0 + k as f32 * 8.0
                    } else {
                        screen_w - 15.0 - k as f32 * 8.0
                    };
                    r.rect(hud(x, 20.0), hud(x + 5.0, 25.0), [1.0, 0.9, 0.3, 1.0]);
                }
            }
            if !self.net_status.is_empty() {
                draw_text(
                    r,
                    &self.net_status,
                    hud(screen_w / 2.0, screen_h - 4.0),
                    u,
                    [0.8, 0.9, 1.0, 0.9],
                );
            }
            if let Some((text, _)) = &self.banner {
                draw_text(
                    r,
                    text,
                    hud(screen_w / 2.0, screen_h * 0.35),
                    3.0 * u,
                    [1.0, 1.0, 1.0, 1.0],
                );
            }
        }
        if !on_screen {
            self.draw_net_quality(r, &hud, u, screen_w);
        }
        let _ = hud_w;
        let cam = Camera {
            screen: [screen_w, screen_h],
            center: [cam_x, center_y],
            zoom,
        };
        let clear = stage_visual
            .as_ref()
            .map_or([0.08, 0.08, 0.1, 1.0], |sv| sv.clear_color);
        self.stage_visual = stage_visual;
        self.lifebar = lifebar;
        (cam, clear)
    }
}

impl Match {
    /// Tag teams a player drives: the TAG key, for the power bar's side.
    fn tag_keys(&self) -> [Option<String>; 2] {
        [0, 1].map(|s| {
            (self.world.team_mode(s) == TeamMode::Tag && self.setup.ai[s] == 0)
                .then(|| self.tag_labels[s].clone())
        })
    }

    /// VS MODE against the computer: the sides that say CPU.
    fn cpu_sides(&self) -> [bool; 2] {
        let versus = self.setup.mode == Some(crate::game::Mode::Versus) && !self.is_arena();
        [0, 1].map(|s| versus && self.setup.ai[s] > 0)
    }

    /// An arena's tags: over fighters and platforms, and `wind_at` a gust
    /// that comes or blows. `px`: world units a HUD pixel.
    fn draw_arena_hints(
        &self,
        r: &mut Renderer,
        lb: &mut crate::lifebar::Lifebar,
        px: f32,
        [ground, cam_y, view_top]: [f32; 3],
        wind_at: [f32; 2],
    ) {
        let design = px * lb.localcoord[1] / 720.0;
        for (mut anchor, mut hint) in self.arena_hints(ground, cam_y) {
            // no room over it (the top of the view): under it
            if anchor[1] - hint.design_height() * design < view_top {
                hint.below = true;
                anchor[1] += 12.0;
            }
            lb.draw_hint(r, anchor, px, &hint);
        }
        if let Some(hint) = wind_hint(rugen_sim::hazards::wind(&self.world)) {
            lb.draw_hint(r, wind_at, px, &hint);
        }
    }

    /// What a HUD screen shows beyond the fight itself. `view`: the window's
    /// corners in the world, `floor` the ground's height there.
    fn hud_extras(
        &mut self,
        r: &mut Renderer,
        [left, top, right, bottom]: [f32; 4],
        floor: f32,
    ) -> crate::hud::Extras {
        let quiet = self.training.is_some() || self.tutorial.is_some();
        let cards = if quiet { 0.0 } else { self.show.cards() };
        let mut big = [None, None];
        for (side, art) in big.iter_mut().enumerate().filter(|_| cards > 0.0) {
            let Some(i) = self.world.side_leader(side) else {
                continue;
            };
            let p = &self.world.players[i];
            let (data, palmap) = (p.data, p.palmap.clone());
            *art = self
                .sprite_from(r, Some(data), 9000, 1, &palmap)
                .or_else(|| self.sprite_from(r, Some(data), 9000, 0, &palmap));
        }
        let perks = self.world.combat.perks();
        let caption = self.show.caption.as_ref().filter(|_| !quiet);
        let say = |side: usize| {
            let c = self.show.bubbles[side].as_ref().filter(|_| !quiet)?;
            let p = &self.world.players[self.world.side_leader(side)?];
            let [x, y] = self.over_head(p, floor);
            Some(crate::hud::Say {
                text: c.text.clone(),
                alpha: c.fade(),
                head: [(x - left) / (right - left), (y - top) / (bottom - top)],
            })
        };
        crate::hud::Extras {
            arena: self.is_arena(),
            board: self
                .board
                .as_ref()
                .map_or(serde_json::Value::Null, crate::board::Board::data),
            say: [say(0), say(1)],
            ask: self
                .online_menu()
                .or_else(|| perks.then(|| crate::perkhud::ask(&self.world)).flatten()),
            watch: self.watching(),
            link: self.link(),
            lesson: self.tutorial.as_ref().map(|t| t.text()),
            drill: self
                .training
                .as_ref()
                .map(|t| t.drill())
                .unwrap_or_default(),
            cards,
            big,
            perks: [0, 1].map(|s| {
                let mut lines = crate::perkhud::timers(&self.world, s);
                if perks {
                    lines.extend(crate::perkhud::lines(&self.world, s));
                }
                lines
            }),
            cpu: self.cpu_sides(),
            tag_keys: self.tag_keys(),
            calls: [0, 1].map(|s| {
                let calls = self.announce[s].iter();
                calls
                    .map(|(text, left)| (text.clone(), ANNOUNCE_TICKS - left, *left))
                    .collect()
            }),
            strip: self.run_hud.clone(),
            caption: caption.map(|c| (c.text.clone(), c.fade())),
        }
    }

    /// Fighters' shadows (subtractive, black) or reflections (additive) on
    /// the floor, MUGEN `[Shadow]` / `[Reflection]`: each body's picture
    /// flipped about the ground line, squashed by `yscale`, sheared by
    /// `xshear` and faded by `fade.range`. `floor` is the ground's y.
    fn draw_floor_fx(
        &self,
        r: &mut Renderer,
        items: &[Item],
        floor: f32,
        fx: crate::stage::FloorFx,
        reflection: bool,
    ) {
        use rugen_sim::player::assert;
        if fx.intensity <= 0.0 || fx.yscale == 0.0 {
            return;
        }
        let w = &self.world;
        if !reflection
            && w.players
                .iter()
                .any(|p| !p.removed && p.asserted(assert::GLOBALNOSHADOW))
        {
            return;
        }
        for it in items {
            let (Some((tex, pal, axis)), None, 'P') = (it.spr, it.screen, it.who.0) else {
                continue;
            };
            if !reflection && w.players[it.who.1].asserted(assert::NOSHADOW) {
                continue;
            }
            // (on a free floor it tells where who is up there will come down)
            let below = w.in_free();
            let y = if below { 0.0 } else { it.pos[1] };
            let mut alpha = 1.0;
            if let Some([top, bottom]) = fx.fade.filter(|_| !below) {
                if y <= top {
                    continue;
                }
                if y < bottom {
                    alpha = (y - top) / (bottom - top);
                }
            }
            let (tw, th) = r.texture_size(tex);
            let frame = &it.frame;
            // the image's own scale, its vertical part flipped and squashed
            let sx = frame.xscale * it.scale[0] * fx.xscale;
            let sy = frame.yscale * it.scale[1] * fx.yscale;
            let anchor = [
                it.pos[0] + fx.offset[0],
                floor + it.lift - y * fx.yscale + fx.offset[1],
            ];
            let pos = [
                anchor[0] + frame.x as f32 * it.scale[0] * it.facing,
                anchor[1] - frame.y as f32 * sy * it.vfacing,
            ];
            let hflip = (it.facing < 0.0) != frame.hflip;
            // a positive yscale turns the picture upside down
            let vflip = ((it.vfacing < 0.0) != frame.vflip) != (fx.yscale > 0.0);
            let (w_, h_) = (tw as f32 * sx.abs(), th as f32 * sy.abs());
            let (ax, ay) = (axis[0] * sx.abs(), axis[1] * sy.abs());
            let (x0, x1) = if hflip {
                (pos[0] + ax - w_, pos[0] + ax)
            } else {
                (pos[0] - ax, pos[0] - ax + w_)
            };
            let (y0, y1) = if vflip {
                (pos[1] + ay - h_, pos[1] + ay)
            } else {
                (pos[1] - ay, pos[1] - ay + h_)
            };
            // the end away from the ground leans left by xshear per unit
            let lean = |yy: f32| -fx.xshear * (yy - anchor[1]).abs();
            let c = |x: f32, yy: f32| [x + lean(yy), yy];
            let mut corners = [c(x0, y0), c(x1, y0), c(x1, y1), c(x0, y1)];
            if hflip {
                corners = [corners[1], corners[0], corners[3], corners[2]];
            }
            if vflip {
                corners = [corners[3], corners[2], corners[1], corners[0]];
            }
            let a = (fx.intensity * alpha).clamp(0.0, 255.0) as u8;
            let (tint, blend) = if reflection {
                (it.tint, Blend::Add { src: a, dst: 255 })
            } else if fx.soft {
                let black = Tint {
                    mul: [0.0; 3],
                    ..Default::default()
                };
                (black, Blend::Alpha)
            } else {
                (
                    Tint {
                        mul: [1.0; 3],
                        add: [1.0; 3],
                        ..Default::default()
                    },
                    Blend::Sub { src: a, dst: 255 },
                )
            };
            r.draw_quad(&rugen_render::Quad {
                tex,
                pal,
                corners,
                color: [
                    1.0,
                    1.0,
                    1.0,
                    if blend == Blend::Alpha {
                        f32::from(a) / 255.0
                    } else {
                        1.0
                    },
                ],
                tint,
                blend,
                clip: None,
                strips: 1,
            });
        }
    }

    /// In-world hints over the human fighters of an arena match (world
    /// position of the head, hint): the ledge actions while hanging.
    fn arena_hints(&self, ground: f32, cam_y: f32) -> Vec<([f32; 2], crate::lifebar::Hint)> {
        let w = &self.world;
        let mut out = Vec::new();
        for (i, p) in w.players.iter().enumerate() {
            if p.helper_index != 0 || p.removed || p.ai_level > 0 {
                continue;
            }
            let side = p.input_slot.min(1);
            let s = w.local_scale(i);
            let h = w
                .data_height
                .get(p.data)
                .copied()
                .filter(|h| *h > 0.0)
                .unwrap_or(60.0);
            let anchor = [p.pos[0] * s, ground + p.pos[1] * s - h - cam_y];
            if let Some(l) = p
                .ledge
                .filter(|l| l.action == rugen_sim::ledge::LedgeAction::Hang)
            {
                out.push((
                    anchor,
                    ledge_hint(l.left(), l.side, &self.arena_caps[side][0]),
                ));
            } else if w.items.held_by(i).is_some_and(|it| it.age < 180) {
                out.push((anchor, item_hint(&self.arena_caps[side][1])));
            }
        }
        // platforms about to drop: a countdown over each
        for v in rugen_sim::hazards::platform_views(w) {
            if let rugen_sim::hazards::DropPhase::Warn(left) = v.phase
                && let Some(pl) = w.stage.platforms.get(v.platform)
            {
                let anchor = [(pl.x1 + pl.x2) / 2.0, ground + pl.y - 6.0 - cam_y];
                out.push((anchor, drop_hint(left)));
            }
        }
        out
    }

    /// Hazard marks in the world: red stripes over a platform about to
    /// drop (blinking in its last second), wind streaks during a gust.
    fn draw_hazards(&self, r: &mut Renderer, ground: f32, cam_y: f32, cam_x: f32, view_w: f32) {
        let w = &self.world;
        for v in rugen_sim::hazards::platform_views(w) {
            let rugen_sim::hazards::DropPhase::Warn(left) = v.phase else {
                continue;
            };
            if left < 60 && (w.frame / 4) % 2 == 0 {
                continue;
            }
            let Some(pl) = w.stage.platforms.get(v.platform) else {
                continue;
            };
            let y = ground + pl.y - cam_y;
            let mut x = pl.x1;
            while x < pl.x2 {
                r.rect(
                    [x, y],
                    [(x + 6.0).min(pl.x2), y + 5.0],
                    [0.784, 0.063, 0.102, 0.85],
                );
                x += 12.0;
            }
        }
        let (push, _) = rugen_sim::hazards::wind(w);
        if push != 0.0 {
            // streaks drifting downwind across the view
            let t = w.frame as f32;
            for k in 0..9 {
                let y = ground - 20.0 - (k as f32 * 37.0) % 260.0 - cam_y;
                let span = view_w + 200.0;
                let x = cam_x - span / 2.0
                    + ((k as f32 * 131.0 + t * 9.0 * push.signum()).rem_euclid(span));
                let len = 30.0 + (k % 3) as f32 * 14.0;
                r.rect(
                    [x, y],
                    [x + len, y + 1.5],
                    [0.078, 0.071, 0.063, 0.35 * push.abs().min(1.0)],
                );
            }
        }
    }
}

/// The countdown over a platform about to drop.
pub fn drop_hint(left: i32) -> crate::lifebar::Hint {
    use crate::lifebar::{Hint, HintSeg};
    Hint {
        dark: false,
        title: None,
        rows: vec![vec![HintSeg::Text(tf(
            "fight.drops_in_secs",
            &[("secs", &((left + 59) / 60))],
        ))]],
        below: false,
    }
}

/// The tag under the clock while a gust is coming or blowing.
pub fn wind_hint((push, next): (f32, Option<(i32, f32)>)) -> Option<crate::lifebar::Hint> {
    use crate::lifebar::{Hint, HintSeg};
    let arrow = |d: f32| if d > 0.0 { "→" } else { "←" };
    let row = if push != 0.0 {
        vec![
            HintSeg::Text(t("fight.wind").into()),
            HintSeg::Cap(arrow(push).into()),
        ]
    } else {
        let (left, dir) = next?;
        vec![
            HintSeg::Text(tf("fight.wind_in_secs", &[("secs", &((left + 59) / 60))])),
            HintSeg::Cap(arrow(dir).into()),
        ]
    };
    Some(Hint {
        dark: true,
        title: None,
        rows: vec![row],
        below: false,
    })
}

/// The tag over a fighter that just picked up a throwable: B throws it.
pub fn item_hint(throw: &str) -> crate::lifebar::Hint {
    use crate::lifebar::{Hint, HintSeg};
    Hint {
        dark: false,
        title: None,
        rows: vec![vec![
            HintSeg::Text(t("fight.picked_up").into()),
            HintSeg::Cap(throw.into()),
            HintSeg::Text(t("fight.throw").into()),
        ]],
        below: false,
    }
}

/// Ink colours of the arena items (approved mockup "Arena features").
const ITEM_INK: [f32; 4] = [0.078, 0.071, 0.063, 1.0];
const ITEM_RED: [f32; 4] = [0.784, 0.063, 0.102, 1.0];
const ITEM_BLUE: [f32; 4] = [0.145, 0.388, 0.922, 1.0];
const ITEM_PAPER: [f32; 4] = [0.949, 0.933, 0.894, 1.0];

/// A filled shape of horizontal strips centred on `c`: `half_w(dy)` gives
/// the half width at height `dy` (-rad..rad).
fn strips(r: &mut Renderer, c: [f32; 2], rad: f32, color: [f32; 4], half_w: impl Fn(f32) -> f32) {
    let n = 14;
    let step = 2.0 * rad / n as f32;
    for k in 0..n {
        let y0 = -rad + k as f32 * step;
        let w = half_w(y0 + step / 2.0);
        if w > 0.0 {
            r.rect([c[0] - w, c[1] + y0], [c[0] + w, c[1] + y0 + step], color);
        }
    }
}

/// One arena item at `c` (world space), `h` = half its size: a black
/// block (throwable), a red disc (heal) or a blue diamond (power), each
/// with an ink rim.
pub fn draw_item(r: &mut Renderer, kind: rugen_sim::items::ItemKind, c: [f32; 2], h: f32) {
    use rugen_sim::items::ItemKind;
    let rim = (h * 0.2).max(1.0);
    // a paper halo keeps the ink rim readable on dark backgrounds
    let halo = rim * 0.8;
    let o = h + halo;
    match kind {
        ItemKind::Throwable => r.rect([c[0] - o, c[1] - o], [c[0] + o, c[1] + o], ITEM_PAPER),
        ItemKind::Heal => strips(r, c, o, ITEM_PAPER, |y| {
            libm::sqrtf((o * o - y * y).max(0.0))
        }),
        ItemKind::Power => {
            let o = h * 1.25 + halo * 1.4;
            strips(r, c, o, ITEM_PAPER, |y| o - y.abs());
        }
    }
    match kind {
        ItemKind::Throwable => {
            r.rect([c[0] - h, c[1] - h], [c[0] + h, c[1] + h], ITEM_INK);
            r.rect_outline(
                [c[0] - h + rim, c[1] - h + rim],
                [c[0] + h - rim, c[1] + h - rim],
                rim * 0.5,
                [0.3, 0.29, 0.27, 1.0],
            );
        }
        ItemKind::Heal => {
            strips(r, c, h, ITEM_INK, |y| libm::sqrtf((h * h - y * y).max(0.0)));
            let i = h - rim;
            strips(r, c, i, ITEM_RED, |y| libm::sqrtf((i * i - y * y).max(0.0)));
        }
        ItemKind::Power => {
            let o = h * 1.25;
            strips(r, c, o, ITEM_INK, |y| o - y.abs());
            let i = o - rim * 1.4;
            strips(r, c, i, ITEM_BLUE, |y| i - y.abs());
        }
    }
}

impl Match {
    /// The arena items, in front of the fighters (a lying item about to go
    /// blinks).
    fn draw_arena_items(&self, r: &mut Renderer, ground: f32, cam_y: f32) {
        let w = &self.world;
        for it in &w.items.list {
            if it.expiring() && (w.frame / 6) % 2 == 0 {
                continue;
            }
            let c = [it.pos[0], ground + it.pos[1] - cam_y];
            draw_item(r, it.kind, c, rugen_sim::items::HALF);
        }
    }
}

/// The ledge panel: time left, then climb (up), roll in (toward the deck)
/// and jump (the X key).
pub fn ledge_hint(left: i32, side: f32, jump: &str) -> crate::lifebar::Hint {
    use crate::lifebar::{Hint, HintSeg};
    let tenths = (left.max(0) * 10 + 59) / 60;
    let row = |cap: &str, label: &str| vec![HintSeg::Cap(cap.into()), HintSeg::Text(label.into())];
    Hint {
        dark: true,
        title: Some(tf(
            "fight.ledge_secs",
            &[("s", &(tenths / 10)), ("tenths", &(tenths % 10))],
        )),
        rows: vec![
            row("↑", t("fight.climb")),
            row(if side > 0.0 { "←" } else { "→" }, t("fight.roll_in")),
            row(jump, t("common.jump")),
        ],
        below: false,
    }
}

/// 3x5 pixel font, enough for the HUD.
fn glyph(c: char) -> [u8; 5] {
    match c.to_ascii_uppercase() {
        '0' => [0b111, 0b101, 0b101, 0b101, 0b111],
        '1' => [0b010, 0b110, 0b010, 0b010, 0b111],
        '2' => [0b111, 0b001, 0b111, 0b100, 0b111],
        '3' => [0b111, 0b001, 0b111, 0b001, 0b111],
        '4' => [0b101, 0b101, 0b111, 0b001, 0b001],
        '5' => [0b111, 0b100, 0b111, 0b001, 0b111],
        '6' => [0b111, 0b100, 0b111, 0b101, 0b111],
        '7' => [0b111, 0b001, 0b010, 0b010, 0b010],
        '8' => [0b111, 0b101, 0b111, 0b101, 0b111],
        '9' => [0b111, 0b101, 0b111, 0b001, 0b111],
        'A' => [0b010, 0b101, 0b111, 0b101, 0b101],
        'B' => [0b110, 0b101, 0b110, 0b101, 0b110],
        'C' => [0b011, 0b100, 0b100, 0b100, 0b011],
        'D' => [0b110, 0b101, 0b101, 0b101, 0b110],
        'E' => [0b111, 0b100, 0b110, 0b100, 0b111],
        'F' => [0b111, 0b100, 0b110, 0b100, 0b100],
        'G' => [0b011, 0b100, 0b101, 0b101, 0b011],
        'H' => [0b101, 0b101, 0b111, 0b101, 0b101],
        'I' => [0b111, 0b010, 0b010, 0b010, 0b111],
        'J' => [0b001, 0b001, 0b001, 0b101, 0b010],
        'K' => [0b101, 0b101, 0b110, 0b101, 0b101],
        'L' => [0b100, 0b100, 0b100, 0b100, 0b111],
        'M' => [0b101, 0b111, 0b111, 0b101, 0b101],
        'N' => [0b110, 0b101, 0b101, 0b101, 0b101],
        'O' => [0b010, 0b101, 0b101, 0b101, 0b010],
        'P' => [0b110, 0b101, 0b110, 0b100, 0b100],
        'Q' => [0b010, 0b101, 0b101, 0b111, 0b011],
        'R' => [0b110, 0b101, 0b110, 0b101, 0b101],
        'S' => [0b011, 0b100, 0b010, 0b001, 0b110],
        'T' => [0b111, 0b010, 0b010, 0b010, 0b010],
        'U' => [0b101, 0b101, 0b101, 0b101, 0b111],
        'V' => [0b101, 0b101, 0b101, 0b101, 0b010],
        'W' => [0b101, 0b101, 0b111, 0b111, 0b101],
        'X' => [0b101, 0b101, 0b010, 0b101, 0b101],
        'Y' => [0b101, 0b101, 0b010, 0b010, 0b010],
        'Z' => [0b111, 0b001, 0b010, 0b100, 0b111],
        '.' => [0b000, 0b000, 0b000, 0b000, 0b010],
        '-' => [0b000, 0b000, 0b111, 0b000, 0b000],
        '+' => [0b000, 0b010, 0b111, 0b010, 0b000],
        '/' => [0b001, 0b001, 0b010, 0b100, 0b100],
        ':' => [0b000, 0b010, 0b000, 0b010, 0b000],
        _ => [0; 5],
    }
}

/// The mark of an accented letter of [`glyph`]: rows from the letter's top
/// (one blank row between them) and their bits.
fn hud_mark(mark: char) -> [(f32, u8); 2] {
    match mark {
        '´' => [(-3.0, 0b001), (-2.0, 0b010)],
        '`' => [(-3.0, 0b100), (-2.0, 0b010)],
        '^' => [(-3.0, 0b010), (-2.0, 0b101)],
        // (three columns are too few for a wave)
        '~' => [(-2.0, 0b111), (-2.0, 0)],
        'ˇ' | '˘' => [(-3.0, 0b101), (-2.0, 0b010)],
        '¨' => [(-2.0, 0b101), (-2.0, 0)],
        '˝' => [(-3.0, 0b011), (-2.0, 0b101)],
        '˙' => [(-2.0, 0b010), (-2.0, 0)],
        '¸' => [(5.0, 0b010), (6.0, 0b100)],
        '˛' => [(5.0, 0b010), (6.0, 0b001)],
        _ => [(0.0, 0); 2],
    }
}

/// Harness: `RUGEN_HARNESS_PERKS=rpg` is a Survival fight with a grown
/// sheet, `=1`..`4` a match in that season; both sides have full power.
fn harness_perks(world: &mut World) {
    let Ok(v) = std::env::var("RUGEN_HARNESS_PERKS") else {
        return;
    };
    if v == "rpg" {
        world.rpg_begin(rugen_sim::perks::Rpg {
            class: 1,
            level: 9,
            wins: 9,
            items: true,
            meta: true,
            ..Default::default()
        });
    }
    if let Ok(kind) = v.parse() {
        world.perks.season = rugen_sim::perks::Season::of(kind);
    }
    for p in &mut world.players {
        p.power = p.power_max;
    }
}

/// Harness: `RUGEN_HARNESS_ROUND=n` seconds per round (both sides of a net
/// match need the same).
fn harness_round() -> Option<i32> {
    std::env::var("RUGEN_HARNESS_ROUND").ok()?.parse().ok()
}

/// Harness: `RUGEN_HARNESS_LOWLIFE=1` makes P2 drop in one hit so matches end fast.
fn harness_lowlife() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var_os("RUGEN_HARNESS_LOWLIFE").is_some())
}

/// Harness: `RUGEN_HARNESS_DRAWLOG=120` dumps what frame 120 draws
/// (`120-180`: every frame of the range).
fn harness_drawlog() -> Option<(u32, u32)> {
    static V: std::sync::OnceLock<Option<(u32, u32)>> = std::sync::OnceLock::new();
    *V.get_or_init(|| {
        let v = std::env::var("RUGEN_HARNESS_DRAWLOG").ok()?;
        let (a, b) = v.split_once('-').unwrap_or((&v, &v));
        Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?))
    })
}

/// Harness: `RUGEN_HARNESS_STATE=1:1300@120,2:200@150` puts player 1 into
/// state 1300 at the first fight frame from world frame 120 on (and P2 into
/// 200 from 150) with full power,
/// so a super can be shot without its command; `RUGEN_HARNESS_POWER=1`
/// keeps both root players' power full.
fn harness_states(w: &mut World) {
    static POWER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    static STATE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    if *POWER.get_or_init(|| std::env::var_os("RUGEN_HARNESS_POWER").is_some()) {
        for p in w.players.iter_mut().filter(|p| p.helper_index == 0) {
            p.power = p.power_max;
        }
    }
    let Some(spec) = STATE.get_or_init(|| std::env::var("RUGEN_HARNESS_STATE").ok()) else {
        return;
    };
    for tok in spec.split(',') {
        let parse = || -> Option<(usize, i32, u32)> {
            let (who, rest) = tok.trim().split_once(':')?;
            let (state, at) = rest.split_once('@')?;
            Some((who.parse().ok()?, state.parse().ok()?, at.parse().ok()?))
        };
        // the first fight frame (round state 2) at or after `at`, once
        thread_local!(static FIRED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) });
        if let Some((who, state, at)) = parse()
            && w.frame >= at
            && w.round.round_state() == 2
            && !FIRED.with_borrow(|f| f.iter().any(|t| t == tok))
            && let Some(i) = w.side_leader(who.saturating_sub(1).min(1))
        {
            FIRED.with_borrow_mut(|f| f.push(tok.to_string()));
            w.players[i].power = w.players[i].power_max;
            w.change_state(i, state, None, Some(false));
        }
    }
}

/// Draw centered text with the pixel font; `px` = pixel size in logical units.
/// `--script`: comma-separated tokens of key letters held for one tick
/// (`U D L R a b c x y z s t`, `.` = nothing) with an optional `*n` repeat,
/// e.g. `R*40,.*20,D,DR,R,xy,.*10`.
pub fn parse_script(s: &str) -> Vec<Buttons> {
    let mut out = Vec::new();
    for tok in s.split(',') {
        let tok = tok.trim();
        if tok.is_empty() {
            continue;
        }
        let (keys, n) = match tok.split_once('*') {
            Some((k, n)) => (k, n.trim().parse().unwrap_or(1)),
            None => (tok, 1),
        };
        let mut b = Buttons::default();
        for ch in keys.chars() {
            match ch {
                'U' => b.u = true,
                'D' => b.d = true,
                'L' => b.l = true,
                'R' => b.r = true,
                'a' => b.a = true,
                'b' => b.b = true,
                'c' => b.c = true,
                'x' => b.x = true,
                'y' => b.y = true,
                'z' => b.z = true,
                's' => b.s = true,
                't' => b.t = true,
                _ => {}
            }
        }
        for _ in 0..n {
            out.push(b);
        }
    }
    out
}

/// Ticks "LESSONS COMPLETE" stays before free training comes back.
const LESSONS_LINGER: u32 = 150;

/// Where the tutorial panel goes (HUD units): its box and each line's
/// baseline, from the lines' `[width, ink top, ink bottom]` (the ink band
/// relative to the baseline).
struct TutorialLayout {
    top: f32,
    bottom: f32,
    width: f32,
    baselines: [f32; 3],
}

fn tutorial_layout(inks: &[[f32; 3]; 3]) -> TutorialLayout {
    const TOP: f32 = 44.0;
    const PAD: f32 = 5.0;
    const GAP: f32 = 2.0;
    let mut y = TOP + PAD;
    let mut baselines = [0.0; 3];
    for (k, m) in inks.iter().enumerate() {
        baselines[k] = y - m[1];
        y = baselines[k] + m[2] + GAP;
    }
    let widest = inks.iter().map(|m| m[0]).fold(0.0, f32::max);
    TutorialLayout {
        top: TOP,
        bottom: y - GAP + PAD,
        width: (widest + 4.0 * PAD).max(300.0),
        baselines,
    }
}

/// Ticks a call-out (DIZZY!, FIRST ATTACK ...) stays up.
const ANNOUNCE_TICKS: i32 = 90;
/// Call-outs a side shows at once.
const CALL_OUTS: usize = 3;

/// Where the arrow to somebody drawn `at` stands on a screen of `size`, and
/// the way it points; `None` when it shows. `to`: how far right of and how
/// much nearer than what the camera looks at it is.
fn whereabouts(at: [f32; 2], to: [f32; 2], [w, h]: [f32; 2]) -> Option<([f32; 2], [f32; 2])> {
    if (0.0..=w).contains(&at[0]) && (0.0..=h).contains(&at[1]) {
        return None;
    }
    // (the floor is seen from low: near and far count for less)
    let way = [to[0], to[1] * 0.5];
    let long = way[0].hypot(way[1]).max(0.001);
    let way = way.map(|v| v / long);
    // from the middle as far as the bars and the pad's buttons leave free
    let free = |[x, y]: [f32; 2]| {
        let (x, y) = (x / w, y / h);
        let sides = if y > 0.4 { 0.24..=0.66 } else { 0.07..=0.93 };
        (0.27..=0.82).contains(&y) && sides.contains(&x)
    };
    let mid = [w * 0.5, h * 0.38];
    let spot = |t: f32| [mid[0] + way[0] * t, mid[1] + way[1] * t];
    let step = h * 0.01;
    let n = (1..200).take_while(|n| free(spot(*n as f32 * step))).last();
    Some((spot(n.unwrap_or(0) as f32 * step), way))
}

#[cfg(test)]
#[test]
fn an_arrow_points_to_who_is_out_of_the_picture() {
    let size = [320.0, 144.0];
    let at = |at, to| whereabouts(at, to, size);
    assert_eq!(at([10.0, 100.0], [-150.0, 0.0]), None);
    let (l, way) = at([-90.0, 100.0], [-250.0, 0.0]).expect("left");
    assert!(l[0] < 40.0 && way == [-1.0, 0.0], "{l:?}");
    let (r, _) = at([400.0, 100.0], [250.0, 0.0]).expect("right");
    assert!(r[0] > 280.0, "{r:?}");
    let (up, _) = at([160.0, -40.0], [0.0, -900.0]).expect("far");
    let (down, way) = at([160.0, 900.0], [0.0, 900.0]).expect("near");
    assert!(up[1] < 45.0 && down[1] > 105.0 && way == [0.0, 1.0]);
}

pub(crate) fn draw_text(r: &mut Renderer, text: &str, center: [f32; 2], px: f32, color: [f32; 4]) {
    let w = text.chars().count() as f32 * 4.0 * px;
    let mut x = center[0] - w / 2.0;
    for c in text.chars() {
        // accents: the plain letter and its mark over or under it
        let up = c.to_uppercase().next().unwrap_or(c);
        let (base, mark) = crate::accents::split(up).unwrap_or((up, ' '));
        for (row, bits) in hud_mark(mark) {
            for col in (0..3).filter(|col| bits & (0b100 >> col) != 0) {
                let (x0, y0) = (x + col as f32 * px, center[1] + row * px);
                r.rect([x0, y0], [x0 + px, y0 + px], color);
            }
        }
        let g = glyph(base);
        for (row, bits) in g.iter().enumerate() {
            for col in 0..3 {
                if bits & (0b100 >> col) != 0 {
                    let x0 = x + col as f32 * px;
                    let y0 = center[1] + row as f32 * px;
                    r.rect([x0, y0], [x0 + px, y0 + px], color);
                }
            }
        }
        x += 4.0 * px;
    }
}

fn draw_number(r: &mut Renderer, n: i32, center: [f32; 2], px: f32, color: [f32; 4]) {
    draw_text(r, &format!("{n:02}"), center, px, color);
}

/// What hot reload watches for a fighter.
#[derive(Clone, Debug)]
enum Watch {
    /// The def lives in the `cache/` conversion of a folder in `chars/`.
    WorkingCopy,
    /// A def loaded straight from a folder: its newest source mtime.
    Folder(PathBuf, u64),
}

impl Watch {
    /// `None` for content that cannot change (an `.rgc` / `.rgs` file).
    fn of(def: &Path) -> Option<Self> {
        match rugen_formats::vfs::split(def) {
            Some((content, _)) => {
                let mut side = content.into_os_string();
                side.push(".source.json");
                PathBuf::from(side).is_file().then_some(Watch::WorkingCopy)
            }
            None => {
                let dir = def.parent().unwrap_or(Path::new(".")).to_path_buf();
                let m = newest_mtime(&dir);
                Some(Watch::Folder(dir, m))
            }
        }
    }
}

/// A hot-reload watcher thread: where its reloaded fighters arrive (data
/// slot, the data or the error) and the flag that stops it.
type ReloadWatcher = (
    std::sync::mpsc::Receiver<(usize, Result<std::sync::Arc<CharData>, String>)>,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
);

/// Hot reload off the main thread: once a second, see whether a watched
/// fighter's source files changed (a working copy is converted again; a
/// folder's newest mtime is compared), load the changed one and send it;
/// `stop` ends the thread when the match is gone.
fn spawn_reload_watcher(
    mut watch: Vec<(usize, Watch)>,
    defs: [PathBuf; 2],
    data_dir: PathBuf,
) -> ReloadWatcher {
    use std::sync::atomic::{AtomicBool, Ordering};
    let (tx, rx) = std::sync::mpsc::channel();
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let spawned = std::thread::Builder::new()
        .name("hot-reload".into())
        .spawn(move || {
            loop {
                // ten short naps: the thread leaves within 100 ms of the match
                for _ in 0..10 {
                    if flag.load(Ordering::Relaxed) {
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                for (slot, w) in watch.iter_mut() {
                    let def = &defs[(*slot).min(1)];
                    let changed = match w {
                        // a folder in chars/: its working copy is converted again first
                        Watch::WorkingCopy => {
                            match rugen_content::refresh_working_copy(def, &data_dir) {
                                Some(Ok(changed)) => changed,
                                Some(Err(e)) => {
                                    log::error!("reload failed: {e}");
                                    false
                                }
                                None => false,
                            }
                        }
                        Watch::Folder(dir, seen) => {
                            let now = newest_mtime(dir);
                            let changed = now > *seen;
                            *seen = now;
                            changed
                        }
                    };
                    if !changed {
                        continue;
                    }
                    let loaded =
                        CharData::load_with_data(def, &data_dir).map_err(|e| format!("{e:#}"));
                    if tx.send((*slot, loaded)).is_err() {
                        return;
                    }
                }
            }
        });
    if let Err(e) = spawned {
        log::warn!("hot reload is off: could not start its thread ({e})");
    }
    (rx, stop)
}

/// Newest modification time (seconds) of any state/anim/command file under `dir`.
fn newest_mtime(dir: &Path) -> u64 {
    let mut newest = 0u64;
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    for e in rd.flatten() {
        let p = e.path();
        let ext = p
            .extension()
            .map(|x| x.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(
            ext.as_str(),
            "cns" | "cmd" | "air" | "def" | "st" | "sff" | "snd"
        ) {
            continue;
        }
        if let Ok(m) = e.metadata()
            && let Ok(t) = m.modified()
            && let Ok(d) = t.duration_since(std::time::UNIX_EPOCH)
        {
            newest = newest.max(d.as_secs());
        }
    }
    newest
}

pub fn write_png(path: &Path, w: u32, h: u32, rgba: &[u8]) -> anyhow::Result<()> {
    let mut enc = png::Encoder::new(std::fs::File::create(path)?, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(rgba)?;
    Ok(())
}

/// Ticks of the fade out of a round, and of the fade into the next.
const ROUND_FADE: i32 = 18;

/// How black the stage is between two rounds (0..=1): the fighters go back
/// to their places behind it. Not after the match's last round, which stays
/// for the winner's screen.
fn round_fade(w: &World) -> f32 {
    let r = &w.round;
    let left = if r.intro > 0 {
        let since = w.round_opened() - r.intro;
        if r.round_no <= 1 { ROUND_FADE } else { since }
    } else {
        let last = (0..2).any(|s| r.wins[s] >= w.wins_needed(s))
            || (r.config.max_drawgames >= 0 && r.draws > r.config.max_drawgames);
        if r.finish == rugen_sim::round::Finish::NotYet || last {
            ROUND_FADE
        } else {
            r.intro + r.config.over_waittime + r.config.over_time
        }
    };
    1.0 - (left as f32 / ROUND_FADE as f32).clamp(0.0, 1.0)
}

/// The camera as drawn: no closer than `most`. A server match's camera is
/// part of its rules and comes a good deal closer than a phone wants. The
/// centre stays (it is inside the stage's bounds at any zoom), and where the
/// fighters stand far apart the camera is that wide already, so the screen
/// edges that hold them are never seen inside the picture.
fn pulled_back(cam: rugen_sim::view::View, most: f32) -> rugen_sim::view::View {
    rugen_sim::view::View {
        zoom: cam.zoom.min(most),
        ..cam
    }
}

/// `view` at most `limit` times as close as the camera itself, on the way
/// between the two (so it never leaves the stage where neither does).
fn no_closer(
    view: rugen_sim::view::View,
    cam: rugen_sim::view::View,
    limit: f32,
) -> rugen_sim::view::View {
    let zoom = cam.zoom * limit;
    if view.zoom <= zoom {
        return view;
    }
    // the edges move with the visible width: 1 / zoom
    let t = (1.0 / cam.zoom - 1.0 / zoom) / (1.0 / cam.zoom - 1.0 / view.zoom);
    let (from, to) = (cam.y * cam.zoom, view.y * view.zoom);
    rugen_sim::view::View {
        x: cam.x + (view.x - cam.x) * t,
        y: (from + (to - from) * t) / zoom,
        zoom,
    }
}

/// Join a relay session (UDP fast path, WebSocket fallback), wait for the
/// other slots, bring up the fastest player ↔ player path (direct peer to
/// peer unless either player opted out, else TURN, else the relay itself),
/// measure the round trip on that path and start the rollback session (or
/// a spectator session for slots 2+).
/// Where an arena stage's ground line sits on screen (0 = top, 1 =
/// bottom) at `zoom`: the stage's own `zoffset` fraction at zoom 1 and
/// above, easing to 0.66 as the camera pulls back to 0.3.
fn arena_ground_frac(at_rest: f32, zoom: f32) -> f32 {
    let target = 0.66f32.min(at_rest);
    let t = ((1.0 - zoom) / 0.7).clamp(0.0, 1.0);
    at_rest + (target - at_rest) * t
}

/// Both players are on the relay and the path between them is measured: all
/// that is left is the session itself (which stays on the game's thread).
struct RelayLink {
    socket: rugen_net::RelaySocket,
    seats: rugen_net::Seats,
    options: NetOptions,
}

impl RelayLink {
    fn session(self, ticket: &rugen_net::online::SessionTicket) -> anyhow::Result<Netplay> {
        Ok(if usize::from(ticket.slot) >= self.seats.players {
            Netplay::spectate(self.socket, &self.options)?
        } else {
            Netplay::relay(
                self.socket,
                ticket.slot as usize,
                ticket.spectators,
                self.seats,
                &self.options,
            )?
        })
    }
}

type Linking = std::thread::JoinHandle<anyhow::Result<RelayLink>>;

/// The link being made while the versus screen shows, by session.
static LINK: std::sync::Mutex<Option<(u32, Linking)>> = std::sync::Mutex::new(None);

/// Reach the other player in the background (the versus screen of an online
/// fight): [`Match::load`] takes the link instead of making one.
pub fn link_ahead(setup: &FightSetup, cfg: &Config) {
    let Some(NetMode::Relay {
        server,
        ticket,
        websocket_only,
    }) = setup.net.clone()
    else {
        return;
    };
    let (session, cfg, seats) = (ticket.session, cfg.clone(), seats_of(setup));
    let made = std::thread::Builder::new()
        .name("relay-link".into())
        .spawn(move || {
            let t = std::time::Instant::now();
            let r = relay_link(&server, &ticket, websocket_only, seats, &cfg);
            crate::timing::took("reaching the other player", t.elapsed());
            r
        });
    if let (Ok(h), Ok(mut l)) = (made, LINK.lock()) {
        *l = Some((session, h));
    }
}

/// Is `setup`'s link still being made? (No: made, failed, or never asked for.)
pub fn linking(setup: &FightSetup) -> bool {
    let Some(NetMode::Relay { ticket, .. }) = &setup.net else {
        return false;
    };
    LINK.lock().is_ok_and(|l| {
        l.as_ref()
            .is_some_and(|(s, h)| *s == ticket.session && !h.is_finished())
    })
}

fn take_link(session: u32) -> Option<anyhow::Result<RelayLink>> {
    let (_, h) = LINK.lock().ok()?.take_if(|(s, _)| *s == session)?;
    Some(
        h.join()
            .unwrap_or_else(|_| Err(anyhow::anyhow!("joining the relay session"))),
    )
}

/// Who sits down for the match of `setup`.
fn seats_of(setup: &FightSetup) -> rugen_net::Seats {
    rugen_net::Seats {
        players: if setup.sim.seats == 4 { 4 } else { 2 },
        goes_on: setup.sim.seats > 1,
    }
}

fn relay_link(
    server: &str,
    ticket: &rugen_net::online::SessionTicket,
    websocket_only: bool,
    seats: rugen_net::Seats,
    cfg: &Config,
) -> anyhow::Result<RelayLink> {
    use std::time::Duration;
    let base = rugen_net::online::base_url(server);
    let probe = if websocket_only {
        Duration::ZERO
    } else {
        Duration::from_millis(1500)
    };
    let mut socket =
        rugen_net::RelaySocket::connect(ticket, &base, probe, &mut |s| log::info!("netplay: {s}"))
            .context("joining the relay session")?;
    let transport = socket.transport_name();
    let count = seats.players as u8;
    socket.set_players(count);
    if ticket.slot >= count {
        socket.wait_for(0b001, Duration::from_secs(60), &mut |s| {
            log::info!("netplay: {s}")
        })?;
        log::info!(
            "netplay: spectating session {:08x} over {transport}",
            ticket.session
        );
        return Ok(RelayLink {
            socket,
            seats,
            options: NetOptions::default(),
        });
    }
    // players: gather direct candidates while the other player connects
    // (exchanged only when both allow direct connections)
    socket.enable_direct(&rugen_net::DirectConfig {
        allowed: cfg.net.direct,
        stun: stun_servers(ticket),
        ..Default::default()
    });
    socket.wait_for((1 << count) - 1, Duration::from_secs(90), &mut |s| {
        log::info!("netplay: {s}")
    })?;
    // each side's replay can say what the other ran
    socket.set_machine(&crate::machine::summary().encode());
    // direct, TURN or the relay: the fastest working path within 1.5 s
    // (the others keep trying and take over mid-match when better)
    let path = socket.settle_paths(Duration::from_millis(1500));
    if let Some(off) = socket.direct_off() {
        log::info!("netplay: direct path not used: {}", off.reason());
    }
    let transport = socket.transport_name();
    // (of three others the slowest counts)
    let time = Duration::from_millis(1500 / (u64::from(count) - 1));
    let rtt = (0..count)
        .filter(|p| *p != ticket.slot)
        .filter_map(|p| rugen_net::RttStats::from_us(&socket.peer_rtt_samples(p, 24, time)))
        .max_by_key(|r| r.p95);
    let policy = cfg.net.delay_policy();
    let o = NetOptions {
        input_delay: cfg.net.input_delay.frames(rtt.map(|r| r.p95), &policy),
        max_prediction: policy.prediction_window,
        ..Default::default()
    };
    log::info!(
        "netplay: relay session {:08x}, path {} over {transport}, playing P{}, rtt {} ms (p95 {} ms, jitter {} ms), input delay {}",
        ticket.session,
        path.label(),
        ticket.slot + 1,
        rtt.map_or(0, |r| r.median),
        rtt.map_or(0, |r| r.p95),
        rtt.map_or(0, |r| r.jitter),
        o.input_delay
    );
    Ok(RelayLink {
        socket,
        seats,
        options: o,
    })
}

/// STUN servers for the direct path: the ticket's (`stun:` URLs next to
/// its TURN service), else Cloudflare's.
fn stun_servers(ticket: &rugen_net::online::SessionTicket) -> Vec<String> {
    let mut v: Vec<String> = ticket
        .transports
        .iter()
        .flat_map(|t| t.urls.iter())
        .filter_map(|u| u.strip_prefix("stun:"))
        .map(|h| {
            let h = h.split('?').next().unwrap_or(h);
            if h.rsplit_once(':')
                .is_some_and(|(_, p)| p.parse::<u16>().is_ok())
            {
                h.to_string()
            } else {
                format!("{h}:3478")
            }
        })
        .collect();
    if v.is_empty() {
        v.push(rugen_net::direct::DEFAULT_STUN.to_string());
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Owner report 4 (Goku's ki blasts dark): the blast is an additive
    /// helper and a subtractive one on the same sprite and sprpriority,
    /// created in that order. Ikemen draws the later one behind, so the
    /// glow lands on top of the shade, and the shade's PalFX multiply is the
    /// mean of the other two channels.
    #[test]
    fn equal_priority_draws_stack_like_ikemen() {
        // helpers P7 (add, pushed first) and P8 (sub): P8 sorts first = behind
        assert!(queue_order('P', 7) > queue_order('P', 8));
        // players over explods, projectiles over players
        assert!(queue_order('E', 0) < queue_order('P', 9));
        assert!(queue_order('P', 9) < queue_order('J', 20));
        // Goku's FXSUB helper: mul = 0,256,512 subtracts mostly red
        assert_eq!(sub_mul([0.0, 1.0, 2.0]), [1.5, 1.0, 0.5]);
        assert_eq!(sub_mul([1.0; 3]), [1.0; 3]);
    }

    /// The Tag fighter leaving fades through 100, 80, 60, 40, 20, 0 %.
    #[test]
    fn tag_fade_blends() {
        assert_eq!(fade(Blend::Alpha, 1.0), Blend::Alpha);
        assert_eq!(fade(Blend::Alpha, 0.6), Blend::Add { src: 153, dst: 102 });
        assert_eq!(fade(Blend::Alpha, 0.0), Blend::Add { src: 0, dst: 255 });
        assert_eq!(
            fade(Blend::Add { src: 255, dst: 255 }, 0.2),
            Blend::Add { src: 51, dst: 255 }
        );
    }

    #[test]
    fn the_picture_is_no_closer_than_the_player_wants() {
        let cam = |zoom| rugen_sim::view::View {
            x: 30.0,
            y: -5.0,
            zoom,
        };
        assert_eq!(pulled_back(cam(1.25), 0.7), cam(0.7));
        assert_eq!(pulled_back(cam(0.6), 0.7), cam(0.6), "wide already");
    }

    #[test]
    fn a_fighters_zoom_stops_at_the_limit() {
        use rugen_sim::view::View;
        let at = |x, y, zoom| View { x, y, zoom };
        let (cam, near) = (at(0.0, 0.0, 0.8), at(90.0, -20.0, 1.6));
        let v = no_closer(near, cam, 1.12);
        assert!((v.zoom - 0.896).abs() < 1e-5);
        // the right edge stays between both views' own
        let edge = |v: View| v.x + 160.0 / v.zoom;
        assert!(v.x > 0.0 && v.x < 90.0);
        assert!(edge(v) <= edge(cam).max(edge(near)) + 1e-3);
        assert_eq!(no_closer(near, cam, f32::INFINITY), near);
        let far = at(5.0, 0.0, 0.7);
        assert_eq!(no_closer(far, cam, 1.12), far);
    }

    /// Online camera determinism: the camera is part of the simulation, so
    /// two players with different zoom settings (and the server's
    /// re-simulation, which uses `ONLINE_ZOOM`) must simulate the same
    /// match. Offline and in a local sync test the player's own settings stay.
    #[test]
    fn online_sessions_ignore_the_players_camera_settings() {
        use crate::config::CameraCfg;
        let wide = CameraCfg {
            zoom_out: 0.3,
            zoom_in: 0.7,
            ..Default::default()
        };
        let close = CameraCfg {
            zoom_out: 0.95,
            zoom_in: 1.6,
            ..Default::default()
        };
        let p2p = NetMode::P2P {
            port: 7000,
            remote: "127.0.0.1:7001".parse().unwrap(),
            side: 1,
        };
        let relay = NetMode::Relay {
            server: "http://127.0.0.1:8090".into(),
            ticket: Default::default(),
            websocket_only: false,
        };
        let spectator = NetMode::Relay {
            server: "http://127.0.0.1:8090".into(),
            ticket: rugen_net::online::SessionTicket {
                slot: 2,
                spectators: 1,
                ..Default::default()
            },
            websocket_only: true,
        };
        for net in [&p2p, &relay, &spectator] {
            assert_eq!(
                match_zoom(Some(net), &wide),
                rugen_sim::headless::ONLINE_ZOOM
            );
            assert_eq!(
                match_zoom(Some(net), &close),
                rugen_sim::headless::ONLINE_ZOOM
            );
        }
        assert_eq!(match_zoom(None, &wide), (0.3, 0.7));
        assert_eq!(match_zoom(Some(&NetMode::SyncTest), &close), (0.95, 1.6));
        // the server's re-simulation (rugen-server src/resim.rs) uses these
        assert_eq!(rugen_sim::headless::ONLINE_ZOOM, (0.6, 1.25));

        // and the worlds really agree (bundled KFM, skipped when absent)
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/mugen-1.1b1");
        let kfm = root.join("chars/kfm/kfm.def");
        let stage = root.join("stages/kfm.def");
        if !kfm.exists() || !stage.exists() {
            return;
        }
        let run = |zoom: (f32, f32)| {
            let spec = rugen_sim::headless::MatchSpec {
                life: None,
                p1: &kfm,
                p2: &kfm,
                stage: Some(&stage),
                data_dir: &root.join("data"),
                motif: &root.join("data/system.def"),
                zoom,
                movement: rugen_sim::world::Movement::default(),
                round_time: None,
                ai: [0, 0],
                fighter_size: Default::default(),
                seed: rugen_sim::headless::LEGACY_SEED,
            };
            let mut w = rugen_sim::headless::build_world(&spec).expect("KFM world");
            // walk apart, then together: the camera zooms with the distance
            let mut inputs = Vec::new();
            for f in 0..600u32 {
                let (l, r) = (1u16 << 2, 1u16 << 3);
                let (a, b) = if f < 300 { (l, r) } else { (r, l) };
                inputs.extend_from_slice(&a.to_le_bytes());
                inputs.extend_from_slice(&b.to_le_bytes());
            }
            rugen_sim::headless::replay(&mut w, &inputs, None).checksum
        };
        assert_eq!(
            run(match_zoom(Some(&relay), &wide)),
            run(match_zoom(Some(&relay), &close)),
            "online worlds of two differently set players agree"
        );
        assert_ne!(
            run(match_zoom(None, &wide)),
            run(match_zoom(None, &close)),
            "the settings do shape the camera (the test means something)"
        );
    }

    /// A Survival fight: one round with P1's carried life; P1 standing
    /// still loses it and the match is over (no second round, life full
    /// never comes back). Replaying the inputs gives the same world.
    #[test]
    fn run_rules_play_one_round_with_carried_life() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/mugen-1.1b1");
        let kfm = root.join("chars/kfm/kfm.def");
        let stage = root.join("stages/kfm.def");
        if !kfm.exists() || !stage.exists() {
            return;
        }
        let spec = rugen_sim::headless::MatchSpec {
            life: None,
            p1: &kfm,
            p2: &kfm,
            stage: Some(&stage),
            data_dir: &root.join("data"),
            motif: &root.join("data/system.def"),
            zoom: (1.0, 1.0),
            movement: rugen_sim::world::Movement::default(),
            round_time: Some(10),
            ai: [0, 4],
            fighter_size: Default::default(),
            seed: rugen_sim::headless::LEGACY_SEED,
        };
        let rules = RunRules {
            match_wins: 1,
            p1_life: Some(150),
            rpg: None,
        };
        let build = || {
            let mut w = rugen_sim::headless::build_world(&spec).expect("KFM world");
            rules.apply(&mut w);
            w
        };
        let mut w = build();
        assert_eq!(w.players[0].life, 150);
        assert_eq!(w.players[1].life, w.players[1].life_max);
        assert_eq!(w.round.config.match_wins, 1);
        let mut frames = 0;
        while !w.round.match_over && frames < 60 * 30 {
            w.step(&[Buttons::default(), Buttons::default()]);
            assert!(w.players[0].life <= 150, "no refill mid-run");
            frames += 1;
        }
        assert!(w.round.match_over, "one round decides the fight");
        assert_eq!(w.round.round_no, 1);
        let a = rugen_sim::headless::replay(&mut build(), &vec![0u8; frames * 4], None);
        let b = rugen_sim::headless::replay(&mut build(), &vec![0u8; frames * 4], None);
        assert_eq!(a.checksum, b.checksum);
        // a carried life never starts below 1
        let mut w = rugen_sim::headless::build_world(&spec).expect("KFM world");
        RunRules {
            match_wins: 1,
            p1_life: Some(0),
            rpg: None,
        }
        .apply(&mut w);
        assert_eq!(w.players[0].life, 1);
    }

    /// Training LIFE REFILL: the hit that would KO leaves 1 life, the round
    /// goes on and the life comes back once the combo ends; the replay plays
    /// it back the same. Without it the same hit KOs.
    #[test]
    fn training_life_refill_prevents_the_ko() {
        let base = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let root = base.join("reference/mugen-1.1b1");
        let kfm = root.join("chars/kfm/kfm.def");
        if !kfm.exists() {
            return;
        }
        let motif = base.join("motif/themes/ink");
        let data = root.join("data");
        let cfg = Config::default();
        let setup = FightSetup {
            sim: Default::default(),
            life: None,
            p1: kfm.clone(),
            p2: kfm,
            stage: None,
            ai: [0, 0],
            net: None,
            tutorial: false,
            ids: [String::new(), String::new()],
            mode: Some(crate::game::Mode::Training),
            fighter_size: None,
            arena_ai: None,
            round_time: None,
            teams: None,
            run: None,
            seed: Some(9),
        };
        let mut audio = None;
        // P1 walks in and jabs; the first time P2 is hit, its life drops to
        // 1 and the next hit's damage is pending (the rest of a combo)
        let fight = |refill: bool, immortal: bool, audio: &mut Option<Audio>| {
            let mut m = Match::load(&setup, &motif, &data, &cfg).expect("KFM match");
            let mut t = crate::training::Training::new(Default::default());
            t.cfg.life_refill = refill;
            t.cfg.immortal = immortal;
            m.training = Some(t);
            m.record = Some(crate::replay::Replay::new(
                &setup,
                m.world.fighter_size,
                m.world.arena_ai,
                m.world.round.config.round_time,
                m.world.seed(),
                m.world.life,
            ));
            let mut hit = false;
            let mut ko = false;
            for f in 0..700 {
                // one combo: P1 stops once it landed
                let b = Buttons {
                    r: !hit && f % 30 < 20,
                    x: !hit && f % 30 == 25,
                    ..Default::default()
                };
                m.tick([b, Buttons::default()], audio);
                let p = &mut m.world.players[1];
                if !hit && p.move_type == rugen_cns::state::MoveType::H {
                    hit = true;
                    p.life = 1;
                    p.ghv.damage = 50;
                }
                ko |= m.world.players[1].ko;
            }
            assert!(hit, "P1's jab reached P2");
            (m, ko)
        };
        let (off, ko) = fight(false, false, &mut audio);
        assert!(ko, "no refill: the hit KOs");
        assert!(!off.world.players[1].no_ko);
        // IMMORTAL: the same for P2, and P1 keeps its own life
        let (im, ko) = fight(false, true, &mut audio);
        assert!(!ko, "IMMORTAL: never KO'd");
        let [p1, p2] = [0, 1].map(|i| &im.world.players[i]);
        assert!(p2.no_ko && !p1.no_ko);
        assert_eq!(p2.life, p2.life_max);
        let (mut m, ko) = fight(true, false, &mut audio);
        assert!(!ko, "LIFE REFILL: never KO'd");
        let p2 = &m.world.players[1];
        assert!(p2.no_ko);
        assert_eq!(p2.life, p2.life_max, "refilled once the combo ended");
        assert_eq!(m.world.round.round_no, 1);
        assert_eq!(m.world.round.finish, rugen_sim::round::Finish::NotYet);
        let want = m.world.checksum();
        let rec = m.record.take().expect("recorded");
        let mut p = Match::load(&rec.setup(), &motif, &data, &cfg).expect("replay");
        p.edit_plan = rec.edits.clone();
        p.feel_plan = rec.feels.clone();
        let n = rec.inputs.len();
        p.playback = Some((rec.inputs, 0));
        let mut hit = false;
        for _ in 0..n {
            p.tick([Buttons::default(); 2], &mut audio);
            // the replay holds the inputs and edits, not the test's poke
            let q = &mut p.world.players[1];
            if !hit && q.move_type == rugen_cns::state::MoveType::H {
                hit = true;
                q.life = 1;
                q.ghv.damage = 50;
            }
        }
        assert!(p.world.players[1].no_ko);
        assert_eq!(p.world.checksum(), want, "the replay plays the same match");
    }

    /// An arena's camera and aim changed in the middle of a fight, and the
    /// camera turned under a held stick: the replay goes the same way.
    #[test]
    fn a_replay_keeps_how_an_arenas_camera_was_turned() {
        let base = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let root = base.join("reference/mugen-1.1b1");
        let kfm = root.join("chars/kfm/kfm.def");
        if !kfm.exists() {
            return;
        }
        let motif = base.join("motif/themes/ink");
        let data = root.join("data");
        let cfg = Config::default();
        let setup = FightSetup {
            sim: SimRules {
                free: true,
                ..Default::default()
            },
            life: None,
            p1: kfm.clone(),
            p2: kfm,
            stage: None,
            ai: [0, 4],
            net: None,
            tutorial: false,
            ids: [String::new(), String::new()],
            mode: Some(crate::game::Mode::Free),
            fighter_size: None,
            arena_ai: None,
            round_time: None,
            teams: None,
            run: None,
            seed: Some(9),
        };
        let mut audio = None;
        let mut m = Match::load(&setup, &motif, &data, &cfg).expect("KFM match");
        let mut rec = crate::replay::Replay::new(
            &setup,
            m.world.fighter_size,
            m.world.arena_ai,
            m.world.round.config.round_time,
            m.world.seed(),
            m.world.life,
        );
        rec.sim = m.sim_rules;
        m.record = Some(rec);
        for f in 0..700 {
            m.feel.still = f > 300;
            m.feel.soft = f > 400;
            if (450..480).contains(&f) {
                m.feel.drag([0.02, 0.01]);
            }
            let b = Buttons {
                r: f % 50 < 40,
                x: f % 50 == 45,
                ..Default::default()
            };
            m.tick([b, Buttons::default()], &mut audio);
        }
        assert!(m.world.in_free() && m.world.free.cam.yaw > 1.0);
        let want = m.world.checksum();
        let rec = m.record.take().expect("recorded");
        assert_eq!(rec.feels.len(), 32);
        let text = serde_json::to_string(&rec).unwrap();
        let rec: crate::replay::Replay = serde_json::from_str(&text).unwrap();
        for keep in [true, false] {
            let mut p = Match::load(&rec.setup(), &motif, &data, &cfg).expect("replay");
            if keep {
                p.feel_plan = rec.feels.clone();
            }
            p.playback = Some((rec.inputs.clone(), 0));
            for _ in 0..rec.inputs.len() {
                p.tick([Buttons::default(); 2], &mut audio);
            }
            assert_eq!(p.world.checksum() == want, keep);
        }
    }

    /// LESSONS that outlast the round: the next round's full Training clock
    /// once they are left, not the old round's leftover.
    #[test]
    fn lessons_left_in_a_new_round_give_a_full_clock() {
        let base = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let root = base.join("reference/mugen-1.1b1");
        let kfm = root.join("chars/kfm/kfm.def");
        if !kfm.exists() {
            return;
        }
        let cfg = Config::default();
        let setup = FightSetup {
            sim: Default::default(),
            life: None,
            p1: kfm.clone(),
            p2: kfm,
            stage: None,
            ai: [0, 0],
            net: None,
            tutorial: false,
            ids: [String::new(), String::new()],
            mode: Some(crate::game::Mode::Training),
            fighter_size: None,
            arena_ai: None,
            round_time: Some(30),
            teams: None,
            run: None,
            seed: Some(9),
        };
        let motif = base.join("motif/themes/ink");
        let mut m = Match::load(&setup, &motif, &root.join("data"), &cfg).expect("KFM match");
        m.training = Some(crate::training::Training::new(Default::default()));
        let mut audio = None;
        let idle = [Buttons::default(); 2];
        for _ in 0..300 {
            m.tick(idle, &mut audio);
        }
        let keys = crate::keylabel::Labels::new(&cfg.input, 0, crate::input::Device::Keyboard);
        m.start_lessons(&keys);
        m.tick(idle, &mut audio);
        assert_eq!(m.world.round.time_left, -1);
        // the round changes under the lessons
        m.world.round.round_no += 1;
        m.end_lessons();
        m.tick(idle, &mut audio);
        let full = 30 * m.world.round.config.frames_per_count;
        assert!(
            (full - 1..=full).contains(&m.world.round.time_left),
            "a full clock: {}",
            m.world.round.time_left
        );
    }

    /// Training LESSONS stop the round clock through the training edits and
    /// Training's clock comes back once they end (Esc); a training replay
    /// records them and plays the match back exactly.
    #[test]
    fn training_replays_keep_the_lessons_clock() {
        let base = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let root = base.join("reference/mugen-1.1b1");
        let kfm = root.join("chars/kfm/kfm.def");
        if !kfm.exists() {
            return;
        }
        let motif = base.join("motif/themes/ink");
        let data = root.join("data");
        let cfg = Config::default();
        let setup = FightSetup {
            sim: Default::default(),
            life: None,
            p1: kfm.clone(),
            p2: kfm,
            stage: None,
            ai: [0, 0],
            net: None,
            tutorial: false,
            ids: [String::new(), String::new()],
            mode: Some(crate::game::Mode::Training),
            fighter_size: None,
            arena_ai: None,
            round_time: Some(5),
            teams: None,
            run: None,
            seed: Some(9),
        };
        let mut m = Match::load(&setup, &motif, &data, &cfg).expect("KFM match");
        m.training = Some(crate::training::Training::new(Default::default()));
        m.record = Some(crate::replay::Replay::new(
            &setup,
            m.world.fighter_size,
            m.world.arena_ai,
            m.world.round.config.round_time,
            m.world.seed(),
            m.world.life,
        ));
        let walk = Buttons {
            r: true,
            ..Default::default()
        };
        let mut audio = None;
        let mut before = 0;
        for f in 0..900 {
            if f == 100
                && let Some(t) = m.training.as_mut()
            {
                t.cfg.power_full = true;
                t.cfg.immortal = true;
                t.cfg.control = crate::training::Control::Cpu;
                t.cfg.cpu = 8;
            }
            if f == 200 {
                let keys =
                    crate::keylabel::Labels::new(&cfg.input, 0, crate::input::Device::Keyboard);
                m.start_lessons(&keys);
            }
            if f == 700 {
                m.end_lessons();
            }
            let b = if f % 90 < 40 {
                walk
            } else {
                Buttons::default()
            };
            m.tick([b, Buttons::default()], &mut audio);
            match f {
                199 => before = m.world.round.time_left,
                699 => assert_eq!(m.world.round.time_left, -1, "the lessons stopped the clock"),
                700 => assert_eq!(
                    m.world.round.time_left,
                    before - 1,
                    "Training's clock again, from where it was"
                ),
                150 | 850 => assert_eq!(m.world.players[1].ai_level, 8),
                250 => assert_eq!(m.world.players[1].ai_level, 0, "not in the lessons"),
                _ => {}
            }
        }
        assert!(before > 0, "a round clock before the lessons");
        let want = m.world.checksum();
        let rec = m.record.take().expect("recorded");
        assert_eq!(
            rec.edits.len(),
            3,
            "refills on, lessons on, then off: {:?}",
            rec.edits
        );
        assert_eq!(m.world.players[0].power, m.world.players[0].power_max);
        let rec: crate::replay::Replay =
            serde_json::from_slice(&serde_json::to_vec(&rec).unwrap()).unwrap();
        let mut p = Match::load(&rec.setup(), &motif, &data, &cfg).expect("replay");
        p.edit_plan = rec.edits.clone();
        p.feel_plan = rec.feels.clone();
        let n = rec.inputs.len();
        p.playback = Some((rec.inputs, 0));
        for _ in 0..n {
            p.tick([Buttons::default(); 2], &mut audio);
        }
        assert_eq!(p.world.checksum(), want, "the replay plays the same match");
    }

    /// LAN replays: two peers on loopback with different camera and
    /// movement settings play a match; each side's replay (its header and
    /// the session's inputs), watched with yet other settings, reaches the
    /// world that side simulated.
    #[test]
    fn lan_replays_play_the_lan_match() {
        let base = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let reference = base.join("reference/mugen-1.1b1");
        let kfm = std::path::absolute(reference.join("chars/kfm/kfm.def")).unwrap();
        if !kfm.exists() {
            return;
        }
        let motif = base.join("motif/themes/ink");
        let data = reference.join("data");
        let free = || {
            std::net::UdpSocket::bind("127.0.0.1:0")
                .unwrap()
                .local_addr()
                .unwrap()
                .port()
        };
        let ports = [free(), free()];
        let side_cfg = |side: usize| {
            let mut c = Config::default();
            if side == 0 {
                (c.camera.zoom_out, c.camera.zoom_in) = (0.3, 2.5);
                c.game.air_jumps = 2;
                c.game.air_dash = true;
            } else {
                (c.camera.zoom_out, c.camera.zoom_in) = (0.9, 1.0);
                c.game.fast_fall = true;
            }
            c
        };
        let run = |side: usize| {
            let (kfm, motif, data) = (kfm.clone(), motif.clone(), data.clone());
            std::thread::spawn(move || {
                let setup = FightSetup {
                    sim: Default::default(),
                    life: None,
                    p1: kfm.clone(),
                    p2: kfm,
                    stage: None,
                    ai: [0, 0],
                    net: Some(NetMode::P2P {
                        port: ports[side],
                        remote: SocketAddr::from(([127, 0, 0, 1], ports[1 - side])),
                        side,
                    }),
                    tutorial: false,
                    ids: [String::new(), String::new()],
                    mode: None,
                    fighter_size: None,
                    arena_ai: None,
                    round_time: None,
                    teams: None,
                    run: None,
                    seed: None,
                };
                let mut m = Match::load(&setup, &motif, &data, &side_cfg(side)).expect("LAN match");
                let mut rec = m.lan_recording(side);
                let mut audio = None;
                let start = std::time::Instant::now();
                let mut f = 0u32;
                while m.world.frame < 700 && start.elapsed() < std::time::Duration::from_secs(40) {
                    let b = if side == 0 {
                        Buttons {
                            l: f % 120 < 90,
                            u: f % 120 == 100 || f % 120 == 108,
                            ..Default::default()
                        }
                    } else {
                        Buttons {
                            r: f % 100 < 70,
                            d: f % 100 == 75,
                            u: f % 100 == 80,
                            ..Default::default()
                        }
                    };
                    let mut inputs = [Buttons::default(); 2];
                    inputs[side] = b;
                    m.tick(inputs, &mut audio);
                    f += 1;
                    std::thread::sleep(std::time::Duration::from_millis(4));
                }
                assert!(m.world.frame >= 700, "the LAN match ran");
                rec.inputs = m.net_inputs();
                (rec, m.world.checksum(), m.world.frame)
            })
        };
        let (a, b) = (run(0), run(1));
        for (side, (rec, want, frame)) in [a.join().unwrap(), b.join().unwrap()]
            .into_iter()
            .enumerate()
        {
            assert_eq!(
                rec.inputs.len() as u32,
                frame,
                "P{}: one input pair per frame",
                side + 1
            );
            let o = rec.online.clone().unwrap();
            assert_eq!((o.server.as_str(), o.side as usize), ("lan", side));
            assert!(rec.sim.online);
            // the host's camera (its limits cut to what the rule carries)
            assert_eq!(rec.sim.zoom, Some([0.3, 2.0]));
            assert_eq!(
                rec.sim.movement,
                Some(MovementRules {
                    air_jumps: 2,
                    air_dash: true,
                    fast_fall: false
                }),
                "the host's movement on both sides"
            );
            let rec: crate::replay::Replay =
                serde_json::from_slice(&serde_json::to_vec(&rec).unwrap()).unwrap();
            let mut p =
                Match::load(&rec.setup(), &motif, &data, &Config::default()).expect("replay");
            p.playback = Some((rec.inputs.clone(), 0));
            let mut audio = None;
            for _ in 0..rec.inputs.len() {
                p.tick([Buttons::default(); 2], &mut audio);
            }
            assert_eq!(
                p.world.checksum(),
                want,
                "P{}'s LAN replay plays its match",
                side + 1
            );
        }
    }

    /// `--team1 turns:goku,kfm`: the mode, then the partners.
    #[test]
    fn team_sides_parse() {
        assert_eq!(
            TeamSetup::parse_side("turns:goku, kfm"),
            Some((TeamMode::Turns, vec!["goku".into(), "kfm".into()]))
        );
        assert_eq!(
            TeamSetup::parse_side("single"),
            Some((TeamMode::Single, vec![]))
        );
        assert_eq!(TeamSetup::parse_side("trio:goku"), None);
        // VS: both humans, their partners play at COMPUTER LEVEL
        assert_eq!(partner_ai([0, 0], 5), [5, 5]);
        // the CPU side keeps its level; a level of 0 still means a computer partner
        assert_eq!(partner_ai([0, 7], 0), [1, 7]);
    }

    /// Per-match seed: offline matches each draw a different seed, never
    /// the legacy 1 that every match used to play with.
    #[test]
    fn offline_matches_get_fresh_seeds() {
        let seeds: Vec<u64> = (0..64).map(|_| fresh_seed()).collect();
        let mut d = seeds.clone();
        d.sort_unstable();
        d.dedup();
        assert_eq!(d.len(), seeds.len());
        assert!(!seeds.contains(&rugen_sim::headless::LEGACY_SEED));
    }

    /// LAN netplay settings desync: air jumps, air dash and fast fall came
    /// from each player's own `[game]` options. The host's ride the
    /// handshake now, the guest takes them, and a peer that cannot carry
    /// them (0.6.1 and earlier) is refused instead of drifting apart.
    #[test]
    fn lan_peers_simulate_the_hosts_movement() {
        let host = LanRules {
            fighter_size: FighterSize::parse("chibi").unwrap(),
            movement: rugen_sim::world::Movement {
                air_jumps: 2,
                air_dash: true,
                fast_fall: false,
            },
            seed: Some(77),
            life: Some(5000),
            zoom: Some([55, 70]),
            colours: true,
            root_power: true,
            skip: true,
            colour: 7,
        };
        let wire = host.encode();
        assert!(!wire.contains(' '), "the punch format splits at spaces");
        let v = Some(rugen_net::LAN_PROTOCOL);
        // the guest (its own options: none of these) takes the host's
        let guest = lan_agreement(1, v, Some(&wire)).unwrap();
        assert_eq!(guest, Some(host));
        // the host keeps its own
        assert_eq!(lan_agreement(0, v, None).unwrap(), None);
        // a 0.6.1 host: the size only, no protocol number
        assert!(lan_agreement(1, None, Some("fighter_size=chibi")).is_err());
        assert!(lan_agreement(1, v, Some("fighter_size=chibi")).is_err());
        // a 0.6.1 guest (no protocol number) is refused by the host
        assert!(lan_agreement(0, None, None).is_err());
        // a newer host's extra rule is ignored
        assert_eq!(LanRules::decode(&format!("{wire};future=1")), Some(host));

        // per-match seed: two protocol 3 peers play the host's
        assert_eq!(lan_seed(0, v, 77, None), 77);
        assert_eq!(lan_seed(1, v, 5, guest.as_ref()), 77);
        // a protocol 2 guest skips the seed: both sides play seed 1
        let old = Some(rugen_net::LAN_PROTOCOL_MIN);
        assert!(lan_agreement(0, old, None).is_ok());
        assert_eq!(lan_seed(0, old, 77, None), rugen_sim::headless::LEGACY_SEED);
        // a protocol 2 host sends rules without a seed
        let no_seed = LanRules { seed: None, ..host }.encode();
        assert!(!no_seed.contains("seed"));
        let from_old = lan_agreement(1, old, Some(&no_seed)).unwrap();
        assert_eq!(
            lan_seed(1, old, 5, from_old.as_ref()),
            rugen_sim::headless::LEGACY_SEED
        );

        // LIFE (protocol 4): the guest plays the host's; a protocol 3 peer
        // knows nothing of it, so both sides play each fighter's own
        assert_eq!(lan_life(0, v, 5000, None), 5000);
        assert_eq!(lan_life(1, v, 1000, guest.as_ref()), 5000);
        let p3 = Some(rugen_net::LAN_PROTOCOL_SEED);
        assert_eq!(lan_life(0, p3, 5000, None), 0);
        let no_life = LanRules { life: None, ..host }.encode();
        assert!(!no_life.contains("life"));
        let from_p3 = lan_agreement(1, p3, Some(&no_life)).unwrap();
        assert_eq!(lan_life(1, p3, 5000, from_p3.as_ref()), 0);
        // the camera (protocol 5): the host's on both sides, the fixed
        // online one with an older peer
        assert_eq!(lan_zoom(0, v, [55, 70], None), (0.55, 0.7));
        assert_eq!(lan_zoom(1, v, [60, 85], guest.as_ref()), (0.55, 0.7));
        let p4 = Some(rugen_net::LAN_PROTOCOL_LIFE);
        let fixed = rugen_sim::headless::ONLINE_ZOOM;
        assert_eq!(lan_zoom(0, p4, [55, 70], None), fixed);
        let no_zoom = LanRules { zoom: None, ..host }.encode();
        let from_p4 = lan_agreement(1, p4, Some(&no_zoom)).unwrap();
        assert_eq!(lan_zoom(1, p4, [55, 70], from_p4.as_ref()), fixed);
        // the first colours (protocol 7): both or neither
        assert!(lan_colours(0, v, None) && lan_colours(1, v, guest.as_ref()));
        let p6 = Some(rugen_net::LAN_PROTOCOL_OWN);
        assert!(!lan_colours(0, p6, None));
        let plain = LanRules {
            colours: false,
            ..host
        }
        .encode();
        assert!(!plain.contains("colours"));
        let from_p6 = lan_agreement(1, p6, Some(&plain)).unwrap();
        assert!(!lan_colours(1, p6, from_p6.as_ref()));
        // the helpers' power (protocol 9): both or neither
        assert!(lan_root_power(0, v, None) && lan_root_power(1, v, guest.as_ref()));
        let p8 = Some(rugen_net::LAN_PROTOCOL_PICKED);
        assert!(!lan_root_power(0, p8, None));
        let own = LanRules {
            root_power: false,
            ..host
        }
        .encode();
        assert!(!own.contains("root_power"));
        let from_p8 = lan_agreement(1, p8, Some(&own)).unwrap();
        assert!(!lan_root_power(1, p8, from_p8.as_ref()));
        // START in a presentation (protocol 10): both or neither
        assert!(lan_skip(0, v, None) && lan_skip(1, v, guest.as_ref()));
        let p9 = Some(rugen_net::LAN_PROTOCOL_POWER);
        assert!(!lan_skip(0, p9, None));
        let own = LanRules {
            skip: false,
            ..host
        }
        .encode();
        assert!(!own.contains("skip"));
        let from_p9 = lan_agreement(1, p9, Some(&own)).unwrap();
        assert!(!lan_skip(1, p9, from_p9.as_ref()));

        // and the worlds really agree (bundled KFM, skipped when absent)
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/mugen-1.1b1");
        let kfm = root.join("chars/kfm/kfm.def");
        let stage = root.join("stages/kfm.def");
        if !kfm.exists() || !stage.exists() {
            return;
        }
        let run = |m: rugen_sim::world::Movement| {
            let spec = rugen_sim::headless::MatchSpec {
                life: None,
                p1: &kfm,
                p2: &kfm,
                stage: Some(&stage),
                data_dir: &root.join("data"),
                motif: &root.join("data/system.def"),
                zoom: rugen_sim::headless::ONLINE_ZOOM,
                movement: m,
                round_time: None,
                ai: [0, 0],
                fighter_size: Default::default(),
                seed: rugen_sim::headless::LEGACY_SEED,
            };
            let mut w = rugen_sim::headless::build_world(&spec).expect("KFM world");
            // P1 jumps forward and presses up again in the air
            let mut inputs = Vec::new();
            for f in 0..240u32 {
                let a: u16 = match f % 40 {
                    0..=2 | 14..=16 => 1 | (1 << 3),
                    _ => 0,
                };
                inputs.extend_from_slice(&a.to_le_bytes());
                inputs.extend_from_slice(&0u16.to_le_bytes());
            }
            rugen_sim::headless::replay(&mut w, &inputs, None).checksum
        };
        assert_ne!(
            run(host.movement),
            run(rugen_sim::world::Movement::default()),
            "the movement shapes the match (the test means something)"
        );
        assert_eq!(run(host.movement), run(guest.unwrap().movement));
    }

    /// The tutorial's step title, hint and progress never overlap ("JUMP"
    /// sat on "PRESS ↑": fixed baselines ignored the font heights).
    #[test]
    fn ledge_hint_counts_down_and_points_at_the_deck() {
        use crate::lifebar::HintSeg;
        let h = ledge_hint(84, 1.0, "U");
        assert_eq!(h.title.as_deref(), Some("LEDGE · 1.4 S"));
        assert_eq!(
            h.rows[1][0],
            HintSeg::Cap("←".into()),
            "right edge: roll in leftward"
        );
        assert_eq!(h.rows[2][0], HintSeg::Cap("U".into()));
        assert_eq!(
            ledge_hint(120, -1.0, "X").title.as_deref(),
            Some("LEDGE · 2.0 S")
        );
        assert_eq!(
            ledge_hint(1, -1.0, "X").rows[1][0],
            HintSeg::Cap("→".into())
        );
        assert_eq!(
            ledge_hint(0, -1.0, "X").title.as_deref(),
            Some("LEDGE · 0.0 S")
        );
    }

    #[test]
    fn hazard_hints_count_down() {
        use crate::lifebar::HintSeg;
        assert_eq!(
            drop_hint(180).rows[0][0],
            HintSeg::Text("DROPS IN 3 S".into())
        );
        assert_eq!(
            drop_hint(1).rows[0][0],
            HintSeg::Text("DROPS IN 1 S".into())
        );
        assert!(wind_hint((0.0, None)).is_none());
        let coming = wind_hint((0.0, Some((120, -1.0)))).unwrap();
        assert_eq!(coming.rows[0][0], HintSeg::Text("WIND IN 2 S".into()));
        assert_eq!(coming.rows[0][1], HintSeg::Cap("←".into()));
        let blowing = wind_hint((0.7, None)).unwrap();
        assert_eq!(blowing.rows[0][1], HintSeg::Cap("→".into()));
    }

    #[test]
    fn item_hint_names_the_throw_key() {
        use crate::lifebar::HintSeg;
        let h = item_hint("K");
        assert!(!h.dark && h.title.is_none());
        assert_eq!(h.rows[0][1], HintSeg::Cap("K".into()));
        assert_eq!(h.rows[0][2], HintSeg::Text("THROW".into()));
    }

    #[test]
    fn tutorial_lines_do_not_overlap() {
        // fight.def fonts: ink 14 units over the baseline for the title, 9
        // for the hint (2 below it), the built-in font's 5 down from its top
        let inks = [[60.0, -14.0, 0.0], [80.0, -9.0, 2.0], [400.0, 0.0, 5.0]];
        let l = tutorial_layout(&inks);
        let band = |k: usize| (l.baselines[k] + inks[k][1], l.baselines[k] + inks[k][2]);
        assert!(band(0).0 > l.top, "inside the box");
        for k in 1..3 {
            assert!(
                band(k).0 > band(k - 1).1,
                "line {k} starts below line {}",
                k - 1
            );
        }
        assert!(l.bottom > band(2).1, "the box holds every line");
        assert!(l.width >= 400.0, "and the widest one");
    }

    /// Goku's ki blasts: AIR flags reach the draw (players, helpers,
    /// explods, projectiles and afterimages all resolve through here), the
    /// `Trans` controller wins over them, and a faded-out explod alpha (0)
    /// stays faded.
    #[test]
    fn effect_blends_reach_the_draw() {
        let air = rugen_formats::air::Air::parse(
            "[Begin Action 410]\n411,0, 0,0, 2, , A\n411,1, 0,0, 2,, A1\n\
             420,8, 0,0, 2,, S\n450,2, 0,0, 3,, AS200D256\n415,0, 0,0, 1\n",
        );
        let f = |i: usize| FrameView::from(&air.get(410).expect("action 410").frames[i]);
        let none = [-1, 0];
        assert_eq!(
            resolve_blend(&f(0), Trans::Default, none),
            Blend::Add { src: 255, dst: 255 }
        );
        assert_eq!(
            resolve_blend(&f(1), Trans::Default, none),
            Blend::Add { src: 255, dst: 128 }
        );
        assert_eq!(
            resolve_blend(&f(2), Trans::Default, none),
            Blend::Sub { src: 255, dst: 255 }
        );
        assert_eq!(
            resolve_blend(&f(3), Trans::Default, none),
            Blend::Add { src: 200, dst: 255 }
        );
        assert_eq!(resolve_blend(&f(4), Trans::Default, none), Blend::Alpha);
        // Trans = add on a frame without flags, Trans = sub over an A frame
        assert_eq!(
            resolve_blend(&f(4), Trans::Add, none),
            Blend::Add { src: 255, dst: 255 }
        );
        assert_eq!(
            resolve_blend(&f(0), Trans::Sub, none),
            Blend::Sub { src: 255, dst: 255 }
        );
        assert_eq!(
            resolve_blend(&f(4), Trans::AddAlpha, [156, 255]),
            Blend::Add { src: 156, dst: 255 }
        );
        assert_eq!(
            resolve_blend(&f(4), Trans::AddAlpha, [0, 255]),
            Blend::Add { src: 0, dst: 255 },
            "a faded explod stays faded"
        );
        assert_eq!(
            resolve_blend(&f(4), Trans::AddAlpha, none),
            Blend::Add { src: 255, dst: 0 },
            "addalpha without alpha"
        );
    }

    fn press(f: impl Fn(&mut Buttons)) -> Buttons {
        let mut b = Buttons::default();
        f(&mut b);
        b
    }

    #[test]
    fn fleeing_takes_a_confirmation() {
        let (down, ok, back) = (
            press(|b| b.d = true),
            press(|b| b.a = true),
            press(|b| b.b = true),
        );
        let mut m = FleeMenu::default();
        assert_eq!(m.input(ok), MenuAction::Close, "RESUME first");
        assert_eq!(m.input(down), MenuAction::Stay);
        assert_eq!(m.input(ok), MenuAction::Stay, "FLEE asks");
        assert!(m.confirm && m.sel == 0, "focused on NO");
        assert_eq!(m.input(ok), MenuAction::Stay, "NO goes back");
        assert!(!m.confirm);
        m.input(down);
        m.input(ok);
        assert_eq!(m.input(back), MenuAction::Stay, "back leaves the question");
        assert!(!m.confirm);
        assert_eq!(m.input(back), MenuAction::Close);
        m.input(down);
        m.input(ok);
        m.input(down);
        assert_eq!(
            m.input(press(|b| b.s = true)),
            MenuAction::Flee,
            "YES, FLEE"
        );
    }

    #[test]
    fn early_endings_report_what_happened() {
        use rugen_net::PeerExit;
        assert_eq!(EarlyEnd::Fled.ending(), rugen_proto::Ending::Flee);
        assert_eq!(
            EarlyEnd::PeerGone(PeerExit::Left).ending(),
            rugen_proto::Ending::Flee
        );
        assert_eq!(
            EarlyEnd::PeerGone(PeerExit::Lost).ending(),
            rugen_proto::Ending::Disconnect
        );
        assert_eq!(
            EarlyEnd::PeerGone(PeerExit::Fled).message(),
            "YOUR OPPONENT FLED"
        );
    }

    /// A vs B, then C vs D in the same process (one audio cache, like the
    /// game): C's PlaySnd must play C's sample, never the one A cached under
    /// the same slot / group / number.
    #[test]
    fn a_later_fight_never_hears_an_earlier_fighters_sounds() {
        use rugen_sim::world::Stage;
        use std::sync::Arc;
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference/mugen-1.1b1");
        let def = root.join("chars/kfm/kfm.def");
        if !def.exists() {
            return;
        }
        let a = CharData::load(&def).expect("kfm loads");
        let snd = a.snd.as_ref().expect("kfm has sounds");
        // two sounds of different lengths: C plays the second under the first's number
        let mut keys = snd.sounds.keys().copied();
        let first = keys.next().expect("a sound");
        let len = |k: (i32, i32)| snd.get(k.0, k.1).map(|b| b.len());
        let second = keys
            .find(|k| len(*k) != len(first))
            .expect("two sounds of different sizes");
        let mut c = (*a).clone();
        let csnd = c.snd.as_mut().unwrap();
        let swapped = csnd.sounds[&second].clone();
        csnd.sounds.insert(first, swapped);
        let c = Arc::new(c);

        let fight = |p1: Arc<CharData>, p2: Arc<CharData>| {
            let mut w = World::new(Stage::default(), 1);
            w.add_player(p1, 0, 1);
            w.add_player(p2, 1, 2);
            w
        };
        let mut cache = rugen_audio::SampleCache::default();
        let mut play = |w: &World, banks: &mut SoundBanks| {
            let (key, bytes) = resolve_sound(w, banks, 0, true, false, first.0, first.1);
            if !cache.is_loaded(key) {
                cache.load(key, &bytes.expect("sound found").bytes());
            }
            (key, cache.get(key).expect("decoded").frames.len())
        };
        let frames_of = |k: (i32, i32)| {
            let mut c = rugen_audio::SampleCache::default();
            let key = SoundKey {
                bank: 1,
                group: k.0,
                number: k.1,
            };
            c.load(key, &snd.get(k.0, k.1).unwrap());
            c.get(key).unwrap().frames.len()
        };
        assert_ne!(frames_of(first), frames_of(second));

        // fight 1: A vs B
        let w1 = fight(a.clone(), a.clone());
        let mut banks1 = SoundBanks::new();
        let (k1, f1) = play(&w1, &mut banks1);
        assert_eq!(f1, frames_of(first), "A plays its own sound");
        drop(w1);
        // fight 2: C vs D, same slot, same group / number, cache still warm
        let w2 = fight(c.clone(), a.clone());
        let mut banks2 = SoundBanks::new();
        let (k2, f2) = play(&w2, &mut banks2);
        assert_ne!(k1.bank, k2.bank, "C's bank is not A's");
        assert_eq!(f2, frames_of(second), "C hears C's sound, not A's");
        // D (slot 1) has its own bank too, apart from C's
        let (kd, _) = resolve_sound(&w2, &mut banks2, 1, true, false, first.0, first.1);
        assert_ne!(kd.bank, k2.bank);
        // common / announcer sounds of the two fights stay apart as well
        let (c1, _) = resolve_sound(&w2, &mut banks1, 0, false, false, 0, 0);
        let (c2, _) = resolve_sound(&w2, &mut banks2, 0, false, false, 0, 0);
        assert_ne!(c1.bank, c2.bank);
    }
}
