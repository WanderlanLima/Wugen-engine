//! A TOURNAMENT in progress on disk (`cup_save.json` in the game folder), so
//! a cup outlives the app: Android may close it in the middle of a 32-cup.
//! It is written whenever the bracket changes and names fighters and stages
//! by id: what is not here any more is looked up again on RESUME. A fight
//! that was on is played again from its start.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::challenge::Run;
use crate::config::TournamentCfg;
use crate::tournament::Bracket;

const FILE: &str = "cup_save.json";
const VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    version: u32,
    /// The rules the cup was started with.
    pub cfg: TournamentCfg,
    pub p1_name: String,
    /// Every entrant's fighters, leader first (P1's team is the first).
    pub teams: Vec<Vec<String>>,
    pub team_mode: String,
    pub support: Option<String>,
    pub colours: [u8; rugen_sim::team::MAX_MEMBERS],
    pub bracket: Bracket,
    pub wins: u32,
    pub fillers: usize,
    pub stages: Vec<String>,
    /// The first fight's stage, picked on the select.
    pub first_stage: Option<String>,
    pub boss: Option<String>,
    pub boss_done: Option<bool>,
    pub reveal_round: usize,
}

impl Saved {
    /// `run`'s cup; `None` when it is not a tournament or it is over. `id`
    /// names a def.
    pub fn of(run: &Run, id: &dyn Fn(&Path) -> Option<String>) -> Option<Self> {
        let bracket = run.bracket.clone().filter(|_| run.over.is_none())?;
        let teams = if run.cup_teams.is_empty() {
            let alone = |e: &crate::tournament::Entrant| vec![e.id.clone()];
            bracket.entrants.iter().map(alone).collect()
        } else {
            run.cup_teams.clone()
        };
        Some(Self {
            version: VERSION,
            cfg: run.cup.clone(),
            p1_name: run.p1_name.clone(),
            teams,
            team_mode: run.team_mode.as_str().into(),
            support: run.p1_support.as_deref().and_then(id),
            colours: run.p1_colours,
            bracket,
            wins: run.wins,
            fillers: run.fillers,
            stages: run.cup_stage_ids.clone(),
            first_stage: run.first_stage.as_deref().and_then(id),
            boss: run.boss.clone(),
            boss_done: run.boss_done,
            reveal_round: run.reveal_round,
        })
    }

    /// Every fighter the cup needs.
    pub fn fighters(&self) -> impl Iterator<Item = &str> {
        let all = self.teams.iter().flatten();
        all.chain(&self.boss)
            .chain(&self.support)
            .map(String::as_str)
    }

    /// The file is a player's to edit: only a bracket that can be played on.
    fn sound(&self) -> bool {
        self.version == VERSION
            && self.bracket.sound()
            && self.teams.len() == self.bracket.entrants.len()
            && self
                .teams
                .iter()
                .all(|t| (1..=rugen_sim::team::MAX_MEMBERS).contains(&t.len()))
    }
}

/// The cup to go on with, if there is one.
pub fn load(root: &Path) -> Option<Saved> {
    let text = std::fs::read_to_string(root.join(FILE)).ok()?;
    match serde_json::from_str::<Saved>(&text) {
        Ok(s) if s.sound() => Some(s),
        Ok(_) => {
            log::warn!("{FILE}: not a cup this version can go on with");
            None
        }
        Err(e) => {
            log::warn!("{FILE}: {e}");
            None
        }
    }
}

/// Written aside and moved over the old one: a kill in between loses nothing.
pub fn store(root: &Path, s: &Saved) {
    let part = root.join(format!("{FILE}.part"));
    let done = serde_json::to_string(s)
        .map_err(std::io::Error::other)
        .and_then(|text| std::fs::write(&part, text))
        .and_then(|()| std::fs::rename(&part, root.join(FILE)));
    if let Err(e) = done {
        log::warn!("{FILE}: {e}");
    }
}

pub fn clear(root: &Path) {
    let _ = std::fs::remove_file(root.join(FILE));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::Mode;

    fn run(n: usize) -> Run {
        let ids: Vec<String> = (0..n).map(|i| format!("f{i}")).collect();
        let mut r = Run::new(
            Mode::Tournament,
            "p1.def".into(),
            "f0".into(),
            "P".into(),
            5,
        );
        let b = Bracket::new(&ids, n, true, 9).unwrap();
        r.bracket = Some(b.with_wins(1).with_defer(true));
        r.cup.round_time = 60;
        r.p1_support = Some("helper".into());
        r
    }

    fn name(p: &Path) -> Option<String> {
        Some(p.to_str()?.into())
    }

    /// A cup goes on where it was: after every fight the file holds the same
    /// bracket, and both play out the same from there.
    #[test]
    fn a_cup_survives_the_app() {
        let root = std::env::temp_dir().join(format!("rugen-cupsave-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        assert!(load(&root).is_none());
        let mut r = run(16);
        for _ in 0..4 {
            store(&root, &Saved::of(&r, &name).unwrap());
            let back = load(&root).unwrap();
            assert_eq!(back.cfg.round_time, 60);
            assert_eq!(back.fighters().count(), 17);
            let mut again = back.bracket.clone();
            let b = r.bracket.as_mut().unwrap();
            assert_eq!(&again, b);
            for x in [b, &mut again] {
                x.report(true);
                x.settle_quick();
            }
            assert_eq!(Some(&again), r.bracket.as_ref(), "the same dice");
        }
        r.cup_update();
        assert_eq!(r.over, Some(true));
        assert!(
            Saved::of(&r, &name).is_none(),
            "over: nothing to go on with"
        );
        clear(&root);
        assert!(load(&root).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_broken_file_is_no_cup() {
        let root = std::env::temp_dir().join(format!("rugen-cupbad-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let good = Saved::of(&run(8), &name).unwrap();
        let text = |s: &Saved| serde_json::to_string(s).unwrap();
        let mut far = good.clone();
        far.bracket.rounds[0][0].a = Some(99);
        let mut short = good.clone();
        short.teams.pop();
        let mut late = good.clone();
        late.bracket.round = 7;
        for bad in ["{", "{}", &text(&far), &text(&short), &text(&late)] {
            std::fs::write(root.join(FILE), bad).unwrap();
            assert!(load(&root).is_none(), "{bad}");
        }
        std::fs::write(root.join(FILE), text(&good)).unwrap();
        assert_eq!(load(&root), Some(good));
        let _ = std::fs::remove_dir_all(&root);
    }
}
