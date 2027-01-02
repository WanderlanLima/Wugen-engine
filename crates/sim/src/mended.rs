//! Moves that never end because of a slip in the fighter's own text: mended
//! as the text is read, so nobody has to download the fighter again. An
//! entry only touches the state it names, and only where the lines are
//! exactly these; a corrected fighter is left alone.

use std::borrow::Cow;

struct Mend {
    state: i32,
    /// Lines in a row, without case, spaces at the ends or comments.
    old: &'static [&'static str],
    new: &'static [&'static str],
}

const MENDS: &[Mend] = &[
    // Mai's skill 3: without the comma gravity pulls for one tick only, and
    // she flies away for good
    Mend {
        state: 1200,
        old: &["type = veladd", "trigger1 = animelem = 9 > 0", "y = .35"],
        new: &["type = veladd", "trigger1 = animelem = 9, > 0", "y = .35"],
    },
    Mend {
        state: 1200,
        old: &[
            "trigger1 = animelem = 9 > 0",
            "trigger1 = vel y > 0 && pos y >= 0",
            "value = 1201",
        ],
        new: &[
            "trigger1 = animelem = 9, > 0",
            "trigger1 = vel y > 0 && pos y >= 0",
            "value = 1201",
        ],
    },
    // Kaido's super 2: only the computer could let go of the charge
    Mend {
        state: 1333,
        old: &[
            "triggerall = ailevel >0",
            "triggerall = time >= 0",
            "trigger1 = command != \"hold_c\"",
        ],
        new: &["triggerall = time >= 0", "trigger1 = command != \"hold_c\""],
    },
    // Broly's skill 3: he drags the other one to the wall at the speed of
    // the dash, which is none when the blow lands before the dash
    Mend {
        state: 1202,
        old: &["physics = n", "ctrl = 0", "sprpriority = -1"],
        new: &[
            "physics = n",
            "ctrl = 0",
            "velset = 15, 0",
            "sprpriority = -1",
        ],
    },
    // Yugi's super 2: one blow per card, for ever with none left
    yugi(1500),
    yugi(1501),
    yugi(1505),
];

const fn yugi(state: i32) -> Mend {
    Mend {
        state,
        old: &[
            "trigger1 = var(48) = 0",
            "trigger2 = helper(1502), movehit = 0",
        ],
        new: &[
            "trigger1 = var(48) <= 0",
            "trigger2 = helper(1502), movehit = 0",
            "trigger3 = numhelper(1502) = 0",
        ],
    }
}

fn bare(line: &str) -> &str {
    line.split(';').next().unwrap_or("").trim()
}

/// The number of a `[Statedef n]` line.
fn statedef(line: &str) -> Option<i32> {
    let l = bare(line).strip_prefix('[')?;
    let (word, rest) = l.split_at_checked(8)?;
    if !word.eq_ignore_ascii_case("statedef") {
        return None;
    }
    let rest = rest.trim_start();
    let end = rest
        .find(|c: char| !c.is_ascii_digit() && c != '-')
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// The text of a states file, with what is known to be wrong put right.
pub(crate) fn mend(text: &str) -> Cow<'_, str> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out: Vec<&str> = Vec::with_capacity(lines.len());
    let (mut state, mut mended, mut i) = (None, false, 0);
    while i < lines.len() {
        if let Some(n) = statedef(lines[i]) {
            state = Some(n);
        }
        let hit = MENDS.iter().find(|m| {
            state == Some(m.state)
                && lines.get(i..i + m.old.len()).is_some_and(|at| {
                    at.iter()
                        .zip(m.old)
                        .all(|(l, o)| bare(l).eq_ignore_ascii_case(o))
                })
        });
        if let Some(m) = hit {
            out.extend(m.new);
            i += m.old.len();
            mended = true;
        } else {
            out.push(lines[i]);
            i += 1;
        }
    }
    if mended {
        Cow::Owned(out.join("\n"))
    } else {
        Cow::Borrowed(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_slip_is_mended_in_its_own_state_only() {
        let blow =
            "[State 0]\r\ntype = VelAdd\r\ntrigger1 = AnimElem = 9 > 0 ; down\r\ny = .35\r\n";
        let text = format!("[Statedef 1200]\r\nanim = 1\r\n{blow}[Statedef 1201]\r\n{blow}");
        let got = mend(&text);
        assert_eq!(got.matches("animelem = 9, > 0").count(), 1, "{got}");
        assert_eq!(got.matches("AnimElem = 9 > 0").count(), 1, "{got}");
        let at = |s: &str| got.find(s).unwrap();
        assert!(at("animelem = 9, > 0") < at("1201"), "{got}");
        // what is right stays as it is, to the letter
        assert_eq!(mend(&got), got);
        let fine = "[Statedef 1333]\r\ntriggerall = time >= 0\r\n";
        assert!(matches!(mend(fine), Cow::Borrowed(t) if t == fine));
    }

    #[test]
    fn every_mend_still_reads_as_states() {
        for m in MENDS {
            let of = |l: &[&str]| format!("[Statedef {}]\n[State 0]\n{}\n", m.state, l.join("\n"));
            assert_ne!(mend(&of(m.old)), of(m.old), "{}", m.state);
            assert_eq!(mend(&of(m.new)), of(m.new), "{}", m.state);
            for l in m.new {
                if let Some((k, v)) = l.split_once('=')
                    && k.starts_with("trigger")
                {
                    rugen_cns::parser::compile(v).unwrap();
                }
            }
        }
    }
}
