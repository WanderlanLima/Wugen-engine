//! The areas of the Modo Adm and the pages that lead from one thing to the
//! next: INÍCIO (what asks for its owner), the sheet of a fighter, the days a
//! mark holds on, a launch from the file to the title, the draft as the
//! players will see it, a fight or a check of the moves of a fighter.

use super::*;
use crate::movecheck::{self, Verdict};
use crate::schedule::{self, Span};

/// The rail: each area and its pages (one of a single page is that page).
pub(super) const AREAS: [(&str, &[usize]); 5] = [
    ("INÍCIO", &[HOME]),
    (
        "CONTEÚDO",
        &[CHARS, WORLDS, STAGES, SONGS, SEND, WAITING, BIN],
    ),
    ("DIVULGAÇÃO", &[LAUNCH, EVENTS]),
    ("JOGO", &[CONTROL, BALANCE]),
    ("SISTEMA", &[HEALTH, NUMBERS, PAST, SAFETY]),
];

/// The parts of a fighter's sheet.
const PARTS: [&str; 4] = ["IDENTIDADE", "SELEÇÃO", "LUTA", "ARQUIVO"];
/// How long a mark or an event may be told to last at once.
pub(super) const LASTS: [u64; 3] = [7, 15, 30];
/// A new fighter is told to be new for this long.
const FRESH: u64 = 14;
/// The draft or the bin are worth a word past this.
const FULL_BIN: usize = 500;
/// Days without a copy.
const STALE: u64 = 30;

/// Out of the page, and back to it after.
#[derive(Clone, Debug, PartialEq)]
pub enum Go {
    /// The title, as the draft makes it.
    Look,
    /// A practice fight: the fighter's id.
    Try(String),
}

/// Where the page was when it was left for a while.
pub(super) struct Left {
    pub tab: usize,
    pub picked: Vec<String>,
    pub sheet: Option<usize>,
    pub launching: Option<String>,
}

static LEFT: Mutex<Option<Left>> = Mutex::new(None);

pub(super) fn left() -> Option<Left> {
    LEFT.lock().unwrap_or_else(|e| e.into_inner()).take()
}

type Checked = Vec<(String, Verdict)>;

/// The moves of a fighter being done, away from the screen.
pub(super) struct Check {
    id: String,
    name: String,
    /// Not started while the fighter is on its way here.
    done: Option<Receiver<anyhow::Result<Checked>>>,
    told: Arc<AtomicU32>,
    seen: u32,
    stop: Arc<AtomicBool>,
    result: Option<Result<Checked, String>>,
}

impl Drop for Check {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn held(s: &State) -> impl Iterator<Item = &Entry> {
    s.entries.iter().filter(|e| e.held)
}

fn moment() -> u64 {
    rugen_fair::trust::now()
}

fn say_move(name: &str) -> String {
    name.replace('_', " ").to_uppercase()
}

impl Page {
    /// What is open over the tab, if anything.
    pub(super) fn deep(&self) -> bool {
        self.sheet.is_some()
            || self.dating.is_some()
            || self.launching.is_some()
            || self.checking.is_some()
            || self.trying.is_some()
            || self.painting.is_some()
            || self.razing.is_some()
    }

    /// One step back from what these pages opened; `false`: none is open.
    pub(super) fn shallower(&mut self) -> bool {
        self.razing.take().is_some()
            || self.trying.take().is_some()
            || self.checking.take().is_some()
            || self.painting.take().is_some()
            || self.dating.take().is_some()
            || self.sheet.take().is_some()
            || self.launching.take().is_some()
    }

    pub(super) fn surface(&mut self) {
        while self.shallower() {}
    }

    fn remember(&self) {
        let now = Left {
            tab: self.tab,
            picked: self.picked.clone(),
            sheet: self.sheet,
            launching: self.launching.clone(),
        };
        *LEFT.lock().unwrap_or_else(|e| e.into_inner()) = Some(now);
    }

    /// Whom the buttons of the page are about: the fighter being launched, or
    /// the ones marked.
    pub(super) fn subject(&self, s: &State) -> Vec<Entry> {
        match &self.launching {
            Some(file) => {
                let one = s.entries.iter().filter(|e| e.asset.name == *file);
                one.cloned().collect()
            }
            None => self.marked(s),
        }
    }

    /// `true`: it was one of these pages'.
    pub(super) fn hub_action(&mut self, what: &str, arg: &str, s: &State) -> bool {
        let subject = self.subject(s);
        let ids: Vec<String> = subject.iter().map(|e| e.id.clone()).collect();
        let now = moment();
        match what {
            "area" => {
                let at = arg.parse::<usize>().ok().and_then(|i| AREAS.get(i));
                if let Some((_, pages)) = at {
                    self.action(&format!("tab:{}", pages[0]));
                }
            }
            // --- shortcuts
            "fresh" => {
                self.action(&format!("tab:{SEND}"));
                self.hold = true;
            }
            "holding" => self.hold = !self.hold,
            "tell" => {
                self.action(&format!("tab:{EVENTS}"));
                self.action(&format!("event:{arg}"));
            }
            "preview" => {
                self.remember();
                crate::panel::look(Some(self.draft.panel.clone()));
                self.go = Some(Go::Look);
            }
            "sieve" => {
                let (label, some): (&str, HashSet<String>) = match arg {
                    "bare" => {
                        let bare = fighters(s).filter(|e| self.bare(e));
                        ("SEM IMAGEM", bare.map(entry_key).collect())
                    }
                    "twins" => {
                        let twice = twins(s);
                        let of = |e: &&Entry| twice.contains(&e.name.to_uppercase());
                        let of = fighters(s).filter(of);
                        ("REPETIDOS", of.map(entry_key).collect())
                    }
                    _ => ("", HashSet::new()),
                };
                self.action(&format!("tab:{CHARS}"));
                self.sieve = (!some.is_empty()).then(|| (label.to_string(), some));
            }
            "unsieve" => self.sieve = None,
            // --- the sheet
            "sheet" if !subject.is_empty() => {
                self.sheet = Some(arg.parse().unwrap_or(0).min(PARTS.len() - 1));
            }
            "hide" if self.tab == STAGES || self.tab == SONGS => {
                let kind = TABS[self.tab].1.unwrap_or(Kind::Stage);
                let gone = |p: &Panel, id: &String| p.thing(kind, id).is_some_and(|t| t.hidden);
                let on = !ids.iter().all(|id| gone(&self.draft.panel, id));
                self.edit(s, |p| {
                    for id in &ids {
                        p.change_thing(kind, id, |t| t.hidden = on);
                    }
                });
            }
            "thing_name" | "thing_author" => {
                let kind = TABS[self.tab].1.unwrap_or(Kind::Stage);
                if let [e] = subject.as_slice() {
                    let name = what == "thing_name";
                    let t = self.draft.panel.thing(kind, &e.id).cloned();
                    let t = t.unwrap_or_default();
                    let text = match name {
                        true => t.name.unwrap_or_else(|| e.name.clone()),
                        false => t.author.unwrap_or_default(),
                    };
                    self.fill = Some(("edit", text.clone()));
                    self.editing = Some(Edit {
                        field: Field::Thing(kind, name),
                        ids,
                        text,
                    });
                }
            }
            // --- days
            "dates" if !ids.is_empty() && schedule::MARKS.contains(&arg) => {
                self.dating = Some((ids, arg.to_string()));
            }
            "span" | "lasts" | "always" => {
                if let Some((ids, m)) = self.dating.clone() {
                    self.edit(s, |p| {
                        for id in &ids {
                            p.change(id, |f| {
                                let mut span = schedule::span(f, &m);
                                match (what, arg.split_once(':')) {
                                    ("always", _) => span = Span::default(),
                                    ("lasts", _) => {
                                        let from = events::today(now).max(span.from);
                                        let days = arg.parse().unwrap_or(LASTS[0]);
                                        span.until = from + days * events::DAY;
                                    }
                                    (_, Some((end, by))) => {
                                        let by = by.parse().unwrap_or(0);
                                        span.step(end == "end", by, now);
                                    }
                                    _ => {}
                                }
                                schedule::set(f, &m, span);
                            });
                        }
                    });
                }
            }
            "for" => {
                let days: u64 = arg.parse().unwrap_or(LASTS[0]);
                self.edit_event(s, |e| {
                    let from = events::today(now).max(e.from);
                    e.until = from + days * events::DAY;
                });
            }
            // --- a launch
            "launch" => {
                self.surface();
                self.launching = Some(arg.to_string());
            }
            "launch_from" => {
                self.action(&format!("tab:{LAUNCH}"));
                self.launching = Some(arg.to_string());
            }
            "retune" => self.tuning = vec![arg.to_string()],
            "when" => {
                if let [e] = subject.as_slice() {
                    let k = id_key(&e.id);
                    let at = self.launch_day(&k);
                    let by: i64 = arg.parse().unwrap_or(0);
                    let day = at.saturating_add_signed(by * events::DAY as i64);
                    let day = day.max(events::today(now));
                    self.move_launch(s, &k, Some(day));
                }
            }
            "release" => {
                if let [e] = subject.as_slice() {
                    let k = id_key(&e.id);
                    let day = self.launch_day(&k);
                    self.move_launch(s, &k, Some(day));
                    if self.draft.panel.launch.contains_key(&k) {
                        self.action(&format!("tab:{PUBLISH}"));
                        self.said = "O LANÇAMENTO ESTÁ NO RASCUNHO. TOQUE EM PUBLICAR.".into();
                    }
                }
            }
            "unlaunch" => {
                if let [e] = subject.as_slice() {
                    self.move_launch(s, &id_key(&e.id), None);
                }
            }
            "fresh_mark" => {
                if let [e] = subject.as_slice() {
                    let from = self.launch_day(&id_key(&e.id));
                    let on = self.draft.panel.fighter(&e.id).is_some_and(|f| f.new);
                    self.edit(s, |p| {
                        p.change(&e.id, |f| {
                            f.new = !on;
                            let until = from + FRESH * events::DAY;
                            schedule::set(f, "new", Span { from, until });
                        });
                    });
                }
            }
            "present" => {
                if let [e] = subject.as_slice() {
                    let k = id_key(&e.id);
                    let known = self.shown_in(&k);
                    let from = self.launch_day(&k);
                    let id = known.unwrap_or_else(|| {
                        let id = rugen_fair::trust::random_hex(6);
                        let mut new = Event::new(events::Kind::Show, now);
                        new.fighters.push(k);
                        new.from = from;
                        new.show.tags.push(showcase::Tag::New);
                        self.edit(s, |p| {
                            p.events.insert(id.clone(), new);
                        });
                        id
                    });
                    let file = self.launching.clone();
                    self.action(&format!("tab:{EVENTS}"));
                    if self.draft.panel.events.contains_key(&id) {
                        self.event = Some(id);
                        self.came_from = file;
                    }
                }
            }
            // --- on this device
            "try" => {
                if let [e] = subject.as_slice() {
                    self.bring(&e.id);
                    self.trying = Some(e.id.clone());
                    self.arrived();
                }
            }
            "check" => {
                if let [e] = subject.as_slice() {
                    self.bring(&e.id);
                    self.checking = Some(Check {
                        id: e.id.clone(),
                        name: self.name_of(e),
                        done: None,
                        told: Arc::default(),
                        seen: 0,
                        stop: Arc::default(),
                        result: None,
                    });
                    self.arrived();
                }
            }
            _ => return false,
        }
        true
    }

    /// The name a fighter goes by in the draft.
    pub(super) fn name_of(&self, e: &Entry) -> String {
        let own = match e.kind {
            Some(k @ (Kind::Stage | Kind::Music)) => {
                let t = self.draft.panel.thing(k, &e.id);
                t.and_then(|t| t.name.clone())
            }
            _ => {
                let f = self.draft.panel.fighter(&e.id);
                f.and_then(|f| f.name.clone())
            }
        };
        own.unwrap_or_else(|| e.name.clone())
    }

    /// No picture of its own nor of the owner's.
    pub(super) fn bare(&self, e: &Entry) -> bool {
        let own = self.draft.panel.fighter(&e.id);
        e.face.is_none() && own.is_none_or(|f| f.art.is_none())
    }

    // ------------------------------------------------------- a launch

    /// The day a file held back is to join the game: today until one is said.
    fn launch_day(&self, k: &str) -> u64 {
        let today = events::today(moment());
        let said = self.draft.panel.launch.get(k).copied();
        said.unwrap_or(today).max(today)
    }

    /// Say the day, and what was tied to it goes along.
    fn move_launch(&mut self, s: &State, k: &str, day: Option<u64>) {
        let was = self.launch_day(k);
        let show = self.shown_in(k);
        self.edit(s, |p| {
            match day {
                Some(d) => p.launch.insert(k.to_string(), d),
                None => p.launch.remove(k),
            };
            let Some(day) = day else { return };
            let to = |at: u64| if at < was { at } else { at - was + day };
            p.change(k, |f| {
                let new = schedule::span(f, "new");
                if f.new && new.from != 0 {
                    let (from, until) = (to(new.from), to(new.until));
                    schedule::set(f, "new", Span { from, until });
                }
            });
            if let Some(e) = show.and_then(|id| p.events.get_mut(&id)) {
                (e.from, e.until) = (to(e.from), if e.until == 0 { 0 } else { to(e.until) });
            }
        });
    }

    /// The showcase that presents this fighter alone.
    fn shown_in(&self, k: &str) -> Option<String> {
        let all = self.draft.panel.events.iter();
        let mut of = all.filter(|(_, e)| e.kind == events::Kind::Show && e.fighters == [k]);
        of.next().map(|x| x.0.clone())
    }

    /// What is held back, and what is on its way to be.
    pub(super) fn launches_view(&self, s: &State) -> View {
        let b = admin::get(&self.lib).outbox();
        let mut lines = Vec::new();
        for j in b.jobs.iter().filter(|j| j.hold && !j.arrived()) {
            let text = match &j.step {
                Step::Failed(why) => why.clone(),
                Step::Sending => format!("ENVIANDO: {}%", percent(b.sent, j.size)),
                _ => "NA FILA PARA ENVIAR".into(),
            };
            let see = btn("VER ENVIO", &format!("tab:{SEND}"));
            lines.push(line(&j.label.to_uppercase(), &text, see));
        }
        for e in held(s) {
            let (text, open) = match (e.kind, &e.error) {
                (Some(_), _) => (self.launch_said(e), true),
                (None, Some(why)) => (format!("RECUSADO: {}", plainly(why)), false),
                (None, None) => (
                    "NO GITHUB, SENDO CONVERTIDO. LEVA ALGUNS MINUTOS".into(),
                    false,
                ),
            };
            let b = match open {
                true => main("ABRIR", &format!("launch:{}", e.asset.name)),
                false if e.error.is_some() => btn("VER", &format!("tab:{WAITING}")),
                false => off(),
            };
            lines.push(line(&self.name_of(e).to_uppercase(), &text, b));
        }
        View {
            empty: if lines.is_empty() {
                "NENHUM PERSONAGEM ESPERANDO LANÇAMENTO"
            } else {
                ""
            },
            lines,
            side: idle(
                "LANÇAR",
                "UM PERSONAGEM NOVO FICA AQUI, FORA DO JOGO, ATÉ VOCÊ ARRUMAR TUDO E LANÇAR. NINGUÉM O VÊ ANTES.",
            ),
            acts: vec![main("NOVO PERSONAGEM", "fresh")],
            ..Default::default()
        }
    }

    fn launch_said(&self, e: &Entry) -> String {
        match self.draft.panel.launch.get(&id_key(&e.id)) {
            Some(at) if *at <= moment() => "PRONTO: LANÇA QUANDO VOCÊ PUBLICAR".into(),
            Some(at) => format!("LANÇA EM {}", schedule::day_of(*at)),
            None => "PRONTO PARA ARRUMAR E LANÇAR".into(),
        }
    }

    /// One launch, step by step.
    pub(super) fn launch_view(&self, s: &State) -> View {
        let all = self.worlds(s);
        let some = self.subject(s);
        let Some(e) = some.first().filter(|e| e.kind.is_some()) else {
            return View {
                empty: "ESTE ARQUIVO NÃO ESTÁ MAIS AQUI",
                side: idle("LANÇAMENTO", ""),
                acts: vec![btn("VOLTAR", "back")],
                ..Default::default()
            };
        };
        let p = &self.draft.panel;
        let f = p.fighter(&e.id).cloned().unwrap_or_default();
        let k = id_key(&e.id);
        let place = world(&all, e);
        let step = |n: usize, t: &str| format!("{n}. {t}");
        let mut lines = Vec::new();
        let mut add = |title: String, text: &str, b: Value, c: Value| {
            let mut l = line(&title, text, b);
            l["c"] = c;
            lines.push(l);
        };
        let by = f.author.clone().unwrap_or_else(|| author(&e.id));
        add(
            step(1, &format!("NOME: {}", self.name_of(e).to_uppercase())),
            &match by.as_str() {
                "" => "SEM AUTOR".into(),
                by => format!("POR {}", by.to_uppercase()),
            },
            btn("NOME", "name"),
            btn("AUTOR", "author"),
        );
        add(
            step(2, &format!("UNIVERSO: {place}")),
            "ONDE ELE APARECE NA SELEÇÃO",
            btn("ESCOLHER", "universe"),
            off(),
        );
        let art = match (&f.art, e.face.is_some()) {
            (Some(_), _) => "SUA IMAGEM",
            (None, true) => "A DO PRÓPRIO PERSONAGEM",
            (None, false) => "NENHUMA. ESCOLHA UMA",
        };
        add(
            step(3, "IMAGEM DO CARTÃO"),
            art,
            btn("ESCOLHER", "image"),
            off(),
        );
        add(
            step(4, "TESTE"),
            "SÓ NESTE APARELHO, ANTES DE TODO MUNDO",
            btn("TESTAR LUTA", "try"),
            btn("GOLPES", "check"),
        );
        let show = self.shown_in(&k).and_then(|id| p.events.get(&id).cloned());
        let shown = match &show {
            None => "SEM VITRINE NA TELA INICIAL".to_string(),
            Some(e) if !e.whole() => "FALTA O VÍDEO OU O BANNER".into(),
            Some(e) => format!("{} · {}", e.show.tags_said(), dates(e)),
        };
        let open = if show.is_some() { "ABRIR" } else { "CRIAR" };
        add(step(5, "VITRINE"), &shown, btn(open, "present"), off());
        let fresh = match f.new {
            true => match schedule::span(&f, "new").said() {
                s if s.is_empty() => "SELO NOVO LIGADO".into(),
                s => format!("SELO NOVO {s}"),
            },
            false => format!("O SELO NOVO POR {FRESH} DIAS"),
        };
        add(
            step(6, "NOVIDADE"),
            &fresh,
            toggle(f.new, if f.new { "LIGADA" } else { "LIGAR" }, "fresh_mark"),
            off(),
        );
        let day = self.launch_day(&k);
        let today = day <= moment();
        let title = match today {
            true => "DIA: HOJE, QUANDO PUBLICAR".into(),
            false => format!("DIA: {}", schedule::day_of(day)),
        };
        add(
            step(7, &title),
            "COMEÇA À MEIA-NOITE DE BRASÍLIA. A VITRINE E O SELO VÃO JUNTO",
            btn("UM DIA DEPOIS", "when:1"),
            if today {
                off()
            } else {
                btn("ANTES", "when:-1")
            },
        );
        let said = p.launch.contains_key(&k);
        let mut acts = vec![main(if today { "LANÇAR" } else { "AGENDAR" }, "release")];
        if said {
            acts.push(btn("NÃO LANÇAR AINDA", "unlaunch"));
        }
        acts.push(btn("VOLTAR", "back"));
        View {
            lines,
            side: self.entry_side(s, &all, &some[..1]),
            acts,
            ..Default::default()
        }
    }

    // ------------------------------------------------------- the sheet

    /// Everything that can be said of what is marked, a line each.
    pub(super) fn sheet_view(&self, s: &State, part: usize) -> View {
        let some = self.subject(s);
        let all = self.worlds(s);
        let fighter = self.tab == CHARS || self.launching.is_some();
        let parts: &[usize] = if fighter { &[0, 1, 2, 3] } else { &[0, 3] };
        let part = if parts.contains(&part) { part } else { 0 };
        let one = some.len() == 1;
        let mut lines = match part {
            0 if fighter => self.identity(s, &some),
            0 => self.thing_lines(&some),
            1 => self.selection(&some),
            2 => self.fighting(&some),
            _ => self.file_lines(s, &some),
        };
        lines.retain(|l| !l.is_null());
        let chips = parts
            .iter()
            .map(|&i| toggle(i == part, PARTS[i], &format!("sheet:{i}")));
        let mut acts = Vec::new();
        if fighter && one {
            acts.push(main("TESTAR LUTA", "try"));
            acts.push(btn("CONFERIR GOLPES", "check"));
        }
        acts.push(btn("PRONTO", "back"));
        View {
            low: 1,
            chips: chips.collect(),
            lines,
            side: self.entry_side(s, &all, &some),
            acts,
            ..Default::default()
        }
    }

    fn identity(&self, s: &State, some: &[Entry]) -> Vec<Value> {
        let all = self.worlds(s);
        let p = &self.draft.panel;
        let first = &some[0];
        let one = some.len() == 1;
        let f = p.fighter(&first.id).cloned().unwrap_or_default();
        let by = f.author.clone().unwrap_or_else(|| author(&first.id));
        let named = |t: String| if t.is_empty() { "NENHUM".into() } else { t };
        let place: HashSet<String> = some.iter().map(|e| world(&all, e)).collect();
        let place = match place.len() {
            1 => place.into_iter().next().unwrap_or_default(),
            _ => "VÁRIOS".into(),
        };
        let forms = self.card_of(s, &first.id).len();
        let art = match (&f.art, first.face.is_some()) {
            (Some(_), _) => "A QUE VOCÊ ESCOLHEU",
            (None, true) => "A DO PRÓPRIO PERSONAGEM",
            (None, false) => "NENHUMA",
        };
        let skip = Value::Null;
        vec![
            match one {
                true => line(
                    "NOME",
                    &self.name_of(first).to_uppercase(),
                    btn("MUDAR", "name"),
                ),
                false => skip.clone(),
            },
            line(
                "AUTOR",
                &if one {
                    named(by.to_uppercase())
                } else {
                    "O MESMO PARA TODOS".into()
                },
                btn("MUDAR", "author"),
            ),
            match one {
                true => line("IMAGEM DO CARTÃO", art, btn("ESCOLHER", "image")),
                false => skip.clone(),
            },
            line("UNIVERSO", &place, btn("ESCOLHER", "universe")),
            match (one, forms) {
                (false, _) => line(
                    "VARIANTES",
                    "PÕE OS MARCADOS NO MESMO CARTÃO",
                    btn("AGRUPAR", "join"),
                ),
                (true, 0 | 1) => line(
                    "VARIANTES",
                    "SOZINHO NO CARTÃO. PARA JUNTAR, USE MARCAR VÁRIOS",
                    off(),
                ),
                (true, n) => line(
                    "VARIANTES",
                    &format!("DIVIDE O CARTÃO COM MAIS {}", n - 1),
                    btn("SEPARAR", "split"),
                ),
            },
        ]
    }

    /// A mark as a line: what it does, on or off, and its days.
    fn mark_line(&self, some: &[Entry], of: (&str, &str, &str, &str)) -> Value {
        let (name, note, action, mark) = of;
        let p = &self.draft.panel;
        let on = some.iter().all(|e| match mark {
            "first" => p.place(&e.id) != usize::MAX,
            "boss" => p.fighter(&e.id).is_some_and(|f| f.boss),
            m => p.fighter(&e.id).is_some_and(|f| schedule::has(f, m)),
        });
        let days = some.first().and_then(|e| p.fighter(&e.id));
        let days = days.map(|f| schedule::span(f, mark).said());
        let days = days.filter(|d| on && !d.is_empty());
        let text = days.map_or(note.to_string(), |d| format!("VALE {d}"));
        let label = if on { "LIGADO" } else { "LIGAR" };
        let mut l = line(name, &text, toggle(on, label, action));
        if on && schedule::MARKS.contains(&mark) {
            l["c"] = btn("DATAS", &format!("dates:{mark}"));
        }
        l
    }

    fn selection(&self, some: &[Entry]) -> Vec<Value> {
        [
            (
                "NA FRENTE",
                "VEM ANTES DOS OUTROS DO UNIVERSO",
                "first",
                "first",
            ),
            ("NOVIDADE", "GANHA O SELO NOVO", "new", "new"),
            ("DESTAQUE", "APARECE GRANDE NA TELA INICIAL", "star", "star"),
            ("CHEFE", "GANHA O SELO DE CHEFE", "boss", "boss"),
            (
                "ESCONDIDO",
                "SOME DO JOGO PARA TODOS. O ARQUIVO FICA",
                "hide",
                "hidden",
            ),
            (
                "MANUTENÇÃO",
                "APARECE, MAS NINGUÉM PODE ESCOLHER",
                "pause",
                "paused",
            ),
        ]
        .into_iter()
        .map(|of| self.mark_line(some, of))
        .collect()
    }

    fn fighting(&self, some: &[Entry]) -> Vec<Value> {
        let p = &self.draft.panel;
        let tuned = some.first().and_then(|e| p.fighter(&e.id)).map(|f| f.tune);
        let tuned = tuned.filter(|t| !t.is_normal());
        let mut out = vec![line(
            "BALANCEAMENTO",
            &tuned.map_or("VIDA, DANO, DEFESA E BARRA ORIGINAIS".into(), |t| t.said()),
            btn("BALANCEAR", "tune"),
        )];
        if let [e] = some {
            let said = p.fighter(&e.id).map(|f| f.paint.said());
            out.push(line(
                "ELEMENTOS NO CHÃO",
                &said.unwrap_or_else(|| "AUTOMÁTICO".into()),
                btn("DEFINIR", "paint"),
            ));
            out.push(line(
                "TESTAR LUTA",
                "ABRE O TREINO COM ELE E VOLTA PARA CÁ",
                btn("TESTAR", "try"),
            ));
            out.push(line(
                "CONFERIR GOLPES",
                "FAZ CADA ESPECIAL DELE E DIZ QUAIS ACERTAM, TRAVAM OU NÃO SAEM",
                btn("CONFERIR", "check"),
            ));
        }
        out
    }

    fn thing_lines(&self, some: &[Entry]) -> Vec<Value> {
        let kind = TABS[self.tab].1.unwrap_or(Kind::Stage);
        let first = &some[0];
        let of = |id: &String| self.draft.panel.thing(kind, id).cloned();
        let gone = |e: &Entry| of(&e.id).is_some_and(|t| t.hidden);
        let on = some.iter().all(gone);
        let by = of(&first.id).and_then(|t| t.author);
        let note = match kind {
            Kind::Music => "NÃO APARECE MAIS NO CATÁLOGO. QUEM JÁ TEM CONTINUA COM ELA",
            _ => "NÃO APARECE MAIS PARA BAIXAR. QUEM JÁ TEM CONTINUA COM ELE",
        };
        let mut out = Vec::new();
        if some.len() == 1 {
            let name = self.name_of(first).to_uppercase();
            out.push(line("NOME", &name, btn("MUDAR", "thing_name")));
        }
        if kind == Kind::Stage {
            let by = by.map_or("O DO ARQUIVO".into(), |b| b.to_uppercase());
            out.push(line("AUTOR", &by, btn("MUDAR", "thing_author")));
        }
        let label = if on { "LIGADO" } else { "LIGAR" };
        out.push(line("ESCONDIDO", note, toggle(on, label, "hide")));
        out
    }

    fn file_lines(&self, s: &State, some: &[Entry]) -> Vec<Value> {
        let mut files = files_of(some);
        files.dedup_by_key(|a| a.id);
        let total: u64 = files.iter().map(|a| a.size).sum();
        let name = match files.as_slice() {
            [a] => a.name.to_uppercase(),
            many => format!("{} ARQUIVOS", many.len()),
        };
        let along: usize = files
            .iter()
            .map(|a| s.entries.iter().filter(|e| e.asset.id == a.id).count())
            .sum();
        let label = match (self.sure == Some("delete"), along > some.len()) {
            (true, true) => format!("APAGAR OS {along}?"),
            (true, false) => "APAGAR MESMO?".into(),
            _ => "APAGAR".into(),
        };
        let mut out = vec![line(&name, &size(total), off())];
        if some.len() == 1 {
            out.push(line(
                "TROCAR ARQUIVO",
                "VALE NA HORA PARA TODOS, SEM PASSAR PELO RASCUNHO",
                btn("ESCOLHER OUTRO", "swap"),
            ));
        }
        out.push(line(
            "APAGAR",
            "VALE NA HORA PARA TODOS. VAI PARA A LIXEIRA E DÁ PARA TRAZER DE VOLTA",
            danger(&label, "delete"),
        ));
        out
    }

    /// The buttons beside the cards: the sheet, and what is used most.
    pub(super) fn quick_acts(&self, some: &[Entry]) -> Vec<Value> {
        let p = &self.draft.panel;
        let all = |m: &str| {
            let has = |e: &Entry| p.fighter(&e.id).is_some_and(|f| schedule::has(f, m));
            some.iter().all(has)
        };
        let mut acts = Vec::new();
        let sheet = if some.len() == 1 {
            "ABRIR FICHA"
        } else {
            "EDITAR TODOS"
        };
        acts.push(main(sheet, "sheet:0"));
        if self.tab == CHARS {
            acts.push(match some {
                [_] => btn("TESTAR LUTA", "try"),
                _ => btn("AGRUPAR", "join"),
            });
            acts.push(toggle(all("new"), "NOVIDADE", "new"));
            acts.push(toggle(all("star"), "DESTAQUE", "star"));
            acts.push(toggle(all("hidden"), "ESCONDER", "hide"));
            acts.push(toggle(all("paused"), "MANUTENÇÃO", "pause"));
        }
        acts
    }

    /// The days of a mark.
    pub(super) fn dates_view(&self, s: &State, ids: &[String], m: &str) -> View {
        let all = self.worlds(s);
        let who: Vec<Entry> = fighters(s)
            .filter(|e| ids.contains(&e.id))
            .cloned()
            .collect();
        let f = ids.first().and_then(|id| self.draft.panel.fighter(id));
        let span = f.map(|f| schedule::span(f, m)).unwrap_or_default();
        let from = match span.from {
            0 => "JÁ, QUANDO VOCÊ PUBLICAR".to_string(),
            at => format!("{}, À MEIA-NOITE DE BRASÍLIA", schedule::day_of(at)),
        };
        let until = match span.until {
            0 => "QUANDO VOCÊ DESLIGAR".to_string(),
            at => format!("{}, INCLUINDO ESSE DIA", schedule::day_of(at - events::DAY)),
        };
        let mut start = line("COMEÇA", &from, btn("UM DIA DEPOIS", "span:start:1"));
        if span.from != 0 {
            start["c"] = btn("ANTES", "span:start:-1");
        }
        let mut end = line("TERMINA", &until, btn("UM DIA DEPOIS", "span:end:1"));
        if span.until != 0 {
            end["c"] = btn("ANTES", "span:end:-1");
        }
        let mut acts = vec![main("PRONTO", "back")];
        acts.extend(LASTS.map(|n| btn(&format!("DURA {n} DIAS"), &format!("lasts:{n}"))));
        if span != Span::default() {
            acts.push(btn("SEM DATAS", "always"));
        }
        View {
            lines: vec![start, end],
            side: self.entry_side(s, &all, &who),
            acts,
            ..Default::default()
        }
    }

    // ------------------------------------------------------ the first page

    /// What asks for the owner, most pressing first.
    fn asks(&self, s: &State, changes: usize) -> Vec<Value> {
        let mut out = Vec::new();
        let mut say = |title: String, text: &str, b: Value| out.push(line(&title, text, b));
        let tab = |label: &str, t: usize| btn(label, &format!("tab:{t}"));
        let now = moment();
        let known = admin::own_key(&self.lib);
        if s.foreign || known.as_ref().is_some_and(crate::panel::refused) {
            say(
                "ESTE APARELHO AINDA NÃO PODE PUBLICAR".into(),
                "FALTA O JOGO CONHECER O CÓDIGO DELE",
                tab("RESOLVER", SAFETY),
            );
        }
        if s.resign {
            say(
                "PUBLIQUE DE NOVO".into(),
                "O APARELHO QUE PUBLICOU ANTES SAIU DA LISTA",
                tab("RESOLVER", PUBLISH),
            );
        }
        let b = admin::get(&self.lib).outbox();
        let failed = b.jobs.iter().filter(|j| matches!(j.step, Step::Failed(_)));
        let failed = failed.count();
        if let Some(why) = &b.stuck {
            say("O ENVIO PAROU".into(), why, tab("VER", SEND));
        } else if failed > 0 {
            say(
                format!("{} NÃO FOI", plural(failed, "ARQUIVO", "ARQUIVOS")),
                "VEJA O MOTIVO E TENTE DE NOVO",
                tab("VER", SEND),
            );
        }
        let refused = s.entries.iter().filter(|e| e.error.is_some());
        let refused: Vec<String> = refused.map(|e| e.name.clone()).collect();
        if !refused.is_empty() {
            let n = plural(refused.len(), "ARQUIVO RECUSADO", "ARQUIVOS RECUSADOS");
            say(n, &refused.join(", "), tab("VER", WAITING));
        }
        for e in held(s).filter(|e| e.kind.is_some()) {
            if !self.draft.panel.launch.contains_key(&id_key(&e.id)) {
                let open = main("ABRIR", &format!("launch_from:{}", e.asset.name));
                let name = self.name_of(e).to_uppercase();
                say(
                    format!("{name} ESPERA O LANÇAMENTO"),
                    "JÁ CONVERTIDO. NINGUÉM O VÊ AINDA",
                    open,
                );
            }
        }
        for (id, e) in &self.draft.panel.events {
            let open = |label: &str| btn(label, &format!("tell:{id}"));
            let name = owner::event_name(e);
            if !e.whole() {
                say(
                    format!("{name}: INCOMPLETO"),
                    "SEM COMPLETAR, NADA É PUBLICADO",
                    open("COMPLETAR"),
                );
            } else if e.when(now) == When::Over {
                say(
                    format!("{name}: TERMINOU"),
                    "NINGUÉM VÊ MAIS. DÁ PARA APAGAR",
                    open("ABRIR"),
                );
            } else if e.until != 0 && e.until < now + 2 * events::DAY {
                say(format!("{name}: ESTÁ ACABANDO"), &dates(e), open("ABRIR"));
            }
        }
        if changes > 0 {
            say(
                format!("{} NO RASCUNHO", plural(changes, "MUDANÇA", "MUDANÇAS")),
                "OS JOGADORES SÓ RECEBEM DEPOIS DE PUBLICAR",
                tab("CONFERIR", PUBLISH),
            );
        }
        if self.draft.panel.control.repairs {
            say(
                "O ONLINE ESTÁ EM MANUTENÇÃO".into(),
                "NINGUÉM ENTRA ATÉ VOCÊ REABRIR",
                tab("VER", CONTROL),
            );
        }
        let sick = self.sick.len();
        if sick > 0 {
            say(
                format!("{} COM ERRO AQUI", plural(sick, "LUTADOR", "LUTADORES")),
                "NÃO FUNCIONAM NESTE APARELHO",
                tab("VER", HEALTH),
            );
        }
        let bare = fighters(s).filter(|e| self.bare(e)).count();
        if bare > 0 {
            say(
                format!("{} SEM IMAGEM", plural(bare, "LUTADOR", "LUTADORES")),
                "O CARTÃO MOSTRA SÓ A LETRA DO NOME",
                btn("VER", "sieve:bare"),
            );
        }
        let all = self.worlds(s);
        let lost = fighters(s).filter(|e| world(&all, e) == OTHERS).count();
        if lost > 0 {
            say(
                format!("{} SEM UNIVERSO", plural(lost, "LUTADOR", "LUTADORES")),
                "FICAM EM OUTROS, NO FIM DA SELEÇÃO",
                btn("VER", "lost_ones"),
            );
        }
        let twice = twins(s);
        if !twice.is_empty() {
            let n = plural(twice.len(), "NOME REPETIDO", "NOMES REPETIDOS");
            say(n, &twice.join(", "), btn("VER", "sieve:twins"));
        }
        if !owner::has_pin(&self.lib) {
            say(
                "O MODO ADM ESTÁ SEM PIN".into(),
                "QUEM PEGAR SEU CELULAR ENTRA AQUI",
                btn("CRIAR PIN", "pin"),
            );
        }
        let copied = owner::copies(&self.lib).iter().map(|c| c.1.when).max();
        if copied.is_none_or(|w| w + STALE * events::DAY < now) {
            let text = match copied {
                None => "VOCÊ AINDA NÃO FEZ NENHUMA".into(),
                Some(w) => format!("A ÚLTIMA É DE {}", owner::say_when(w)),
            };
            say(
                "FAÇA UMA CÓPIA DE SEGURANÇA".into(),
                &text,
                btn("FAZER CÓPIA", "copy"),
            );
        }
        if s.gone.len() >= FULL_BIN {
            say(
                format!("{} ARQUIVOS NA LIXEIRA", s.gone.len()),
                "OCUPAM LUGAR NOS RELEASES ATÉ VOCÊ ESVAZIAR",
                tab("VER", BIN),
            );
        }
        out
    }

    pub(super) fn home_view(&self, s: &State, changes: usize) -> View {
        let lines = self.asks(s, changes);
        let count = |k: Kind| s.entries.iter().filter(|e| e.kind == Some(k)).count();
        let now = moment();
        let sending = admin::get(&self.lib).outbox().left();
        let live = s.live.clone().unwrap_or_default();
        let on = |e: &&Event| e.whole() && e.when(now) == When::On;
        let shown = live.events.values().filter(on).count();
        let tile = |n: usize, name: &str, second: &str, go: String| {
            let mut c = self.card(name, name, second, "", None, false);
            c["initial"] = json!(n.to_string());
            c["on"] = json!(false);
            c["action"] = json!(format!("adm:{go}"));
            c
        };
        let cards = vec![
            tile(
                count(Kind::Char),
                "LUTADORES",
                &format!("{} CENÁRIOS", count(Kind::Stage)),
                format!("tab:{CHARS}"),
            ),
            tile(
                held(s).count(),
                "LANÇAMENTOS",
                "ESPERANDO O DIA",
                format!("tab:{LAUNCH}"),
            ),
            tile(
                sending,
                "ENVIANDO",
                "ARQUIVOS NA FILA",
                format!("tab:{SEND}"),
            ),
            tile(shown, "NO AR", "NA TELA INICIAL", format!("tab:{EVENTS}")),
        ];
        let headline = match (s.loaded, lines.len()) {
            (false, _) => "LENDO O GITHUB...".into(),
            (true, 0) => "ESTÁ TUDO EM DIA".to_string(),
            (true, 1) => "1 COISA ESPERA VOCÊ".into(),
            (true, n) => format!("{n} COISAS ESPERAM VOCÊ"),
        };
        let last = match &s.live {
            Some(p) => format!(
                "ÚLTIMA PUBLICAÇÃO: {}. O QUE VOCÊ MUDA FICA NO RASCUNHO, E A BARRA DE BAIXO PUBLICA.",
                owner::say_when(p.when)
            ),
            None => "O QUE VOCÊ MUDA FICA NO RASCUNHO, E A BARRA DE BAIXO PUBLICA.".into(),
        };
        View {
            low: 2,
            headline,
            cards,
            lines: if s.loaded { lines } else { Vec::new() },
            side: idle("O QUE FAZER", &last),
            acts: vec![
                main("NOVO PERSONAGEM", "fresh"),
                btn("NOVA VITRINE", "tell:show"),
                btn("NOVO AVISO", "tell:notice"),
                btn("NOVO EVENTO", "tell:event"),
                btn("DA SEMANA", "tell:week"),
                btn("BUSCAR LUTADOR", &format!("tab:{CHARS}")),
            ],
            ..Default::default()
        }
    }

    // ------------------------------------------------- balance and numbers

    pub(super) fn balance_view(&self, s: &State) -> View {
        let p = &self.draft.panel;
        let tuned = fighters(s).filter_map(|e| {
            let t = p.fighter(&e.id)?.tune;
            (!t.is_normal()).then(|| (self.name_of(e).to_uppercase(), t, e.id.clone()))
        });
        let mut tuned: Vec<_> = tuned.collect();
        tuned.sort_by(|a, b| a.0.cmp(&b.0));
        let lines: Vec<Value> = tuned
            .iter()
            .map(|(name, t, id)| line(name, &t.said(), btn("MUDAR", &format!("retune:{id}"))))
            .collect();
        View {
            empty: if lines.is_empty() {
                "TODOS ESTÃO COM OS VALORES ORIGINAIS"
            } else {
                ""
            },
            lines,
            side: idle(
                "BALANCEAR",
                "QUEM VOCÊ DEIXOU MAIS FORTE OU MAIS FRACO. VALE FORA DO ONLINE. PARA INCLUIR OUTRO: LUTADORES, ABRIR FICHA, LUTA.",
            ),
            acts: vec![btn("ESCOLHER LUTADOR", &format!("tab:{CHARS}"))],
            ..Default::default()
        }
    }

    pub(super) fn numbers_view(&self, s: &State) -> View {
        let all = owner::tallies(&self.lib);
        let last = all.last();
        let mut lines = Vec::new();
        let ranked = |lines: &mut Vec<Value>, items: &[(String, u64)], plus: &str| {
            for (i, (name, n)) in items.iter().take(10).enumerate() {
                let title = format!("{}. {}", i + 1, name.to_uppercase());
                lines.push(line(&title, &format!("{plus}{n} DOWNLOADS"), off()));
            }
        };
        if let Some(t) = last {
            let total: u64 = t.items.values().sum();
            let when = owner::say_when(t.when);
            let text = format!("CONTADOS EM {when}");
            lines.push(line(&format!("{total} DOWNLOADS NO TOTAL"), &text, off()));
            if let Some((name, n)) = s.counts.as_ref().and_then(|c| c.apk.clone()) {
                lines.push(line(
                    &format!("{n} DOWNLOADS DO APK ATUAL"),
                    &format!("{}, DESDE QUE SAIU", name.to_uppercase()),
                    off(),
                ));
            }
            match owner::growth(&all) {
                Some((new, days)) => {
                    let sum: u64 = new.iter().map(|i| i.1).sum();
                    let span = plural(usize::try_from(days).unwrap_or(1), "DIA", "DIAS");
                    lines.push(line(
                        &format!("EM ALTA: {sum} DOWNLOADS NOVOS"),
                        &format!("OS QUE MAIS CRESCERAM EM {span}"),
                        off(),
                    ));
                    ranked(&mut lines, &new, "MAIS ");
                }
                None => lines.push(line(
                    "EM ALTA",
                    "CONTE DE NOVO OUTRO DIA PARA VER QUEM ESTÁ CRESCENDO",
                    off(),
                )),
            }
            let mut items: Vec<(String, u64)> =
                t.items.iter().map(|(k, n)| (k.clone(), *n)).collect();
            items.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            lines.push(line(
                "MAIS BAIXADOS",
                "O GITHUB RECOMEÇA A CONTA DE CADA UM QUE VOCÊ ATUALIZA",
                off(),
            ));
            ranked(&mut lines, &items, "");
        }
        let label = if last.is_some() {
            "CONTAR DE NOVO"
        } else {
            "CONTAR"
        };
        View {
            empty: if lines.is_empty() {
                "TOQUE EM CONTAR PARA LER OS DOWNLOADS"
            } else {
                ""
            },
            lines,
            side: idle(
                "NÚMEROS",
                "VÊM DOS DOWNLOADS DO GITHUB. CADA CONTAGEM FICA GUARDADA AQUI, UMA POR DIA. QUEM MAIS JOGA COM QUEM, O JOGO NÃO REGISTRA.",
            ),
            acts: if s.busy {
                Vec::new()
            } else {
                vec![main(label, "count")]
            },
            ..Default::default()
        }
    }

    // ------------------------------------------------------ on this device

    /// Have the fighter's file here, from the catalogue if it is not.
    pub(super) fn bring(&mut self, id: &str) {
        if self.here(id).is_some() {
            return;
        }
        if let Some(c) = crate::catalog::get() {
            let item = c.char_item(id).or_else(|| c.held_item(id));
            match item {
                Some(i) => c.fetch(&i, true, crate::temp::Origin::Catalog),
                // (sent a moment ago: the game's own list is older)
                None => c.renew(10),
            }
        }
    }

    /// Ask for the file again only when nobody did: a download that failed
    /// waits for its owner.
    pub(super) fn look_for(&mut self, id: &str) {
        let asked = crate::catalog::get().and_then(|c| c.job(Kind::Char, id));
        if asked.is_none() {
            self.bring(id);
        }
    }

    /// The fighter ready to fight on this device: its folder and what it is.
    pub(super) fn here(&self, id: &str) -> Option<(PathBuf, rugen_content::Manifest)> {
        let k = id_key(id);
        let e = self.lib.chars().into_iter().find(|e| id_key(&e.id) == k)?;
        crate::prepare::ready_char(&self.lib, &e)
    }

    /// Go on once what was waited for is here; `true`: something to tell.
    pub(super) fn arrived(&mut self) -> bool {
        let mut told = self.paint_arrived();
        if let Some(id) = self.trying.clone() {
            if self.here(&id).is_some() {
                self.trying = None;
                self.remember();
                self.go = Some(Go::Try(id));
                return true;
            }
            self.look_for(&id);
            told = true;
        }
        let Some(c) = &self.checking else { return told };
        if c.result.is_some() {
            return told;
        }
        let Some(done) = &c.done else {
            let id = c.id.clone();
            let Some((dir, m)) = self.here(&id) else {
                self.look_for(&id);
                return true;
            };
            let (tx, rx) = channel();
            let (told, stop) = (c.told.clone(), c.stop.clone());
            let (def, data) = (m.def_path(&dir), self.lib.data_dir());
            std::thread::spawn(move || {
                let got = movecheck::check(&def, &data, &mut |at| {
                    told.store((at * 100.0) as u32, Ordering::Relaxed);
                    !stop.load(Ordering::Relaxed)
                });
                tx.send(got)
            });
            if let Some(c) = &mut self.checking {
                c.done = Some(rx);
            }
            return true;
        };
        let got = match done.try_recv() {
            Err(TryRecvError::Empty) => {
                let now = c.told.load(Ordering::Relaxed);
                let c = self.checking.as_mut();
                let was = c.map(|c| std::mem::replace(&mut c.seen, now));
                return told || was != Some(now);
            }
            Err(TryRecvError::Disconnected) => Err("A CONFERÊNCIA PAROU".to_string()),
            Ok(got) => got.map_err(|e| format!("{e:#}").to_uppercase()),
        };
        if let Some(c) = &mut self.checking {
            c.result = Some(got);
        }
        true
    }

    /// How a download goes, in a line.
    pub(super) fn coming(&self, id: &str) -> String {
        use crate::catalog::Job;
        let job = crate::catalog::get().and_then(|c| c.job(Kind::Char, id));
        match job {
            Some((Job::Running(n), all)) => format!("BAIXANDO: {}%", percent(n, all)),
            Some((Job::Failed(why), _)) => format!("NÃO DEU PARA BAIXAR: {why}"),
            Some((Job::Queued, _)) => "NA FILA PARA BAIXAR".into(),
            _ => "PREPARANDO O LUTADOR...".into(),
        }
    }

    pub(super) fn trying_view(&self, s: &State, id: &str) -> View {
        let all = self.worlds(s);
        let who: Vec<Entry> = fighters(s).filter(|e| e.id == id).cloned().collect();
        View {
            lines: vec![line(
                "O TESTE COMEÇA SOZINHO",
                &self.coming(id).to_uppercase(),
                off(),
            )],
            side: self.entry_side(s, &all, &who),
            acts: vec![btn("CANCELAR", "back")],
            ..Default::default()
        }
    }

    pub(super) fn check_view(&self, s: &State, c: &Check) -> View {
        let mut lines = Vec::new();
        let (mut bad, mut far) = (0, 0);
        match &c.result {
            None if c.done.is_none() => lines.push(line(
                "PREPARANDO",
                &self.coming(&c.id).to_uppercase(),
                off(),
            )),
            None => {
                let mut l = line(
                    &format!("FAZENDO CADA GOLPE: {}%", c.seen),
                    "PODE LEVAR UM MINUTO. FIQUE NESTA PÁGINA",
                    off(),
                );
                l["barred"] = json!(true);
                l["bar"] = json!(c.seen);
                lines.push(l);
            }
            Some(Err(why)) => lines.push(line("NÃO DEU PARA CONFERIR", why, off())),
            Some(Ok(all)) => {
                let mut all: Vec<_> = all.iter().collect();
                all.sort_by_key(|(_, v)| (!v.bad(), *v != Verdict::Misses));
                for (name, v) in all {
                    bad += usize::from(v.bad());
                    far += usize::from(*v == Verdict::Misses);
                    let text = match v {
                        Verdict::Hits(0) => "SAI E ACERTA, SEM TIRAR VIDA".into(),
                        Verdict::Hits(n) => format!("SAI E ACERTA. TIRA ATÉ {n} DE VIDA"),
                        Verdict::Misses => {
                            "SAI, MAS NÃO TOCA QUEM ESTÁ PARADO: CONTRA-ATAQUE, REFORÇO OU ERRO"
                                .into()
                        }
                        Verdict::Dead => "NÃO SAIU COM O COMANDO DELE".into(),
                        Verdict::Stuck => "UM DOS DOIS FICA PRESO DEPOIS DO GOLPE".into(),
                        Verdict::Broken => "O GOLPE QUEBRA A LUTA".to_string(),
                    };
                    let mut l = line(&say_move(name), &text, off());
                    l["alert"] = json!(v.bad());
                    lines.push(l);
                }
            }
        }
        let side = match &c.result {
            Some(Ok(all)) if all.is_empty() => idle(
                "SEM ESPECIAIS",
                "NÃO ACHEI GOLPES COM COMANDO NOS ARQUIVOS DELE.",
            ),
            Some(Ok(all)) if bad == 0 => about(
                &c.name,
                &format!("{} GOLPES SEM ERRO", all.len() - far),
                &match far {
                    0 => "TODOS SAEM E ACERTAM.".into(),
                    n => {
                        format!("{n} NÃO TOCAM QUEM ESTÁ PARADO: VEJA NO TREINO SE É DE PROPÓSITO.")
                    }
                },
            ),
            Some(Ok(_)) => about(
                &c.name,
                &plural(bad, "GOLPE COM ERRO", "GOLPES COM ERRO"),
                "TESTE NO TREINO. SE FOR DO ARQUIVO, PONHA EM MANUTENÇÃO ATÉ TROCAR.",
            ),
            _ => idle(
                "GOLPES",
                "O JOGO FAZ CADA ESPECIAL CONTRA ALGUÉM PARADO, EM TRÊS DISTÂNCIAS, SEM MOSTRAR NA TELA.",
            ),
        };
        let mut side = side;
        if let Some(face) = fighters(s)
            .find(|e| e.id == c.id)
            .and_then(|e| self.face(e))
        {
            for on in ["portrait", "pictured"] {
                side[on] = json!(true);
            }
            side["face"] = json!(face);
        }
        let mut acts = Vec::new();
        if c.result.is_some() {
            acts.push(main("TESTAR LUTA", "try"));
        }
        acts.push(btn("VOLTAR", "back"));
        View {
            lines,
            side,
            acts,
            ..Default::default()
        }
    }
}
