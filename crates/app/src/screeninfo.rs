//! Character facts and match stats for the menu screens: the move list shown
//! by the pause menu (read from the character's `.cmd`), victory quotes for
//! the result screen (`[Quotes]` in its `.cns`), and a match-stats observer
//! that only reads the simulation (never feeds anything back into it).

use std::path::{Path, PathBuf};

use rugen_sim::World;

/// Where a move goes in the move list (in display order).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Super,
    Special,
    System,
    Movement,
    Combo,
    /// Plain attacks: one button, standing or with a held direction.
    Normal,
    /// What every fighter of a family does ([`mechanics`]).
    Mechanic,
}

impl Group {
    pub fn label(self) -> &'static str {
        crate::lang::t(match self {
            Group::Super => "moves.supers",
            Group::Special => "moves.specials",
            Group::System => "moves.system",
            Group::Movement => "moves.movement",
            Group::Combo => "moves.combos",
            Group::Normal => "moves.normals",
            Group::Mechanic => "moves.mechanics",
        })
    }
}

/// A piece of a move's notation: arrows / words, or a button drawn as a key cap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Text(String),
    Button(String),
}

/// One move for display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    pub name: String,
    /// The notation as plain text, e.g. `↓↘→ X` or `HOLD ↓ + A`.
    pub notation: String,
    /// The same notation in pieces (buttons apart for key caps).
    pub parts: Vec<Part>,
    pub group: Group,
    /// Power the move asks for, e.g. `2 BARS`.
    pub cost: Option<String>,
    /// What it does, in a line or two (mechanics only).
    pub note: Option<&'static str>,
}

/// Strip a `;` comment and surrounding blanks.
fn strip(line: &str) -> &str {
    line.split(';').next().unwrap_or("").trim()
}

fn unquote(s: &str) -> String {
    s.trim().trim_matches('"').trim().to_string()
}

/// `key = value` entries of the `[Files]` group of a character .def.
fn def_files(def: &Path) -> Vec<(String, String)> {
    let Ok(text) = read_lossy(def) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut in_files = false;
    for raw in text.lines() {
        let line = strip(raw);
        if line.starts_with('[') {
            in_files = line.eq_ignore_ascii_case("[files]");
            continue;
        }
        if in_files && let Some((k, v)) = line.split_once('=') {
            out.push((k.trim().to_ascii_lowercase(), unquote(v)));
        }
    }
    out
}

/// A text file from disk or from inside a `.rgc` content file (characters
/// are loaded from `cache/rgc/chars/x.rgc/x.def`, never from a plain folder).
fn read_lossy(p: &Path) -> std::io::Result<String> {
    rugen_formats::vfs::read(p)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .map_err(|e| std::io::Error::other(e.to_string()))
}

/// Resolve a file named in a .def relative to the character folder
/// (case-insensitive, `\` accepted, inside content files too); a bare file
/// name found anywhere in the folder is the last resort.
fn resolve(def: &Path, name: &str) -> Option<PathBuf> {
    let dir = def.parent()?;
    if let Some(p) = rugen_formats::vfs::resolve(dir, name) {
        return Some(p);
    }
    let base = name.replace('\\', "/");
    let want = base.rsplit('/').next()?;
    rugen_formats::vfs::read_dir(dir)
        .into_iter()
        .find(|(n, is_dir)| !is_dir && n.eq_ignore_ascii_case(want))
        .map(|(n, _)| dir.join(n))
}

/// The character's command file.
pub fn cmd_path(def: &Path) -> Option<PathBuf> {
    let files = def_files(def);
    let name = files.iter().find(|(k, _)| k == "cmd")?.1.clone();
    resolve(def, &name)
}

fn arrow(t: &str) -> Option<&'static str> {
    // directions are upper case, buttons lower case (`B` back, `b` button)
    Some(match t {
        "U" => "↑",
        "D" => "↓",
        "F" => "→",
        "B" => "←",
        "UF" => "↗",
        "DF" => "↘",
        "UB" => "↖",
        "DB" => "↙",
        _ => return None,
    })
}

/// Push a text piece, merged into a text piece before it.
fn push_text(parts: &mut Vec<Part>, t: &str) {
    if t.is_empty() {
        return;
    }
    if let Some(Part::Text(prev)) = parts.last_mut() {
        prev.push(' ');
        prev.push_str(t);
    } else {
        parts.push(Part::Text(t.to_string()));
    }
}

/// One MUGEN command string in pieces: `~D, DF, F, x` → `↓↘→` `[X]`;
/// `/$D` → `HOLD ↓`; `/s` → `HOLD` `[S]`; `a+b` → `[A]` `+` `[B]`.
pub fn command_parts(cmd: &str) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    let mut run = String::new();
    for tok in cmd.split(',') {
        let tok = tok.trim();
        let prefix: String = tok
            .chars()
            .take_while(|c| "~$/>".contains(*c) || c.is_ascii_digit())
            .collect();
        let core = tok[prefix.len()..].trim();
        if core.is_empty() {
            continue;
        }
        let hold = prefix.contains('/');
        let pieces: Vec<&str> = core.split('+').map(str::trim).collect();
        let dirs_only = pieces
            .iter()
            .all(|p| arrow(p.trim_start_matches(['~', '$', '/', '>'])).is_some());
        if dirs_only && pieces.len() == 1 && !hold {
            run.push_str(arrow(pieces[0].trim_start_matches(['~', '$', '/', '>'])).unwrap_or(""));
            continue;
        }
        push_text(&mut parts, &std::mem::take(&mut run));
        if hold {
            push_text(&mut parts, "HOLD");
        }
        for (i, p) in pieces.iter().enumerate() {
            let p = p.trim_start_matches(['~', '$', '/', '>']);
            if i > 0 {
                push_text(&mut parts, "+");
            }
            match arrow(p) {
                Some(a) => push_text(&mut parts, a),
                None => parts.push(Part::Button(p.to_ascii_uppercase())),
            }
        }
    }
    push_text(&mut parts, &run);
    parts
}

/// Plain-text form of notation pieces.
pub fn parts_text(parts: &[Part]) -> String {
    parts
        .iter()
        .map(|p| match p {
            Part::Text(t) | Part::Button(t) => t.as_str(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Rename every button piece (`A` → the player's key) and rebuild the
/// plain-text notation.
pub fn relabel(moves: &mut [Move], label: impl Fn(&str) -> String) {
    for m in moves {
        for p in &mut m.parts {
            if let Part::Button(b) = p {
                *b = label(b);
            }
        }
        m.notation = parts_text(&m.parts);
    }
}

/// MUGEN command notation → arrows and buttons: `~D, DF, F, x` → `↓↘→ X`.
#[cfg(test)]
fn notation(cmd: &str) -> String {
    parts_text(&command_parts(cmd))
}

/// How command `name` of the fighter `def` is done: the first way there is
/// with one button, else the first.
pub fn motion(def: &Path, name: &str) -> String {
    let text = cmd_path(def).and_then(|p| read_lossy(&p).ok());
    let (mut named, mut first) = (false, String::new());
    for line in text.unwrap_or_default().lines().map(strip) {
        if line.starts_with('[') {
            named = false;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k.trim().to_ascii_lowercase().as_str() {
            "name" => named = unquote(v).eq_ignore_ascii_case(name),
            "command" if named => {
                let parts = command_parts(v.trim());
                let buttons = parts.iter().filter(|p| matches!(p, Part::Button(_)));
                if buttons.count() == 1 {
                    return parts_text(&parts);
                }
                if first.is_empty() {
                    first = parts_text(&parts);
                }
            }
            _ => {}
        }
    }
    first
}

/// `TripleKFPalm` / `QCF_x` → `TRIPLE K F PALM` / `QCF X` (fallback when a block has no title).
fn pretty(name: &str) -> String {
    let mut out = String::new();
    let mut prev_lower = false;
    for c in name.chars() {
        if c == '_' || c == '-' {
            out.push(' ');
            prev_lower = false;
            continue;
        }
        if c.is_ascii_uppercase() && prev_lower {
            out.push(' ');
        }
        prev_lower = c.is_ascii_lowercase();
        out.push(c.to_ascii_uppercase());
    }
    out.trim().to_string()
}

/// `command = "x"` references of a trigger line (not `command != "x"`).
fn command_refs(line: &str) -> Vec<String> {
    let low = line.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut rest = low.as_str();
    while let Some(i) = rest.find("command") {
        rest = &rest[i + 7..];
        let r = rest.trim_start();
        if let Some(r) = r.strip_prefix('=')
            && let Some(start) = r.find('"')
            && r[..start].trim().is_empty()
            && let Some(len) = r[start + 1..].find('"')
        {
            out.push(r[start + 1..start + 1 + len].to_string());
        }
    }
    out
}

/// `power >= N` / `power > N` threshold, or `power = N` (a full-bar check:
/// `None` threshold, `true`) of a trigger line.
fn power_check(line: &str, max: i32) -> (Option<i32>, bool) {
    let low = line.to_ascii_lowercase();
    let mut threshold = None;
    let mut full = low.contains("powermax");
    let mut rest = low.as_str();
    while let Some(i) = rest.find("power") {
        let before = rest[..i].chars().last();
        rest = &rest[i + 5..];
        if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == ',') {
            continue;
        }
        let r = rest.trim_start();
        let (op, r) = if let Some(r) = r.strip_prefix(">=") {
            (">=", r)
        } else if let Some(r) = r.strip_prefix('>') {
            (">", r)
        } else if let Some(r) = r.strip_prefix('=') {
            ("=", r)
        } else {
            continue;
        };
        // a share of the full bar: `power >= (powermax / 2.0)`
        let r = r.trim_start_matches([' ', '(']);
        if let Some(share) = r.strip_prefix("powermax") {
            let share = share.trim_start().strip_prefix('/').map(|d| {
                let d = d.trim_start();
                let end = d
                    .find(|c: char| !c.is_ascii_digit() && c != '.')
                    .unwrap_or(d.len());
                d[..end].parse::<f32>().unwrap_or(1.0).max(1.0)
            });
            if op != "=" {
                threshold = threshold.max(Some((max as f32 / share.unwrap_or(1.0)) as i32));
            }
            continue;
        }
        let digits: String = r
            .trim_start()
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        let Ok(n) = digits.parse::<i32>() else {
            continue;
        };
        if op == "=" {
            full |= n >= 1000;
        } else {
            threshold = Some(threshold.unwrap_or(0).max(n));
        }
    }
    (threshold, full)
}

/// `2000` → `2 BARS`, `1000` → `1 BAR`, `2500` → `2.5 BARS`.
fn bars(power: i32) -> String {
    let tenths = (power + 50) / 100;
    let n = if tenths % 10 == 0 {
        (tenths / 10).to_string()
    } else {
        format!("{}.{}", tenths / 10, tenths % 10)
    };
    format!("{n} {}", if tenths == 10 { "BAR" } else { "BARS" })
}

/// A `[State -1]` block as far as the move list cares.
#[derive(Default)]
struct Block {
    title: String,
    kind: String,
    /// `triggerall` command checks: each entry is one requirement, its
    /// strings the alternatives (`command = "a" || command = "b"`).
    all: Vec<Vec<String>>,
    /// `triggerN` command checks by N.
    numbered: std::collections::BTreeMap<u32, Vec<Vec<String>>>,
    power: Option<i32>,
    /// Power checks of one `triggerN` (its own move's cost / super group).
    numbered_power: std::collections::BTreeMap<u32, i32>,
    full: bool,
    /// Tag-team / partner system block.
    tag: bool,
    /// Every `triggerN` there is, and those that need a partner.
    ways: std::collections::BTreeSet<u32>,
    tag_ways: std::collections::BTreeSet<u32>,
}

fn is_tag_title(title: &str) -> bool {
    let t = title.to_ascii_lowercase();
    ["partner", "tag", "quick change", "cross"]
        .iter()
        .any(|w| t.contains(w))
}

/// The moves of a `.cmd`: every `[State -1, Title]` block that changes state
/// on a command, with all the commands it checks combined (`holddown` +
/// `a` → `HOLD ↓ + [A]`), grouped (supers by their power check, specials,
/// system S-button moves, movement, combos) in display order. Tag-team
/// system blocks and plain normals are left out.
pub fn parse_moves(text: &str) -> Vec<Move> {
    let mut commands: Vec<(String, String)> = Vec::new();
    let mut blocks: Vec<Block> = Vec::new();
    // `[Data] power`: the full bar
    let power_max = text
        .lines()
        .map(|l| strip(l).to_ascii_lowercase())
        .find_map(|l| {
            let (k, v) = l.split_once('=')?;
            (k.trim() == "power").then(|| v.trim().parse::<i32>().ok())?
        })
        .filter(|p| *p > 0)
        .unwrap_or(3000);
    enum Sec {
        None,
        Command,
        State,
    }
    let mut sec = Sec::None;
    // the last `[Statedef]` header was state -1 (its `[State N]` blocks follow)
    let mut in_minus_one = false;
    let mut cur_name = String::new();
    let mut cur_cmd = String::new();
    for raw in text.lines() {
        let line = strip(raw);
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            if matches!(sec, Sec::Command) && !cur_name.is_empty() {
                commands.push((std::mem::take(&mut cur_name), std::mem::take(&mut cur_cmd)));
            }
            cur_name.clear();
            cur_cmd.clear();
            let inner = line.trim_matches(['[', ']']).trim();
            let lower = inner.to_ascii_lowercase();
            // `[Statedef N]` opens a state; the controllers after it belong to
            // it until the next header. `[State -1, name]` is a controller of
            // state -1 too (older files). Anything else ends a state.
            let head = lower.split(',').next().unwrap_or("").trim();
            if lower == "command" {
                in_minus_one = false;
                sec = Sec::Command;
            } else if let Some(n) = head.strip_prefix("statedef") {
                in_minus_one = n.trim() == "-1";
                sec = Sec::None;
            } else if is_state_controller(head, in_minus_one) {
                let title = inner
                    .split_once(',')
                    .map(|(_, t)| t.trim().to_string())
                    .unwrap_or_default();
                blocks.push(Block {
                    tag: is_tag_title(&title),
                    title,
                    ..Default::default()
                });
                sec = Sec::State;
            } else {
                in_minus_one = false;
                sec = Sec::None;
            }
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        match sec {
            Sec::Command if key == "name" => cur_name = unquote(v),
            Sec::Command if key == "command" => cur_cmd = v.trim().to_string(),
            Sec::State if key == "type" => {
                if let Some(b) = blocks.last_mut() {
                    b.kind = v.trim().to_ascii_lowercase();
                }
            }
            Sec::State if key.starts_with("trigger") => {
                let Some(b) = blocks.last_mut() else { continue };
                let low = line.to_ascii_lowercase();
                // a move that needs a partner (`NumPartner`, `Partner, StateNo`,
                // `teammode = Simul`); `!NumPartner || ...` guards solo moves
                if !low.contains("!numpartner")
                    && (low.contains("partner") || low.contains("teammode ="))
                {
                    // (one way in of several: the others are still its own)
                    match key[7..].trim().parse::<u32>() {
                        Ok(n) => {
                            b.tag_ways.insert(n);
                        }
                        Err(_) => b.tag = true,
                    }
                }
                if let Ok(n) = key[7..].trim().parse::<u32>() {
                    b.ways.insert(n);
                }
                let mut refs = command_refs(line);
                // the BEYOND JUMP template: `x` alone is the computer's way
                if refs.len() > 1 && low.contains("cond(var(59) != 0, (command") {
                    refs.remove(0);
                }
                if !refs.is_empty() {
                    let reqs: Vec<Vec<String>> = if low.contains("||") {
                        vec![refs]
                    } else {
                        refs.into_iter().map(|r| vec![r]).collect()
                    };
                    let rest = &key[7..];
                    if rest == "all" {
                        b.all.extend(reqs);
                    } else if let Ok(n) = rest.trim().parse::<u32>() {
                        b.numbered.entry(n).or_default().extend(reqs);
                    }
                }
                let (th, full) = if low.contains("cond(var(59) != 0, (power") {
                    (None, false)
                } else {
                    power_check(line, power_max)
                };
                if let Some(t) = th {
                    // a numbered trigger's power check is its own; `triggerall`
                    // applies to every move of the block
                    let rest = &key[7..];
                    match rest.trim().parse::<u32>() {
                        Ok(n) if rest != "all" => {
                            let p = b.numbered_power.entry(n).or_insert(t);
                            *p = (*p).max(t);
                        }
                        _ => b.power = Some(b.power.unwrap_or(0).max(t)),
                    }
                }
                b.full |= full;
            }
            _ => {}
        }
    }
    if matches!(sec, Sec::Command) && !cur_name.is_empty() {
        commands.push((cur_name, cur_cmd));
    }
    let find = |name: &str| {
        commands
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, c)| c.clone())
    };
    let mut moves: Vec<Move> = Vec::new();
    for b in blocks {
        let tag = b.tag || (!b.ways.is_empty() && b.ways == b.tag_ways);
        if tag || !matches!(b.kind.as_str(), "changestate" | "selfstate") {
            continue;
        }
        // each `triggerN` is a way into the state (MUGEN ORs them): its own
        // move under the block's title; a block without one is one move
        let groups: Vec<(Option<u32>, Vec<Vec<String>>)> = if b.numbered.is_empty() {
            vec![(None, Vec::new())]
        } else {
            b.numbered
                .iter()
                .filter(|(k, _)| !b.tag_ways.contains(k))
                .map(|(k, v)| (Some(*k), v.clone()))
                .collect()
        };
        // no way in without power, whichever `triggerN`: the least one asks
        let least = if b.numbered.is_empty() && b.numbered_power.len() == b.ways.len() {
            b.numbered_power.values().min().copied()
        } else {
            None
        };
        for (key, group) in groups {
            let mut reqs = b.all.clone();
            reqs.extend(group);
            let own = key.map_or(least, |k| b.numbered_power.get(&k).copied());
            let power = match (b.power, own) {
                (Some(a), Some(c)) => Some(a.max(c)),
                (a, c) => a.or(c),
            };
            // each requirement in pieces; alternatives join with ` / `
            let mut pieces: Vec<Vec<Part>> = Vec::new();
            let mut first_name = String::new();
            for alts in &reqs {
                let mut alt_parts: Vec<Vec<Part>> = Vec::new();
                for a in alts {
                    if let Some(c) = find(a) {
                        if first_name.is_empty() {
                            first_name = a.clone();
                        }
                        alt_parts.push(command_parts(&c));
                    }
                }
                let mut joined: Vec<Part> = Vec::new();
                for (i, p) in alt_parts.into_iter().enumerate() {
                    if i > 0 {
                        push_text(&mut joined, "/");
                    }
                    for part in p {
                        match part {
                            Part::Text(t) => push_text(&mut joined, &t),
                            b => joined.push(b),
                        }
                    }
                }
                if !joined.is_empty() && !pieces.contains(&joined) {
                    pieces.push(joined);
                }
            }
            if pieces.is_empty() {
                continue;
            }
            let has_button = |p: &Vec<Part>| p.iter().any(|x| matches!(x, Part::Button(_)));
            // held directions and motions first, then the buttons
            pieces.sort_by_key(has_button);
            let mut parts: Vec<Part> = Vec::new();
            for (i, p) in pieces.iter().enumerate() {
                // a motion runs straight into its button (`↓↘→ [C]`); a held
                // direction or a second command joins with `+`
                let motion = i > 0
                    && pieces[i - 1].len() == 1
                    && matches!(&pieces[i - 1][0], Part::Text(t) if !t.starts_with("HOLD") && t.chars().count() > 1);
                if i > 0 && !motion {
                    push_text(&mut parts, "+");
                }
                for part in p.iter().cloned() {
                    match part {
                        Part::Text(t) => push_text(&mut parts, &t),
                        b => parts.push(b),
                    }
                }
            }
            let buttons: Vec<&str> = parts
                .iter()
                .filter_map(|p| match p {
                    Part::Button(b) => Some(b.as_str()),
                    _ => None,
                })
                .collect();
            let dirs: usize = parts
                .iter()
                .map(|p| match p {
                    Part::Text(t) => t.chars().filter(|c| "↑↓→←↗↘↖↙".contains(*c)).count(),
                    _ => 0,
                })
                .sum();
            let single_button = buttons.len() == 1 && dirs == 0;
            // only held directions and one button: a crouching / standing normal
            let held_only = pieces.iter().all(|p| {
                if has_button(p) {
                    p.len() == 1
                } else {
                    matches!(p.as_slice(), [Part::Text(t)] if t.starts_with("HOLD"))
                }
            });
            let title = b.title.to_ascii_uppercase();
            let uses_s = buttons.iter().any(|b| b.eq_ignore_ascii_case("s"));
            let group = if uses_s {
                Group::System
            } else if power.is_some_and(|p| p >= 1000) {
                Group::Super
            } else if buttons.is_empty() {
                if dirs < 2 {
                    continue;
                }
                Group::Movement
            } else if title.contains("COMBO") && dirs == 0 {
                Group::Combo
            } else if single_button || (buttons.len() == 1 && held_only && !title.contains("THROW"))
            {
                // `STAND LIGHT PUNCH`, crouching ones (`HOLD ↓ + [X]`)
                Group::Normal
            } else {
                Group::Special
            };
            if uses_s && b.full {
                push_text(&mut parts, "AT FULL POWER");
            }
            let notation = parts_text(&parts);
            let name = match (group, notation.as_str()) {
                (Group::Movement, "→→") => "RUN".to_string(),
                (Group::Movement, "←←") => "BACK DASH".to_string(),
                (Group::Normal, _) if title.is_empty() => crate::lang::t("moves.attack").into(),
                _ if title.is_empty() => pretty(&first_name),
                _ => title,
            };
            // the same input again under the same name (or a mode variant of
            // it: `RUN AWAKENING`, `COMBO 1 BIJUU MODE`) is listed once
            // (an untitled block repeating a listed input adds nothing either)
            let untitled = b.title.is_empty();
            if moves.iter().any(|m| {
                (m.name == name && m.notation == notation)
                    || (m.notation == notation
                        && (untitled || name.starts_with(&format!("{} ", m.name))))
            }) {
                continue;
            }
            moves.push(Move {
                cost: power.filter(|p| *p >= 50).map(bars),
                note: None,
                name,
                notation,
                parts,
                group,
            });
        }
    }
    moves.sort_by_key(|m| m.group);
    moves
}

/// A `[State ...]` header that holds a controller of state -1: `[State -1,
/// name]` anywhere, or any `[State ...]` (`[State 0]`, `[State 0, name]`,
/// `[State 0 palfx rgb]`) while a `[Statedef -1]` is open. The simulator reads
/// the same way: the controllers after a `[Statedef]` belong to it.
fn is_state_controller(head: &str, in_minus_one: bool) -> bool {
    let Some(n) = head.strip_prefix("state") else {
        return false;
    };
    n.trim() == "-1" || in_minus_one
}

/// The move list of a character .def and the command file's name. The moves
/// are triggered from state -1, which a character may define in its command
/// file or in its `.cns` (`[Statedef -1]` there is the common case): read the
/// same state files the simulator loads, in the same order.
pub fn move_list(def: &Path) -> (String, Vec<Move>) {
    let Some(cmd) = cmd_path(def) else {
        return (String::new(), Vec::new());
    };
    let name = cmd
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_default();
    let files = def_files(def);
    let mut text = read_lossy(&cmd).unwrap_or_default();
    let mut seen = vec![cmd];
    let keys = [
        "cns", "st", "st1", "st2", "st3", "st4", "st5", "st6", "st7", "st8", "st9", "stcommon",
    ];
    for key in keys {
        let Some((_, v)) = files.iter().find(|(k, _)| k == key) else {
            continue;
        };
        let Some(path) = resolve(def, v) else {
            continue;
        };
        if seen.contains(&path) {
            continue;
        }
        if let Ok(t) = read_lossy(&path) {
            text.push('\n');
            text.push_str(&t);
        }
        seen.push(path);
    }
    let mut moves = parse_moves(&text);
    for m in &mut moves {
        plain_holds(m);
    }
    let runs = moves.iter().any(|m| m.group == Group::Movement);
    // (its own run, from state -1, is already listed)
    moves.extend(
        mechanics(&text)
            .into_iter()
            .filter(|m| !runs || m.notation != "→→"),
    );
    (name, moves)
}

/// `HOLD ↓ + [A]` as players write it, `↓ + [A]`; a held button in the
/// player's language.
fn plain_holds(m: &mut Move) {
    let old = std::mem::take(&mut m.parts);
    for (i, p) in old.iter().enumerate() {
        let Part::Text(whole) = p else {
            m.parts.push(p.clone());
            continue;
        };
        let mut t = whole.clone();
        for d in ["↓", "↑", "→", "←", "↘", "↙", "↗", "↖"] {
            t = t.replace(&format!("HOLD {d}"), d);
        }
        if t != *whole
            && !t.trim_end().ends_with('+')
            && matches!(old.get(i + 1), Some(Part::Button(_)))
        {
            t.push_str(" +");
        }
        m.parts
            .push(Part::Text(t.replace("HOLD", crate::lang::t("moves.hold"))));
    }
    m.notation = parts_text(&m.parts);
}

/// The mechanics shared by the fighters built on the BEYOND JUMP template,
/// told apart by the template's own states: no file of theirs explains them.
/// Empty for any other fighter; one the fighter lacks is left out.
fn mechanics(text: &str) -> Vec<Move> {
    use crate::lang::{t, tf};
    let lines: Vec<String> = text
        .lines()
        .map(|l| {
            let l: String = strip(l).chars().filter(|c| !c.is_whitespace()).collect();
            l.to_ascii_lowercase()
        })
        .collect();
    let has = |l: &str| lines.iter().any(|x| x == l);
    // `[Statedef 99614]`, or with a title: `[Statedef 99614 < awakening]`
    let is_state = |l: &str, n: u32| {
        l.strip_prefix("[statedef")
            .and_then(|l| l.strip_prefix(&n.to_string()))
            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_digit()))
    };
    let state = |n: u32| lines.iter().any(|l| is_state(l, n));
    // the state that holds the fighter's class and second form
    let Some(core) = lines.iter().position(|l| is_state(l, 30990)) else {
        return Vec::new();
    };
    if !has("name=\"superdash\"") || !state(99614) || !state(99100) {
        return Vec::new();
    }
    let set = |var: &str| {
        let own = lines[core + 1..]
            .iter()
            .take_while(|l| !l.starts_with("[statedef"));
        own.filter_map(|l| l.strip_prefix("trigger1=")?.strip_prefix(var))
            .find_map(|v| v.strip_prefix(":=")?.parse::<i32>().ok())
    };
    let key = |b: &str| Part::Button(b.to_ascii_uppercase());
    let dir = |d: &str| Part::Text(format!("{d} +"));
    let mut out = Vec::new();
    let mut add = |on: bool, name: String, parts: Vec<Part>, note: &'static str| {
        if on {
            out.push(Move {
                name,
                notation: parts_text(&parts),
                parts,
                group: Group::Mechanic,
                cost: None,
                note: Some(note),
            });
        }
    };
    let class = match set("var(1)") {
        Some(1) => Some(("CASTER", t("moves.m_class_caster"))),
        Some(2) => Some(("FIGHTER", t("moves.m_class_fighter"))),
        Some(3) => Some(("HUNTER", t("moves.m_class_hunter"))),
        Some(4) => Some(("TANKER", t("moves.m_class_tanker"))),
        Some(5) => Some(("RANGER", t("moves.m_class_ranger"))),
        Some(6) => Some(("WARRIOR", t("moves.m_class_warrior"))),
        _ => None,
    };
    if let Some((class, note)) = class {
        add(
            true,
            tf("moves.m_class", &[("class", &class)]),
            Vec::new(),
            note,
        );
    }
    add(
        true,
        t("moves.m_awakening").into(),
        vec![key("x")],
        t("moves.m_awakening_desc"),
    );
    add(
        state(99616),
        t("moves.m_awakening_now").into(),
        vec![key("x"), Part::Text("+".into()), key("s")],
        t("moves.m_awakening_now_desc"),
    );
    add(
        set("var(3)").is_some_and(|form| form > 0),
        t("moves.m_transform").into(),
        vec![dir("↓"), key("x")],
        t("moves.m_transform_desc"),
    );
    add(
        state(115),
        t("moves.m_charge").into(),
        vec![key("s")],
        t("moves.m_charge_desc"),
    );
    add(
        state(99685),
        t("moves.m_breaker").into(),
        vec![key("s")],
        t("moves.m_breaker_desc"),
    );
    add(
        state(105),
        t("moves.m_dodge").into(),
        vec![key("z")],
        t("moves.m_dodge_desc"),
    );
    add(
        state(99600),
        t("moves.m_parry").into(),
        vec![dir("↓"), key("z")],
        t("moves.m_parry_desc"),
    );
    add(
        state(98600),
        t("moves.m_pushback").into(),
        vec![key("a"), Part::Text("+".into()), key("b")],
        t("moves.m_pushback_desc"),
    );
    add(
        state(112),
        t("moves.m_grab").into(),
        vec![key("y")],
        t("moves.m_grab_desc"),
    );
    add(
        state(60),
        t("moves.m_super_dash").into(),
        vec![dir("→"), key("s")],
        t("moves.m_super_dash_desc"),
    );
    add(
        state(46),
        t("moves.m_super_jump").into(),
        vec![Part::Text("↓↑".into())],
        t("moves.m_super_jump_desc"),
    );
    add(
        state(100),
        t("moves.m_run").into(),
        vec![Part::Text("→→".into())],
        t("moves.m_run_desc"),
    );
    add(
        state(109),
        t("moves.m_backjump").into(),
        vec![Part::Text("↓↙←".into()), key("z")],
        t("moves.m_backjump_desc"),
    );
    add(
        state(80),
        t("moves.m_taunt").into(),
        vec![dir("↓"), key("s")],
        t("moves.m_taunt_desc"),
    );
    out
}

/// `victoryN` lines of the undecorated `[Quotes]` group of the character's files.
pub fn victory_quotes(def: &Path) -> Vec<String> {
    let mut files: Vec<PathBuf> = def_files(def)
        .into_iter()
        .filter(|(k, _)| k == "cns" || k.starts_with("st"))
        .filter_map(|(_, v)| resolve(def, &v))
        .collect();
    files.insert(0, def.to_path_buf());
    for f in files {
        let Ok(text) = read_lossy(&f) else { continue };
        let mut quotes = Vec::new();
        let mut inside = false;
        for raw in text.lines() {
            let line = raw.trim();
            if line.starts_with('[') {
                inside = strip(line).eq_ignore_ascii_case("[quotes]");
                continue;
            }
            if !inside {
                continue;
            }
            // quotes may contain ';' inside the string: only cut comments after the closing quote
            if let Some((k, v)) = line.split_once('=')
                && k.trim().to_ascii_lowercase().starts_with("victory")
            {
                let v = v.trim();
                let q = match v.strip_prefix('"') {
                    Some(r) => r.split('"').next().unwrap_or("").to_string(),
                    None => strip(v).to_string(),
                };
                if !q.trim().is_empty() {
                    quotes.push(q.trim().to_string());
                }
            }
        }
        if !quotes.is_empty() {
            return quotes;
        }
    }
    Vec::new()
}

/// Read-only match observer: rounds, best combo, damage, time and supers per side.
#[derive(Clone, Debug, Default)]
pub struct MatchStats {
    pub max_combo: [i32; 2],
    pub damage: [i32; 2],
    pub supers: [u32; 2],
    /// Most damage in one combo, counter hits and critical hits.
    pub best_damage: [i32; 2],
    pub counters: [u32; 2],
    pub criticals: [u32; 2],
    life_max: [i32; 2],
    combo_damage: [i32; 2],
    countering: [bool; 2],
    /// Ticks of live fighting (round state 2).
    pub ticks: u32,
    last_life: [i32; 2],
    last_power: [i32; 2],
    started: bool,
}

impl MatchStats {
    /// Root players (helpers excluded) of both sides.
    fn roots(w: &World) -> Option<[usize; 2]> {
        let mut it = w
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.helper_index == 0);
        let a = it.next()?.0;
        let b = it.next()?.0;
        Some([a, b])
    }

    /// Look at the world after a simulation step.
    pub fn observe(&mut self, w: &World) {
        let Some(roots) = Self::roots(w) else { return };
        let life = roots.map(|i| w.players[i].life);
        let power = roots.map(|i| w.players[i].power);
        if !self.started {
            self.started = true;
            self.last_life = life;
            self.last_power = power;
        }
        #[allow(clippy::needless_range_loop)]
        for side in 0..2 {
            let other = 1 - side;
            // damage dealt by `side` = life the other side lost (new rounds refill it)
            let lost = self.last_life[other] - life[other];
            if lost > 0 {
                self.damage[side] += lost;
            }
            let hits = w.players[roots[other]].received_hits;
            self.combo_damage[side] = if hits > 0 {
                self.combo_damage[side] + lost.max(0)
            } else {
                0
            };
            self.best_damage[side] = self.best_damage[side].max(self.combo_damage[side]);
            let p = &w.players[roots[side]];
            let counter = p.counter_hit && p.mctype == rugen_sim::hit::MoveContact::Hit;
            self.counters[side] += u32::from(counter && !self.countering[side]);
            self.countering[side] = counter;
            self.life_max[side] = p.life_max;
            self.max_combo[side] = self.max_combo[side].max(hits);
            if self.last_power[side] - power[side] >= 1000 {
                self.supers[side] += 1;
            }
        }
        for e in &w.events {
            if let rugen_sim::world::Event::Announce { side, kind } = e
                && *kind == rugen_sim::stun::Announce::Critical
                && let Some(n) = self.criticals.get_mut(*side)
            {
                *n += 1;
            }
        }
        if w.round.round_state() == 2 {
            self.ticks += 1;
        }
        self.last_life = life;
        self.last_power = power;
    }

    /// Damage `side` dealt, in whole lives of the other one.
    pub fn lives(&self, side: usize) -> f32 {
        self.damage[side] as f32 / self.life_max[1 - side].max(1) as f32
    }

    /// The full report: a label, then `side`'s number and the other's.
    pub fn full_rows(&self, side: usize, wins: [u8; 2]) -> Vec<(String, [String; 2])> {
        let both = |v: [String; 2]| [v[side].clone(), v[1 - side].clone()];
        let ints = |v: [i32; 2]| both(v.map(|n| n.max(0).to_string()));
        let uints = |v: [u32; 2]| both(v.map(|n| n.to_string()));
        let secs = self.ticks / 60;
        let time = format!("{}:{:02}", secs / 60, secs % 60);
        [
            ("result.row_rounds", both(wins.map(|n| n.to_string()))),
            ("result.row_max_combo", ints(self.max_combo)),
            ("result.row_max_damage", ints(self.best_damage)),
            ("result.row_damage", ints(self.damage)),
            ("result.row_counters", uints(self.counters)),
            ("result.row_criticals", uints(self.criticals)),
            ("result.row_supers", uints(self.supers)),
            ("result.row_time", [String::new(), time]),
        ]
        .into_iter()
        .map(|(k, v)| (crate::lang::t(k).to_string(), v))
        .collect()
    }

    /// `(label, value)` rows for `side`'s match report.
    pub fn rows(&self, side: usize, wins: [u8; 2]) -> Vec<(String, String)> {
        let secs = self.ticks / 60;
        vec![
            (
                "ROUNDS".into(),
                format!("{} - {}", wins[side], wins[1 - side]),
            ),
            (
                "MAX COMBO".into(),
                match self.max_combo[side].max(0) {
                    1 => "1 HIT".to_string(),
                    n => format!("{n} HITS"),
                },
            ),
            ("DAMAGE DEALT".into(), self.damage[side].to_string()),
            ("TIME".into(), format!("{}:{:02}", secs / 60, secs % 60)),
            ("SUPERS".into(), self.supers[side].to_string()),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notation_turns_motions_into_arrows() {
        assert_eq!(notation("~D, DF, F, x"), "↓↘→ X");
        assert_eq!(notation("F, F, a+b"), "→→ A + B");
        assert_eq!(notation("$F,x"), "→ X");
        assert_eq!(notation("~D, DB, B, D, DB, B, x"), "↓↙←↓↙← X");
        assert_eq!(notation("/$D"), "HOLD ↓");
        assert_eq!(notation("/s"), "HOLD S");
        // `B` is back, `b` the button
        assert_eq!(notation("B, b"), "← B");
        assert_eq!(
            command_parts("~D, DF, F, c"),
            vec![Part::Text("↓↘→".into()), Part::Button("C".into())]
        );
    }

    const SYSTEM_CMD: &str = r#"
[Command]
name = "SPECIAL 1"
command = ~D,DF,F,a
[Command]
name = "FF"
command = F, F
[Command]
name = "BB"
command = B, B
[Command]
name = "Super Jump"
command = ~D,U
[Command]
name = "holddown"
command = /$D
[Command]
name = "holdfwd"
command = /$F
[Command]
name = "a"
command = a
[Command]
name = "b"
command = b
[Command]
name = "x"
command = x
[Command]
name = "y"
command = y
[Command]
name = "s"
command = s
[Command]
name = "hold_s"
command = /s
[Command]
name = "turtleuno"
command = b+c
[Statedef -1]
[State -1, Partner Assist Animation]
type = ChangeState
triggerall = NumPartner
triggerall = Power >= 1000
triggerall = command = "turtleuno"
[State -1, TagIn]
type = ChangeState
triggerall = command = "turtleuno"
[State -1, C_6]
type = CtrlSet
trigger1 = command="x"||command="y"
[State -1, Correr Adelante]
type = ChangeState
trigger1 = command = "FF"
[State -1, Correr Atras]
type = ChangeState
trigger1 = command = "BB"
[State -1, Super Jump]
type = ChangeState
trigger1 = command = "Super Jump"
[State -1, Correr Adelante Awakening]
type = ChangeState
trigger1 = command = "FF"
[State -1, Oodama Rasengan]
type = ChangeState
triggerall = !NumPartner || NumPartner && (sysvar(4) != 12)
Triggerall = power >= 2000
triggerall = command = "holddown"
triggerall = command = "a"
[State -1, Naruto Rendan]
type = ChangeState
Triggerall = power >= 2500
triggerall = command = "holddown"
triggerall = command = "b"
[State -1, Sempou Rasengan]
type = ChangeState
Triggerall = power >= 500
triggerall = command = "SPECIAL 1"
[State -1, Kung Fu Throw]
type = ChangeState
triggerall = command = "y"
trigger1 = command = "holdfwd"
trigger2 = command = "holdback"
[State -1, Crouching Light Punch]
type = ChangeState
triggerall = command = "x"
triggerall = command = "holddown"
[State -1, Stand Light Punch]
type = ChangeState
triggerall = command = "x"
triggerall = command != "holddown"
[State -1, Combo 1]
type = ChangeState
triggerall = command = "a"
[State -1, Combo 1 Bijuu Mode]
type = ChangeState
triggerall = command = "a"
[State -1, Power Charge]
type = ChangeState
Triggerall = power < 3000
triggerall = command = "s"
[State -1, Chakra Hold]
type = ChangeState
triggerall = command = "hold_s"
[State -1, Awakening Mode]
type = ChangeState
Triggerall = power = 3000
triggerall = command = "s"
"#;

    fn find<'a>(m: &'a [Move], name: &str) -> &'a Move {
        m.iter()
            .find(|m| m.name == name)
            .unwrap_or_else(|| panic!("{name} missing from {m:#?}"))
    }

    #[test]
    fn blocks_combine_their_commands_and_group() {
        let m = parse_moves(SYSTEM_CMD);
        let names: Vec<&str> = m.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "OODAMA RASENGAN",
                "NARUTO RENDAN",
                "SEMPOU RASENGAN",
                "KUNG FU THROW",
                "POWER CHARGE",
                "CHAKRA HOLD",
                "AWAKENING MODE",
                "RUN",
                "BACK DASH",
                "SUPER JUMP",
                "COMBO 1",
                "KUNG FU THROW",
                "CROUCHING LIGHT PUNCH",
                "STAND LIGHT PUNCH",
            ]
        );
        let o = find(&m, "OODAMA RASENGAN");
        assert_eq!(o.group, Group::Super);
        assert_eq!(o.notation, "HOLD ↓ + A");
        assert_eq!(
            o.parts,
            vec![Part::Text("HOLD ↓ +".into()), Part::Button("A".into())]
        );
        assert_eq!(o.cost.as_deref(), Some("2 BARS"));
        assert_eq!(find(&m, "NARUTO RENDAN").cost.as_deref(), Some("2.5 BARS"));
        let s = find(&m, "SEMPOU RASENGAN");
        assert_eq!(
            (s.group, s.cost.as_deref()),
            (Group::Special, Some("0.5 BARS"))
        );
        assert_eq!(s.notation, "↓↘→ A");
        assert_eq!(find(&m, "KUNG FU THROW").notation, "HOLD → + Y");
        assert_eq!(find(&m, "POWER CHARGE").notation, "S");
        assert_eq!(find(&m, "POWER CHARGE").group, Group::System);
        assert_eq!(find(&m, "CHAKRA HOLD").notation, "HOLD S");
        assert_eq!(find(&m, "AWAKENING MODE").notation, "S AT FULL POWER");
        assert_eq!(find(&m, "RUN").notation, "→→");
        assert_eq!(find(&m, "BACK DASH").group, Group::Movement);
        assert_eq!(find(&m, "SUPER JUMP").notation, "↓↑");
        assert_eq!(find(&m, "COMBO 1").group, Group::Combo);
    }

    #[test]
    fn moves_come_from_state_minus_one_titles() {
        let cmd = r#"
[Command]
name = "TripleKFPalm"
command = ~D, DF, F, D, DF, F, x
[Command]
name = "QCF_x"
command = ~D, DF, F, x
[Command]
name = "a"
command = a
[Statedef -1]
[State -1, Triple Kung Fu Palm]
type = ChangeState
triggerall = command = "TripleKFPalm"
triggerall = power >= 1000
[State -1, Light Kung Fu Palm]
type = ChangeState
triggerall = command = "QCF_x"
[State -1]
type = ChangeState
trigger1 = command = "QCF_x"
[State -1, Stand Light Punch]
type = ChangeState
trigger1 = command = "a"
"#;
        let m = parse_moves(cmd);
        assert_eq!(m.len(), 3);
        assert_eq!(
            (m[2].name.as_str(), m[2].group),
            ("STAND LIGHT PUNCH", Group::Normal)
        );
        assert_eq!(m[0].name, "TRIPLE KUNG FU PALM");
        assert_eq!(m[0].group, Group::Super);
        assert_eq!(m[0].cost.as_deref(), Some("1 BAR"));
        assert_eq!(m[1].notation, "↓↘→ X");
        assert_eq!(m[1].group, Group::Special);
    }

    /// The state -1 of a character's `.cns` (`[Statedef -1]`, controllers as
    /// `[State 0]` and `[State 0 palfx rgb]`), read after the command file:
    /// each `triggerN` is its own move.
    #[test]
    fn state_minus_one_in_the_cns_lists_every_trigger() {
        let cmd = r#"
[Command]
name = "ultimate"
command = ~D, DF, F, a+b
[Command]
name = "skill_1"
command = ~D, DF, F, a
[Statedef -2]
[state > combo system]
type = helper
"#;
        let cns = r#"
[Statedef -1]
type = c
[state 0]
type = changestate
triggerall = (roundstate = 2)
trigger1 = ((!ailevel) && (command = "ultimate"))
trigger2 = ((!ailevel) && (command = "skill_1"))
[state 0 palfx rgb]
type = null
trigger1 = var(53) = 1
[Statedef 0]
[state 0]
type = changestate
trigger1 = command = "skill_1"
"#;
        let m = parse_moves(&format!("{cmd}\n{cns}"));
        let names: Vec<&str> = m.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["ULTIMATE", "SKILL 1"]);
        assert_eq!(m[0].notation, "↓↘→ A + B");
        assert_eq!(m[1].notation, "↓↘→ A");
    }

    const KFM_LIKE_DEF: &str = "[Files]\ncmd = Sub\\Tiny.CMD\n";
    const KFM_LIKE_CMD: &str = "[Command]\nname = \"qcf_x\"\ncommand = ~D, DF, F, x\n[Statedef -1]\n[State -1, Fireball]\ntype = ChangeState\ntrigger1 = command = \"qcf_x\"\n";

    #[test]
    fn move_list_reads_inside_content_files() {
        use rugen_formats::rgc::{self, Entry, Kind, SectionKind, Writer};
        let dir = std::env::temp_dir().join(format!("rugen-moves-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = dir.join("Tiny.rgc");
        let mut w = Writer::create(&p, Kind::Char).unwrap();
        for (path, body) in [("Tiny.def", KFM_LIKE_DEF), ("sub/tiny.cmd", KFM_LIKE_CMD)] {
            let mut e = Entry::new(SectionKind::File, path);
            e.hash = rgc::sha256(body.as_bytes());
            w.add(e, body.as_bytes(), 3).unwrap();
        }
        w.finish([0; 32]).unwrap();
        let (file, moves) = move_list(&p.join("Tiny.def"));
        assert_eq!(file, "tiny.cmd");
        assert_eq!(moves.len(), 1);
        assert_eq!(moves[0].name, "FIREBALL");
        // a plain folder with different case still works
        let f = dir.join("folder");
        std::fs::create_dir_all(f.join("Sub")).unwrap();
        std::fs::write(f.join("tiny.def"), KFM_LIKE_DEF).unwrap();
        std::fs::write(f.join("Sub/tiny.cmd"), KFM_LIKE_CMD).unwrap();
        assert_eq!(move_list(&f.join("tiny.def")).1.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A move is not lost to its team condition, nor to ASSIST in its name;
    /// its cost reads as a share of the bar too.
    #[test]
    fn every_way_into_a_move_counts() {
        let cmd = r#"
[Data]
power = 4000
[Command]
name = "ultimate"
command = ~D, DF, F, a+b
[Command]
name = "x"
command = x
[Command]
name = "super"
command = ~D, DF, F, c
[Command]
name = "holddown"
command = /$D
[Statedef -1]
[State 0]
type = changestate
trigger1 = ((!ailevel) && (cond(var(59) != 0, (command = "x"), (command = "ultimate"))))
trigger2 = ((teammode = simul) && (ailevel))
trigger2 = (partner, numhelper(98510) = 1)
[State -1, Half Bar]
type = changestate
trigger1 = command = "super"
trigger1 = ((pos y = 0) && (power >= (powermax / 2.0)))
[State -1, Rook Assist]
type = changestate
triggerall = command = "x"
trigger1 = POWER >= 800
[State -1, Team Move]
type = changestate
triggerall = command = "x"
trigger1 = numpartner
[State -1, Kick]
type = changestate
triggerall = command = "holddown"
triggerall = command = "x"
"#;
        let mut m = parse_moves(cmd);
        m.iter_mut().for_each(plain_holds);
        let list: Vec<_> = m
            .iter()
            .map(|m| (m.name.as_str(), m.notation.as_str(), m.cost.as_deref()))
            .collect();
        assert_eq!(
            list,
            [
                ("HALF BAR", "↓↘→ C", Some("2 BARS")),
                ("ULTIMATE", "↓↘→ A + B", None),
                ("ROOK ASSIST", "X", Some("0.8 BARS")),
                ("KICK", "↓ + X", None),
            ]
        );
    }

    /// The fighters of the BEYOND JUMP template get its mechanics explained,
    /// with their own class; a second form only where there is one.
    #[test]
    fn template_fighters_list_their_mechanics() {
        let text = |class: i32, form: &str| {
            format!(
                "[Command]\nname = \"superdash\"\ncommand = /$F, s\n\
                 [Statedef 99614 < aura]\n[Statedef 99100]\n\
                 [Statedef 105]\n[statedef 30990]\n;var(1) => class\n[state 0]\ntype = null\n\
                 trigger1 = var(1) := {class}\ntrigger1 = var(3) := {form}\n\
                 [statedef 1]\ntrigger1 = var(3) := 7\n"
            )
        };
        let names = |t: &str| -> Vec<String> { mechanics(t).into_iter().map(|m| m.name).collect() };
        assert_eq!(
            names(&text(3, "0 || 1")),
            ["CLASS: HUNTER", "AWAKENING", "DODGE"]
        );
        assert_eq!(
            names(&text(1, "1810")),
            ["CLASS: CASTER", "AWAKENING", "SECOND FORM", "DODGE"]
        );
        let all = mechanics(&text(1, "1810"));
        assert!(all.iter().all(|m| m.note.is_some_and(|n| !n.is_empty())));
        assert_eq!(all[2].notation, "↓ + X");
        assert!(mechanics("[Statedef 105]\n[Statedef 60]").is_empty());
    }

    /// `WUGEN_CHARS` = a folder of fighters: which mechanics each one gets.
    #[test]
    #[ignore = "needs fighters: WUGEN_ROOT=dir"]
    fn mechanics_of_real_fighters() {
        let root = std::env::var("WUGEN_ROOT").unwrap();
        let lib = rugen_content::Library::discover(Some(Path::new(&root)));
        for name in std::env::var("WUGEN_FIGHTERS").unwrap().split(',') {
            let (dir, m) = lib.prepare_char(&lib.find_char(name).unwrap()).unwrap();
            let (_, moves) = move_list(&m.def_path(&dir));
            let mech: Vec<&str> = moves
                .iter()
                .filter(|m| m.group == Group::Mechanic)
                .map(|m| m.name.as_str())
                .collect();
            println!("{name}: {} {:?}", mech.len(), &mech[..mech.len().min(4)]);
            for m in moves.iter().filter(|m| m.group != Group::Mechanic) {
                println!("    {:?} {} = {} {:?}", m.group, m.name, m.notation, m.cost);
            }
        }
    }
}
