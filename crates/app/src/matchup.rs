//! Client side of the "bring your own character" matchup, shared by the
//! ONLINE screens and `rugen play --server`:
//!
//! ```text
//! pick     declare our fighter (fingerprint + fairness profile + card; P1
//!          also the stage) → the server answers FAIR / UNBALANCED / BLOCKED
//!          at once; from now on our .rgc / .rgs uploads in the background when
//!          the server lacks it (resumable; the server re-hashes it)
//! confirm  both players accept (UNBALANCED explicitly, BLOCKED never)
//! sync     download what we lack into cache/net, report ready (files,
//!          rules, game version)
//! started  the relay ticket arrives: fight with the synced files
//! ```
//!
//! Everything runs on a worker thread; the UI reads [`Shared`] snapshots.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rugen_content::Library;
use rugen_net::online::{
    FighterDecl, MatchupView, OnlineClient, ReadyReport, SessionTicket, Transfer, VerdictKind,
};

use crate::fightrules::FightRules;
use crate::lang::{t, tf};

/// Largest decompressed size of a downloaded content file (bombs stop here).
pub const MAX_UNPACKED: u64 = 1 << 30;
/// A downloaded package of rugen 0.5 or earlier (RGPK / zip): the opponent
/// runs an older game (an API 4 server pairs anyone with anyone).
fn older_peer() -> &'static str {
    t("matchup.older_peer")
}

/// Why a match cannot run: we lack `name` and its owner sends nothing.
pub fn missing_offline(name: &str) -> String {
    tf("matchup.missing_offline", &[("name", &name.to_lowercase())])
}

/// First 12 hex digits of a fingerprint, for logs.
pub fn short(fp: &str) -> String {
    fp.chars().take(12).collect()
}

/// Game version both sides must agree on (see [`rugen_sim::ONLINE_VERSION`]).
pub fn engine() -> String {
    format!("rugen {}", rugen_sim::ONLINE_VERSION)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum XferState {
    /// Asking the server / building the package.
    Checking,
    Running,
    /// Already on the server (upload) or in our cache (download): instant.
    Cached,
    /// Not uploaded: the player did not agree to send fighters to this
    /// server (online consent). The match still runs when the opponent has
    /// the files.
    Withheld,
    Done,
    Failed(String),
}

/// One package transfer the UI shows as a bar.
#[derive(Clone, Debug)]
pub struct Xfer {
    pub label: String,
    pub fingerprint: String,
    pub progress: Arc<Transfer>,
    pub state: XferState,
}

impl Xfer {
    fn new(label: &str, fp: &str) -> Self {
        Self {
            label: label.to_string(),
            fingerprint: fp.to_string(),
            progress: Transfer::new(),
            state: XferState::Checking,
        }
    }

    pub fn fraction(&self) -> f32 {
        match self.state {
            XferState::Cached | XferState::Done | XferState::Withheld => 1.0,
            _ => self.progress.fraction(),
        }
    }

    pub fn finished(&self) -> bool {
        matches!(
            self.state,
            XferState::Cached | XferState::Done | XferState::Withheld
        )
    }
}

/// The match is on: files, ticket and the final view.
#[derive(Clone, Debug)]
pub struct Ready {
    /// P1, P2 and stage .def (local or downloaded into cache/net).
    pub defs: [PathBuf; 3],
    /// The rest of each side's team (rooms of teams).
    pub partners: [Vec<PathBuf>; 2],
    pub ticket: SessionTicket,
    /// The mechanics both players declared.
    pub fight: FightRules,
    pub view: MatchupView,
}

/// What the worker publishes for the UI.
#[derive(Clone, Debug, Default)]
pub struct Shared {
    pub view: Option<MatchupView>,
    /// Importing / fingerprinting our pick.
    pub preparing: bool,
    /// Our declaration (with the local card path for the UI).
    pub mine: Option<FighterDecl>,
    pub mine_card: Option<PathBuf>,
    pub uploads: Vec<Xfer>,
    pub downloads: Vec<Xfer>,
    /// We sent CONFIRM for the current verdict.
    pub accepted: bool,
    /// A confirmation was dropped because the verdict changed.
    pub verdict_changed: bool,
    /// Non-fatal message (refused confirm, retrying...).
    pub notice: String,
    /// Fatal: the matchup is over (back to the room).
    pub error: Option<String>,
    pub ready: Option<Ready>,
}

impl Shared {
    pub fn verdict(&self) -> Option<VerdictKind> {
        self.view
            .as_ref()
            .and_then(|v| v.verdict.as_ref())
            .map(|v| v.kind)
    }
}

/// The fighters of a pick: one id, or a team's, a line each.
pub fn team_ids(pick: &str) -> impl Iterator<Item = &str> {
    pick.split('\n').filter(|id| !id.is_empty())
}

enum Cmd {
    Pick {
        char_id: String,
        stage_id: Option<String>,
    },
    Accept,
    Leave,
}

/// A matchup in progress (one worker thread).
pub struct Driver {
    pub id: u64,
    tx: Sender<Cmd>,
    shared: Arc<Mutex<Shared>>,
}

impl Driver {
    /// Start following matchup `id` (we are P`side`, 1 or 2; 3 = spectator).
    /// `brisk`: one pick is all the player is asked for; a FAIR matchup is
    /// confirmed at once, and the opponent's files come as soon as the server
    /// has them, whatever is still being picked.
    pub fn start(
        client: OnlineClient,
        lib: Library,
        id: u64,
        preferred_stage: String,
        brisk: bool,
    ) -> Self {
        let (tx, rx) = channel();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let s = shared.clone();
        std::thread::Builder::new()
            .name(format!("matchup-{id}"))
            .spawn(move || {
                Worker {
                    client,
                    lib,
                    id,
                    preferred_stage,
                    shared: s,
                    view: None,
                    mine: Vec::new(),
                    downloading: HashSet::new(),
                    ready_sent: false,
                    fight: None,
                    brisk,
                    confirmed_at: None,
                }
                .run(rx)
            })
            .ok();
        Self { id, tx, shared }
    }

    pub fn pick(&self, char_id: &str, stage_id: Option<String>) {
        if let Ok(mut s) = self.shared.lock() {
            s.preparing = true;
            s.notice.clear();
        }
        let _ = self.tx.send(Cmd::Pick {
            char_id: char_id.to_string(),
            stage_id,
        });
    }

    pub fn accept(&self) {
        let _ = self.tx.send(Cmd::Accept);
    }

    pub fn leave(&self) {
        let _ = self.tx.send(Cmd::Leave);
    }

    pub fn snapshot(&self) -> Shared {
        self.shared.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

/// What the usual analysis blocks a fighter for is only worth a warning.
fn allow(d: &mut FighterDecl) {
    for f in d.profile.iter_mut().flat_map(|p| &mut p.flags) {
        if f.severity == rugen_proto::Severity::Block {
            f.severity = rugen_proto::Severity::Warn;
        }
    }
}

/// A file of the catalogue, checked against what the catalogue says of it.
fn offered_file(
    item: &crate::catalog::Item,
    part: &std::path::Path,
    x: &Xfer,
) -> anyhow::Result<()> {
    if let Some(dir) = part.parent() {
        std::fs::create_dir_all(dir)?;
    }
    x.progress.total.store(item.size, Ordering::Relaxed);
    let sha = rugen_update::net::download(&item.url, part, item.size + 1, &mut |done, _| {
        x.progress.done.store(done, Ordering::Relaxed);
    })?;
    anyhow::ensure!(sha == item.sha256, "not the file the catalogue names");
    Ok(())
}

/// Their fighter is a copy the rules made: of which fighter, and how.
struct Twin {
    id: String,
    fingerprint: String,
    balanced: Option<rugen_content::fit::Limits>,
}

impl Twin {
    fn of(d: &FighterDecl, rules: Option<&FightRules>) -> Option<Self> {
        use rugen_content::fit::{BALANCED, ID, NAME};
        let id = d.id.strip_suffix(ID).filter(|_| d.kind == "char")?;
        if rugen_content::is_extra(id) {
            return None;
        }
        let balanced = if d.name.ends_with(BALANCED) {
            Some(rules?.fighter_limits())
        } else if d.name.ends_with(NAME) {
            None
        } else {
            return None;
        };
        Some(Self {
            id: id.into(),
            fingerprint: d.fingerprint.clone(),
            balanced,
        })
    }

    /// Make it at `part` from the original: ours, else the catalogue's.
    fn make(&self, lib: &Library, part: &std::path::Path, x: &Xfer) -> anyhow::Result<()> {
        let offered = crate::catalog::get().and_then(|c| c.char_item(&self.id));
        let ours = lib.find_char(&self.id);
        let ours = ours.and_then(|e| Some(lib.prepare_char(&e).ok()?.1));
        if let Some(m) = &ours
            && self.make_from(lib, m, part)?
        {
            return Ok(());
        }
        let item = offered.ok_or_else(|| anyhow::anyhow!("{} is not here", self.id))?;
        let had = ours.and_then(|m| m.fingerprint);
        anyhow::ensure!(
            had.as_ref() != Some(&item.fingerprint),
            "another copy of {}",
            self.id
        );
        let m = match lib.find_fingerprint(&item.fingerprint) {
            Some((_, m)) => m,
            None => {
                let tmp = part.with_extension("original");
                let got = offered_file(&item, &tmp, x).and_then(|()| {
                    let fp = &item.fingerprint;
                    Ok(lib.install_package(&tmp, fp, MAX_UNPACKED)?.1)
                });
                let _ = std::fs::remove_file(&tmp);
                got?
            }
        };
        anyhow::ensure!(self.make_from(lib, &m, part)?, "came out different");
        Ok(())
    }

    fn make_from(
        &self,
        lib: &Library,
        m: &rugen_content::Manifest,
        part: &std::path::Path,
    ) -> anyhow::Result<bool> {
        let (Some(content), Some(from)) = (&m.content, &m.fingerprint) else {
            return Ok(false);
        };
        if let Some(dir) = part.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let out = part.with_extension("copy.rgc");
        let limits = self.balanced.as_ref();
        let fp = lib.copy_of(&self.id, content, from, limits, &out)?;
        if fp != self.fingerprint {
            std::fs::remove_file(&out)?;
            return Ok(false);
        }
        std::fs::rename(&out, part)?;
        Ok(true)
    }
}

/// From the server, once its owner's upload is there (a file the catalogue
/// failed to give may still be on its way up).
fn from_server(
    c: &OnlineClient,
    fp: &str,
    size: u64,
    part: &std::path::Path,
    x: &Xfer,
) -> Result<(), String> {
    let start = Instant::now();
    while !x.progress.cancel.load(Ordering::Relaxed)
        && start.elapsed() < Duration::from_secs(1800)
        && !c.pkg_status(fp).map_err(|e| e.to_string())?.complete
    {
        std::thread::sleep(Duration::from_millis(500));
    }
    c.download_package(fp, size, part, &x.progress)
        .map_err(|e| e.to_string())
}

struct Worker {
    client: OnlineClient,
    lib: Library,
    id: u64,
    preferred_stage: String,
    shared: Arc<Mutex<Shared>>,
    view: Option<MatchupView>,
    /// Our declarations (fighter, and the stage as P1): (decl, prepared dir).
    mine: Vec<(FighterDecl, PathBuf, rugen_content::Manifest)>,
    downloading: HashSet<String>,
    ready_sent: bool,
    /// The server's fight mechanics, asked once, before we are ready.
    fight: Option<FightRules>,
    brisk: bool,
    /// When a brisk matchup was last confirmed by itself.
    confirmed_at: Option<Instant>,
}

/// Does a brisk matchup confirm itself now? Only what the server calls fair:
/// anything else is the players' to decide.
fn confirms_itself(v: &MatchupView) -> bool {
    v.phase == "confirm"
        && matches!(v.side, 1 | 2)
        && !v.accepted[usize::from(v.side == 2)]
        && v.verdict
            .as_ref()
            .is_some_and(|x| x.kind == VerdictKind::Fair)
}

impl Worker {
    fn with<R>(&self, f: impl FnOnce(&mut Shared) -> R) -> R {
        let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut g)
    }

    fn fatal(&self, msg: String) {
        log::warn!("matchup {}: {msg}", self.id);
        // stop our transfers
        self.with(|s| {
            for x in s.uploads.iter().chain(&s.downloads) {
                x.progress.cancel.store(true, Ordering::Relaxed);
            }
            if s.error.is_none() {
                s.error = Some(msg);
            }
        });
    }

    fn run(mut self, rx: Receiver<Cmd>) {
        let mut last_poll = Instant::now() - Duration::from_secs(5);
        loop {
            match rx.recv_timeout(Duration::from_millis(120)) {
                Ok(Cmd::Pick { char_id, stage_id }) => self.pick(&char_id, stage_id),
                Ok(Cmd::Accept) => self.accept(),
                Ok(Cmd::Leave) | Err(RecvTimeoutError::Disconnected) => {
                    if self.with(|s| s.ready.is_none()) {
                        let _ = self.client.leave_matchup(self.id);
                    }
                    self.with(|s| {
                        for x in s.uploads.iter().chain(&s.downloads) {
                            x.progress.cancel.store(true, Ordering::Relaxed);
                        }
                    });
                    return;
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            if self.with(|s| s.error.is_some() || s.ready.is_some()) {
                // finished: idle until the UI drops us (a Leave after an
                // error is harmless, the server already failed the matchup)
                continue;
            }
            if last_poll.elapsed() >= Duration::from_millis(if self.brisk { 200 } else { 400 }) {
                last_poll = Instant::now();
                match self.client.matchup(self.id) {
                    Ok(v) => self.update(v),
                    Err(e) => {
                        self.with(|s| s.notice = tf("matchup.server_error", &[("error", &e)]))
                    }
                }
            }
            self.advance();
        }
    }

    /// Nobody is blocked for what the analysis finds.
    fn lenient(&self) -> bool {
        self.fight.as_ref().is_some_and(FightRules::lenient)
    }

    /// The matchup for the screens: where the analysis blocks nobody, what
    /// it finds is no block.
    fn shown(&self, v: &MatchupView) -> MatchupView {
        let mut v = v.clone();
        if self.lenient() {
            for c in v.fighters.iter_mut().flatten() {
                allow(&mut c.decl);
            }
        }
        v
    }

    /// The server's fight rules, asked once. `false`: not known yet, or this
    /// game cannot play by them (then the matchup is over).
    fn know_rules(&mut self) -> bool {
        if self.fight.is_some() {
            return true;
        }
        match self.client.info_extra() {
            Ok((_, x)) => {
                let rules = FightRules::new(x.fight_rules);
                if rules.unknown().is_some() {
                    let _ = self.client.leave_matchup(self.id);
                    self.fatal(t("fightrules.update").to_string());
                    return false;
                }
                self.fight = Some(rules);
                true
            }
            // asked again on the next turn
            Err(e) => {
                self.with(|s| s.notice = tf("matchup.server_error", &[("error", &e)]));
                false
            }
        }
    }

    fn update(&mut self, v: MatchupView) {
        let side = usize::from(v.side == 2);
        let shown = self.shown(&v);
        self.with(|s| {
            // the server drops confirmations when the verdict changes
            if s.accepted && v.side <= 2 && !v.accepted[side] && v.phase == "confirm" {
                s.accepted = false;
                s.verdict_changed = true;
            }
            if v.accepted[side] {
                s.verdict_changed = false;
            }
            s.view = Some(shown);
        });
        if v.phase == "failed" {
            let why = if v.error.is_empty() {
                t("matchup.the_matchup_failed").to_string()
            } else {
                v.error.clone()
            };
            self.fatal(why);
        }
        // mirror rule: P2 brings nothing
        if v.mirror && v.side == 2 && v.fighters[1].is_none() && v.phase == "pick" {
            let _ = self.client.pick(self.id, None, &[], None);
        }
        self.view = Some(v);
    }

    fn pick(&mut self, char_id: &str, stage_id: Option<String>) {
        // which side we are decides whether we bring the stage
        if self.view.is_none() {
            match self.client.matchup(self.id) {
                Ok(v) => self.update(v),
                Err(e) => {
                    self.with(|s| {
                        s.preparing = false;
                        s.notice = tf("matchup.server_error", &[("error", &e)]);
                    });
                    return;
                }
            }
        }
        // (they say which copy of the fighter to bring)
        if !self.know_rules() {
            self.with(|s| s.preparing = false);
            return;
        }
        let r = self.prepare_team(char_id, stage_id);
        self.with(|s| s.preparing = false);
        let (decls, card) = match r {
            Ok(x) => x,
            Err(e) => {
                // a local problem: stay on the matchup, let the player re-pick
                log::warn!("matchup {}: {e}", self.id);
                self.with(|s| s.notice = e);
                return;
            }
        };
        let (stages, team): (Vec<_>, Vec<_>) =
            decls.iter().map(|d| &d.0).partition(|d| d.kind == "stage");
        let (fighter, stage) = (team.first().copied(), stages.first().copied());
        let t = Instant::now();
        match self
            .client
            .pick(self.id, fighter, team.get(1..).unwrap_or_default(), stage)
        {
            Ok(v) => {
                log::info!(
                    "matchup {}: picked {} ({}), verdict {:?} in {:?}",
                    self.id,
                    fighter.map(|f| f.name.as_str()).unwrap_or("-"),
                    fighter.map(|f| short(&f.fingerprint)).unwrap_or_default(),
                    v.verdict.as_ref().map(|v| v.kind),
                    t.elapsed()
                );
                let mut mine = fighter.cloned();
                if let Some(d) = mine.as_mut().filter(|_| self.lenient()) {
                    allow(d);
                }
                self.with(|s| {
                    s.mine = mine;
                    s.mine_card = card;
                    s.accepted = false;
                    s.verdict_changed = false;
                    s.notice.clear();
                });
                self.update(v);
            }
            Err(e) => {
                self.with(|s| s.notice = tf("matchup.pick_refused", &[("error", &e)]));
                return;
            }
        }
        self.mine = decls;
        self.start_uploads();
    }

    /// Our fighters, as many as the room plays with (too few begin again),
    /// then the stage.
    #[allow(clippy::type_complexity)]
    fn prepare_team(
        &self,
        pick: &str,
        stage_id: Option<String>,
    ) -> Result<
        (
            Vec<(FighterDecl, PathBuf, rugen_content::Manifest)>,
            Option<PathBuf>,
        ),
        String,
    > {
        let size = self.view.as_ref().map_or(1, |v| v.rules.team_size());
        let ids: Vec<&str> = team_ids(pick).collect();
        let first = ids.first().copied().unwrap_or(pick);
        let (mut decls, card) = self.prepare_pick(first, stage_id)?;
        for i in 1..size {
            let id = ids.get(i % ids.len().max(1)).copied().unwrap_or(first);
            let mut more = self.prepare_pick(id, None)?.0;
            more.truncate(1);
            let at = i.min(decls.len());
            decls.splice(at..at, more);
        }
        Ok((decls, card))
    }

    /// Prepare (import + verify + fingerprint) our fighter and, as P1, the stage.
    #[allow(clippy::type_complexity)]
    fn prepare_pick(
        &self,
        char_id: &str,
        stage_id: Option<String>,
    ) -> Result<
        (
            Vec<(FighterDecl, PathBuf, rugen_content::Manifest)>,
            Option<PathBuf>,
        ),
        String,
    > {
        let entry = self
            .lib
            .find_char(char_id)
            .ok_or_else(|| tf("matchup.is_not_installed", &[("name", &char_id)]))?;
        if rugen_content::is_extra(&entry.id) {
            return Err(crate::offline_only::why());
        }
        if self.fight.as_ref().is_some_and(FightRules::catalog_only) {
            crate::catalog::wait_list(&self.lib);
            match crate::catalog::has_original(&self.lib, &entry) {
                Ok(true) => {}
                Ok(false) => return Err(tf("fightrules.not_in_catalog", &[("name", &char_id)])),
                Err(()) => return Err(t("fightrules.no_catalog").into()),
            }
        }
        let copies = self.fight.as_ref().map(if self.brisk {
            FightRules::copies_unasked
        } else {
            FightRules::copies
        });
        let (dir, m) = crate::verify::prepare_online(&self.lib, &entry, copies.unwrap_or_default())
            .map_err(|e| format!("{char_id}: {e}"))?;
        let decl = self.lib.declare(&dir, &m).ok_or_else(|| {
            tf(
                "matchup.cannot_go_online",
                &[
                    ("name", &char_id),
                    (
                        "why",
                        &m.fair_error
                            .clone()
                            .unwrap_or_else(|| t("matchup.no_fingerprint").into()),
                    ),
                ],
            )
        })?;
        // (the same one, put among the others under any name)
        if crate::offline_only::is_here(&self.lib, &decl.fingerprint) {
            return Err(crate::offline_only::why());
        }
        let card = m.card.as_ref().map(|c| dir.join(c));
        let mut out = vec![(decl, dir, m)];
        let p1 = self.view.as_ref().is_none_or(|v| v.side == 1);
        if p1 {
            let stages = self.lib.every_stage();
            let want = stage_id
                .or_else(|| Some(self.preferred_stage.clone()).filter(|s| !s.trim().is_empty()))
                .unwrap_or_else(|| "training".into());
            let e = stages
                .iter()
                .find(|e| e.id.eq_ignore_ascii_case(&want))
                .or_else(|| stages.first())
                .ok_or(t("matchup.no_stage_installed"))?;
            let (sdir, sm) = self
                .lib
                .prepare_stage(e)
                .map_err(|err| format!("stage {}: {err}", e.id))?;
            let sd = self
                .lib
                .declare(&sdir, &sm)
                .ok_or_else(|| tf("matchup.stage_cannot_go_online", &[("stage", &e.id)]))?;
            out.push((sd, sdir, sm));
        }
        Ok((out, card))
    }

    /// From pick time: upload whatever the server lacks, in the background.
    fn start_uploads(&mut self) {
        let mut rows = Vec::new();
        for (i, (d, dir, m)) in self.mine.iter().enumerate() {
            if !self.lenient() && d.profile.as_ref().is_some_and(|p| p.blocked()) {
                // never ship what can never be played
                continue;
            }
            if self.mine[..i]
                .iter()
                .any(|x| x.0.fingerprint == d.fingerprint)
            {
                continue;
            }
            let label = if d.kind != "stage" {
                t("matchup.your_fighter")
            } else {
                t("stages.stage")
            };
            let x = Xfer::new(label, &d.fingerprint);
            rows.push(x.clone());
            let (c, lib, fp, dir, m, shared) = (
                self.client.clone(),
                self.lib.clone(),
                d.fingerprint.clone(),
                dir.clone(),
                m.clone(),
                self.shared.clone(),
            );
            std::thread::spawn(move || {
                let set = |st: XferState| {
                    if let Ok(mut s) = shared.lock()
                        && let Some(x) = s.uploads.iter_mut().find(|x| x.fingerprint == fp)
                    {
                        x.state = st;
                    }
                };
                let r = (|| -> Result<bool, String> {
                    if c.pkg_status(&fp).map_err(|e| e.to_string())?.complete {
                        return Ok(true);
                    }
                    if !c.consent {
                        return Err(rugen_net::online::NO_CONSENT.into());
                    }
                    let path = lib.package(&dir, &m).map_err(|e| e.to_string())?;
                    set(XferState::Running);
                    let t = Instant::now();
                    let st = c
                        .upload_package(&fp, &path, &x.progress)
                        .map_err(|e| e.to_string())?;
                    log::info!(
                        "upload {}: {} KB in {:?}",
                        short(&fp),
                        st.size >> 10,
                        t.elapsed()
                    );
                    Ok(false)
                })();
                match r {
                    Ok(true) => {
                        log::info!("upload {}: already on the server", short(&fp));
                        set(XferState::Cached)
                    }
                    Ok(false) => set(XferState::Done),
                    Err(e) if e == rugen_net::online::NO_CONSENT => {
                        log::info!("upload {}: not sent (no online consent)", short(&fp));
                        set(XferState::Withheld)
                    }
                    Err(e) => {
                        log::warn!("upload {}: {e}", short(&fp));
                        set(XferState::Failed(e))
                    }
                }
            });
        }
        self.with(|s| s.uploads = rows);
    }

    fn accept(&mut self) {
        let unbalanced = self
            .view
            .as_ref()
            .and_then(|v| v.verdict.as_ref())
            .is_some_and(|v| v.kind == VerdictKind::Unbalanced);
        match self.client.accept(self.id, unbalanced) {
            Ok(v) => {
                self.with(|s| {
                    s.accepted = true;
                    s.verdict_changed = false;
                    s.notice.clear();
                });
                self.update(v);
            }
            Err(e) => self.with(|s| s.notice = e.to_string()),
        }
    }

    fn advance(&mut self) {
        let Some(v) = self.view.clone() else { return };
        // an upload that failed ends the matchup: the opponent could never get it
        let failed = self.with(|s| {
            s.uploads.iter().find_map(|x| match &x.state {
                XferState::Failed(e) => Some(tf(
                    "matchup.could_not_upload",
                    &[("what", &x.label), ("error", &e)],
                )),
                _ => None,
            })
        });
        if let Some(msg) = failed {
            let _ = self.client.leave_matchup(self.id);
            self.fatal(msg.to_lowercase());
            return;
        }
        // theirs is refused before we confirm, or a byte of it comes (a copy
        // of one: once it is here)
        let settled = v.phase == "sync" || (self.brisk && v.phase == "confirm");
        if settled && !self.ready_sent && v.side <= 2 {
            let out = |d: &FighterDecl| {
                rugen_content::is_extra(&d.id) || crate::offline_only::is(&d.fingerprint)
            };
            if v.team(usize::from(v.side == 1)).any(out) {
                self.refuse_offline_only();
                return;
            }
        }
        if self.brisk
            && confirms_itself(&v)
            && self
                .confirmed_at
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
        {
            self.confirmed_at = Some(Instant::now());
            self.accept();
            return;
        }
        let early = self.brisk && matches!(v.phase.as_str(), "pick" | "confirm");
        if !early && !matches!(v.phase.as_str(), "sync" | "started") {
            return;
        }
        // everybody of both sides (0, 1) and the stage (2)
        let mut wants: Vec<(usize, &FighterDecl)> = Vec::new();
        let mut all_local = v.stage.is_some();
        for i in 0..2 {
            let before = wants.len();
            wants.extend(v.team(i).map(|d| (i, d)));
            all_local &= wants.len() - before >= v.rules.team_size();
        }
        wants.extend(v.stage.as_ref().map(|c| (2, &c.decl)));
        for &(i, decl) in &wants {
            let fp = &decl.fingerprint;
            if self.lib.find_fingerprint(fp).is_some() {
                if !self.downloading.contains(fp) && i < 2 && v.side as usize != i + 1 {
                    // the opponent's fighter is already in our cache
                    self.downloading.insert(fp.to_string());
                    let label = if i < 2 {
                        t("select.opponent")
                    } else {
                        t("stages.stage")
                    };
                    let mut x = Xfer::new(label, fp);
                    x.state = XferState::Cached;
                    self.with(|s| s.downloads.push(x));
                }
                continue;
            }
            all_local = false;
            if !early && v.offline.iter().any(|o| o == fp) {
                // never coming: its owner plays without sending fighters
                let name = decl.name.to_uppercase();
                if v.side <= 2 {
                    let _ = self.client.leave_matchup_missing(self.id, fp);
                }
                self.fatal(missing_offline(&name));
                return;
            }
            if self.downloading.contains(fp) {
                continue;
            }
            // what the catalogue offers comes from there: no waiting for its
            // owner to send it and for the server to pass it on
            let offered = crate::catalog::by_fingerprint(fp);
            // ... and a copy of a fighter we can have is made here
            let twin = Twin::of(decl, self.fight.as_ref());
            let here = offered.is_some() || twin.is_some();
            if !here && v.missing.iter().any(|m| m == fp) {
                continue;
            }
            let size = decl.size;
            self.downloading.insert(fp.to_string());
            let label = if i < 2 {
                t("select.opponent")
            } else {
                t("stages.stage")
            };
            let x = Xfer::new(label, fp);
            self.with(|s| s.downloads.push(x.clone()));
            self.spawn_download(x, size, offered, twin);
        }
        // a download that failed ends the matchup
        let failed = self.with(|s| {
            s.downloads.iter().find_map(|x| match &x.state {
                // (of a pick that was changed since)
                XferState::Failed(_) if !wants.iter().any(|w| w.1.fingerprint == x.fingerprint) => {
                    None
                }
                XferState::Failed(e) if e == older_peer() => Some(e.clone()),
                XferState::Failed(e) => Some(tf(
                    "matchup.could_not_download",
                    &[("what", &x.label), ("error", &e)],
                )),
                _ => None,
            })
        });
        if let Some(msg) = failed {
            let _ = self.client.leave_matchup(self.id);
            self.fatal(msg.to_lowercase());
            return;
        }
        if !all_local || early {
            return;
        }
        let side_fps = |i: usize| -> Vec<String> {
            let of = wants.iter().filter(|w| w.0 == i);
            of.map(|w| w.1.fingerprint.clone()).collect()
        };
        // (a team in one line, as the server compares it)
        let fp = |i: usize| side_fps(i).join("+");
        let theirs = side_fps(usize::from(v.side == 1));
        if !self.know_rules() {
            return;
        }
        let offline = |o: &String| crate::offline_only::is_here(&self.lib, o);
        if !self.ready_sent && v.side <= 2 && theirs.iter().any(offline) {
            self.refuse_offline_only();
            return;
        }
        let rules = self.fight.clone().unwrap_or_default();
        if !self.ready_sent && rules.catalog_only() && v.side <= 2 {
            let mut of = theirs.iter().map(|o| self.lib.original_of(o));
            if let Some(of) = of.find(|of| crate::catalog::has(of) != Ok(true)) {
                log::warn!(
                    "matchup {}: {} is not in the catalogue",
                    self.id,
                    short(&of)
                );
                let _ = self.client.leave_matchup(self.id);
                self.fatal(t("fightrules.theirs_not_in_catalog").to_string());
                return;
            }
        }
        // what the server's analysis would say of their files, said here: it
        // may not have them yet
        if !self.ready_sent && !self.lenient() && v.side <= 2 {
            let blocked = |o: &&String| {
                let files = self.lib.find_fingerprint(o);
                let p = files.and_then(|(dir, m)| self.lib.declare(&dir, &m)?.profile);
                p.is_some_and(|p| p.blocked())
            };
            if let Some(other) = theirs.iter().find(blocked) {
                log::warn!("matchup {}: {} is blocked here", self.id, short(other));
                let _ = self.client.leave_matchup(self.id);
                self.fatal(t("online.their_fighter_is_blocked").to_string());
                return;
            }
        }
        // the server does not know the limits: each game sees to the other's
        if !self.ready_sent && rules.balanced() && v.side <= 2 {
            let limits = rules.fighter_limits();
            let over = theirs
                .iter()
                .find_map(|o| Some((o, self.lib.keeps_balance(o, &limits).err()?)));
            if let Some((other, why)) = over {
                log::warn!("matchup {}: {} is over: {why}", self.id, short(other));
                let _ = self.client.leave_matchup(self.id);
                self.fatal(t("fightrules.not_balanced").to_string());
                return;
            }
        }
        if !self.ready_sent && v.phase == "sync" && v.side <= 2 {
            let report = ReadyReport {
                p1: fp(0),
                p2: fp(1),
                stage: fp(2),
                engine: self.fight.clone().unwrap_or_default().engine(),
                rules: v.rules.clone(),
                machine: Some(crate::machine::summary()),
            };
            match self.client.ready(self.id, &report) {
                Ok(nv) => {
                    log::info!("matchup {}: ready with every file", self.id);
                    self.ready_sent = true;
                    self.update(nv);
                }
                Err(e) => {
                    self.fatal(tf("matchup.ready_refused", &[("error", &e)]));
                    return;
                }
            }
        }
        let Some(v) = self.view.clone() else { return };
        // a spectator plays them too
        let Some(fight) = self.fight.clone() else {
            return;
        };
        if let Some(ticket) = v.ticket.clone() {
            let defs = [0, 1, 2].map(|i| -> Option<Vec<PathBuf>> {
                let fps = side_fps(i).into_iter();
                let found = fps.map(|f| self.lib.def_for_fingerprint(&f));
                found.collect::<Option<Vec<_>>>().filter(|d| !d.is_empty())
            });
            match defs {
                [Some(mut a), Some(mut b), Some(mut st)] => {
                    let defs = [a.remove(0), b.remove(0), st.remove(0)];
                    let partners = [a, b];
                    log::info!(
                        "matchup {}: started, session {:08x}: {} vs {}",
                        self.id,
                        ticket.session,
                        defs[0].display(),
                        defs[1].display()
                    );
                    self.with(|s| {
                        // (the line is the fight's now)
                        for x in &s.uploads {
                            x.progress.cancel.store(true, Ordering::Relaxed);
                        }
                        s.ready = Some(Ready {
                            defs,
                            partners,
                            fight: fight.clone(),
                            ticket,
                            view: v,
                        })
                    });
                }
                _ => self.fatal(t("matchup.synced_files_vanished").into()),
            }
        }
    }

    /// The opponent brought a fighter that only plays offline.
    fn refuse_offline_only(&mut self) {
        log::warn!("matchup {}: theirs only plays offline", self.id);
        let _ = self.client.leave_matchup(self.id);
        self.fatal(crate::offline_only::why());
    }

    fn spawn_download(
        &self,
        x: Xfer,
        size: u64,
        offered: Option<Arc<crate::catalog::Item>>,
        twin: Option<Twin>,
    ) {
        let (c, lib, shared) = (self.client.clone(), self.lib.clone(), self.shared.clone());
        std::thread::spawn(move || {
            let fp = x.fingerprint.clone();
            let set = |st: XferState| {
                if let Ok(mut s) = shared.lock()
                    && let Some(r) = s.downloads.iter_mut().find(|r| r.fingerprint == fp)
                {
                    r.state = st;
                }
            };
            set(XferState::Running);
            let part = lib
                .cache_dir()
                .join("net/partial")
                .join(format!("{fp}.part"));
            let t = Instant::now();
            let made = twin.is_some_and(|w| match w.make(&lib, &part, &x) {
                Ok(()) => true,
                Err(e) => {
                    log::warn!("download {}: not made here: {e:#}", short(&fp));
                    false
                }
            });
            let from_catalogue = made
                || offered.is_some_and(|i| match offered_file(&i, &part, &x) {
                    Ok(()) => true,
                    Err(e) => {
                        log::warn!("download {}: catalogue: {e:#}", short(&fp));
                        false
                    }
                });
            let r = if from_catalogue {
                Ok(())
            } else {
                from_server(&c, &fp, size, &part, &x)
            };
            let r = r.and_then(|()| {
                // an RGPK / zip: the opponent's game predates .rgc
                if rugen_fair::package::is_legacy_file(&part) {
                    return Err(older_peer().to_string());
                }
                lib.install_package(&part, &fp, MAX_UNPACKED)
                    .map_err(|e| e.to_string())
            });
            let _ = std::fs::remove_file(&part);
            match r {
                Ok((dir, m)) => {
                    log::info!(
                        "download {}: {} ({} KB) in {:?} → {}",
                        short(&fp),
                        m.display_name,
                        size >> 10,
                        t.elapsed(),
                        dir.display()
                    );
                    set(XferState::Done)
                }
                Err(e) => {
                    log::warn!("download {}: {e}", short(&fp));
                    set(XferState::Failed(e))
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pick_is_one_fighter_or_a_team() {
        assert_eq!(team_ids("goku").collect::<Vec<_>>(), ["goku"]);
        assert_eq!(team_ids("a b\nc").collect::<Vec<_>>(), ["a b", "c"]);
        assert_eq!(team_ids("").count(), 0);
    }

    #[test]
    fn a_copy_made_by_the_rules_is_known_by_its_name() {
        let of = |id: &str, name: &str| {
            let d = FighterDecl {
                kind: "char".into(),
                id: id.into(),
                name: name.into(),
                ..Default::default()
            };
            let rules = FightRules::default();
            Twin::of(&d, Some(&rules)).map(|t| (t.id, t.balanced.is_some()))
        };
        assert_eq!(of("Goku-online", "Goku (ON)"), Some(("Goku".into(), false)));
        assert_eq!(of("Goku-online", "Goku (EQ)"), Some(("Goku".into(), true)));
        assert_eq!(of("Goku", "Goku (ON)"), None);
        assert_eq!(of("Goku-online", "Goku"), None);
    }

    #[test]
    fn only_a_fair_match_not_yet_accepted_confirms_itself() {
        let of = |phase: &str, side: u8, accepted: [bool; 2], kind: VerdictKind| {
            let mut v = MatchupView {
                phase: phase.into(),
                accepted,
                ..Default::default()
            };
            v.side = side;
            v.verdict = Some(rugen_proto::Verdict {
                kind,
                ..Default::default()
            });
            confirms_itself(&v)
        };
        let fair = VerdictKind::Fair;
        assert!(of("confirm", 1, [false, false], fair));
        assert!(of("confirm", 2, [true, false], fair));
        assert!(!of("confirm", 2, [false, true], fair), "already did");
        assert!(!of("confirm", 0, [false, false], fair), "a spectator");
        assert!(!of("pick", 1, [false, false], fair));
        for kind in [VerdictKind::Unbalanced, VerdictKind::Blocked] {
            assert!(!of("confirm", 1, [false, false], kind));
        }
    }
}
