//! PREPARE FOR ONLINE: when the server's rules stop our fighter, offer a
//! copy that keeps to them ([`rugen_content::fit`]) and bring that one. A
//! fighter on the official blocklist is not offered one: it was blocked by
//! people, for what it is.

use std::collections::HashSet;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use rugen_content::Library;
use rugen_content::fit::{Change, Fit, copy_id};
use rugen_proto::{FairnessProfile, FighterDecl, Severity};

use crate::lang::{t, tf};

/// What the dialog says.
#[derive(Default)]
pub struct Say {
    pub title: String,
    pub body: String,
    pub primary: (String, String),
    pub secondary: Option<(String, String)>,
}

type Made = Result<(String, Fit), String>;

#[derive(Default)]
pub struct Fitting {
    /// Fingerprints asked about (once each).
    asked: HashSet<String>,
    /// Id and name of the fighter at hand.
    who: (String, String),
    say: Option<Say>,
    job: Option<Receiver<Made>>,
}

/// Does the analysis block it, or did `unfair` come from its own numbers?
fn wants(p: &FairnessProfile, unfair: bool) -> bool {
    let odd = |v: i32, base: i32| !(base * 3 / 4..=base * 7 / 5).contains(&v);
    p.flags.iter().any(|f| f.severity == Severity::Block)
        || unfair
            && (!(79.9..=125.1).contains(&p.power_score)
                || odd(p.life, 1000)
                || odd(p.attack, 100)
                || odd(p.defence, 100))
}

fn words<'a>(codes: impl Iterator<Item = &'a str>) -> String {
    let mut out: Vec<&str> = Vec::new();
    for code in codes {
        let w = crate::invite::concern_words(crate::invite::concern(code));
        if !out.contains(&w) {
            out.push(w);
        }
    }
    out.join(", ")
}

/// Before and after, and what it took.
fn done(name: &str, new: &str, fit: &Fit) -> Say {
    let power = |p: &FairnessProfile| format!("{:.0}", p.power_score);
    let mut body = vec![tf(
        "online.fit_power",
        &[("from", &power(&fit.before)), ("to", &power(&fit.after))],
    )];
    let codes = fit.changes.iter().filter_map(|c| match c {
        Change::Off { code, .. } | Change::Less { code, .. } => Some(code.as_str()),
        Change::Stat { .. } => None,
    });
    let gone = words(codes);
    if !gone.is_empty() {
        body.push(tf("online.fit_gone", &[("what", &gone)]));
    }
    if fit.changes.iter().any(|c| matches!(c, Change::Stat { .. })) {
        let three = |p: &FairnessProfile| {
            tf(
                "online.stats_life_attack_defence",
                &[
                    ("life", &p.life),
                    ("attack", &p.attack),
                    ("defence", &p.defence),
                ],
            )
        };
        body.push(format!("{} → {}.", three(&fit.before), three(&fit.after)));
    }
    if fit.after.blocked() {
        body.push(t("online.fit_not_enough").into());
    }
    Say {
        title: tf("online.fit_ready", &[("name", &name)]),
        body: body.join(" "),
        primary: (t("online.fit_use").into(), format!("fit:use:{new}")),
        secondary: Some((t("online.not_now").into(), "fit:no".into())),
    }
}

impl Fitting {
    /// Our pick, as the server judges it.
    pub fn look(&mut self, d: &FighterDecl, unfair: bool) {
        let Some(p) = d.profile.as_ref().filter(|p| wants(p, unfair)) else {
            return;
        };
        if self.busy()
            || copy_id(&d.id) == d.id
            || crate::official::blocked(&d.fingerprint).is_some()
            || !self.asked.insert(d.fingerprint.clone())
        {
            return;
        }
        let name = d.name.to_uppercase();
        let blocks = p.flags.iter().filter(|f| f.severity == Severity::Block);
        let mut why = words(blocks.map(|f| f.code.as_str()));
        if why.is_empty() {
            why = t("online.fit_unlike").into();
        }
        self.say = Some(Say {
            title: tf("online.fit_title", &[("name", &name)]),
            body: tf("online.fit_body", &[("why", &why)]),
            primary: (t("online.fit_make").into(), "fit:make".into()),
            secondary: Some((t("online.not_now").into(), "fit:no".into())),
        });
        self.who = (d.id.clone(), name);
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    pub fn make(&mut self, lib: &Library) {
        let (tx, rx) = channel();
        let (lib, id) = (lib.clone(), self.who.0.clone());
        let run = move || {
            let made = lib.online_copy(&id).map_err(|e| e.to_string());
            // prepared here, so the pick finds it ready
            if let Ok((new, _)) = &made
                && let Some(e) = lib.find_char(new)
            {
                let _ = crate::verify::prepare_verified(&lib, &e);
            }
            let _ = tx.send(made);
        };
        if std::thread::Builder::new()
            .name("online-copy".into())
            .spawn(run)
            .is_ok()
        {
            self.job = Some(rx);
            self.say = Some(Say {
                title: tf("online.fit_working", &[("name", &self.who.1)]),
                body: t("online.fit_working_body").into(),
                primary: (t("online.fit_hide").into(), "fit:no".into()),
                secondary: None,
            });
        }
    }

    /// The next thing to say, if any.
    pub fn step(&mut self) -> Option<Say> {
        if let Some(rx) = &self.job {
            let made = match rx.try_recv() {
                Ok(m) => m,
                Err(TryRecvError::Empty) => return self.say.take(),
                Err(TryRecvError::Disconnected) => Err("stopped".into()),
            };
            self.job = None;
            self.say = Some(match made {
                Ok((new, fit)) => done(&self.who.1, &new, &fit),
                Err(e) => {
                    log::warn!("online copy of {}: {e}", self.who.0);
                    Say {
                        title: t("online.fit_failed").into(),
                        body: e,
                        primary: (t("online.fit_hide").into(), "fit:no".into()),
                        secondary: None,
                    }
                }
            });
        }
        self.say.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rugen_proto::CheatFlag;

    fn decl(life: i32, score: f32, code: &str) -> FighterDecl {
        let flags = (!code.is_empty()).then(|| CheatFlag {
            code: code.into(),
            severity: Severity::Block,
            detail: String::new(),
        });
        FighterDecl {
            fingerprint: format!("{life}{score}{code}"),
            id: "X".into(),
            name: "x".into(),
            profile: Some(FairnessProfile {
                life,
                attack: 100,
                defence: 100,
                power_score: score,
                flags: flags.into_iter().collect(),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn offered_once_and_only_when_it_helps() {
        let mut f = Fitting::default();
        f.look(&decl(1000, 100.0, ""), true);
        assert!(f.step().is_none(), "the other one is the odd one");
        f.look(&decl(3000, 180.0, ""), false);
        assert!(f.step().is_none(), "nobody complained");
        f.look(&decl(3000, 180.0, ""), true);
        assert!(f.step().is_some());
        let d = decl(1000, 100.0, "long_pause");
        f.look(&d, false);
        assert_eq!(f.step().unwrap().primary.1, "fit:make");
        f.look(&d, false);
        assert!(f.step().is_none(), "asked already");
        let mut copy = decl(1000, 100.0, "regen");
        copy.id = "X-online".into();
        f.look(&copy, false);
        assert!(f.step().is_none());
    }
}
