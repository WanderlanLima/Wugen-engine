//! CHALLENGE modes and the arcade ladder: a run of CPU fights lined up one
//! after another by the shell (each mode is described on its
//! [`Mode`] variant). Best results are kept per fighter in the profile.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::game::Mode;
use crate::lang::{t, tf};
use crate::play::RunRules;

/// Fights in the arcade ladder.
pub const LADDER: u32 = 6;
/// Survival: share of the life bar given back after each win, in percent.
pub const SURVIVAL_HEAL: i32 = 15;
/// Boss Rush without flagged bosses: this many of the strongest fighters.
pub const BOSS_FALLBACK: usize = 5;

/// One fighter's best CHALLENGE results (`profile.json` → `challenge`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChallengeBest {
    /// Display name when the record was set (the screen shows it even if
    /// the fighter is gone).
    pub name: String,
    /// Survival: most wins in one run.
    pub survival: u32,
    /// Boss Rush: most bosses beaten in one run, out of `boss_total`.
    pub boss_rush: u32,
    pub boss_total: u32,
    /// Time Attack: fastest clear of the ladder, in frames (60 a second).
    pub time_attack: Option<u32>,
}

impl ChallengeBest {
    fn boss_cleared(&self) -> bool {
        self.boss_total > 0 && self.boss_rush >= self.boss_total
    }

    fn boss_text(&self) -> String {
        if self.boss_cleared() {
            t("challenge.cleared").into()
        } else {
            format!("{} / {}", self.boss_rush, self.boss_total)
        }
    }
}

/// `04:12.36`: a run time in minutes, seconds and hundredths.
pub fn run_time(frames: u32) -> String {
    let cs = u64::from(frames) * 100 / 60;
    format!("{:02}:{:02}.{:02}", cs / 6000, (cs / 100) % 60, cs % 100)
}

fn wins_text(n: u32) -> String {
    crate::lang::tn(n as usize, "common.win", "common.wins")
}

/// A run in progress: who plays, how far they got.
#[derive(Clone, Debug)]
pub struct Run {
    pub mode: Mode,
    pub p1: PathBuf,
    /// P1's cache manifest id (the profile key) and display name.
    pub p1_id: String,
    pub p1_name: String,
    /// Fights won so far.
    pub wins: u32,
    /// Boss Rush: the bosses' manifest ids in fight order.
    pub bosses: Vec<String>,
    /// Survival: P1's life for the next fight (`None` = full).
    pub life: Option<i32>,
    /// Survival: the character sheet (`None`: the option is off).
    pub rpg: Option<rugen_sim::perks::Rpg>,
    /// Time Attack: frames of fighting so far (every round, intros and
    /// KOs included; the pause menu and the screens between fights not).
    pub frames: u32,
    /// The run ended: `Some(true)` cleared, `Some(false)` lost.
    pub over: Option<bool>,
    /// The ended run beat the fighter's best.
    pub new_best: bool,
    /// The arcade ladders: who and where it fought already (ids, stages).
    foes: Vec<String>,
    walked: Vec<PathBuf>,
    /// The fight on now: the opponent's id and the stage.
    now: Option<(String, Option<PathBuf>)>,
    /// A 3D arena's ladder: the last fight was lost (it is fought again),
    /// and how often that was.
    lost: bool,
    pub continues: u32,
    /// What P1 took to it ([`crate::buildscreen`]).
    pub builds: Option<[Option<rugen_sim::skills::Build>; 2]>,
    /// Survival's opponent dice.
    seed: u32,
    /// Roster index of the last opponent (Survival avoids a repeat).
    last_foe: Option<usize>,
    /// Tournament: the cup (its fights are the run's).
    pub bracket: Option<crate::tournament::Bracket>,
    /// Tournament: the matches the last fight's round settled, as the
    /// fighters' ids (a, b, winner).
    pub last_round: Vec<(String, String, String)>,
    /// Tournament: the other matches of that round, and the podium, as shown
    /// on the result screen (set by [`Run::note_names`]).
    pub others_text: String,
    pub podium_text: String,
    /// Tournament: the fight on now is a watched CPU match (is the
    /// third-place match, its index in the round); its side 0 is `a`.
    pub watching: Option<(bool, usize)>,
    /// Tournament: the last fight was a watched CPU match (no P1 stats).
    pub watched: bool,
    /// Tournament: rounds a fight takes.
    pub cup_wins: u8,
    /// Tournament: the setup the cup was started with.
    pub cup: crate::config::TournamentCfg,
    /// Tournament: fighters the catalogue brought to fill the cup.
    pub fillers: usize,
    /// Tournament by teams: each entrant's fighters (ids, leader first; the
    /// bracket's entrant ids are the leaders). Empty for single fighters.
    pub cup_teams: Vec<Vec<String>>,
    /// Tournament: TAG / TURNS teams, or single fighters.
    pub team_mode: rugen_sim::team::TeamMode,
    /// Tournament by teams: P1's partners (defs or pending paths).
    pub p1_partners: Vec<PathBuf>,
    /// P1's support fighter, the whole run's (a def or a pending path).
    pub p1_support: Option<PathBuf>,
    /// The colours chosen for P1's fighters (0: none), worn all the run.
    pub p1_colours: [u8; rugen_sim::team::MAX_MEMBERS],
    /// Tournament: the cup's stages (empty: any), and their ids.
    pub cup_stages: Vec<PathBuf>,
    pub cup_stage_ids: Vec<String>,
    /// A cup with a boss after the final: the boss's id.
    pub boss: Option<String>,
    /// The boss fight is on now.
    pub boss_fighting: bool,
    /// The boss was beaten (`Some(false)`: the boss took the title).
    pub boss_done: Option<bool>,
    /// Tournament: the round of P1's last fight (the cup screen reveals it).
    pub reveal_round: usize,
    /// Tournament: the stage picked on the select, for the first fight.
    pub first_stage: Option<PathBuf>,
}

impl Run {
    /// A fight's rules with P1 in the colours chosen for the run.
    pub fn dressed(&self) -> crate::play::SimRules {
        crate::play::SimRules {
            picked: (self.p1_colours != [0; 4]).then_some([self.p1_colours, [0; 4]]),
            free: self.mode.floor() == Some(Mode::Free),
            brawl: self.mode.floor() == Some(Mode::Brawl),
            builds: self.builds,
            ..Default::default()
        }
    }

    pub fn new(mode: Mode, p1: PathBuf, p1_id: String, p1_name: String, seed: u32) -> Self {
        Self {
            mode,
            p1,
            p1_id,
            p1_name,
            wins: 0,
            bosses: Vec::new(),
            life: None,
            frames: 0,
            over: None,
            new_best: false,
            foes: Vec::new(),
            walked: Vec::new(),
            now: None,
            lost: false,
            continues: 0,
            builds: None,
            seed: seed | 1,
            last_foe: None,
            rpg: None,
            bracket: None,
            last_round: Vec::new(),
            others_text: String::new(),
            podium_text: String::new(),
            watching: None,
            watched: false,
            cup_wins: 2,
            cup: Default::default(),
            fillers: 0,
            cup_teams: Vec::new(),
            team_mode: rugen_sim::team::TeamMode::Single,
            p1_partners: Vec::new(),
            p1_support: None,
            p1_colours: Default::default(),
            cup_stages: Vec::new(),
            cup_stage_ids: Vec::new(),
            boss: None,
            boss_fighting: false,
            boss_done: None,
            reveal_round: 0,
            first_stage: None,
        }
    }

    /// Tournament: the run is over once the cup is (P1's place is final).
    pub fn cup_update(&mut self) {
        if let Some(b) = self.bracket.as_ref()
            && b.finished()
        {
            let champion = b.champion() == Some(0);
            // a boss cup: the title waits for the boss fight
            if champion && self.boss.is_some() {
                if let Some(won) = self.boss_done {
                    self.over = Some(won);
                }
                return;
            }
            self.over = Some(champion);
        }
    }

    /// P1 won the bracket of a boss cup: the boss is next.
    pub fn boss_next(&self) -> bool {
        self.boss.is_some()
            && self.boss_done.is_none()
            && self
                .bracket
                .as_ref()
                .is_some_and(|b| b.finished() && b.champion() == Some(0))
    }

    /// Tournament SKIP: the dice settle the CPU matches left (see
    /// [`crate::tournament::Bracket::settle_quick`]).
    pub fn cup_skip(&mut self) {
        if let Some(b) = self.bracket.as_mut() {
            b.settle_quick();
        }
        self.cup_update();
    }

    /// Turn the cup's ids into the result screen's text, with each
    /// fighter's name from `name`.
    pub fn note_names(&mut self, name: &dyn Fn(&str) -> String) {
        let Some(b) = self.bracket.as_ref() else {
            return;
        };
        let p1 = b.entrants[0].id.clone();
        // P1's own match is in the rows already (its wins): the others are the dice's
        self.others_text = self
            .last_round
            .iter()
            .filter(|(a, c, _)| *a != p1 && *c != p1)
            .map(|(a, c, w)| format!("{} × {} → {}", name(a), name(c), name(w)))
            .collect::<Vec<_>>()
            .join("  ·  ");
        let mut podium: Vec<String> = b
            .podium()
            .iter()
            .filter_map(|e| Some(name(&b.entrants[(*e)?].id)))
            .collect();
        // the boss took the title: first, the others one place down
        if self.boss_done == Some(false)
            && let Some(boss) = &self.boss
        {
            podium.insert(0, name(boss));
            podium.truncate(4);
        }
        self.podium_text = podium
            .iter()
            .enumerate()
            .map(|(i, n)| format!("{}º {n}", i + 1))
            .collect::<Vec<_>>()
            .join("  ·  ");
    }

    /// Fights in a full run (`None`: Survival never ends on its own).
    pub fn length(&self) -> Option<u32> {
        match self.mode {
            Mode::Survival => None,
            Mode::BossRush => Some(self.bosses.len() as u32),
            Mode::Tournament => self.bracket.as_ref().map(|b| b.total_rounds() as u32),
            _ => Some(LADDER),
        }
    }

    /// The rules of the next fight.
    pub fn rules(&self) -> Option<RunRules> {
        match self.mode {
            Mode::Survival => Some(RunRules {
                match_wins: 1,
                p1_life: self.life,
                rpg: self.rpg,
            }),
            // the cup's rounds to win a fight
            Mode::Tournament => Some(RunRules {
                match_wins: self.cup_match_wins(),
                p1_life: None,
                rpg: None,
            }),
            _ => None,
        }
    }

    /// Rounds the cup's next fight takes: the final's own, when the setup
    /// gave it some (a boss after it is a final too).
    fn cup_match_wins(&self) -> u8 {
        let last = self.bracket.as_ref().is_some_and(|b| {
            let third = match (b.player_opponent(), b.cpu_next()) {
                (Some(_), _) => b.in_third_place(),
                (None, next) => next.is_some_and(|n| n.0),
            };
            b.finished() || b.at_final(third)
        });
        match self.cup.final_wins {
            n @ 1.. if last => n.min(9) as u8,
            _ => self.cup_wins.max(1),
        }
    }

    fn rand(&mut self, n: usize) -> usize {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        if n == 0 { 0 } else { self.seed as usize % n }
    }

    /// An opponent fought already: not drawn again while there are others.
    pub fn met(&mut self, id: &str) {
        self.foes.push(id.to_ascii_lowercase());
    }

    /// The fight about to begin.
    pub fn keep_fight(&mut self, setup: &crate::play::FightSetup) {
        self.now = Some((setup.ids[1].clone(), setup.stage.clone()));
        if let Some(s) = &setup.stage
            && self.walked.last() != Some(s)
        {
            self.walked.push(s.clone());
        }
    }

    /// The fight to go through again: the opponent's id and the stage.
    pub fn again(&self) -> Option<(String, Option<PathBuf>)> {
        self.now.clone().filter(|_| self.lost)
    }

    /// The arcade ladders' next opponent, an index into `ids`: nobody twice
    /// before everybody was fought, and P1's own fighter only when alone.
    pub fn draw_foe(&mut self, ids: &[String]) -> usize {
        let me = self.p1_id.to_ascii_lowercase();
        let ids: Vec<String> = ids.iter().map(|i| i.to_ascii_lowercase()).collect();
        let others: Vec<usize> = (0..ids.len()).filter(|&i| ids[i] != me).collect();
        let foes = std::mem::take(&mut self.foes);
        let (k, foes) = self.draw(&others, foes, |i, seen| ids[i] == *seen);
        self.foes = foes;
        let k = k.unwrap_or(0);
        if let Some(id) = ids.get(k) {
            self.foes.push(id.clone());
        }
        k
    }

    /// The next stage of a 3D arena's ladder: none twice before all were.
    pub fn draw_stage(&mut self, stages: &[PathBuf]) -> Option<PathBuf> {
        let all: Vec<usize> = (0..stages.len()).collect();
        let walked = std::mem::take(&mut self.walked);
        let (k, walked) = self.draw(&all, walked, |i, seen| stages[i] == *seen);
        self.walked = walked;
        stages.get(k?).cloned()
    }

    /// One of `from` that is not among the `seen`; once all are, they start
    /// over, and only the last one is left out.
    fn draw<T>(
        &mut self,
        from: &[usize],
        mut seen: Vec<T>,
        is: impl Fn(usize, &T) -> bool,
    ) -> (Option<usize>, Vec<T>) {
        let new = |seen: &[T]| -> Vec<usize> {
            let new = |i: &&usize| !seen.iter().any(|s| is(**i, s));
            from.iter().filter(new).copied().collect()
        };
        let mut left = new(&seen);
        if left.is_empty() {
            seen.drain(..seen.len().saturating_sub(1));
            left = new(&seen);
        }
        if left.is_empty() {
            left = from.to_vec();
        }
        let k = self.rand(left.len());
        (left.get(k).copied(), seen)
    }

    /// The computer's level in the next fight, `own` being the options': a
    /// 3D arena's ladder gets harder from its fourth fight on.
    pub fn level(&self, own: i32) -> i32 {
        if self.mode.floor().is_none() || own <= 0 {
            return own;
        }
        (own + self.wins.saturating_sub(2) as i32).min(8.max(own))
    }

    /// Roster index (of `n` fighters) of the next opponent after a win:
    /// Time Attack's fixed walk, or a random one in Survival (never
    /// the same twice in a row when there is a choice).
    /// Boss Rush reads [`Run::next_boss`] instead.
    pub fn next_foe(&mut self, n: usize) -> usize {
        if n == 0 {
            return 0;
        }
        let k = if self.mode == Mode::Survival {
            let mut k = self.rand(n);
            if n > 1 && Some(k) == self.last_foe {
                k = (k + 1 + self.rand(n - 1)) % n;
            }
            k
        } else {
            (self.wins.saturating_sub(1) as usize * 7 + 3) % n
        };
        self.last_foe = Some(k);
        k
    }

    /// Survival: remember the first opponent (the fighter select's pick).
    pub fn first_foe(&mut self, index: Option<usize>) {
        self.last_foe = index;
    }

    /// Boss Rush: the next boss's manifest id.
    pub fn next_boss(&self) -> Option<&str> {
        self.bosses.get(self.wins as usize).map(String::as_str)
    }

    /// Stage index (of `n`) for the next fight.
    pub fn next_stage(&self, n: usize) -> usize {
        self.wins.saturating_sub(1) as usize % n.max(1)
    }

    /// One frame of fighting (Time Attack's clock).
    pub fn tick(&mut self) {
        if self.mode == Mode::TimeAttack && self.over.is_none() {
            self.frames = self.frames.saturating_add(1);
        }
    }

    /// A fight ended: P1 `won` with `life` of `life_max` left. Survival
    /// heals a little; the run ends on a loss or after its last fight.
    /// True while the run goes on.
    pub fn finish(&mut self, won: bool, life: i32, life_max: i32) -> bool {
        if self.over.is_some() {
            return false;
        }
        if self.mode == Mode::Tournament {
            // the cup settles the other matches; the run ends when P1 is out
            // or the cup is over
            let Some(b) = self.bracket.as_mut() else {
                self.over = Some(false);
                return false;
            };
            let round = b.round;
            // the boss fight: it decides the title
            if std::mem::take(&mut self.boss_fighting) {
                self.watched = false;
                self.boss_done = Some(won);
                if won {
                    self.wins += 1;
                }
                self.cup_update();
                return false;
            }
            // a watched CPU match: its side 0 won or lost, P1 is not in it
            self.watched = self.watching.is_some();
            self.reveal_round = round;
            if let Some((third, k)) = self.watching.take() {
                b.report_cpu(third, k, won);
                self.cup_update();
                return self.over.is_none();
            }
            b.report(won);
            self.last_round = b
                .results(round)
                .into_iter()
                .map(|(a, c, w)| {
                    (
                        b.entrants[a].id.clone(),
                        b.entrants[c].id.clone(),
                        b.entrants[w].id.clone(),
                    )
                })
                .collect();
            self.wins = b.wins;
            self.cup_update();
            return self.over.is_none();
        }
        // a 3D arena's ladder goes on with the fight that was lost
        self.lost = !won && self.mode.floor().is_some();
        if self.lost {
            self.continues += 1;
            return true;
        }
        if !won {
            self.over = Some(false);
            return false;
        }
        self.wins += 1;
        if self.mode == Mode::Survival {
            let max = life_max.max(1);
            self.life = Some((life.max(1) + max * SURVIVAL_HEAL / 100).min(max));
        }
        if self.length().is_some_and(|n| self.wins >= n) {
            self.over = Some(true);
            return false;
        }
        true
    }

    /// Write an ended CHALLENGE run into the fighter's record; true when it
    /// beat the best so far (also kept in [`Run::new_best`]).
    pub fn record(&mut self, best: &mut ChallengeBest) -> bool {
        if self.over.is_none() {
            return false;
        }
        let better = match self.mode {
            Mode::Survival => self.wins > best.survival,
            Mode::BossRush => {
                let total = self.bosses.len() as u32;
                // a clear of a longer line beats one of a shorter line
                let now = (self.wins >= total && total > 0, self.wins, total);
                let was = (best.boss_cleared(), best.boss_rush, best.boss_total);
                total > 0 && now > was
            }
            Mode::TimeAttack => {
                self.over == Some(true) && best.time_attack.is_none_or(|t| self.frames < t)
            }
            _ => false,
        };
        if better {
            best.name = self.p1_name.clone();
            if self.mode == Mode::Survival {
                best.survival = self.wins;
            }
            if self.mode == Mode::BossRush {
                best.boss_rush = self.wins;
                best.boss_total = self.bosses.len() as u32;
            }
            if self.mode == Mode::TimeAttack {
                best.time_attack = Some(self.frames);
            }
        }
        self.new_best = better;
        better
    }

    /// The strip over the fight: left and right halves (`None` in Arcade).
    pub fn hud(&self) -> Option<(String, String)> {
        let n = self.length().unwrap_or(0);
        Some(match self.mode {
            Mode::Survival => (
                tf("challenge.wins_n", &[("n", &self.wins)]),
                tf("challenge.life_heal_next", &[("heal", &SURVIVAL_HEAL)]),
            ),
            Mode::BossRush => (
                tf(
                    "challenge.boss_i_of_n",
                    &[("i", &(self.wins + 1).min(n)), ("n", &n)],
                ),
                t("challenge.no_continues").into(),
            ),
            Mode::TimeAttack => (
                tf("challenge.run_time", &[("time", &run_time(self.frames))]),
                tf(
                    "challenge.stage_i_of_n",
                    &[("i", &(self.wins + 1).min(n)), ("n", &n)],
                ),
            ),
            Mode::Tournament => (
                self.stage_label(),
                tf("challenge.wins_n", &[("n", &self.wins)]),
            ),
            m if m.floor().is_some() => (
                tf(
                    "challenge.stage_i_of_n",
                    &[("i", &(self.wins + 1).min(n)), ("n", &n)],
                ),
                tf("special.continues_n", &[("n", &self.continues)]),
            ),
            _ => return None,
        })
    }

    /// The tournament's current stage, as the bracket names it.
    fn stage_label(&self) -> String {
        let Some(b) = self.bracket.as_ref() else {
            return String::new();
        };
        let stage = if b.in_third_place() {
            crate::tournament::Stage::Third
        } else {
            b.stage(b.round.min(b.total_rounds().saturating_sub(1)))
        };
        match stage {
            crate::tournament::Stage::Round(n) => tf("cup.stage_round", &[("n", &n)]),
            crate::tournament::Stage::Quarter => t("cup.stage_quarter").into(),
            crate::tournament::Stage::Semi => t("cup.stage_semi").into(),
            crate::tournament::Stage::Final => t("cup.stage_final").into(),
            crate::tournament::Stage::Third => t("cup.stage_third").into(),
        }
    }

    /// P1's place in the cup, once it is settled.
    fn place_text(&self) -> String {
        let place = self.bracket.as_ref().and_then(|b| b.entrants[0].place);
        // the boss took the title: P1 is second
        let place = place.map(|p| {
            if self.boss_done == Some(false) {
                p + 1
            } else {
                p
            }
        });
        match place {
            Some(1) => t("cup.champion").into(),
            Some(n) => tf("cup.place_n", &[("n", &n)]),
            None => "-".into(),
        }
    }

    /// The result screen's two run rows (after [`Run::finish`] and, for an
    /// ended run, [`Run::record`] against `best`). Empty in Arcade.
    pub fn rows(&self, best: &ChallengeBest) -> Vec<(String, String)> {
        let n = self.length().unwrap_or(0);
        let tag = |s: String| {
            if self.new_best {
                tf("challenge.best_new", &[("best", &s)])
            } else {
                s
            }
        };
        match (self.mode, self.over) {
            (Mode::Survival, None) => vec![
                (t("common.wins").into(), self.wins.to_string()),
                (
                    t("common.next").into(),
                    tf("challenge.life_heal", &[("heal", &SURVIVAL_HEAL)]),
                ),
            ],
            (Mode::Survival, Some(_)) => vec![
                (t("common.wins").into(), self.wins.to_string()),
                (t("challenge.best").into(), tag(wins_text(best.survival))),
            ],
            (Mode::BossRush, None) => vec![
                (t("challenge.bosses").into(), format!("{} / {n}", self.wins)),
                (
                    t("common.next").into(),
                    tf("challenge.boss_n", &[("n", &(self.wins + 1))]),
                ),
            ],
            (Mode::BossRush, Some(cleared)) => vec![
                (
                    t("challenge.bosses").into(),
                    if cleared {
                        t("challenge.cleared").into()
                    } else {
                        format!("{} / {n}", self.wins)
                    },
                ),
                (t("challenge.best").into(), tag(best.boss_text())),
            ],
            (Mode::TimeAttack, None) => vec![
                (t("challenge.run").into(), run_time(self.frames)),
                (t("stages.stage").into(), format!("{} / {n}", self.wins)),
            ],
            (Mode::TimeAttack, Some(cleared)) => vec![
                (
                    t("challenge.run").into(),
                    if cleared {
                        run_time(self.frames)
                    } else {
                        tf(
                            "challenge.out_at_i_of_n",
                            &[("i", &(self.wins + 1)), ("n", &n)],
                        )
                    },
                ),
                (
                    t("challenge.best").into(),
                    tag(best
                        .time_attack
                        .map_or(t("challenge.none_yet").into(), run_time)),
                ),
            ],
            (Mode::Tournament, None) => {
                // the stage alone: label and value do not fit one row
                let mut v = vec![
                    (self.stage_label(), String::new()),
                    (t("common.wins").into(), self.wins.to_string()),
                ];
                if !self.others_text.is_empty() {
                    v.push((t("cup.others").into(), self.others_text.clone()));
                }
                v
            }
            (Mode::Tournament, Some(_)) => {
                let mut v = vec![
                    (t("cup.place").into(), self.place_text()),
                    (t("common.wins").into(), self.wins.to_string()),
                ];
                if !self.podium_text.is_empty() {
                    v.push((t("cup.podium").into(), self.podium_text.clone()));
                }
                v
            }
            (m, _) if m.floor().is_some() => vec![
                (t("common.wins").into(), format!("{} / {n}", self.wins)),
                (t("special.continues").into(), self.continues.to_string()),
            ],
            _ => Vec::new(),
        }
    }
}

/// A fighter the Boss Rush line can take.
#[derive(Clone, Debug)]
pub struct Candidate {
    /// Cache manifest id.
    pub id: String,
    /// Names select.def may use for it (folder / archive / def stem).
    pub names: Vec<String>,
    /// Balance verdict strength (`FairnessProfile::power_score`).
    pub power: f32,
}

/// The `boss = 1` characters of a select.def's `[Characters]`, as written
/// (`kfm`, `suave.zip/newsuave.def`, `kfm/alt-kfm.def`), in file order.
pub fn select_def_bosses(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_chars = false;
    for line in text.lines() {
        let line = line.split(';').next().unwrap_or("").trim();
        if line.starts_with('[') {
            in_chars = line.eq_ignore_ascii_case("[characters]");
            continue;
        }
        if !in_chars || line.is_empty() {
            continue;
        }
        let mut parts = line.split(',').map(str::trim);
        let Some(name) = parts.next().filter(|n| !n.is_empty()) else {
            continue;
        };
        let boss = parts.any(|p| {
            p.split_once('=').is_some_and(|(k, v)| {
                k.trim().eq_ignore_ascii_case("boss")
                    && v.trim().parse::<i32>().is_ok_and(|v| v != 0)
            })
        });
        if boss {
            out.push(name.to_string());
        }
    }
    out
}

/// The names a select.def entry can match: the folder or archive stem and
/// the def stem (`suave.zip/newsuave.def` → `suave`, `newsuave`).
fn entry_names(entry: &str) -> Vec<String> {
    let entry = entry.replace('\\', "/");
    let stem = |s: &str| {
        let s = s.rsplit('/').next().unwrap_or(s);
        match s.rsplit_once('.') {
            Some((a, _)) if !a.is_empty() => a.to_string(),
            _ => s.to_string(),
        }
    };
    let mut out = Vec::new();
    if let Some(first) = entry.split('/').next() {
        out.push(stem(first));
    }
    out.push(stem(&entry));
    out.dedup();
    out
}

/// The Boss Rush line: the flagged characters found in the roster, in
/// select.def order; with none, the [`BOSS_FALLBACK`] strongest fighters,
/// weakest first (the strongest is the last fight). The flag says whether
/// the line came from select.def.
pub fn boss_line(candidates: &[Candidate], flagged: &[String]) -> (Vec<String>, bool) {
    let mut out: Vec<String> = Vec::new();
    for f in flagged {
        let names = entry_names(f);
        let hit = candidates.iter().find(|c| {
            c.names
                .iter()
                .any(|n| names.iter().any(|m| m.eq_ignore_ascii_case(n)))
        });
        if let Some(c) = hit
            && !out.contains(&c.id)
        {
            out.push(c.id.clone());
        }
    }
    if !out.is_empty() {
        return (out, true);
    }
    let mut by_power: Vec<&Candidate> = candidates.iter().collect();
    by_power.sort_by(|a, b| {
        b.power
            .total_cmp(&a.power)
            .then_with(|| a.id.to_lowercase().cmp(&b.id.to_lowercase()))
    });
    by_power.truncate(BOSS_FALLBACK);
    by_power.reverse();
    (by_power.into_iter().map(|c| c.id.clone()).collect(), false)
}

/// The select.def a player can flag bosses in: `select.def` in the game
/// root, else `data/select.def`.
pub fn select_def(root: &Path) -> Option<PathBuf> {
    [
        root.join("select.def"),
        root.join("data").join("select.def"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

/// Boss Rush line for the installed roster (manifest ids), and whether the
/// bosses came from select.def.
pub fn bosses(lib: &rugen_content::Library) -> (Vec<String>, bool) {
    let flagged = select_def(&lib.root)
        .and_then(|p| std::fs::read(p).ok())
        .map(|b| select_def_bosses(&String::from_utf8_lossy(&b)))
        .unwrap_or_default();
    let all = crate::panel::chars(lib);
    // (the player's own select.def, else the ones the owner marked)
    let flagged = if flagged.is_empty() {
        let p = crate::panel::get();
        let boss = |e: &&rugen_content::Entry| p.fighter(&e.id).is_some_and(|f| f.boss);
        all.iter().filter(boss).map(|e| e.id.clone()).collect()
    } else {
        flagged
    };
    let mut cands = Vec::new();
    for e in all {
        let Some((_, m)) = crate::prepare::ready_char(lib, &e) else {
            continue;
        };
        if m.verify.as_ref().is_some_and(|v| v.is_broken()) {
            continue;
        }
        let mut names = vec![e.id.clone()];
        if let Some(s) = e.source.file_stem() {
            names.push(s.to_string_lossy().to_string());
        }
        if let Some(s) = Path::new(&m.def.replace('\\', "/")).file_stem() {
            names.push(s.to_string_lossy().to_string());
        }
        cands.push(Candidate {
            id: m.id.clone(),
            names,
            power: m.profile.as_ref().map_or(0.0, |p| p.power_score),
        });
    }
    boss_line(&cands, &flagged)
}

/// Stages a ladder (Arcade, CHALLENGE runs) fights on: every installed stage except the
/// `[Arena]` ones (stocks and blast zones belong to ARENA) and the 3D ones
/// (they have their own modes), else whatever
/// there is.
pub fn fight_stages(lib: &rugen_content::Library) -> Vec<PathBuf> {
    let all: Vec<PathBuf> = lib
        .stages()
        .iter()
        .filter_map(|e| crate::prepare::ready_stage(lib, e).map(|(d, m)| m.def_path(&d)))
        .collect();
    let plain: Vec<PathBuf> = all
        .iter()
        .filter(|p| {
            rugen_formats::def::Def::open(p).is_ok_and(|d| {
                let a = rugen_sim::Stage::from_def(&d).arena;
                let solid = d.section("bgdef").and_then(|s| s.raw("model"));
                a.stocks <= 0 && a.blastzone.is_none() && solid.is_none_or(|m| m.trim().is_empty())
            })
        })
        .cloned()
        .collect();
    if plain.is_empty() { all } else { plain }
}

/// Stages a 3D arena's ladder (`mode` is the arena) is fought on: those
/// here, else the ones that can still be downloaded (the versus screen
/// waits for the one drawn).
pub fn floor_stages(lib: &rugen_content::Library, mode: Mode) -> Vec<PathBuf> {
    let all = crate::stagesel::load_stages(lib, mode);
    let solid = |s: &&crate::stagesel::StageItem| {
        s.manifest.is_some() && s.is_3d()
            || s.manifest.is_none() && crate::stage3d::known(&s.entry.id).is_some()
    };
    let here: Vec<PathBuf> = all
        .iter()
        .filter(solid)
        .filter_map(crate::stagesel::StageItem::def)
        .collect();
    if !here.is_empty() {
        return here;
    }
    all.iter()
        .filter(solid)
        .map(|s| crate::prepare::pending_path(true, &s.entry.id))
        .collect()
}

/// The CHALLENGE screen's cards (`ui/challenge.toml`): each mode's rules
/// and the best result over every fighter.
pub fn cards(
    records: &std::collections::BTreeMap<String, ChallengeBest>,
    boss_count: usize,
    bosses_flagged: bool,
) -> Value {
    let pick = |f: &dyn Fn(&ChallengeBest) -> Option<(u64, String)>| {
        records
            .values()
            .filter_map(|b| f(b).map(|(k, t)| (k, format!("{t} · {}", b.name.to_uppercase()))))
            .max_by_key(|(k, _)| *k)
            .map(|(_, t)| t)
    };
    let survival =
        pick(&|b| (b.survival > 0).then(|| (u64::from(b.survival), wins_text(b.survival))));
    let boss = pick(&|b| {
        (b.boss_total > 0).then(|| {
            let key = (u64::from(b.boss_cleared()) << 40)
                | (u64::from(b.boss_rush) << 20)
                | u64::from(b.boss_total);
            (key, b.boss_text())
        })
    });
    let time = pick(&|b| {
        b.time_attack
            .map(|t| (u64::MAX - u64::from(t), run_time(t)))
    });
    let none = || t("challenge.no_record_yet").to_string();
    let boss_rule = if bosses_flagged {
        t("challenge.bosses_from_select_def")
    } else {
        t("challenge.the_strongest_fighters")
    };
    json!([
        {
            "id": "survival",
            "title": t("common.survival"),
            "desc": t("challenge.survival_desc"),
            "hud_l": t("challenge.one_round_each"),
            "hud_r": tf("challenge.life_heal_next", &[("heal", &SURVIVAL_HEAL)]),
            "note": t("challenge.the_run_ends_at_the_first_loss"),
            "best": survival.unwrap_or_else(none),
            "action": "mode:survival",
        },
        {
            "id": "bossrush",
            "title": t("common.boss_rush"),
            "desc": t("challenge.boss_rush_desc"),
            "hud_l": crate::lang::tn(boss_count, "challenge.boss", "challenge.bosses"),
            "hud_r": t("challenge.no_continues"),
            "note": boss_rule,
            "best": boss.unwrap_or_else(none),
            "action": "mode:bossrush",
        },
        {
            "id": "timeattack",
            "title": t("common.time_attack"),
            "desc": t("challenge.time_attack_desc"),
            "hud_l": tf("challenge.n_stages", &[("n", &LADDER)]),
            "hud_r": t("challenge.run_timer"),
            "note": t("challenge.a_loss_ends_the_run_without_a_time"),
            "best": time.unwrap_or_else(none),
            "action": "mode:timeattack",
        },
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tournament_run_ends_when_p1_is_out_or_the_cup_is_over() {
        let ids: Vec<String> = (0..8).map(|i| format!("f{i}")).collect();
        let mut r = run(Mode::Tournament);
        r.bracket = crate::tournament::Bracket::new(&ids, 8, true, 7).map(|b| b.with_wins(1));
        // the first fight: a win goes on, the run is not over
        assert!(r.finish(true, 1000, 1000));
        assert_eq!(r.wins, 1);
        assert!(r.over.is_none());
        // a semi-final loss: the run goes on to the third-place match
        assert!(r.finish(false, 0, 1000));
        assert!(r.over.is_none());
        // losing that too ends the run
        assert!(!r.finish(false, 0, 1000));
        assert_eq!(r.over, Some(false));
        assert_eq!(r.rows(&ChallengeBest::default()).len(), 2);
    }

    #[test]
    fn tournament_run_winning_every_fight_is_champion() {
        let ids: Vec<String> = (0..8).map(|i| format!("f{i}")).collect();
        let mut r = run(Mode::Tournament);
        r.bracket = crate::tournament::Bracket::new(&ids, 8, true, 7).map(|b| b.with_wins(1));
        let mut guard = 0;
        while r.over.is_none() && guard < 10 {
            r.finish(true, 1000, 1000);
            guard += 1;
        }
        assert_eq!(r.over, Some(true));
        assert_eq!(r.wins, 3);
        assert_eq!(r.length(), Some(3));
    }

    fn run(mode: Mode) -> Run {
        Run::new(mode, "p1.def".into(), "naruto".into(), "Naruto".into(), 7)
    }

    /// Arcade and the CHALLENGE runs never land on an `[Arena]` stage;
    /// the free modes still may.
    #[test]
    fn ladders_avoid_arena_stages() {
        for m in [
            Mode::Arcade,
            Mode::FreeArcade,
            Mode::BrawlArcade,
            Mode::Survival,
            Mode::BossRush,
            Mode::TimeAttack,
        ] {
            assert!(m.avoids_arenas(), "{m:?}");
        }
        for m in [Mode::Versus, Mode::Arena, Mode::Training, Mode::Watch] {
            assert!(!m.avoids_arenas(), "{m:?}");
        }
    }

    #[test]
    fn run_time_reads_minutes_seconds_hundredths() {
        assert_eq!(run_time(0), "00:00.00");
        assert_eq!(run_time(60), "00:01.00");
        assert_eq!(run_time(90), "00:01.50");
        assert_eq!(run_time(60 * 252 + 22), "04:12.36");
    }

    /// Survival: one round a fight, life carried over plus 15 %, endless
    /// until a loss; the first loss ends it with the wins counted.
    #[test]
    fn survival_carries_life_and_ends_on_a_loss() {
        let mut r = run(Mode::Survival);
        assert_eq!(
            r.rules(),
            Some(RunRules {
                match_wins: 1,
                p1_life: None,
                rpg: None
            })
        );
        assert!(r.finish(true, 400, 1000));
        assert_eq!(r.life, Some(550));
        assert!(r.finish(true, 950, 1000));
        assert_eq!(r.life, Some(1000), "never above full");
        assert_eq!(r.rules().unwrap().p1_life, Some(1000));
        for _ in 0..30 {
            assert!(r.finish(true, 500, 1000), "no end while winning");
        }
        assert!(!r.finish(false, 0, 1000));
        assert_eq!(r.over, Some(false));
        assert_eq!(r.wins, 32);
        assert_eq!(r.hud().unwrap().0, "WINS 32");
    }

    #[test]
    fn survival_never_meets_the_same_opponent_twice_in_a_row() {
        let mut r = run(Mode::Survival);
        r.first_foe(Some(2));
        let mut last = 2;
        for _ in 0..200 {
            let k = r.next_foe(3);
            assert!(k < 3);
            assert_ne!(k, last);
            last = k;
        }
        assert_eq!(r.next_foe(1), 0, "a single fighter fights itself");
    }

    /// Time Attack: the arcade ladder's six fights, a clock that only runs
    /// while the run does, a record only for a clear.
    #[test]
    fn time_attack_clears_the_ladder_against_the_clock() {
        let mut r = run(Mode::TimeAttack);
        assert_eq!(r.rules(), None, "normal rounds");
        for _ in 0..5 {
            for _ in 0..600 {
                r.tick();
            }
            assert!(r.finish(true, 10, 1000));
        }
        assert_eq!(r.hud().unwrap().1, "STAGE 6 / 6");
        r.tick();
        assert!(!r.finish(true, 10, 1000));
        assert_eq!(r.over, Some(true));
        r.tick();
        assert_eq!(r.frames, 3001, "the clock stops with the run");
        let mut best = ChallengeBest::default();
        assert!(r.record(&mut best));
        assert_eq!(best.time_attack, Some(3001));
        assert_eq!(best.name, "Naruto");
        let mut slower = run(Mode::TimeAttack);
        slower.frames = 4000;
        slower.over = Some(true);
        assert!(!slower.record(&mut best));
        assert_eq!(best.time_attack, Some(3001));
        let mut lost = run(Mode::TimeAttack);
        lost.frames = 10;
        lost.finish(false, 0, 1000);
        assert!(!lost.record(&mut best), "a lost run sets no time");
        assert_eq!(lost.rows(&best)[0].1, "OUT AT 1 / 6");
    }

    #[test]
    fn time_attack_walks_the_roster_as_it_always_did() {
        let mut r = run(Mode::TimeAttack);
        r.finish(true, 1, 1000);
        assert_eq!(r.next_foe(10), 3);
        assert_eq!(r.next_stage(4), 0);
        r.finish(true, 1, 1000);
        assert_eq!(r.next_foe(10), 0);
        assert_eq!(r.next_stage(4), 1);
        assert_eq!(run(Mode::Arcade).hud(), None, "no strip in arcade");
    }

    #[test]
    fn arcade_opponents_are_drawn_without_repeats() {
        let ids: Vec<String> = ["Naruto", "a", "b", "c", "d", "e", "f"]
            .map(String::from)
            .to_vec();
        let mut lines = std::collections::HashSet::new();
        for seed in 1..40u32 {
            let mut r = run(Mode::Arcade);
            r.seed = seed.wrapping_mul(2_654_435_761) | 1;
            r.met("C");
            let line: Vec<usize> = (0..5).map(|_| r.draw_foe(&ids)).collect();
            let mut each = line.clone();
            each.sort_unstable();
            assert_eq!(each, [1, 2, 4, 5, 6], "all but P1 and the first one");
            // everybody was fought: from the start, never twice in a row
            assert_ne!(r.draw_foe(&ids), line[4]);
            lines.insert(line);
        }
        assert!(lines.len() > 20, "another order each time: {}", lines.len());
        let mut r = run(Mode::Arcade);
        assert_eq!(r.draw_foe(&ids[..1]), 0, "a single fighter fights itself");
        assert_eq!([0, 0].map(|_| r.draw_foe(&ids[..2])), [1, 1]);
        assert_eq!(r.draw_foe(&[]), 0);
    }

    #[test]
    fn an_arenas_ladder_goes_on_after_a_loss_and_gets_harder() {
        for (mode, floor) in [
            (Mode::FreeArcade, [true, false]),
            (Mode::BrawlArcade, [false, true]),
        ] {
            let mut r = run(mode);
            let sim = r.dressed();
            assert_eq!([sim.free, sim.brawl], floor);
            assert!(mode.is_ladder() && mode.is_arcade() && !mode.is_challenge());
            let stages: Vec<PathBuf> = (0..4).map(|i| format!("{i}.def").into()).collect();
            // (a stage is walked once its fight is about to begin)
            for _ in 0..4 {
                let s = r.draw_stage(&stages).unwrap();
                assert!(!r.walked.contains(&s));
                r.walked.push(s);
            }
            let next = r.draw_stage(&stages);
            assert!(next.is_some() && next.as_ref() != r.walked.last());
            assert!(r.draw_stage(&[]).is_none());

            r.now = Some(("b".into(), Some("2.def".into())));
            assert!(r.again().is_none());
            assert!(r.finish(false, 0, 1000) && r.over.is_none());
            assert_eq!(r.again(), Some(("b".into(), Some("2.def".into()))));
            assert_eq!((r.wins, r.continues), (0, 1));
            let mut levels = Vec::new();
            for i in 0..LADDER {
                levels.push(r.level(4));
                assert_eq!(r.finish(true, 1, 1000), i + 1 < LADDER);
                assert!(r.again().is_none());
            }
            assert_eq!(levels, [4, 4, 4, 5, 6, 7]);
            assert_eq!((r.level(8), r.level(0)), (8, 0));
            assert_eq!(r.over, Some(true));
            assert_eq!(r.rows(&ChallengeBest::default())[0].1, "6 / 6");
        }
        assert_eq!(run(Mode::Arcade).level(4), 4);
    }

    #[test]
    fn boss_rush_records_the_furthest_run() {
        let mut r = run(Mode::BossRush);
        r.bosses = vec!["a".into(), "b".into(), "c".into()];
        assert!(r.finish(true, 1, 1000));
        assert_eq!(r.next_boss(), Some("b"));
        assert_eq!(r.hud().unwrap().0, "BOSS 2 / 3");
        assert!(!r.finish(false, 0, 1000));
        let mut best = ChallengeBest::default();
        assert!(r.record(&mut best));
        assert_eq!((best.boss_rush, best.boss_total), (1, 3));
        let mut clear = run(Mode::BossRush);
        clear.bosses = vec!["a".into(), "b".into()];
        clear.finish(true, 1, 1000);
        assert!(!clear.finish(true, 1, 1000));
        assert_eq!(clear.over, Some(true));
        assert!(clear.record(&mut best), "a clear beats a deeper loss");
        assert_eq!(best.boss_text(), "CLEARED");
        assert_eq!(clear.rows(&best)[1].1, "CLEARED · NEW");
    }

    #[test]
    fn select_def_marks_bosses() {
        let text = "[Options]\nboss = 1\n[Characters]\nkfm, stages/kfm.def\n\
                    suave.zip/newsuave.def, stages/x.def, boss=1 ; the boss\n\
                    ; goku, boss=1\nRyu, order=3, Boss = 1\nrandomselect\n[ExtraStages]\nboss=1\n";
        assert_eq!(
            select_def_bosses(text),
            vec!["suave.zip/newsuave.def", "Ryu"]
        );
        assert_eq!(
            entry_names("suave.zip/newsuave.def"),
            vec!["suave", "newsuave"]
        );
        assert_eq!(entry_names("kfm"), vec!["kfm"]);
    }

    #[test]
    fn boss_line_uses_flags_else_the_strongest() {
        let c = |id: &str, power: f32| Candidate {
            id: id.into(),
            names: vec![id.into()],
            power,
        };
        let roster = vec![
            c("kfm", 100.0),
            c("goku", 180.0),
            c("naruto", 150.0),
            c("sasuke", 160.0),
            c("ryu", 120.0),
            c("weak", 50.0),
        ];
        let flagged = ["Goku".into(), "missing".into(), "kfm/kfm.def".into()];
        assert_eq!(
            boss_line(&roster, &flagged),
            (vec!["goku".to_string(), "kfm".to_string()], true)
        );
        let (line, from_def) = boss_line(&roster, &["missing".into()]);
        assert!(!from_def, "no flagged fighter installed: the strongest");
        assert_eq!(
            line,
            vec!["kfm", "ryu", "naruto", "sasuke", "goku"],
            "the five strongest, weakest first"
        );
        assert_eq!(boss_line(&roster[..2], &[]).0, vec!["kfm", "goku"]);
    }

    /// Old profiles have no `challenge` records; the screen says so.
    #[test]
    fn cards_show_the_best_over_every_fighter() {
        let old: crate::uiscreen::Profile =
            serde_json::from_str(r#"{"name":"P","wins":3}"#).unwrap();
        assert!(old.challenge.is_empty());
        let empty = cards(&old.challenge, 5, false);
        assert_eq!(empty[0]["best"], "NO RECORD YET");
        assert_eq!(empty[1]["hud_l"], "5 BOSSES");
        assert_eq!(empty[1]["note"], "THE STRONGEST FIGHTERS");
        // records as profile.json holds them
        let rec = |v: Value| serde_json::from_value::<ChallengeBest>(v).unwrap();
        let mut recs = std::collections::BTreeMap::new();
        recs.insert(
            "a".to_string(),
            rec(json!({ "name": "Naruto", "survival": 23, "time_attack": 60 * 400 })),
        );
        recs.insert(
            "b".to_string(),
            rec(json!({
                "name": "Sasuke",
                "survival": 4,
                "boss_rush": 5,
                "boss_total": 5,
                "time_attack": 60 * 408 + 6,
            })),
        );
        let v = cards(&recs, 5, true);
        assert_eq!(v[0]["best"], "23 WINS · NARUTO");
        assert_eq!(v[1]["best"], "CLEARED · SASUKE");
        assert_eq!(v[2]["best"], "06:40.00 · NARUTO");
        assert_eq!(v[1]["note"], "BOSSES FROM SELECT.DEF");
    }
}
