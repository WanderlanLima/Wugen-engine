//! ELEMENTOS NO CHÃO of a fighter's sheet: each of its moves in motion, and
//! what it leaves on an Arena Brawl's ground ([`crate::paint`]). The moves are
//! done and filmed by a thread, with the marks they leave.

use std::sync::mpsc::Sender;

use rugen_sim::CharData;
use rugen_sim::elements::{Choice, Element, Paint};
use rugen_sim::skills::{SLOTS, SPECIALS, Skills, ULTIMATE};

use super::*;
use crate::buildscreen::{EVERY, FILM};
use crate::film::{Camera, Reel};
use crate::paint::{self, CHOICES, Said};
use crate::uiscreen::MemImage;

/// A move, with what is said of its fighter.
type Want = (usize, Paint);

enum News {
    /// The moves, and how each is done.
    Moves(Box<(Skills, [String; SLOTS])>),
    /// What a move leaves when nobody says anything.
    Found(usize, Vec<Element>),
    /// `None`: there is nothing to see.
    Film(Want, Option<(Reel, MemImage)>, Vec<Element>),
    Failed,
}

struct Film {
    of: Want,
    reel: Option<Reel>,
    /// The name of its picture.
    pic: String,
    left: Vec<Element>,
}

pub(super) struct Painting {
    id: String,
    pub name: String,
    /// The thread, once the fighter is on this device.
    news: Option<Receiver<News>>,
    asks: Option<Sender<Want>>,
    skills: Option<Skills>,
    motions: [String; SLOTS],
    found: [Option<Vec<Element>>; SLOTS],
    /// The move on show; `None`: all the fighter does.
    on: Option<usize>,
    asked: Option<Want>,
    film: Option<Film>,
    films: usize,
    /// Ticks since the film began.
    since: usize,
    failed: bool,
}

fn move_name(k: usize) -> String {
    if k == ULTIMATE {
        "ULTIMATE".into()
    } else if k >= SPECIALS {
        format!("SUPER {}", k - SPECIALS + 1)
    } else {
        format!("ESPECIAL {}", k + 1)
    }
}

/// What was left, in words.
fn left_said(all: &[Element]) -> String {
    if all.is_empty() {
        return "NADA".into();
    }
    let word = |e: &Element| match e {
        Element::Fire => "FOGO",
        Element::Ice => "GELO",
        Element::Shock => "ELETRICIDADE",
        Element::Volt => "RAIO AMARELO",
        Element::Laser => "LASER",
    };
    all.iter().map(word).collect::<Vec<_>>().join(" E ")
}

impl Painting {
    fn command(&self, k: usize) -> Option<&str> {
        Some(self.skills.as_ref()?[k].as_ref()?.command.as_str())
    }

    fn has(&self, k: usize) -> bool {
        self.command(k).is_some()
    }

    /// The film that belongs in the window now.
    fn wanted(&self, said: &Said) -> Option<Want> {
        let k = self.on?;
        let mut p = said.paint(self.skills.as_ref()?);
        // (what is said of other moves changes nothing in this one)
        for (n, c) in p.moves.iter_mut().enumerate() {
            if n != k {
                *c = Choice::Auto;
            }
        }
        Some((k, p))
    }

    /// Ask for that film, once.
    fn ask(&mut self, said: &Said) {
        let want = self.wanted(said);
        if want.is_some()
            && want != self.asked
            && let (Some(w), Some(tx)) = (want, &self.asks)
            && tx.send(w).is_ok()
        {
            self.asked = want;
        }
    }

    /// What came in: whether anything did, and a new picture.
    fn heard(&mut self) -> (bool, Option<(String, MemImage)>) {
        let (mut some, mut pic) = (false, None);
        while let Some(rx) = &self.news {
            match rx.try_recv() {
                Ok(News::Moves(m)) => {
                    (self.skills, self.motions) = (Some(m.0), m.1);
                    self.on = (0..SLOTS).find(|&k| self.has(k));
                }
                Ok(News::Found(k, left)) => self.found[k] = Some(left),
                Ok(News::Film(of, film, left)) => {
                    self.films += 1;
                    self.since = 0;
                    let name = format!("{FILM}adm_{}", self.films);
                    let reel = film.map(|(reel, img)| {
                        pic = Some((name.clone(), img));
                        reel
                    });
                    self.film = Some(Film {
                        of,
                        reel,
                        pic: name,
                        left,
                    });
                }
                Ok(News::Failed) => self.failed = true,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.failed |= self.skills.is_none();
                    self.news = None;
                }
            }
            some = true;
        }
        (some, pic)
    }

    /// What is on show, if it is what belongs there.
    fn shown(&self, said: &Said) -> Option<&Film> {
        let want = self.wanted(said)?;
        self.film.as_ref().filter(|f| f.of == want)
    }
}

/// What the page wants of the screen since the last time.
#[derive(Default)]
pub struct Seen {
    /// Something to read changed.
    pub moved: bool,
    /// The part of the film on show, when it is another one.
    pub crop: Option<String>,
    pub pics: Vec<(String, MemImage)>,
}

impl Page {
    fn paint_said(&self, id: &str) -> Said {
        let f = self.draft.panel.fighter(id);
        f.map(|f| f.paint.clone()).unwrap_or_default()
    }

    /// `true`: it was this page's.
    pub(super) fn paint_action(&mut self, what: &str, arg: &str, s: &State) -> bool {
        match what {
            "paint" => {
                if let [e] = self.subject(s).as_slice() {
                    self.bring(&e.id);
                    self.painting = Some(Painting {
                        id: e.id.clone(),
                        name: self.name_of(e),
                        news: None,
                        asks: None,
                        skills: None,
                        motions: Default::default(),
                        found: Default::default(),
                        on: None,
                        asked: None,
                        film: None,
                        films: 0,
                        since: 0,
                        failed: false,
                    });
                    self.arrived();
                }
            }
            "paint_move" => {
                if let Some(p) = &mut self.painting {
                    p.on = arg.parse().ok().filter(|k| *k < SLOTS && p.has(*k));
                }
            }
            "paint_with" | "paint_none" => {
                let choice = arg.parse().ok().and_then(|n: usize| CHOICES.get(n));
                let Some(p) = &self.painting else { return true };
                let id = p.id.clone();
                let command = p.on.and_then(|k| p.command(k)).map(str::to_string);
                if what == "paint_none" {
                    self.edit(s, |p| p.change(&id, |f| f.paint = Said::default()));
                } else if let Some((c, _)) = choice {
                    self.edit(s, |p| {
                        p.change(&id, |f| f.paint.set(command.as_deref(), *c));
                    });
                }
            }
            _ => return false,
        }
        true
    }

    /// Begin once the fighter is here; `true`: something to tell.
    pub(super) fn paint_arrived(&mut self) -> bool {
        let id = match &self.painting {
            Some(p) if p.news.is_none() && p.skills.is_none() && !p.failed => p.id.clone(),
            _ => return false,
        };
        let Some((dir, m)) = self.here(&id) else {
            self.look_for(&id);
            return true;
        };
        let (tx, rx) = channel();
        let (asks, asked) = channel();
        let (def, data) = (m.def_path(&dir), self.lib.data_dir());
        let spawned = std::thread::Builder::new()
            .name("paint".into())
            .spawn(move || look_on(&def, &data, &asked, &|n| tx.send(n).is_ok()));
        if let Some(p) = &mut self.painting {
            (p.news, p.asks) = (Some(rx), Some(asks));
            p.failed = spawned.is_err();
        }
        true
    }

    /// Every [`EVERY`] ticks.
    pub fn paint_poll(&mut self) -> Seen {
        let Some(id) = self.painting.as_ref().map(|p| p.id.clone()) else {
            return Seen::default();
        };
        let said = self.paint_said(&id);
        let Some(p) = &mut self.painting else {
            return Seen::default();
        };
        p.ask(&said);
        let was = p.since;
        p.since += EVERY as usize;
        let reel = p.shown(&said).and_then(|f| f.reel);
        let crop = reel.map(|r| (r.crop(was), r.crop(p.since)));
        let (moved, pic) = p.heard();
        Seen {
            moved,
            crop: crop.filter(|(a, b)| a != b).map(|c| c.1),
            pics: pic.into_iter().collect(),
        }
    }

    pub(super) fn film_json(&self) -> Value {
        let p = self.painting.as_ref().filter(|p| p.on.is_some());
        let Some(p) = p else {
            return json!({ "on": false });
        };
        let film = p.shown(&self.paint_said(&p.id));
        let reel = film.and_then(|f| f.reel);
        json!({
            "on": true,
            "has": reel.is_some(),
            "pic": film.map(|f| format!("mem:{}", f.pic)).unwrap_or_default(),
            "crop": reel.map(|r| r.crop(p.since)).unwrap_or_default(),
            "waiting": film.is_none(),
            "none": film.is_some() && reel.is_none(),
        })
    }

    pub(super) fn paint_view(&self, s: &State, p: &Painting) -> View {
        let said = self.paint_said(&p.id);
        let back = btn("PRONTO", "back");
        let all = self.worlds(s);
        let who: Vec<Entry> = fighters(s).filter(|e| e.id == p.id).cloned().collect();
        let Some(skills) = &p.skills else {
            let (title, text) = if p.failed {
                (
                    "NÃO DEU PARA ABRIR",
                    "OS GOLPES DESTE LUTADOR NÃO PUDERAM SER LIDOS".to_string(),
                )
            } else if p.news.is_some() {
                ("LENDO OS GOLPES", "PODE LEVAR ALGUNS SEGUNDOS".to_string())
            } else {
                ("PREPARANDO", self.coming(&p.id).to_uppercase())
            };
            return View {
                lines: vec![line(title, &text, off())],
                side: self.entry_side(s, &all, &who),
                acts: vec![back],
                ..Default::default()
            };
        };
        let pick = |on: bool, n: &str| {
            let label = if on { "ESCOLHIDO" } else { "VER" };
            toggle(on, label, &format!("paint_move:{n}"))
        };
        let mut lines = Vec::new();
        for (k, _) in skills.iter().enumerate().filter(|(_, s)| s.is_some()) {
            let own = said.get(p.command(k));
            let text = match (own, said.all, &p.found[k]) {
                (Choice::Auto, Choice::Auto, None) => "AUTOMÁTICO".into(),
                (Choice::Auto, Choice::Auto, Some(f)) => {
                    format!("AUTOMÁTICO: {}", left_said(f))
                }
                (Choice::Auto, all, _) => format!("SEGUE O LUTADOR: {}", paint::name(all)),
                (own, ..) => format!("VOCÊ DEFINIU: {}", paint::name(own)),
            };
            let title = match p.motions[k].as_str() {
                "" => move_name(k),
                how => format!("{} · {how}", move_name(k)),
            };
            let mut l = line(&title, &text, pick(p.on == Some(k), &k.to_string()));
            l["full"] = json!(own != Choice::Auto);
            lines.push(l);
        }
        let mut l = line(
            "TODO O LUTADOR",
            &match said.all {
                Choice::Auto => "AUTOMÁTICO, NO QUE NÃO FOI DEFINIDO ACIMA".into(),
                c => format!("VOCÊ DEFINIU: {}", paint::name(c)),
            },
            pick(p.on.is_none(), "all"),
        );
        l["full"] = json!(said.all != Choice::Auto);
        lines.push(l);
        let command = p.on.and_then(|k| p.command(k));
        let now = said.get(command);
        let mut acts: Vec<Value> = CHOICES
            .iter()
            .enumerate()
            .map(|(n, (c, name))| toggle(*c == now, name, &format!("paint_with:{n}")))
            .collect();
        acts.push(back);
        if !said.is_empty() {
            acts.push(danger("LIMPAR TUDO", "paint_none"));
        }
        let side = match p.on {
            None => {
                let mut v = self.entry_side(s, &all, &who);
                v["listed"] = json!(false);
                v["facts"] = json!(
                    "VALE PARA O QUE ELE LANÇA (PODERES E AJUDANTES), MENOS NOS GOLPES DEFINIDOS UM A UM."
                );
                v
            }
            Some(k) => {
                let facts = match p.shown(&said) {
                    None => "FAZENDO O GOLPE...".into(),
                    Some(f)
                        if f.left.is_empty() && !matches!(now, Choice::Auto | Choice::Nothing) =>
                    {
                        "NÃO DEIXOU MARCA NESTE TESTE: O GOLPE NÃO CHEGOU PERTO DO CHÃO.".into()
                    }
                    Some(f) => format!("DEIXA NO CHÃO: {}", left_said(&f.left)),
                };
                about("", &move_name(k), &facts)
            }
        };
        View {
            lines,
            side,
            acts,
            ..Default::default()
        }
    }
}

/// The kinds of marks the first fighter left.
fn note_marks(w: &rugen_sim::World, left: &mut Vec<Element>) {
    for q in w.patches().iter().filter(|q| q.team == 0) {
        if !left.contains(&q.kind) {
            left.push(q.kind);
        }
    }
}

/// Load the fighter, do each of its moves and film those asked for; `told` is
/// `false` once nobody listens.
fn look_on(def: &Path, data_dir: &Path, asked: &Receiver<Want>, told: &dyn Fn(News) -> bool) {
    let data = match CharData::load_with_data(def, data_dir) {
        Ok(d) => d,
        Err(e) => {
            log::warn!("the moves of {}: {e:#}", def.display());
            told(News::Failed);
            return;
        }
    };
    let skills = rugen_sim::skills::read(&data);
    let motions = std::array::from_fn(|k| {
        let name = skills[k].as_ref().map(|s| s.command.as_str());
        name.map(|n| crate::screeninfo::motion(def, n))
            .unwrap_or_default()
    });
    let Some(range) = rugen_sim::trial::brawl(&data) else {
        told(News::Failed);
        return;
    };
    if !told(News::Moves(Box::new((skills.clone(), motions)))) {
        return;
    }
    let sprites = rugen_content::Sprites::of(def, &data.sff);
    // how far each reaches: one that does is shown from further away
    let far: [std::cell::Cell<Option<bool>>; SLOTS] = Default::default();
    let reach = |k: usize| {
        let is = far[k].get();
        let is = is.unwrap_or_else(|| rugen_sim::trial::trial(&range, k).far);
        far[k].set(Some(is));
        is
    };
    // (only the last one asked for counts)
    let answer = |first: Option<Want>| {
        let Some((k, said)) = first.into_iter().chain(asked.try_iter()).last() else {
            return true;
        };
        let mut w = range.clone();
        w.free.paint = vec![said];
        let (mut cam, mut left) = (Camera::default(), Vec::new());
        rugen_sim::trial::watch(&w, k, reach(k), &mut |w| {
            cam.see(w);
            note_marks(w, &mut left);
        });
        told(News::Film((k, said), cam.film(&sprites, &data.sff), left))
    };
    for k in (0..SLOTS).filter(|&k| skills[k].is_some()) {
        // (what somebody waits for goes first)
        if !answer(None) {
            return;
        }
        let mut left = Vec::new();
        rugen_sim::trial::watch(&range, k, reach(k), &mut |w| note_marks(w, &mut left));
        if !told(News::Found(k, left)) {
            return;
        }
    }
    while let Ok(w) = asked.recv() {
        if !answer(Some(w)) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_left_is_told() {
        assert_eq!(left_said(&[]), "NADA");
        let two = [Element::Fire, Element::Ice];
        assert_eq!(left_said(&two), "FOGO E GELO");
        assert_eq!(move_name(0), "ESPECIAL 1");
        assert_eq!(move_name(SPECIALS + 1), "SUPER 2");
        assert_eq!(move_name(ULTIMATE), "ULTIMATE");
    }
}
