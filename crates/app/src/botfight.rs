//! A fight against a bot of an online bracket: fought offline on this
//! device while the server keeps the player's place in the room, and its
//! result reported there. Whatever way the fight is left, it is reported:
//! one that was not played out is lost.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rugen_content::{Entry, Library};
use rugen_net::online::{BotPair, OnlineClient, OnlineResult};

use crate::fightrules::FightRules;
use crate::online::room_refused;
use crate::verify::Copies;

/// How often the room hears from us during the fight.
const BEAT: Duration = Duration::from_secs(10);
/// How long the result is tried before the room's page takes it over.
const REPORT_FOR: Duration = Duration::from_secs(60);

/// One pair of one draw of a room's bracket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub room: String,
    pub seed: u32,
    pub round: u8,
    pub index: u8,
}

impl Place {
    pub fn new(room: &str, seed: u32, p: &BotPair) -> Self {
        Self {
            room: room.into(),
            seed,
            round: p.round,
            index: p.index,
        }
    }
}

/// Won by the player, and the rounds [player, bot].
type Score = (bool, [u32; 2]);

/// The fight whose thread is at work, and how the last one ended.
static BUSY: Mutex<Option<Place>> = Mutex::new(None);
static ENDED: Mutex<Option<(Place, Score)>> = Mutex::new(None);

/// This fight is being fought or reported.
pub fn busy(at: &Place) -> bool {
    BUSY.lock().is_ok_and(|b| b.as_ref() == Some(at))
}

/// What to report of a fight the server still waits for: its result, or a
/// loss when this device knows of none (the game was closed).
pub fn verdict(at: &Place) -> Score {
    ENDED
        .lock()
        .ok()
        .and_then(|e| e.as_ref().filter(|(p, _)| p == at).map(|(_, s)| *s))
        .unwrap_or((false, [0, 0]))
}

pub struct BotFight {
    at: Place,
    over: Arc<AtomicBool>,
}

impl BotFight {
    pub fn begin(client: OnlineClient, at: Place) -> Self {
        if let Ok(mut b) = BUSY.lock() {
            *b = Some(at.clone());
        }
        let over = Arc::new(AtomicBool::new(false));
        let (o, p) = (over.clone(), at.clone());
        std::thread::spawn(move || {
            attend(&client, &p, &o);
            if let Ok(mut b) = BUSY.lock()
                && b.as_ref() == Some(&p)
            {
                *b = None;
            }
        });
        Self { at, over }
    }

    pub fn finish(self, won: bool, rounds: [u32; 2]) {
        self.end((won, rounds));
    }

    fn end(&self, score: Score) {
        if self.over.load(Ordering::SeqCst) {
            return;
        }
        if let Ok(mut e) = ENDED.lock() {
            *e = Some((self.at.clone(), score));
        }
        log::info!("bot fight {:?}: {score:?}", self.at);
        self.over.store(true, Ordering::SeqCst);
    }
}

impl Drop for BotFight {
    fn drop(&mut self) {
        self.end((false, [0, 0]));
    }
}

/// Tell the server it began, keep our place while it lasts, then its result.
fn attend(c: &OnlineClient, at: &Place, over: &AtomicBool) {
    let say = |s: Option<Score>| c.bot_fight(&at.room, at.round, at.index, s);
    // answered, or refused for good (the pair is decided, the room is gone)
    let settled = |r: OnlineResult<()>| match r {
        Ok(()) => true,
        Err(e) => {
            log::warn!("bot fight: {e}");
            room_refused(&e)
        }
    };
    let mut begun = false;
    while !over.load(Ordering::SeqCst) {
        if begun {
            let _ = c.poll_room(&at.room);
        } else {
            begun = settled(say(None));
        }
        let next = Instant::now() + if begun { BEAT } else { Duration::from_secs(2) };
        while Instant::now() < next && !over.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let until = Instant::now() + REPORT_FOR;
    while Instant::now() < until {
        if !begun {
            begun = settled(say(None));
        } else if settled(say(Some(verdict(at)))) {
            return;
        }
        if !begun {
            std::thread::sleep(Duration::from_secs(2));
        }
    }
}

/// FNV-1a: the same bot brings the same fighter to every fight of a draw.
fn hash(seed: u32, n: u64) -> usize {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in seed.to_le_bytes().into_iter().chain(n.to_le_bytes()) {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    (h ^ (h >> 32)) as usize
}

/// The fighters `bot` could bring, the first is the one it does: installed
/// here and ready to fight.
fn fighters(lib: &Library, seed: u32, bot: u64) -> impl Iterator<Item = (Entry, PathBuf)> + '_ {
    let all = lib.chars();
    let from = hash(seed, bot);
    (0..all.len()).filter_map(move |k| {
        let e = &all[(from % all.len() + k) % all.len()];
        if !crate::panel::plays(&e.id) {
            return None;
        }
        let (dir, m) = crate::prepare::ready_char(lib, e)?;
        let broken = m.verify.as_ref().is_some_and(|v| v.is_broken());
        (!broken).then(|| (e.clone(), m.def_path(&dir)))
    })
}

/// The fighter `bot` brings.
pub fn fighter(lib: &Library, seed: u32, bot: u64, catalog_only: bool) -> Option<PathBuf> {
    let mut all = fighters(lib, seed, bot);
    all.find(|(e, _)| !catalog_only || crate::catalog::has_original(lib, e) == Ok(true))
        .map(|(_, def)| def)
}

/// How many of a bot's fighters are tried for one that can play.
const TRIES: usize = 5;

/// Both fighters of a fight on a server with limits: copies that keep to
/// them (`copies` says when), made now if need be (it takes a while), never
/// a fighter that is over them.
pub fn within(
    lib: &Library,
    mine: &str,
    seed: u32,
    bot: u64,
    rules: &FightRules,
) -> Result<[PathBuf; 2], String> {
    let copies = rules.copies();
    let copy = |e: &Entry| -> Result<PathBuf, String> {
        let (dir, m) =
            crate::verify::prepare_online(lib, e, copies).map_err(|x| format!("{}: {x}", e.id))?;
        let kept = match copies {
            Copies::Balanced(limits) => {
                lib.keeps_balance(m.fingerprint.as_deref().unwrap_or_default(), &limits)
            }
            _ if crate::verify::blocked(&m) => Err("over the official limits".into()),
            _ => Ok(()),
        };
        kept.map_err(|x| format!("{}: {x}", e.id))?;
        Ok(m.def_path(&dir))
    };
    let e = lib
        .find_char(mine)
        .ok_or_else(|| format!("{mine}: not installed"))?;
    let me = copy(&e)?;
    let mut why = "no fighter for the bot".to_string();
    for (e, _) in fighters(lib, seed, bot)
        .filter(|(e, _)| !rules.catalog_only() || crate::catalog::has_original(lib, e) == Ok(true))
        .take(TRIES)
    {
        match copy(&e) {
            Ok(foe) => return Ok([me, foe]),
            Err(x) => {
                log::warn!("bot fight: {x}");
                why = x;
            }
        }
    }
    Err(why)
}

/// The stage of a fight: the room's, else one drawn among those that suit it.
pub fn stage(lib: &Library, want: &str, arena: bool, at: &Place) -> Option<PathBuf> {
    let ready =
        |e: &rugen_content::Entry| crate::prepare::ready_stage(lib, e).map(|(d, m)| m.def_path(&d));
    let all = lib.stages();
    if let Some(p) = all
        .iter()
        .find(|e| e.id.eq_ignore_ascii_case(want.trim()))
        .and_then(ready)
        .filter(|p| crate::stagesel::def_is_arena(p) == arena)
    {
        return Some(p);
    }
    let pool: Vec<PathBuf> = if arena {
        all.iter()
            .filter_map(ready)
            .filter(|p| crate::stagesel::def_is_arena(p))
            .collect()
    } else {
        crate::challenge::fight_stages(lib)
    };
    let n = u64::from(at.round) * 100 + u64::from(at.index);
    (!pool.is_empty())
        .then(|| pool[hash(at.seed, n) % pool.len()].clone())
        .or_else(|| lib.default_stage())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sides_are_balanced_copies() {
        let rules = |n: &str| FightRules::new(vec![n.to_string()]);
        let kfm =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference/mugen-1.1b1/chars/kfm");
        if !kfm.join("kfm.def").exists() {
            return;
        }
        let root = std::env::temp_dir().join(format!("rugen-botfight-{}", std::process::id()));
        std::fs::create_dir_all(root.join("chars/kfm")).unwrap();
        for f in std::fs::read_dir(&kfm).unwrap().flatten() {
            if f.path().is_file() {
                std::fs::copy(f.path(), root.join("chars/kfm").join(f.file_name())).unwrap();
            }
        }
        std::fs::create_dir_all(root.join("data")).unwrap();
        let common = "data/common1.cns";
        std::fs::copy(kfm.join("../..").join(common), root.join(common)).unwrap();
        let lib = Library::discover(Some(&root));
        assert_eq!(lib.root, root);
        let copies = within(&lib, "kfm", 7, 1, &rules("balanced")).unwrap();
        let original = fighter(&lib, 7, 1, false).unwrap();
        for c in &copies {
            assert_ne!(c, &original);
            assert!(crate::game::char_card(c).0.ends_with("(EQ)"), "{c:?}");
        }
        assert!(within(&lib, "nobody", 7, 1, &rules("balanced")).is_err());
        // within the official limits already: the original plays there
        let own = within(&lib, "kfm", 7, 1, &rules("official")).unwrap();
        assert!(own.iter().all(|c| c == &original), "{own:?}");
        // no list to look in: nobody is known to be of the catalogue
        assert!(fighter(&lib, 7, 1, true).is_none());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_fight_left_in_the_middle_is_lost() {
        let at = |index| Place {
            room: "BOTX".into(),
            seed: 7,
            round: 0,
            index,
        };
        let fight = |index| BotFight {
            at: at(index),
            over: Arc::new(AtomicBool::new(false)),
        };
        fight(0).finish(true, [2, 1]);
        assert_eq!(verdict(&at(0)), (true, [2, 1]));
        drop(fight(1));
        assert_eq!(verdict(&at(1)), (false, [0, 0]));
        // closed game: nothing is known of it
        assert_eq!(verdict(&at(0)), (false, [0, 0]));
        assert_eq!(hash(1, 2), hash(1, 2));
        assert_ne!(hash(1, 2), hash(2, 2));
    }
}
