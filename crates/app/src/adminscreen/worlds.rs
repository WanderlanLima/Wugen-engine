//! UNIVERSOS: the groups of the select, one made before it has a fighter, one
//! taken out with its fighters or without them.

use super::*;

/// What its owner types before a universe with fighters goes.
const SURE: [&str; 3] = ["adm", "Adm", "ADM"];

/// The files of the fighters of `name`, and how many fighters stay because
/// theirs brings some of another universe.
fn all_of(s: &State, all: &Universes, name: &str) -> (Vec<Asset>, usize) {
    let here = |e: &&Entry| world(all, e) == name;
    let mixed = |e: &Entry| {
        let mut with = fighters(s).filter(|o| o.asset.id == e.asset.id);
        with.any(|o| !here(&o))
    };
    let (stay, go): (Vec<Entry>, Vec<Entry>) =
        fighters(s).filter(here).cloned().partition(|e| mixed(e));
    (files_of(&go), stay.len())
}

impl Page {
    fn dwellers(&self, s: &State, name: &str) -> usize {
        let all = self.worlds(s);
        fighters(s).filter(|e| world(&all, e) == name).count()
    }

    /// `true`: it was one of this page's.
    pub(super) fn worlds_action(&mut self, what: &str, s: &State, sure: bool) -> bool {
        let one = self.picked.first().cloned().unwrap_or_default();
        match what {
            "new_world" => self.write_in(Field::World, Vec::new()),
            "live_in" if !one.is_empty() => {
                self.action(&format!("tab:{CHARS}"));
                self.only = Some(one);
            }
            "raze" if !one.is_empty() => match self.dwellers(s, &one) {
                0 if sure => self.raze(s, &one, false),
                0 => self.sure = Some("raze"),
                _ => self.razing = Some(one),
            },
            "raze_keep" | "raze_all" => {
                if let Some(name) = self.razing.clone() {
                    self.write_in(Field::Raze(what == "raze_all"), vec![name]);
                }
            }
            _ => return false,
        }
        true
    }

    fn write_in(&mut self, field: Field, ids: Vec<String>) {
        self.fill = Some(("edit", String::new()));
        self.editing = Some(Edit {
            field,
            ids,
            text: String::new(),
        });
    }

    /// What was typed for a new universe.
    pub(super) fn make_world(&mut self, s: &State, text: &str) {
        let name = admin::group_name(text);
        if name.is_empty() || name == OTHERS {
            self.write_in(Field::World, Vec::new());
            self.said = "ESCREVA OUTRO NOME.".into();
            return;
        }
        let there = self.worlds(s).names.contains(&name);
        let was = self.draft.panel.erased.contains(&name);
        if !there {
            self.edit(s, |p| p.found(&name));
            if !self.draft.panel.founded(&name) {
                return;
            }
        }
        // (its card is at hand: the search would hide it)
        self.query.clear();
        self.clear = true;
        self.picked = vec![name.clone()];
        self.said = match (there, was, self.dwellers(s, &name)) {
            (true, ..) => format!("{name} JÁ EXISTE."),
            (_, true, n) if n > 0 => {
                format!("{name} VOLTOU COM {}.", plural(n, "LUTADOR", "LUTADORES"))
            }
            _ => format!("{name} FOI CRIADO. APARECE NA SELEÇÃO QUANDO TIVER UM LUTADOR."),
        };
    }

    /// What was typed before a universe goes.
    pub(super) fn raze_said(&mut self, s: &State, name: &str, all: bool, text: &str) {
        if SURE.contains(&text.trim()) {
            self.raze(s, name, all);
        } else {
            self.write_in(Field::Raze(all), vec![name.to_string()]);
            self.missed = true;
        }
    }

    fn raze(&mut self, s: &State, name: &str, all: bool) {
        // (whose they are is asked before the universe is gone)
        let (files, stay) = all_of(s, &self.worlds(s), name);
        self.edit(s, |p| p.erase(name));
        if !self.draft.panel.erased.iter().any(|n| n == name) {
            return;
        }
        self.razing = None;
        self.turn();
        if self.only.as_deref() == Some(name) {
            self.only = None;
        }
        self.said = format!("{name} SAIU. PUBLIQUE PARA VALER PARA TODOS.");
        if all && !files.is_empty() {
            admin::get(&self.lib).ask(Cmd::Delete(files));
        }
        if all && stay > 0 {
            self.said = format!(
                "{name} SAIU. {} EM {OTHERS}: O ARQUIVO TRAZ OUTROS UNIVERSOS.",
                plural(stay, "LUTADOR FICOU", "LUTADORES FICARAM")
            );
        }
    }

    pub(super) fn raze_view(&self, s: &State, name: &str) -> View {
        let n = self.dwellers(s, name);
        let (files, stay) = all_of(s, &self.worlds(s), name);
        let some = plural(n, "LUTADOR", "LUTADORES");
        let mut lines = vec![
            line(
                "MANTER OS PERSONAGENS",
                &format!("{some} NO JOGO, EM {OTHERS}. VALE DEPOIS DE PUBLICAR"),
                main("MANTER", "raze_keep"),
            ),
            line(
                "APAGAR TUDO",
                "OS PERSONAGENS SAEM DO JOGO NA HORA E VÃO PARA A LIXEIRA",
                match files.is_empty() {
                    true => off(),
                    false => danger("APAGAR TUDO", "raze_all"),
                },
            ),
        ];
        if stay > 0 {
            lines.push(line(
                &plural(stay, "LUTADOR FICA", "LUTADORES FICAM"),
                &format!("O ARQUIVO TRAZ OUTROS UNIVERSOS. FICAM EM {OTHERS}"),
                off(),
            ));
        }
        let mut side = about(
            name,
            &some,
            "NOS DOIS CASOS, VOCÊ DIGITA ADM PARA CONFIRMAR.",
        );
        side["initial"] = json!(initial(name));
        View {
            lines,
            side,
            acts: vec![btn("CANCELAR", "back")],
            ..Default::default()
        }
    }

    pub(super) fn worlds_view(&self, s: &State) -> View {
        let all = self.worlds(s);
        let mut count: HashMap<String, usize> = HashMap::new();
        for e in fighters(s) {
            *count.entry(world(&all, e)).or_default() += 1;
        }
        let of = |n: &str| count.get(n).copied().unwrap_or(0);
        let say = |n: &str| plural(of(n), "LUTADOR", "LUTADORES");
        let q = admin::group_name(&self.query);
        let made = &self.draft.panel.made;
        let mut names: Vec<&String> = all.names.iter().filter(|n| n.contains(&q)).collect();
        // those in use first, then the owner's, then the ones that came with
        // the game
        names.sort_by_key(|n| (std::cmp::Reverse(of(n)), !made.contains(n), (*n).clone()));
        let cards = names
            .iter()
            .map(|n| self.card(n, n, &say(n), "", None, false));
        let cards: Vec<Value> = cards.collect();
        let mut acts = vec![main("NOVO UNIVERSO", "new_world")];
        let picked = self.picked.first().filter(|n| all.names.contains(n));
        let side = match picked {
            None => idle(
                "UNIVERSOS",
                "TOQUE EM UM PARA VER OS LUTADORES OU APAGAR. OS VAZIOS NÃO APARECEM PARA OS JOGADORES.",
            ),
            Some(n) => {
                if of(n) > 0 {
                    acts.push(btn("VER LUTADORES", "live_in"));
                }
                let ask = self.twice("raze", "APAGAR", "APAGAR MESMO?");
                acts.push(danger(ask, "raze"));
                let mut v = about(n, &say(n), "");
                v["initial"] = json!(initial(n));
                v
            }
        };
        View {
            empty: if cards.is_empty() { "NADA AQUI" } else { "" },
            cards,
            side,
            acts,
            ..Default::default()
        }
    }
}
