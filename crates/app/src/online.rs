//! ONLINE screens on the UI engine (`motif/ui/online.toml`).
//!
//! 1. **Servers**: the built-in **official** server, pinned first (it holds
//!    the global ranking and the global cheat blocklist), then the
//!    **community** servers of `[net] servers` with name, MOTD, players
//!    online and ping; ADD SERVER / REMOVE SERVER edit the community list.
//!    A server is shown as OFFICIAL only once it signed our nonce with the
//!    official key (see [`crate::official`]); ranked, leaderboard and
//!    ratings are labelled OFFICIAL or COMMUNITY (server name) everywhere.
//! 2. **Lobby** of the chosen server: public rooms (join / watch), create a
//!    room (name, public / private, password, rules, spectator seats), join
//!    by code (+ password), quick match, ranked, leaderboard.
//! 3. Every match opens a **matchup** first (bring your own character):
//!    pick a local fighter (the select screen in online mode), see both
//!    cards and the server's instant verdict (FAIR / UNBALANCED / BLOCKED),
//!    confirm or change fighter while the packages sync in the background
//!    (see [`crate::matchup`]), then VS and the fight with the synced files.
//! 4. Matches are **relayed by the server** (UDP fast path, WebSocket
//!    fallback): no player ever learns another's address.
//!
//! 5. **PROFILE** (from the home menu or the server list): the account on
//!    every server, official first. Offline play needs none; rooms, ranked
//!    and the leaderboard need one on that server: a username (unique
//!    there) and a password, created or logged into here, or an anonymous
//!    account of an older version **claimed** (it keeps its id, rating and
//!    history). Entering a server without an account opens this page
//!    instead of registering silently (servers without named accounts, and
//!    the `rugen play --server` harness, still register anonymously).
//!    Only the account key is stored (`profile.json`), never the password.
//!
//! DIRECT MATCH (LAN / IP) stays available without any server: each player
//! types the other's address (explicit opt-in).
//!
//! All server calls run on worker threads ([`Pending`]) so frames never wait.

mod arena;
mod cardedit;
mod cardphoto;
pub use cardphoto::PHOTO;
mod quests;
mod secret;

pub use cardedit::Wait;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::Context as _;
use rugen_content::Library;
use rugen_net::online::{
    AccountInfo, Evidence, Leaderboard, MatchInfo, OnlineClient, OnlineError, OnlineResult,
    Pending, Presence, ProfileInfo, QueueStatus, Registered, ResultAck, RoomExtra, RoomInfo,
    RoomOptions, RoomSummary, Rules, ServerInfo, ServerMsg, Session, base_url,
};
use rugen_render::{Camera, Renderer};
use rugen_sim::Buttons;
use rugen_ui::{Event, Nav, ScreenDef, Ui};
use serde_json::{Value, json};
use winit::keyboard::Key;

use crate::config::{Config, GOOD_PING_MS};
use crate::fightrules::FightRules;
use crate::game::Transition;
use crate::lang::{t, tf, tn};
use crate::matchup::{Driver, Shared, Xfer, XferState};
use crate::official::{self, Stamp, Trust};
use crate::play::{FightSetup, NetMode};
use crate::playercard::Card;
use crate::system::SystemData;
use crate::uiscreen::{Cached, Host, MemImage, MouseEvent, Profile, viewport};
use crate::verify::Copies;
use crate::versus::Portrait;
use rugen_net::online::{BotPair, CardInfo, InfoExtra, Progress, RoomBots, SignedBlob};
use rugen_net::online::{FighterCard, VerdictKind};
use rugen_proto::{LIFE_DEFAULT, OpenRoom, RoomFight, RoomMember};
use rugen_sim::scale::FighterSize;

/// Which online match a fight belongs to, for result reporting.
#[derive(Clone, Debug)]
pub struct OnlineMatch {
    pub server: String,
    pub match_id: u64,
    /// Account ids by side (index 0 = P1).
    pub players: [u64; 2],
    pub my_side: usize,
    pub ranked: bool,
    /// Watching only: nothing to report.
    pub spectator: bool,
    pub rules: Rules,
    /// The mechanics the server's host chose.
    pub fight: FightRules,
    /// The opponent and the server as shown before the match (for HISTORY).
    pub foe: String,
    pub server_name: String,
}

impl OnlineMatch {
    /// Both players fight the computer's, side by side.
    pub fn together(&self) -> bool {
        matches!(self.rules.arena(), Some((_, 2)))
    }

    /// The side of the fight we stand on.
    pub fn stands(&self) -> usize {
        if self.together() { 0 } else { self.my_side }
    }
}

/// Where the ONLINE screen resumes after a match: the session it was fought
/// in (with the account id) and the room code.
static RESUME: Mutex<Option<(OnlineClient, u64, Option<String>)>> = Mutex::new(None);

/// The room the last quick match left behind: it lives as long as both
/// players stay, and leaving it goes back to the server's page.
static QUICK_ROOM: Mutex<String> = Mutex::new(String::new());

/// Fighter brought to the last matchup (picked again for a rematch).
static LAST_PICK: Mutex<Option<String>> = Mutex::new(None);
/// The host's last stage pick, brought again by a rematch.
static LAST_STAGE: Mutex<Option<String>> = Mutex::new(None);

/// The last reported online result: (server, match id, my account, ack).
/// Shown on the ONLINE screen with its signature stamp; fetched again
/// while the opponent has not reported yet.
pub struct LastResult {
    pub server: String,
    pub match_id: u64,
    pub me: u64,
    pub ranked: bool,
    pub won: bool,
    /// The match ended early (a flee or a disconnect).
    pub ending: Option<rugen_proto::Ending>,
    pub ack: Option<ResultAck>,
}

static LAST_RESULT: Mutex<Option<LastResult>> = Mutex::new(None);

/// The last online match we played, for REPLAYS (share it, save it);
/// kept in `cache/last_online_match.json` so it survives a restart.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Played {
    pub server: String,
    pub match_id: u64,
    /// "NARUTO VS SASUKE · 2-1"
    pub title: String,
    /// "RANKED · 1:42 · 13 OCT"
    pub line: String,
    /// What a local replay file needs (the fighters are on this machine).
    pub p1: PathBuf,
    pub p2: PathBuf,
    pub stage: Option<PathBuf>,
    /// A room of teams.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teams: Option<crate::play::TeamSetup>,
    pub seed: u64,
    pub rules: Rules,
    pub inputs: Vec<[u16; 2]>,
    /// Our side (0 = P1); 0 in files from before it was kept.
    #[serde(default)]
    pub side: u8,
    /// The other player's machine summary, when its build sent one.
    #[serde(default)]
    pub peer: Option<rugen_proto::MachineSummary>,
    /// When the match was played (UTC RFC 3339).
    #[serde(default)]
    pub recorded_at: Option<String>,
    /// This machine's summary when it played the match.
    #[serde(default)]
    pub mine: Option<rugen_proto::MachineSummary>,
    /// Camera, movement, online rules and rounds the match was played with;
    /// absent from files kept before them (every room match had the same:
    /// [`crate::play::SimRules::online_room`]).
    #[serde(default)]
    pub sim: Option<crate::play::SimRules>,
}

/// `RUGEN 0.6.4 · FEDORA LINUX 44 · X86_64 · VULKAN` for REPLAYS (the
/// commit stays in the files and `rugen replay --info`).
fn machine_words(m: &rugen_proto::MachineSummary) -> String {
    // `Windows 11 10.0.22631` → `Windows 11`: build numbers stay in the file
    let os: Vec<&str> =
        m.os.split_whitespace()
            .filter(|w| w.matches('.').count() < 2)
            .collect();
    rugen_proto::MachineSummary {
        commit: String::new(),
        os: os.join(" "),
        ..m.clone()
    }
    .line()
    .to_uppercase()
}

/// How a replay names the server a match was played on: its host name,
/// never an address (`self-hosted` for a server reached by IP).
pub fn server_label(server: &str) -> String {
    let base = rugen_net::online::base_url(server);
    let host = base
        .split("://")
        .nth(1)
        .unwrap_or(&base)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or(host);
    // `[::1]:8080`, `1.2.3.4:8080`, `name:8080`
    let name = if let Some(rest) = host.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        host.split(':').next().unwrap_or("")
    };
    if name.is_empty() || name.parse::<std::net::IpAddr>().is_ok() {
        "self-hosted".into()
    } else {
        name.to_ascii_lowercase()
    }
}

/// The local replay file of an online match we played.
fn played_replay(p: &Played) -> crate::replay::Replay {
    let setup = FightSetup {
        sim: Default::default(),
        life: None,
        p1: p.p1.clone(),
        p2: p.p2.clone(),
        stage: p.stage.clone(),
        ai: [0, 0],
        net: None,
        tutorial: false,
        ids: [String::new(), String::new()],
        mode: None,
        fighter_size: None,
        arena_ai: None,
        round_time: None,
        teams: p.teams.clone(),
        run: None,
        seed: Some(p.seed),
    };
    let mut r = crate::replay::Replay::new(
        &setup,
        room_size(&p.rules),
        false,
        if p.rules.round_time == 0 {
            -1
        } else {
            i32::from(p.rules.round_time)
        },
        p.seed,
        room_life(&p.rules),
    );
    r.ai = [0, 0];
    // the online camera, movement, round timings and the room's ROUNDS,
    // whatever the player's own settings are when it is watched
    r.sim = p
        .sim
        .unwrap_or_else(|| crate::play::SimRules::online_room(p.rules.rounds));
    r.inputs = p.inputs.clone();
    r.mode = Some("online".into());
    if p.recorded_at.is_some() {
        r.recorded_at = p.recorded_at.clone();
    }
    r.online = Some(crate::replay::OnlineMeta {
        server: server_label(&p.server),
        match_id: p.match_id,
        side: p.side,
        peer: p.peer.clone(),
    });
    r
}

static LAST_PLAYED: Mutex<Option<Played>> = Mutex::new(None);

fn played_path(root: &Path) -> PathBuf {
    root.join("cache").join("last_online_match.json")
}

/// An online match we played is over: REPLAYS can share it.
pub fn note_played(root: &Path, p: Played) {
    if let Ok(text) = serde_json::to_vec(&p) {
        let path = played_path(root);
        if let Some(d) = path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(path, text);
    }
    if let Ok(mut l) = LAST_PLAYED.lock() {
        *l = Some(p);
    }
}

/// The last match we played (this session, else the one kept on disk).
fn last_played(root: &Path) -> Option<Played> {
    let mut l = LAST_PLAYED.lock().ok()?;
    if l.is_none() {
        *l = std::fs::read(played_path(root))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok());
    }
    l.clone()
}

/// The password we joined the last room with (to join it again).
static ROOM_PASSWORD: Mutex<String> = Mutex::new(String::new());

/// `RESUME` room value that reopens REPLAYS after watching a shared replay.
const RESUME_REPLAYS: &str = "#replays";

/// Match ids already played from this machine (a stale room view never restarts one).
static STARTED: Mutex<Vec<u64>> = Mutex::new(Vec::new());

fn started_before(id: u64) -> bool {
    STARTED.lock().is_ok_and(|s| s.contains(&id))
}

/// `rugen play <char> --server URL --room CODE|new`: the ONLINE screen
/// drives itself (create / join, pick, confirm unless BLOCKED) and the game
/// quits after the match.
#[derive(Clone, Debug, Default)]
pub struct OnlineAuto {
    pub server: String,
    /// Room code, or `new` to create one.
    pub room: String,
    pub char_id: String,
    pub stage: Option<String>,
    pub spectate: bool,
    /// Throwaway account (not saved to the profile).
    pub guest: bool,
    /// `--consent yes|no`: send our fighters (or not) whatever the profile
    /// says; `None` follows the profile's online consent for the server.
    pub consent: Option<bool>,
}

/// A matchup on screen: the worker and what the match needs afterwards.
struct Mx {
    driver: Driver,
    /// Account ids by side (index 0 = P1).
    players: [u64; 2],
    ranked: bool,
    room: Option<String>,
    snap: Shared,
    /// We still have to pick (the select screen opens).
    need_pick: bool,
    /// Ticks since the verdict appeared (auto mode).
    verdict_ticks: u32,
    /// When the verdict appeared (screenshots).
    verdict_at: Option<std::time::Instant>,
    /// Ticks the screen has been settled (verdict shown, files synced or blocked).
    settled_ticks: u32,
    /// Auto mode: last confirm sent (tick).
    auto_confirm_at: u32,
    /// The other player's name (ranked match found; rooms know it too).
    foe: String,
    /// A quick match: the code of the room that may follow it.
    quick: Option<String>,
    /// Both may want the match just played: confirmed without asking.
    same: bool,
    /// Ranked in an arena: the pick is all that is asked, and the cards'
    /// page shows from it to the fight.
    brisk: bool,
}

/// What became of a brisk match since the last tick.
pub enum Brisk {
    /// Still being arranged.
    Wait,
    /// Every file is here.
    Fight(Box<FightSetup>, [Portrait; 2]),
    /// Something the player has to see or decide: the ONLINE screen's.
    Back,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// The hub: server list on the left, the selected server's panel
    /// (QUICK MATCH, RANKED, ROOMS, LEADERBOARD) on the right.
    Servers,
    /// The hub with the ADD SERVER dialog over it.
    AddServer,
    Lobby,
    Create,
    Join,
    Room,
    Queue,
    Board,
    /// Typing the peer's address for a direct (LAN / IP) match.
    Direct,
    /// Meeting somebody by code, without a server ([`crate::invite`]).
    Invite,
    /// Bring-your-own-character matchup before a match.
    Matchup,
    /// Opening a match to watch: its stream and its files.
    Watch,
    /// REPLAYS: share the last match by code, watch one by code.
    Replays,
    /// HISTORY: our matches, kept on this device.
    History,
    /// PROFILE: the account on every server (list) and the selected
    /// server's account or form (panel).
    Profile,
    /// An arena's door: its account form ([`arena`]).
    Door,
    /// Inside an arena.
    Arena,
    /// The player's card being made, in an arena.
    Card,
    /// Its challenges and prizes.
    Quests,
    /// The code that brings a password back.
    Secret,
}

/// A short message in the corner: errors in plain words (RETRY / DISMISS)
/// and notices. It never covers the buttons.
#[derive(Clone, Debug)]
struct Toast {
    title: String,
    body: String,
    /// Action RETRY fires (none: DISMISS only).
    retry: Option<String>,
    error: bool,
    /// Tick it appeared (it fades on its own after a while).
    at: u32,
}

/// A centred dialog that keeps the focus: another version, REMOVE SERVER,
/// ADD SERVER.
#[derive(Clone, Debug, Default)]
struct Dialog {
    kicker: String,
    title: String,
    body: String,
    /// Technical details behind DETAILS (API numbers).
    details: String,
    show_details: bool,
    /// (label, action) of the main button and the other one.
    primary: (String, String),
    secondary: Option<(String, String)>,
    /// ADD SERVER: an address box.
    input: bool,
}

/// Keys that act on a screen without moving the focus. Each action takes
/// the first of its keys that no player binding uses, so the hints always
/// name a key that works.
const HOTKEYS: &[(&str, &[&str])] = &[
    ("profile", &["p", "f"]),
    ("lan", &["d", "n", "h"]),
    ("create", &["c", "n"]),
    ("watch", &["w", "v"]),
    ("kick", &["k", "x"]),
    ("copy", &["c", "y"]),
    ("retry", &["r", "t"]),
];

/// Ticks without a press that end [`AfterFight`], and how long it can last.
const CALM: u32 = 45;
const CALM_MAX: u32 = 600;

/// Back from a fight with a button still being hit: the presses meant for
/// the fight do nothing here until the room is on screen and the hands rest.
#[derive(Debug, Default)]
struct AfterFight {
    calm: u32,
    ticks: u32,
}

impl AfterFight {
    /// One tick; false once over (its press counts).
    fn holds(&mut self, pressed: bool, loading: bool) -> bool {
        self.ticks += 1;
        self.calm = if pressed || loading { 0 } else { self.calm + 1 };
        self.calm < CALM && self.ticks < CALM_MAX
    }
}

/// The menu after a room's match: REMATCH, CHANGE FIGHTER, LEAVE THE FIGHT.
/// It lies over the room, which goes on being asked how it is.
#[derive(Clone, Debug, Default)]
struct After {
    /// Rounds won: ours, the opponent's.
    score: [u32; 2],
    /// `None`: a draw.
    won: Option<bool>,
}

/// What we asked for the next match of the room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Again {
    /// The same fighter: picked at once, and confirmed too when the opponent
    /// also brings what they had.
    Same,
    /// The pick opens.
    Change,
}

/// The match just played, for [`After`]: set by the shell, taken by the
/// screen that comes back to the room.
static AFTER: Mutex<Option<After>> = Mutex::new(None);

/// Fingerprints (P1, P2, stage) of the last match played.
static LAST_SET: Mutex<Option<[String; 3]>> = Mutex::new(None);

/// The fingerprints of a matchup, once everything is picked.
fn picked_set(v: &rugen_net::online::MatchupView) -> Option<[String; 3]> {
    let side = |i: usize| {
        v.fighters[i].as_ref()?;
        let fps: Vec<&str> = v.team(i).map(|d| d.fingerprint.as_str()).collect();
        Some(fps.join("+"))
    };
    // a mirror match: P2 fights with P1's
    let p1 = side(0)?;
    let p2 = side(1).or_else(|| v.mirror.then(|| p1.clone()))?;
    Some([p1, p2, v.stage.as_ref()?.decl.fingerprint.clone()])
}

/// A match we played is over: the room asks what comes next.
pub fn fight_over(m: &OnlineMatch, winner: Option<usize>, wins: [u32; 2]) {
    let me = m.stands().min(1);
    if let Ok(mut a) = AFTER.lock() {
        *a = (!m.spectator).then(|| After {
            score: [wins[me], wins[1 - me]],
            won: winner.map(|w| w == me),
        });
    }
}

/// Ticks a notice / an error toast stays up.
/// Longest text the ADD SERVER box takes (a whole message).
const ADDR_TEXT: usize = 400;
const TOAST_INFO: u32 = 240;
const TOAST_ERROR: u32 = 900;

/// What the account form does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AcctForm {
    Create,
    Login,
    /// Give this device's anonymous account a username and password.
    Claim,
    Password,
}

impl AcctForm {
    fn title(self) -> &'static str {
        match self {
            Self::Create => t("profile.create_account"),
            Self::Login => t("profile.log_in"),
            Self::Claim => t("profile.claim_this_account"),
            Self::Password => t("online.change_password"),
        }
    }
}

/// Why the account form cannot be sent yet (checked again by the server).
/// `again` is the new password typed a second time.
fn form_error(
    kind: AcctForm,
    user: &str,
    pass: &str,
    new: &str,
    again: &str,
) -> Option<&'static str> {
    use rugen_proto::account::{password_error, username_error};
    match kind {
        AcctForm::Login if user.is_empty() || pass.is_empty() => {
            Some(t("profile.type_your_username_and_password"))
        }
        AcctForm::Login => None,
        AcctForm::Create | AcctForm::Claim => username_error(user)
            .or_else(|| password_error(pass))
            .or_else(|| (again != pass).then_some(t("profile.the_two_passwords_differ"))),
        AcctForm::Password if pass.is_empty() => Some(t("profile.type_your_current_password")),
        AcctForm::Password => password_error(new)
            .or_else(|| (again != new).then_some(t("profile.the_two_passwords_differ"))),
    }
}

/// What we know about this device's account on one server.
#[derive(Clone, Debug, Default)]
struct AcctView {
    checking: bool,
    info: Option<AccountInfo>,
    /// The server has no named accounts (older server): anonymous only.
    unsupported: bool,
    error: String,
}

/// The account on a server, as the PROFILE page shows it.
#[derive(Clone, Debug, PartialEq)]
enum AcctState {
    /// No key on this device.
    None,
    Checking,
    /// A key without a username (claimable).
    Anonymous,
    /// Logged in as this username.
    Named(String),
}

/// Keep a session's key (and username) for `server`. The password never
/// reaches the profile.
fn remember_session(profile: &mut Profile, server: &str, s: &Session) {
    profile
        .online_accounts
        .insert(server.to_string(), (s.id, s.key.clone()));
    if s.username.is_empty() {
        profile.online_names.remove(server);
    } else {
        profile
            .online_names
            .insert(server.to_string(), s.username.clone());
    }
}

/// Forget this device's account on `server` (logged out, or its key was
/// revoked), including the legacy single key when it belongs there.
fn forget_session(profile: &mut Profile, config: &Config, server: &str) {
    profile
        .online_accounts
        .retain(|k, _| !official::same_server(k, server));
    profile
        .online_names
        .retain(|k, _| !official::same_server(k, server));
    let legacy = if config.net.server.trim().is_empty() {
        official::server()
    } else {
        config.net.server.trim()
    };
    if official::same_server(server, legacy) {
        profile.online_key.clear();
        profile.online_id = 0;
    }
}

/// A name with the verified badge when it is a username.
fn badge_name(p: &ProfileInfo) -> String {
    let n = p.name.to_uppercase();
    if p.verified { format!("{n} ✓") } else { n }
}

enum Job {
    Register(Pending<Registered>),
    /// Account status of a server (PROFILE).
    Account(String, Pending<AccountInfo>),
    /// Account form sent to a server.
    Session(String, AcctForm, Pending<Session>),
    /// Log out (`true`: everywhere) on a server.
    Logout(String, bool, Pending<()>),
    /// PROFILE › LINK WEBSITE: a code for rugen.dev from server `addr`.
    LinkCode(String, Pending<rugen_proto::LinkCode>),
    /// A server row probed with that nonce.
    Info(
        usize,
        String,
        Pending<(ServerInfo, InfoExtra, u32, Option<SignedBlob>)>,
    ),
    /// Where the server kept at that address is now (address, its name), if
    /// it published it.
    Find(String, Pending<Option<(String, String)>>),
    /// The official truth feed (from the official server or a mirror).
    Truth(Pending<SignedBlob>),
    /// Our last result again (signed once the opponent reported).
    Result(Pending<ResultAck>),
    Me(Pending<ProfileInfo>),
    /// The lobby: public rooms and the live matches outside rooms.
    Rooms(Pending<(Vec<RoomSummary>, Vec<rugen_proto::stream::LiveMatch>)>),
    /// Sharing the last match (REPLAYS).
    Share(Pending<rugen_proto::stream::SharedReplay>),
    /// A shared replay by code.
    Fetch(String, Pending<rugen_proto::stream::Chunk>),
    /// Creating or joining a room.
    Room(Pending<RoomInfo>),
    /// How the room is now: a failure is not the end of it.
    RoomPoll(Pending<(RoomInfo, RoomExtra)>),
    /// REMATCH / KICK: a failure leaves us in the room.
    RoomAsk(Pending<RoomInfo>),
    /// The host's new options for the room.
    RoomSave(Pending<RoomInfo>),
    /// My card, read.
    Card(Pending<CardInfo>),
    Progress(Pending<Progress>),
    /// A recovery code.
    Code(Pending<String>),
    /// ... and kept (as it was before).
    CardKept(Pending<()>, Card),
    Meeting(u64, Pending<[CardInfo; 2]>),
    /// ... and the pictures on them.
    Faces(u64, Pending<cardphoto::Faces>),
    /// The picture on my card: its server and name there.
    Photo((String, String), Pending<Option<MemImage>>),
    PhotoOpened(Pending<MemImage>),
    PhotoKept(String, Pending<String>),
    /// The search with that number ([`OnlineScreen::search`]).
    Queue(u32, Pending<(QueueStatus, bool)>),
    Board(Pending<Leaderboard>),
    /// The arena card's picture.
    /// The card's fighter: id, name, picture.
    Cover(Pending<(String, String, Option<MemImage>)>),
    Done(Pending<()>),
}

/// Keys (hex) servers proved this session, by address: coming back from a
/// match goes on before the server is probed again.
static PROVEN: Mutex<std::collections::BTreeMap<String, String>> =
    Mutex::new(std::collections::BTreeMap::new());

/// Another device with this account took our place in the queue: the server
/// keeps one entry per account, and its waiting time started over.
fn queue_taken(before: Option<&QueueStatus>, now: &QueueStatus) -> bool {
    before.is_some_and(|b| b.queued && now.queued && now.waiting_secs < b.waiting_secs)
}

/// What the key a server proved says about its address.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Identity {
    /// Nothing against it: the key kept for this address, or a new server.
    Fine,
    /// The address is new, and the key is the one of the server kept there.
    MovedFrom(String),
    /// The address answered with another key than the one kept for it, or
    /// proved none: the account kept here belongs to another server.
    Stranger,
}

/// Judge the community server at `addr`, which proved to hold `proven`.
/// `listed` tells whether an address is in the server list.
fn identity_of(
    profile: &Profile,
    config: &Config,
    addr: &str,
    proven: Option<&str>,
    listed: &dyn Fn(&str) -> bool,
) -> Identity {
    if let Some(kept) = profile.online_keys.get(addr) {
        return if proven == Some(kept) {
            Identity::Fine
        } else {
            Identity::Stranger
        };
    }
    let has_account = |a: &str| !account_for(profile, config, a).1.is_empty();
    let Some(key) = proven.filter(|_| !has_account(addr)) else {
        return Identity::Fine;
    };
    let mut others: Vec<&String> = profile
        .online_keys
        .iter()
        .filter(|(a, k)| *k == key && !official::same_server(a, addr))
        .map(|(a, _)| a)
        .filter(|a| has_account(a) || listed(a))
        .collect();
    others.sort_by_key(|a| (!has_account(a), !listed(a)));
    others
        .first()
        .map_or(Identity::Fine, |a| Identity::MovedFrom(a.to_string()))
}

/// Where the profile keeps what belonged to `addr` once another server
/// answers there: found again by its key if the old one shows up elsewhere.
fn set_aside(profile: &mut Profile, addr: &str) {
    if let Some(key) = profile.online_keys.get(addr).cloned() {
        profile.move_server(addr, &format!("key:{key}"));
    }
}

/// Why a server cannot be used by this game: too old for .rgc (API 4
/// only), or newer than this game, as (row tag, one line). `None` when it
/// serves this API, which includes transition servers serving 0.5 players
/// too (`api_min`).
fn version_problem(info: &ServerInfo) -> Option<(String, String)> {
    let mine = rugen_proto::API_VERSION;
    if info.serves(mine) {
        return None;
    }
    let me = rugen_proto::release_of(mine).to_uppercase();
    Some(if info.api < mine {
        (
            tf(
                "online.needs_version",
                &[("version", &rugen_proto::release_of(info.api).to_uppercase())],
            ),
            tf("online.older_version_cant_play_from", &[("me", &me)]),
        )
    } else {
        (
            t("online.newer").into(),
            t("online.newer_version_update_rugen_to_play").into(),
        )
    })
}

/// Why a lobby room cannot be joined by this game (its host runs another
/// version), `None` when it can.
fn room_error(room: &RoomSummary) -> Option<String> {
    let mine = rugen_proto::API_VERSION;
    if room.joinable_by(mine) {
        None
    } else if room.api < mine {
        Some(tf(
            "online.hosts_runs_an_older_rugen",
            &[("version", &rugen_proto::release_of(room.api))],
        ))
    } else {
        Some(tf(
            "online.hosts_runs_a_newer_rugen",
            &[("version", &rugen_proto::release_of(room.api))],
        ))
    }
}

/// A match being opened for watching.
struct Watching {
    match_id: u64,
    feed: crate::watch::Feed,
    prep: Option<crate::watch::Prep>,
    /// The room it is played in (the screen comes back there).
    room: Option<String>,
    error: Option<String>,
}

/// One row of the server list.
#[derive(Clone, Debug, Default)]
struct ServerRow {
    addr: String,
    /// The built-in official entry (pinned, cannot be removed).
    official: bool,
    /// Its name in the list every player gets ([`crate::publiclist`]): it
    /// cannot be removed, and its address is on no screen.
    public: Option<String>,
    info: Option<ServerInfo>,
    ping: Option<u32>,
    error: bool,
    /// Who the server proved to be (identity nonce).
    trust: Trust,
    nonce: String,
    /// The key (hex) it proved to hold; never the official server's.
    proven: Option<String>,
    /// The colour its host chose, as `#rrggbb`.
    color: Option<&'static str>,
    /// Its brackets can be completed with bots.
    bots: bool,
    /// It gives codes for forgotten passwords.
    recovery: bool,
    /// Its rooms hold any number of people and fights, and teams.
    open_rooms: bool,
    /// Players a 3D arena holds there (0: none are played).
    arenas: usize,
    /// The mechanics its host turned on (none: the official rules).
    fight: FightRules,
}

/// The official server's colour. No other server can wear it: hosts choose
/// among the names [`server_color`] knows, and none of them is red.
const OFFICIAL_COLOR: &str = "#c8101a";

/// A server colour by the name the server gives.
fn server_color(name: &str) -> Option<&'static str> {
    Some(match name {
        "blue" => "#2f6fde",
        "cyan" => "#1fa3b8",
        "green" => "#2e9e5b",
        "yellow" => "#e0b020",
        "purple" => "#8a4fd0",
        "pink" => "#e07ac0",
        "brown" => "#8c6239",
        "gray" => "#7a7f87",
        _ => return None,
    })
}

/// The create-room form.
#[derive(Clone, Debug)]
struct Form {
    name: String,
    password: String,
    public: bool,
    rules: Rules,
    spectators: u8,
    /// A tournament room: bracket size 8 or 16 (0 = 1 v 1).
    tournament: u8,
    /// Bots in a bracket's empty places: 0 none, 1 easy, 2 normal, 3 hard.
    bots: u8,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            name: String::new(),
            password: String::new(),
            public: true,
            rules: Rules::default(),
            spectators: 2,
            tournament: 0,
            bots: 0,
        }
    }
}

pub struct OnlineScreen {
    ui: Ui,
    motif: PathBuf,
    textures: HashMap<String, Cached>,
    /// A user theme's `ui/online.toml` that failed to reload (see `themes`).
    theme_error: Option<String>,
    window: (u32, u32),
    mouse_px: Option<(f32, f32)>,
    client: OnlineClient,
    presence: Option<Presence>,
    lib: Library,
    config: Config,
    profile: Profile,
    root: PathBuf,
    state: State,
    status: String,
    error: String,
    servers: Vec<ServerRow>,
    me: Option<ProfileInfo>,
    rooms: Vec<RoomSummary>,
    /// The theme draws arenas; we came in through one.
    arenas: bool,
    arena: bool,
    /// The arena's door says what to do without the password.
    forgot: bool,
    /// CREATE ROOM / JOIN BY CODE came from the arena: back goes there.
    from_arena: bool,
    /// My card here, and as the server has it.
    card: Card,
    card_kept: Card,
    /// Whether this server keeps cards (`None`: not known yet).
    card_here: Option<bool>,
    /// The page opens as soon as the card is here.
    card_open: bool,
    /// Level, challenges and prizes here (`None`: the server has none).
    progress: Option<Progress>,
    secret: secret::Secret,
    /// The cards of the match being prepared, with its id.
    meeting: Option<(u64, [CardInfo; 2])>,
    /// Our usual fighter going up while an opponent is looked for.
    warming: Option<std::sync::Arc<rugen_net::online::Transfer>>,
    faces: Option<(u64, cardphoto::Faces)>,
    photo: cardphoto::Photo,
    /// Which of the card's frames are on show.
    frame_page: usize,
    /// My card fills the arena's page.
    card_big: bool,
    /// The fighter on the arena's card.
    cover: Option<(String, String)>,
    /// Who we met most on the arena, and our wins in a row there.
    rival: (Option<crate::history::Rival>, u32),
    /// Live matches outside rooms (quick match, ranked), for WATCH.
    lives: Vec<rugen_proto::stream::LiveMatch>,
    /// Watching a match from the server's input log: fetching it, then the fight.
    watch: Option<Watching>,
    /// REPLAYS: the code typed under BY CODE.
    rp_typed: String,
    /// REPLAYS: the code the last match was shared under.
    rp_shared: Option<rugen_proto::stream::SharedReplay>,
    /// REPLAYS: the last thing that happened (saved, copied, an error).
    rp_note: String,
    room: Option<RoomInfo>,
    /// A drawn bracket: the zoom on (else the whole bracket).
    bk_zoom: bool,
    /// A finished bracket: the bracket on screen instead of the podium.
    bk_tree: bool,
    /// Ticket already used for a fight (so a stale poll does not restart it).
    used_ticket: Option<u32>,
    typed: String,
    password: String,
    form: Form,
    queue: Option<QueueStatus>,
    /// Number of the current search: answers of an earlier one are ignored.
    search: u32,
    ranked: bool,
    board: Option<Leaderboard>,
    /// LEADERBOARD: the finished season on display (`None`: the live one).
    board_season: Option<u32>,
    /// Seasons the board can step through: the live one, then the
    /// finished ones newest first (from the last board).
    board_seasons: Vec<u32>,
    /// LEADERBOARD on its FIGHTERS tab (per-fighter boards).
    board_fighters: bool,
    /// The fighter (fingerprint) whose board is shown (`None`: the most
    /// played one).
    board_fighter: Option<String>,
    jobs: Vec<Job>,
    tick: u32,
    /// Set when a match is about to start; the shell takes it.
    pub started: Option<OnlineMatch>,
    /// Direct match: our side (0 = host / 1P) and the typed peer address.
    direct_side: usize,
    addr: String,
    /// This machine's LAN address, for the other player to type.
    local_ip: String,
    /// Waiting for the other player of a direct match.
    lan: Option<crate::lan::Wait>,
    /// The note last drawn for it.
    lan_note: String,
    /// The pick of both fighters and the stage should open.
    want_lan_select: bool,
    /// The code being typed (PLAY BY CODE), the room as last shown, and
    /// since when the other player is out of a match that began.
    inv_typed: String,
    inv_seen: Option<(bool, rugen_net::invite::View)>,
    inv_left: Option<std::time::Instant>,
    pending_fight: Option<FightSetup>,
    /// A synced online match: VS screen, then the fight.
    pending_versus: Option<(FightSetup, [Portrait; 2])>,
    mx: Option<Mx>,
    /// The fighter pick screen should open (the shell parks this screen).
    want_select: bool,
    /// Card portraits (`mem:card_<fingerprint>`).
    mem: HashMap<String, MemImage>,
    /// Textures of pictures in `mem` that changed.
    stale: Vec<String>,
    auto: Option<OnlineAuto>,
    auto_joined: bool,
    /// Auto mode: leave the game (error, blocked) at this tick.
    auto_quit_at: Option<u32>,
    /// `--shot` pending: keep the matchup screen up once synced (it is the picture).
    pub hold_for_shot: bool,
    /// CONFIRM was visible last refresh (focus moves onto it when it appears).
    confirm_focused: bool,
    /// REMATCH was visible last refresh (same).
    rematch_focused: bool,
    /// Node to focus on the next tick (it appears with the next layout).
    pending_focus_key: Option<String>,
    /// ... and start typing in it (an input).
    pending_edit: bool,
    /// PROFILE: this device's account per server address.
    accounts: HashMap<String, AcctView>,
    /// The server (row) the account page and form act on.
    acct_server: usize,
    acct_form: AcctForm,
    acct_user: String,
    /// Typed passwords: only sent, never stored; cleared with the form.
    acct_pass: String,
    acct_new: String,
    acct_show: bool,
    acct_error: String,
    /// PROFILE was opened from the home menu (BACK returns there).
    profile_from_title: bool,
    /// The account page opened because a server needs an account: go on
    /// into that server once logged in.
    connect_after: bool,
    /// Password typed again (create / claim / change).
    acct_again: String,
    /// PROFILE › LINK WEBSITE is up (the code panel replaces the account).
    acct_link: bool,
    /// The website code shown (and when it arrived: the countdown).
    link_code: Option<(rugen_proto::LinkCode, std::time::Instant)>,
    link_error: String,
    /// Hub: the selected server row (the panel on the right shows it).
    sel: usize,
    /// Hub action waiting for the connection (`quick`, `ranked`, `lobby`, `board`).
    pending_action: Option<String>,
    /// Servers whose consent dialog got NOT NOW this session (not asked
    /// again until the game restarts).
    consent_declined: std::collections::HashSet<String>,
    /// PREPARE FOR ONLINE ([`crate::fitting`]).
    fitting: crate::fitting::Fitting,
    /// Connect to this server once its probe answered.
    after_probe: Option<String>,
    /// Addresses the "same server?" question already came up for.
    asked_moved: std::collections::HashSet<String>,
    /// A `rugen://server/` link waiting for the player's yes: the address
    /// and the room.
    link: Option<(String, Option<String>)>,
    /// The consent dialog was opened from PROFILE's ONLINE CONSENT row:
    /// answering it stays on the page instead of connecting.
    consent_from_profile: bool,
    toast: Option<Toast>,
    dialog: Option<Dialog>,
    /// Hotkey per action (see [`HOTKEYS`]); missing when every key is bound.
    keys: HashMap<&'static str, String>,
    /// JOIN BY CODE: the last typed character can never be in a code.
    code_bad: Option<char>,
    /// A room that asked for its password (it may not be in the lobby).
    locked_room: String,
    /// Back from a match, before that room answered: its code.
    returning: Option<String>,
    after_fight: Option<AfterFight>,
    after: Option<After>,
    /// The menu had buttons to press last refresh (it takes the focus).
    after_ready: bool,
    again: Option<Again>,
    /// A tap or click since the last tick, while `after_fight` lasts.
    tapped: bool,
    /// The player moved to a button of the matchup page.
    mx_aimed: bool,
    /// CHANGE FIGHTER was visible last refresh.
    change_focused: bool,
    /// The tick the room stopped answering at.
    room_lost: Option<u32>,
    /// Accounts of this room that asked for a rematch.
    rematch: Vec<u64>,
    /// The server lets us change this room.
    can_edit: bool,
    /// The bots of this room's bracket.
    bots: Option<RoomBots>,
    /// The fight against a bot we are choosing our fighter for.
    bot_pick: Option<BotPair>,
    /// The copies for that fight, being made.
    bot_prep: Option<(BotPair, Pending<[PathBuf; 2]>)>,
    /// The fight against a bot of ours last announced.
    bot_told: Option<crate::botfight::Place>,
    /// The fight against a bot that begins (the shell takes it).
    pub bot_started: Option<crate::botfight::BotFight>,
    /// When the new address of an unreachable server was last looked for.
    sought: std::collections::BTreeMap<String, u32>,
    /// HISTORY: only the selected server's matches, and what is shown.
    hist_here: bool,
    hist: Value,
    /// The server keeps a room after a quick match.
    quick_rooms: bool,
    /// The room whose options the CREATE screen shows, while we are in it.
    editing: Option<String>,
    /// Something worth a sound happened since the last tick.
    chime: bool,
    /// The system clipboard works (COPY CODE, paste).
    clipboard: bool,
}

/// Account (id, key) for `server`; the legacy single key belongs to `[net] server`.
fn account_for(profile: &Profile, config: &Config, server: &str) -> (u64, String) {
    if let Some((id, key)) = profile.online_accounts.get(server) {
        return (*id, key.clone());
    }
    let legacy = if config.net.server.trim().is_empty() {
        official::server()
    } else {
        config.net.server.trim()
    };
    if official::same_server(server, legacy) && !profile.online_key.is_empty() {
        return (profile.online_id, profile.online_key.clone());
    }
    (0, String::new())
}

/// The `[net]` fighters and stage on this machine, prepared.
fn net_char(lib: &Library, id: &str) -> Option<PathBuf> {
    let e = lib.find_char(id.trim())?;
    let (d, m) = lib.prepare_char(&e).ok()?;
    Some(m.def_path(&d))
}

fn net_files(lib: &Library, n: &crate::config::Net) -> Option<crate::lan::Files> {
    let char = |id: &str| net_char(lib, id);
    let stage = lib
        .stages()
        .into_iter()
        .find(|e| e.id.eq_ignore_ascii_case(n.stage.trim()))
        .and_then(|e| lib.prepare_stage(&e).ok())
        .map(|(d, m)| m.def_path(&d))
        .or_else(|| lib.default_stage())?;
    Some([char(&n.p1)?, char(&n.p2)?, stage])
}

/// The consent dialog's text for a server keeping fighters `days` days.
fn consent_text(days: u32) -> String {
    tf(
        "online.consent_text",
        &[("kept", &tn(days as usize, "common.day", "common.days"))],
    )
}

/// Unix time now (seconds).
fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// "TODAY", "YESTERDAY", "11 OCT" (UTC).
fn when_text(at: u64, now: u64) -> String {
    let day = |t: u64| t / 86_400;
    match day(now).saturating_sub(day(at)) {
        0 => t("common.today").into(),
        1 => t("common.yesterday").into(),
        _ => {
            // civil date from days since 1970 (Howard Hinnant's algorithm)
            let z = day(at) as i64 + 719_468;
            let era = z.div_euclid(146_097);
            let doe = z - era * 146_097;
            let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let d = doy - (153 * mp + 2) / 5 + 1;
            let m = if mp < 10 { mp + 3 } else { mp - 9 };
            const MONTHS: [&str; 12] = [
                "common.jan",
                "common.feb",
                "common.mar",
                "common.apr",
                "common.may",
                "common.jun",
                "common.jul",
                "common.aug",
                "common.sep",
                "common.oct",
                "common.nov",
                "common.dec",
            ];
            format!("{d} {}", t(MONTHS[(m - 1) as usize]))
        }
    }
}

fn ping_text(ms: Option<u32>) -> String {
    match ms {
        Some(ms) => format!("{ms} MS"),
        None => "—".into(),
    }
}

/// The hotkey of each [`HOTKEYS`] action: its first key no player binding uses.
fn hotkeys(config: &Config) -> HashMap<&'static str, String> {
    let bound: Vec<String> = [&config.input.p1, &config.input.p2]
        .iter()
        .flat_map(|k| k.names())
        .map(|k| k.trim().to_lowercase())
        .collect();
    HOTKEYS
        .iter()
        .filter_map(|(action, keys)| {
            keys.iter()
                .find(|k| !bound.iter().any(|b| b == *k))
                .map(|k| (*action, (*k).to_string()))
        })
        .collect()
}

/// At most `max` characters, ending in `...` when cut (for labels the
/// layout places next to a tag).
fn fit(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        return s.to_string();
    }
    let head: String = s.chars().take(max.saturating_sub(3)).collect();
    format!("{}...", head.trim_end())
}

/// Ticks between two searches for the new address of the same server.
const SEEK_TICKS: u32 = 30 * 60;

/// Where the server with that key, unreachable at `old`, answers now: the
/// address it published, once the server there proved the same key.
fn find_server(old: &str, key: &str) -> Option<(String, String)> {
    let new = crate::serveraddr::tidy(&rugen_net::beacon::find(key)?)?;
    if official::same_server(&new, old) || official::is_official_addr(&new) {
        return None;
    }
    let nonce = official::nonce();
    let c = OnlineClient::new(&new, None);
    let id = c.identity(&nonce).ok();
    if official::proven_key(id.as_ref(), &nonce).as_deref() != Some(key) {
        return None;
    }
    let name = c.info().ok()?.name;
    Some((new, name))
}

/// Matches HISTORY lists (the totals count all of them).
const HISTORY_ROWS: usize = 100;

/// What the password field of a locked room shows: left alone, it stays.
const KEPT_PASSWORD: &str = "********";

/// The room password after the field changed to `v`: the first key typed over
/// [`KEPT_PASSWORD`] starts a new one, erasing any of it removes the password.
fn typed_password(old: &str, v: &str) -> String {
    let v = if old == KEPT_PASSWORD && v != old {
        v.strip_prefix(old).unwrap_or(v.trim_matches('*'))
    } else {
        v
    };
    v.chars().take(32).collect()
}

/// What CREATE ROOM offers, in the order it shows it.
const FORM_ROUNDS: [u8; 3] = [1, 2, 3];
/// Seconds; 0 = no limit.
const FORM_TIMES: [u16; 3] = [60, 99, 0];
const FORM_SPECTATORS: [u8; 4] = [0, 2, 4, 6];
/// Bracket sizes; 0 = 1 v 1.
/// BOTS of the create form, and the words of a room's level.
fn bot_levels() -> [&'static str; 4] {
    [
        t("common.off"),
        t("online.bots_easy"),
        t("online.bots_normal"),
        t("online.bots_hard"),
    ]
}

const FORM_FORMATS: [u8; 3] = [0, 8, 16];

/// The option of `n` a CREATE ROOM row moves to from `cur`: `-` / `+` one
/// step, `next` one step around, a number that option (a tap on it).
fn form_choice(dir: &str, n: usize, cur: usize) -> usize {
    match dir {
        "-" => cur.saturating_sub(1),
        "+" => (cur + 1).min(n - 1),
        "next" => (cur + 1) % n,
        i => i.parse().ok().filter(|i| *i < n).unwrap_or(cur),
    }
}

/// Ticks a room may stay unreachable before we give it up: as long as the
/// server keeps a silent member.
const ROOM_PATIENCE: u32 = 45 * 60;

/// The opponent asked for a rematch and we (`me`) did not answer yet.
fn rematch_wanted(r: &RoomInfo, asks: &[u64], me: u64) -> bool {
    r.opponent.as_ref().is_some_and(|o| asks.contains(&o.id)) && !asks.contains(&me)
}

/// The newest Wugen Server, the Android app that hosts a player's own server.
const HOST_APP_APK: &str =
    "https://github.com/WanderlanLima/Wugen-Server/releases/download/apk/Wugen-Server.apk";

/// Bring Wugen Server to the front; false when this device has none (or one
/// too old to know the link).
fn open_host_app() -> bool {
    #[cfg(target_os = "android")]
    let opened = crate::android::open_url("wugenserver://open");
    #[cfg(not(target_os = "android"))]
    let opened = false;
    opened
}

/// The server itself said no (the room is gone, we are not in it), so asking
/// again is no use. A lost connection, or a tunnel's error page, passes.
pub fn room_refused(e: &OnlineError) -> bool {
    match e {
        OnlineError::Server(m) => !m.starts_with("http "),
        OnlineError::NoKey | OnlineError::NoServer => true,
        OnlineError::Io(_) | OnlineError::Http(_) | OnlineError::Decode(_) => false,
    }
}

/// An error as players read it: a short title and one plain sentence.
/// Raw OS / HTTP errors only reach the log.
fn plain_error(what: &str, server: &str, e: &str) -> (String, String) {
    let low = e.to_lowercase();
    let unreachable = [
        "refused",
        "os error",
        "timed out",
        "timeout",
        "unreachable",
        "dns",
        "lookup",
        "resolve",
        "connection",
        "network",
        "io:",
    ]
    .iter()
    .any(|k| low.contains(k));
    if unreachable {
        return (
            tf("online.cant_reach", &[("server", &server.to_uppercase())]),
            t("online.the_server_is_offline_or_wrong").into(),
        );
    }
    if low.starts_with("bad reply") {
        return (
            tf(
                "online.answered_strangely",
                &[("server", &server.to_uppercase())],
            ),
            t("online.it_sent_something_not_understood").into(),
        );
    }
    let msg = e
        .strip_prefix("server: ")
        .unwrap_or(e)
        .trim()
        .to_uppercase();
    if msg == "NO SUCH ROUTE" {
        return (
            tf("online.cant_do_that", &[("server", &server.to_uppercase())]),
            t("online.it_may_run_another_server_version").into(),
        );
    }
    if msg == "NO SUCH ROOM" {
        return (
            t("online.room_gone").into(),
            t("online.room_gone_body").into(),
        );
    }
    // a room of another game version: the server says so in English
    if let Some((_, rest)) = msg.split_once("HOST RUNS A")
        && let Some((theirs, _)) = rest.split_once('(').and_then(|(_, v)| v.split_once(')'))
    {
        return (
            t("online.other_version").into(),
            tf(
                "online.other_version_body",
                &[
                    ("theirs", &theirs),
                    ("mine", &rugen_sim::ONLINE_VERSION.to_uppercase()),
                ],
            ),
        );
    }
    let title = match what {
        "room" => t("online.couldnt_open_the_room"),
        "lobby" => t("online.couldnt_load_the_rooms"),
        "queue" => t("online.couldnt_join_the_queue"),
        "leaderboard" => t("online.couldnt_load_the_leaderboard"),
        "register" => t("online.couldnt_sign_in"),
        "match" | "matchup" => t("online.the_match_couldnt_start"),
        _ => t("online.something_went_wrong"),
    };
    let body = if msg.ends_with('.') || msg.ends_with('!') {
        msg
    } else {
        format!("{msg}.")
    };
    (title.into(), body)
}

/// Rules as the header tags of a room: rounds, timer, fighters, fighter size, mode.
fn rules_tags(r: &Rules) -> Vec<String> {
    vec![
        tn(r.rounds as usize, "online.round", "online.rounds"),
        if r.round_time == 0 {
            t("online.no_timer").into()
        } else {
            format!("{} S", r.round_time)
        },
        if r.chars == "mirror" {
            t("online.mirror").into()
        } else {
            t("online.free_pick").into()
        },
        tf("online.size_tag", &[("size", &room_size(r).label())]),
        match room_life(r) {
            Some(l) => tf("online.life_n", &[("life", &l)]),
            None => t("online.own_life").into(),
        },
        match (r.team(), r.arena()) {
            (Some((kind, n)), _) => format!("{} {n}", kind.to_uppercase()),
            (_, Some((kind, n))) => {
                let who = ARENA_SIZES.iter().find(|a| a.0 == n).map_or("", |a| a.1);
                format!("{} {who}", kind.to_uppercase())
            }
            _ => r.mode.to_uppercase(),
        },
    ]
}

/// `RUGEN_HARNESS_ROOM=turns2`: how a `--room new` plays; whoever has it set
/// challenges the host of an open room.
pub fn harness_room() -> Option<&'static str> {
    static V: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    V.get_or_init(|| std::env::var("RUGEN_HARNESS_ROOM").ok())
        .as_deref()
}

/// LIFE of a new room on the players' own servers (1000, as offline).
const ROOM_LIFE: u16 = 1000;

/// Who fights in a room's 3D arena, and how the form writes it.
const ARENA_SIZES: [(usize, &str); 2] = [(1, "1 X 1"), (2, "2 X CPU")];

/// The MODE of the form: single, turns, tag, arena, and the 3D arenas.
fn form_mode(r: &Rules) -> usize {
    match (r.team(), r.arena()) {
        (Some(("turns", _)), _) => 1,
        (Some(_), _) => 2,
        (_, Some(("free", _))) => 4,
        (_, Some(_)) => 5,
        _ => 3 * usize::from(r.mode == "arena"),
    }
}

/// The room's LIFE as the match simulates it (`None`: each fighter's own).
fn room_life(r: &Rules) -> Option<i32> {
    (r.life > 0).then(|| crate::config::clamp_life(i32::from(r.life)))
}

/// The room's FIGHTER SIZE (anything unknown counts as normal, like a missing field).
fn room_size(r: &Rules) -> FighterSize {
    FighterSize::parse(&r.fighter_size).unwrap_or_default()
}

impl OnlineScreen {
    pub fn load(motif: &Path, root: &Path, lib: &Library, config: &Config) -> anyhow::Result<Self> {
        let path = crate::uiscreen::motif_file(motif, "ui/online.toml")
            .unwrap_or_else(|| motif.join("ui/online.toml"));
        let text = std::fs::read_to_string(&path).with_context(|| path.display().to_string())?;
        let def = ScreenDef::parse_for(&text, crate::deck::screen_profile())
            .with_context(|| path.display().to_string())?;
        let profile = Profile::load(root);
        let mut s = Self {
            ui: Ui::new(def, Value::Null),
            motif: motif.to_path_buf(),
            textures: HashMap::new(),
            theme_error: None,
            window: (1280, 720),
            mouse_px: None,
            client: OnlineClient::new("", None),
            presence: None,
            lib: lib.clone(),
            config: config.clone(),
            profile,
            root: root.to_path_buf(),
            state: State::Servers,
            status: String::new(),
            error: String::new(),
            servers: config
                .net
                .server_list(official::server())
                .into_iter()
                .map(|e| ServerRow {
                    proven: PROVEN.lock().ok().and_then(|p| p.get(&e.addr).cloned()),
                    addr: e.addr,
                    official: e.official,
                    ..Default::default()
                })
                .collect(),
            me: None,
            rooms: Vec::new(),
            arenas: arena::drawn_by(&text),
            arena: false,
            forgot: false,
            from_arena: false,
            card: Card::default(),
            card_kept: Card::default(),
            card_here: None,
            card_open: false,
            progress: None,
            secret: Default::default(),
            meeting: None,
            warming: None,
            faces: None,
            photo: Default::default(),
            frame_page: 0,
            card_big: false,
            stale: Vec::new(),
            cover: None,
            rival: (None, 0),
            lives: Vec::new(),
            watch: None,
            rp_typed: String::new(),
            rp_shared: None,
            rp_note: String::new(),
            room: None,
            bk_zoom: true,
            bk_tree: false,
            used_ticket: None,
            typed: String::new(),
            password: String::new(),
            form: Form::default(),
            queue: None,
            search: 0,
            ranked: true,
            board: None,
            board_season: None,
            board_seasons: Vec::new(),
            board_fighters: false,
            board_fighter: None,
            jobs: Vec::new(),
            tick: 0,
            started: None,
            pending_fight: None,
            pending_versus: None,
            mx: None,
            want_select: false,
            mem: HashMap::new(),
            auto: None,
            auto_joined: false,
            auto_quit_at: None,
            hold_for_shot: false,
            confirm_focused: false,
            rematch_focused: false,
            pending_focus_key: None,
            pending_edit: false,
            accounts: HashMap::new(),
            acct_server: 0,
            acct_form: AcctForm::Create,
            acct_user: String::new(),
            acct_pass: String::new(),
            acct_new: String::new(),
            acct_show: false,
            acct_error: String::new(),
            profile_from_title: false,
            connect_after: false,
            acct_again: String::new(),
            acct_link: false,
            link_code: None,
            link_error: String::new(),
            sel: 0,
            pending_action: None,
            consent_declined: Default::default(),
            fitting: Default::default(),
            after_probe: None,
            asked_moved: Default::default(),
            link: None,
            consent_from_profile: false,
            toast: None,
            dialog: None,
            keys: hotkeys(config),
            code_bad: None,
            locked_room: String::new(),
            returning: None,
            after_fight: None,
            after: None,
            after_ready: false,
            again: None,
            tapped: false,
            mx_aimed: false,
            change_focused: false,
            room_lost: None,
            rematch: Vec::new(),
            can_edit: false,
            bots: None,
            bot_pick: None,
            bot_prep: None,
            bot_told: None,
            bot_started: None,
            sought: Default::default(),
            hist_here: false,
            hist: Value::Null,
            quick_rooms: false,
            editing: None,
            chime: false,
            clipboard: crate::clipboard::available(),
            direct_side: 0,
            lan: None,
            lan_note: String::new(),
            want_lan_select: false,
            inv_typed: String::new(),
            inv_seen: None,
            inv_left: None,
            addr: String::new(),
            local_ip: rugen_net::socket::lan_ip()
                .map(|ip| ip.to_string())
                .unwrap_or_else(|| t("online.your_ip").into()),
        };
        official::init(&lib.cache_dir());
        crate::offline_only::refresh(lib);
        // the owner may have registered another since the game was opened
        if let Some(c) = crate::catalog::get() {
            c.renew(crate::catalog::STALE);
        }
        s.list_public(crate::publiclist::all());
        s.probe_servers();
        s.fetch_truth(None);
        s.poll_last_result();
        // back from a match: straight into the same server (and room)
        let after = AFTER.lock().ok().and_then(|mut a| a.take());
        if let Some((client, id, room)) = RESUME.lock().ok().and_then(|mut r| r.take()) {
            if client.key.is_some() {
                // the same session: whatever it asked (consent, who the
                // server is) was answered before the match
                if !client.consent {
                    s.consent_declined.insert(client.server.clone());
                }
                s.open_session(client, id);
            } else {
                s.connect_now(&client.server);
            }
            if room.as_deref() == Some(RESUME_REPLAYS) {
                s.pending_action = Some("replays".into());
            } else if let Some(code) = room {
                s.state = State::Room;
                s.status = tf("online.room_n", &[("code", &code)]);
                s.returning = Some(code);
                s.after_fight = Some(AfterFight::default());
                s.after = after;
                s.poll_room();
            }
        }
        if s.arena_open() {
            s.arena = true;
            if s.state == State::Servers && s.pending_action.is_none() {
                s.enter_arena();
            }
        }
        if s.state == State::Servers {
            let default = s.config.net.default_index(official::server());
            s.sel = default.min(s.servers.len().saturating_sub(1));
            s.pending_focus_key = Some(format!("srv_list[{}].row", s.sel));
        }
        s.refresh();
        Ok(s)
    }

    /// Ask how our room is (also what keeps us in it).
    fn poll_room(&mut self) {
        let code = self.room.as_ref().map(|r| r.code.clone());
        if let Some(code) = code.or_else(|| self.returning.clone()) {
            let c = self.client.clone();
            self.jobs.push(Job::RoomPoll(Pending::spawn(move || {
                c.poll_room_extra(&code)
            })));
        }
    }

    /// Where the page has room for the fingers' BACK.
    pub fn touch_menu(&self) -> crate::touch::Menu {
        use crate::touch::Menu;
        match self.state {
            State::Lobby => Menu::Lobby,
            State::Matchup => Menu::Matchup,
            State::Room if self.room.as_ref().is_some_and(|r| r.tournament.is_some()) => {
                Menu::Bracket
            }
            _ => Menu::Other,
        }
    }

    /// Inside a room, on whichever of its screens.
    fn in_room(&self) -> bool {
        matches!(self.state, State::Room | State::Matchup)
            || (self.state == State::Create && self.editing.is_some())
    }

    /// The room did not answer: keep asking for a while, unless the server
    /// says there is nothing to come back to.
    fn room_poll_failed(&mut self, e: OnlineError) {
        if !self.in_room() {
            return;
        }
        if !room_refused(&e) {
            let since = *self.room_lost.get_or_insert(self.tick);
            if self.tick - since < ROOM_PATIENCE {
                log::info!("online: the room did not answer: {e}");
                self.status = t("online.room_reconnecting").into();
                return;
            }
        } else if self.quick_room() {
            // the opponent left first, or its game keeps no room
            self.leave_quick_room(self.room.is_some());
            return;
        } else if e.to_string().ends_with("not in this room")
            && let Some(code) = self.returning.take()
        {
            // the server dropped us while the match ended: the seat may be free
            log::info!("online: joining room {code} again");
            self.password = ROOM_PASSWORD.lock().map_or(String::new(), |p| p.clone());
            self.join(code, false);
            return;
        }
        self.returning = None;
        self.room_lost = None;
        self.rematch.clear();
        self.fail("room", e);
    }

    /// The room we are in (or coming back to) followed a quick match.
    fn quick_room(&self) -> bool {
        let code = self.room.as_ref().map(|r| &r.code);
        code.or(self.returning.as_ref())
            .is_some_and(|c| QUICK_ROOM.lock().is_ok_and(|q| *q == *c))
    }

    /// Nobody to play again with: back to the server's page.
    fn leave_quick_room(&mut self, opponent_left: bool) {
        self.room = None;
        self.returning = None;
        self.room_lost = None;
        self.editing = None;
        self.rematch.clear();
        self.status.clear();
        self.open_hub();
        if opponent_left {
            self.notice(
                t("online.your_opponent_left"),
                t("online.look_for_another_in_quick_match"),
            );
        }
    }

    /// Download the official truth feed (blocklist + ratings): from the
    /// official server, or the mirror of `via` (a community server).
    fn fetch_truth(&mut self, via: Option<&str>) {
        let c = OnlineClient::new(via.unwrap_or(official::server()), None);
        let mirror = via.is_some();
        self.jobs.push(Job::Truth(Pending::spawn(move || {
            if mirror {
                c.official_mirror()
            } else {
                c.truth()
            }
        })));
    }

    /// The last result is still waiting for the opponent's report: ask again.
    fn poll_last_result(&mut self) {
        let Some((server, id)) = LAST_RESULT.lock().ok().and_then(|l| {
            l.as_ref()
                .filter(|r| {
                    r.ack
                        .as_ref()
                        .is_none_or(|a| a.signed.is_none() && !a.disputed)
                })
                .map(|r| (r.server.clone(), r.match_id))
        }) else {
            return;
        };
        let (_, key) = self.key_to_send(&server);
        if key.is_empty() {
            return;
        }
        let c = OnlineClient::new(&server, Some(key));
        self.jobs
            .push(Job::Result(Pending::spawn(move || c.match_result(id))));
    }

    /// What we know about a server's operator.
    fn trust_of(&self, addr: &str) -> Trust {
        self.servers
            .iter()
            .find(|r| official::same_server(&r.addr, addr))
            .map(|r| r.trust.clone())
            .unwrap_or_default()
    }

    /// Ranking scope of the connected server: the official one ranks
    /// everybody, a community server only its own players.
    fn scope(&self) -> &'static str {
        match self.trust_of(&self.client.server) {
            Trust::Official => t("leaderboard.global_ranking"),
            Trust::Impostor => t("leaderboard.unverified_server"),
            _ => t("leaderboard.this_server_only"),
        }
    }

    /// The last result line (signature stamp included).
    fn last_result_line(&self) -> String {
        let Ok(l) = LAST_RESULT.lock() else {
            return String::new();
        };
        let Some(r) = l.as_ref() else {
            return String::new();
        };
        let what = if r.ranked {
            t("online.ranked")
        } else {
            t("online.match")
        };
        let outcome = match (r.won, r.ending) {
            (true, Some(rugen_proto::Ending::Disconnect)) => t("online.win_opponent_disconnected"),
            (true, Some(_)) => t("online.win_opponent_fled"),
            (false, Some(_)) => t("online.loss_you_fled"),
            (true, None) => t("common.win"),
            (false, None) => t("online.loss"),
        };
        let args: &[(&str, &dyn std::fmt::Display)] = &[("what", &what), ("outcome", &outcome)];
        match &r.ack {
            None => tf("online.last_result_reporting", args),
            Some(a) if a.disputed => tf("online.last_result_disputed", args),
            Some(a) if a.signed.is_none() && a.delta.is_none() => {
                tf("online.last_result_waiting_for_report", args)
            }
            Some(a) => {
                let stamp = official::result_stamp(a, r.match_id, r.me);
                let rating = match (r.ranked, a.rating, a.delta) {
                    (true, Some(rt), Some(d)) => format!(" {d:+} -> {rt}"),
                    _ => String::new(),
                };
                tf(
                    "online.last_result_stamped",
                    &[
                        ("what", &what),
                        ("outcome", &outcome),
                        ("rating", &rating),
                        ("stamp", &stamp.label(t("online.result"))),
                    ],
                )
            }
        }
    }

    /// `rugen play --server`: connect straight to `auto.server` and drive the flow.
    pub fn load_auto(
        motif: &Path,
        root: &Path,
        lib: &Library,
        config: &Config,
        auto: OnlineAuto,
    ) -> anyhow::Result<Self> {
        if let Ok(mut r) = RESUME.lock() {
            *r = None;
        }
        let mut s = Self::load(motif, root, lib, config)?;
        s.jobs.clear();
        let server = auto.server.clone();
        // still learn who runs the server (OFFICIAL / COMMUNITY labels)
        if !s
            .servers
            .iter()
            .any(|r| official::same_server(&r.addr, &server))
        {
            s.servers.push(ServerRow {
                addr: server.clone(),
                official: official::is_official_addr(&server),
                ..Default::default()
            });
        }
        s.probe_servers();
        s.fetch_truth(None);
        s.auto = Some(auto);
        s.connect(&server);
        s.refresh();
        Ok(s)
    }

    /// PROFILE straight from the home menu.
    pub fn load_profile(
        motif: &Path,
        root: &Path,
        lib: &Library,
        config: &Config,
    ) -> anyhow::Result<Self> {
        if let Ok(mut r) = RESUME.lock() {
            *r = None;
        }
        let mut s = Self::load(motif, root, lib, config)?;
        s.profile_from_title = true;
        s.open_profile();
        s.refresh();
        Ok(s)
    }

    /// A `rugen://watch/<code>` link: into the official server, then the
    /// room as a spectator (its consent and account steps as usual; a room
    /// that is gone leaves the player in the lobby with the reason).
    pub fn load_watch(
        motif: &Path,
        root: &Path,
        lib: &Library,
        config: &Config,
        code: &str,
    ) -> anyhow::Result<Self> {
        if let Ok(mut r) = RESUME.lock() {
            *r = None;
        }
        let mut s = Self::load(motif, root, lib, config)?;
        let server = official::server().to_string();
        if let Some(i) = s.servers.iter().position(|r| r.official) {
            s.sel = i;
        }
        log::info!("online: link: watch room {code} on {server}");
        s.pending_action = Some(format!("watch:{}", rugen_proto::room_code::normalize(code)));
        s.connect(&server);
        s.refresh();
        Ok(s)
    }

    /// A `rugen://server/<host>[/room/<code>]` link: show the address and
    /// ask. Nothing is added to the list or contacted before the yes.
    pub fn load_server(
        motif: &Path,
        root: &Path,
        lib: &Library,
        config: &Config,
        host: &str,
        room: Option<String>,
    ) -> anyhow::Result<Self> {
        if let Ok(mut r) = RESUME.lock() {
            *r = None;
        }
        let mut s = Self::load(motif, root, lib, config)?;
        let addr = format!("https://{host}");
        let shown = addr.to_uppercase();
        s.dialog = Some(Dialog {
            kicker: t("online.link_kicker").into(),
            title: t("online.link_title").into(),
            body: match &room {
                Some(code) => tf("online.link_body_room", &[("addr", &shown), ("code", code)]),
                None => tf("online.link_body", &[("addr", &shown)]),
            },
            primary: (t("online.link_yes").into(), "link:yes".into()),
            secondary: Some((t("online.cancel").into(), "dialog:close".into())),
            ..Default::default()
        });
        s.link = Some((addr, room));
        s.refresh();
        Ok(s)
    }

    /// Put the servers every player sees in the list, each where we last knew
    /// it; true when there are new ones. They go last, so that no row changes
    /// its place.
    fn list_public(&mut self, list: Vec<crate::publiclist::Public>) -> bool {
        let mut new = false;
        for p in list {
            if official::key().is_some_and(|k| k.hex() == p.key) {
                continue;
            }
            let keys = &mut self.profile.online_keys;
            let listed = |r: &&mut ServerRow| keys.get(&r.addr) == Some(&p.key);
            if let Some(r) = self.servers.iter_mut().find(listed) {
                r.public = Some(p.name);
                continue;
            }
            let addr = keys
                .iter()
                .find(|(_, k)| **k == p.key)
                .map_or_else(|| p.nowhere(), |(a, _)| a.clone());
            // by it the address is searched for
            keys.insert(addr.clone(), p.key);
            self.servers.push(ServerRow {
                proven: PROVEN.lock().ok().and_then(|p| p.get(&addr).cloned()),
                addr,
                public: Some(p.name),
                ..Default::default()
            });
            new = true;
        }
        new
    }

    /// The server at `addr` as the screens call it: by its address, but for
    /// one every player sees.
    fn server_label(&self, addr: &str) -> String {
        let row = self.servers.iter().find(|r| r.addr == addr);
        row.and_then(|r| r.public.clone())
            .unwrap_or_else(|| addr.to_string())
    }

    /// The list row of `addr`, added (and saved) when it is new.
    fn list_server(&mut self, addr: &str) -> usize {
        if let Some(i) = self
            .servers
            .iter()
            .position(|r| official::same_server(&r.addr, addr))
        {
            return i;
        }
        self.servers.push(ServerRow {
            addr: addr.to_string(),
            official: false,
            ..Default::default()
        });
        self.config.net.servers.push(addr.to_string());
        self.save_config();
        self.servers.len() - 1
    }

    // ---- who a server is (its key, whatever its address)

    /// What the key of the server at `addr` says (official: always fine).
    fn identity(&self, addr: &str) -> Identity {
        let row = self.servers.iter().find(|r| r.addr == addr);
        if row.is_some_and(|r| r.official) || official::is_official_addr(addr) {
            return Identity::Fine;
        }
        identity_of(
            &self.profile,
            &self.config,
            addr,
            row.and_then(|r| r.proven.as_deref()),
            &|a| {
                self.servers
                    .iter()
                    .any(|r| official::same_server(&r.addr, a))
            },
        )
    }

    /// The account to send to `addr`: none while the server there has not
    /// proved to be the one the account belongs to.
    fn key_to_send(&self, addr: &str) -> (u64, String) {
        if self.identity(addr) == Identity::Stranger {
            return (0, String::new());
        }
        account_for(&self.profile, &self.config, addr)
    }

    /// Keep the key the server at `addr` proved.
    fn keep_server_key(&mut self, addr: &str) {
        let Some(key) = self
            .servers
            .iter()
            .find(|r| r.addr == addr && !r.official)
            .and_then(|r| r.proven.clone())
        else {
            return;
        };
        if self.profile.online_keys.get(addr) != Some(&key) {
            self.profile.online_keys.insert(addr.to_string(), key);
            self.profile.save(&self.root);
        }
    }

    /// The question a server's key raises before we use its address.
    fn identity_dialog(&self, addr: &str) -> Option<Dialog> {
        let i = self.servers.iter().position(|r| r.addr == addr)?;
        let name = fit(&self.row_name(i), 22);
        let shown = self.server_label(addr).to_uppercase();
        match self.identity(addr) {
            Identity::Fine => None,
            Identity::MovedFrom(old) => {
                let account = !account_for(&self.profile, &self.config, &old).1.is_empty();
                let user = self
                    .profile
                    .online_names
                    .get(&old)
                    .unwrap_or(&self.profile.name)
                    .to_uppercase();
                Some(Dialog {
                    kicker: t("online.moved_kicker").into(),
                    title: if account {
                        tf("online.moved_title", &[("server", &name), ("name", &user)])
                    } else {
                        tf("online.moved_title_list", &[("server", &name)])
                    },
                    body: tf("online.moved_body", &[("addr", &shown)]),
                    primary: (
                        if account {
                            t("online.moved_yes")
                        } else {
                            t("online.moved_yes_list")
                        }
                        .into(),
                        format!("moved:yes:{addr}"),
                    ),
                    secondary: Some((t("online.moved_no").into(), format!("moved:no:{addr}"))),
                    ..Default::default()
                })
            }
            Identity::Stranger => Some(Dialog {
                kicker: t("online.stranger_kicker").into(),
                title: tf("online.stranger_title", &[("server", &name)]),
                body: t("online.stranger_body").into(),
                primary: (
                    t("online.stranger_yes").into(),
                    format!("stranger:yes:{addr}"),
                ),
                secondary: Some((t("online.cancel").into(), "dialog:close".into())),
                ..Default::default()
            }),
        }
    }

    /// The player confirmed: the server kept at `old` answers at `addr`.
    fn server_moved(&mut self, old: &str, addr: &str) {
        let (id, key) = account_for(&self.profile, &self.config, old);
        self.profile.move_server(old, addr);
        if !key.is_empty() {
            // the legacy single key too
            self.profile
                .online_accounts
                .entry(addr.to_string())
                .or_insert((id, key));
        }
        self.keep_server_key(addr);
        self.profile.save(&self.root);
        // one every player sees is not in the player's own list
        let own = |s: &String| official::same_server(s, old);
        let public = |r: &ServerRow| r.addr == addr && r.public.is_some();
        if self.config.net.servers.iter().any(own) || !self.servers.iter().any(public) {
            self.config.net.move_server(old, addr);
        }
        self.save_config();
        self.accounts.remove(old);
        self.servers
            .retain(|r| r.official || !official::same_server(&r.addr, old));
        if let Some(i) = self.servers.iter().position(|r| r.addr == addr) {
            self.sel = i;
            if self.state == State::Servers {
                self.pending_focus_key = Some(format!("srv_list[{i}].row"));
            }
        }
        self.acct_server = 0;
        if let Ok(mut l) = LAST_RESULT.lock()
            && let Some(r) = l.as_mut()
            && official::same_server(&r.server, old)
        {
            r.server = addr.to_string();
        }
        if let Some(mut p) =
            last_played(&self.root).filter(|p| official::same_server(&p.server, old))
        {
            p.server = addr.to_string();
            note_played(&self.root, p);
        }
        // the rows moved up: probes in flight no longer match them
        self.probe_servers();
    }

    /// A server we know by its key does not answer at `addr`: look for the
    /// address it published since.
    fn seek_server(&mut self, addr: &str) {
        let Some(key) = self.profile.online_keys.get(addr).cloned() else {
            return;
        };
        let recent = self
            .sought
            .get(addr)
            .is_some_and(|at| self.tick.wrapping_sub(*at) < SEEK_TICKS);
        let asking = |j: &Job| matches!(j, Job::Find(a, _) if a == addr);
        if recent || official::is_official_addr(addr) || self.jobs.iter().any(asking) {
            return;
        }
        self.sought.insert(addr.to_string(), self.tick);
        let old = addr.to_string();
        self.jobs.push(Job::Find(
            addr.to_string(),
            Pending::spawn(move || Ok(find_server(&old, &key))),
        ));
    }

    /// The server kept at `old` published `new` with its own key and proved
    /// that key there: unlike a link somebody sent, nothing to ask.
    fn server_found(&mut self, old: &str, new: &str, name: &str) {
        // only while no screen is using the old address
        if !matches!(self.state, State::Servers | State::AddServer) {
            return;
        }
        let Some(key) = self.profile.online_keys.get(old).cloned() else {
            return;
        };
        let Some(i) = self.servers.iter().position(|r| r.addr == old) else {
            return;
        };
        let public = self.servers[i].public.clone();
        if public.is_none() {
            log::info!("online: {old} is at {new} now");
        }
        let selected = self.servers.get(self.sel).map(|r| r.addr.clone());
        let focus = self.pending_focus_key.clone();
        // the row keeps its place; a new address already listed keeps its row
        let same = |r: &&mut ServerRow| official::same_server(&r.addr, new);
        let row = ServerRow {
            addr: new.to_string(),
            proven: Some(key),
            public,
            ..Default::default()
        };
        match self.servers.iter_mut().find(same) {
            Some(r) => *r = row,
            None => self.servers[i] = row,
        }
        if official::same_server(&self.client.server, old) {
            self.presence = None;
            self.client = OnlineClient::new("", None);
        }
        self.server_moved(old, new);
        if let Some(i) = selected
            .filter(|a| a != old)
            .and_then(|a| self.servers.iter().position(|r| r.addr == a))
        {
            self.sel = i;
            self.pending_focus_key = focus;
        }
        // the first time there is nothing to say: it was never elsewhere
        if old.starts_with("key:") {
            return;
        }
        self.notice(
            &tf(
                "online.found_again",
                &[("server", &fit(&name.to_uppercase(), 22))],
            ),
            t("online.moved_done_body"),
        );
    }

    // ---- PROFILE: accounts

    /// The PROFILE page: every server's account, checked again.
    fn open_profile(&mut self) {
        self.state = State::Profile;
        self.ui.set_focus(None);
        self.connect_after = false;
        self.pending_action = None;
        self.clear_form();
        self.error.clear();
        if self.acct_server >= self.servers.len() {
            self.acct_server = 0;
        }
        self.acct_form = self.default_form(self.acct_server);
        self.check_accounts();
    }

    /// Ask every server we hold a key for who that key is.
    fn check_accounts(&mut self) {
        for i in 0..self.servers.len() {
            self.check_account(i);
        }
    }

    fn check_account(&mut self, i: usize) {
        if let Some(row) = self.servers.get(i) {
            let (_, key) = self.key_to_send(&row.addr);
            let held = !account_for(&self.profile, &self.config, &row.addr)
                .1
                .is_empty();
            let view = self.accounts.entry(row.addr.clone()).or_default();
            if key.is_empty() {
                view.info = None;
                // asked again once the server proved its key
                view.checking = held && row.info.is_none() && !row.error;
                return;
            }
            view.checking = true;
            let c = OnlineClient::new(&row.addr, Some(key));
            self.jobs.push(Job::Account(
                row.addr.clone(),
                Pending::spawn(move || c.account()),
            ));
        }
    }

    /// Whether `addr` offers named accounts (unknown yet: assume it does).
    fn has_accounts(&self, addr: &str) -> bool {
        let row = self.servers.iter().find(|r| r.addr == addr);
        let unsupported = self.accounts.get(addr).is_some_and(|v| v.unsupported);
        !unsupported && row.and_then(|r| r.info.as_ref()).is_none_or(|i| i.accounts)
    }

    /// This device's account on server row `i`.
    fn acct_state(&self, i: usize) -> AcctState {
        let Some(row) = self.servers.get(i) else {
            return AcctState::None;
        };
        let (_, key) = account_for(&self.profile, &self.config, &row.addr);
        if key.is_empty() {
            return AcctState::None;
        }
        let view = self.accounts.get(&row.addr);
        match view.and_then(|v| v.info.as_ref()) {
            Some(info) if info.named() => AcctState::Named(info.username.clone()),
            Some(_) => AcctState::Anonymous,
            None if view.is_some_and(|v| v.checking) => AcctState::Checking,
            // offline: what we last knew
            None => match self.profile.online_names.get(&row.addr) {
                Some(n) => AcctState::Named(n.clone()),
                None => AcctState::Anonymous,
            },
        }
    }

    /// The form a server's panel opens with: claim an anonymous account,
    /// else create one.
    fn default_form(&self, i: usize) -> AcctForm {
        match self.acct_state(i) {
            AcctState::Anonymous => AcctForm::Claim,
            _ => AcctForm::Create,
        }
    }

    /// PROFILE with server row `i` selected (a server that needs an account).
    fn open_account(&mut self, i: usize) {
        if i >= self.servers.len() {
            return;
        }
        let after = self.connect_after;
        let pending = self.pending_action.clone();
        self.open_profile();
        self.connect_after = after;
        self.pending_action = pending;
        self.select_account(i);
        if self.connect_after && self.is_arena(i) {
            self.state = State::Door;
            self.arena = true;
        }
        // a server asked for an account: straight into its form
        let form = self.has_accounts(&self.servers[i].addr)
            && matches!(self.acct_state(i), AcctState::None | AcctState::Anonymous);
        if self.connect_after && form {
            self.pending_focus_key = Some(self.form_fields()[0].to_string());
            self.pending_edit = true;
        } else {
            self.pending_focus_key = Some(format!("acct_list[{i}].card"));
        }
    }

    /// The panel follows the server card the focus is on.
    fn select_account(&mut self, i: usize) {
        if i == self.acct_server && self.acct_form != AcctForm::Password {
            return;
        }
        self.acct_server = i;
        self.clear_form();
        self.acct_form = self.default_form(i);
    }

    fn clear_form(&mut self) {
        self.forgot = false;
        self.acct_link = false;
        self.link_code = None;
        self.link_error.clear();
        self.acct_user.clear();
        self.acct_pass.clear();
        self.acct_new.clear();
        self.acct_again.clear();
        self.acct_show = false;
        self.acct_error.clear();
        for id in ["acct_user", "acct_pass", "acct_new", "acct_again"] {
            self.ui.set_input(id, "");
        }
    }

    fn open_form(&mut self, kind: AcctForm) {
        self.clear_form();
        self.acct_form = kind;
        if self.state != State::Door {
            self.state = State::Profile;
        }
        self.error.clear();
        self.refresh();
        self.ui.edit(if kind == AcctForm::Password {
            "acct_pass"
        } else {
            "acct_user"
        });
    }

    /// The form's fields in order (ENTER / TAB move on, the last one sends).
    fn form_fields(&self) -> &'static [&'static str] {
        match self.acct_form {
            AcctForm::Login => &["acct_user", "acct_pass"],
            AcctForm::Password => &["acct_pass", "acct_new", "acct_again"],
            AcctForm::Create | AcctForm::Claim => &["acct_user", "acct_pass", "acct_again"],
        }
    }

    /// ENTER / TAB in field `id`: the next field, or send the form after the last.
    fn next_field(&mut self, id: &str, send: bool) {
        let fields = self.form_fields();
        match fields.iter().position(|f| *f == id) {
            Some(n) if n + 1 < fields.len() => self.ui.edit(fields[n + 1]),
            _ if send => self.submit_form(),
            _ => self.ui.edit(fields[0]),
        }
    }

    fn acct_addr(&self) -> String {
        self.servers
            .get(self.acct_server)
            .map(|r| r.addr.clone())
            .unwrap_or_default()
    }

    fn submit_form(&mut self) {
        let kind = self.acct_form;
        let (user, pass, new) = (
            self.acct_user.trim().to_string(),
            self.acct_pass.clone(),
            self.acct_new.clone(),
        );
        if let Some(e) = form_error(kind, &user, &pass, &new, &self.acct_again) {
            self.acct_error = e.into();
            return;
        }
        if self.jobs.iter().any(|j| matches!(j, Job::Session(..))) {
            return;
        }
        let addr = self.acct_addr();
        if self.identity(&addr) != Identity::Fine {
            // which server this is comes first
            self.dialog = self.identity_dialog(&addr);
            return;
        }
        let (_, key) = self.key_to_send(&addr);
        let mut c = OnlineClient::new(&addr, (!key.is_empty()).then_some(key));
        self.acct_error.clear();
        let job = Pending::spawn(move || match kind {
            AcctForm::Create => c.create_account(&user, &pass),
            AcctForm::Login => c.login(&user, &pass),
            AcctForm::Claim => c.claim(&user, &pass),
            AcctForm::Password => c.change_password(&pass, &new),
        });
        self.jobs.push(Job::Session(addr, kind, job));
    }

    /// LINK WEBSITE: ask the selected server for a fresh code (the old one
    /// stops working the moment the new one arrives).
    fn request_link_code(&mut self) {
        if self.jobs.iter().any(|j| matches!(j, Job::LinkCode(..))) {
            return;
        }
        let addr = self.acct_addr();
        let (_, key) = self.key_to_send(&addr);
        if key.is_empty() {
            return;
        }
        self.link_error.clear();
        let c = OnlineClient::new(&addr, Some(key));
        self.jobs
            .push(Job::LinkCode(addr, Pending::spawn(move || c.link_code())));
    }

    /// LINK WEBSITE: seconds the code on screen is still good for.
    fn link_left(&self) -> Option<u64> {
        let (lc, at) = self.link_code.as_ref()?;
        Some(lc.expires_in.saturating_sub(at.elapsed().as_secs()))
    }

    /// PROFILE › LINK WEBSITE: the code, its countdown, REFRESH and BACK.
    fn link_json(&self, named: bool) -> Value {
        let show = named && self.acct_link;
        let busy = self.jobs.iter().any(|j| matches!(j, Job::LinkCode(..)));
        let code = self
            .link_code
            .as_ref()
            .map(|(lc, _)| lc.code.to_ascii_uppercase())
            .unwrap_or_default();
        let left = self.link_left();
        let expired = left == Some(0);
        let cells: Vec<Value> = (0..6)
            .map(|i| json!({ "c": code.chars().nth(i).map(String::from).unwrap_or_default() }))
            .collect();
        let line = match left {
            _ if busy && code.is_empty() => t("profile.asking_the_server").to_string(),
            _ if !self.link_error.is_empty() => self.link_error.clone(),
            None => String::new(),
            Some(0) => t("profile.this_code_expired").to_string(),
            Some(n) => tf(
                "profile.good_for_use_it_once",
                &[("time", &format!("{}:{:02}", n / 60, n % 60))],
            ),
        };
        json!({
            "show": show,
            "on_server": tf("profile.on_server", &[("server", &fit(&self.row_name(self.acct_server), 18))]),
            "code": code,
            "has_code": !code.is_empty(),
            "cells": cells,
            "line": line,
            "expired": expired,
            "busy": busy,
            "error": !self.link_error.is_empty(),
            "refresh_label": if busy { "..." } else if code.is_empty() { t("profile.get_a_code") } else { t("profile.refresh") },
            "hint": t("profile.link_hint"),
        })
    }

    fn logout(&mut self, everywhere: bool) {
        let addr = self.acct_addr();
        let (_, key) = self.key_to_send(&addr);
        if key.is_empty() {
            return;
        }
        let c = OnlineClient::new(&addr, Some(key));
        self.jobs.push(Job::Logout(
            addr,
            everywhere,
            Pending::spawn(move || c.logout(everywhere)),
        ));
    }

    /// A server's account changed (`key`: the device's key now, empty when
    /// logged out): the connected client follows.
    fn account_changed(&mut self, addr: &str, key: &str) {
        if !official::same_server(&self.client.server, addr) {
            return;
        }
        self.presence = None;
        if key.is_empty() {
            self.client = OnlineClient::new("", None);
            self.me = None;
        } else {
            self.client.key = Some(key.to_string());
            self.presence = Presence::spawn(&self.client).ok();
            let (c, id) = (self.client.clone(), self.my_id());
            self.jobs
                .push(Job::Me(Pending::spawn(move || c.profile(id))));
        }
    }

    /// Auto mode: once registered, create or join the room.
    fn auto_join(&mut self) {
        let Some(a) = self.auto.clone() else { return };
        if self.auto_joined || self.client.key.is_none() {
            return;
        }
        self.auto_joined = true;
        if a.room.eq_ignore_ascii_case("new") {
            let mut rules = Rules {
                stage: a.stage.clone().unwrap_or_default(),
                ..Rules::default()
            };
            if let Some((kind, n)) = harness_room().and_then(|m| m.split_at_checked(m.len() - 1)) {
                rules.set_team(kind, n.parse().unwrap_or(1));
                (rules.life, rules.rounds) = (1000, 1);
            }
            let opts = RoomOptions {
                name: format!("{} CLI", self.profile.name.to_uppercase()),
                public: true,
                rules,
                max_spectators: 2,
                ..Default::default()
            };
            let (c, ch) = (self.client.clone(), a.char_id.clone());
            self.state = State::Room;
            self.status = t("online.creating_room").into();
            self.jobs
                .push(Job::Room(Pending::spawn(move || c.create_room(&ch, &opts))));
        } else {
            self.password.clear();
            self.join(a.room.to_ascii_uppercase(), a.spectate);
        }
    }

    /// Auto mode: print, then leave the game shortly (time to read / screenshot).
    fn auto_exit(&mut self, msg: &str) {
        if self.auto.is_some() && self.auto_quit_at.is_none() {
            eprintln!("{msg}");
            self.auto_quit_at = Some(self.tick + 180);
        }
    }

    /// The matchup screen is settled enough for a `--shot` (verdict shown,
    /// transfers finished or a moment passed).
    pub fn is_auto(&self) -> bool {
        self.auto.is_some()
    }

    pub fn shot_ready(&self) -> bool {
        // the UI draws the data of the previous tick: wait a few settled ticks
        self.state == State::Matchup && self.mx.as_ref().is_some_and(|m| m.settled_ticks >= 20)
    }

    fn settled(mx: &Mx) -> bool {
        let Some(at) = mx.verdict_at else {
            return false;
        };
        let blocked = mx.snap.verdict() == Some(VerdictKind::Blocked);
        let synced = mx.snap.ready.is_some()
            || (mx.snap.uploads.iter().all(Xfer::finished)
                && mx.snap.downloads.iter().all(Xfer::finished)
                && !mx.snap.downloads.is_empty());
        let t = at.elapsed().as_secs_f32();
        // harness: the confirm step is the picture
        let hold = std::env::var_os("RUGEN_HARNESS_NO_CONFIRM").is_some() && t >= 2.0;
        t >= 1.0 && (blocked || synced || hold || t >= 20.0)
    }

    /// Open the matchup phase of match `id`.
    fn start_matchup(&mut self, id: u64, players: [u64; 2], ranked: bool, room: Option<String>) {
        if let Some(old) = self.mx.take() {
            old.driver.leave();
        }
        log::info!(
            "online: matchup {id} ({})",
            if ranked { "ranked" } else { "casual" }
        );
        self.mx_aimed = false;
        self.change_focused = false;
        let brisk = ranked && self.arena && self.auto.is_none();
        let driver = Driver::start(
            self.client.clone(),
            self.lib.clone(),
            id,
            self.config.net.stage.clone(),
            brisk,
        );
        self.after = None;
        let again = self.again.take();
        let same = again == Some(Again::Same);
        // LEAVE THE ROOM? asked while the match was starting
        let leaving = |d: &Dialog| d.secondary.as_ref().is_some_and(|b| b.1 == "room:leave");
        self.dialog.take_if(|d| leaving(d));
        // auto mode and rematches pick straight away (CHANGE FIGHTER stays available)
        let preset = self
            .auto
            .as_ref()
            .map(|a| a.char_id.clone())
            .or_else(|| LAST_PICK.lock().ok().and_then(|l| l.clone()))
            .filter(|c| {
                let mut ids = crate::matchup::team_ids(c);
                again != Some(Again::Change) && ids.all(|id| self.lib.find_char(id).is_some())
            })
            // (a team as big as the room's; the command line brings one)
            .filter(|c| {
                let size = self.room_rules().map_or(1, Rules::team_size);
                self.auto.is_some() || crate::matchup::team_ids(c).count() == size
            })
            // (a brisk match asks for the fighter every time)
            .filter(|_| !brisk);
        let stage = self
            .auto
            .as_ref()
            .and_then(|a| a.stage.clone())
            .or_else(|| LAST_STAGE.lock().ok().and_then(|l| l.clone()));
        // (who brings the stage chooses again when the last is not this room's)
        let preset = preset.filter(|_| {
            self.auto.is_some()
                || players[0] != self.my_id()
                || stage.as_deref().is_none_or(|s| self.stage_suits(s))
                    && (stage.is_some() || self.room_rules().is_none_or(|r| r.arena().is_none()))
        });
        if let Some(c) = &preset {
            driver.pick(c, stage);
        }
        self.fetch_meeting(id, players);
        self.mx = Some(Mx {
            driver,
            players,
            ranked,
            room,
            snap: Shared::default(),
            need_pick: preset.is_none(),
            verdict_ticks: 0,
            verdict_at: None,
            settled_ticks: 0,
            auto_confirm_at: 0,
            foe: String::new(),
            quick: None,
            same,
            brisk,
        });
        self.error.clear();
        self.state = State::Matchup;
        self.status = match (&self.mx.as_ref().and_then(|m| m.room.clone()), ranked) {
            (Some(code), _) => tf(
                "online.room_casual_unbalanced_need_both_ok",
                &[("code", &code)],
            ),
            (None, true) => t("online.ranked_only_fair_matchups").into(),
            (None, false) => t("online.quick_match_unbalanced_need_both_ok").into(),
        };
        if preset.is_none() {
            self.want_select = true;
        }
    }

    /// Watching a running room match: fetch its files, then the fight.
    fn start_watching(&mut self, r: &RoomInfo) {
        if self.mx.as_ref().is_some_and(|m| m.driver.id == r.match_id) {
            return;
        }
        let host = r
            .members
            .iter()
            .find(|m| m.role == 0)
            .map_or(0, |m| m.profile.id);
        let chal = r
            .members
            .iter()
            .find(|m| m.role == 1)
            .map_or(0, |m| m.profile.id);
        let driver = Driver::start(
            self.client.clone(),
            self.lib.clone(),
            r.match_id,
            String::new(),
            false,
        );
        self.mx = Some(Mx {
            driver,
            players: [host, chal],
            ranked: false,
            room: Some(r.code.clone()),
            snap: Shared::default(),
            need_pick: false,
            verdict_ticks: 0,
            verdict_at: None,
            settled_ticks: 0,
            auto_confirm_at: 0,
            foe: String::new(),
            quick: None,
            same: false,
            brisk: false,
        });
        self.state = State::Matchup;
        self.status = tf("online.room_fetching_the_fighters", &[("code", &r.code)]);
    }

    /// Watch live match `id` from the server's input log (any moment of the
    /// match: the backlog comes first, then the fight catches up).
    fn start_live_watch(&mut self, id: u64, room: Option<String>) {
        log::info!("online: watching match {id}");
        self.watch = Some(Watching {
            match_id: id,
            feed: crate::watch::Feed::follow(self.client.clone(), id),
            prep: None,
            room,
            error: None,
        });
        self.state = State::Watch;
        self.status = t("watch.connecting_to_the_match").into();
    }

    /// The watched match: its files once the header arrived, the fight
    /// once they are here.
    fn poll_watch(&mut self) {
        let Some(w) = self.watch.as_mut() else { return };
        if w.error.is_some() {
            return;
        }
        if let Some(e) = w.feed.error() {
            w.error = Some(if crate::watch::is_full(&e) {
                t("watch.this_match_is_full").into()
            } else {
                tf(
                    "watch.the_match_stream_stopped",
                    &[("error", &e.to_uppercase())],
                )
            });
            return;
        }
        let Some(h) = w.feed.header() else { return };
        // another game version may simulate the match differently
        let fight = if h.engine.is_empty() {
            Some(FightRules::default())
        } else {
            FightRules::read(&h.engine)
        };
        let Some(fight) = fight else {
            let version = h.engine.split(" rules:").next().unwrap_or_default();
            w.error = Some(tf(
                "watch.this_match_is_played_with_other_version",
                &[
                    ("theirs", &version.to_uppercase()),
                    ("mine", &crate::matchup::engine().to_uppercase()),
                ],
            ));
            return;
        };
        let prep = w
            .prep
            .get_or_insert_with(|| {
                crate::watch::Prep::start(self.client.clone(), self.lib.clone(), h.clone())
            })
            .snapshot();
        if let Some(e) = prep.error {
            w.error = Some(e.to_uppercase());
            return;
        }
        let Some([p1, p2, stage]) = prep.defs else {
            return;
        };
        let feed = w.feed.clone();
        let (p1, p2, teams) = crate::play::room_sides(&h.rules, [p1, p2], &prep.partners);
        let (id, room) = (w.match_id, w.room.clone());
        self.watch = None;
        if let Ok(mut r) = RESUME.lock() {
            *r = Some((self.client.clone(), self.my_id(), room));
        }
        self.started = Some(OnlineMatch {
            server: self.client.server.clone(),
            match_id: id,
            players: [h.players[0].id, h.players[1].id],
            my_side: 0,
            ranked: h.ranked,
            spectator: true,
            rules: h.rules.clone(),
            fight: fight.clone(),
            foe: String::new(),
            server_name: String::new(),
        });
        self.pending_fight = Some(FightSetup {
            sim: fight.online().in_room(&h.rules),
            life: None,
            p1,
            p2,
            stage: Some(stage),
            ai: [0, 0],
            net: Some(NetMode::Stream(feed)),
            tutorial: false,
            ids: [String::new(), String::new()],
            mode: None,
            fighter_size: None,
            arena_ai: None,
            round_time: None,
            teams,
            run: None,
            seed: Some(h.seed),
        });
        self.state = State::Lobby;
    }

    fn watch_json(&self) -> Value {
        let Some(w) = self.watch.as_ref() else {
            return json!({});
        };
        let h = w.feed.header();
        let prep = w.prep.as_ref().map(|p| p.snapshot()).unwrap_or_default();
        let (have, _) = w.feed.status();
        let rows: Vec<Value> = prep
            .progress
            .iter()
            .map(|(label, f)| {
                json!({
                    "label": fit(label, 18),
                    "pct": format!("{}%", (f * 100.0) as u32),
                    "w": (f * 360.0).max(4.0),
                    "done": *f >= 1.0,
                })
            })
            .collect();
        let line = match (&w.error, &h) {
            (Some(e), _) => e.clone(),
            (None, None) => t("watch.connecting_to_the_match").into(),
            (None, Some(_)) if prep.progress.iter().any(|p| p.1 < 1.0) => {
                t("watch.missing_fighters_download_before_it_plays").into()
            }
            (None, Some(_)) => t("watch.starting").into(),
        };
        json!({
            "title": h.as_ref().map_or(t("watch.live_match").into(), |h| h.title()),
            "players": h.as_ref().map_or(String::new(), |h| tf(
                "online.a_vs_b",
                &[
                    ("a", &h.players[0].name.to_uppercase()),
                    ("b", &h.players[1].name.to_uppercase()),
                ],
            )),
            "frames": tf("watch.seconds_played", &[("seconds", &(have / 60))]),
            "line": line,
            "error": w.error.is_some(),
            "ok": w.error.is_none(),
            "rows": rows,
        })
    }

    /// Download shared replay `code`, then watch it like a live match.
    fn fetch_replay(&mut self, code: &str) {
        let Some(code) = rugen_proto::stream::replay_code::normalize(code) else {
            self.rp_note = t("replay.type_the_8_characters_of_the_code").into();
            return;
        };
        let c = self.client.clone();
        let k = code.clone();
        self.rp_note = t("replay.fetching_the_replay").into();
        self.jobs.push(Job::Fetch(
            code,
            Pending::spawn(move || c.shared_replay(&k)),
        ));
    }

    /// A shared replay arrived: its files, then the fight.
    fn start_replay(&mut self, code: &str, c: rugen_proto::stream::Chunk) {
        let Some(h) = c.header.clone() else {
            self.rp_note = t("replay.this_replay_has_no_header").into();
            return;
        };
        self.profile.note_replay(crate::uiscreen::RecentReplay {
            server: self.client.server.clone(),
            code: code.to_string(),
            title: h.title(),
            at: now_secs(),
        });
        self.profile.save(&self.root);
        log::info!("online: replay {code} ({} frames)", c.inputs.len());
        self.watch = Some(Watching {
            match_id: h.match_id,
            feed: crate::watch::Feed::complete(h, c.inputs),
            prep: None,
            room: Some(RESUME_REPLAYS.into()),
            error: None,
        });
        self.state = State::Watch;
    }

    /// SAVE FILE: the last match as a local replay (`replays/<code>.json`).
    fn save_last_replay(&mut self) {
        let Some(p) = last_played(&self.root) else {
            self.rp_note = t("replay.play_an_online_match_first").into();
            return;
        };
        // arena rooms move fighters with rules a local replay file cannot hold
        if p.rules.mode == "arena" {
            self.rp_note = t("replay.arena_matches_can_only_be_shared_by_code").into();
            return;
        }
        let r = played_replay(&p);
        let name = self
            .rp_shared
            .as_ref()
            .map_or_else(|| format!("online-{}", p.match_id), |s| s.code.clone());
        let path = self.root.join("replays").join(format!("{name}.json"));
        self.rp_note = match r.save(&path, &self.root) {
            Ok(()) => tf(
                "replay.saved_replays_file",
                &[("name", &name.to_uppercase())],
            ),
            Err(e) => tf(
                "replay.not_saved",
                &[("error", &e.to_string().to_uppercase())],
            ),
        };
    }

    /// HISTORY, read from the file once and on every change of the filter.
    fn history_json(&self) -> Value {
        let h = crate::history::History::load(&self.root);
        let addr = self.servers.get(self.sel).map_or("", |r| r.addr.as_str());
        let key = self
            .profile
            .online_keys
            .get(addr)
            .map_or("", String::as_str);
        let fights = h.on(self.hist_here.then_some((addr, key)));
        let mut s = crate::history::sum(&fights);
        if !self.hist_here {
            s.won += h.older[0];
            s.lost += h.older[1];
        }
        let total = s.won + s.lost;
        let now = now_secs();
        let rows: Vec<Value> = fights
            .iter()
            .take(HISTORY_ROWS)
            .map(|f| {
                let mut line = vec![
                    fit(&f.server_name.to_uppercase(), 16),
                    if f.ranked {
                        t("online.ranked").into()
                    } else {
                        t("online.match").into()
                    },
                    when_text(f.at, now),
                ];
                match (f.disputed, f.won, f.ending.as_str()) {
                    (true, ..) => line.push(t("online.history_not_counted").into()),
                    (_, _, "") => {}
                    (_, true, "disconnect") => line.push(t("fight.opponent_disconnected").into()),
                    (_, true, _) => line.push(t("fight.your_opponent_fled").into()),
                    (_, false, _) => line.push(t("fight.you_fled_the_match").into()),
                }
                json!({
                    "won": f.won && !f.disputed,
                    "lost": !f.won && !f.disputed,
                    "void": f.disputed,
                    "foe": tf("online.history_against", &[("name", &fit(&f.foe, 17))]),
                    "fight": format!("{} VS {}", fit(&f.fighters[0], 16), fit(&f.fighters[1], 16)),
                    "score": format!("{}-{}", f.score[0], f.score[1]),
                    "line": line.join(" · "),
                })
            })
            .collect();
        let rivals: Vec<Value> = s
            .rivals
            .iter()
            .take(5)
            .map(|r| json!({ "name": fit(&r.name, 17), "won": r.won, "lost": r.lost }))
            .collect();
        json!({
            "where": [t("online.history_all").to_string(), fit(&self.row_name(self.sel), 20)],
            "where_sel": usize::from(self.hist_here),
            "won": s.won,
            "lost": s.lost,
            "rate": (s.won * 100 + total / 2)
                .checked_div(total)
                .map_or("--".into(), |p| format!("{p}%")),
            "streak": match s.streak {
                0 | 1 => String::new(),
                n if s.streak_won => tf("online.history_wins_in_a_row", &[("n", &n)]),
                n => tf("online.history_losses_in_a_row", &[("n", &n)]),
            },
            "empty": rows.is_empty(),
            "some": !rows.is_empty(),
            "rows": rows,
            "rivals": rivals,
        })
    }

    fn replays_json(&self) -> Value {
        let played = last_played(&self.root)
            .filter(|p| official::same_server(&p.server, &self.client.server));
        let shared = self
            .rp_shared
            .as_ref()
            .filter(|r| played.as_ref().is_some_and(|p| p.match_id == r.match_id));
        let code_cells = |code: &str, active: Option<usize>| -> Vec<Value> {
            let chars: Vec<char> = code.chars().collect();
            let mut v = Vec::new();
            for i in 0..rugen_proto::stream::replay_code::LEN {
                if i == 4 {
                    v.push(json!({ "dash": true, "cell": false }));
                }
                let c = chars.get(i).map(|c| c.to_string()).unwrap_or_default();
                v.push(json!({
                    "dash": false, "cell": true, "c": c,
                    "active": active == Some(i), "idle": active != Some(i),
                }));
            }
            v
        };
        let typing = self.ui.text_focused() && self.ui.focused() == Some("rp_code");
        let recent: Vec<Value> = self
            .profile
            .recent_replays
            .iter()
            .enumerate()
            .filter(|(_, r)| official::same_server(&r.server, &self.client.server))
            .take(4)
            .map(|(i, r)| {
                json!({
                    "title": fit(&r.title, 22),
                    "when": when_text(r.at, now_secs()),
                    "action": format!("rp:recent:{i}"),
                })
            })
            .collect();
        json!({
            "has_last": played.is_some(),
            "no_last": played.is_none(),
            "title": played.as_ref().map_or(String::new(), |p| fit(&p.title, 30)),
            "line": played.as_ref().map_or(String::new(), |p| p.line.clone()),
            "shared": shared.is_some(),
            "unshared": played.is_some() && shared.is_none(),
            "code": code_cells(&shared.map_or(String::new(), |r| r.code.clone()), None),
            "share_label": if shared.is_some() { t("online.copy_code") } else { t("replay.share") },
            "can_save": played.as_ref().is_some_and(|p| p.rules.mode != "arena"),
            "typed": code_cells(&self.rp_typed, typing.then_some(self.rp_typed.len())),
            "recent": recent,
            "has_recent": !recent.is_empty(),
            "no_recent": recent.is_empty(),
            "you": played.as_ref().map_or(String::new(), |p| {
                let mine = p.mine.clone().unwrap_or_else(crate::machine::summary);
                tf("replay.you_machine", &[("machine", &machine_words(&mine))])
            }),
            "them": played.as_ref().map_or(String::new(), |p| match &p.peer {
                Some(m) => tf("replay.them_machine", &[("machine", &machine_words(m))]),
                None => t("replay.them_no_details_sent").into(),
            }),
            "note": self.rp_note.clone(),
            "keep": tf("replay.only_the_inputs_are_uploaded", &[("days", &30)]),
            "copy": self.clipboard,
        })
    }

    /// Is the match being arranged one that asks only for the pick?
    pub fn brisk(&self) -> bool {
        self.mx.as_ref().is_some_and(|m| m.brisk)
    }

    /// The fighter the select opens on: the last one brought, else the
    /// player's own.
    pub fn usual(&self) -> String {
        let last = LAST_PICK.lock().ok().and_then(|l| l.clone());
        last.filter(|c| self.lib.find_char(c).is_some())
            .unwrap_or_else(|| self.my_char())
    }

    /// The stage of a brisk match, drawn: a light one, for who has to
    /// receive it.
    pub fn drawn_stage(&self) -> Option<String> {
        const LIGHT: u64 = 8 << 20;
        let all = self.lib.stages();
        let size = |e: &rugen_content::Entry| std::fs::metadata(&e.source).map_or(0, |m| m.len());
        // (the game's own are on both devices: nothing to send)
        let own = self.lib.assets.join("motif").join("stages");
        let suits = |e: &rugen_content::Entry| {
            crate::prepare::ready_stage(&self.lib, e).is_none_or(|(d, m)| {
                let def = m.def_path(&d);
                !crate::stagesel::def_is_arena(&def) && !rugen_content::def_is_3d(&def)
            })
        };
        let light: Vec<_> = all
            .iter()
            .filter(|e| e.source.starts_with(&own) || e.source.is_file() && size(e) <= LIGHT)
            .filter(|e| suits(e))
            .collect();
        let from = if light.is_empty() {
            all.iter().collect()
        } else {
            light
        };
        let k = crate::play::fresh_seed() as usize % from.len().max(1);
        from.get(k).map(|e| e.id.clone())
    }

    /// Get the usual fighter ready while the opponent is searched for.
    /// ... and send it, so the match does not wait for it.
    fn warm_usual(&mut self) {
        let (lib, id) = (self.lib.clone(), self.usual());
        let (c, up) = (self.client.clone(), rugen_net::online::Transfer::new());
        self.stop_warming();
        self.warming = Some(up.clone());
        let copies = self.fight_rules().copies_unasked();
        let _ = std::thread::Builder::new()
            .name("warm-pick".into())
            .spawn(move || {
                if let Some(e) = lib.find_char(&id)
                    && let Ok((dir, m)) = crate::verify::prepare_online(&lib, &e, copies)
                {
                    let sent = lib.package(&dir, &m).map_err(|e| e.to_string());
                    let sent = sent.and_then(|path| {
                        let fp = m.fingerprint.clone().unwrap_or_default();
                        if !c.consent {
                            return Err("no online consent".into());
                        }
                        c.bring(&fp)
                            .and_then(|()| c.upload_package(&fp, &path, &up))
                            .map_err(|e| e.to_string())
                    });
                    match sent {
                        Ok(_) => log::info!("online: {id} is on the server ahead of the match"),
                        Err(e) => log::info!("online: {id} not sent ahead: {e}"),
                    }
                }
            });
    }

    /// The matchup sends what is really picked (going on from what is there).
    fn stop_warming(&mut self) {
        if let Some(up) = self.warming.take() {
            up.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// A tick of this screen under the cards' page.
    pub fn brisk_tick(&mut self) -> Brisk {
        self.tick += 1;
        self.poll_jobs();
        self.poll_presence();
        self.poll_matchup();
        if let Some((setup, sides)) = self.pending_versus.take() {
            return Brisk::Fight(Box::new(setup), sides);
        }
        let Some(mx) = self.mx.as_ref().filter(|_| self.state == State::Matchup) else {
            return Brisk::Back;
        };
        let s = &mx.snap;
        let refused = !s.preparing && s.mine.is_none() && !s.notice.is_empty();
        let both = s
            .view
            .as_ref()
            .is_some_and(|v| v.fighters.iter().all(Option::is_some));
        let unfair = both && !matches!(s.verdict(), None | Some(VerdictKind::Fair));
        if refused || unfair || self.dialog.is_some() {
            return Brisk::Back;
        }
        Brisk::Wait
    }

    /// The shell's fighter pick (select screen in online mode) came back.
    pub fn picked(&mut self, char_id: &str, stage: Option<String>) {
        self.want_select = false;
        self.stop_warming();
        if let Some(pair) = self.bot_pick.take() {
            self.start_bot_fight(char_id, pair);
            return;
        }
        if let Some(mx) = self.mx.as_mut() {
            mx.need_pick = false;
            mx.same = false;
            if stage.is_some()
                && let Ok(mut l) = LAST_STAGE.lock()
            {
                l.clone_from(&stage);
            }
            mx.driver.pick(char_id, stage);
            if let Ok(mut l) = LAST_PICK.lock() {
                *l = Some(char_id.to_string());
            }
        }
    }

    /// Do we pick the stage of this matchup? The host (P1) does (the server
    /// ignores P2's stage).
    pub fn hosts_stage(&self) -> bool {
        let Some(m) = self.mx.as_ref() else {
            return false;
        };
        match m.snap.view.as_ref() {
            Some(v) => v.side == 1,
            // before the first view: the match announcement's P1
            None => m.players[0] == self.my_id() || m.players == [0, 0],
        }
    }

    /// Whose stages the matchup's are: an arena room has only its own, and so
    /// have the 3D arenas.
    pub fn room_mode(&self) -> crate::game::Mode {
        use crate::game::Mode;
        let Some(r) = self.room_rules() else {
            return Mode::Online;
        };
        match r.arena() {
            Some(("free", _)) => Mode::Free,
            Some(_) => Mode::Brawl,
            None if r.mode == "arena" => Mode::Arena,
            None => Mode::Online,
        }
    }

    /// Is stage `id` one of this room's?
    fn stage_suits(&self, id: &str) -> bool {
        use crate::game::Mode;
        let all = self.lib.every_stage();
        let Some(e) = all.iter().find(|e| e.id.eq_ignore_ascii_case(id)) else {
            return false;
        };
        let ready = crate::prepare::ready_stage(&self.lib, e);
        let solid = ready.map(|(d, m)| rugen_content::def_is_3d(&m.def_path(&d)));
        match self.room_mode() {
            // (the fight's own page sees to these)
            Mode::Arena => true,
            mode => crate::stage3d::listed(mode, id, solid),
        }
    }

    /// The rules of the match being prepared, else the room's.
    fn room_rules(&self) -> Option<&Rules> {
        let seen = self.mx.as_ref().and_then(|m| m.snap.view.as_ref());
        let room = self.room.as_ref();
        let next = room.and_then(|r| r.matchup.as_ref());
        seen.or(next).map(|v| &v.rules).or(room.map(|r| &r.rules))
    }

    /// The team a room of teams asks for.
    pub fn room_team(&self) -> Option<crate::roster::Team> {
        // (our own fighter, then one of the computer's)
        if let Some((_, 2)) = self.room_rules()?.arena() {
            return Some((rugen_sim::team::TeamMode::Simul, 2));
        }
        let (kind, size) = self.room_rules()?.team()?;
        Some((rugen_sim::team::TeamMode::parse(kind)?, size))
    }

    /// Names the host's stage pick shows: our fighter `char_id`, then the
    /// opponent's fighter (or the opponent).
    pub fn stage_names(&self, char_id: &str) -> [String; 2] {
        let char_id = crate::matchup::team_ids(char_id).next().unwrap_or(char_id);
        let mine = self
            .lib
            .find_char(char_id)
            .and_then(|e| self.lib.prepare_char(&e).ok())
            .map(|(_, m)| m.display_name)
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| char_id.to_string());
        let (name, fighter) = self.opponent();
        [mine, fighter.unwrap_or(name)]
    }

    /// The pick screen was left without a pick: keep the previous fighter,
    /// or leave the matchup when there is none.
    pub fn pick_cancelled(&mut self) {
        self.want_select = false;
        self.bot_pick = None;
        if self.mx.as_ref().is_some_and(|m| m.need_pick) {
            self.leave_matchup(t("online.you_left_the_matchup"));
        }
    }

    /// The opponent as the fighter pick shows them: their name and, once
    /// they picked, their fighter.
    pub fn opponent(&self) -> (String, Option<String>) {
        if let Some(p) = &self.bot_pick {
            let seed = self.bots.as_ref().map_or(0, |b| b.seed);
            let def =
                crate::botfight::fighter(&self.lib, seed, p.bot, self.fight_rules().catalog_only());
            return (
                self.entrant_name(p.bot),
                def.map(|d| crate::game::char_card(&d).0.to_uppercase()),
            );
        }
        let mx = self.mx.as_ref();
        let view = mx.and_then(|m| m.snap.view.as_ref());
        let me = view.map_or(0, |v| usize::from(v.side == 2));
        let fighter = view
            .and_then(|v| v.fighters[1 - me].as_ref())
            .map(|c| c.decl.name.to_uppercase())
            .filter(|n| !n.is_empty());
        let name = mx
            .map(|m| m.foe.clone())
            .filter(|n| !n.is_empty())
            .or_else(|| {
                self.room
                    .as_ref()
                    .and_then(|r| r.opponent.as_ref())
                    .map(badge_name)
            })
            .unwrap_or_default();
        (name, fighter)
    }

    /// The name of an entrant of this room's bracket.
    fn entrant_name(&self, id: u64) -> String {
        self.room
            .as_ref()
            .and_then(|r| r.tournament.as_ref())
            .and_then(|t| t.entrants.iter().find(|e| e.id == id))
            .map_or("BOT".into(), |e| e.name.to_uppercase())
    }

    /// Our fight against a bot, waiting for us to begin it.
    fn my_bot_pair(&self) -> Option<BotPair> {
        let me = self.my_id();
        let b = self.bots.as_ref()?;
        b.fights
            .iter()
            .find(|p| p.player == me && !p.started)
            .copied()
    }

    /// The room's bots as its last poll told: say that a fight of ours
    /// waits, and settle one the server still thinks we are fighting.
    fn bots_update(&mut self, code: &str, bots: Option<RoomBots>) {
        self.bots = bots;
        let Some(b) = &self.bots else { return };
        let me = self.my_id();
        let Some(p) = b.fights.iter().find(|p| p.player == me).copied() else {
            return;
        };
        let at = crate::botfight::Place::new(code, b.seed, &p);
        if crate::botfight::busy(&at) {
            return;
        }
        if p.started {
            let (c, code) = (self.client.clone(), code.to_string());
            self.jobs.push(Job::Done(Pending::spawn(move || {
                let score = crate::botfight::verdict(&at);
                c.bot_fight(&code, p.round, p.index, Some(score))
            })));
        } else if self.bot_told.as_ref() != Some(&at) {
            self.bot_told = Some(at);
            // (the page says which; a notice would cover its FIGHT)
            self.chime = true;
            if self.state == State::Room {
                self.pending_focus_key = Some("bk_bot".into());
            }
        }
    }

    /// The fighter for our fight against a bot is picked. On a server that
    /// with limits the copies come first ([`Self::poll_bot_prep`]).
    fn start_bot_fight(&mut self, char_id: &str, pair: BotPair) {
        let Some(seed) = self.bots.as_ref().map(|b| b.seed) else {
            return;
        };
        let rules = self.fight_rules();
        if rules.catalog_only()
            && let Some(e) = self.lib.find_char(char_id)
        {
            let why = match crate::catalog::has_original(&self.lib, &e) {
                Ok(true) => None,
                Ok(false) => Some(tf("fightrules.not_in_catalog", &[("name", &char_id)])),
                Err(()) => Some(t("fightrules.no_catalog").to_string()),
            };
            if let Some(why) = why {
                self.problem(t("tournament.bot_no_fighter").into(), why, None);
                return;
            }
        }
        if matches!(rules.copies(), Copies::Balanced(_) | Copies::Blocked) {
            let (lib, id) = (self.lib.clone(), char_id.to_string());
            self.status = t("online.preparing_your_fighter").into();
            let work = move || {
                crate::botfight::within(&lib, &id, seed, pair.bot, &rules)
                    .map_err(rugen_net::online::OnlineError::Server)
            };
            self.bot_prep = Some((pair, Pending::spawn(work)));
            return;
        }
        let mine = self.lib.find_char(char_id).and_then(|e| {
            crate::prepare::ready_char(&self.lib, &e)
                .or_else(|| self.lib.prepare_char(&e).ok())
                .map(|(d, m)| m.def_path(&d))
        });
        let foe = crate::botfight::fighter(&self.lib, seed, pair.bot, rules.catalog_only());
        match (mine, foe) {
            (Some(p1), Some(p2)) => self.bot_fight_with([p1, p2], pair),
            _ => self.no_bot_fight(),
        }
    }

    fn no_bot_fight(&mut self) {
        self.problem(
            t("tournament.bot_no_fighter").into(),
            t("catalog.fight_not_ready").into(),
            None,
        );
    }

    /// The copies are made: fight, if the fight still waits.
    fn poll_bot_prep(&mut self) {
        let Some((pair, made)) = self.bot_prep.as_mut() else {
            return;
        };
        let (pair, Some(made)) = (*pair, made.take()) else {
            return;
        };
        self.bot_prep = None;
        self.status.clear();
        if self.my_bot_pair() != Some(pair) {
            return;
        }
        match made {
            Ok(fighters) => self.bot_fight_with(fighters, pair),
            Err(e) => {
                log::warn!("bot fight: {e}");
                self.no_bot_fight();
            }
        }
    }

    /// VS screen, then the fight, here and offline.
    fn bot_fight_with(&mut self, [p1, p2]: [PathBuf; 2], pair: BotPair) {
        let (Some(room), Some(bots)) = (self.room.as_ref(), self.bots.as_ref()) else {
            return;
        };
        let rules = room.rules.clone();
        let arena = rules.mode == "arena";
        let at = crate::botfight::Place::new(&room.code, bots.seed, &pair);
        let stage = crate::botfight::stage(&self.lib, &rules.stage, arena, &at);
        let side = |def: &PathBuf| {
            let (name, img) = crate::game::char_card(def);
            Portrait::new(name, img.map(|(w, h, rgba)| (w, h, rgba, [0, 0])))
        };
        let portraits = [side(&p1), side(&p2)];
        let setup = FightSetup {
            sim: self.fight_rules().alone(arena),
            life: Some(room_life(&rules).unwrap_or(0)),
            p1,
            p2,
            stage,
            ai: [0, i32::from(pair.level.clamp(1, 8))],
            net: None,
            tutorial: false,
            ids: [String::new(), String::new()],
            mode: None,
            fighter_size: Some(room_size(&rules)),
            arena_ai: arena.then_some(true),
            round_time: Some(match rules.round_time {
                0 => -1,
                n => i32::from(n),
            }),
            teams: None,
            run: Some(crate::play::RunRules {
                match_wins: rules.rounds.clamp(1, 9),
                p1_life: None,
                rpg: None,
            }),
            seed: None,
        };
        if let Ok(mut r) = RESUME.lock() {
            *r = Some((self.client.clone(), self.my_id(), Some(room.code.clone())));
        }
        log::info!(
            "online: bot fight {}/{} level {}",
            pair.round,
            pair.index,
            pair.level
        );
        self.status = t("online.match_starting").into();
        self.bot_started = Some(crate::botfight::BotFight::begin(self.client.clone(), at));
        self.pending_versus = Some((setup, portraits));
    }

    /// The pick screen could not open (theme without one): bring the main fighter.
    pub fn pick_default(&mut self) {
        let c = self.my_char();
        self.picked(&c, None);
    }

    fn leave_matchup(&mut self, why: &str) {
        if let Some(mx) = self.mx.take() {
            mx.driver.leave();
            self.status = why.into();
            self.state = if mx.room.is_some() && self.room.is_some() {
                State::Room
            } else {
                State::Servers
            };
            if self.arena && self.state == State::Servers {
                self.open_hub();
            }
        }
    }

    /// While the fighter pick is open over this (parked) screen: take the
    /// matchup worker's latest view, so the pick's opponent card follows.
    pub fn refresh_snapshot(&mut self) {
        if let Some(mx) = self.mx.as_mut() {
            mx.snap = mx.driver.snapshot();
        }
    }

    /// The match picked for is gone (the opponent left): this screen says it.
    pub fn lost_match(&mut self) -> bool {
        let lost = self.mx.as_ref().is_some_and(|m| m.snap.error.is_some());
        self.want_select &= !lost;
        lost
    }

    /// Follow the matchup worker: errors back to the room, VS once synced.
    fn poll_matchup(&mut self) {
        let Some(mx) = self.mx.as_mut() else { return };
        mx.snap = mx.driver.snapshot();
        if mx.snap.verdict().is_some()
            && mx
                .snap
                .view
                .as_ref()
                .is_some_and(|v| v.fighters.iter().all(Option::is_some))
        {
            mx.verdict_ticks += 1;
            mx.verdict_at.get_or_insert_with(std::time::Instant::now);
        } else {
            mx.verdict_ticks = 0;
            mx.verdict_at = None;
        }
        mx.settled_ticks = if Self::settled(mx) {
            mx.settled_ticks + 1
        } else {
            0
        };
        if let Some(e) = mx.snap.error.clone() {
            let mx = self.mx.take();
            let room = mx.as_ref().and_then(|m| m.room.clone());
            self.error = format!("MATCHUP: {e}").to_uppercase();
            log::warn!("online: matchup: {e}");
            let (title, mut body) = plain_error("matchup", &self.server_name(), &e);
            if room.is_some() {
                body = tf("online.ask_for_a_rematch_to_try_again", &[("body", &body)]);
            }
            self.problem(title, body, None);
            if room.is_some() && self.room.is_some() {
                self.state = State::Room;
            } else {
                self.open_hub();
            }
            self.auto_exit(&format!("matchup failed: {e}"));
            return;
        }
        if let Some(ready) = mx.snap.ready.clone()
            && !self.hold_for_shot
        {
            let mx = self.mx.take().expect("matchup");
            self.start_synced(ready, &mx);
            return;
        }
        // both asked for a rematch and brought the same: nothing to look at
        if mx.same
            && !mx.snap.accepted
            && let Some(v) = &mx.snap.view
            && v.phase == "confirm"
            && self.tick >= mx.auto_confirm_at + 60
            && mx.snap.verdict() != Some(VerdictKind::Blocked)
        {
            let set = picked_set(v);
            if set.is_some() && LAST_SET.lock().is_ok_and(|l| *l == set) {
                mx.auto_confirm_at = self.tick;
                mx.driver.accept();
            }
        }
        // auto mode: confirm unless BLOCKED; leave when our own fighter is blocked
        if self.auto.is_some() {
            let tick = self.tick;
            let mut exit = None;
            if let Some(v) = &mx.snap.view {
                let blocked = mx.snap.verdict() == Some(VerdictKind::Blocked);
                let mine_blocked = mx
                    .snap
                    .mine
                    .as_ref()
                    .and_then(|m| m.profile.as_ref())
                    .is_some_and(|p| p.blocked());
                // harness: RUGEN_HARNESS_NO_CONFIRM keeps the confirm step on screen
                if v.phase == "confirm"
                    && !mx.snap.accepted
                    && !blocked
                    && tick >= mx.auto_confirm_at + 120
                    && std::env::var_os("RUGEN_HARNESS_NO_CONFIRM").is_none()
                {
                    mx.auto_confirm_at = tick;
                    mx.driver.accept();
                }
                if blocked && mine_blocked && mx.verdict_ticks == 1 {
                    let reasons = v
                        .verdict
                        .as_ref()
                        .map(|v| v.reasons.join("; "))
                        .unwrap_or_default();
                    exit = Some(format!("BLOCKED: {reasons}"));
                }
                if mx.verdict_ticks == 1
                    && let Some(verdict) = &v.verdict
                {
                    let names: Vec<String> = v
                        .fighters
                        .iter()
                        .flatten()
                        .map(|c| c.decl.name.clone())
                        .collect();
                    println!(
                        "MATCHUP: {}  →  {}",
                        names.join(" vs "),
                        verdict.kind.label()
                    );
                    for r in &verdict.reasons {
                        println!("  - {r}");
                    }
                }
            }
            if let Some(m) = exit {
                self.auto_exit(&m);
            }
        }
    }

    /// The opponent's name in `mx`, where we play `side`.
    fn foe_name(&self, mx: &Mx, side: usize) -> String {
        let id = mx.players[1 - side.min(1)];
        self.room
            .as_ref()
            .and_then(|r| r.members.iter().find(|m| m.profile.id == id))
            .map_or_else(|| mx.foe.clone(), |m| badge_name(&m.profile))
    }

    /// Every file is here and the relay ticket arrived: VS screen, then the fight.
    fn start_synced(&mut self, ready: crate::matchup::Ready, mx: &Mx) {
        let v = &ready.view;
        if let Ok(mut s) = STARTED.lock() {
            s.push(v.id);
        }
        if let Ok(mut r) = RESUME.lock() {
            let quick = mx.quick.clone().filter(|_| self.quick_rooms);
            if let (Some(code), Ok(mut q)) = (&quick, QUICK_ROOM.lock()) {
                q.clone_from(code);
            }
            *r = Some((self.client.clone(), self.my_id(), mx.room.clone().or(quick)));
        }
        if let Ok(mut l) = LAST_SET.lock() {
            *l = picked_set(v);
        }
        let [p1, p2, stage] = ready.defs.clone();
        let m = OnlineMatch {
            server: self.client.server.clone(),
            match_id: v.id,
            players: mx.players,
            my_side: usize::from(v.side == 2),
            ranked: v.ranked,
            spectator: v.side > 2,
            rules: v.rules.clone(),
            fight: ready.fight.clone(),
            foe: self.foe_name(mx, usize::from(v.side == 2)),
            server_name: self.server_name(),
        };
        self.status = t("online.match_starting").into();
        let side = |def: &PathBuf| {
            let (name, img) = crate::game::char_card(def);
            Portrait::new(name, img.map(|(w, h, rgba)| (w, h, rgba, [0, 0])))
        };
        let (p1, p2, teams) = crate::play::room_sides(&v.rules, [p1, p2], &ready.partners);
        let mut portraits = [side(&p1), side(&p2)];
        let bout = cardedit::Bout {
            match_id: m.match_id,
            players: m.players,
            my_side: m.my_side,
            ranked: m.ranked,
            spectator: m.spectator,
        };
        portraits[0].meeting = self.cards_of(&bout, mx.room.as_deref()).map(Box::new);
        let setup = FightSetup {
            sim: ready.fight.online().in_room(&v.rules),
            life: None,
            p1,
            p2,
            stage: Some(stage),
            ai: [0, 0],
            net: Some(NetMode::Relay {
                server: base_url(&self.client.server),
                ticket: ready.ticket.clone(),
                websocket_only: self.config.net.websocket_only,
            }),
            tutorial: false,
            ids: [String::new(), String::new()],
            mode: None,
            fighter_size: None,
            arena_ai: None,
            round_time: None,
            teams,
            run: None,
            // both peers, spectators and the server's re-simulation derive it
            seed: Some(rugen_sim::headless::online_seed(v.id)),
        };
        self.used_ticket = Some(ready.ticket.session);
        self.pending_versus = Some((setup, portraits));
        self.started = Some(m);
    }

    /// A fighter card for the matchup screen.
    fn card_json(
        &mut self,
        card: Option<&FighterCard>,
        local: Option<&PathBuf>,
        status: &str,
    ) -> Value {
        let Some(c) = card else {
            return json!({ "present": false, "status": status, "has_portrait": false });
        };
        let d = &c.decl;
        let key = format!("card_{}", crate::matchup::short(&d.fingerprint));
        if !self.mem.contains_key(&key) {
            let img = local
                .and_then(|p| crate::uiscreen::load_image(p).ok())
                .or_else(|| {
                    d.portrait
                        .as_deref()
                        .and_then(rugen_net::online::b64_decode)
                        .and_then(|b| crate::uiscreen::decode_webp(&b).ok())
                });
            self.mem
                .insert(key.clone(), img.unwrap_or((0, 0, Vec::new())));
        }
        let has_portrait = self.mem.get(&key).is_some_and(|(w, _, _)| *w > 0);
        let p = d.profile.clone().unwrap_or_default();
        let is_official = self.trust_of(&self.client.server).is_official();
        let here = if is_official {
            t("online.official")
        } else {
            t("online.this_server")
        };
        let mut rating = match &c.rating {
            Some(r) if r.games > 0 => tf(
                "online.here_rating_games",
                &[("here", &here), ("rating", &r.rating), ("games", &r.games)],
            ),
            _ => tf("online.here_unrated", &[("here", &here)]),
        };
        if !is_official && let Some((r, g)) = official::rating(&d.fingerprint) {
            rating = tf(
                "online.rating_official_r_g",
                &[("rating", &rating), ("r", &r), ("g", &g)],
            );
        }
        let official_block = self.feed_block(&d.fingerprint);
        let name = d.name.to_uppercase();
        let len = name.chars().count();
        json!({
            "present": true,
            "name": name,
            "long": len > 14,
            // matchup header: three sizes so any name fits its column
            "name_big": len <= 10,
            "name_mid": (11..=17).contains(&len),
            "name_small": len > 17,
            "author": if d.author.is_empty() { t("online.by_unknown").to_string() } else { tf("online.by_author", &[("author", &d.author.to_uppercase())]) },
            "portrait": format!("mem:{key}"),
            "has_portrait": has_portrait,
            "stats1": tf("online.stats_life_attack_defence", &[("life", &p.life), ("attack", &p.attack), ("defence", &p.defence)]),
            "stats2": tf("online.stats_supers_projectiles_throws", &[("supers", &p.supers), ("projectiles", &p.projectiles), ("throws", &p.throws)]),
            "stats3": tf("online.stats_best_hit_combo", &[("best_hit", &p.max_hit_damage), ("combo", &p.est_combo_damage)]),
            "power": tf("online.power_n", &[("power", &format!("{:.0}", p.power_score))]),
            "rating": rating,
            "verified": if official_block.is_some() { t("online.blocked_by_the_official_server") } else if p.blocked() { t("online.blocked_never_shared") } else if c.verified { t("online.files_checked_by_the_server") } else { t("online.waiting_for_the_server_check") },
            "official_block": official_block.as_ref().map(|w| tf("online.official_block", &[("why", &w)])).unwrap_or_default(),
            "has_official_block": official_block.is_some(),
            "size": format!("{:.1} MB", d.size as f64 / 1048576.0),
            "status": status,
            "flags": p.flags.iter().map(|f| f.code.to_uppercase()).collect::<Vec<_>>().join(" "),
        })
    }

    /// Why the official server blocks this fighter, where that counts.
    fn feed_block(&self, fingerprint: &str) -> Option<String> {
        official::blocked(fingerprint).filter(|_| !self.fight_rules().lenient())
    }

    /// One side's transfer / server check on the matchup panel: a short
    /// line and a 0-100 bar. `xfer` is this side's transfer (our upload,
    /// their download), `sending` names it.
    fn side_xfer(&self, card: Option<&FighterCard>, xfer: &[Xfer], sending: &str) -> Value {
        let Some(c) = card else {
            return json!({ "text": "", "pct": 0 });
        };
        let blocked = c.decl.profile.as_ref().is_some_and(|p| p.blocked())
            || self.feed_block(&c.decl.fingerprint).is_some();
        let failed = xfer.iter().any(|x| matches!(x.state, XferState::Failed(_)));
        let withheld = xfer.iter().any(|x| x.state == XferState::Withheld);
        let moving = !xfer.is_empty() && !xfer.iter().all(Xfer::finished);
        let frac = if xfer.is_empty() {
            0.0
        } else {
            xfer.iter().map(Xfer::fraction).sum::<f32>() / xfer.len() as f32
        };
        let (text, pct) = if blocked {
            (t("online.blocked").to_string(), 0)
        } else if failed {
            (
                tf("online.sending_failed", &[("sending", &sending)]),
                (frac * 100.0) as u32,
            )
        } else if withheld {
            (t("online.not_sent_no_online_consent").to_string(), 0)
        } else if moving {
            let pct = (frac * 100.0) as u32;
            (format!("{sending} {pct}%"), pct)
        } else if c.verified {
            (t("online.files_checked").to_string(), 100)
        } else {
            (
                t("online.waiting_for_server_check").to_string(),
                (frac * 100.0) as u32,
            )
        };
        json!({ "text": text, "pct": pct })
    }

    /// The `mx` block of the data context (matchup screen).
    fn matchup_json(&mut self) -> Value {
        let Some(snap) = self.mx.as_ref().map(|m| m.snap.clone()) else {
            return json!({});
        };
        let ranked = self.mx.as_ref().is_some_and(|m| m.ranked);
        let need_pick = self.mx.as_ref().is_some_and(|m| m.need_pick);
        let mut v = snap.view.clone().unwrap_or_default();
        // a team reads by all its names
        for i in 0..2 {
            let names: Vec<String> = v.team(i).map(|d| fit(&d.name, 14)).collect();
            if let Some(c) = v.fighters[i].as_mut().filter(|_| names.len() > 1) {
                c.decl.name = names.join(" + ");
            }
        }
        let v = v;
        let spectator = v.side > 2;
        let me = usize::from(v.side == 2);
        let opp = 1 - me;
        let phase = v.phase.as_str();
        let feed_counts = !self.fight_rules().lenient();
        let status_of = |i: usize| -> String {
            let Some(card) = &v.fighters[i] else {
                return t("online.picking").into();
            };
            let blocked = card.decl.profile.as_ref().is_some_and(|p| p.blocked())
                || feed_counts && official::blocked(&card.decl.fingerprint).is_some();
            if blocked {
                t("online.blocked").into()
            } else if v.ready[i] {
                t("teams.ready").into()
            } else if v.accepted[i] {
                t("online.confirmed").into()
            } else if phase == "pick" {
                t("fight.waiting").into()
            } else {
                t("online.deciding").into()
            }
        };
        let my_status = if snap.preparing {
            t("online.preparing_your_fighter").to_string()
        } else if need_pick {
            t("online.picking").to_string()
        } else {
            status_of(me)
        };
        let local = snap.mine_card.clone();
        let (left, right) = if spectator {
            (
                self.card_json(v.fighters[0].as_ref(), None, "P1"),
                self.card_json(v.fighters[1].as_ref(), None, "P2"),
            )
        } else {
            (
                self.card_json(v.fighters[me].as_ref(), local.as_ref(), &my_status),
                self.card_json(v.fighters[opp].as_ref(), None, &status_of(opp)),
            )
        };
        let verdict = v.verdict.clone();
        let kind = verdict.as_ref().map(|v| v.kind);
        let both = v.fighters.iter().all(Option::is_some);
        let mine_blocked = snap
            .mine
            .as_ref()
            .and_then(|m| m.profile.as_ref())
            .is_some_and(|p| p.blocked());
        let stamp = if both && kind.is_some() {
            official::verdict_stamp(&v)
        } else {
            Stamp::Unsigned
        };
        if let Stamp::Forged(e) = &stamp {
            log::warn!("online: verdict signature rejected: {e}");
        }
        let can_confirm = !spectator
            && phase == "confirm"
            && !snap.accepted
            && !(ranked && kind == Some(VerdictKind::Unbalanced));
        // the stat face-off: left = us (P1 when watching)
        let (li, ri) = if spectator { (0, 1) } else { (me, opp) };
        let stats = stat_rows(
            v.fighters[li]
                .as_ref()
                .and_then(|c| c.decl.profile.as_ref()),
            v.fighters[ri]
                .as_ref()
                .and_then(|c| c.decl.profile.as_ref()),
        );
        let (left_xfer, right_xfer) = if spectator {
            (
                self.side_xfer(v.fighters[0].as_ref(), &[], ""),
                self.side_xfer(v.fighters[1].as_ref(), &[], ""),
            )
        } else {
            (
                self.side_xfer(
                    v.fighters[me].as_ref(),
                    &snap.uploads,
                    t("online.sending_fighter"),
                ),
                self.side_xfer(
                    v.fighters[opp].as_ref(),
                    &snap.downloads,
                    t("online.receiving_fighter"),
                ),
            )
        };
        let state_of = |s: String| s.trim_end_matches('.').to_string();
        let (left_state, right_state) = if spectator {
            (status_of(0), status_of(1))
        } else {
            (my_status.clone(), status_of(opp))
        };
        // a short rule only when this verdict needs something from someone
        let both_ok = v.accepted.iter().all(|a| *a);
        let rule = match kind {
            _ if spectator || !both => "",
            Some(VerdictKind::Blocked) if mine_blocked => t("online.your_fighter_is_blocked"),
            Some(VerdictKind::Blocked) => t("online.their_fighter_is_blocked"),
            Some(VerdictKind::Unbalanced) if ranked => t("online.ranked_needs_a_fair_fight"),
            Some(VerdictKind::Unbalanced) if !both_ok => t("online.unbalanced_both_must_accept"),
            _ => "",
        };
        let note = if snap.verdict_changed {
            t("online.the_verdict_changed_confirm_again").to_string()
        } else if !snap.notice.is_empty() {
            snap.notice.to_uppercase()
        } else {
            rule.to_string()
        };
        let room = self.mx.as_ref().and_then(|m| m.room.clone());
        let stage = stage_line(&v, spectator);
        json!({
            "stage": stage,
            "title": if spectator { t("online.watching").to_string() } else if ranked { tf("online.ranked_matchup_scope", &[("scope", &if self.trust_of(&self.client.server).is_official() { t("online.official") } else { t("online.community") })]) } else { t("online.matchup").to_string() },
            "left": left,
            "right": right,
            "left_tag": if spectator { "P1" } else { t("online.you") },
            "right_tag": if spectator { "P2" } else { t("select.opponent") },
            "has_verdict": both && kind.is_some(),
            "pending": !both || kind.is_none(),
            "verdict": kind.map(|k| k.label()).unwrap_or(""),
            "fair": both && kind == Some(VerdictKind::Fair),
            "unbalanced": both && kind == Some(VerdictKind::Unbalanced),
            "blocked": both && kind == Some(VerdictKind::Blocked),
            "stamp": if both && kind.is_some() { stamp.label(t("online.verdict")) } else { String::new() },
            "stamp_official": stamp.is_official(),
            "stamp_other": both && kind.is_some() && !stamp.is_official(),
                        "can_confirm": can_confirm,
            // the stamp already says UNBALANCED; the label must fit its button
            "confirm_label": if kind == Some(VerdictKind::Unbalanced) { t("online.accept") } else { t("online.confirm") },
            "can_change": !spectator && matches!(phase, "pick" | "confirm" | "") && !snap.preparing,
            "changed": snap.verdict_changed,
            "notice": if snap.verdict_changed { t("online.the_verdict_changed_confirm_again").to_string() } else { snap.notice.to_uppercase() },
            "has_notice": !snap.notice.is_empty() || snap.verdict_changed,
            "st": stats,
            "left_xfer": left_xfer,
            "right_xfer": right_xfer,
            "left_state": state_of(left_state),
            "right_state": state_of(right_state),
            "note": note,
            "has_note": !note.is_empty(),
            "pending_label": if both { t("online.judging") } else { t("online.waiting_for_picks") },
            "conn": if spectator { json!({ "line": t("online.watching"), "high_ping": false, "sub": "" }) } else { self.conn_json(ranked, room.as_deref()) },
        })
    }

    /// Ask every listed server for its info, measure the round trip and
    /// have it sign a fresh nonce (who holds which key).
    fn probe_servers(&mut self) {
        for (i, row) in self.servers.iter_mut().enumerate() {
            let c = OnlineClient::new(&row.addr, None);
            row.nonce = official::nonce();
            let nonce = row.nonce.clone();
            self.jobs.push(Job::Info(
                i,
                row.nonce.clone(),
                Pending::spawn(move || {
                    let (info, extra) = c.info_extra()?;
                    let ping = c.ping()?;
                    let id = if info.key.is_some() {
                        c.identity(&nonce).or_else(|_| c.identity(&nonce)).ok()
                    } else {
                        None
                    };
                    Ok((info, extra, ping, id))
                }),
            ));
        }
    }

    /// Use a server: account (register on first use, or the PROFILE page
    /// when it has named accounts and we hold none), presence socket.
    /// A hub action waiting in `pending_action` runs once connected.
    fn connect(&mut self, server: &str) {
        // a community server says who it is before anything else goes there
        if let Some(row) = self
            .servers
            .iter_mut()
            .find(|r| r.addr == server && !r.official && r.info.is_none())
        {
            row.error = false;
            self.after_probe = Some(server.to_string());
            if !self.jobs.iter().any(|j| matches!(j, Job::Info(..))) {
                self.probe_servers();
            }
            return;
        }
        self.connect_now(server);
    }

    fn connect_now(&mut self, server: &str) {
        // fighters travel as .rgc files with rugen-fp-2 fingerprints since API 5
        if let Some(i) = self.servers.iter().position(|r| r.addr == server)
            && let Some(d) = self.version_dialog(i)
        {
            self.pending_action = None;
            self.dialog = Some(d);
            return;
        }
        match self.identity(server) {
            Identity::Fine => {}
            Identity::Stranger if self.auto.is_some() => {
                self.fail("register", t("online.stranger_body"));
                return;
            }
            Identity::MovedFrom(_) if self.auto.is_some() => {}
            _ => {
                self.dialog = self.identity_dialog(server);
                return;
            }
        }
        // the first time on a server: may our fighters go there?
        if self.auto.is_none()
            && !self.profile.consents(server, self.server_days(server))
            && !self.consent_declined.contains(server)
        {
            self.dialog = Some(self.consent_dialog(server));
            return;
        }
        let (id, key) = self.key_to_send(server);
        // a server with named accounts: create one or log in first (the
        // `rugen play --server` harness keeps registering anonymously)
        if key.is_empty()
            && self.auto.is_none()
            && self.has_accounts(server)
            && let Some(i) = self.servers.iter().position(|r| r.addr == server)
        {
            self.presence = None;
            self.client = OnlineClient::new("", None);
            self.connect_after = true;
            self.open_account(i);
            return;
        }
        let consent = self.consent_for(server);
        if official::same_server(&self.client.server, server) && self.client.key.is_some() {
            self.client.consent = consent;
            self.run_pending();
            return;
        }
        let mut client = OnlineClient::new(server, (!key.is_empty()).then_some(key));
        client.consent = consent;
        self.open_session(client, id);
    }

    /// Talk to a server as `client` (account `id`; no key: register one).
    fn open_session(&mut self, client: OnlineClient, id: u64) {
        let server = client.server.clone();
        self.client = client;
        self.me = None;
        self.error.clear();
        self.status = tf(
            "online.connecting_to",
            &[("server", &self.server_label(&server).to_uppercase())],
        );
        // no official feed yet (official server unreachable): its mirror here
        if official::feed().is_none() && !official::is_official_addr(&server) {
            self.fetch_truth(Some(&server));
        }
        if self.client.key.is_none() {
            let mut c = self.client.clone();
            self.jobs
                .push(Job::Register(Pending::spawn(move || c.register())));
        } else {
            self.presence = Presence::spawn(&self.client).ok();
            let c = self.client.clone();
            self.jobs
                .push(Job::Me(Pending::spawn(move || c.profile(id))));
            self.run_pending();
        }
    }

    /// The status line still says CONNECTING TO this server (or the match).
    fn connecting_status(&self) -> bool {
        self.status
            == tf(
                "online.connecting_to",
                &[(
                    "server",
                    &self.server_label(&self.client.server).to_uppercase(),
                )],
            )
            || self.status == t("watch.connecting_to_the_match")
    }

    /// Days `server` keeps the fighters it receives (0: it does not say).
    fn server_days(&self, server: &str) -> u32 {
        self.servers
            .iter()
            .find(|r| official::same_server(&r.addr, server))
            .and_then(|r| r.info.as_ref())
            .map_or(0, |i| i.pkg_days)
    }

    /// Whether our fighters may be uploaded to `server`: the player agreed
    /// in the consent dialog (`rugen play --server`: `--consent`, else the
    /// profile).
    fn consent_for(&self, server: &str) -> bool {
        if let Some(c) = self.auto.as_ref().and_then(|a| a.consent) {
            return c;
        }
        self.profile.consents(server, self.server_days(server))
    }

    /// PROFILE → WITHDRAW: forget the consent for `server` (saved), stop
    /// uploading there now, and do not ask again this session.
    fn withdraw_consent(&mut self, server: &str) {
        self.profile.online_consent.remove(server);
        self.profile.save(&self.root);
        self.consent_declined.insert(server.to_string());
        if official::same_server(&self.client.server, server) {
            self.client.consent = false;
        }
        self.notice(
            t("online.consent_withdrawn"),
            t("online.nothing_more_goes_to_this_server"),
        );
    }

    /// Our fighter cannot play here: offer the copy that can, then follow
    /// its making.
    fn poll_fitting(&mut self) {
        if let Some(mx) = self.mx.as_ref().filter(|m| !m.snap.preparing)
            && self.auto.is_none()
            && self.dialog.is_none()
            && !self.want_select
            // (where every fighter comes one way, a copy would not be used)
            && !self.fight_rules().lenient()
            && let Some(m) = mx.snap.mine.clone()
        {
            let unfair = mx.snap.verdict() == Some(VerdictKind::Unbalanced);
            self.fitting.look(&m, unfair);
        }
        // harness: RUGEN_HARNESS_FIT=<fighter> shows the offer without a match
        if self.tick == 30
            && let Ok(id) = std::env::var("RUGEN_HARNESS_FIT")
            && let Some(e) = self.lib.find_char(&id)
            && let Ok((dir, m)) = self.lib.prepare_char(&e)
            && let Some(d) = self.lib.declare(&dir, &m)
        {
            self.fitting.look(&d, false);
        }
        if self.dialog.is_some() && !self.fitting.busy() {
            return;
        }
        if let Some(say) = self.fitting.step() {
            self.dialog = Some(Dialog {
                kicker: t("online.fit_kicker").into(),
                title: say.title,
                body: say.body,
                primary: say.primary,
                secondary: say.secondary,
                ..Default::default()
            });
        }
    }

    /// The online consent dialog for `server`.
    fn consent_dialog(&self, server: &str) -> Dialog {
        let days = match self.server_days(server) {
            0 => crate::uiscreen::CONSENT_DAYS,
            d => d,
        };
        let name = self
            .servers
            .iter()
            .position(|r| official::same_server(&r.addr, server))
            .map_or_else(|| server.to_uppercase(), |i| self.row_name(i));
        Dialog {
            kicker: tf("online.online_play_server", &[("server", &fit(&name, 22))]),
            title: t("online.your_fighters_go_online").into(),
            body: consent_text(days),
            primary: (t("online.i_agree").into(), format!("consent:yes:{server}")),
            secondary: Some((t("online.not_now").into(), format!("consent:no:{server}"))),
            ..Default::default()
        }
    }

    /// The hub action that waited for the connection.
    fn run_pending(&mut self) {
        if let Some(a) = self.pending_action.take() {
            self.run_action(&a);
        }
    }

    /// QUICK MATCH / RANKED / ROOMS / LEADERBOARD on the connected server.
    fn run_action(&mut self, a: &str) {
        self.arena = self.arena_open();
        match a {
            "arena" => {
                self.progress = None;
                self.enter_arena();
            }
            "replays" => {
                self.state = State::Replays;
                self.rp_note.clear();
                // the last match we played on this server
                let mine = last_played(&self.root)
                    .filter(|p| official::same_server(&p.server, &self.client.server));
                if self.rp_shared.as_ref().map(|r| r.match_id) != mine.map(|p| p.match_id) {
                    self.rp_shared = None;
                }
                self.ui.set_input("rp_code", &self.rp_typed);
                self.pending_focus_key = Some("rp_code".into());
            }
            "quick" => self.enter_queue(false),
            "ranked" => {
                // rankings belong to named accounts (servers that have them)
                let named = self.me.as_ref().is_none_or(|m| m.verified);
                let server = self.client.server.clone();
                if !named && self.auto.is_none() && self.has_accounts(&server) {
                    if let Some(i) = self.servers.iter().position(|r| r.addr == server) {
                        self.connect_after = true;
                        self.pending_action = Some("ranked".into());
                        self.open_account(i);
                        self.notice(
                            t("online.ranked_needs_a_username"),
                            t("online.claim_this_account_it_keeps"),
                        );
                    }
                    return;
                }
                self.enter_queue(true);
            }
            "lobby" => {
                self.state = State::Lobby;
                self.ui.set_focus(None);
                // a fresh list (the first one focuses its top room)
                self.rooms.clear();
                let c = self.client.clone();
                self.jobs.push(Job::Rooms(Pending::spawn(move || {
                    Ok((c.rooms()?, c.live_matches().unwrap_or_default()))
                })));
            }
            "board" => {
                self.board_season = None;
                self.board_seasons.clear();
                self.board_fighters = false;
                self.board_fighter = None;
                self.state = State::Board;
                self.fetch_board();
            }
            // a `rugen://server/<host>/room/<code>` link: the room, to play
            _ if a.starts_with("join:") => {
                self.password.clear();
                let code = a["join:".len()..].to_string();
                self.typed = code.clone();
                self.join(code, false);
            }
            // a `rugen://watch/<code>` link: the room, as a spectator
            _ if a.starts_with("watch:") => {
                self.password.clear();
                self.join(a["watch:".len()..].to_string(), true);
            }
            _ => log::warn!("online: unknown hub action {a:?}"),
        }
    }

    /// Why server row `i` cannot be used by this game, as a dialog.
    fn version_dialog(&self, i: usize) -> Option<Dialog> {
        let r = self.servers.get(i)?;
        let info = r.info.as_ref()?;
        let mine = rugen_proto::API_VERSION;
        if info.serves(mine) {
            return None;
        }
        let me = rugen_proto::release_of(mine).to_uppercase();
        let name = fit(&self.row_name(i), 22);
        let (title, body) = if info.api < mine {
            let old = rugen_proto::release_of(info.api).to_uppercase();
            (
                tf(
                    "online.server_runs_an_older_rugen",
                    &[("name", &name), ("old", &old)],
                ),
                tf(
                    "online.your_game_is_older_server_body",
                    &[("me", &me), ("old", &old)],
                ),
            )
        } else {
            (
                tf("online.server_runs_a_newer_rugen", &[("name", &name)]),
                tf("online.your_game_is_newer_server_body", &[("me", &me)]),
            )
        };
        Some(Dialog {
            kicker: t("online.cant_play_on_this_server").into(),
            title,
            body,
            details: tf(
                "online.server_api_details",
                &[
                    (
                        "api",
                        &if info.api_min > 0 && info.api_min != info.api {
                            format!("{}-{}", info.api_min, info.api)
                        } else {
                            info.api.to_string()
                        },
                    ),
                    (
                        "server",
                        &if info.version.is_empty() {
                            String::new()
                        } else {
                            tf(
                                "online.comma_server_version",
                                &[("version", &info.version.to_uppercase())],
                            )
                        },
                    ),
                    ("mine", &mine),
                ],
            ),
            primary: (t("online.other_servers").into(), "dialog:close".into()),
            secondary: Some((t("online.details").into(), "dialog:details".into())),
            ..Default::default()
        })
    }

    /// A notice in the corner (no RETRY).
    fn notice(&mut self, title: &str, body: &str) {
        self.toast = Some(Toast {
            title: title.into(),
            body: body.into(),
            retry: None,
            error: false,
            at: self.tick,
        });
    }

    /// An error in the corner, with RETRY when `retry` is an action.
    fn problem(&mut self, title: String, body: String, retry: Option<String>) {
        self.toast = Some(Toast {
            title,
            body,
            retry,
            error: true,
            at: self.tick,
        });
    }

    fn server_name(&self) -> String {
        self.servers
            .iter()
            .find(|r| r.addr == self.client.server)
            .and_then(|r| r.info.as_ref())
            .map(|i| i.name.clone())
            .unwrap_or_else(|| self.server_label(&self.client.server))
    }

    /// The first time in after making an account on a server whose host chose
    /// the mechanics: say which they are. Never again after that.
    fn tell_fight_rules(&mut self) {
        let inside = matches!(self.state, State::Lobby | State::Room | State::Queue)
            // (before the search: a ranked match there asks for nothing)
            || self.state == State::Arena;
        if !inside || self.dialog.is_some() || self.auto.is_some() {
            return;
        }
        // (they may not have come yet)
        if self.fight_rules().official()
            || self.profile.rules_due.remove(&self.client.server).is_none()
        {
            return;
        }
        self.profile.save(&self.root);
        self.dialog = Some(self.rules_dialog(0));
    }

    fn rules_dialog(&self, page: usize) -> Dialog {
        let rules = self.fight_rules();
        let pages = rules.pages();
        let page = page.min(pages.len().saturating_sub(1));
        let last = page + 1 >= pages.len();
        let ok = (t("common.ok").to_string(), "dialog:close".to_string());
        let (title, body) = pages.get(page).cloned().unwrap_or_default();
        Dialog {
            kicker: t("fightrules.kicker").into(),
            title,
            body,
            primary: if last {
                ok.clone()
            } else {
                (
                    t("fightrules.more").into(),
                    format!("fightrules:{}", page + 1),
                )
            },
            secondary: (!last).then_some(ok),
            ..Default::default()
        }
    }

    /// The mechanics of the server we are on.
    fn fight_rules(&self) -> FightRules {
        self.servers
            .iter()
            .find(|r| r.addr == self.client.server)
            .map(|r| r.fight.clone())
            .unwrap_or_default()
    }

    fn server_ping(&self) -> Option<u32> {
        self.servers
            .iter()
            .find(|r| r.addr == self.client.server)
            .and_then(|r| r.ping)
    }

    /// Character this player brings online: `profile.main_char`, else `[net] p1`, else the first installed.
    fn my_char(&self) -> String {
        let want = if self.profile.main_char.trim().is_empty() {
            self.config.net.p1.clone()
        } else {
            self.profile.main_char.clone()
        };
        if self.lib.find_char(&want).is_some() {
            return want;
        }
        self.lib
            .chars()
            .first()
            .map(|e| e.id.clone())
            .unwrap_or(want)
    }

    /// The name others see: the username on this server, else the profile name.
    fn my_name(&self) -> String {
        match &self.me {
            Some(m) if m.verified => m.name.to_uppercase(),
            _ => self
                .profile
                .online_names
                .get(&self.client.server)
                .unwrap_or(&self.profile.name)
                .to_uppercase(),
        }
    }

    fn my_id(&self) -> u64 {
        self.me.as_ref().map_or_else(
            || account_for(&self.profile, &self.config, &self.client.server).0,
            |m| m.id,
        )
    }

    /// The server's estimate of the round trip to the opponent.
    fn est_ping(&self) -> Option<u32> {
        self.room.as_ref().and_then(|r| r.est_ping_ms).or_else(|| {
            self.queue
                .as_ref()
                .and_then(|q| q.found.as_ref())
                .and_then(|m| m.est_ping_ms)
        })
    }

    /// Matchup screen, bottom left: how the match will connect, on one
    /// line (`DIRECT 492 MS  DELAY 7F`), whether the ping is high, and the
    /// small line under it (room, mode, what the path reveals).
    fn conn_json(&self, ranked: bool, room: Option<&str>) -> Value {
        let direct = self.config.net.direct;
        let how = if direct {
            t("online.direct")
        } else {
            t("online.relayed")
        };
        let ping = self.est_ping();
        let line = match ping {
            Some(ms) => {
                let d = self
                    .config
                    .net
                    .input_delay
                    .frames(Some(ms), &self.config.net.delay_policy());
                tf(
                    "online.how_ms_delay_frames",
                    &[("how", &how), ("ms", &ms), ("frames", &d)],
                )
            }
            None => how.to_string(),
        };
        let mut sub = Vec::new();
        match room {
            Some(code) => sub.push(tf("online.room_n", &[("code", &code)])),
            None => sub.push(t("online.quick_match").into()),
        }
        sub.push(
            if ranked {
                t("online.ranked")
            } else {
                t("online.casual")
            }
            .into(),
        );
        sub.push(if direct {
            t("online.peer_to_peer_opponent_sees_your_ip").into()
        } else {
            t("online.relayed_through_the_server").into()
        });
        json!({
            "line": line,
            "high_ping": ping.is_some_and(|ms| ms > HIGH_PING_MS),
            "sub": sub.join(" · "),
        })
    }

    /// Display name of server row `i`.
    fn row_name(&self, i: usize) -> String {
        self.servers
            .get(i)
            .map(|r| match (&r.info, &r.public) {
                (Some(i), _) => i.name.clone(),
                (None, Some(name)) => name.clone(),
                (None, None) => official::host_label(&r.addr).to_string(),
            })
            .unwrap_or_default()
            .to_uppercase()
    }

    /// Why server row `i` cannot be played on: (row tag, one line), `None`
    /// when it can (or is still being asked).
    fn row_problem(&self, i: usize) -> Option<(String, String)> {
        let r = self.servers.get(i)?;
        if r.error {
            let known = !r.official && self.profile.online_keys.contains_key(&r.addr);
            let line = if known {
                t("online.offline_looking_for_it")
            } else {
                t("online.offline_cant_reach_it")
            };
            return Some((String::new(), line.into()));
        }
        version_problem(r.info.as_ref()?)
    }

    /// Server row `i` answered and runs this version.
    fn row_usable(&self, i: usize) -> bool {
        self.servers.get(i).is_some_and(|r| r.info.is_some()) && self.row_problem(i).is_none()
    }

    /// The tag a server wears: OFFICIAL (proven), UNVERIFIED (claims it
    /// without the key), nothing for community servers.
    fn row_tag(&self, i: usize) -> (&'static str, &'static str) {
        match self.servers.get(i) {
            Some(r) if r.trust == Trust::Impostor => (t("online.unverified"), "amber"),
            Some(r) if r.official => (t("online.official"), "red"),
            _ => ("", ""),
        }
    }

    /// The colour server row `i` wears.
    fn row_color(&self, i: usize) -> Option<&'static str> {
        let r = self.servers.get(i)?;
        match r.trust {
            // the built-in address, whatever its key says (the tag tells)
            _ if r.official => Some(OFFICIAL_COLOR),
            Trust::Impostor => None,
            _ => r.color,
        }
    }

    /// BOTS stands in the create form (a bracket has its own seats to
    /// watch): the server we are on completes brackets with them.
    fn form_open(&self) -> bool {
        let here = |r: &&ServerRow| r.addr == self.client.server;
        let knows = self.servers.iter().find(here).is_some_and(|r| r.open_rooms);
        match (&self.editing, &self.room) {
            (Some(_), Some(r)) => r.open.is_some(),
            _ => knows && self.form.tournament == 0,
        }
    }

    /// Players a 3D arena holds in the room being made (0: none there).
    fn form_arenas(&self) -> usize {
        let here = |r: &&ServerRow| r.addr == self.client.server;
        self.servers.iter().find(here).map_or(0, |r| r.arenas)
    }

    /// A bracket the server completes with bots.
    fn form_bots(&self) -> bool {
        self.editing.is_none()
            && self.form.tournament > 0
            && self
                .servers
                .iter()
                .any(|r| r.bots && r.addr == self.client.server)
    }

    /// The colour of the server we are on.
    fn here_color(&self) -> Option<&'static str> {
        let here = |r: &ServerRow| r.addr == self.client.server;
        self.row_color(self.servers.iter().position(here)?)
    }

    /// This device's name and rank on server row `i` (header chip).
    fn chip_text(&self, i: usize) -> String {
        let Some(row) = self.servers.get(i) else {
            return self.profile.name.to_uppercase();
        };
        let connected = official::same_server(&self.client.server, &row.addr);
        let name = match self.acct_state(i) {
            AcctState::Named(n) => format!("{} ✓", n.to_uppercase()),
            AcctState::None if self.has_accounts(&row.addr) => {
                return t("profile.not_logged_in").into();
            }
            _ => self.profile.name.to_uppercase(),
        };
        let rank = match (&self.me, connected) {
            (Some(me), true) => Some(format!("{} {}", self.tier(&me.rank), me.rating)),
            _ => self
                .profile
                .online_ranks
                .get(&row.addr)
                .map(|r| format!("{} {}", self.tier(&r.rank), r.rating)),
        };
        match rank {
            Some(r) => format!("{} · {r}", fit(&name, 16)),
            None => fit(&name, 20),
        }
    }

    /// Key hint caps for the footer: `(key, label)`.
    fn hints(&self) -> Vec<(String, String)> {
        let key = |a: &str| self.keys.get(a).map(|k| k.to_uppercase());
        let mut h: Vec<(String, String)> = Vec::new();
        let mut push = |k: Option<String>, label: &str| {
            if let Some(k) = k {
                h.push((k, label.to_string()));
            }
        };
        let enter = Some("ENTER".to_string());
        let esc = Some("ESC".to_string());
        if self.dialog.is_some() || self.after.is_some() {
            push(enter, t("common.ok"));
            push(esc, t("common.close"));
            return h;
        }
        match self.state {
            State::Servers | State::AddServer => {
                push(enter, t("common.select"));
                // phones have the card's button, and need the room
                if self.servers.get(self.sel).is_some_and(|r| !r.official)
                    && !crate::touch::enabled()
                {
                    push(Some("DEL".into()), t("online.remove"));
                }
                push(key("profile"), t("title.profile"));
                push(esc, t("common.back"));
            }
            State::Lobby => {
                // a full room playing a streamed match, or a live match row: ENTER watches
                let row = self
                    .ui
                    .focused()
                    .and_then(|f| f.strip_prefix("lobby_list["))
                    .and_then(|f| f.split(']').next())
                    .and_then(|i| i.parse::<usize>().ok());
                let watches = row.is_some_and(|i| match self.rooms.get(i) {
                    Some(r) => r.live_match > 0 && r.players >= 2,
                    None => i - self.rooms.len() < self.lives.len(),
                });
                push(
                    enter,
                    if watches {
                        t("online.watch")
                    } else {
                        t("online.join")
                    },
                );
                push(key("watch"), t("online.watch"));
                push(key("create"), t("online.create"));
                push(esc, t("common.back"));
            }
            State::Room if self.in_bracket() => {
                let bk = self.bracket_json();
                if bk["can_start"].as_bool() == Some(true) {
                    push(enter, t("common.start"));
                } else if bk["live"].as_bool() == Some(true) {
                    push(enter, t("online.watch"));
                }
                if self.clipboard {
                    push(key("copy"), t("online.copy_code"));
                }
                push(esc, t("online.leave"));
            }
            State::Room => {
                let r = self.room.as_ref();
                let r = r.filter(|r| r.open.is_none());
                let host = r.is_some_and(|r| r.side == 1);
                if r.is_some_and(|r| r.opponent.is_some() && r.side <= 2) {
                    push(enter, t("online.rematch"));
                }
                if host && r.is_some_and(|r| r.opponent.is_some()) {
                    push(key("kick"), t("online.kick"));
                }
                if self.clipboard && self.room.is_some() {
                    push(key("copy"), t("online.copy_code"));
                }
                push(esc, t("online.leave"));
            }
            State::Create => {
                push(Some("@up".into()), "");
                push(Some("@down".into()), t("online.field"));
                push(Some("@left".into()), "");
                push(Some("@right".into()), t("common.change"));
                let on = match self.ui.focused() {
                    Some("cr_go") if self.editing.is_some() => t("options.save"),
                    Some("cr_go") => t("online.create"),
                    _ if self.ui.text_focused() => t("common.ok"),
                    _ => t("common.select"),
                };
                push(enter, on);
                push(esc, t("common.back"));
            }
            State::Join => {
                push(Some("A-Z 0-9".into()), t("online.type"));
                push(Some("BKSP".into()), t("online.erase"));
                if self.clipboard {
                    push(Some("CTRL V".into()), t("online.paste"));
                }
                push(enter, t("online.join"));
                push(esc, t("common.back"));
            }
            State::Profile => {
                if self.ui.text_focused() {
                    push(Some("TAB".into()), t("profile.next_field"));
                    push(Some("F2".into()), t("profile.show_password"));
                    push(enter, t("common.next"));
                } else {
                    push(enter, t("common.select"));
                }
                push(
                    esc,
                    if self.acct_link {
                        t("profile.account")
                    } else {
                        t("common.back")
                    },
                );
            }
            State::Board => {
                push(
                    Some("TAB".into()),
                    if self.board_fighters {
                        t("online.players")
                    } else {
                        t("online.fighters")
                    },
                );
                if self.board_seasons.len() > 1 {
                    push(Some("@left".into()), "");
                    push(Some("@right".into()), t("online.season"));
                }
                push(esc, t("common.back"));
            }
            State::Queue => push(esc, t("online.cancel")),
            State::Direct => {
                push(Some("@left".into()), "");
                push(Some("@right".into()), t("online.host_join"));
                push(enter, t("common.start"));
                push(esc, t("common.back"));
            }
            State::Invite => push(esc, t("common.back")),
            State::Matchup
            | State::Door
            | State::Arena
            | State::Card
            | State::Quests
            | State::Secret => {}
            State::Watch => push(esc, t("common.back")),
            State::History => push(esc, t("common.back")),
            State::Replays => {
                push(enter, t("online.watch"));
                if self.clipboard {
                    push(Some("CTRL V".into()), t("online.paste"));
                }
                push(esc, t("common.back"));
            }
        }
        if self.toast.as_ref().is_some_and(|t| t.retry.is_some()) {
            push(key("retry"), t("online.retry"));
        }
        h
    }

    /// Hub: one row per server, then `+ ADD SERVER`.
    fn servers_json(&self) -> Vec<Value> {
        let mut rows: Vec<Value> = (0..self.servers.len())
            .map(|i| {
                let r = &self.servers[i];
                let (tag, tone) = self.row_tag(i);
                let problem = self.row_problem(i);
                let (tag, tone) = match &problem {
                    Some((t, _)) if !t.is_empty() => (t.clone(), "grey"),
                    _ => (tag.to_string(), tone),
                };
                let sub = match (&problem, &r.info) {
                    (Some((_, line)), _) => line.clone(),
                    (None, Some(info)) => format!(
                        "{} · {}",
                        tn(info.online, "online.player_online", "online.online"),
                        tn(info.rooms, "online.room", "online.rooms")
                    ),
                    (None, None) => t("options.checking").into(),
                };
                let off = problem.is_some();
                json!({
                    "is_server": true,
                    "color": self.row_color(i),
                    "name": fit(&self.row_name(i), if tag.is_empty() { 19 } else { 13 }),
                    "tag": tag,
                    "tag_red": tone == "red",
                    "tag_amber": tone == "amber",
                    "tag_grey": tone == "grey",
                    "sub": sub,
                    "ping": if off { "--".to_string() } else { r.ping.map_or("...".into(), |p| format!("{p} MS")) },
                    "off": off,
                    "on": !off,
                    "selected": i == self.sel,
                    "action": format!("server:{i}"),
                })
            })
            .collect();
        rows.push(json!({ "is_add": true, "action": "online:add" }));
        rows
    }

    /// Hub: the selected server's panel.
    fn sel_json(&self) -> Value {
        let i = self.sel;
        if self.is_arena(i) && self.row_usable(i) {
            return self.arena_panel(i);
        }
        let Some(r) = self.servers.get(i) else {
            return json!({});
        };
        let info = r.info.as_ref();
        let problem = self.row_problem(i);
        let usable = self.row_usable(i);
        let (tag, tone) = match (r.official, &r.trust) {
            (_, Trust::Impostor) => (t("online.unverified"), "amber"),
            (_, Trust::Official) => (t("online.verified"), "green"),
            (true, _) => (t("online.official"), "red"),
            _ => (t("online.community"), "grey"),
        };
        let reason = match (&problem, info) {
            (Some(_), _) if r.error => {
                t("online.cant_reach_this_server_offline_or_wrong").to_string()
            }
            (Some((_, line)), _) => format!("{line}."),
            (None, None) => t("profile.asking_the_server").into(),
            _ => String::new(),
        };
        let connected = official::same_server(&self.client.server, &r.addr);
        let (rating, tier) = match (&self.me, connected) {
            (Some(me), true) => (me.rating.to_string(), me.rank.clone()),
            _ => self
                .profile
                .online_ranks
                .get(&r.addr)
                .map_or(("--".into(), t("online.not_ranked_yet").into()), |s| {
                    (s.rating.to_string(), s.rank.clone())
                }),
        };
        let last = LAST_RESULT
            .lock()
            .ok()
            .and_then(|l| {
                l.as_ref()
                    .map(|l| official::same_server(&l.server, &r.addr))
            })
            .unwrap_or(false);
        let last_line = if last {
            self.last_result_line()
        } else {
            String::new()
        };
        let motd = info
            .map(|i| i.motd.trim().to_uppercase())
            .unwrap_or_default();
        let mut said = Vec::new();
        if !r.fight.official() {
            said.push(r.fight.line());
        }
        if !motd.is_empty() {
            said.push(format!("\"{motd}\""));
        }
        json!({
            "index": i,
            "name": self.row_name(i),
            "color": self.row_color(i),
            "tag": tag,
            "tag_red": tone == "red",
            "tag_green": tone == "green",
            "tag_amber": tone == "amber",
            "tag_grey": tone == "grey",
            "motd": said.join(" / "),
            "has_motd": !said.is_empty(),
            "online": info.map_or("--".into(), |i| i.online.to_string()),
            "rooms": info.map_or("--".into(), |i| i.rooms.to_string()),
            "ping": if r.error { "--".into() } else { r.ping.map_or("--".into(), |p| p.to_string()) },
            "rated": rating != "--",
            "unrated": rating == "--",
            "rating": rating,
            "tier": tier,
            "usable": usable,
            "unusable": !usable,
            "removable": usable && !r.official && r.public.is_none() && self.pending_action.is_none(),
            "removable_off": !usable && !r.official && r.public.is_none() && self.pending_action.is_none(),
            "reason": reason,
            "has_reason": !reason.is_empty(),
            // the notice of an unusable server covers the usual place
            "hist_top": !usable,
            "retry": r.error,
            "versions": problem.is_some() && !r.error,
            "last_result": last_line,
            "has_last_result": !last_line.is_empty(),
            "busy": self.pending_action.is_some(),
            "busy_line": if self.pending_action.is_some() { tf("online.connecting_to_dots", &[("server", &self.row_name(i))]) } else { String::new() },
        })
    }

    /// PROFILE list: one card per server.
    fn accts_json(&self) -> Vec<Value> {
        (0..self.servers.len())
            .map(|i| {
                let addr = &self.servers[i].addr;
                let (tag, tone) = self.row_tag(i);
                let profile = self
                    .accounts
                    .get(addr)
                    .and_then(|v| v.info.as_ref())
                    .map(|a| &a.profile);
                let problem = self.row_problem(i);
                let offline = problem.is_some();
                let (status, side, ok) = match self.acct_state(i) {
                    AcctState::Named(n) => (
                        match profile {
                            Some(p) => format!(
                                "{} ✓ · {} {}",
                                fit(&n.to_uppercase(), 16),
                                p.rank,
                                p.rating
                            ),
                            None => format!("{} ✓", n.to_uppercase()),
                        },
                        t("profile.signed_in"),
                        true,
                    ),
                    AcctState::Anonymous if !self.has_accounts(addr) => {
                        (t("profile.anonymous_no_usernames_here").into(), "", false)
                    }
                    AcctState::Anonymous => (
                        t("profile.no_username_yet").into(),
                        t("profile.claim_arrow"),
                        false,
                    ),
                    AcctState::Checking => (t("options.checking").into(), "", false),
                    _ if offline => (
                        problem.map(|(_, line)| line).unwrap_or_default(),
                        "--",
                        false,
                    ),
                    AcctState::None if self.has_accounts(addr) => (
                        t("profile.no_account_yet").into(),
                        t("profile.set_up_arrow"),
                        false,
                    ),
                    AcctState::None => (t("profile.no_usernames_on_this_server").into(), "", false),
                };
                json!({
                    "name": fit(&self.row_name(i), if tag.is_empty() { 18 } else { 14 }),
                    "tag": tag,
                    "tag_red": tone == "red",
                    "tag_amber": tone == "amber",
                    "status": status,
                    "side": side,
                    "side_ok": ok,
                    "side_plain": !ok && !side.is_empty(),
                    "off": offline,
                    "on": !offline,
                    "selected": i == self.acct_server,
                    "action": format!("acct:open:{i}"),
                })
            })
            .collect()
    }

    /// PROFILE panel: the selected server's account, or its form.
    /// PROFILE's ONLINE CONSENT row for the selected server: what the
    /// player answered and the button that changes it.
    fn consent_json(&self) -> Value {
        let addr = self.acct_addr();
        let days = self.server_days(&addr);
        let given = self.profile.online_consent.get(&addr);
        let agreed = self.profile.consents(&addr, days);
        let kept = |d: u32| tn(d.max(1) as usize, "common.day", "common.days");
        let line = match given {
            Some(c) if agreed => tf(
                "profile.agreed_when_fighters_kept",
                &[
                    ("when", &when_text(c.at, now_secs())),
                    ("kept", &kept(c.days)),
                ],
            ),
            Some(_) => t("profile.the_terms_changed_agree_again").to_string(),
            None if self.consent_declined.contains(&addr) => {
                t("profile.not_now_this_session").to_string()
            }
            None => t("profile.nothing_is_uploaded_until_you_agree").to_string(),
        };
        json!({
            "show": !addr.is_empty(),
            "title": t("profile.online_consent"),
            "line": line,
            "agreed": agreed,
            "status": if agreed { t("profile.agreed") } else { t("profile.not_given") },
            "label": if agreed { t("profile.withdraw") } else { t("profile.agree") },
            "action": if agreed {
                format!("consent:withdraw:{addr}")
            } else {
                format!("consent:ask:{addr}")
            },
        })
    }

    fn acct_json(&self) -> Value {
        let i = self.acct_server;
        let addr = self.acct_addr();
        let view = self.accounts.get(&addr);
        let info = view.and_then(|v| v.info.as_ref());
        let profile = info.map(|a| &a.profile);
        let state = self.acct_state(i);
        let supported = self.has_accounts(&addr);
        let problem = self.row_problem(i);
        let offline = problem.is_some();
        let kind = self.acct_form;
        let named = matches!(state, AcctState::Named(_));
        let form = kind == AcctForm::Password
            || (supported && !offline && matches!(state, AcctState::None | AcctState::Anonymous));
        let details = named && !form && !self.acct_link;
        let name = match &state {
            AcctState::Named(n) => n.to_uppercase(),
            _ => String::new(),
        };
        let rating = profile
            .map(|p| {
                let badge = p
                    .last_season
                    .as_ref()
                    .map(|s| format!(" · S{} {}", s.season, s.tier))
                    .unwrap_or_default();
                tf(
                    "profile.rank_rating_best_w_l",
                    &[
                        ("rank", &self.tier(&p.rank)),
                        ("rating", &p.rating),
                        ("best", &p.best_rating),
                        ("wins", &p.wins),
                        ("losses", &p.losses),
                        ("badge", &badge),
                    ],
                )
            })
            .unwrap_or_default();
        let devices = info.map_or(0, |a| a.sessions);
        let note = match &state {
            _ if offline && !named => match &problem {
                Some(_) if self.servers.get(i).is_some_and(|r| r.error) => {
                    t("profile.this_server_is_offline_try_again").to_string()
                }
                Some((_, line)) => tf("profile.no_account_can_be_made_there", &[("line", &line)]),
                None => String::new(),
            },
            AcctState::Checking => t("profile.checking_your_account").into(),
            _ if !supported => t("profile.no_usernames_yet_anonymous_just_enter").into(),
            _ => String::new(),
        };
        let tabs: Vec<(&str, &str, AcctForm)> = match state {
            AcctState::Anonymous => vec![
                (AcctForm::Claim.title(), "acct:tab:claim", AcctForm::Claim),
                (AcctForm::Login.title(), "acct:tab:login", AcctForm::Login),
            ],
            _ if kind == AcctForm::Password => {
                vec![(
                    AcctForm::Password.title(),
                    "acct:tab:password",
                    AcctForm::Password,
                )]
            }
            _ => vec![
                (
                    AcctForm::Create.title(),
                    "acct:tab:create",
                    AcctForm::Create,
                ),
                (AcctForm::Login.title(), "acct:tab:login", AcctForm::Login),
            ],
        };
        let tab = |n: usize| {
            tabs.get(n).map_or(json!({ "show": false }), |(label, action, k)| {
                json!({ "show": true, "label": label, "action": action, "on": *k == kind, "off": *k != kind })
            })
        };
        let guest = match (&state, profile) {
            (AcctState::Anonymous, Some(p)) if kind == AcctForm::Claim => tf(
                "profile.your_guest_stats_move_to_this_account",
                &[
                    ("rank", &self.tier(&p.rank)),
                    ("rating", &p.rating),
                    (
                        "matches",
                        &tn(
                            (p.wins + p.losses) as usize,
                            "online.match",
                            "online.matches",
                        ),
                    ),
                ],
            ),
            _ => String::new(),
        };
        let error = if self.acct_error.is_empty() {
            view.map(|v| v.error.clone()).unwrap_or_default()
        } else {
            self.acct_error.clone()
        };
        let pass_rule = t("profile.pass_rule_create");
        json!({
            "server": self.row_name(i),
            "on_server": tf("profile.on_server", &[("server", &fit(&self.row_name(i), 18))]),
            "details": details,
            "form": form,
            "note": note,
            "has_note": !details && !form && !note.is_empty(),
            "name": name,
            "rating": rating,
            "devices": if named && devices > 0 { tf("profile.logged_in_on_devices", &[("devices", &tn(devices as usize, "common.device", "common.devices"))]) } else { String::new() },
            "hint": t("profile.log_in_on_your_other_devices_hint"),
            "enter": self.connect_after && !matches!(state, AcctState::None | AcctState::Checking),
            "tab0": tab(0),
            "tab1": tab(1),
            "has_user": kind != AcctForm::Password,
            "has_again": kind != AcctForm::Login,
            "has_new": kind == AcctForm::Password,
            "pass_label": if kind == AcctForm::Password { t("online.current_password") } else { t("online.password") },
            "user_rule": match kind {
                AcctForm::Create | AcctForm::Claim => t("profile.user_rule_create"),
                _ => t("profile.usernames_ignore_case"),
            },
            "rule": match kind {
                AcctForm::Login => t("profile.pass_rule_login"),
                AcctForm::Password => t("profile.pass_rule_change"),
                _ => pass_rule,
            },
            "guest": guest,
            "has_guest": !guest.is_empty(),
            "masked": !self.acct_show,
            "show_label": if self.acct_show { t("profile.hide") } else { t("profile.show") },
            "submit": kind.title(),
            "error": error,
            "has_error": !error.is_empty(),
            "busy": self.jobs.iter().any(|j| matches!(j, Job::Session(..) | Job::Logout(..))),
            "link": self.link_json(named),
        })
    }

    fn lobby_json(&self) -> Value {
        let rows: Vec<Value> = self
            .rooms
            .iter()
            .map(|r| {
                let off = room_error(r).is_some();
                let full = r.players >= 2 && !r.open;
                let tag = if off {
                    rugen_proto::release_of(r.api).to_uppercase()
                } else if r.locked {
                    t("online.password").into()
                } else {
                    String::new()
                };
                let host = if r.host_verified {
                    format!("{} ✓", fit(&r.host.to_uppercase(), 16))
                } else {
                    fit(&r.host.to_uppercase(), 18)
                };
                json!({
                    "name": fit(
                        &r.name.to_uppercase(),
                        15 - if tag.is_empty() { 0 } else { 5 } - if r.in_match { 3 } else { 0 },
                    ),
                    "tag": tag,
                    "has_tag": !tag.is_empty(),
                    "host": host,
                    "rules": if off {
                        if r.api < rugen_proto::API_VERSION { t("online.older_rugen_cant_join").to_string() } else { t("online.newer_rugen_update_to_join").to_string() }
                    } else {
                        // classic mode and normal size are the usual: only others are worth the room
                        let mut t = rules_tags(&r.rules);
                        if r.rules.mode == "classic" {
                            t.pop();
                        }
                        if room_size(&r.rules) == FighterSize::Normal {
                            t.remove(3);
                        }
                        t.join(" · ")
                    },
                    "seats": if r.open { r.people.to_string() } else { format!("{}/2", r.players) },
                    "watching": if r.open {
                        r.people.saturating_sub(2 * r.fights).to_string()
                    } else {
                        format!("{}/{}", r.spectators, r.max_spectators)
                    },
                    "live": r.in_match,
                    "off": off,
                    "on": !off,
                    "full": full && !off,
                    "open": !full && !off,
                    // a streamed match has no seat limit
                    "can_watch": !off && (r.live_match > 0 || r.open || r.spectators < r.max_spectators),
                    "action": if !off && r.live_match > 0 && full {
                        format!("lobby:live:{}", r.live_match)
                    } else if off || full {
                        format!("lobby:watch:{}", r.code)
                    } else {
                        format!("lobby:join:{}", r.code)
                    },
                })
            })
            .chain(self.lives.iter().map(|m| {
                json!({
                    "name": if m.ranked { t("online.ranked_match") } else { t("online.quick_match") },
                    "tag": t("online.live"),
                    "has_tag": true,
                    "host": fit(&tf("online.a_vs_b", &[("a", &m.players[0].to_uppercase()), ("b", &m.players[1].to_uppercase())]), 22),
                    "rules": fit(&tf("online.a_vs_b", &[("a", &m.fighters[0].to_uppercase()), ("b", &m.fighters[1].to_uppercase())]), 40),
                    "seats": "2/2",
                    "watching": m.viewers.to_string(),
                    "live": true,
                    "off": false,
                    "on": true,
                    "full": true,
                    "open": false,
                    "can_watch": true,
                    "action": format!("lobby:live:{}", m.match_id),
                })
            }))
            .collect();
        let loading = self.jobs.iter().any(|j| matches!(j, Job::Rooms(_)));
        json!({
            "rows": rows,
            "empty": self.rooms.is_empty() && !loading,
            "loading": self.rooms.is_empty() && loading,
            "count": tn(self.rooms.len(), "online.public_room", "online.public_rooms"),
        })
    }

    /// The room's bracket (tournament rooms), laid out for the BRACKET
    /// view: one box per match at its place (columns by round, each box
    /// centred between the two it comes from), the champion box, the
    /// entrants before the draw.
    fn bracket_json(&self) -> Value {
        let Some((r, t)) = self
            .room
            .as_ref()
            .and_then(|r| r.tournament.as_ref().map(|t| (r, t)))
        else {
            return json!({});
        };
        let me = self.my_id();
        let name_of = |id: Option<u64>| -> Option<(String, u8, bool)> {
            let id = id?;
            let e = t.entrants.iter().find(|e| e.id == id);
            Some((
                e.map_or("?".to_string(), |e| e.name.to_uppercase()),
                e.map_or(0, |e| e.seed),
                id == me,
            ))
        };
        let champ = name_of(t.champion);
        let n = t.rounds.len();
        let live_name = t.live.map(|[ri, _]| match n.saturating_sub(ri as usize) {
            1 => crate::lang::t("tournament.final"),
            2 => crate::lang::t("tournament.semi_final"),
            3 => crate::lang::t("tournament.quarter_final"),
            _ => crate::lang::t("tournament.round_of_16"),
        });
        let live_state = t
            .live
            .and_then(|[ri, i]| t.rounds.get(ri as usize)?.get(i as usize))
            .map(|m| m.state.clone());
        let status = match (t.state.as_str(), live_name, live_state.as_deref()) {
            ("open", ..) => tf(
                "tournament.open_n_of_size_players",
                &[("n", &t.entrants.len()), ("size", &t.size)],
            ),
            ("done", ..) => tf(
                "tournament.champion_name",
                &[("name", &champ.as_ref().map_or("?".into(), |c| c.0.clone()))],
            ),
            (_, Some(name), Some("live")) => tf("tournament.round_live", &[("name", &name)]),
            (_, Some(name), _) => tf("tournament.round_picking_fighters", &[("name", &name)]),
            _ => self
                .bots_status(me)
                .unwrap_or_else(|| crate::lang::t("tournament.next_match_soon").into()),
        };
        let my_bot = self
            .my_bot_pair()
            .filter(|_| t.state == "running" && self.bot_prep.is_none());
        let host = r.members.iter().any(|m| m.role == 0 && m.profile.id == me);
        // an admin's bracket: the server draws it and calls every match
        let hosted = r.is_server_hosted();
        let entrants: Vec<Value> = t
            .entrants
            .iter()
            .enumerate()
            .map(|(i, e)| {
                json!({
                    "n": i + 1,
                    "name": fit(&e.name.to_uppercase(), 16),
                    "verified": e.verified,
                    "rating": format!("{} {}", rugen_proto::rank_name(e.rating), e.rating),
                    "you": e.id == me,
                })
            })
            .collect();
        let open = t.state == "open";
        let cup = self.cup_view(t, r.rules.rounds);
        let done = t.state == "done";
        let podium = done && !self.bk_tree;
        let mut out = json!({
            "status": status,
            "live": live_state.as_deref() == Some("live"),
            "calm": live_state.as_deref() != Some("live"),
            "open": open,
            "drawn": !open,
            "can_fight": my_bot.is_some(),
            "entrants": entrants,
            "count": format!("{} / {}", t.entrants.len(), t.size),
            "hosted": hosted,
            "can_start": host && !hosted && t.state != "running" && t.entrants.len() >= 2,
            "start_label": if t.state == "done" { crate::lang::t("tournament.start_again") } else { crate::lang::t("tournament.start_the_bracket") },
            "wait_line": self.bots_line(host, if hosted {
                crate::lang::t("tournament.wait_line_server_hosted")
            } else if host {
                crate::lang::t("tournament.wait_line_host")
            } else {
                crate::lang::t("tournament.wait_line_player")
            }),
            "note": if self.bot_prep.is_some() {
                crate::lang::t("online.preparing_your_fighter").into()
            } else if let Some(p) = &my_bot {
                tf("tournament.bot_level_begin", &[("level", &p.level)])
            } else {
                tf(
                "tournament.code_note",
                &[
                    ("code", &r.code),
                    ("seeding", &if hosted { crate::lang::t("tournament.hosted_by_the_server") } else { crate::lang::t("tournament.seeded_by_rating") }),
                    ("rounds", &tn(r.rules.rounds as usize, "online.round", "online.rounds")),
                ],
            )
            },
        });
        // the cup's look (cupscreen): columns, zoom, podium
        if let (Value::Object(o), Value::Object(c)) = (&mut out, cup) {
            o.extend(c);
            let tree = !open && !podium;
            o.insert("zoom".into(), json!(tree && self.bk_zoom));
            o.insert("full".into(), json!(tree && !self.bk_zoom));
            o.insert("tree".into(), json!(tree));
            o.insert("podium".into(), json!(podium));
            o.insert("done".into(), json!(done));
            o.insert(
                "podium_label".into(),
                json!(crate::lang::t(if podium {
                    "online.bracket"
                } else {
                    "cup.podium"
                })),
            );
            o.insert(
                "watch_live".into(),
                json!(live_state.as_deref() == Some("live")),
            );
        }
        out
    }

    /// No match is called: what the bots leave to do.
    fn bots_status(&self, me: u64) -> Option<String> {
        let fights = &self.bots.as_ref()?.fights;
        if let Some(p) = fights.iter().find(|p| p.player == me) {
            let name = self.entrant_name(p.bot);
            return Some(tf("tournament.your_fight_bot", &[("name", &name)]));
        }
        let names: Vec<String> = fights
            .iter()
            .map(|p| fit(&self.entrant_name(p.player), 12))
            .collect();
        (!names.is_empty()).then(|| {
            fit(
                &tf("tournament.fighting_bots", &[("names", &names.join(", "))]),
                44,
            )
        })
    }

    /// The line beside the entrants, and what bots will do at the draw.
    fn bots_line(&self, host: bool, line: &str) -> String {
        match &self.bots {
            Some(b) if !b.ready => format!("{line}\n{}", t("tournament.bots_old_game")),
            Some(b) => {
                let fill = tf(
                    "tournament.bots_fill",
                    &[("level", &bot_levels()[usize::from(b.level.min(3))])],
                );
                if host {
                    // (its line says that empty places are byes)
                    format!("{fill}\n{}", t("tournament.bots_start"))
                } else {
                    format!("{line}\n{fill}")
                }
            }
            None => line.into(),
        }
    }

    /// The room's bracket as a cup bracket (`crate::tournament`), the
    /// player first when in it, for the cup page's columns and podium.
    fn cup_view(&self, t: &rugen_proto::TournamentView, rounds: u8) -> Value {
        use crate::tournament::{Bracket, Entrant, Match};
        if t.rounds.is_empty() {
            return json!({});
        }
        let me = self.my_id();
        let mut ids: Vec<u64> = t.entrants.iter().map(|e| e.id).collect();
        let p1 = ids.iter().position(|&i| i == me);
        if let Some(i) = p1 {
            let id = ids.remove(i);
            ids.insert(0, id);
        }
        let idx = |id: Option<u64>| id.and_then(|id| ids.iter().position(|&i| i == id));
        let matches: Vec<Vec<Match>> = t
            .rounds
            .iter()
            .map(|r| {
                r.iter()
                    .map(|m| Match {
                        a: idx(m.p1),
                        b: idx(m.p2),
                        winner: idx(m.winner),
                        a_wins: m.score[0] as u32,
                        b_wins: m.score[1] as u32,
                    })
                    .collect()
            })
            .collect();
        let entrants = ids
            .iter()
            .map(|id| Entrant {
                id: id.to_string(),
                place: None,
                power: 0.0,
            })
            .collect();
        let fighters = ids
            .iter()
            .map(|id| crate::cupscreen::Fighter {
                name: t
                    .entrants
                    .iter()
                    .find(|e| e.id == *id)
                    .map_or("?".to_string(), |e| e.name.clone()),
                face: String::new(),
            })
            .collect();
        let bracket = Bracket::from_parts(entrants, matches, rounds.into());
        let mut page = crate::cupscreen::CupPage::new(
            crate::cupscreen::View::Bracket,
            Default::default(),
            Some(bracket),
            fighters,
        );
        page.zoom = self.bk_zoom;
        page.p1 = p1.is_some();
        page.online_data()
    }

    fn room_json(&self) -> Value {
        let Some(r) = self.room.as_ref() else {
            let joining =
                self.returning.is_some() || self.jobs.iter().any(|j| matches!(j, Job::Room(_)));
            return json!({
                "has": false,
                "wait_line": if joining { self.status.clone() } else { String::new() },
            });
        };
        let me = self.my_id();
        let card = |role: u8| -> Value {
            let Some(m) = r.members.iter().find(|m| m.role == role) else {
                return json!({ "present": false });
            };
            let you = m.profile.id == me;
            let tag = match (role, you) {
                (0, true) => t("online.host_you"),
                (0, false) => t("online.host"),
                (_, true) => t("online.challenger_you"),
                _ => t("online.challenger"),
            };
            let ping = m.rtt_ms;
            json!({
                "present": true,
                "name": fit(&badge_name(&m.profile), 17),
                "tag": tag,
                "you": you,
                "line": tf("online.rank_rating_w_l", &[("rank", &self.tier(&m.profile.rank)), ("rating", &m.profile.rating), ("wins", &m.profile.wins), ("losses", &m.profile.losses)]),
                "ping": ping.map_or(String::new(), |p| format!("{p} MS")),
                "has_ping": ping.is_some(),
                "high_ping": ping.is_some_and(|p| p > HIGH_PING_MS),
            })
        };
        let watchers: Vec<String> = r
            .members
            .iter()
            .filter(|m| m.role >= 2)
            .map(|m| badge_name(&m.profile))
            .collect();
        let spect = if r.max_spectators == 0 {
            t("online.spectators_off").to_string()
        } else if watchers.is_empty() {
            tf(
                "online.nobody_watching_seats",
                &[(
                    "seats",
                    &tn(r.max_spectators as usize, "online.seat", "online.seats"),
                )],
            )
        } else {
            fit(
                &tf(
                    "online.n_watching_names",
                    &[("n", &watchers.len()), ("names", &watchers.join(", "))],
                ),
                60,
            )
        };
        let mut tags = rules_tags(&r.rules);
        if !r.public {
            tags.push(t("online.private").into());
        }
        if let Some(open) = &r.open {
            // what it plays, first (most themes have room for five)
            if r.rules.team().is_some() || r.rules.arena().is_some() {
                let team = tags.remove(5);
                tags.insert(0, team);
                tags.retain(|t| t != crate::lang::t("online.free_pick"));
            }
            return self.open_room_json(r, open, &tags);
        }
        let host = r.side == 1;
        let player = r.side <= 2;
        let opp = r.opponent.is_some();
        let wanted = player && rematch_wanted(r, &self.rematch, self.my_id());
        let sent = player && opp && self.rematch.contains(&self.my_id());
        let rules = self.fight_rules();
        json!({
            "has": true,
            "one": true,
            "open": false,
            "code": r.code,
            "cells": r.code.chars().map(|c| json!({ "c": c.to_string() })).collect::<Vec<_>>(),
            "name": r.name.to_uppercase(),
            "tags": tags,
            "host_card": card(0),
            "chal_card": card(1),
            "spect": spect,
            // a spectator has no opponent, whoever is seated
            "waiting": r.members.iter().all(|m| m.role != 1),
            "can_rematch": player && opp,
            // short words: the host's button shares its row with KICK
            "rematch": if wanted {
                t("online.rematch_accept")
            } else if sent {
                t("online.rematch_sent")
            } else {
                t("online.rematch")
            },
            "can_kick": host && opp,
            "can_edit": host && self.can_edit,
            "watching": !player,
            "copy": self.clipboard,
            "note": if !player {
                t("online.you_are_watching_next_match_shows_here").to_string()
            } else if !opp {
                t("online.the_match_starts_when_a_challenger_joins").to_string()
            } else if let Some(foe) = r.opponent.as_ref().filter(|_| wanted) {
                tf(
                    "online.name_wants_a_rematch",
                    &[("name", &fit(&badge_name(foe), 17))],
                )
            } else if sent {
                t("online.waiting_for_your_opponent_to_accept").to_string()
            } else if !rules.official() {
                rules.line()
            } else {
                String::new()
            },
            "has_note": !player || !opp || wanted || sent || !rules.official(),
        })
    }

    /// A room of many fights: the fights to watch, then everybody, who is
    /// free first, with what a press does.
    fn open_room_json(&self, r: &RoomInfo, open: &OpenRoom, tags: &[String]) -> Value {
        let me = self.my_id();
        let name = |id: u64| {
            let m = r.members.iter().find(|m| m.profile.id == id);
            m.map_or("?".into(), |m| fit(&badge_name(&m.profile), 17))
        };
        let pair = |f: &RoomFight| {
            tf(
                "online.a_vs_b",
                &[("a", &name(f.players[0])), ("b", &name(f.players[1]))],
            )
        };
        let row = |name: String, line: String, chip: &str, action: String, kind: &str| {
            json!({
                "name": name,
                "line": line,
                "chip": chip,
                "action": action,
                "fight": kind == "fight",
                "you": kind == "you",
                "asks": kind == "asks",
                "go": matches!(kind, "fight" | "free" | "asks") && !chip.is_empty(),
                "busy": matches!(kind, "busy" | "asked") && !chip.is_empty(),
            })
        };
        let mut rows: Vec<Value> = Vec::new();
        for f in &open.fights {
            rows.push(if f.fighting {
                let fighters = tf(
                    "online.a_vs_b",
                    &[
                        ("a", &f.chars[0].to_uppercase()),
                        ("b", &f.chars[1].to_uppercase()),
                    ],
                );
                let line = format!(
                    "{} · {} · {}",
                    tf("online.n_watching", &[("n", &f.viewers)]),
                    tf("watch.seconds_played", &[("seconds", &(f.frames / 60))]),
                    fit(&fighters, 34),
                );
                let watch = format!("room:watch:{}", f.match_id);
                row(pair(f), line, t("online.watch"), watch, "fight")
            } else {
                let picking = t("online.picking_fighters").to_string();
                row(pair(f), picking, "", String::new(), "busy")
            });
        }
        let host = open.host == me;
        let free = |id: u64| open.fight_of(id).is_none();
        let mut people: Vec<&RoomMember> = r.members.iter().collect();
        let order = |m: &&RoomMember| {
            let id = m.profile.id;
            (id == me, !open.asked(id, me), !free(id))
        };
        people.sort_by_key(order);
        for m in people {
            let id = m.profile.id;
            let mut line = tf(
                "online.rank_rating_w_l",
                &[
                    ("rank", &self.tier(&m.profile.rank)),
                    ("rating", &m.profile.rating),
                    ("wins", &m.profile.wins),
                    ("losses", &m.profile.losses),
                ],
            );
            if id == open.host {
                line = format!("{} · {line}", t("online.host"));
            }
            if let Some(p) = m.rtt_ms {
                line = format!("{line} · {p} MS");
            }
            let member = |what: &str| format!("room:{what}:{id}");
            let (chip, action, kind) = if id == me {
                (t("online.you"), String::new(), "you")
            } else if !free(id) {
                let act = if host {
                    member("member")
                } else {
                    String::new()
                };
                (t("online.fighting"), act, "busy")
            } else if !free(me) {
                ("", String::new(), "free")
            } else if open.asked(id, me) {
                (t("online.accept"), member("duel"), "asks")
            } else if open.asked(me, id) {
                (t("online.asked"), member("unduel"), "asked")
            } else if host {
                (t("online.challenge"), member("member"), "free")
            } else {
                (t("online.challenge"), member("duel"), "free")
            };
            rows.push(row(
                fit(&badge_name(&m.profile), 17),
                line,
                chip,
                action,
                kind,
            ));
        }
        json!({
            "has": true,
            "one": false,
            "open": true,
            "code": r.code,
            "cells": r.code.chars().map(|c| json!({ "c": c.to_string() })).collect::<Vec<_>>(),
            "name": r.name.to_uppercase(),
            "tags": tags,
            "host_card": { "present": false },
            "chal_card": { "present": false },
            "waiting": false,
            "can_rematch": false,
            "can_kick": false,
            "can_edit": host,
            "copy": self.clipboard,
            "has_note": false,
            "rows": rows,
            "count": format!(
                "{} · {}",
                tn(r.members.len(), "online.person", "online.people"),
                tn(open.fights.len(), "online.fight", "online.fights"),
            ),
        })
    }

    /// The host pressed a member: a fight with them, or out of the room.
    fn member_dialog(&self, id: u64) -> Option<Dialog> {
        let r = self.room.as_ref()?;
        let m = r.members.iter().find(|m| m.profile.id == id)?;
        let open = r.open.as_ref()?;
        let free = open.fight_of(id).is_none() && open.fight_of(self.my_id()).is_none();
        let kick = (t("online.kick").to_string(), format!("room:kick:{id}"));
        let close = (t("online.cancel").to_string(), "dialog:close".to_string());
        let duel = (t("online.challenge").to_string(), format!("room:duel:{id}"));
        Some(Dialog {
            kicker: t("online.room").into(),
            title: badge_name(&m.profile),
            body: t("online.member_dialog").into(),
            primary: if free { duel } else { close },
            secondary: Some(kick),
            ..Default::default()
        })
    }

    fn create_json(&self) -> Value {
        let f = &self.form;
        let bots = self.form_bots();
        let open = self.form_open();
        let arenas = self.form_arenas();
        let official = self.trust_of(&self.client.server).is_official();
        let old_server = !open && self.editing.is_none() && f.tournament == 0 && !official;
        let host = self
            .me
            .as_ref()
            .map(|m| {
                tf(
                    "online.host_name_rank_rating",
                    &[
                        ("name", &fit(&badge_name(m), 18)),
                        ("rank", &self.tier(&m.rank)),
                        ("rating", &m.rating),
                    ],
                )
            })
            .unwrap_or_else(|| {
                tf(
                    "online.host_name",
                    &[("name", &fit(&self.profile.name.to_uppercase(), 18))],
                )
            });
        let note = match self.ui.focused() {
            Some("cr_mode") if old_server => t("online.create_note_old_server"),
            Some("cr_mode" | "cr_spect") if matches!(f.rules.arena(), Some((_, 2))) => {
                t("online.create_note_cpus")
            }
            Some("cr_mode") if matches!(f.rules.arena(), Some(("free", _))) => {
                t("online.create_note_free")
            }
            Some("cr_mode") if f.rules.arena().is_some() => t("online.create_note_brawl"),
            Some("cr_spect") if f.rules.arena().is_some() => t("online.create_note_who_fights"),
            Some("cr_mode") if f.rules.mode == "arena" => t("online.create_note_arena"),
            Some("cr_mode") if f.rules.team().is_some_and(|t| t.0 == "turns") => {
                t("online.create_note_turns")
            }
            Some("cr_mode") if f.rules.team().is_some() => t("online.create_note_tag"),
            Some("cr_mode") => t("online.create_note_classic"),
            Some("cr_join") if !f.public => t("online.create_note_code_only"),
            Some("cr_join") => t("online.create_note_anyone"),
            Some("cr_spect") if bots && f.bots == 0 => t("online.create_note_bots_off"),
            Some("cr_spect") if bots => t("online.create_note_bots"),
            Some("cr_spect") if open => t("online.create_note_team_size"),
            Some("cr_spect") => t("online.create_note_spectators"),
            Some("cr_pass") if f.password == KEPT_PASSWORD => t("online.create_note_password_kept"),
            Some("cr_pass") => t("online.create_note_password"),
            Some("cr_format") if bots => t("online.create_note_bracket_bots"),
            Some("cr_format") if f.tournament > 0 => t("online.create_note_bracket"),
            Some("cr_format") if open => t("online.create_note_open"),
            Some("cr_format") => t("online.create_note_1_vs_1"),
            Some("cr_life") => t("online.create_note_life"),
            Some("cr_size") => t("online.create_note_size"),
            _ if f.rules.chars == "mirror" => t("online.create_note_mirror"),
            _ => t("online.create_note_free_pick"),
        };
        let mut line = rules_tags(&f.rules);
        if f.tournament > 0 {
            line.insert(0, tf("online.bracket_n", &[("n", &f.tournament)]));
            if bots && f.bots > 0 {
                line.insert(
                    1,
                    tf(
                        "online.bots_level",
                        &[("level", &bot_levels()[usize::from(f.bots.min(3))])],
                    ),
                );
            }
        }
        if !f.public {
            line.push(t("online.code_only").into());
        }
        if !f.password.is_empty() {
            line.push(t("online.password").into());
        }
        json!({
            "go": if self.editing.is_some() { t("options.save") } else { t("online.create") },
            // a room cannot turn into a bracket
            "can_format": self.editing.is_none(),
            "count": format!("{} / 24", f.name.chars().count()),
            "rounds": FORM_ROUNDS.iter().map(|r| r.to_string()).collect::<Vec<_>>(),
            "rounds_sel": FORM_ROUNDS.iter().position(|r| *r == f.rules.rounds).unwrap_or(1),
            "times": ["60 S", "99 S", t("online.no_limit")],
            "times_sel": FORM_TIMES.iter().position(|t| *t == f.rules.round_time).unwrap_or(1),
            "modes": if open {
                let all = ["SINGLE", "TURNS", "TAG", t("common.arena"), "FREE", "BRAWL"];
                all[..if arenas > 0 { 6 } else { 4 }].to_vec()
            } else {
                vec![t("stages.classic"), t("common.arena")]
            },
            "modes_sel": if open {
                form_mode(&f.rules)
            } else {
                usize::from(f.rules.mode == "arena")
            },
            "chars": [t("online.free_pick"), t("online.mirror")],
            "chars_sel": usize::from(f.rules.chars == "mirror"),
            "sizes": FighterSize::ALL.iter().map(|v| v.label()).collect::<Vec<_>>(),
            "sizes_sel": FighterSize::ALL.iter().position(|v| *v == room_size(&f.rules)).unwrap_or(3),
            "lifes": [
                " ◀ ".to_string(),
                match room_life(&f.rules) {
                    Some(l) => l.to_string(),
                    None => t("online.own").to_string(),
                },
                " ▶ ".to_string(),
            ],
            "lifes_sel": 1,
            "joins": [t("online.anyone"), t("online.code_only")],
            "joins_sel": usize::from(!f.public),
            "spect_label": if open && f.rules.arena().is_some() {
                t("online.who_fights")
            } else if open {
                t("online.fighters_each")
            } else if bots {
                t("online.bots")
            } else {
                t("online.spectators")
            },
            "spects": if open {
                match (f.rules.team(), f.rules.arena()) {
                    (_, Some(_)) => ARENA_SIZES.iter().map(|a| a.1).collect(),
                    (Some(_), _) => vec!["2", "3", "4"],
                    _ => vec!["1"],
                }
            } else if bots {
                bot_levels().to_vec()
            } else {
                vec![t("common.off"), "2", "4", "6"]
            },
            "spects_sel": if let Some((_, n)) = f.rules.arena().filter(|_| open) {
                ARENA_SIZES.iter().position(|a| a.0 == n).unwrap_or(0)
            } else if open {
                f.rules.team_size().saturating_sub(2)
            } else if bots {
                usize::from(f.bots.min(3))
            } else {
                FORM_SPECTATORS.iter().position(|s| *s == f.spectators).unwrap_or(1)
            },
            "formats": [if open { t("online.open_room") } else { t("online.one_vs_one") }, tf("online.bracket_n", &[("n", &8)]), tf("online.bracket_n", &[("n", &16)])],
            "formats_sel": match f.tournament { 8 => 1, 16 => 2, _ => 0 },
            "preview_name": if f.name.trim().is_empty() { tf("online.someones_room", &[("name", &self.my_name())]) } else { f.name.to_uppercase() },
            "preview_host": host,
            "preview_rules": line.join(" · "),
            "note": note,
        })
    }

    fn join_json(&self) -> Value {
        let typed: Vec<char> = self.typed.chars().collect();
        let editing = self.ui.text_focused() && self.ui.focused() == Some("code");
        let cells: Vec<Value> = (0..rugen_proto::room_code::LEN)
            .map(|i| {
                let c = typed.get(i).map(|c| c.to_string()).unwrap_or_default();
                let active = editing && i == typed.len();
                json!({ "c": c, "active": active, "empty": c.is_empty() && !active, "filled": !c.is_empty() && !active })
            })
            .collect();
        let locked = !self.typed.is_empty() && self.locked_room == self.typed
            || self.rooms.iter().any(|r| r.code == self.typed && r.locked);
        json!({
            "cells": cells,
            "bad": self.code_bad.is_some(),
            "hint": match self.code_bad {
                Some(c) if c.is_ascii_alphanumeric() => {
                    tf("online.no_code_has_a_char", &[("char", &c)])
                }
                Some(_) => t("online.codes_are_only_letters_and_numbers").into(),
                None => t("online.join_code_hint").into(),
            },
            "need_password": locked || !self.password.is_empty() || self.ui.focused() == Some("password"),
        })
    }

    /// Fetch the board of the season on display.
    fn fetch_board(&mut self) {
        let c = self.client.clone();
        let season = self.board_season;
        let fighter = self.board_fighters.then(|| self.board_fighter.clone());
        self.board = None;
        self.jobs.retain(|j| !matches!(j, Job::Board(_)));
        self.jobs
            .push(Job::Board(Pending::spawn(move || match fighter {
                Some(fp) => c.fighter_board(season, fp.as_deref()),
                None => c.leaderboard_of(season),
            })));
    }

    /// LEADERBOARD: the PLAYERS or the FIGHTERS tab.
    fn board_tab(&mut self, fighters: bool) {
        if self.board_fighters != fighters {
            self.board_fighters = fighters;
            self.board_fighter = None;
            self.fetch_board();
        }
    }

    /// FIGHTERS tab ◀ / ▶: the previous / next fighter with a board.
    fn step_fighter(&mut self, dir: i32) {
        let Some(b) = self.board.as_ref() else { return };
        let list: Vec<String> = b.fighters.iter().map(|f| f.fingerprint.clone()).collect();
        if list.len() < 2 {
            return;
        }
        let cur = b
            .fighter
            .as_ref()
            .and_then(|f| list.iter().position(|x| *x == f.fingerprint))
            .unwrap_or(0);
        let next = (cur as i32 + dir).rem_euclid(list.len() as i32) as usize;
        self.board_fighter = Some(list[next].clone());
        self.fetch_board();
    }

    /// LEADERBOARD ◀ / ▶ on the season: `-1` an older season, `+1` a newer
    /// one (the live season is the newest).
    fn step_season(&mut self, dir: i32) {
        let list = &self.board_seasons;
        if list.len() < 2 {
            return;
        }
        let cur = self
            .board_season
            .and_then(|n| list.iter().position(|&s| s == n))
            .unwrap_or(0);
        let next = (cur as i32 - dir).clamp(0, list.len() as i32 - 1) as usize;
        if next == cur {
            return;
        }
        self.board_season = (next > 0).then(|| list[next]);
        self.fetch_board();
    }

    fn board_json(&self) -> Value {
        let season_chip = |b: Option<&Leaderboard>| -> Value {
            let live = self.board_seasons.first().copied();
            let shown = self.board_season.or(live);
            let line = match (b, self.board_season) {
                (Some(b), None) => b.season.ends_line(now_secs()),
                (Some(_), Some(_)) => t("leaderboard.final_standings").into(),
                (None, _) => String::new(),
            };
            json!({
                "name": shown.map_or(String::new(), |n| tf("leaderboard.season_n", &[("n", &n)])),
                "line": line,
                "pick": match (shown, self.board_season) {
                    (Some(n), None) => tf("leaderboard.n_now", &[("n", &n)]),
                    (Some(n), Some(_)) => tf("leaderboard.n_final", &[("n", &n)]),
                    _ => t("leaderboard.now").into(),
                },
                "can_step": self.board_seasons.len() > 1,
            })
        };
        let Some(b) = self.board.as_ref() else {
            return json!({ "loading": true, "rows": [], "empty": false, "me": { "show": false }, "season": season_chip(None), "finished": self.board_season.is_some(), "tab_players": !self.board_fighters, "tab_fighters": self.board_fighters, "has_fighter": false });
        };
        let my = self.my_id();
        // a finished season's board shows the tier each player ended it in
        let badge = |p: &ProfileInfo| -> Value {
            if b.finished {
                return json!({
                    "has": true,
                    "tier": self.tier(&p.rank),
                    "hi": p.rating >= 1400,
                    "lo": p.rating < 1400,
                });
            }
            match &p.last_season {
                Some(s) => json!({
                    "has": true,
                    "tier": self.tier(&s.tier),
                    "hi": s.rating >= 1400,
                    "lo": s.rating < 1400,
                }),
                None => json!({ "has": false }),
            }
        };
        let rows: Vec<Value> = b
            .rows
            .iter()
            .enumerate()
            .map(|(i, p)| {
                json!({
                    "pos": format!("#{}", i + 1),
                    "top": i < 3,
                    "name": fit(&p.name.to_uppercase(), 20),
                    "verified": p.verified,
                    "rating": p.rating,
                    "record": tf("leaderboard.w_l", &[("wins", &p.wins), ("losses", &p.losses)]),
                    "tier": self.tier(&p.rank),
                    "last": badge(p),
                    "you": p.id == my,
                })
            })
            .collect();
        let me =
            b.me.as_ref()
                .filter(|_| !(self.board_fighters && b.fighter.is_none()))
                .map_or(json!({ "show": false }), |(pos, p)| {
                    json!({
                        "show": true,
                        "pos": format!("#{pos}"),
                        "name": tf("leaderboard.name_you", &[("name", &fit(&p.name.to_uppercase(), 16))]),
                        "rating": p.rating,
                        "record": tf("leaderboard.w_l", &[("wins", &p.wins), ("losses", &p.losses)]),
                        "tier": self.tier(&p.rank),
                        "last": badge(p),
                    })
                });
        // a server without fighter boards answers the players' board
        let no_fighters = self.board_fighters && b.fighter.is_none() && !b.rows.is_empty();
        let rows = if no_fighters { Vec::new() } else { rows };
        let fighter = b.fighter.as_ref().map(|f| {
            let name = if f.name.is_empty() {
                crate::matchup::short(&f.fingerprint).to_uppercase()
            } else {
                f.name.to_uppercase()
            };
            fit(&name, 14)
        });
        json!({
            "loading": false,
            "empty": rows.is_empty(),
            "rows": rows,
            "tab_players": !self.board_fighters,
            "tab_fighters": self.board_fighters,
            "fighter": fighter.clone().unwrap_or_default(),
            "has_fighter": self.board_fighters && fighter.is_some(),
            "empty_line": match (self.board_fighters, no_fighters) {
                (_, true) => t("leaderboard.no_fighter_boards_yet"),
                (true, _) => t("leaderboard.no_ranked_matches_with_a_fighter_yet"),
                _ => t("leaderboard.no_ranked_matches_yet"),
            },
            "me": me,
            "scope": self.scope(),
            "season": season_chip(Some(b)),
            "finished": b.finished,
            "badge_col": if b.finished { t("leaderboard.final_tier") } else { t("leaderboard.last_season") },
            "note": match (b.finished, self.board_fighters) {
                (_, true) => t("leaderboard.each_players_rating_with_this_fighter"),
                (true, _) => t("leaderboard.final_standings_tiers_as_season_ended"),
                _ => t("leaderboard.ratings_soft_reset_each_season"),
            },
        })
    }

    fn queue_json(&self) -> Value {
        let q = self.queue.as_ref();
        let secs = q.map_or(0, |q| q.waiting_secs);
        let found = q.and_then(|q| q.found.as_ref());
        json!({
            "time": format!("{}:{:02}", secs / 60, secs % 60),
            "count": q.map_or(t("online.joining_the_queue").to_string(), |q| {
                tf(
                    "online.n_in_the_queue",
                    &[("players", &tn(q.players_in_queue, "online.player", "online.players"))],
                )
            }),
            "found": found.is_some(),
            "searching": found.is_none(),
            "found_line": found.map(|m| format!(
                "{} · {} {} · {}",
                fit(&badge_name(&m.opponent), 18),
                self.tier(&m.opponent.rank),
                m.opponent.rating,
                ping_text(m.est_ping_ms)
            )).unwrap_or_default(),
            "account": tf("online.queue_account", &[("name", &fit(&match &self.me {
                Some(me) => badge_name(me),
                None => self.my_name(),
            }, 24))]),
            "rule": if self.ranked {
                t("online.queue_rule_ranked")
            } else {
                t("online.queue_rule_quick_match")
            },
        })
    }

    fn direct_json(&self) -> Value {
        let port = self.config.net.port;
        let chosen = |id: &str| {
            if id.trim().is_empty() || self.lib.find_char(id.trim()).is_none() {
                t("online.lan_not_chosen").to_string()
            } else {
                fit(&id.to_uppercase(), 14)
            }
        };
        json!({
            "sides": [t("online.host_1p"), t("online.join_2p")],
            "side": self.direct_side,
            "mine": format!("{}:{port}", self.local_ip),
            "fighters": tf(
                if self.direct_side == 0 {
                    "online.direct_host_line"
                } else {
                    "online.direct_guest_line"
                },
                &[
                    ("you", &chosen(&self.config.net.p1)),
                    ("stage", &if self.config.net.stage.trim().is_empty() { t("common.auto").to_string() } else { fit(&self.config.net.stage.to_uppercase(), 14) }),
                ],
            ),
            "note": match &self.lan {
                Some(w) => w.note(),
                None if !self.status.is_empty() => self.status.clone(),
                None if self.direct_side == 0 => t("online.lan_host_note").into(),
                None => t("online.lan_guest_note").into(),
            },
            "go": if self.lan.is_some() { t("online.cancel") } else { t("common.start") },
            "idle": self.lan.is_none(),
            "pick": if self.direct_side == 0 { t("online.lan_choose") } else { t("online.lan_choose_mine") },
            "netplay": self.lan.is_none() && !self.config.net.remote.trim().is_empty(),
        })
    }

    /// Title and subtitle of the screen header.
    fn header(&self) -> (String, String) {
        let server = || {
            let name = fit(&self.server_name().to_uppercase(), 24);
            match self.server_ping() {
                Some(p) => format!("{name} · {p} MS"),
                None => name,
            }
        };
        match self.state {
            State::Servers | State::AddServer => {
                (t("online.online").into(), t("online.pick_a_server").into())
            }
            State::Lobby => (t("online.rooms").into(), server()),
            State::Create => (
                if self.editing.is_some() {
                    t("online.room_options")
                } else {
                    t("online.create_room")
                }
                .into(),
                fit(&self.server_name().to_uppercase(), 28),
            ),
            State::Join => (
                t("online.join_by_code").into(),
                fit(&self.server_name().to_uppercase(), 28),
            ),
            State::Room if self.in_bracket() => {
                let r = self.room.as_ref();
                let t = r.and_then(|r| r.tournament.as_ref());
                (
                    crate::lang::t("online.bracket").into(),
                    tf(
                        "online.name_n_players_single_elimination",
                        &[
                            (
                                "name",
                                &fit(&r.map_or(String::new(), |r| r.name.to_uppercase()), 18),
                            ),
                            ("n", &t.map_or(0, |t| t.size)),
                        ],
                    ),
                )
            }
            State::Room => (
                t("online.room").into(),
                match &self.room {
                    Some(r) => format!(
                        "{} · {}",
                        fit(&r.name.to_uppercase(), 20),
                        fit(&self.server_name().to_uppercase(), 16)
                    ),
                    None => fit(&self.server_name().to_uppercase(), 28),
                },
            ),
            State::Queue => (
                if self.ranked {
                    t("online.ranked")
                } else {
                    t("online.quick_match")
                }
                .into(),
                server(),
            ),
            State::Board => (
                t("online.leaderboard").into(),
                fit(&self.server_name().to_uppercase(), 28),
            ),
            State::Direct => (
                t("online.lan_direct_ip").into(),
                t("online.no_server_type_each_others_address").into(),
            ),
            State::Invite => (t("online.inv_title").into(), t("online.inv_sub").into()),
            State::Profile => (
                t("title.profile").into(),
                if self.connect_after {
                    tf(
                        "profile.server_needs_an_account",
                        &[("server", &fit(&self.row_name(self.acct_server), 20))],
                    )
                } else {
                    t("profile.one_account_per_server_offline_needs_none").into()
                },
            ),
            State::Matchup
            | State::Door
            | State::Arena
            | State::Card
            | State::Quests
            | State::Secret => (String::new(), String::new()),
            State::Watch => (
                t("online.watch").into(),
                fit(&self.server_name().to_uppercase(), 28),
            ),
            State::History => (
                t("online.history").into(),
                t("online.history_on_this_device").into(),
            ),
            State::Replays => (
                t("online.replays").into(),
                t("replay.share_a_match_with_a_short_code").into(),
            ),
        }
    }

    fn refresh(&mut self) {
        // notices fade on their own; errors stay longer
        if let Some(t) = &self.toast {
            let ttl = if t.error { TOAST_ERROR } else { TOAST_INFO };
            if self.tick.saturating_sub(t.at) > ttl {
                self.toast = None;
            }
        }
        if !self.in_room() || self.in_bracket() {
            self.after = None;
        }
        let mx = if self.state == State::Matchup {
            self.matchup_json()
        } else {
            json!({})
        };
        let (title, sub) = self.header();
        let hints: Vec<Value> = self
            .hints()
            .into_iter()
            .map(|(k, label)| {
                let glyph = k.strip_prefix('@').map(str::to_string);
                json!({
                    "key": if glyph.is_some() { String::new() } else { k.clone() },
                    "glyph": glyph.clone().unwrap_or_default(),
                    "is_glyph": glyph.is_some(),
                    "is_text": glyph.is_none(),
                    "label": label,
                    "has_label": !label.is_empty(),
                })
            })
            .collect();
        let hub = matches!(self.state, State::Servers | State::AddServer);
        let toast = self.toast.as_ref().map_or(json!({ "show": false }), |t| {
            json!({
                "show": true,
                "title": t.title,
                "body": t.body,
                "retry": t.retry.is_some(),
                "retry_key": self.keys.get("retry").map(|k| k.to_uppercase()).unwrap_or_default(),
                "error": t.error,
            })
        });
        let dialog = self.dialog.as_ref().map_or(json!({ "show": false }), |d| {
            json!({
                "show": true,
                "kicker": d.kicker,
                "title": d.title,
                "body": if d.show_details && !d.details.is_empty() { format!("{} {}", d.body, d.details) } else { d.body.clone() },
                "primary": d.primary.0,
                "primary_action": d.primary.1,
                "secondary": d.secondary.as_ref().map(|s| s.0.clone()).unwrap_or_default(),
                "secondary_action": d.secondary.as_ref().map(|s| s.1.clone()).unwrap_or_default(),
                "has_secondary": d.secondary.is_some(),
                "input": d.input,
                "paste": d.input && self.clipboard,
            })
        });
        let data = json!({
            "title": title,
            "sub": sub,
            "hints": hints,
            "chip": if hub { self.chip_text(self.sel) } else { String::new() },
            "has_chip": hub,
            "lan_key": self.keys.get("lan").map(|k| k.to_uppercase()).unwrap_or_default(),
            "has_lan_key": self.keys.contains_key("lan"),
            "is_hub": hub,
            "here_color": if hub || matches!(self.state, State::Door | State::Arena | State::Card | State::Quests | State::Secret) { None } else { self.here_color() },
            "can_host": hub && crate::touch::enabled(),
            "is_lobby": self.state == State::Lobby,
            "is_create": self.state == State::Create,
            "is_room": self.state == State::Room && !self.in_bracket(),
            "is_bracket": self.state == State::Room && self.in_bracket(),
            "is_join": self.state == State::Join,
            "is_queue": self.state == State::Queue,
            "is_board": self.state == State::Board,
            "is_direct": self.state == State::Direct,
            "is_invite": self.state == State::Invite,
            "inv": if self.state == State::Invite { self.invite_json() } else { json!({}) },
            "is_profile": self.state == State::Profile,
            "is_matchup": self.state == State::Matchup,
            "is_watch": self.state == State::Watch,
            "is_replays": self.state == State::Replays,
            "is_history": self.state == State::History,
            "hist": if self.state == State::History { self.hist.clone() } else { json!({}) },
            "rp": if self.state == State::Replays { self.replays_json() } else { json!({}) },
            "wt": if self.state == State::Watch { self.watch_json() } else { json!({}) },
            "is_door": self.state == State::Door,
            "is_arena": self.state == State::Arena,
            "is_card": self.state == State::Card,
            "is_quests": self.state == State::Quests,
            "is_secret": self.state == State::Secret,
            "quests": if self.state == State::Quests { self.quests_page() } else { json!({}) },
            "secret": if matches!(self.state, State::Secret | State::Door) { self.secret_json() } else { json!({}) },
            "door": if self.state == State::Door { self.door_json() } else { json!({}) },
            "arena": if self.state == State::Arena { self.arena_json() } else if self.state == State::Card { self.card_page() } else { json!({}) },
            "not_matchup": !matches!(self.state, State::Matchup | State::Door | State::Arena | State::Card | State::Quests | State::Secret),
            "servers": if hub { self.servers_json() } else { Vec::new() },
            "sel": if hub { self.sel_json() } else { json!({}) },
            "accts": if self.state == State::Profile { self.accts_json() } else { Vec::new() },
            "acct": if matches!(self.state, State::Profile | State::Door) { self.acct_json() } else { json!({}) },
            "consent": if self.state == State::Profile { self.consent_json() } else { json!({}) },
            "lobby": if self.state == State::Lobby { self.lobby_json() } else { json!({}) },
            "room": if self.state == State::Room && !self.in_bracket() { self.room_json() } else { json!({}) },
            "bk": if self.state == State::Room && self.in_bracket() { self.bracket_json() } else { json!({}) },
            "create": if self.state == State::Create { self.create_json() } else { json!({}) },
            "join": if self.state == State::Join { self.join_json() } else { json!({}) },
            "board": if self.state == State::Board { self.board_json() } else { json!({}) },
            "queue": if self.state == State::Queue { self.queue_json() } else { json!({}) },
            "direct": if self.state == State::Direct { self.direct_json() } else { json!({}) },
            "toast": toast,
            "dialog": dialog,
            "after": self.after_json(),
            "mx": mx,
        });
        // the menu takes the focus, and REMATCH once it can be pressed
        let ready = data["after"]["can"].as_bool() == Some(true);
        if self.after.is_some() && self.dialog.is_none() {
            let id = if ready { "after_rematch" } else { "after_exit" };
            let on = self.ui.focused().is_some_and(|f| f.starts_with("after_"));
            if !on || ready != self.after_ready {
                self.pending_focus_key = Some(id.into());
            }
        }
        self.after_ready = ready;
        // CONFIRM appearing takes the focus (it is what the player wants next)
        let can_confirm = data["mx"]["can_confirm"].as_bool() == Some(true);
        if can_confirm && !self.confirm_focused {
            self.ui.set_focus(Some("mx_confirm"));
        }
        self.confirm_focused = can_confirm;
        // before it, CHANGE FIGHTER: never LEAVE by accident
        let can_change = data["mx"]["can_change"].as_bool() == Some(true);
        if can_change && !self.change_focused && !can_confirm && !self.mx_aimed {
            self.ui.set_focus(Some("mx_change"));
        }
        self.change_focused = can_change;
        // REMATCH too (ENTER REMATCH, never LEAVE by accident)
        let can_rematch = data["room"]["can_rematch"].as_bool() == Some(true);
        if can_rematch && !self.rematch_focused && self.after.is_none() {
            self.pending_focus_key = Some("room_rematch".into());
        }
        self.rematch_focused = can_rematch;
        self.ui.set_data(data);
    }

    /// The menu over the room after its match.
    fn after_json(&self) -> Value {
        let Some(a) = &self.after else {
            return json!({ "show": false });
        };
        let foe = self.room.as_ref().and_then(|r| r.opponent.as_ref());
        let name = foe.map_or(String::new(), |f| fit(&badge_name(f), 17));
        let asked = self.again.is_some();
        let mark = |a: Again, label: &str| {
            if self.again == Some(a) {
                format!("✓ {label}")
            } else {
                label.to_string()
            }
        };
        let line = if self.room.is_none() {
            self.status.clone()
        } else if foe.is_none() {
            t("online.your_opponent_left").into()
        } else if asked {
            tf("afterfight.wait", &[("name", &name)])
        } else if self
            .room
            .as_ref()
            .is_some_and(|r| rematch_wanted(r, &self.rematch, self.my_id()))
        {
            tf("afterfight.wants", &[("name", &name)])
        } else {
            t("afterfight.ask").into()
        };
        json!({
            "show": true,
            "title": match a.won {
                Some(true) => tf("afterfight.won", &[("a", &a.score[0]), ("b", &a.score[1])]),
                Some(false) => tf("afterfight.lost", &[("a", &a.score[0]), ("b", &a.score[1])]),
                None => t("result.draw").to_string(),
            },
            "line": line,
            "can": foe.is_some(),
            "off": foe.is_none(),
            // the choice made stays marked
            "rematch": mark(Again::Same, t("online.rematch")),
            "change": mark(Again::Change, t("afterfight.change")),
        })
    }

    /// REMATCH or CHANGE FIGHTER: the match starts once both players chose.
    fn ask_again(&mut self, again: Again) {
        let Some(code) = self.room.as_ref().map(|r| r.code.clone()) else {
            return;
        };
        self.again = Some(again);
        self.error.clear();
        let me = self.my_id();
        if !self.rematch.contains(&me) {
            self.rematch.push(me);
        }
        let c = self.client.clone();
        self.jobs
            .push(Job::RoomAsk(Pending::spawn(move || c.rematch(&code, true))));
    }

    /// LEAVE THE FIGHT: the menu closes, the room stays.
    fn close_after(&mut self) {
        self.after = None;
        self.pending_focus_key = Some("room_rematch".into());
        let asked = self.again.take().is_some();
        if let Some(code) = self.room.as_ref().map(|r| r.code.clone()).filter(|_| asked) {
            let me = self.my_id();
            self.rematch.retain(|id| *id != me);
            let c = self.client.clone();
            self.jobs.push(Job::RoomAsk(Pending::spawn(move || {
                c.rematch(&code, false)
            })));
        }
    }

    /// LEAVE in the room: asked first, and a host closes it for all.
    fn leave_room_dialog(&self) -> Dialog {
        let host = self
            .room
            .as_ref()
            .is_some_and(|r| r.side == 1 && r.open.is_none());
        Dialog {
            kicker: t("online.room").into(),
            title: t("afterfight.leave_title").into(),
            body: if host {
                t("afterfight.leave_host")
            } else {
                t("afterfight.leave_guest")
            }
            .into(),
            primary: (t("afterfight.stay").into(), "dialog:close".into()),
            secondary: Some((t("online.leave").into(), "room:leave".into())),
            ..Default::default()
        }
    }

    /// The room on screen runs a tournament bracket.
    fn in_bracket(&self) -> bool {
        self.room.as_ref().is_some_and(|r| r.tournament.is_some())
    }

    /// The text input being edited (see [`rugen_ui::Ui::edited`]).
    #[cfg(target_os = "android")]
    pub fn edited(&self) -> Option<rugen_ui::Edited> {
        self.ui.edited()
    }

    /// Text inputs take raw keys while they are being edited.
    pub fn capturing(&self) -> bool {
        self.ui.text_focused()
    }

    pub fn raw_key(&mut self, key: &Key) -> bool {
        use winit::keyboard::NamedKey;
        // up / down leave the text box and move on (the text stays)
        if matches!(key, Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown))
            && self.ui.text_focused()
        {
            self.ui.stop_edit();
            return false;
        }
        if self.state == State::Profile {
            match key {
                Key::Named(NamedKey::Tab) => {
                    if let Some(id) = self.ui.focused().map(str::to_string) {
                        self.ui.stop_edit();
                        self.next_field(&id, false);
                    }
                    return true;
                }
                Key::Named(NamedKey::F2) => {
                    self.acct_show = !self.acct_show;
                    self.refresh();
                    return true;
                }
                _ => {}
            }
        }
        let Some(k) = crate::uiscreen::text_key(key) else {
            return self.ui.text_focused();
        };
        if k == rugen_ui::TextKey::Escape
            && (self.dialog.is_some()
                || matches!(
                    self.state,
                    State::Join
                        | State::Direct
                        | State::Invite
                        | State::Create
                        | State::Profile
                        | State::Replays
                        | State::History
                ))
        {
            self.ui.text_key(k);
            self.cancel();
            self.refresh();
            return true;
        }
        self.ui.text_key(k)
    }

    /// A key no player binding uses ([`HOTKEYS`]); true when it acted.
    pub fn hotkey(&mut self, key: &Key) -> bool {
        use winit::keyboard::NamedKey;
        if self.ui.text_focused() {
            return false;
        }
        if self.state == State::Board && matches!(key, Key::Named(NamedKey::Tab)) {
            self.action("board:tab");
            self.refresh();
            return true;
        }
        let action = match key {
            Key::Named(NamedKey::Delete) => "remove",
            Key::Named(NamedKey::F2) => "show",
            Key::Character(c) => match HOTKEYS
                .iter()
                .find(|(a, _)| self.keys.get(a).is_some_and(|k| k == &c.to_lowercase()))
                .map(|(a, _)| *a)
            {
                Some(a) => a,
                None => return false,
            },
            _ => return false,
        };
        let hub = self.state == State::Servers && self.dialog.is_none();
        let act = match (action, self.state) {
            ("retry", _) if self.toast.as_ref().is_some_and(|t| t.retry.is_some()) => {
                "toast:retry".to_string()
            }
            ("profile", State::Servers) if hub => "online:profile".into(),
            ("lan", State::Servers) if hub => "online:lan".into(),
            ("remove", State::Servers) if hub => "online:remove".into(),
            ("create", State::Lobby) => "online:create".into(),
            ("watch", State::Lobby) => {
                // a running match the server streams: watch it from its log
                let room = self.focused_room().map(|r| (r.code.clone(), r.live_match));
                match room {
                    Some((_, id)) if id > 0 => format!("lobby:live:{id}"),
                    Some((c, _)) => format!("lobby:watch:{c}"),
                    None => return false,
                }
            }
            ("kick", State::Room)
                if self
                    .room
                    .as_ref()
                    .is_some_and(|r| r.side == 1 && !r.is_server_hosted() && r.open.is_none()) =>
            {
                "room:kick".into()
            }
            ("copy", State::Room) if self.clipboard => "room:copy".into(),
            ("show", State::Profile) => "acct:show".into(),
            _ => return false,
        };
        self.action(&act);
        self.refresh();
        true
    }

    /// Ctrl+V: a room code from the clipboard (JOIN BY CODE).
    pub fn paste(&mut self) -> bool {
        if self.state == State::Replays {
            if let Some(text) = crate::clipboard::paste() {
                self.action(&format!("rpcode:{}", text.trim()));
                self.refresh();
                return true;
            }
            return false;
        }
        if self.state == State::Invite {
            self.invite_paste();
            self.refresh();
            return true;
        }
        if self.state == State::AddServer {
            self.server_paste();
            self.refresh();
            return true;
        }
        if self.state != State::Join || self.ui.focused() == Some("password") {
            return false;
        }
        let Some(text) = crate::clipboard::paste() else {
            return false;
        };
        let typed = format!("{}{}", self.typed, text.trim());
        self.type_code(&typed);
        if !self.ui.text_focused() {
            self.ui.edit("code");
        }
        self.refresh();
        true
    }

    /// ADD SERVER › PASTE: the address inside the copied message.
    fn server_paste(&mut self) {
        let found = crate::clipboard::paste().and_then(|t| crate::serveraddr::find(&t));
        self.ui.stop_edit();
        let (body, focus) = match &found {
            Some(a) => (
                tf("online.address_found", &[("addr", &a.to_uppercase())]),
                "dlg_primary",
            ),
            None => (t("online.address_not_found").into(), "server_paste"),
        };
        if let Some(d) = self.dialog.as_mut() {
            d.body = body;
        }
        if let Some(a) = found {
            self.ui.set_input("server_addr", &a);
            self.addr = a;
        }
        self.ui.set_focus(Some(focus));
    }

    /// The lobby row the focus is on.
    fn focused_room(&self) -> Option<&RoomSummary> {
        let f = self.ui.focused()?;
        let i: usize = f
            .strip_prefix("lobby_list[")?
            .split(']')
            .next()?
            .parse()
            .ok()?;
        self.rooms.get(i)
    }

    pub fn mouse(&mut self, ev: MouseEvent) {
        match ev {
            MouseEvent::Move(x, y) => {
                let was = self.mouse_px.replace((x, y));
                self.photo_mouse(was, (x, y));
            }
            MouseEvent::Left => {
                self.mouse_px = None;
                self.ui.mouse_move(None);
            }
            MouseEvent::Button(true) if self.after_fight.is_some() => self.tapped = true,
            MouseEvent::Button(down) => {
                self.photo_press(down);
                self.ui.mouse_button(down);
            }
            MouseEvent::Wheel(lines) if self.photo_zoom(1.0 + 0.06 * lines) => {}
            MouseEvent::Wheel(lines) => self.ui.mouse_wheel(lines),
            // (only the picture being framed follows the finger)
            MouseEvent::Pull(x, y) => self.photo_drag(x, y),
            MouseEvent::Pinch(k) => {
                self.photo_zoom(k);
            }
            MouseEvent::Grab(..) | MouseEvent::Release => {}
        }
    }

    fn join(&mut self, code: String, spectate: bool) {
        let (c, ch, pw) = (self.client.clone(), self.my_char(), self.password.clone());
        self.status = tf("online.joining_code", &[("code", &code)]);
        self.returning = None;
        self.room_lost = None;
        self.rematch.clear();
        if let Ok(mut p) = ROOM_PASSWORD.lock() {
            p.clone_from(&pw);
        }
        self.error.clear();
        self.room = None;
        self.jobs.push(Job::Room(Pending::spawn(move || {
            c.join_room(&code, &ch, &pw, spectate)
        })));
        self.state = State::Room;
    }

    fn enter_queue(&mut self, ranked: bool) {
        let (c, ch) = (self.client.clone(), self.my_char());
        let max = self
            .config
            .net
            .good_connections_only
            .then_some(GOOD_PING_MS);
        let rtt = self.server_ping();
        self.ranked = ranked;
        if ranked && self.arena {
            self.warm_usual();
        }
        self.queue = None;
        self.quick_rooms = false;
        self.search += 1;
        self.error.clear();
        self.status = t("online.entering_queue").into();
        self.state = State::Queue;
        self.jobs.push(Job::Queue(
            self.search,
            Pending::spawn(move || c.enter_queue(&ch, ranked, max, rtt)),
        ));
    }

    /// `[net]` as this screen left it.
    pub fn net(&self) -> &crate::config::Net {
        &self.config.net
    }

    fn save_config(&self) {
        let mut c = crate::config::Config::load(&self.root);
        c.net.take_online(&self.config.net);
        if let Err(e) = c.save(&self.root) {
            log::warn!("could not save rugen.toml: {e}");
        }
    }

    fn action(&mut self, a: &str) -> Option<Transition> {
        let (head, arg) = a.split_once(':').unwrap_or((a, ""));
        match (head, arg) {
            ("back", _) | ("title", _) => {
                if self.leaves_screen() {
                    return Some(Transition::Title);
                }
                self.cancel();
            }
            ("dialog", "close") => {
                self.dialog = None;
                self.drop_pending();
                if self.state == State::AddServer {
                    self.state = State::Servers;
                }
            }
            ("fightrules", page) => {
                self.dialog = Some(self.rules_dialog(page.parse().unwrap_or(0)));
            }
            // a `rugen://server/` link, accepted
            ("link", "yes") => {
                self.dialog = None;
                if let Some((addr, room)) = self.link.take() {
                    log::info!("online: link: server {addr}, room {room:?}");
                    self.state = State::Servers;
                    self.sel = self.list_server(&addr);
                    let addr = self.servers[self.sel].addr.clone();
                    self.pending_focus_key = Some(format!("srv_list[{}].row", self.sel));
                    self.pending_action = Some(match room {
                        Some(code) => format!("join:{code}"),
                        None => "lobby".into(),
                    });
                    self.connect(&addr);
                }
            }
            // a known server at a new address
            ("moved", answer) => {
                let (yes, addr) = answer.split_once(':')?;
                let addr = addr.to_string();
                self.dialog = None;
                if yes == "yes"
                    && let Identity::MovedFrom(old) = self.identity(&addr)
                {
                    self.server_moved(&old, &addr);
                    self.notice(t("online.moved_done"), t("online.moved_done_body"));
                } else {
                    self.keep_server_key(&addr);
                }
                if self.state == State::Profile {
                    self.open_profile();
                } else if self.pending_action.is_some() || yes == "yes" {
                    self.connect_now(&addr);
                }
            }
            // another server at a known address
            ("stranger", answer) => {
                let addr = answer.split_once(':')?.1.to_string();
                self.dialog = None;
                set_aside(&mut self.profile, &addr);
                self.accounts.remove(&addr);
                self.keep_server_key(&addr);
                self.profile.save(&self.root);
                if self.state == State::Profile {
                    self.open_profile();
                } else {
                    self.connect_now(&addr);
                }
            }
            // PROFILE: AGREE shows the consent dialog (its answer stays on
            // the page), WITHDRAW takes the consent back at once
            ("consent", answer) if answer.starts_with("ask:") => {
                let server = answer.trim_start_matches("ask:").to_string();
                self.consent_from_profile = true;
                self.dialog = Some(self.consent_dialog(&server));
            }
            ("consent", answer) if answer.starts_with("withdraw:") => {
                let server = answer.trim_start_matches("withdraw:").to_string();
                self.withdraw_consent(&server);
            }
            ("consent", answer) => {
                let (yes, server) = match answer.split_once(':') {
                    Some(("yes", s)) => (true, s.to_string()),
                    Some((_, s)) => (false, s.to_string()),
                    None => return None,
                };
                self.dialog = None;
                let from_profile = std::mem::take(&mut self.consent_from_profile);
                if yes {
                    let days = self.server_days(&server);
                    self.profile.online_consent.insert(
                        server.clone(),
                        crate::uiscreen::Consent {
                            version: crate::uiscreen::CONSENT_VERSION,
                            days: if days == 0 {
                                crate::uiscreen::CONSENT_DAYS
                            } else {
                                days
                            },
                            at: now_secs(),
                        },
                    );
                    self.profile.save(&self.root);
                } else {
                    self.consent_declined.insert(server.clone());
                    self.notice(
                        t("online.nothing_will_be_uploaded"),
                        t("online.you_can_still_play_when_both_have_the_fighters"),
                    );
                }
                if from_profile {
                    // the answer applies to the session's client at once
                    if official::same_server(&self.client.server, &server) {
                        self.client.consent = self.consent_for(&server);
                    }
                } else {
                    self.connect(&server);
                }
            }
            ("dialog", "details") => {
                if let Some(d) = self.dialog.as_mut() {
                    d.show_details = !d.show_details;
                }
            }
            ("toast", "dismiss") => self.toast = None,
            ("toast", "retry") => {
                if let Some(r) = self.toast.take().and_then(|t| t.retry) {
                    return self.action(&r);
                }
            }
            ("retry", "servers") => {
                self.sought.clear();
                for r in &mut self.servers {
                    r.error = false;
                }
                self.probe_servers();
            }
            ("retry", what) => {
                if let Some(a) = what.strip_prefix("hub-") {
                    let addr = self.servers.get(self.sel).map(|r| r.addr.clone());
                    if let Some(addr) = addr {
                        self.pending_action = Some(a.to_string());
                        self.connect(&addr);
                    }
                }
            }
            ("online", "profile") => self.open_profile(),
            ("acct", rest) => {
                let (what, arg) = rest.split_once(':').unwrap_or((rest, ""));
                match what {
                    "open" => {
                        if let Ok(i) = arg.parse::<usize>() {
                            self.select_account(i);
                            // ENTER on a card: into its form (or its buttons)
                            let first = if self.acct_form == AcctForm::Password
                                || matches!(
                                    self.acct_state(i),
                                    AcctState::None | AcctState::Anonymous
                                ) && self.has_accounts(&self.acct_addr())
                                    && !self.servers[i].error
                            {
                                self.form_fields()[0]
                            } else {
                                "acct_btn0"
                            };
                            self.refresh();
                            if first.starts_with("acct_btn") {
                                self.ui.set_focus(Some(first));
                            } else {
                                self.ui.edit(first);
                            }
                        }
                    }
                    "tab" => match arg {
                        "create" => self.open_form(AcctForm::Create),
                        "login" => self.open_form(AcctForm::Login),
                        "claim" => self.open_form(AcctForm::Claim),
                        "password" => self.open_form(AcctForm::Password),
                        _ => {}
                    },
                    "password" => self.open_form(AcctForm::Password),
                    "cancel_password" => {
                        self.clear_form();
                        self.acct_form = self.default_form(self.acct_server);
                        self.ui.set_focus(Some("acct_btn0"));
                    }
                    "logout" => self.logout(false),
                    "logout_all" => self.logout(true),
                    // LINK WEBSITE: the code panel; REFRESH asks again
                    "link" => {
                        self.acct_link = true;
                        self.link_code = None;
                        self.request_link_code();
                        self.pending_focus_key = Some("acct_link_refresh".into());
                    }
                    "link_refresh" => self.request_link_code(),
                    "link_back" => {
                        self.acct_link = false;
                        self.link_code = None;
                        self.link_error.clear();
                        self.pending_focus_key = Some("acct_btn3".into());
                    }
                    "show" => self.acct_show = !self.acct_show,
                    "submit" => self.submit_form(),
                    "next" => {
                        let id = format!("acct_{arg}");
                        self.next_field(&id, true);
                    }
                    "enter" => {
                        self.connect_after = false;
                        let addr = self.acct_addr();
                        self.state = State::Servers;
                        self.sel = self.acct_server;
                        self.connect(&addr);
                        if self.state == State::Servers {
                            self.pending_focus_key = Some(format!("srv_list[{}].row", self.sel));
                        }
                    }
                    _ => {}
                }
            }
            ("acct_user", v) => {
                self.acct_user = v
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
                    .take(rugen_proto::account::USERNAME_MAX)
                    .collect();
                self.ui.set_input("acct_user", &self.acct_user);
            }
            ("acct_pass", v) => {
                self.acct_pass = v.chars().take(rugen_proto::account::PASSWORD_MAX).collect();
            }
            ("acct_new", v) => {
                self.acct_new = v.chars().take(rugen_proto::account::PASSWORD_MAX).collect();
            }
            ("acct_again", v) => {
                self.acct_again = v.chars().take(rugen_proto::account::PASSWORD_MAX).collect();
            }
            ("server", i) => {
                if let Ok(i) = i.parse::<usize>()
                    && i < self.servers.len()
                {
                    self.sel = i;
                    if let Some(d) = self.version_dialog(i) {
                        self.dialog = Some(d);
                    } else if self.servers[i].error {
                        let name = self.row_name(i);
                        self.problem(
                            tf("online.cant_reach", &[("server", &fit(&name, 20))]),
                            t("online.the_server_is_offline_or_wrong").into(),
                            Some("retry:servers".into()),
                        );
                    } else if self.row_usable(i) {
                        let arena = self.is_arena(i);
                        self.ui
                            .set_focus(Some(if arena { "arena_enter" } else { "hub_quick" }));
                    }
                }
            }
            ("hub", what) => {
                let row = self.servers.get(self.sel)?;
                if !self.row_usable(self.sel) {
                    return None;
                }
                let addr = row.addr.clone();
                self.pending_action = Some(what.to_string());
                self.connect(&addr);
            }
            ("arena", what) => self.arena_action(what),
            ("card", what) => self.card_action(what),
            ("secret", what) => self.secret_action(what),
            ("online", "servers") => self.open_hub(),
            ("online", "remove") => {
                if let Some(r) = self
                    .servers
                    .get(self.sel)
                    .filter(|r| !r.official && r.public.is_none())
                {
                    let _ = r;
                    let name = fit(&self.row_name(self.sel), 22);
                    self.dialog = Some(Dialog {
                        kicker: t("online.remove_server").into(),
                        title: tf("online.remove_name", &[("name", &name)]),
                        body: t("online.it_leaves_your_list").into(),
                        primary: (
                            t("online.remove").into(),
                            format!("server_remove:{}", self.sel),
                        ),
                        secondary: Some((t("online.cancel").into(), "dialog:close".into())),
                        ..Default::default()
                    });
                }
            }
            // the player's own server: the Wugen Server app, or where to get it
            ("online", "host") => {
                if !open_host_app() {
                    self.dialog = Some(Dialog {
                        kicker: t("online.host_mine").into(),
                        title: t("online.host_get").into(),
                        body: t("online.host_get_body").into(),
                        primary: (t("online.host_download").into(), "online:host_get".into()),
                        secondary: Some((t("online.cancel").into(), "dialog:close".into())),
                        ..Default::default()
                    });
                }
            }
            ("online", "host_get") => {
                self.dialog = None;
                crate::update::open_url(HOST_APP_APK);
            }
            ("server_remove", i) => {
                self.dialog = None;
                if let Some(row) = i.parse::<usize>().ok().and_then(|i| self.servers.get(i))
                    && !row.official
                {
                    let addr = row.addr.clone();
                    let name = self.row_name(i.parse().unwrap_or(0));
                    self.config.net.remove_server(&addr, official::server());
                    self.servers.retain(|r| r.addr != addr);
                    self.save_config();
                    if account_for(&self.profile, &self.config, &addr).1.is_empty()
                        && self.profile.online_keys.remove(&addr).is_some()
                    {
                        self.profile.save(&self.root);
                    }
                    self.notice(
                        &tf("online.removed_name", &[("name", &fit(&name, 20))]),
                        t("online.add_it_again_any_time"),
                    );
                }
                self.sel = self.sel.min(self.servers.len().saturating_sub(1));
                self.state = State::Servers;
                self.pending_focus_key = Some(format!("srv_list[{}].row", self.sel));
                self.probe_servers();
            }
            ("online", "add") => {
                self.addr.clear();
                self.state = State::AddServer;
                self.dialog = Some(Dialog {
                    kicker: t("online.add_server_title").into(),
                    title: t("online.type_the_servers_address").into(),
                    body: t("online.add_server_body").into(),
                    primary: (t("online.add").into(), "server_add".into()),
                    secondary: Some((t("online.cancel").into(), "dialog:close".into())),
                    input: true,
                    ..Default::default()
                });
                self.ui.set_input("server_addr", "");
                self.refresh();
                // on a phone the text box covers the screen: PASTE first
                if cfg!(target_os = "android") && self.clipboard {
                    self.ui.set_focus(Some("server_paste"));
                } else {
                    self.ui.edit("server_addr");
                }
            }
            // (a whole message may be pasted: the address is found in it)
            ("server_addr", v) => {
                self.addr = v
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(ADDR_TEXT)
                    .collect();
                self.ui.set_input("server_addr", &self.addr);
            }
            ("server_paste", _) => self.server_paste(),
            ("server_add", _) => {
                if self.addr.trim().is_empty() {
                    self.ui.edit("server_addr");
                    return None;
                }
                let Some(addr) = crate::serveraddr::find(&self.addr) else {
                    if let Some(d) = self.dialog.as_mut() {
                        d.body = t("online.address_not_found").into();
                    }
                    return None;
                };
                self.dialog = None;
                self.state = State::Servers;
                if official::is_official_addr(&addr) {
                    self.notice(
                        t("online.already_listed"),
                        t("online.the_official_server_is_always_listed"),
                    );
                    return None;
                }
                match self
                    .servers
                    .iter()
                    .position(|r| official::same_server(&r.addr, &addr))
                {
                    Some(i) => self.sel = i,
                    None => {
                        self.sel = self.list_server(&addr);
                        self.notice(
                            &tf(
                                "online.saved_addr",
                                &[("addr", &fit(&addr.to_uppercase(), 22))],
                            ),
                            t("online.asking_it_who_it_is"),
                        );
                    }
                }
                self.pending_focus_key = Some(format!("srv_list[{}].row", self.sel));
                self.probe_servers();
            }
            ("online", "lobby") => self.run_action("lobby"),
            ("lobby", rest) if rest.starts_with("live:") => {
                if let Ok(id) = rest["live:".len()..].parse::<u64>() {
                    let room = self
                        .rooms
                        .iter()
                        .find(|r| r.live_match == id)
                        .map(|r| r.code.clone());
                    self.start_live_watch(id, room);
                }
            }
            ("lobby", rest) => {
                let (kind, code) = rest.split_once(':').unwrap_or(("join", rest));
                // a host of another version: say so instead of trying
                if let Some(e) = self
                    .rooms
                    .iter()
                    .find(|r| r.code == code)
                    .and_then(room_error)
                {
                    self.dialog = Some(Dialog {
                        kicker: t("online.cant_join_this_room").into(),
                        title: t("online.its_host_plays_another_version").into(),
                        body: e,
                        primary: (t("common.ok").into(), "dialog:close".into()),
                        ..Default::default()
                    });
                    return None;
                }
                let locked = self.rooms.iter().any(|r| r.code == code && r.locked);
                if locked && self.password.is_empty() {
                    // ask for the password first, then join
                    self.typed = code.to_string();
                    self.code_bad = None;
                    self.state = State::Join;
                    self.ui.set_input("code", &self.typed);
                    self.ui.set_input("password", "");
                    self.refresh();
                    self.ui.edit("password");
                    return None;
                }
                self.join(code.to_string(), kind == "watch");
            }
            ("online", "history") => {
                self.hist = self.history_json();
                self.state = State::History;
                self.pending_focus_key = Some("hist_where".into());
            }
            ("hist", dir) => {
                self.hist_here = form_choice(dir, 2, usize::from(self.hist_here)) == 1;
                self.hist = self.history_json();
            }
            ("room", "options") => {
                let me = self.my_id();
                let hosts = |r: &&RoomInfo| r.open.as_ref().is_some_and(|o| o.host == me);
                let r = (self.room.as_ref()).filter(|r| self.can_edit || hosts(r))?;
                self.form = Form {
                    name: r.name.chars().take(24).collect(),
                    password: if r.locked { KEPT_PASSWORD } else { "" }.into(),
                    public: r.public,
                    rules: r.rules.clone(),
                    spectators: r.max_spectators,
                    tournament: 0,
                    bots: 0,
                };
                self.editing = Some(r.code.clone());
                self.state = State::Create;
                self.ui.set_input("room_name", &self.form.name);
                self.ui.set_input("cr_pass", &self.form.password);
                self.pending_focus_key = Some("cr_rounds".into());
            }
            ("online", "create") => {
                self.editing = None;
                let official = self.trust_of(&self.client.server).is_official();
                self.form = Form {
                    rules: Rules {
                        life: if official { LIFE_DEFAULT } else { ROOM_LIFE },
                        ..Rules::default()
                    },
                    name: fit(
                        &tf("online.someones_room", &[("name", &self.my_name())]),
                        24,
                    ),
                    ..Form::default()
                };
                self.state = State::Create;
                self.ui.set_input("room_name", &self.form.name);
                self.ui.set_input("cr_pass", "");
                self.pending_focus_key = Some("room_name".into());
                // a phone's text box would cover the options
                self.pending_edit = cfg!(not(target_os = "android"));
            }
            ("room_name", v) => {
                // what the server keeps in a name
                self.form.name = v
                    .chars()
                    .filter(|c| {
                        c.is_alphanumeric() || matches!(c, '_' | '-' | ' ' | '!' | '?' | '.' | '\'')
                    })
                    .take(24)
                    .collect();
                self.ui.set_input("room_name", &self.form.name);
            }
            ("room_password", v) => {
                self.form.password = typed_password(&self.form.password, v);
                self.ui.set_input("cr_pass", &self.form.password);
            }
            ("form", what) => {
                let (what, dir) = what.split_once(':').unwrap_or((what, "+"));
                let pick = |n: usize, cur: usize| form_choice(dir, n, cur);
                let fallback = tf("online.someones_room", &[("name", &self.my_name())]);
                let bots = self.form_bots();
                let open = self.form_open();
                let modes = if self.form_arenas() > 0 { 6 } else { 4 };
                let f = &mut self.form;
                match what {
                    "public" => f.public = pick(2, usize::from(!f.public)) == 0,
                    "rounds" => {
                        let cur = FORM_ROUNDS.iter().position(|r| *r == f.rules.rounds);
                        f.rules.rounds = FORM_ROUNDS[pick(FORM_ROUNDS.len(), cur.unwrap_or(1))];
                    }
                    "time" => {
                        let cur = FORM_TIMES.iter().position(|t| *t == f.rules.round_time);
                        f.rules.round_time = FORM_TIMES[pick(FORM_TIMES.len(), cur.unwrap_or(1))];
                    }
                    "mode" if open => {
                        let size = f.rules.arena().map_or(f.rules.team_size(), |a| a.1);
                        match pick(modes, form_mode(&f.rules)) {
                            1 => f.rules.set_team("turns", size),
                            2 => f.rules.set_team("tag", size),
                            3 => f.rules.mode = "arena".into(),
                            4 => f.rules.set_team("free", size),
                            5 => f.rules.set_team("brawl", size),
                            _ => f.rules.set_team("", 1),
                        }
                    }
                    "mode" => {
                        let arena = pick(2, usize::from(f.rules.mode == "arena")) == 1;
                        f.rules.mode = if arena { "arena" } else { "classic" }.into();
                    }
                    "chars" => {
                        let mirror = pick(2, usize::from(f.rules.chars == "mirror")) == 1;
                        f.rules.chars = if mirror { "mirror" } else { "free" }.into();
                    }
                    "size" => {
                        let all = FighterSize::ALL;
                        let cur = all.iter().position(|v| *v == room_size(&f.rules));
                        f.rules.fighter_size =
                            all[pick(all.len(), cur.unwrap_or(3))].as_str().into();
                    }
                    "spect" if open && f.rules.arena().is_some() => {
                        if let Some((kind, n)) = f.rules.arena() {
                            let cur = ARENA_SIZES.iter().position(|a| a.0 == n).unwrap_or(0);
                            let (kind, i) = (kind.to_string(), pick(ARENA_SIZES.len(), cur));
                            f.rules.set_team(&kind, ARENA_SIZES[i].0);
                        }
                    }
                    "spect" if open => {
                        if let Some((kind, size)) = f.rules.team() {
                            let (kind, n) = (kind.to_string(), pick(3, size - 2) + 2);
                            f.rules.set_team(&kind, n);
                        }
                    }
                    "spect" if bots => f.bots = pick(4, usize::from(f.bots.min(3))) as u8,
                    "spect" => {
                        let cur = FORM_SPECTATORS.iter().position(|s| *s == f.spectators);
                        f.spectators =
                            FORM_SPECTATORS[pick(FORM_SPECTATORS.len(), cur.unwrap_or(1))];
                    }
                    "life" => {
                        // 1000 to 10000 in steps of 500; drawn as ◀ 5000 ▶
                        let dir = match dir {
                            "0" => "-",
                            "1" => "",
                            "2" => "+",
                            d => d,
                        };
                        let cur = room_life(&f.rules).unwrap_or(5000) / 500 - 2;
                        let i = form_choice(dir, 19, cur.max(0) as usize);
                        f.rules.life = (i as u16 + 2) * 500;
                    }
                    "format" => {
                        let cur = FORM_FORMATS.iter().position(|t| *t == f.tournament);
                        f.tournament = FORM_FORMATS[pick(FORM_FORMATS.len(), cur.unwrap_or(0))];
                        // (a bracket is fought one against one)
                        if f.tournament > 0 && f.rules.mode.starts_with("classic+") {
                            f.rules.set_team("", 1);
                        }
                    }
                    "go" if self.editing.is_some() => {
                        let code = self.editing.take().unwrap_or_default();
                        let opts = RoomOptions {
                            name: f.name.trim().to_string(),
                            public: f.public,
                            rules: f.rules.clone(),
                            max_spectators: f.spectators,
                            ..Default::default()
                        };
                        let password = (f.password != KEPT_PASSWORD).then(|| f.password.clone());
                        let c = self.client.clone();
                        self.state = State::Room;
                        self.pending_focus_key = Some("room_options".into());
                        self.jobs.push(Job::RoomSave(Pending::spawn(move || {
                            c.set_room_options(&code, &opts, password.as_deref())
                        })));
                    }
                    "go" => {
                        let opts = RoomOptions {
                            name: if f.name.trim().is_empty() {
                                fallback
                            } else {
                                f.name.trim().to_string()
                            },
                            public: f.public,
                            password: f.password.clone(),
                            rules: Rules {
                                stage: self.config.net.stage.clone(),
                                ..f.rules.clone()
                            },
                            max_spectators: f.spectators,
                            tournament: f.tournament,
                            bots: if bots { f.bots } else { 0 },
                        };
                        let (c, ch) = (self.client.clone(), self.my_char());
                        self.room = None;
                        self.used_ticket = None;
                        self.status = t("online.creating_the_room").into();
                        self.state = State::Room;
                        self.ui.set_focus(None);
                        self.jobs
                            .push(Job::Room(Pending::spawn(move || c.create_room(&ch, &opts))));
                    }
                    _ => {}
                }
            }
            ("typed", v) => self.type_code(v),
            ("pw", v) => {
                self.password = v.chars().take(32).collect();
                self.ui.set_input("password", &self.password);
            }
            ("join", what) => {
                if self.typed.chars().count() == rugen_proto::room_code::LEN {
                    self.join(self.typed.clone(), what == "watch");
                } else {
                    self.ui.edit("code");
                }
            }
            ("online", "join") => {
                self.typed.clear();
                self.password.clear();
                self.code_bad = None;
                self.state = State::Join;
                self.ui.set_input("code", "");
                self.ui.set_input("password", "");
                self.refresh();
                self.ui.edit("code");
                // `[net] room` in rugen.toml pre-fills the code
                let preset = rugen_proto::room_code::normalize(&self.config.net.room);
                if preset.chars().count() == rugen_proto::room_code::LEN {
                    self.type_code(&preset);
                }
            }
            ("after", "rematch") => self.ask_again(Again::Same),
            ("after", "change") => self.ask_again(Again::Change),
            ("after", "exit") => self.close_after(),
            ("room", "leave") => {
                self.dialog = None;
                if self.state == State::Room {
                    self.exit_state();
                }
            }
            ("room", rest) => {
                let code = self.room.as_ref().map(|r| r.code.clone())?;
                let c = self.client.clone();
                let (what, id) = rest.split_once(':').unwrap_or((rest, ""));
                let id = id.parse::<u64>().ok();
                if let Some(id) = id {
                    self.dialog = None;
                    let me = self.my_id();
                    let asked = (self.room.as_ref())
                        .and_then(|r| r.open.as_ref())
                        .and_then(|o| o.asks.iter().find(|a| a[0] == me))
                        .map(|a| a[1]);
                    match what {
                        "member" => self.dialog = self.member_dialog(id),
                        "kick" => self
                            .jobs
                            .push(Job::RoomAsk(Pending::spawn(move || c.kick(&code, id)))),
                        "duel" | "unduel" => {
                            let on = what == "duel";
                            self.error.clear();
                            self.jobs.push(Job::RoomAsk(Pending::spawn(move || {
                                c.challenge(&code, id, on)
                            })));
                        }
                        "watch" => {
                            // (nobody begins a fight with who is watching one)
                            if let Some(foe) = asked {
                                let code = code.clone();
                                self.jobs.push(Job::RoomAsk(Pending::spawn(move || {
                                    c.challenge(&code, foe, false)
                                })));
                            }
                            self.start_live_watch(id, Some(code));
                        }
                        _ => {}
                    }
                } else if rest == "kick" {
                    let target = self
                        .room
                        .as_ref()
                        .and_then(|r| r.members.iter().find(|m| m.role == 1))
                        .map(|m| m.profile.id);
                    if let Some(id) = target {
                        self.jobs
                            .push(Job::RoomAsk(Pending::spawn(move || c.kick(&code, id))));
                    }
                } else if rest == "rematch" {
                    self.notice(
                        t("online.rematch_asked"),
                        t("online.waiting_for_your_opponent_to_accept"),
                    );
                    self.ask_again(Again::Same);
                } else if rest == "copy" {
                    if crate::clipboard::copy(&code) {
                        self.notice(
                            &tf("online.copied_code", &[("code", &code)]),
                            t("online.paste_it_to_your_friend"),
                        );
                    } else {
                        self.clipboard = false;
                    }
                }
            }
            ("bk", "start") => {
                if let Some(code) = self.room.as_ref().map(|r| r.code.clone()) {
                    let c = self.client.clone();
                    self.jobs
                        .push(Job::Room(Pending::spawn(move || c.start_tournament(&code))));
                }
            }
            ("bk", "bot") => {
                // (before the server told its rules they could be missed)
                let known = self
                    .servers
                    .iter()
                    .any(|r| r.addr == self.client.server && r.info.is_some());
                let free = known && self.bot_prep.is_none();
                if let Some(p) = self.my_bot_pair().filter(|_| free) {
                    self.bot_pick = Some(p);
                    self.want_select = true;
                }
            }
            ("bk", "watch") => {
                // the bracket's live match, whichever box ENTER was on
                let live = self.room.as_ref().and_then(|r| {
                    let t = r.tournament.as_ref()?;
                    let [ri, i] = t.live?;
                    let m = t.rounds.get(ri as usize)?.get(i as usize)?;
                    (m.state == "live" && m.match_id > 0).then(|| (m.match_id, r.code.clone()))
                });
                match live {
                    Some((id, code)) => self.start_live_watch(id, Some(code)),
                    None => self.notice(
                        t("tournament.nothing_live"),
                        t("tournament.the_next_match_is_not_being_fought_yet"),
                    ),
                }
            }
            ("bk", "zoom") => self.bk_zoom = !self.bk_zoom,
            ("bk", "podium") => self.bk_tree = !self.bk_tree,
            ("bk", _) => {}
            ("rpcode", v) => {
                let code: String = v
                    .chars()
                    .filter(|c| !matches!(c, '-' | ' '))
                    .map(|c| c.to_ascii_uppercase())
                    .filter(|c| rugen_proto::room_code::ALPHABET.contains(*c))
                    .take(rugen_proto::stream::replay_code::LEN)
                    .collect();
                self.rp_typed = code;
                self.ui.set_input("rp_code", &self.rp_typed);
            }
            ("rp", "share") => {
                let played = last_played(&self.root);
                match played {
                    Some(p)
                        if self
                            .rp_shared
                            .as_ref()
                            .is_some_and(|r| r.match_id == p.match_id) =>
                    {
                        self.action("rp:copy");
                    }
                    Some(p) => {
                        let c = self.client.clone();
                        self.rp_note = t("replay.sharing").into();
                        self.jobs.push(Job::Share(Pending::spawn(move || {
                            c.share_replay(p.match_id)
                        })));
                    }
                    None => self.rp_note = t("replay.play_an_online_match_first").into(),
                }
            }
            ("rp", "copy") => {
                if let Some(r) = &self.rp_shared {
                    let shown = rugen_proto::stream::replay_code::display(&r.code);
                    self.rp_note = if crate::clipboard::copy(&shown) {
                        tf("replay.code_copied", &[("code", &shown)])
                    } else {
                        tf("replay.code_n", &[("code", &shown)])
                    };
                }
            }
            ("rp", "save") => self.save_last_replay(),
            ("rp", "watch") => {
                let code = self.rp_typed.clone();
                self.fetch_replay(&code);
            }
            ("rp", rest) if rest.starts_with("recent:") => {
                let i: usize = rest["recent:".len()..].parse().unwrap_or(usize::MAX);
                if let Some(r) = self.profile.recent_replays.get(i).cloned() {
                    self.fetch_replay(&r.code);
                }
            }
            ("board", "older") => self.step_season(-1),
            ("board", "tab:players") => self.board_tab(false),
            ("board", "tab:fighters") => self.board_tab(true),
            ("board", "tab") => self.board_tab(!self.board_fighters),
            ("board", "fighter:-") => self.step_fighter(-1),
            ("board", "fighter:+") => self.step_fighter(1),
            ("board", "newer") => self.step_season(1),
            ("online", "quick") => self.run_action("quick"),
            ("online", "ranked") => self.run_action("ranked"),
            ("online", "board") => self.run_action("board"),
            ("online", "cancel") => self.cancel(),
            ("online", "lan") => {
                self.error.clear();
                self.status.clear();
                self.state = State::Direct;
                self.ui.set_input("addr", &self.addr);
                self.ui.set_focus(Some("direct_side"));
            }
            // the choice is made while nobody waits for us
            ("direct_side", _) | ("direct", "pick") if self.lan.is_some() => {}
            ("direct_side", d) => {
                self.status.clear();
                self.direct_side = match d {
                    "toggle" => 1 - self.direct_side,
                    d => usize::from(d == "+"),
                };
            }
            ("direct", "pick") => self.want_lan_select = true,
            ("direct", "go") if self.lan.is_some() => self.lan = None,
            ("addr", v) => {
                self.addr = v
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '-'))
                    .take(40)
                    .collect();
                self.ui.set_input("addr", &self.addr);
            }
            ("direct", "go") => self.direct_go(),
            ("direct", "invite") => {
                self.lan = None;
                self.open_invite();
            }
            ("inv", what) => self.invite_action(what),
            ("invcode", v) => {
                self.inv_typed = v.chars().take(400).collect();
                // pasted whole: no need to press anything
                if rugen_net::invite::Code::parse(&self.inv_typed).is_ok() {
                    self.invite_use(&self.inv_typed.clone());
                }
            }
            ("mx", "confirm") => {
                if let Some(mx) = &self.mx {
                    mx.driver.accept();
                }
            }
            ("fit", "make") => {
                self.dialog = None;
                self.fitting.make(&self.lib);
            }
            ("fit", what) => {
                self.dialog = None;
                match what.strip_prefix("use:") {
                    // with the stage picked before
                    Some(id) if self.mx.is_some() => {
                        let stage = LAST_STAGE.lock().ok().and_then(|s| s.clone());
                        self.picked(id, stage);
                    }
                    _ => {}
                }
            }
            ("mx", "change") => {
                if self.mx.is_some() {
                    self.want_select = true;
                }
            }
            ("mx", "leave") => self.leave_matchup(t("online.you_left_the_matchup")),
            ("netplay", _) => return Some(Transition::Netplay),
            _ => log::warn!("online: unknown action {a:?}"),
        }
        None
    }

    /// JOIN BY CODE: what was typed, upper-cased; characters no code ever
    /// uses (0 O 1 I, punctuation) are refused with a hint.
    fn type_code(&mut self, v: &str) {
        self.code_bad = None;
        let mut code = String::new();
        for c in v.chars().filter(|c| !c.is_whitespace()) {
            let c = c.to_ascii_uppercase();
            if rugen_proto::room_code::valid_char(c) {
                if code.chars().count() < rugen_proto::room_code::LEN {
                    code.push(c);
                }
            } else {
                self.code_bad = Some(c);
            }
        }
        self.typed = code;
        self.ui.set_input("code", &self.typed);
    }

    /// Back to the hub, on the server in use (or the selected one).
    fn open_hub(&mut self) {
        if self.arena && self.arena_open() {
            self.probe_servers();
            self.enter_arena();
            return;
        }
        self.arena = false;
        if let Some(i) = self
            .servers
            .iter()
            .position(|r| official::same_server(&r.addr, &self.client.server))
        {
            self.sel = i;
        }
        self.state = State::Servers;
        self.pending_action = None;
        self.pending_focus_key = Some(format!("srv_list[{}].row", self.sel));
        self.probe_servers();
    }

    /// We join the direct match (the host also chooses the stage).
    pub fn joins(&self) -> bool {
        match crate::invite::view() {
            Some((host, _)) if self.state == State::Invite => !host,
            _ => self.direct_side == 1,
        }
    }

    /// Our fighter and, as host, the stage (ids) of the next direct match.
    pub fn lan_picked(&mut self, fighter: String, colour: u8, stage: Option<String>) {
        self.config.net.p1 = fighter;
        self.config.net.colour = colour;
        if let Some(stage) = stage {
            self.config.net.stage = stage;
        }
        self.status.clear();
        self.save_config();
        self.ui.set_focus(Some(if self.state == State::Invite {
            "inv_one"
        } else {
            "direct_go"
        }));
        self.refresh();
    }

    /// Direct match: wait for the player at the typed address (see
    /// [`crate::lan`]); [`Self::poll_lan`] starts the fight.
    fn direct_go(&mut self) {
        use std::net::ToSocketAddrs as _;
        let typed = self.addr.trim();
        if typed.is_empty() {
            self.status = t("online.type_an_address_eg").into();
            self.ui.edit("addr");
            return;
        }
        let with_port = if typed.contains(':') {
            typed.to_string()
        } else {
            format!("{typed}:{}", self.config.net.port)
        };
        let Some(remote) = with_port.to_socket_addrs().ok().and_then(|mut a| a.next()) else {
            self.status = tf(
                "online.cannot_reach_addr",
                &[("addr", &with_port.to_uppercase())],
            );
            self.ui.edit("addr");
            return;
        };
        self.meet(remote);
    }

    /// Wait for the other player at `remote`, with our choice (as host).
    fn meet(&mut self, remote: std::net::SocketAddr) {
        use crate::lan::{Seat, Wait, pick_of};
        let mut n = self.config.net.clone();
        let host = self.direct_side == 0;
        let known = |id: &str| self.lib.find_char(id.trim()).is_some();
        if !known(&n.p1) {
            self.status = t("online.lan_choose_first").into();
            self.ui.set_focus(Some("direct_pick"));
            return;
        }
        let g = &self.config.game;
        let rules = crate::play::LanRules {
            fighter_size: g.fighter_size,
            movement: rugen_sim::world::Movement {
                air_jumps: g.air_jumps,
                air_dash: g.air_dash,
                fast_fall: g.fast_fall,
            },
            seed: Some(crate::play::fresh_seed()),
            life: Some(g.life),
            zoom: Some(crate::play::camera_rule(&self.config.camera)),
            colours: true,
            root_power: true,
            skip: true,
            colour: n.colour,
        };
        let lib = self.lib.clone();
        // a fighter still being converted takes a while: not on this thread
        let seat = move || {
            let unusable = |f: &Path| {
                let what = rugen_content::manifest_for(f)
                    .map(|(_, m)| m.display_name.to_uppercase())
                    .unwrap_or_default();
                tf("online.lan_unusable", &[("what", &what)])
            };
            if !host {
                let def = net_char(&lib, &n.p1)
                    .ok_or_else(|| t("online.lan_choose_first").to_string())?;
                let mine = pick_of(&def).ok_or_else(|| unusable(&def))?;
                return Ok(Seat::Guest(
                    net_files(&lib, &n),
                    Some((mine, def, n.colour)),
                ));
            }
            // P2 is the guest's own; one too old to bring it plays ours
            n.p2.clone_from(&n.p1);
            let files = net_files(&lib, &n);
            let files = files.ok_or_else(|| t("online.lan_choose_first").to_string())?;
            let mut picks = Vec::new();
            for f in &files {
                picks.push(pick_of(f).ok_or_else(|| unusable(f))?);
            }
            let picks = picks.try_into().expect("three files, three picks");
            Ok(Seat::Host(Box::new((picks, files, rules))))
        };
        log::info!("online: direct match as side {}", self.direct_side + 1);
        self.status.clear();
        let port = self.config.net.port;
        self.lan = Some(Wait::start(port, remote, seat, self.lib.clone()));
    }

    /// The other player answered (or could not play): fight, or say why not.
    fn poll_lan(&mut self) {
        let Some(done) = self.lan.as_ref().and_then(crate::lan::Wait::poll) else {
            // the files on their way move the percentage
            if let Some(note) = self.lan.as_ref().map(crate::lan::Wait::note)
                && self.lan_note != note
            {
                self.lan_note = note;
                self.refresh();
            }
            return;
        };
        let remote = self.lan.take().map(|w| w.remote);
        match (done, remote) {
            (Ok((link, [p1, p2, stage])), Some(remote)) => {
                crate::lan::keep(link);
                self.pending_fight = Some(FightSetup {
                    sim: Default::default(),
                    life: None,
                    p1,
                    p2,
                    stage: Some(stage),
                    ai: [0, 0],
                    net: Some(NetMode::P2P {
                        port: self.config.net.port,
                        remote,
                        side: self.direct_side,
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
                });
            }
            (Err(e), _) => {
                log::warn!("lan: {e}");
                self.status = e;
                crate::invite::with(|r| r.tunnel.seat(false));
            }
            (Ok(_), None) => {}
        }
        self.refresh();
    }

    fn open_invite(&mut self) {
        self.status.clear();
        self.state = State::Invite;
        self.inv_typed.clear();
        self.ui.set_input("inv_code", "");
        self.ui.set_focus(Some("inv_one"));
    }

    /// Back from a match of an open room: there again.
    pub fn resume_invite(&mut self) {
        // (REMATCH asked for the next one already; it may even have begun)
        if crate::invite::view().is_none() {
            return;
        }
        self.open_invite();
        self.refresh();
    }

    fn invite_paste(&mut self) {
        match crate::clipboard::paste() {
            Some(text) => self.invite_use(&text),
            None => self.status = t("online.inv_bad_none").into(),
        }
    }

    /// A code from the other player: an invitation, or the answer to ours.
    fn invite_use(&mut self, text: &str) {
        use rugen_net::invite::{Bad, Code};
        let hosting = crate::invite::with(|r| r.tunnel.host);
        let done = Code::parse(text).and_then(|c| match (hosting, c.answer) {
            (Some(true), _) => crate::invite::with(|r| r.tunnel.answered(c)).unwrap_or(Ok(())),
            (_, true) => Err(Bad::WrongKind),
            (_, false) => {
                if let Err(e) = crate::invite::open(self.config.net.port, Some(c)) {
                    log::warn!("invite: {e}");
                    self.status = e;
                    return Ok(());
                }
                Ok(())
            }
        });
        match done {
            Ok(()) => {
                self.inv_typed.clear();
                self.ui.set_input("inv_code", "");
                self.ui.set_focus(Some("inv_one"));
                self.status.clear();
            }
            Err(bad) => {
                self.status = match bad {
                    Bad::NoCode => t("online.inv_bad_none"),
                    Bad::Broken => t("online.inv_bad_broken"),
                    Bad::WrongKind if hosting == Some(true) => t("online.inv_bad_not_answer"),
                    Bad::WrongKind => t("online.inv_bad_not_invite"),
                    Bad::Other => t("online.inv_bad_other"),
                }
                .into();
            }
        }
    }

    fn invite_action(&mut self, what: &str) {
        use rugen_net::invite::Status;
        let view = crate::invite::view();
        let status = view.as_ref().map(|(_, v)| v.status);
        let open = |r: Result<(), String>, me: &mut Self| {
            me.status = r
                .inspect_err(|e| log::warn!("invite: {e}"))
                .err()
                .unwrap_or_default();
        };
        let port = self.config.net.port;
        match (what, view) {
            ("use", _) => self.invite_use(&self.inv_typed.clone()),
            ("leave", _) => self.cancel(),
            _ if self.lan.is_some() => {}
            ("one", None) => open(crate::invite::open(port, None), self),
            ("two", None) => self.invite_paste(),
            ("one", _) if status == Some(Status::Lost) => {
                open(crate::invite::open(port, None), self);
            }
            ("two", _) if status == Some(Status::Lost) => {
                crate::invite::close();
                self.invite_paste();
            }
            ("one", Some((_, v))) if status == Some(Status::Connected) => {
                self.status.clear();
                if v.ready {
                    crate::invite::with(|r| r.tunnel.seat(false));
                } else if crate::invite::with(|r| r.offer(&v)).flatten().is_some() {
                    crate::invite::with(|r| r.tunnel.seat(true));
                }
            }
            ("two", Some(_)) if status == Some(Status::Connected) => {
                crate::invite::with(|r| r.tunnel.seat(false));
                self.want_lan_select = true;
            }
            ("one", Some((_, v))) if v.moved || v.status == Status::Offline => {
                open(crate::invite::reopen(port), self);
            }
            ("one", Some((_, v))) => {
                if let Some(code) = v.code {
                    self.status = if crate::invite::send(&code) {
                        t("online.inv_copied").into()
                    } else {
                        // no clipboard here: the code is on the screen
                        String::new()
                    };
                }
            }
            ("two", Some((true, _))) => self.invite_paste(),
            _ => {}
        }
    }

    /// Harness: `RUGEN_HARNESS_INVITE=host:DIR` / `guest:DIR` plays both
    /// players' part of a match by code; the codes travel as files in DIR.
    fn invite_harness(&mut self) {
        use rugen_net::invite::Status;
        let Ok(v) = std::env::var("RUGEN_HARNESS_INVITE") else {
            return;
        };
        let Some((role, dir)) = v.split_once(':') else {
            return;
        };
        // at a person's pace, and so that pictures catch each step
        if self.tick % 60 != 0 {
            return;
        }
        let dir = Path::new(dir);
        let host = role == "host";
        let (ours, theirs) = if host {
            ("invite", "answer")
        } else {
            ("answer", "invite")
        };
        let read = || std::fs::read_to_string(dir.join(theirs)).ok();
        match crate::invite::view() {
            None if self.state != State::Invite => self.open_invite(),
            None if host => self.invite_action("one"),
            None => {
                if let Some(code) = read() {
                    self.invite_use(&code);
                }
            }
            Some((_, v)) if v.status == Status::Connected => {
                let offered = crate::invite::with(|r| r.offer(&v)).flatten().is_some();
                if !v.ready && self.lan.is_none() && offered && self.tick > 240 {
                    self.invite_action("one");
                }
            }
            Some((_, v)) => {
                if let Some(code) = &v.code
                    && !dir.join(ours).exists()
                {
                    let _ = std::fs::write(dir.join("part"), code);
                    let _ = std::fs::rename(dir.join("part"), dir.join(ours));
                }
                if let Some(code) = read().filter(|_| host && v.status == Status::Ready) {
                    self.invite_use(&code);
                }
            }
        }
        self.refresh();
    }

    /// News of the room; both ready: the LAN meeting, through the tunnel.
    fn poll_invite(&mut self) {
        use rugen_net::invite::Status;
        self.invite_harness();
        if self.state != State::Invite {
            return;
        }
        let Some((host, view)) = crate::invite::view() else {
            if self.inv_seen.take().is_some() {
                self.refresh();
            }
            return;
        };
        let mut news = false;
        if view.status == Status::Connected {
            let n = &self.config.net;
            let stage = if host { n.stage.clone() } else { String::new() };
            let choice = [n.p1.clone(), String::new(), stage];
            let files = || {
                let (lib, mut n) = (self.lib.clone(), n.clone());
                move || {
                    n.p2.clone_from(&n.p1);
                    let chosen = if host {
                        net_files(&lib, &n)?.map(Some)
                    } else {
                        [None, Some(net_char(&lib, &n.p1)?), None]
                    };
                    Some((chosen, lib.data_dir()))
                }
            };
            news = crate::invite::with(|r| r.keep_offer(choice, files)) == Some(true);
        }
        if view.begin && self.lan.is_none() {
            let remote = crate::invite::with(|r| {
                r.tunnel.begun();
                r.tunnel.remote()
            });
            if let Some(remote) = remote {
                self.direct_side = usize::from(!host);
                self.meet(remote);
                if self.lan.is_none() {
                    crate::invite::with(|r| r.tunnel.seat(false));
                }
                news = true;
            }
        }
        // the other player went back out of it, or is gone (what it had to
        // say about it comes first)
        let left = self.lan.is_some() && (view.peer_left || view.status == Status::Lost);
        if !left {
            self.inv_left = None;
        } else if self
            .inv_left
            .get_or_insert_with(std::time::Instant::now)
            .elapsed()
            .as_secs()
            >= 2
        {
            self.lan = None;
            self.inv_left = None;
            crate::invite::with(|r| r.tunnel.seat(false));
            self.status = t("online.lan_lost").into();
            news = true;
        }
        let was = self.inv_seen.as_ref().map(|(_, v)| v.status);
        if was != Some(view.status) {
            if view.status == Status::Connected {
                self.status.clear();
            }
            self.ui.set_focus(Some("inv_one"));
        }
        // READY is new on the screen
        let offered = |v: &rugen_net::invite::View| !v.offer.is_empty();
        if news || offered(&view) != self.inv_seen.as_ref().is_some_and(|s| offered(&s.1)) {
            let ready = crate::invite::with(|r| r.offer(&view)).flatten().is_some();
            let key = if ready || view.status != Status::Connected {
                "inv_one"
            } else {
                "inv_two"
            };
            self.pending_focus_key = Some(key.into());
        }
        if news || self.inv_seen.as_ref().map(|(_, v)| v) != Some(&view) {
            self.inv_seen = Some((host, view));
            self.refresh();
        }
    }

    /// The `inv` block of the data context: a heading, what to do, our
    /// code, two buttons.
    fn invite_json(&self) -> Value {
        use rugen_net::invite::Status;
        let view = crate::invite::view();
        let said = |s: &str| {
            if self.status.is_empty() {
                s.to_string()
            } else {
                self.status.clone()
            }
        };
        let page = |head: &str, text: &str, one: &str, two: &str, code: &str, input: bool| {
            json!({
                "head": head, "text": text, "note": said(""), "one": one, "two": two,
                "has_one": !one.is_empty(), "has_two": !two.is_empty(),
                "code": code, "has_code": !code.is_empty(), "input": input,
                "warn": "", "leave": t("common.back"),
            })
        };
        let start = |head: &str| {
            page(
                head,
                t("online.inv_start"),
                t("online.inv_create"),
                t("online.inv_paste_invite"),
                "",
                true,
            )
        };
        let Some((host, v)) = view else {
            return start(t("online.inv_how"));
        };
        let code = v.code.as_deref().unwrap_or_default();
        let again = t("online.inv_again");
        match v.status {
            Status::Lost => start(t("online.inv_lost")),
            Status::Offline => page(
                t("online.inv_offline"),
                t("online.inv_try_wifi"),
                again,
                "",
                "",
                false,
            ),
            Status::Connected => {
                use crate::invite::Table;
                let table = crate::invite::with(|r| r.table(&v)).unwrap_or(Table::Us);
                let offer = match &table {
                    Table::Offer(o) => Some(o.clone()),
                    _ => None,
                };
                let warnings = offer
                    .as_ref()
                    .map(crate::invite::Offer::warnings)
                    .unwrap_or_default();
                let ping = v.ping_ms.map_or_else(|| "-".to_string(), |p| p.to_string());
                let text = match &table {
                    Table::Offer(o) => tf(
                        "online.direct_fighters_line",
                        &[
                            ("p1", &o.names[0]),
                            ("p2", &o.names[1]),
                            ("stage", &o.names[2]),
                        ],
                    ),
                    _ if crate::invite::with(|r| r.reading()) == Some(true) => {
                        t("online.inv_reading").into()
                    }
                    Table::Us => t("online.lan_choose_first").into(),
                    Table::Them(you) => tf("online.inv_they_pick", &[("you", you)]),
                };
                let warn = if warnings.is_empty() {
                    String::new()
                } else {
                    format!("{}. {}", warnings.join(". "), t("online.inv_warn"))
                };
                let one = match (&self.lan, &offer) {
                    (None, Some(_)) if v.ready => t("online.inv_not_ready"),
                    (None, Some(_)) => t("online.inv_ready"),
                    _ => "",
                };
                // (an older host chooses for both)
                let chosen_for = offer.as_ref().is_some_and(|o| !o.own) && !host;
                let two = match host {
                    _ if self.lan.is_some() || chosen_for => "",
                    true => t("online.lan_choose"),
                    false => t("online.lan_choose_mine"),
                };
                let mut j = page(
                    &tf("online.inv_connected", &[("ms", &ping)]),
                    &text,
                    one,
                    two,
                    "",
                    false,
                );
                j["warn"] = warn.into();
                j["note"] = match &self.lan {
                    Some(w) => w.note(),
                    None if v.ready => said(t("online.inv_they_wait")),
                    None if v.peer_ready => said(t("online.inv_they_ready")),
                    None => said(""),
                }
                .into();
                if self.lan.is_some() {
                    j["leave"] = t("online.cancel").into();
                }
                j
            }
            _ if v.moved => page(
                t("online.inv_moved"),
                t("online.inv_moved_text"),
                again,
                "",
                "",
                false,
            ),
            status => {
                let head = match status {
                    Status::Preparing => t("online.inv_preparing"),
                    Status::Hopeless => t("online.inv_hopeless"),
                    Status::Trying if host => t("online.inv_trying"),
                    _ if host => t("online.inv_host_head"),
                    _ => t("online.inv_guest_head"),
                };
                let text = match status {
                    Status::Hopeless => t("online.inv_try_wifi"),
                    _ if host => t("online.inv_host_text"),
                    _ => t("online.inv_guest_text"),
                };
                let one = if code.is_empty() {
                    ""
                } else {
                    t("online.inv_send")
                };
                let two = if host && !code.is_empty() {
                    t("online.inv_paste_answer")
                } else {
                    ""
                };
                let mut j = page(head, text, one, two, code, !two.is_empty());
                j["note"] = said(t("online.inv_private")).into();
                j
            }
        }
    }

    /// BACK leaves the ONLINE screen (to the home menu) from here.
    /// A question on the hub was closed without an answer: what waited for
    /// it is off.
    fn drop_pending(&mut self) {
        self.link = None;
        if self.state == State::Servers {
            self.pending_action = None;
            self.after_probe = None;
        }
    }

    fn leaves_screen(&self) -> bool {
        let overlay = self.dialog.is_some() || self.toast.as_ref().is_some_and(|t| t.error);
        !overlay
            && (self.state == State::Servers
                || (self.state == State::Profile && self.profile_from_title))
    }

    fn cancel(&mut self) {
        // a dialog, then an error toast, close before the screen
        if self.dialog.take().is_some() {
            self.consent_from_profile = false;
            self.drop_pending();
            if self.state == State::AddServer {
                self.state = State::Servers;
            }
            return;
        }
        if std::mem::take(&mut self.card_big) {
            return;
        }
        if self.state == State::Card && self.photo_left() {
            return;
        }
        if self.toast.as_ref().is_some_and(|t| t.error) {
            self.toast = None;
            return;
        }
        if self.after.is_some() {
            self.close_after();
            return;
        }
        // a stray press never closes the room
        if self.state == State::Room
            && self.auto.is_none()
            && self.room.as_ref().is_some_and(|r| r.side <= 2)
        {
            self.dialog = Some(self.leave_room_dialog());
            return;
        }
        self.exit_state();
    }

    /// Leave the page we are on, whatever it holds.
    fn exit_state(&mut self) {
        if self.state == State::Matchup {
            self.leave_matchup(t("online.you_left_the_matchup"));
            return;
        }
        if self.state == State::Watch {
            // the feed's worker stops once nobody holds it
            let room = self.watch.take().and_then(|w| w.room);
            match room {
                Some(code) if self.room.as_ref().is_some_and(|r| r.code == code) => {
                    self.state = State::Room;
                }
                _ => self.run_action("lobby"),
            }
            return;
        }
        if self.lan.take().is_some() {
            crate::invite::with(|r| r.tunnel.seat(false));
            return;
        }
        if self.state == State::Invite {
            crate::invite::close();
            self.inv_seen = None;
            self.status.clear();
            self.state = State::Direct;
            self.ui.set_input("addr", &self.addr);
            self.ui.set_focus(Some("direct_invite"));
            return;
        }
        if self.state == State::Create && self.editing.take().is_some() {
            // back to the room, nothing changed
            self.state = State::Room;
            self.pending_focus_key = Some("room_options".into());
            return;
        }
        if self.state == State::Card {
            self.card_done();
            return;
        }
        if self.state == State::Secret {
            self.secret_done();
            return;
        }
        if self.state == State::Quests {
            self.state = State::Arena;
            self.pending_focus_key = Some("arena_quests".into());
            return;
        }
        if self.state == State::Arena {
            self.arena = false;
        }
        if self.state == State::History && self.arena {
            self.open_hub();
            return;
        }
        if self.state == State::History {
            self.state = State::Servers;
            self.pending_focus_key = Some("hub_history".into());
            return;
        }
        match self.state {
            State::Queue => {
                self.stop_warming();
                let c = self.client.clone();
                self.jobs
                    .push(Job::Done(Pending::spawn(move || c.leave_queue())));
            }
            State::Room => {
                let code = self.room.as_ref().map(|r| r.code.clone());
                if let Some(code) = code.or_else(|| self.returning.clone()) {
                    let c = self.client.clone();
                    self.jobs
                        .push(Job::Done(Pending::spawn(move || c.leave_room(&code))));
                }
            }
            State::Profile if self.acct_form == AcctForm::Password => {
                // back to the account, not out of PROFILE
                self.action("acct:cancel_password");
                return;
            }
            State::Profile if self.acct_link => {
                self.action("acct:link_back");
                return;
            }
            State::Profile | State::Door => {
                self.clear_form();
                self.connect_after = false;
            }
            _ => {}
        }
        let to_arena = std::mem::take(&mut self.from_arena)
            && matches!(self.state, State::Create | State::Join);
        let back_to_lobby = !to_arena
            && matches!(self.state, State::Room | State::Create | State::Join)
            && !self.quick_room()
            && !self.client.server.is_empty()
            && self.client.key.is_some();
        self.room = None;
        self.returning = None;
        self.room_lost = None;
        self.rematch.clear();
        self.queue = None;
        self.typed.clear();
        self.password.clear();
        self.status.clear();
        self.code_bad = None;
        if back_to_lobby {
            self.run_action("lobby");
        } else {
            self.open_hub();
        }
    }

    /// Something failed: a toast in plain words (the raw error goes to
    /// the log), and back to a screen that still makes sense.
    fn fail(&mut self, what: &str, e: impl std::fmt::Display) {
        log::warn!("online: {what}: {e}");
        if let Some(mx) = self.mx.take() {
            mx.driver.leave();
        }
        self.auto_exit(&format!("{what}: {e}"));
        let server = if self.client.server.is_empty() {
            self.row_name(self.sel)
        } else {
            self.server_name()
        };
        let (title, body) = plain_error(what, &server, &e.to_string());
        let retry = match what {
            "lobby" => Some("retry:hub-lobby".to_string()),
            "leaderboard" => Some("retry:hub-board".to_string()),
            "queue" => Some(
                if self.ranked {
                    "retry:hub-ranked"
                } else {
                    "retry:hub-quick"
                }
                .to_string(),
            ),
            "register" => self
                .pending_action
                .clone()
                .map(|a| format!("retry:hub-{a}")),
            _ => None,
        };
        self.error = format!("{what}: {e}").to_uppercase();
        self.status.clear();
        self.pending_action = None;
        self.problem(title, body, retry);
        match self.state {
            State::Room | State::Create | State::Join
                if what == "room" && self.client.key.is_some() =>
            {
                self.run_action("lobby");
            }
            State::Servers
            | State::AddServer
            | State::Profile
            | State::Door
            | State::Arena
            | State::Card
            | State::Quests
            | State::Secret
            | State::Direct
            | State::Invite => {}
            _ => self.open_hub(),
        }
    }

    /// The server's list of who asked for a rematch: a new request from the
    /// opponent is announced, unless we asked too.
    fn rematch_asked(&mut self, r: &RoomInfo, asks: Vec<u64>) {
        let before = rematch_wanted(r, &self.rematch, self.my_id());
        self.rematch = asks;
        let now = rematch_wanted(r, &self.rematch, self.my_id());
        if now
            && !before
            && self.state != State::Matchup
            && let Some(foe) = &r.opponent
        {
            self.chime = true;
            // the menu says it already
            if self.after.is_some() {
                return;
            }
            let name = fit(&badge_name(foe), 17);
            self.notice(
                &tf("online.name_wants_a_rematch", &[("name", &name)]),
                t("online.accept_the_rematch"),
            );
        }
    }

    /// Harness: the host takes the first challenge, the others call the host.
    fn auto_duel(&mut self, r: &RoomInfo, now: &OpenRoom, me: u64) {
        let asker = now.asks.iter().find(|a| a[1] == me).map(|a| a[0]);
        let host = Some(now.host).filter(|h| *h != me && !now.asked(me, *h));
        let Some(foe) = asker.or(host) else {
            return;
        };
        if self.auto.as_ref().is_none_or(|a| a.spectate) || now.fight_of(foe).is_some() {
            return;
        }
        let (c, code) = (self.client.clone(), r.code.clone());
        self.jobs.push(Job::RoomAsk(Pending::spawn(move || {
            c.challenge(&code, foe, true)
        })));
    }

    /// Somebody of an open room asks us for a fight.
    fn room_news(&mut self, r: &RoomInfo) {
        let (Some(now), me) = (&r.open, self.my_id()) else {
            return;
        };
        if harness_room().is_some() && now.fight_of(me).is_none() {
            self.auto_duel(r, now, me);
        }
        let old = self.room.as_ref().filter(|o| o.code == r.code);
        let old = old.and_then(|o| o.open.as_ref());
        let new = |a: &&[u64; 2]| a[1] == me && old.is_none_or(|o| !o.asked(a[0], me));
        let Some(ask) = now.asks.iter().find(new) else {
            return;
        };
        let foe = r.members.iter().find(|m| m.profile.id == ask[0]);
        if self.state == State::Matchup || self.after.is_some() {
            return;
        }
        if let Some(foe) = foe {
            let name = fit(&badge_name(&foe.profile), 17);
            self.chime = true;
            self.notice(
                &tf("online.name_challenges_you", &[("name", &name)]),
                t("online.press_their_name_to_accept"),
            );
        }
    }

    fn room_update(&mut self, r: RoomInfo) {
        if r.side != 1
            && self.state == State::Room
            && let Some(old) = &self.room
            && old.code == r.code
            && old.rules != r.rules
        {
            // the tags on top already show them
            self.notice(
                t("online.the_host_changed_the_options"),
                &rules_tags(&r.rules).join(" · "),
            );
            self.chime = true;
        }
        self.room_news(&r);
        let host = r
            .members
            .iter()
            .find(|m| m.role == 0)
            .map_or(0, |m| m.profile.id);
        let chal = r
            .members
            .iter()
            .find(|m| m.role == 1)
            .map_or(0, |m| m.profile.id);
        // an open room: the two of our fight
        let ours = r.open.as_ref().and_then(|o| o.fight_of(self.my_id()));
        let (host, chal) = ours.map_or((host, chal), |f| (f.players[0], f.players[1]));
        // a bracket: the called pair plays (P1 = the higher seed)
        let (host, chal) = match r.tournament.as_ref().and_then(|t| {
            let [round, i] = t.live?;
            let m = t.rounds.get(round as usize)?.get(i as usize)?;
            Some((m.p1?, m.p2?))
        }) {
            Some(p) => p,
            None => (host, chal),
        };
        // a new match in this room: its matchup phase (pick, verdict, sync)
        if r.side <= 2
            && let Some(mv) = &r.matchup
            && mv.phase != "failed"
            && mv.phase != "started"
            && !started_before(mv.id)
            && self.mx.as_ref().is_none_or(|m| m.driver.id != mv.id)
            && !self.error.starts_with("MATCHUP")
        {
            log::info!("online: room {} match {} - matchup", r.code, mv.id);
            self.rematch.clear();
            // somebody joined, or accepted, while we were at the options
            self.editing = None;
            let (id, code) = (mv.id, r.code.clone());
            self.room = Some(r);
            self.start_matchup(id, [host, chal], false, Some(code));
            return;
        }
        // watching: the match runs, fetch its fighters and join the relay
        if r.side > 2 && r.ready && r.ticket.is_some() && !started_before(r.match_id) {
            self.start_watching(&r);
            self.room = Some(r);
            return;
        }
        if self.state == State::Matchup {
            self.room = Some(r);
            return;
        }
        if r.side <= 2 && r.opponent.is_none() && self.quick_room() {
            let (c, code) = (self.client.clone(), r.code);
            self.jobs
                .push(Job::Done(Pending::spawn(move || c.leave_room(&code))));
            self.leave_quick_room(true);
            return;
        }
        if self.room.as_ref().is_none_or(|old| old.code != r.code) {
            self.bots = None;
            log::info!("online: room code {}", r.code);
            if self
                .auto
                .as_ref()
                .is_some_and(|a| a.room.eq_ignore_ascii_case("new"))
            {
                println!("ROOM CODE: {}", r.code);
            }
        }
        if r.tournament.is_some() || r.open.is_some() {
            self.status.clear();
        } else if self.error.is_empty() || !self.error.starts_with("MATCHUP") {
            self.status = if r.opponent.is_none() && r.side <= 2 {
                tf("online.room_waiting_for_a_challenger", &[("code", &r.code)])
            } else if r.side > 2 {
                tf(
                    "online.room_watching_waiting_for_the_next_match",
                    &[("code", &r.code)],
                )
            } else if rematch_wanted(&r, &self.rematch, self.my_id())
                && let Some(foe) = &r.opponent
            {
                tf(
                    "online.name_wants_a_rematch",
                    &[("name", &fit(&badge_name(foe), 17))],
                )
            } else {
                tf("online.room_rematch", &[("code", &r.code)])
            };
        }
        self.room = Some(r);
    }

    fn match_found(&mut self, mi: MatchInfo) {
        let my_id = self.my_id();
        let players = if mi.side == 1 {
            [my_id, mi.opponent.id]
        } else {
            [mi.opponent.id, my_id]
        };
        let Some(mv) = mi.matchup.clone() else {
            self.fail("match", t("online.server_too_old_for_byoc"));
            return;
        };
        if self.mx.as_ref().is_some_and(|m| m.driver.id == mv.id) || started_before(mv.id) {
            return;
        }
        self.start_matchup(mv.id, players, mi.ranked, None);
        if let Some(mx) = self.mx.as_mut() {
            mx.foe = badge_name(&mi.opponent);
            mx.quick = (!mi.ranked).then(|| mi.code.clone());
        }
        self.status = tf(
            "online.match_found_name_rank_ping",
            &[
                ("name", &mi.opponent.name),
                ("rank", &self.tier(&mi.opponent.rank)),
                ("ping", &ping_text(mi.est_ping_ms)),
            ],
        );
    }

    fn poll_presence(&mut self) {
        let Some(p) = self.presence.as_mut() else {
            return;
        };
        for m in p.drain() {
            match m {
                ServerMsg::Welcome { id, .. } => log::debug!("online: presence as {id}"),
                ServerMsg::Room { room } => {
                    if self.in_room() && self.room.as_ref().is_none_or(|r| r.code == room.code) {
                        self.room_update(room);
                    }
                }
                ServerMsg::Found { found } => {
                    if self.state == State::Queue {
                        self.match_found(found);
                    }
                }
                ServerMsg::Kicked { code } => {
                    if self.room.as_ref().is_some_and(|r| r.code == code) {
                        if self.quick_room() && self.state != State::Matchup {
                            self.leave_quick_room(true);
                            continue;
                        }
                        self.room = None;
                        self.fail(
                            "room",
                            tf("online.room_closed_or_you_were_removed", &[("code", &code)]),
                        );
                    }
                }
                ServerMsg::Pong | ServerMsg::Error { .. } | ServerMsg::Matchup { .. } => {}
            }
        }
    }

    fn poll_jobs(&mut self) {
        let mut jobs = std::mem::take(&mut self.jobs);
        let mut keep = Vec::new();
        let mut outdated = None;
        let mut probed = Vec::new();
        let mut found = Vec::new();
        for mut j in jobs.drain(..) {
            match &mut j {
                Job::Register(p) => match p.take() {
                    None => keep.push(j),
                    Some(Ok(r)) => {
                        if !self.auto.as_ref().is_some_and(|a| a.guest) {
                            self.profile
                                .online_accounts
                                .insert(self.client.server.clone(), (r.id, r.key.clone()));
                            self.profile
                                .rules_due
                                .insert(self.client.server.clone(), true);
                            self.profile.save(&self.root);
                        }
                        self.client.key = Some(r.key);
                        self.presence = Presence::spawn(&self.client).ok();
                        let (c, name) = (self.client.clone(), self.profile.name.clone());
                        self.jobs
                            .push(Job::Me(Pending::spawn(move || c.set_profile(&name, 0))));
                        self.run_pending();
                    }
                    Some(Err(e)) => self.fail("register", e),
                },
                Job::Account(addr, p) => match p.take() {
                    None => keep.push(j),
                    Some(r) => {
                        let addr = addr.clone();
                        self.account_status(&addr, r);
                    }
                },
                Job::Session(addr, kind, p) => match p.take() {
                    None => keep.push(j),
                    Some(r) => {
                        let (addr, kind) = (addr.clone(), *kind);
                        self.session_done(&addr, kind, r);
                    }
                },
                Job::LinkCode(addr, p) => match p.take() {
                    None => keep.push(j),
                    Some(Ok(lc)) => {
                        if *addr == self.acct_addr() {
                            self.link_code = Some((lc, std::time::Instant::now()));
                            self.link_error.clear();
                        }
                    }
                    Some(Err(e)) => {
                        use rugen_net::online::OnlineError;
                        log::warn!("online: link code: {e}");
                        self.link_error = match e {
                            OnlineError::Server(m) if m == "no such route" => {
                                t("profile.this_server_has_no_website_links_yet").into()
                            }
                            OnlineError::Server(m) => m.to_uppercase(),
                            _ => t("profile.cannot_reach_the_server_try_again").into(),
                        };
                    }
                },
                Job::Logout(addr, everywhere, p) => match p.take() {
                    None => keep.push(j),
                    Some(r) => {
                        let (addr, everywhere) = (addr.clone(), *everywhere);
                        match r {
                            Ok(()) | Err(rugen_net::online::OnlineError::Server(_)) => {
                                forget_session(&mut self.profile, &self.config, &addr);
                                self.profile.save(&self.root);
                                self.accounts.remove(&addr);
                                self.account_changed(&addr, "");
                                self.ui.set_focus(None);
                                self.acct_form = self.default_form(self.acct_server);
                                if everywhere {
                                    self.notice(
                                        t("profile.logged_out_on_every_device"),
                                        t("profile.log_in_again_with_username_and_password"),
                                    );
                                } else {
                                    self.notice(
                                        t("profile.logged_out"),
                                        t("profile.your_account_stays_on_the_server"),
                                    );
                                }
                            }
                            Err(e) => {
                                log::warn!("online: logout: {e}");
                                self.status.clear();
                                self.acct_error = t("profile.cannot_reach_the_server").into();
                            }
                        }
                    }
                },
                Job::Info(i, nonce, p) => match p.take() {
                    None => keep.push(j),
                    Some(r) => {
                        let i = *i;
                        // (the rows may have moved since it was asked)
                        if let Some(row) = self.servers.get_mut(i).filter(|r| r.nonce == *nonce) {
                            match r {
                                Ok((info, extra, ping, id)) => {
                                    let claims = row.official || info.official;
                                    row.trust =
                                        official::identity_trust(id.as_ref(), &row.nonce, claims);
                                    if row.trust == Trust::Impostor {
                                        log::warn!(
                                            "online: {} could not prove it is the official server",
                                            row.addr
                                        );
                                    }
                                    // connected before the probe answered (resume, auto,
                                    // a quick pick): leave a server too old for .rgc
                                    if row.addr == self.client.server
                                        && version_problem(&info).is_some()
                                    {
                                        outdated = Some(i);
                                    }
                                    row.proven = match row.trust {
                                        Trust::Community(_) => {
                                            official::proven_key(id.as_ref(), &row.nonce)
                                        }
                                        _ => None,
                                    };
                                    if let Ok(mut p) = PROVEN.lock() {
                                        match &row.proven {
                                            Some(k) => p.insert(row.addr.clone(), k.clone()),
                                            None => p.remove(&row.addr),
                                        };
                                    }
                                    row.color = extra.color.as_deref().and_then(server_color);
                                    row.bots = extra.bots;
                                    row.recovery = extra.recovery;
                                    row.open_rooms = extra.open_rooms;
                                    row.arenas = extra.arenas;
                                    row.fight = FightRules::new(extra.fight_rules);
                                    row.info = Some(info);
                                    row.ping = Some(ping);
                                    row.error = false;
                                }
                                Err(e) => {
                                    match &row.public {
                                        Some(name) => log::info!("online: {name}: no answer"),
                                        None => log::info!("online: {}: {e}", row.addr),
                                    }
                                    row.error = true;
                                }
                            }
                            probed.push(i);
                        }
                    }
                },
                Job::Find(old, p) => match p.take() {
                    None => keep.push(j),
                    Some(Ok(Some((new, name)))) => found.push((old.clone(), new, name)),
                    Some(_) => {}
                },
                Job::Truth(p) => match p.take() {
                    None => keep.push(j),
                    Some(Ok(blob)) => match official::store_feed(&self.lib.cache_dir(), &blob) {
                        Ok(f) => log::info!(
                            "online: official feed #{}: {} blocked, {} rated",
                            f.sequence,
                            f.blocked.len(),
                            f.ratings.len()
                        ),
                        Err(e) => log::warn!("online: official feed rejected: {e}"),
                    },
                    Some(Err(e)) => log::info!("online: official feed: {e}"),
                },
                Job::Result(p) => match p.take() {
                    None => keep.push(j),
                    Some(Ok(ack)) => {
                        if let Ok(mut l) = LAST_RESULT.lock()
                            && let Some(r) = l.as_mut()
                        {
                            r.ack = Some(ack);
                        }
                    }
                    Some(Err(e)) => log::info!("online: last result: {e}"),
                },
                Job::Me(p) => match p.take() {
                    None => keep.push(j),
                    Some(Ok(me)) => {
                        self.remember_rank(&me);
                        if me.name != self.profile.name && self.me.is_none() && !me.verified {
                            // first contact: push the local name to the server
                            let (c, name) = (self.client.clone(), self.profile.name.clone());
                            self.jobs
                                .push(Job::Me(Pending::spawn(move || c.set_profile(&name, 0))));
                        }
                        if self.connecting_status() {
                            self.status = t("online.connected").into();
                        }
                        self.me = Some(me);
                    }
                    Some(Err(e)) => {
                        log::warn!("online: profile: {e}");
                        if self.connecting_status() {
                            self.status = t("online.connected").into();
                        }
                    }
                },
                Job::Rooms(p) => match p.take() {
                    None => keep.push(j),
                    Some(Ok((r, lives))) => {
                        // matches in public rooms show as their room
                        self.lives = lives.into_iter().filter(|m| m.room.is_none()).collect();
                        self.status = if r.is_empty() {
                            t("online.no_public_rooms_create_one").into()
                        } else {
                            tf("online.n_public_rooms", &[("n", &r.len())])
                        };
                        // rooms to join: Enter joins the first (the hint says
                        // ENTER JOIN), unless the player moved elsewhere
                        if self.state == State::Lobby
                            && self.rooms.is_empty()
                            && !r.is_empty()
                            && matches!(self.ui.focused(), None | Some("lobby_create"))
                        {
                            self.pending_focus_key = Some("lobby_list[0].row".into());
                        }
                        self.rooms = r;
                    }
                    Some(Err(e)) => self.fail("lobby", e),
                },
                Job::RoomPoll(p) => match p.take() {
                    None => keep.push(j),
                    Some(Ok((r, extra))) => {
                        // one room's late answer never replaces another
                        let ours = self.returning.as_ref().map_or_else(
                            || self.room.as_ref().is_some_and(|o| o.code == r.code),
                            |c| *c == r.code,
                        );
                        if ours && self.in_room() {
                            self.returning = None;
                            self.room_lost = None;
                            self.can_edit = extra.can_edit;
                            if let Some(mut asks) = extra.rematch {
                                // our answer may still be on its way
                                let me = self.my_id();
                                asks.retain(|id| *id != me || self.again.is_some());
                                if self.again.is_some() && !asks.contains(&me) {
                                    asks.push(me);
                                }
                                self.rematch_asked(&r, asks);
                            }
                            let code = r.code.clone();
                            self.room_update(r);
                            self.bots_update(&code, extra.bots);
                        }
                    }
                    Some(Err(e)) => self.room_poll_failed(e),
                },
                Job::RoomSave(p) => match p.take() {
                    None => keep.push(j),
                    Some(Ok(r)) => {
                        if self.in_room() {
                            self.room_update(r);
                            self.notice(
                                t("online.room_options_saved"),
                                t("online.they_count_from_the_next_match"),
                            );
                        }
                    }
                    Some(Err(e)) => {
                        log::warn!("online: room options: {e}");
                        let (title, body) =
                            plain_error("room", &self.server_name(), &e.to_string());
                        self.problem(title, body, None);
                    }
                },
                Job::RoomAsk(p) => match p.take() {
                    None => keep.push(j),
                    Some(Ok(r)) => {
                        if self.in_room() {
                            self.room_update(r);
                        }
                    }
                    Some(Err(e)) => {
                        // still in the room: its next poll says what is left of it
                        let me = self.my_id();
                        self.rematch.retain(|id| *id != me);
                        self.again = None;
                        log::warn!("online: room: {e}");
                        let (title, body) =
                            plain_error("room", &self.server_name(), &e.to_string());
                        self.problem(title, body, None);
                    }
                },
                Job::Room(p) => match p.take() {
                    None => keep.push(j),
                    Some(Ok(r)) => {
                        if matches!(self.state, State::Room | State::Matchup) {
                            self.room_update(r);
                        }
                    }
                    Some(Err(e)) => {
                        let locked = self.room.is_none()
                            && self.typed.chars().count() == rugen_proto::room_code::LEN
                            && self.password.is_empty()
                            && e.to_string().ends_with("wrong password");
                        if locked {
                            // the code came from a link: only the password is missing
                            self.status.clear();
                            self.state = State::Join;
                            self.code_bad = None;
                            self.locked_room = self.typed.clone();
                            self.ui.set_input("code", &self.typed);
                            self.ui.set_input("password", "");
                            self.pending_focus_key = Some("password".into());
                            self.pending_edit = true;
                        } else {
                            self.fail("room", e);
                        }
                    }
                },
                Job::Queue(n, p) => match p.take() {
                    None => keep.push(j),
                    // an answer to a search that is over
                    Some(_) if *n != self.search => {}
                    Some(Ok((q, rooms))) => {
                        self.quick_rooms = rooms;
                        if let Some(m) = q.found.clone() {
                            self.queue = Some(q);
                            if self.state == State::Queue {
                                self.match_found(m);
                            }
                        } else if self.state == State::Queue && queue_taken(self.queue.as_ref(), &q)
                        {
                            log::info!("online: the account queued on another device");
                            // no leave_queue: the entry is the other device's now
                            self.search += 1;
                            self.queue = None;
                            self.status.clear();
                            self.open_hub();
                            self.dialog = Some(Dialog {
                                kicker: t("online.search_stopped").into(),
                                title: t("online.queue_taken_title").into(),
                                body: t("online.queue_taken_body").into(),
                                primary: (t("common.ok").into(), "dialog:close".into()),
                                ..Default::default()
                            });
                        } else if self.state == State::Queue {
                            self.status = if q.queued {
                                tf("online.searching_n_in_queue", &[("n", &q.players_in_queue)])
                            } else {
                                t("online.not_queued").into()
                            };
                            self.queue = Some(q);
                        }
                    }
                    Some(Err(e)) => self.fail("queue", e),
                },
                Job::Share(p) => match p.take() {
                    None => keep.push(j),
                    Some(Ok(r)) => {
                        let shown = rugen_proto::stream::replay_code::display(&r.code);
                        self.rp_note = if crate::clipboard::copy(&shown) {
                            tf("replay.shared_as_code_copied", &[("code", &shown)])
                        } else {
                            tf("replay.shared_as_code", &[("code", &shown)])
                        };
                        self.profile.note_replay(crate::uiscreen::RecentReplay {
                            server: self.client.server.clone(),
                            code: r.code.clone(),
                            title: r.title.clone(),
                            at: now_secs(),
                        });
                        self.profile.save(&self.root);
                        self.rp_shared = Some(r);
                    }
                    Some(Err(e)) => {
                        self.rp_note = tf(
                            "replay.not_shared",
                            &[("error", &e.to_string().to_uppercase())],
                        )
                    }
                },
                Job::Fetch(code, p) => match p.take() {
                    None => keep.push(j),
                    Some(Ok(c)) => {
                        let code = code.clone();
                        self.rp_note.clear();
                        self.start_replay(&code, c);
                    }
                    Some(Err(e)) => {
                        self.rp_note = tf(
                            "replay.no_such_replay",
                            &[("error", &e.to_string().to_uppercase())],
                        )
                    }
                },
                Job::Board(p) => match p.take() {
                    None => keep.push(j),
                    Some(Ok(b)) => {
                        self.status.clear();
                        if !b.finished {
                            // the live season first, then the finished ones
                            self.board_seasons = std::iter::once(b.season.number)
                                .chain(b.past.iter().copied())
                                .collect();
                        }
                        self.board = Some(b);
                    }
                    Some(Err(e)) => self.fail("leaderboard", e),
                },
                Job::Progress(p) => match p.take() {
                    None => keep.push(j),
                    Some(Ok(p)) => self.progress_read(p),
                    // (a server from before the levels)
                    Some(Err(e)) => log::info!("online: progress: {e}"),
                },
                Job::Code(p) => match p.take() {
                    None => keep.push(j),
                    Some(r) => self.code_read(r),
                },
                Job::Card(p) => match p.take() {
                    None => keep.push(j),
                    Some(Ok(c)) => self.card_read(c),
                    Some(Err(e)) => self.card_unread(&e),
                },
                Job::CardKept(p, was) => match p.take() {
                    None => keep.push(j),
                    Some(Ok(())) => self.notice(t("arena.card_kept"), t("arena.card_kept_body")),
                    Some(Err(e)) => {
                        let was = was.clone();
                        self.card_lost(was, &e.to_string())
                    }
                },
                Job::Meeting(id, p) => match p.take() {
                    None => keep.push(j),
                    Some(Ok(cards)) => {
                        self.fetch_faces(*id, &cards);
                        self.meeting = Some((*id, cards));
                    }
                    // (a server without cards: the plain versus screen)
                    Some(Err(e)) => log::info!("online: cards: {e}"),
                },
                Job::Faces(id, p) => match p.take() {
                    None => keep.push(j),
                    Some(Ok(faces)) => self.faces = Some((*id, faces)),
                    Some(Err(_)) => {}
                },
                Job::Photo(of, p) => match p.take() {
                    None => keep.push(j),
                    Some(Ok(img)) => {
                        let of = of.clone();
                        self.photo_read(of, img);
                    }
                    Some(Err(e)) => log::info!("online: my picture: {e}"),
                },
                Job::PhotoOpened(p) => match p.take() {
                    None => keep.push(j),
                    Some(img) => self.photo_opened(img),
                },
                Job::PhotoKept(server, p) => match p.take() {
                    None => keep.push(j),
                    Some(name) => {
                        let server = server.clone();
                        self.photo_sent(server, name);
                    }
                },
                Job::Cover(p) => match p.take() {
                    None => keep.push(j),
                    Some(Ok((id, name, image))) => self.cover_read(id, name, image),
                    Some(Err(_)) => {}
                },
                Job::Done(p) => {
                    if p.take().is_none() {
                        keep.push(j);
                    }
                }
            }
        }
        keep.append(&mut self.jobs);
        self.jobs = keep;
        for i in probed {
            self.server_probed(i);
        }
        // (the panel may arrive while the list is on show)
        let look = self.tick % 60 == 0 && self.state == State::Servers;
        if look && self.list_public(crate::publiclist::all()) {
            self.probe_servers();
        }
        for (old, new, name) in found {
            self.server_found(&old, &new, &name);
        }
        if let Some(i) = outdated {
            self.presence = None;
            self.client = OnlineClient::new("", None);
            self.state = State::Servers;
            self.sel = i;
            self.pending_action = None;
            self.dialog = self.version_dialog(i);
        }
    }

    /// Server row `i` answered (or did not): its key is kept, a known
    /// server at a new address is noticed, and what waited for it goes on.
    fn server_probed(&mut self, i: usize) {
        let Some(row) = self.servers.get(i) else {
            return;
        };
        let (addr, ok) = (row.addr.clone(), !row.error);
        let public = row.public.is_some();
        let identity = self.identity(&addr);
        // (at an old address of a public server somebody else may answer)
        if !ok || public && identity == Identity::Stranger {
            self.seek_server(&addr);
        }
        if ok && identity == Identity::Fine {
            self.keep_server_key(&addr);
        }
        if self.state == State::Profile && self.accounts.get(&addr).is_some_and(|v| v.checking) {
            if ok {
                self.check_account(i);
            } else if let Some(v) = self.accounts.get_mut(&addr) {
                v.checking = false;
            }
        }
        if self.after_probe.as_deref() == Some(addr.as_str()) {
            self.after_probe = None;
            if ok {
                self.connect_now(&addr);
            } else {
                self.fail("register", "unreachable");
            }
        } else if ok
            && matches!(identity, Identity::MovedFrom(_))
            && self.auto.is_none()
            && self.state == State::Servers
            && self.sel == i
            && self.dialog.is_none()
            && self.asked_moved.insert(addr.clone())
        {
            self.dialog = self.identity_dialog(&addr);
        }
    }

    /// `GET /v1/account` answered for server `addr`.
    fn account_status(&mut self, addr: &str, r: OnlineResult<AccountInfo>) {
        use rugen_net::online::OnlineError;
        let mut forget = false;
        {
            let view = self.accounts.entry(addr.to_string()).or_default();
            view.checking = false;
            match r {
                Ok(info) => {
                    view.error.clear();
                    view.unsupported = false;
                    view.info = Some(info);
                }
                Err(OnlineError::Server(e)) if e == "bad key" => {
                    // revoked (password changed / logged out elsewhere)
                    view.info = None;
                    view.error = t("profile.logged_out_on_this_device").into();
                    forget = true;
                }
                Err(OnlineError::Server(e)) => {
                    // older server: no account routes
                    log::info!("online: {addr}: accounts: {e}");
                    view.unsupported = true;
                    view.error.clear();
                }
                Err(e) => {
                    log::info!("online: {addr}: accounts: {e}");
                    view.error = t("profile.server_offline").into();
                }
            }
        }
        let named = self
            .accounts
            .get(addr)
            .and_then(|v| v.info.as_ref())
            .map(|i| i.username.clone());
        if forget {
            forget_session(&mut self.profile, &self.config, addr);
            self.profile.save(&self.root);
            self.account_changed(addr, "");
            if self.state == State::Arena {
                // its door again
                self.arena = false;
                self.open_hub();
                self.pending_action = Some("arena".into());
                self.connect(addr);
            }
        } else if let Some(name) = named
            && self.profile.online_names.get(addr).map(String::as_str) != Some(name.as_str())
        {
            if name.is_empty() {
                self.profile.online_names.remove(addr);
            } else {
                self.profile.online_names.insert(addr.to_string(), name);
            }
            self.profile.save(&self.root);
        }
    }

    /// Into the server that asked for an account.
    fn enter_after(&mut self, addr: &str) {
        self.connect_after = false;
        self.state = State::Servers;
        if let Some(i) = self.servers.iter().position(|r| r.addr == addr) {
            self.sel = i;
        }
        self.pending_focus_key = Some(format!("srv_list[{}].row", self.sel));
        self.connect(addr);
    }

    /// The account form came back from server `addr`.
    fn session_done(&mut self, addr: &str, kind: AcctForm, r: OnlineResult<Session>) {
        use rugen_net::online::OnlineError;
        match r {
            Ok(s) => {
                // (one claimed had its first time in already)
                if kind == AcctForm::Create {
                    self.profile.rules_due.insert(addr.to_string(), true);
                }
                remember_session(&mut self.profile, addr, &s);
                self.profile.save(&self.root);
                let view = self.accounts.entry(addr.to_string()).or_default();
                view.unsupported = false;
                view.error.clear();
                let sessions = view.info.as_ref().map_or(1, |i| i.sessions);
                view.info = Some(AccountInfo {
                    id: s.id,
                    username: s.username.clone(),
                    sessions: if kind == AcctForm::Password {
                        1
                    } else {
                        sessions
                    },
                    profile: s.profile.clone(),
                });
                self.account_changed(addr, &s.key);
                let after = self.connect_after;
                // (the form is cleared below)
                let pass = std::mem::take(&mut self.acct_pass);
                if let Some(i) = self.servers.iter().position(|r| r.addr == addr) {
                    self.open_account(i);
                }
                self.check_accounts();
                let name = fit(&s.username.to_uppercase(), 16);
                let (title, body) = match kind {
                    AcctForm::Create => (
                        tf("profile.welcome_name", &[("name", &name)]),
                        t("profile.your_account_is_ready"),
                    ),
                    AcctForm::Login => (
                        tf("profile.logged_in_as_name", &[("name", &name)]),
                        t("profile.welcome_back"),
                    ),
                    AcctForm::Claim => (
                        tf("profile.you_are_name", &[("name", &name)]),
                        t("profile.the_account_kept_its_rating_and_history"),
                    ),
                    AcctForm::Password => (
                        t("profile.password_changed").to_string(),
                        t("profile.your_other_devices_were_logged_out"),
                    ),
                };
                self.notice(&title, body);
                self.acct_form = self.default_form(self.acct_server);
                self.ui.set_focus(Some("acct_btn0"));
                // an account just made (or got back) first gets its code
                let made = std::mem::take(&mut self.secret.back)
                    || matches!(kind, AcctForm::Create | AcctForm::Claim);
                let code = after && made && self.first_code(addr, &s.key, pass);
                // the server asked for an account: straight in
                if after && kind != AcctForm::Password && !code {
                    self.enter_after(addr);
                }
            }
            Err(OnlineError::Server(e)) if self.secret.back => self.recover_failed(Some(&e)),
            Err(e) if self.secret.back => {
                log::warn!("online: account: {e}");
                self.recover_failed(None);
            }
            Err(OnlineError::Server(e)) => {
                self.status = kind.title().into();
                self.acct_error = if e == "no such route" {
                    // an older server: anonymous accounts only (entering it registers one)
                    self.accounts
                        .entry(addr.to_string())
                        .or_default()
                        .unsupported = true;
                    t("profile.no_usernames_yet_go_back_and_enter_it").into()
                } else {
                    secret::server_words(&e)
                };
            }
            Err(e) => {
                log::warn!("online: account: {e}");
                self.status = kind.title().into();
                self.acct_error = t("profile.cannot_reach_the_server").into();
            }
        }
        // typed passwords go as soon as they were sent
        self.acct_pass.clear();
        self.acct_new.clear();
        self.ui.set_input("acct_pass", "");
        self.ui.set_input("acct_new", "");
    }

    /// Keep the rating of this server in the profile (title screen rank card).
    fn remember_rank(&mut self, me: &ProfileInfo) {
        if self.auto.as_ref().is_some_and(|a| a.guest) {
            return;
        }
        let snap = crate::uiscreen::RankSnap {
            server: self.server_name(),
            official: self.trust_of(&self.client.server).is_official(),
            rating: me.rating,
            rank: me.rank.clone(),
            wins: me.wins,
            losses: me.losses,
        };
        if self.profile.online_ranks.get(&self.client.server) != Some(&snap) {
            self.profile
                .online_ranks
                .insert(self.client.server.clone(), snap);
            self.profile.save(&self.root);
        }
    }

    /// Periodic polling (rooms are also a heartbeat; pushes arrive via presence).
    fn poll_server(&mut self) {
        // live player / room counts and pings on the hub
        if self.state == State::Servers
            && self.tick % 900 == 0
            && !self.jobs.iter().any(|j| matches!(j, Job::Info(..)))
        {
            self.probe_servers();
        }
        if self.client.server.is_empty() || self.tick % 60 != 0 {
            return;
        }
        let busy_room = self.jobs.iter().any(|j| {
            matches!(
                j,
                Job::Room(_) | Job::RoomPoll(_) | Job::RoomAsk(_) | Job::RoomSave(_)
            )
        });
        let busy_queue = self.jobs.iter().any(|j| matches!(j, Job::Queue(..)));
        match self.state {
            _ if self.in_room() && !busy_room => {
                self.poll_room();
            }
            State::Queue if !busy_queue => {
                let c = self.client.clone();
                self.jobs.push(Job::Queue(
                    self.search,
                    Pending::spawn(move || c.poll_queue()),
                ));
            }
            State::Servers if self.tick % 600 == 0 => self.poll_last_result(),
            State::Arena if self.tick % 600 == 0 => {
                self.arena_poll();
                if !self.jobs.iter().any(|j| matches!(j, Job::Info(..))) {
                    self.probe_servers();
                }
            }
            State::Lobby if self.tick % 300 == 0 => {
                let c = self.client.clone();
                self.jobs.push(Job::Rooms(Pending::spawn(move || {
                    Ok((c.rooms()?, c.live_matches().unwrap_or_default()))
                })));
            }
            _ => {}
        }
    }

    pub fn tick(
        &mut self,
        pressed: [Buttons; 2],
        sys: &mut SystemData,
        r: &mut Renderer,
        sfx: &mut dyn FnMut(Option<(i32, i32)>),
    ) -> Option<Transition> {
        self.tick += 1;
        self.poll_jobs();
        if std::mem::take(&mut self.chime) {
            sfx(sys.title.done_snd);
        }
        self.poll_presence();
        self.poll_server();
        self.poll_matchup();
        self.poll_fitting();
        self.poll_bot_prep();
        self.poll_watch();
        self.tell_fight_rules();
        self.auto_join();
        if self.auto_quit_at.is_some_and(|t| self.tick >= t) {
            return Some(Transition::Quit);
        }
        if let Some(f) = self.pending_fight.take() {
            return Some(Transition::Fight(f));
        }
        if let Some((setup, sides)) = self.pending_versus.take() {
            return Some(Transition::Versus(setup, sides));
        }
        self.poll_lan();
        self.poll_invite();
        if std::mem::take(&mut self.want_lan_select) {
            return Some(Transition::LanSelect);
        }
        if self.want_select {
            return Some(Transition::OnlineSelect);
        }
        self.window = r.size();
        let (vw, vh) = viewport(self.window);
        self.ui.set_size(vw, vh);
        if let Some((px, py)) = self.mouse_px {
            self.ui
                .mouse_move(Some(rugen_ui::window_to_virtual(self.window, px, py)));
        }
        let mut nav = if self.capturing() {
            Nav::default()
        } else {
            let any = |f: fn(&Buttons) -> bool| pressed.iter().any(f);
            Nav {
                up: any(|b| b.u),
                down: any(|b| b.d),
                left: any(|b| b.l),
                right: any(|b| b.r),
                accept: any(|b| b.a || b.c || b.x || b.y || b.z || b.s),
                back: any(|b| b.b),
            }
        };
        let tapped = std::mem::take(&mut self.tapped);
        if let Some(g) = self.after_fight.as_mut() {
            let loading = self.room.is_none() && self.returning.is_some();
            let moved = nav.up || nav.down || nav.left || nav.right;
            let any = nav.accept || nav.back || moved || tapped;
            if g.holds(any, loading) {
                nav = Nav::default();
            } else {
                self.after_fight = None;
            }
        }
        if self.state == State::Matchup {
            self.mx_aimed |= nav.up || nav.down || nav.left || nav.right;
            // LEAVE has the focus when nothing else can be pressed yet
            if !self.mx_aimed && self.ui.focused() == Some("mx_leave") {
                nav.accept = false;
            }
        }
        if let Some(k) = self.pending_focus_key.take() {
            // lay out the screen the focus belongs to first (a state change
            // from the shell's Esc has not refreshed the data yet)
            self.refresh();
            if std::mem::take(&mut self.pending_edit) {
                self.ui.edit(&k);
            } else {
                self.ui.set_focus(Some(&k));
            }
        }
        self.photo_back();
        self.drop_stale(r);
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
            self.ui.tick(nav, &mut host)
        };
        // the panels follow the row the focus is on (list items are keyed
        // `<list>[i].<id>`)
        let row_of = |f: &str, list: &str| -> Option<usize> {
            f.strip_prefix(list)?.split(']').next()?.parse().ok()
        };
        if let Some(f) = self.ui.focused().map(str::to_string) {
            if matches!(self.state, State::Servers)
                && let Some(i) = row_of(&f, "srv_list[")
                && i < self.servers.len()
            {
                self.sel = i;
            }
            if self.state == State::Profile
                && let Some(i) = row_of(&f, "acct_list[")
                && i < self.servers.len()
            {
                self.select_account(i);
            }
        }
        let mut out = None;
        for e in events {
            match e {
                Event::Moved => sfx(sys.title.move_snd),
                Event::Back => {
                    if self.leaves_screen() {
                        out = Some(Transition::Title);
                    } else {
                        self.cancel();
                    }
                }
                Event::Action(a) => {
                    let typing = [
                        "typed:",
                        "pw:",
                        "addr:",
                        "server_addr:",
                        "room_name:",
                        "room_password:",
                        "acct_user:",
                        "acct_pass:",
                        "acct_new:",
                        "acct_again:",
                        "secret:user:",
                        "secret:code:",
                        "secret:pass:",
                    ];
                    if !typing.iter().any(|t| a.starts_with(t)) {
                        sfx(sys.title.done_snd);
                    }
                    if let Some(t) = self.action(&a) {
                        out = Some(t);
                    }
                }
                Event::Action2(_) | Event::Moved2 | Event::Input(..) => {}
            }
        }
        self.refresh();
        out
    }

    /// Esc from the shell: leave sub-states first, the screen second.
    pub fn back(&mut self) -> bool {
        // still the fight's presses (it lasts a few seconds at most)
        if self.after_fight.is_some() {
            return false;
        }
        if self.leaves_screen() {
            return true;
        }
        self.cancel();
        false
    }

    pub fn render(&mut self, r: &mut Renderer, sys: &mut SystemData) -> (Camera, [f64; 4]) {
        self.window = r.size();
        let (vw, vh) = viewport(self.window);
        self.ui.set_size(vw, vh);
        {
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
            self.ui.draw(&mut host);
            if let Some(e) = &self.theme_error {
                crate::uiscreen::theme_error_strip(&mut host, e, vw);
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

    /// A user theme's files changed: read `ui/online.toml` again and drop
    /// the cached images (see `UiScreen::reload_theme`).
    pub fn reload_theme(&mut self, r: Option<&mut Renderer>) {
        let rel = "ui/online.toml";
        let parsed = crate::uiscreen::motif_file(&self.motif, rel)
            .ok_or_else(|| format!("{rel}: missing"))
            .and_then(|p| std::fs::read_to_string(&p).map_err(|e| format!("{rel}: {e}")))
            .and_then(|t| {
                ScreenDef::parse_for(&t, crate::deck::screen_profile())
                    .map(|def| (def, arena::drawn_by(&t)))
                    .map_err(|e| format!("{rel}: {e}"))
            });
        match parsed {
            Ok((def, arenas)) => {
                self.arenas = arenas;
                if let Some(r) = r {
                    for (key, c) in self.textures.drain() {
                        if let Some((tex, ..)) = c
                            && !key.starts_with("sff:")
                        {
                            r.free_texture(tex);
                        }
                    }
                }
                self.ui.replace_def(def);
                self.theme_error = None;
                self.refresh();
            }
            Err(e) => {
                log::warn!("theme: {e}");
                self.theme_error = Some(e);
            }
        }
    }
}

/// A ping above this is flagged on the matchup screen.
const HIGH_PING_MS: u32 = 200;
/// Matchup stat panel (1280-wide layout, panel-relative): the centre line,
/// the half-width of the label column and the longest bar.
const STAT_CX: f32 = 600.0;
const STAT_GAP: f32 = 100.0;
const STAT_BAR: f32 = 300.0;

/// One mirrored stat row: values, bar lengths scaled to the larger value
/// (the left bar grows leftward from the label column), and which side is
/// higher (red), lower (ink) or equal (grey).
fn stat_row(a: Option<f64>, b: Option<f64>, fmt: &dyn Fn(f64) -> String) -> Value {
    let (Some(a), Some(b)) = (a, b) else {
        let txt = |v: Option<f64>| v.map_or_else(|| "-".to_string(), fmt);
        return json!({
            "l": txt(a), "r": txt(b), "lx": STAT_CX - STAT_GAP, "lw": 0, "rw": 0,
            "l_hi": false, "l_lo": false, "l_eq": false, "l_plain": true,
            "r_hi": false, "r_lo": false, "r_eq": false, "r_plain": true,
        });
    };
    let (a0, b0) = (a.max(0.0), b.max(0.0));
    let m = a0.max(b0);
    let len = |v: f64| {
        if m > 0.0 {
            (STAT_BAR as f64 * v / m).round() as f32
        } else {
            0.0
        }
    };
    let (lw, rw) = (len(a0), len(b0));
    let eq = (a - b).abs() < 1e-6;
    json!({
        "l": fmt(a), "r": fmt(b),
        "lx": STAT_CX - STAT_GAP - lw, "lw": lw, "rw": rw,
        "l_hi": a > b && !eq, "l_lo": a < b && !eq, "l_eq": eq, "l_plain": a <= b || eq,
        "r_hi": b > a && !eq, "r_lo": b < a && !eq, "r_eq": eq, "r_plain": b <= a || eq,
    })
}

/// The matchup's stat face-off, power first.
fn stat_rows(
    a: Option<&rugen_proto::FairnessProfile>,
    b: Option<&rugen_proto::FairnessProfile>,
) -> Value {
    let int = |v: f64| format!("{v:.0}");
    let approx = |v: f64| format!("~{v:.0}");
    let row = |f: &dyn Fn(&rugen_proto::FairnessProfile) -> f64, fmt: &dyn Fn(f64) -> String| {
        stat_row(a.map(f), b.map(f), fmt)
    };
    json!({
        "power": row(&|p| f64::from(p.power_score), &int),
        "life": row(&|p| f64::from(p.life), &int),
        "attack": row(&|p| f64::from(p.attack), &int),
        "defence": row(&|p| f64::from(p.defence), &int),
        "best_hit": row(&|p| f64::from(p.max_hit_damage), &int),
        "combo": row(&|p| f64::from(p.est_combo_damage), &approx),
        "supers": row(&|p| f64::from(p.supers), &int),
        "projectiles": row(&|p| f64::from(p.projectiles), &int),
        "throws": row(&|p| f64::from(p.throws), &int),
    })
}

/// Game settings both sides of an online match must share (determinism):
/// defaults, plus the room's round time and mode.
/// The matchup's stage line: the host's pick once declared, else who is
/// still to pick it.
fn stage_line(v: &rugen_net::online::MatchupView, spectator: bool) -> String {
    match &v.stage {
        Some(c) => {
            let name = if c.decl.name.trim().is_empty() {
                c.decl.id.as_str()
            } else {
                c.decl.name.as_str()
            };
            tf(
                "online.stage_name",
                &[("name", &fit(&name.to_uppercase(), 28))],
            )
        }
        None if v.side == 1 && !spectator => {
            t("online.stage_you_pick_it_after_your_fighter").into()
        }
        None => t("online.stage_the_host_picks_it").into(),
    }
}

pub fn match_config(base: &Config, rules: &Rules) -> Config {
    let mut c = base.clone();
    c.game = crate::config::GameCfg {
        ai_level: base.game.ai_level,
        ..Default::default()
    };
    c.game.round_time = if rules.round_time == 0 {
        -1
    } else {
        rules.round_time as i32
    };
    c.game.fighter_size = room_size(rules);
    // the room's LIFE (0: each fighter's own); quick match and ranked: 5000
    c.game.life = room_life(rules).unwrap_or(0);
    c.game.match_wins = Some(rules.rounds.clamp(1, 9));
    // the camera is part of the simulation (`play::match_zoom` enforces it too)
    // the picture keeps the player's own limit
    c.camera.view_in = Some(base.camera.zoom_in);
    (c.camera.zoom_out, c.camera.zoom_in) = rugen_sim::headless::ONLINE_ZOOM;
    if rules.mode == "arena" {
        c.game.air_jumps = 1;
        c.game.air_dash = true;
        c.game.fast_fall = true;
    }
    c
}

/// Keep a match we finished in this device's history.
pub fn note_history(
    root: &Path,
    m: &OnlineMatch,
    won: bool,
    fighters: [String; 2],
    score: [u32; 2],
    ending: Option<rugen_proto::Ending>,
) {
    let keys = Profile::load(root).online_keys;
    crate::history::note(
        root,
        crate::history::Fight {
            at: now_secs(),
            server: m.server.clone(),
            server_key: keys.get(&m.server).cloned().unwrap_or_default(),
            server_name: m.server_name.clone(),
            match_id: m.match_id,
            ranked: m.ranked,
            won,
            ending: ending.map_or(String::new(), |e| e.as_str().into()),
            disputed: false,
            foe_id: m.players[1 - m.my_side.min(1)],
            foe: m.foe.clone(),
            fighters,
            score,
        },
    );
}

/// Report a finished online match on a worker thread (spectators report nothing).
pub fn report_result(
    root: &Path,
    config: &Config,
    m: &OnlineMatch,
    winner_side: Option<usize>,
    evidence: Evidence,
) -> Option<Pending<ResultAck>> {
    if m.spectator {
        return None;
    }
    let winner_side = winner_side?;
    let profile = Profile::load(root);
    let (_, key) = account_for(&profile, config, &m.server);
    let c = OnlineClient::new(&m.server, Some(key));
    let (id, winner) = (m.match_id, m.players[winner_side]);
    if let Ok(mut l) = LAST_RESULT.lock() {
        *l = Some(LastResult {
            server: m.server.clone(),
            match_id: id,
            me: m.players[m.my_side],
            ranked: m.ranked,
            won: winner_side == m.stands(),
            ending: evidence.ending,
            ack: None,
        });
    }
    log::info!(
        "online: reporting {} match {id}, winner {winner}, {} frames",
        if m.ranked { "ranked" } else { "unranked" },
        evidence.frames
    );
    Some(Pending::spawn(move || c.report(id, winner, &evidence)))
}

/// Apply an accepted result to the local profile.
pub fn apply_result(root: &Path, ack: &OnlineResult<ResultAck>, won: bool) {
    match ack {
        Ok(a) => {
            if let Ok(mut l) = LAST_RESULT.lock()
                && let Some(r) = l.as_mut()
            {
                if a.disputed {
                    crate::history::dispute(root, &r.server, r.match_id);
                }
                if let Stamp::Forged(e) = official::result_stamp(a, r.match_id, r.me) {
                    log::warn!("online: result signature rejected: {e}");
                }
                r.ack = Some(a.clone());
            }
            if a.disputed {
                log::warn!("online: the two reports disagree; the result was not counted");
                return;
            }
            if let Some(d) = a.delta {
                log::info!("online: rating {} ({d:+})", a.rating.unwrap_or(0));
            }
            let mut p = Profile::load(root);
            if won {
                p.wins += 1;
            } else {
                p.losses += 1;
            }
            p.save(root);
        }
        Err(e) => log::warn!("online: result not accepted: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::tn;

    /// The host picks the stage; both sides read the pick (or who makes it).
    /// Presses left over from a fight do nothing until the room is there
    /// and the hands rest; it never lasts for ever.
    #[test]
    fn a_press_left_over_from_a_fight_does_nothing() {
        let mut g = AfterFight::default();
        assert!((0..100).all(|i| g.holds(i % 7 == 0, true)), "still loading");
        assert!(
            (0..100).all(|i| g.holds(i % 7 == 0, false)),
            "still hitting"
        );
        let rest = (0..CALM + 1).take_while(|_| g.holds(false, false)).count();
        assert!(rest < CALM as usize);
        assert!(!g.holds(false, false));
        let mut g = AfterFight::default();
        let held = (0..2 * CALM_MAX)
            .take_while(|_| g.holds(true, true))
            .count();
        assert_eq!(held as u32, CALM_MAX - 1);
    }

    /// Both asked for a rematch: confirmed alone only when each player
    /// brought what the last match had (a mirror's P2 brings nothing).
    #[test]
    fn a_rematch_compares_what_was_brought() {
        use rugen_net::online::{FighterDecl, MatchupView};
        let card = |fp: &str| {
            Some(FighterCard {
                decl: FighterDecl {
                    fingerprint: fp.into(),
                    ..Default::default()
                },
                ..Default::default()
            })
        };
        let mut v = MatchupView {
            fighters: [card("a"), None],
            stage: card("s"),
            ..Default::default()
        };
        assert_eq!(picked_set(&v), None, "the opponent is still choosing");
        v.mirror = true;
        assert_eq!(picked_set(&v).unwrap(), ["a", "a", "s"]);
        v.fighters[1] = card("b");
        assert_eq!(picked_set(&v).unwrap(), ["a", "b", "s"]);
        v.stage = None;
        assert_eq!(picked_set(&v), None);
    }

    #[test]
    fn no_server_can_choose_the_official_colour() {
        for name in ["red", "official", OFFICIAL_COLOR, "#2f6fde", "", "Blue"] {
            assert_eq!(server_color(name), None, "{name}");
        }
        for name in [
            "blue", "cyan", "green", "yellow", "purple", "pink", "brown", "gray",
        ] {
            let hex = server_color(name).unwrap();
            assert_ne!(hex, OFFICIAL_COLOR);
            // and nothing that reads as red either
            let n = u32::from_str_radix(&hex[1..], 16).unwrap();
            let (r, g, b) = (n >> 16, (n >> 8) & 0xff, n & 0xff);
            assert!(r < 2 * g.max(b), "{name}");
        }
    }

    #[test]
    fn a_kept_room_password_is_replaced_whole() {
        assert_eq!(typed_password(KEPT_PASSWORD, KEPT_PASSWORD), KEPT_PASSWORD);
        assert_eq!(typed_password(KEPT_PASSWORD, "********a"), "a");
        assert_eq!(typed_password(KEPT_PASSWORD, "*******"), "");
        assert_eq!(typed_password(KEPT_PASSWORD, ""), "");
        assert_eq!(typed_password("a", "ab"), "ab");
    }

    #[test]
    fn matchup_shows_the_hosts_stage() {
        use rugen_net::online::{FighterCard, FighterDecl, MatchupView};
        let mut v = MatchupView {
            side: 1,
            ..Default::default()
        };
        assert_eq!(
            stage_line(&v, false),
            "STAGE: YOU PICK IT AFTER YOUR FIGHTER"
        );
        v.side = 2;
        assert_eq!(stage_line(&v, false), "STAGE: THE HOST PICKS IT");
        v.stage = Some(FighterCard {
            decl: FighterDecl {
                kind: "stage".into(),
                id: "Hidden_Sand".into(),
                name: "Hidden Sand".into(),
                ..Default::default()
            },
            ..Default::default()
        });
        assert_eq!(stage_line(&v, false), "STAGE: HIDDEN SAND");
        v.side = 3;
        assert_eq!(stage_line(&v, true), "STAGE: HIDDEN SAND");
        if let Some(c) = v.stage.as_mut() {
            c.decl.name.clear();
        }
        assert_eq!(stage_line(&v, true), "STAGE: HIDDEN_SAND");
    }

    #[test]
    fn rooms_carry_their_life() {
        let mut base = Config::default();
        base.game.life = 9000;
        let rules = |life: u16| Rules {
            life,
            ..Default::default()
        };
        // the room's LIFE, never the player's option
        assert_eq!(match_config(&base, &rules(3000)).game.life, 3000);
        // quick match / ranked and rooms that do not say: 5000
        assert_eq!(match_config(&base, &Rules::default()).game.life, 5000);
        let old: Rules = serde_json::from_str(r#"{"rounds":2}"#).unwrap();
        assert_eq!(old.life, 5000);
        assert_eq!(match_config(&base, &old).game.life, 5000);
        // 0: each fighter's own; odd values snap to the grid
        assert_eq!(match_config(&base, &rules(0)).game.life, 0);
        assert_eq!(match_config(&base, &rules(4321)).game.life, 4500);
        assert!(rules_tags(&rules(3000)).contains(&"LIFE 3000".to_string()));
    }

    #[test]
    fn rooms_carry_their_fighter_size() {
        let mut base = Config::default();
        base.game.fighter_size = FighterSize::None;
        let rules = |size: &str| Rules {
            fighter_size: size.into(),
            ..Rules::default()
        };
        assert_eq!(
            match_config(&base, &rules("chibi")).game.fighter_size,
            FighterSize::Chibi
        );
        // quick match / ranked (default rules), old servers and nonsense: normal
        assert_eq!(
            match_config(&base, &Rules::default()).game.fighter_size,
            FighterSize::Normal
        );
        let old: Rules = serde_json::from_str(r#"{"rounds":2}"#).unwrap();
        assert_eq!(
            match_config(&base, &old).game.fighter_size,
            FighterSize::Normal
        );
        assert_eq!(
            match_config(&base, &rules("huge")).game.fighter_size,
            FighterSize::Normal
        );
        assert!(rules_tags(&rules("small")).contains(&"SMALL SIZE".to_string()));
    }

    /// A room's ROUNDS and TIME are what both sides simulate (and the
    /// server's re-simulation), whatever the player's offline options say.
    #[test]
    fn rooms_carry_their_rounds_and_time() {
        let mut base = Config::default();
        base.game.round_time = 30;
        let rules = |rounds: u8, round_time: u16| Rules {
            rounds,
            round_time,
            ..Rules::default()
        };
        let c = match_config(&base, &rules(1, 60));
        assert_eq!((c.game.match_wins, c.game.round_time), (Some(1), 60));
        let c = match_config(&base, &rules(3, 0));
        assert_eq!(
            (c.game.match_wins, c.game.round_time),
            (Some(3), -1),
            "no limit"
        );
        // the camera is part of the simulation: never the player's own zoom
        let mut zoomed = base.clone();
        zoomed.camera.zoom_out = 0.3;
        zoomed.camera.zoom_in = 1.6;
        let z = match_config(&zoomed, &rules(3, 0)).camera;
        assert_eq!((z.zoom_out, z.zoom_in), rugen_sim::headless::ONLINE_ZOOM);
        assert_eq!(z.view_in, Some(1.6), "only drawn");
        // quick match / ranked: the default rules
        let c = match_config(&base, &Rules::default());
        assert_eq!((c.game.match_wins, c.game.round_time), (Some(2), 99));
        assert_eq!(
            Config::default().game.match_wins,
            None,
            "offline: the motif's"
        );
    }

    #[test]
    fn account_forms_check_what_the_server_will() {
        use AcctForm::*;
        assert_eq!(form_error(Create, "axel", "simple", "", "simple"), None);
        assert_eq!(
            form_error(Create, "axel", "simple", "", "simplex"),
            Some("THE TWO PASSWORDS DIFFER")
        );
        assert_eq!(
            form_error(Create, "ab", "simple", "", "simple"),
            Some("USERNAME: 3 TO 16 LETTERS, DIGITS, _ OR -")
        );
        assert_eq!(
            form_error(Claim, "admin", "simple", "", "simple"),
            Some("THIS USERNAME IS RESERVED")
        );
        assert_eq!(
            form_error(Create, "axel", "12345", "", "12345"),
            Some("PASSWORD: 6 TO 128 CHARACTERS")
        );
        // logins only need something typed (the server answers generically)
        assert_eq!(form_error(Login, "x", "y", "", ""), None);
        assert_eq!(
            form_error(Login, "", "y", "", ""),
            Some("TYPE YOUR USERNAME AND PASSWORD")
        );
        assert_eq!(
            form_error(Password, "", "", "simple", "simple"),
            Some("TYPE YOUR CURRENT PASSWORD")
        );
        assert_eq!(
            form_error(Password, "", "old", "new", "new"),
            Some("PASSWORD: 6 TO 128 CHARACTERS")
        );
        assert_eq!(form_error(Password, "", "old", "newer!", "newer!"), None);
        assert_eq!(
            form_error(Password, "", "old", "newer!", "newer?"),
            Some("THE TWO PASSWORDS DIFFER")
        );
    }

    #[test]
    fn the_profile_keeps_keys_never_passwords() {
        let password = "correct-horse-battery";
        let mut p = Profile::default();
        let server = "https://rugen.example.com";
        let s = Session {
            id: 42,
            key: "k".repeat(64),
            username: "Axel".into(),
            profile: ProfileInfo {
                id: 42,
                name: "Axel".into(),
                verified: true,
                ..Default::default()
            },
        };
        remember_session(&mut p, server, &s);
        assert_eq!(p.online_accounts.get(server), Some(&(42, "k".repeat(64))));
        assert_eq!(p.online_names.get(server).map(String::as_str), Some("Axel"));
        let json = serde_json::to_string(&p).unwrap();
        assert!(!json.contains(password));
        assert!(
            !json.to_lowercase().contains("password"),
            "no password field at all"
        );
        // the Session a form returns carries no password either
        assert!(!serde_json::to_string(&s).unwrap().contains("password"));
        // logging out forgets the key (and the legacy single key of that server)
        let mut cfg = Config::default();
        cfg.net.server = server.into();
        p.online_key = "l".repeat(64);
        p.online_id = 7;
        forget_session(&mut p, &cfg, "https://rugen.example.com/");
        assert!(p.online_accounts.is_empty() && p.online_names.is_empty());
        assert!(p.online_key.is_empty() && p.online_id == 0);
        assert_eq!(account_for(&p, &cfg, server), (0, String::new()));
        // an anonymous session (claim of an older client) keeps no name
        let anon = Session {
            username: String::new(),
            ..s
        };
        remember_session(&mut p, server, &anon);
        assert!(p.online_names.is_empty());
    }

    #[test]
    fn usernames_wear_a_badge() {
        let mut p = ProfileInfo {
            name: "axel".into(),
            ..Default::default()
        };
        assert_eq!(badge_name(&p), "AXEL");
        p.verified = true;
        assert_eq!(badge_name(&p), "AXEL ✓");
    }

    /// Profiles from before the keys load, and gain one per address.
    #[test]
    fn older_profiles_load_and_keep_their_accounts() {
        let old = r#"{"name":"AXEL","level":1,"xp":0,"wins":0,"losses":0,"shards":0,
            "fight_rank":0,"fight_exp":0,"avatar":"",
            "online_accounts":{"https://old.trycloudflare.com":[7,"secret"]},
            "online_names":{"https://old.trycloudflare.com":"Axel"},
            "online_consent":{"https://old.trycloudflare.com":{"version":1,"days":3,"at":9}}}"#;
        let p: Profile = serde_json::from_str(old).unwrap();
        assert!(p.online_keys.is_empty());
        let c = Config::default();
        let addr = "https://old.trycloudflare.com";
        assert_eq!(account_for(&p, &c, addr), (7, "secret".into()));
        // no key kept yet: the account keeps working, whatever is proved
        for proven in [None, Some("aa")] {
            assert_eq!(identity_of(&p, &c, addr, proven, &|_| true), Identity::Fine);
        }
        // nothing new is written until a key is kept (older games read it)
        assert!(!serde_json::to_string(&p).unwrap().contains("online_keys"));
    }

    /// The address of a phone's server changes, its key does not.
    #[test]
    fn a_server_is_known_by_its_key_at_a_new_address() {
        let (old, new) = (
            "https://old.trycloudflare.com",
            "https://new.trycloudflare.com",
        );
        let c = Config::default();
        let mut p = Profile::default();
        p.online_accounts.insert(old.into(), (7, "secret".into()));
        p.online_names.insert(old.into(), "Axel".into());
        p.online_keys.insert(old.into(), "aa".into());
        p.online_consent.insert(old.into(), Default::default());
        p.note_replay(crate::uiscreen::RecentReplay {
            server: old.into(),
            code: "X".into(),
            ..Default::default()
        });
        let who =
            |p: &Profile, addr: &str, key: Option<&str>| identity_of(p, &c, addr, key, &|_| false);
        assert_eq!(who(&p, new, Some("aa")), Identity::MovedFrom(old.into()));
        // another key, or none: just a new server
        assert_eq!(who(&p, new, Some("bb")), Identity::Fine);
        assert_eq!(who(&p, new, None), Identity::Fine);
        // the known address with another key, or none: not that server
        assert_eq!(who(&p, old, Some("aa")), Identity::Fine);
        assert_eq!(who(&p, old, Some("bb")), Identity::Stranger);
        assert_eq!(who(&p, old, None), Identity::Stranger);

        // confirmed: everything follows
        let mut moved = p.clone();
        moved.move_server(old, new);
        assert_eq!(account_for(&moved, &c, new), (7, "secret".into()));
        assert_eq!(account_for(&moved, &c, old), (0, String::new()));
        assert_eq!(moved.online_names[new], "Axel");
        assert!(moved.online_consent.contains_key(new));
        assert_eq!(moved.recent_replays[0].server, new);
        assert_eq!(who(&moved, new, Some("aa")), Identity::Fine);

        // another server took the address: the account waits for its own
        let mut other = p.clone();
        set_aside(&mut other, old);
        assert_eq!(account_for(&other, &c, old), (0, String::new()));
        assert_eq!(who(&other, old, Some("bb")), Identity::Fine);
        assert_eq!(
            who(&other, new, Some("aa")),
            Identity::MovedFrom("key:aa".into())
        );
        other.move_server("key:aa", new);
        assert_eq!(account_for(&other, &c, new), (7, "secret".into()));

        // an account of its own at the new address is never replaced
        p.online_accounts.insert(new.into(), (9, "mine".into()));
        assert_eq!(who(&p, new, Some("aa")), Identity::Fine);
        p.move_server(old, new);
        assert_eq!(account_for(&p, &c, new), (9, "mine".into()));
    }

    #[test]
    fn a_moved_server_is_listed_once() {
        let mut n = crate::config::Net {
            server: "https://b.example".into(),
            servers: vec!["https://a.example".into(), "https://b.example".into()],
            ..Default::default()
        };
        n.servers.push("https://new.example".into());
        n.move_server("https://b.example/", "https://new.example");
        assert_eq!(n.servers, ["https://a.example", "https://new.example"]);
        assert_eq!(n.server, "https://new.example");
    }

    /// Only a waiting time that goes back is another device.
    #[test]
    fn the_queue_tells_when_another_device_took_our_place() {
        let q = |queued, waiting_secs| QueueStatus {
            queued,
            waiting_secs,
            players_in_queue: 1,
            found: None,
        };
        assert!(queue_taken(Some(&q(true, 12)), &q(true, 0)));
        assert!(queue_taken(Some(&q(true, 12)), &q(true, 11)));
        assert!(!queue_taken(Some(&q(true, 12)), &q(true, 12)));
        assert!(!queue_taken(Some(&q(true, 12)), &q(true, 13)));
        // the first answer of a search, or dropped from the queue
        assert!(!queue_taken(None, &q(true, 0)));
        assert!(!queue_taken(Some(&q(true, 12)), &q(false, 0)));
    }

    /// The consent dialog: once per server, asked again when the terms or
    /// the server's days change.
    #[test]
    fn online_consent_is_per_server_and_versioned() {
        use crate::uiscreen::{CONSENT_VERSION, Consent};
        assert_eq!(
            consent_text(3),
            "ONLINE PLAY SENDS YOUR FIGHTERS TO THE SERVER, YOUR OPPONENT AND VIEWERS. THEY'RE KEPT 3 DAYS, THEN DELETED."
        );
        assert!(consent_text(1).contains("KEPT 1 DAY,"));
        let mut p = Profile::default();
        assert!(!p.consents("play.example", 3));
        p.online_consent.insert(
            "play.example".into(),
            Consent {
                version: CONSENT_VERSION,
                days: 3,
                at: 1,
            },
        );
        assert!(p.consents("play.example", 3));
        assert!(p.consents("play.example", 0), "a server that does not say");
        assert!(!p.consents("other.example", 3), "per server");
        assert!(!p.consents("play.example", 7), "longer storage asks again");
        p.online_consent.get_mut("play.example").unwrap().version = CONSENT_VERSION - 1;
        assert!(!p.consents("play.example", 3), "new terms ask again");
        // profiles from before the dialog load without it
        let old: Profile = serde_json::from_str(r#"{"name":"AXEL"}"#).unwrap();
        assert!(old.online_consent.is_empty());
    }

    fn info(api: u32, api_min: u32) -> ServerInfo {
        ServerInfo {
            api,
            api_min,
            ..Default::default()
        }
    }

    #[test]
    fn stat_rows_scale_to_the_larger_side() {
        let int = |v: f64| format!("{v:.0}");
        // 134 vs 109: the right bar is full length and red, the left shorter, ink
        let r = stat_row(Some(109.0), Some(134.0), &int);
        assert_eq!(r["l"], "109");
        assert_eq!(r["rw"], STAT_BAR as f64);
        let lw = r["lw"].as_f64().unwrap();
        assert!((lw - (STAT_BAR as f64 * 109.0 / 134.0).round()).abs() < 0.5);
        // the left bar ends at the label column
        assert_eq!(
            r["lx"].as_f64().unwrap() + lw,
            f64::from(STAT_CX - STAT_GAP)
        );
        assert_eq!(
            (r["r_hi"].as_bool(), r["l_lo"].as_bool()),
            (Some(true), Some(true))
        );
        assert_eq!(r["l_plain"], true);
        assert_eq!(r["r_plain"], false);
        // equal: both grey, nobody bold
        let e = stat_row(Some(100.0), Some(100.0), &int);
        assert_eq!(
            (e["l_eq"].as_bool(), e["r_eq"].as_bool()),
            (Some(true), Some(true))
        );
        assert_eq!(
            (e["l_hi"].as_bool(), e["r_hi"].as_bool()),
            (Some(false), Some(false))
        );
        // both zero: no bars, no division by zero
        let z = stat_row(Some(0.0), Some(0.0), &int);
        assert_eq!((z["lw"].as_f64(), z["rw"].as_f64()), (Some(0.0), Some(0.0)));
        // one fighter not picked yet: values only
        let m = stat_row(Some(5.0), None, &int);
        assert_eq!((m["l"].as_str(), m["r"].as_str()), (Some("5"), Some("-")));
        assert_eq!(m["lw"], 0);
    }

    #[test]
    fn servers_of_other_versions_get_a_reason() {
        // the 0.5-era server: too old for .rgc, said in releases, not APIs
        let (tag, line) = version_problem(&info(4, 0)).unwrap();
        assert_eq!(tag, "NEEDS 0.5");
        assert_eq!(line, "OLDER VERSION · CAN'T PLAY FROM 0.6");
        // a transition server serving 0.5 and 0.6 players: fine
        assert!(version_problem(&info(5, 4)).is_none());
        assert!(version_problem(&info(rugen_proto::API_VERSION, 0)).is_none());
        // a server that dropped this API: update
        let (_, line) = version_problem(&info(7, 6)).unwrap();
        assert!(line.contains("UPDATE RUGEN"), "{line}");
    }

    #[test]
    fn rooms_play_single_turns_tag_or_arena() {
        let mut r = Rules::default();
        for (i, (kind, size, tag)) in [
            ("", 1, "CLASSIC"),
            ("turns", 3, "TURNS 3"),
            ("tag", 2, "TAG 2"),
        ]
        .into_iter()
        .enumerate()
        {
            r.set_team(kind, size);
            assert_eq!(form_mode(&r), i);
            assert_eq!(rules_tags(&r).last().unwrap(), tag);
        }
        for (i, (kind, size, tag)) in [("free", 1, "FREE 1 X 1"), ("brawl", 2, "BRAWL 2 X CPU")]
            .into_iter()
            .enumerate()
        {
            r.set_team(kind, size);
            assert_eq!((form_mode(&r), r.team()), (4 + i, None));
            assert_eq!(rules_tags(&r).last().unwrap(), tag);
        }
        // both players stand together against what they chose for the computer
        let brought = [vec![PathBuf::from("cpu1")], vec![PathBuf::from("cpu2")]];
        let (p1, p2, t) = crate::play::room_sides(&r, ["a".into(), "b".into()], &brought);
        assert_eq!((p1, p2), ("a".into(), "cpu1".into()));
        let want = [vec![PathBuf::from("b")], vec![PathBuf::from("cpu2")]];
        assert_eq!(t.unwrap().partners, want);
        r.mode = "arena".into();
        assert_eq!(form_mode(&r), 3);
        // the teams both sides fight with are the ones they brought
        r.set_team("tag", 2);
        let brought = [vec![PathBuf::from("b.def")], vec![PathBuf::from("d.def")]];
        let t = crate::play::room_teams(&r, &brought).unwrap();
        assert_eq!(t.partners, brought);
        assert_eq!(t.mode, [rugen_sim::team::TeamMode::Tag; 2]);
        assert!(crate::play::room_teams(&Rules::default(), &brought).is_none());
    }

    #[test]
    fn every_theme_lists_an_open_room() {
        for theme in ["ink", "dojo", "beyond", "clash", "rift", "strike"] {
            let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../motif/themes/{theme}/ui/online.toml"));
            let text = std::fs::read_to_string(p).unwrap();
            assert_eq!(text.matches("items = \"room.rows\"").count(), 1, "{theme}");
            assert_eq!(text.matches("visible = \"room.one\"").count(), 1, "{theme}");
        }
    }

    #[test]
    fn room_options_move_and_take_a_tap() {
        assert_eq!(form_choice("-", 3, 0), 0);
        assert_eq!(form_choice("+", 3, 2), 2);
        assert_eq!(form_choice("next", 3, 2), 0);
        assert_eq!(form_choice("2", 3, 0), 2);
        assert_eq!(form_choice("7", 3, 1), 1);
        assert_eq!(form_choice("", 3, 1), 1);
        // only the CREATE button creates: a tap on an option once did
        for theme in ["ink", "dojo", "beyond", "clash", "rift", "strike"] {
            let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../motif/themes/{theme}/ui/online.toml"));
            let text = std::fs::read_to_string(p).unwrap();
            assert_eq!(text.matches("on_press = \"form:go\"").count(), 1, "{theme}");
            assert_eq!(text.matches("on_pick = \"form:").count(), 9, "{theme}");
        }
    }

    #[test]
    fn every_theme_can_remove_and_host_a_server() {
        for theme in ["ink", "dojo", "beyond", "clash", "rift", "strike"] {
            let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../motif/themes/{theme}/ui/online.toml"));
            let text = std::fs::read_to_string(p).unwrap();
            for (what, n) in [
                ("on_press = \"online:remove\"", 2),
                ("visible = \"sel.removable\"", 1),
                ("visible = \"sel.removable_off\"", 1),
                ("on_press = \"online:host\"", 1),
                ("visible = \"can_host\"", 1),
            ] {
                // (the arena's panel removes its server too)
                let arena = theme == "strike" && what.contains("online:remove");
                let n = n + usize::from(arena);
                assert_eq!(text.matches(what).count(), n, "{theme}: {what}");
            }
        }
    }

    #[test]
    fn a_rematch_request_waits_for_the_other_player() {
        let mut r: RoomInfo = serde_json::from_value(json!({
            "code": "ABCDE", "side": 1, "ready": false, "p1_char": "", "p2_char": "",
            "stage": "", "match_id": 0, "opponent": {"id": 7, "name": "x", "avatar": 0,
            "rating": 1200, "best_rating": 1200, "wins": 0, "losses": 0, "rank": "SILVER"}
        }))
        .unwrap();
        assert!(!rematch_wanted(&r, &[], 5));
        assert!(rematch_wanted(&r, &[7], 5));
        assert!(!rematch_wanted(&r, &[5], 5) && !rematch_wanted(&r, &[5, 7], 5));
        r.opponent = None; // asked and left
        assert!(!rematch_wanted(&r, &[7], 5));
    }

    #[test]
    fn only_the_server_ends_a_room() {
        let no = |m: &str| room_refused(&OnlineError::Server(m.into()));
        assert!(no("no such room") && no("not in this room"));
        // the tunnel's own error page, a dropped connection, a cut answer
        assert!(!no("http 502") && !no("http 530"));
        assert!(!room_refused(&OnlineError::Http("timeout".into())));
        assert!(!room_refused(&OnlineError::Decode("eof".into())));
    }

    #[test]
    fn errors_read_as_plain_words() {
        let (t, b) = plain_error(
            "lobby",
            "mg.example",
            "io: Connection refused (os error 111)",
        );
        assert_eq!(t, "CAN'T REACH MG.EXAMPLE");
        assert!(b.contains("OFFLINE OR THE ADDRESS IS WRONG"), "{b}");
        assert!(!b.contains("111"));
        let (title, body) = plain_error("room", "mg.example", "server: no such room");
        assert_eq!(
            (title.as_str(), body.as_str()),
            (
                super::t("online.room_gone"),
                super::t("online.room_gone_body")
            )
        );
        let (title, body) = plain_error(
            "room",
            "mg.example",
            "server: THIS ROOM'S HOST RUNS AN OLDER RUGEN (0.8.0). BOTH PLAYERS NEED THE SAME VERSION.",
        );
        assert_eq!(title, super::t("online.other_version"));
        let mine = rugen_sim::ONLINE_VERSION.to_uppercase();
        assert!(body.contains("0.8.0 ") && body.contains(&mine), "{body}");
        let (t, b) = plain_error("room", "mg.example", "server: room is full");
        assert_eq!(
            (t.as_str(), b.as_str()),
            ("COULDN'T OPEN THE ROOM", "ROOM IS FULL.")
        );
    }

    #[test]
    fn counts_say_one_or_many() {
        assert_eq!(tn(1, "online.room", "online.rooms"), "1 ROOM");
        assert_eq!(tn(0, "online.room", "online.rooms"), "0 ROOMS");
        assert_eq!(fit("A VERY LONG SERVER NAME", 10), "A VERY...");
        assert_eq!(fit("SHORT", 10), "SHORT");
    }

    #[test]
    fn replay_dates_read_as_words() {
        let day = 86_400;
        // 2026-10-14 12:00 UTC
        let now = 1_791_936_000 + 12 * 3600;
        assert_eq!(when_text(now - 60, now), "TODAY");
        assert_eq!(when_text(now - day, now), "YESTERDAY");
        assert_eq!(when_text(now - 3 * day, now), "11 OCT");
        assert_eq!(when_text(0, now), "1 JAN");
    }

    #[test]
    fn replays_name_servers_never_addresses() {
        assert_eq!(server_label("https://play.rugen.dev/"), "play.rugen.dev");
        assert_eq!(server_label("Play.Example.org:8080"), "play.example.org");
        assert_eq!(server_label("http://192.168.1.20:8080"), "self-hosted");
        assert_eq!(server_label("http://[::1]:8080"), "self-hosted");
        assert_eq!(server_label("http://user@10.0.0.1"), "self-hosted");
    }

    #[test]
    fn the_last_match_survives_a_restart() {
        let root = std::env::temp_dir().join(format!("rugen-played-{}", std::process::id()));
        let p = Played {
            server: "http://s".into(),
            match_id: 7,
            title: "A VS B · 2-1".into(),
            line: "RANKED · 1:42".into(),
            p1: "chars/a.rgc/a.def".into(),
            p2: "chars/b.rgc/b.def".into(),
            stage: None,
            teams: None,
            seed: 9,
            rules: Rules::default(),
            inputs: vec![[1, 2]; 3],
            side: 1,
            peer: None,
            recorded_at: None,
            mine: None,
            sim: None,
        };
        note_played(&root, p);
        // a new session reads it back from the cache
        *LAST_PLAYED.lock().unwrap() = None;
        let back = last_played(&root).unwrap();
        assert_eq!((back.match_id, back.inputs.len(), back.seed), (7, 3, 9));
        // SAVE FILE: an online replay saying where and against what
        let mut back = back;
        back.peer = Some(rugen_proto::MachineSummary {
            engine: "rugen 0.7.0".into(),
            os: "Windows 11 10.0.22631".into(),
            arch: "x86_64".into(),
            ..Default::default()
        });
        let r = played_replay(&back);
        assert_eq!(r.mode.as_deref(), Some("online"));
        let o = r.online.unwrap();
        assert_eq!((o.server.as_str(), o.match_id, o.side), ("s", 7, 1));
        assert_eq!(o.peer, back.peer);
        assert_eq!(
            machine_words(back.peer.as_ref().unwrap()),
            "RUGEN 0.7.0 · WINDOWS 11 · X86_64"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rooms_of_other_versions_say_who_must_update() {
        let room = |api| RoomSummary {
            api,
            ..Default::default()
        };
        assert!(room_error(&room(0)).is_none());
        assert!(room_error(&room(rugen_proto::API_VERSION)).is_none());
        assert_eq!(
            room_error(&room(4)).unwrap(),
            "THIS ROOM'S HOST RUNS AN OLDER RUGEN (0.5). BOTH PLAYERS NEED THE SAME VERSION."
        );
        assert!(room_error(&room(9)).unwrap().contains("UPDATE YOUR GAME"));
    }

    /// SAVE FILE replays play the online match exactly: the match runs
    /// under the online rules (as viewers and the server's re-simulation run
    /// it) on a machine whose own camera, movement and rounds differ; the
    /// saved replay, watched with those settings, reaches the same world.
    #[test]
    fn saved_online_replays_play_the_online_match() {
        use crate::play::{FightSetup, Match, NetMode};
        use rugen_sim::Buttons;
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let reference = base.join("reference/mugen-1.1b1");
        let kfm = std::path::absolute(reference.join("chars/kfm/kfm.def")).unwrap();
        if !kfm.exists() {
            return;
        }
        let motif = base.join("motif/themes/ink");
        let data = reference.join("data");
        // this player's own settings: far from the online rules
        let mut local = Config::default();
        (local.camera.zoom_out, local.camera.zoom_in) = (0.3, 2.5);
        local.game.air_jumps = 3;
        local.game.air_dash = true;
        local.game.fast_fall = true;
        local.game.round_time = 20;
        local.game.life = 1000;
        let rules = Rules {
            rounds: 1,
            round_time: 30,
            ..Default::default()
        };
        // both fighters back off to the screen edges, jump now and then
        let inputs: Vec<[u16; 2]> = (0..900)
            .map(|f| {
                let p1 = Buttons {
                    l: f % 120 < 90,
                    u: f % 120 == 100 || f % 120 == 110,
                    x: f % 60 == 30,
                    ..Default::default()
                };
                let p2 = Buttons {
                    r: f % 100 < 70,
                    u: f % 100 == 80 || f % 100 == 88,
                    ..Default::default()
                };
                [p1.bits(), p2.bits()]
            })
            .collect();
        let header = rugen_proto::stream::MatchHeader {
            seed: 77,
            rules: rules.clone(),
            ..Default::default()
        };
        let online = FightSetup {
            sim: Default::default(),
            life: None,
            p1: kfm.clone(),
            p2: kfm.clone(),
            stage: None,
            teams: None,
            ai: [0, 0],
            net: Some(NetMode::Stream(crate::watch::Feed::complete(
                header,
                inputs.clone(),
            ))),
            tutorial: false,
            ids: [String::new(), String::new()],
            mode: None,
            fighter_size: None,
            arena_ai: None,
            round_time: None,
            run: None,
            seed: Some(77),
        };
        let mut audio = None;
        let mut m = Match::load(&online, &motif, &data, &match_config(&local, &rules))
            .expect("online match");
        let mut frames = 0;
        for _ in 0..inputs.len() + 2000 {
            for _ in 0..m.stream_steps() {
                if m.tick([Buttons::default(); 2], &mut audio) {
                    frames += 1;
                }
            }
            if frames >= inputs.len() {
                break;
            }
        }
        assert_eq!(frames, inputs.len(), "the whole stream played");
        let want = m.world.checksum();
        let played = Played {
            server: "http://s".into(),
            match_id: 7,
            title: String::new(),
            line: String::new(),
            p1: kfm.clone(),
            p2: kfm.clone(),
            stage: None,
            teams: None,
            seed: 77,
            rules: rules.clone(),
            inputs: inputs.clone(),
            side: 0,
            peer: None,
            recorded_at: None,
            mine: None,
            sim: Some(m.sim_rules),
        };
        let play = |r: &crate::replay::Replay| {
            let r: crate::replay::Replay =
                serde_json::from_slice(&serde_json::to_vec(r).unwrap()).unwrap();
            let mut p = Match::load(&r.setup(), &motif, &data, &local).expect("replay");
            p.playback = Some((r.inputs.clone(), 0));
            let mut audio = None;
            for _ in 0..r.inputs.len() {
                p.tick([Buttons::default(); 2], &mut audio);
            }
            p.world.checksum()
        };
        let r = played_replay(&played);
        assert_eq!(r.sim.zoom, Some([0.6, 1.25]));
        assert_eq!(play(&r), want, "the saved replay plays the online match");
        // a file kept before the rules were: the online room's rules
        let old = Played {
            sim: None,
            ..played
        };
        assert_eq!(played_replay(&old).sim, r.sim);
        assert_eq!(play(&played_replay(&old)), want);
        // without them it would not (the test can tell)
        let mut loose = r.clone();
        loose.sim = Default::default();
        assert_ne!(
            play(&loose),
            want,
            "the player's own camera changes the match"
        );
    }
}
