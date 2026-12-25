//! Ink's screens in the Clash look. The pages a player sees less often (the
//! online ones, the cup, the catalogue...) are not written twice: [`restyle`]
//! reads the Ink theme's file node by node and dresses every node again by
//! what it is: a card, a button, a row, a tag, a field, a line. Paper becomes
//! dark glass, ink edges a thin lit border, hard shadows a glow, red the hot
//! gradient, and the pixel lettering the smooth faces at the same places.
//!
//! Places, sizes, data and actions stay Ink's, so what those pages do and
//! what their tests check holds here too.

/// What a colour of the Ink screens stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    /// White and paper: the ground of cards, buttons and fields.
    Paper,
    /// Paper a shade down: quiet boxes, empty slots, disabled buttons.
    Shade,
    /// Thin lines between rows.
    Line,
    Ink,
    /// Greys: disabled edges and tags.
    Grey,
    Red,
    /// The red tint of what is focused or the player's own.
    Pink,
    Amber,
    Green,
    Gold,
    Clear,
}

/// Every colour the restyled screens use, by its first two decimals.
const TONES: [(&[[u8; 3]], Tone); 10] = [
    (
        &[
            [100, 100, 100],
            [100, 99, 97],
            [97, 96, 92],
            [95, 94, 89],
            [95, 93, 89],
            [95, 93, 90],
        ],
        Tone::Paper,
    ),
    (
        &[[92, 90, 86], [90, 89, 85], [90, 88, 80], [85, 83, 78]],
        Tone::Shade,
    ),
    (&[[89, 86, 81], [85, 82, 77], [73, 70, 64]], Tone::Line),
    (&[[8, 7, 6], [7, 7, 7], [25, 23, 20], [0, 0, 0]], Tone::Ink),
    (&[[54, 51, 47], [35, 33, 30], [66, 64, 60]], Tone::Grey),
    (
        &[
            [78, 6, 10],
            [86, 13, 13],
            [88, 13, 13],
            [66, 5, 9],
            [66, 5, 8],
            [90, 20, 22],
        ],
        Tone::Red,
    ),
    (&[[98, 91, 90], [100, 94, 93], [98, 81, 79]], Tone::Pink),
    (&[[71, 33, 4], [71, 32, 3], [95, 50, 8]], Tone::Amber),
    (&[[12, 44, 23], [14, 48, 28], [10, 50, 22]], Tone::Green),
    (&[[100, 82, 25]], Tone::Gold),
];

/// The tone and the alpha of a colour as the files write it. `None`: not a
/// colour of the Ink theme.
fn tone(value: &str) -> Option<(Tone, f32)> {
    let v: Vec<f32> = value
        .trim_matches(['[', ']', ' '])
        .split(',')
        .map(|p| p.trim().parse().unwrap_or(-1.0))
        .collect();
    let [r, g, b, a] = v[..] else { return None };
    if a == 0.0 {
        return Some((Tone::Clear, 0.0));
    }
    let key = [r, g, b].map(|c| libm::roundf(c * 100.0) as u8);
    let near = |k: &[u8; 3]| k.iter().zip(&key).all(|(x, y)| x.abs_diff(*y) <= 1);
    TONES
        .iter()
        .find(|(keys, _)| keys.iter().any(near))
        .map(|(_, t)| (*t, a))
}

type Rgb = [f32; 3];

const HOT: Rgb = [1.0, 0.24, 0.16];
const EMBER: Rgb = [1.0, 0.52, 0.2];
const COLD: Rgb = [0.18, 0.44, 1.0];
const ICE: Rgb = [0.22, 0.78, 1.0];
const GOLD: Rgb = [1.0, 0.79, 0.29];
const LEAF: Rgb = [0.1, 0.6, 0.42];
const WHITE: Rgb = [1.0; 3];
const WARM: Rgb = [1.0, 0.88, 0.74];
const NIGHT: Rgb = [0.031, 0.039, 0.078];
const PANEL: Rgb = [0.07, 0.09, 0.17];
const RAISE: Rgb = [0.12, 0.15, 0.27];
const LINE: Rgb = [0.27, 0.34, 0.56];
/// The ground of what is focused, at its top and foot: orange reads on it.
const COAL: [Rgb; 2] = [[0.33, 0.07, 0.08], [0.13, 0.035, 0.075]];
const MUTE: Rgb = [0.32, 0.38, 0.56];

/// A number as short as it can be written.
fn num(v: f32) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn rgba(c: Rgb, a: f32) -> String {
    let f = |v: f32| {
        let s = num(v);
        if s.contains('.') { s } else { s + ".0" }
    };
    format!("[{}, {}, {}, {}]", f(c[0]), f(c[1]), f(c[2]), f(a))
}

/// One `[[node...]]` of a screen file.
#[derive(Clone, Debug, Default)]
struct Node {
    /// The comments above it.
    lead: Vec<String>,
    head: String,
    depth: usize,
    /// Its keys in order (`#`: a comment between them).
    keys: Vec<(String, String)>,
}

impl Node {
    fn get(&self, key: &str) -> Option<&str> {
        let (_, v) = self.keys.iter().find(|(k, _)| k == key)?;
        Some(v)
    }

    /// A text value without its quotes.
    fn word(&self, key: &str) -> Option<&str> {
        self.get(key).map(|v| v.trim_matches('"'))
    }

    fn kind(&self) -> &str {
        self.word("kind").unwrap_or("panel")
    }

    fn num(&self, key: &str) -> Option<f32> {
        self.get(key)?.parse().ok()
    }

    fn at(&self) -> (f32, f32) {
        (self.num("x").unwrap_or(0.0), self.num("y").unwrap_or(0.0))
    }

    fn tone(&self, key: &str) -> Option<Tone> {
        self.get(key).and_then(tone).map(|(t, _)| t)
    }

    fn set(&mut self, key: &str, value: impl Into<String>) {
        let value = value.into();
        match self.keys.iter_mut().find(|(k, _)| k == key) {
            Some((_, v)) => *v = value,
            None => self.keys.push((key.into(), value)),
        }
    }

    fn color(&mut self, key: &str, c: Rgb, a: f32) {
        self.set(key, rgba(c, a));
    }

    /// It is about the other side of a matchup: cold instead of hot.
    fn theirs(&self) -> bool {
        let about = |k: &str| {
            self.get(k)
                .is_some_and(|v| [".r_", "right"].iter().any(|w| v.contains(w)))
        };
        about("visible") || about("text") || about("w")
    }

    fn drop(&mut self, keys: &[&str]) {
        self.keys.retain(|(k, _)| !keys.contains(&k.as_str()));
    }

    /// A box that blends downwards, or to the right.
    fn fill(&mut self, from: (Rgb, f32), to: (Rgb, f32), across: bool) {
        self.color("color", from.0, from.1);
        self.color("color_to", to.0, to.1);
        if across {
            self.set("across", "true");
        }
    }

    fn edge(&mut self, width: f32, c: Rgb, a: f32) {
        self.set("border", num(width));
        self.color("border_color", c, a);
    }

    fn glow(&mut self, key: &str, c: Rgb, a: f32, width: f32) {
        self.color(key, c, a);
        self.set("glow_w", num(width));
    }
}

/// The lines before the first node, and the nodes.
fn read(text: &str) -> (Vec<String>, Vec<Node>) {
    let (mut top, mut nodes, mut held) = (Vec::new(), Vec::<Node>::new(), Vec::new());
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            held.push(l.to_string());
        } else if l.starts_with("[[") {
            nodes.push(Node {
                lead: std::mem::take(&mut held),
                head: l.to_string(),
                depth: l.matches(".children").count(),
                keys: Vec::new(),
            });
        } else if let Some(n) = nodes.last_mut() {
            let notes = held.drain(..).filter(|h| !h.is_empty());
            n.keys.extend(notes.map(|h| ("#".to_string(), h)));
            if let Some((k, v)) = l.split_once('=') {
                n.keys.push((k.trim().into(), v.trim().into()));
            }
        } else {
            top.append(&mut held);
            top.push(l.to_string());
        }
    }
    (top, nodes)
}

fn write(top: &[String], nodes: &[Node]) -> String {
    let mut out = top.join("\n") + "\n";
    for n in nodes {
        let pad = "  ".repeat(n.depth);
        if !n.lead.first().is_some_and(String::is_empty) {
            out.push('\n');
        }
        for l in &n.lead {
            if l.is_empty() {
                out.push('\n');
            } else {
                out += &format!("{pad}{l}\n");
            }
        }
        out += &format!("{pad}{}\n", n.head);
        for (k, v) in &n.keys {
            if k == "#" {
                out += &format!("{pad}{v}\n");
            } else {
                out += &format!("{pad}{k} = {v}\n");
            }
        }
    }
    out
}

/// What a node is in the screen, seen from its keys and its family.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    /// The paper behind everything.
    Ground,
    /// The hard shadow under the box that follows: gone.
    Shadow,
    /// The same under a row that is selected: a halo.
    Halo,
    /// A line, or the bar at the side of what is focused.
    Rule,
    Card,
    /// A button with a label of its own.
    Label,
    /// A button that holds other things: a row, a tab.
    Row,
    Tag,
    Text,
    Field,
    Choice,
    Key,
    Other,
}

/// What a node is, given the sibling that follows it.
fn role(n: &Node, next: Option<&Node>) -> Role {
    let small = |k: &str, most: f32| n.num(k).is_some_and(|v| v <= most);
    match n.kind() {
        "image" if n.word("image") == Some("ui/paper.webp") => Role::Ground,
        "input" => Role::Field,
        "choice" => Role::Choice,
        "keycap" => Role::Key,
        "button" if n.word("focus") == Some("false") => Role::Tag,
        "button" if n.word("text").is_some_and(|t| !t.is_empty()) => Role::Label,
        // a place to press over something else (the debugger's fight)
        "button" if n.get("color").is_none() => Role::Other,
        "button" => Role::Row,
        "text" if n.get("color").is_some() || n.get("image").is_some() => Role::Tag,
        "text" => Role::Text,
        "panel" | "hbox" if n.get("color").is_some() => {
            let plain = n.get("border").is_none() && n.get("text").is_none();
            let under = |m: &Node| {
                let ((x, y), (a, b)) = (n.at(), m.at());
                let off = |d: f32| (3.0..=14.0).contains(&d);
                n.get("w") == m.get("w")
                    && n.get("h") == m.get("h")
                    && n.get("w").is_some()
                    && off(x - a)
                    && off(y - b)
            };
            let dark = matches!(n.tone("color"), Some(Tone::Ink | Tone::Red));
            if plain && dark && next.is_some_and(under) {
                if n.word("visible") == Some("item.selected") {
                    return Role::Halo;
                }
                return Role::Shadow;
            }
            if plain && (small("h", 4.0) || (small("w", 10.0) && !small("h", 10.0))) {
                return Role::Rule;
            }
            Role::Card
        }
        _ => Role::Other,
    }
}

/// The smooth face, its size and how far down the text moves to stay centred
/// on the line it had in Ink's. `running`: sentences, not a title.
fn face(font: i32, scale: f32, running: bool) -> (i32, f32, f32) {
    // units of a line at scale 1, the same in both themes
    let line = |font: i32| match font {
        2 => 23.0,
        3 | 4 => 21.0,
        5 => 35.0,
        _ => 11.0,
    };
    let (to, size) = match (font, scale) {
        (1, s) if s <= 1.25 => (2, 0.86 * s),
        (1, s) if running => (2, 0.5 * s),
        (1, s) => (1, 0.76 * s),
        (2, s) if s <= 1.25 => (2, 0.95 * s),
        (2, s) => (2, 0.85 * s),
        (3, s) => (3, 0.84 * s),
        (f, s) => (f, s),
    };
    (to, size, (line(font) * scale - line(to) * size) / 2.0)
}

/// The lettering of a node.
fn letters(n: &mut Node, boxed: bool) {
    if n.get("font").is_none() && n.get("text").is_none() && n.kind() != "choice" {
        return;
    }
    let font = n.num("font").unwrap_or(1.0) as i32;
    let scale = n.num("scale").unwrap_or(1.0);
    let wraps = n.get("wrap").is_some();
    let running = wraps && n.get("alpha").is_some();
    // the label of a button is in the display face
    let own = n.kind() == "button" && font == 2 && scale > 1.25;
    let (to, size, down) = if own {
        (1, 0.76 * scale, 0.0)
    } else {
        face(font, scale, running)
    };
    n.set("font", to.to_string());
    n.set("scale", num(size));
    if let Some(s) = n.num("scale_focus") {
        n.set("scale_focus", num(face(font, s, false).1));
    }
    if n.kind() != "text" {
        return;
    }
    // lines of a paragraph: as far apart as they were, never closer than reads
    if wraps && n.get("line_h").is_none() {
        let line = |f: i32| [11.0, 23.0, 21.0][(f - 1).clamp(0, 2) as usize];
        let (was, is) = (line(font) * scale, line(to) * size);
        let step = was + n.num("line_gap").unwrap_or(was * 0.4);
        n.set("line_gap", num(step.max(is * 0.9) - is));
    }
    // a text without a height of its own stays centred on its old line
    let floats = matches!(n.word("anchor"), Some("left" | "right" | "center"));
    let framed = n.get("h").is_some() || floats || boxed;
    if !framed && down.abs() > 0.3 {
        match n.get("y") {
            None => n.set("y", num(down)),
            Some(_) => {
                if let Some(y) = n.num("y") {
                    n.set("y", num(y + down));
                }
            }
        }
    }
    // grey text is a bank of its own instead of ink that lets the ground through
    if n.word("bank").is_none_or(|b| b == "9")
        && let Some(a) = n.num("alpha")
        && a >= 0.5
    {
        n.set("bank", if a >= 0.7 { "12" } else { "8" });
        n.drop(&["alpha"]);
    }
    if to == 3 && n.word("bank") == Some("9") {
        n.set("bank", "19");
    }
    if n.word("bank") == Some("10") && n.theirs() {
        n.set("bank", "13");
    }
    if n.word("bank") == Some("4") {
        n.set("bank", "14");
    }
}

/// The colours of a tag (a text on a chip of colour).
fn tag(n: &mut Node) {
    let warns = n.word("text") == Some("@online.high_ping");
    let tone = match n.tone("color") {
        _ if warns => Tone::Amber,
        t => t.unwrap_or(Tone::Paper),
    };
    n.drop(&["image", "nine", "border_color"]);
    let tall = n.num("h").unwrap_or(20.0);
    n.set("radius", "4");
    if n.get("angle").is_none() {
        n.set("skew", num((tall * 0.17).min(7.0)));
    }
    let edged = n.get("border").is_some();
    n.drop(&["border"]);
    let bank = match tone {
        Tone::Red => {
            n.fill((HOT, 1.0), (EMBER, 1.0), true);
            "11"
        }
        Tone::Amber | Tone::Gold => {
            n.fill((GOLD, 1.0), (EMBER, 1.0), true);
            "15"
        }
        Tone::Green => {
            n.color("color", LEAF, 1.0);
            "11"
        }
        Tone::Pink => {
            n.color("color", HOT, 0.3);
            n.edge(1.5, HOT, 0.9);
            "9"
        }
        Tone::Paper if edged => {
            n.color("color", PANEL, 0.92);
            n.edge(1.5, LINE, 0.95);
            "9"
        }
        Tone::Shade if n.get("alpha").is_some() => {
            // a button that cannot be pressed
            n.color("color", NIGHT, 0.55);
            n.edge(1.0, LINE, 0.5);
            "8"
        }
        Tone::Ink => {
            n.color("color", NIGHT, 0.88);
            n.edge(1.0, LINE, 0.8);
            "11"
        }
        _ => {
            n.color("color", RAISE, 1.0);
            "12"
        }
    };
    n.set("bank", bank);
    n.drop(&["alpha", "outline", "outline_w"]);
}

/// A button with its own label.
fn label(n: &mut Node) {
    let tone = n.tone("color").unwrap_or(Tone::Paper);
    let edged = n.tone("border_color") == Some(Tone::Red);
    // a small one with a red edge takes something away: it only warns
    let harms = edged && tone != Tone::Red && n.num("scale").unwrap_or(1.0) <= 1.0;
    // the page of a form that shows
    let shown = tone == Tone::Ink && n.word("id").is_some_and(|id| id.contains("tab"));
    let red = tone == Tone::Red || (edged && !harms) || shown;
    let tall = n.num("h").unwrap_or(40.0);
    match n.word("text") {
        Some("<") => n.set("text", "\"\u{25c0}\""),
        Some(">") => n.set("text", "\"\u{25b6}\""),
        _ => {}
    }
    n.drop(&[
        "shadow_focus",
        "border_focus",
        "border_color_focus",
        "image",
        "nine",
    ]);
    n.set("radius", "4");
    n.set("skew", num((tall * 0.17).min(9.0)));
    if red {
        n.drop(&["border", "border_color"]);
        n.fill((HOT, 1.0), (EMBER, 1.0), true);
        n.glow("glow", HOT, 0.35, 22.0);
    } else {
        let quiet = tone == Tone::Clear;
        let ground = if tone == Tone::Ink { RAISE } else { PANEL };
        let a = if quiet { 0.5 } else { 0.94 };
        n.fill((ground, a), (NIGHT, a), false);
        let c = if harms { HOT } else { LINE };
        n.edge(1.5, c, if quiet { 0.7 } else { 1.0 });
        n.color("border_color_focus", WHITE, 1.0);
        n.set("light", "\"top\"");
        n.set("glow_w", "22");
    }
    n.color("color_focus", WHITE, 1.0);
    n.color("color_to_focus", WARM, 1.0);
    n.color("glow_focus", EMBER, 0.9);
    let bank = match tone {
        _ if harms => "10",
        Tone::Shade => "8",
        _ => "11",
    };
    n.set("bank", bank);
    n.set("bank_focus", "21");
}

/// A button around other nodes: a row of a list, a card, a tab. Only its edge
/// and its ground light up, what it holds keeps its colours.
fn row(n: &mut Node) {
    let tone = n.tone("color").unwrap_or(Tone::Clear);
    let edge = n.tone("border_color");
    n.drop(&["shadow_focus", "border_focus", "image", "nine"]);
    match tone {
        Tone::Clear => {
            n.color("color", HOT, 0.0);
            n.drop(&["border", "border_color", "border_color_focus"]);
        }
        Tone::Red => n.fill((HOT, 1.0), (EMBER, 1.0), true),
        Tone::Pink => {
            n.fill((COAL[0], 0.95), (COAL[1], 0.95), false);
            n.edge(2.0, EMBER, 1.0);
        }
        Tone::Shade | Tone::Line => {
            n.fill((NIGHT, 0.6), (NIGHT, 0.6), false);
            n.edge(1.0, LINE, 0.55);
        }
        _ => {
            n.fill((PANEL, 0.92), (NIGHT, 0.92), false);
            let c = if edge == Some(Tone::Red) { EMBER } else { LINE };
            n.edge(1.5, c, 0.95);
            n.set("light", "\"top\"");
        }
    }
    n.set("radius", if tone == Tone::Clear { "5" } else { "7" });
    if tone == Tone::Red {
        n.color("color_focus", WHITE, 1.0);
        n.color("color_to_focus", WARM, 1.0);
    } else {
        n.set("across", "true");
        n.color("color_focus", HOT, 0.62);
        n.color("color_to_focus", HOT, 0.06);
    }
    if tone != Tone::Clear {
        n.color("border_color_focus", WARM, 1.0);
        n.glow("glow_focus", HOT, 0.65, 18.0);
    }
}

/// A box: a card, a slot, a bar, a filled area.
fn card(n: &mut Node) {
    let (tone, a) = n.get("color").and_then(tone).unwrap_or((Tone::Clear, 0.0));
    let edge = n.tone("border_color");
    let (w, h) = (n.num("w").unwrap_or(999.0), n.num("h").unwrap_or(999.0));
    let little = h <= 110.0 && w <= 120.0;
    n.drop(&["shadow_focus", "border_focus", "image", "nine"]);
    if n.get("border").is_none() && n.get("outline").is_none() {
        n.set("radius", num((h * 0.5).min(5.0)));
        let bar = h <= 24.0;
        match tone {
            Tone::Red if n.theirs() => n.fill((COLD, 1.0), (ICE, 1.0), true),
            Tone::Pink if h <= 24.0 => n.color("color", HOT, 0.3),
            Tone::Ink if bar => n.color("color", MUTE, 0.55),
            Tone::Red => n.fill((HOT, 1.0), (EMBER, 1.0), true),
            Tone::Pink => n.fill((HOT, 0.42), (HOT, 0.06), true),
            Tone::Green => n.color("color", LEAF, 1.0),
            Tone::Amber | Tone::Gold => n.color("color", GOLD, 1.0),
            Tone::Grey => n.color("color", MUTE, 1.0),
            Tone::Line => n.color("color", RAISE, 1.0),
            Tone::Ink if a < 1.0 => n.color("color", NIGHT, 0.8),
            Tone::Ink => n.color("color", NIGHT, 0.88),
            Tone::Clear => n.drop(&["color", "radius"]),
            Tone::Paper | Tone::Shade if a < 1.0 => n.color("color", NIGHT, 0.55),
            Tone::Paper | Tone::Shade => n.color("color", NIGHT, 0.62),
        }
        return;
    }
    let own = edge == Some(Tone::Red);
    // the server's verdict on a matchup
    let verdict = match n.word("visible") {
        Some("mx.fair") => Some((LEAF, [0.2, 0.86, 0.6])),
        Some("mx.unbalanced") => Some((EMBER, GOLD)),
        Some("mx.blocked") => Some(([0.8, 0.08, 0.12], HOT)),
        _ => None,
    };
    if let Some((a, b)) = verdict {
        n.fill((a, 1.0), (b, 1.0), true);
        n.edge(2.5, WHITE, 0.95);
        n.glow("glow", b, 0.7, 26.0);
        n.set("radius", "8");
        n.set("enter", "\"zoom\"");
        n.set("enter_time", "12");
        return;
    }
    match tone {
        Tone::Pink => n.fill((COAL[0], 0.95), (COAL[1], 0.95), false),
        Tone::Ink => n.fill((RAISE, 0.95), (NIGHT, 0.95), false),
        Tone::Red => n.fill((HOT, 1.0), (EMBER, 1.0), true),
        Tone::Clear => n.color("color", NIGHT, 0.4),
        Tone::Shade => n.color("color", NIGHT, 0.6),
        _ if little => n.fill((NIGHT, 0.95), (PANEL, 0.95), false),
        _ => n.fill((PANEL, 0.9), (NIGHT, 0.93), false),
    }
    n.set("radius", if little || h <= 60.0 { "7" } else { "10" });
    if own {
        n.edge(2.0, EMBER, 1.0);
        n.glow("glow", HOT, 0.5, 18.0);
    } else if edge == Some(Tone::Grey) || tone == Tone::Clear {
        n.edge(1.0, LINE, 0.7);
    } else if little {
        n.edge(1.5, LINE, 1.0);
    } else {
        n.edge(1.5, WHITE, 0.32);
        n.set("light", "\"top\"");
    }
}

/// Dress one node. `family`: the kind of the box around it.
fn dress(n: &mut Node, role: Role, family: &str, calm: &str) {
    let boxed = matches!(family, "hbox" | "vbox");
    match role {
        Role::Ground => {
            n.keys = vec![
                ("kind".into(), "\"fx\"".into()),
                ("fx".into(), "\"clash\"".into()),
                ("w".into(), "\"100%\"".into()),
                ("h".into(), "\"100%\"".into()),
                ("color".into(), rgba(HOT, 1.0)),
                ("color2".into(), rgba(COLD, 1.0)),
                ("n".into(), calm.into()),
            ];
            return;
        }
        Role::Halo => {
            for (k, d) in [("x", 6.0), ("y", 6.0)] {
                let v = n.num(k).unwrap_or(0.0) - d;
                n.set(k, num(v));
            }
            n.set("radius", "7");
            n.color("color", HOT, 0.5);
            n.edge(2.5, EMBER, 1.0);
            n.glow("glow", HOT, 0.75, 20.0);
        }
        Role::Rule => {
            let bar = n.word("when") == Some("focus") && n.num("w").is_some_and(|w| w <= 10.0);
            match n.tone("color") {
                tone if bar || tone == Some(Tone::Red) => {
                    n.color("color", EMBER, 1.0);
                    n.set("radius", "2");
                    if bar {
                        n.set("w", "6");
                        n.glow("glow", HOT, 0.9, 12.0);
                    }
                }
                Some(Tone::Ink) if n.num("h").is_some_and(|h| h <= 4.0) => {
                    n.fill((HOT, 0.9), (COLD, 0.9), true);
                    n.set("h", "2");
                    n.set("radius", "0");
                }
                Some(Tone::Grey) => n.color("color", MUTE, 1.0),
                _ => {
                    n.color("color", WHITE, 0.14);
                    n.set("radius", "0");
                    if n.num("h").is_some_and(|h| h <= 4.0) {
                        n.set("h", "1");
                    }
                }
            }
        }
        Role::Card => card(n),
        Role::Label => label(n),
        Role::Row => row(n),
        Role::Tag => tag(n),
        Role::Field => {
            n.drop(&["shadow_focus"]);
            if n.get("color").is_some() {
                n.color("color", NIGHT, 0.92);
                n.color("color_focus", [0.05, 0.075, 0.16], 1.0);
                n.edge(1.5, LINE, 1.0);
                n.set("border_focus", "2.5");
                n.color("border_color_focus", ICE, 1.0);
                n.glow("glow_focus", COLD, 0.7, 18.0);
                n.color("caret", ICE, 1.0);
                n.set("radius", "6");
                n.set("bank_focus", "11");
            }
        }
        Role::Choice => {
            n.drop(&["shadow_focus", "border_focus"]);
            n.color("color", NIGHT, 0.9);
            n.color("color2", [0.23, 0.31, 0.56], 1.0);
            n.color("color_focus", HOT, 1.0);
            n.edge(1.5, LINE, 0.95);
            n.color("border_color_focus", WHITE, 0.95);
            n.set("bank", "12");
            n.set("bank_focus", "11");
            n.color("text_color", WHITE, 0.75);
            n.color("text_color_focus", WHITE, 1.0);
        }
        Role::Key => {
            n.color("color", RAISE, 1.0);
            n.edge(1.5, LINE, 1.0);
            n.set("depth", "0");
            n.set("radius", "4");
            n.set("bank", "9");
            n.color("text_color", WHITE, 0.92);
        }
        // the glow of a lit row on the edge reaches into the gap around it
        Role::Other if matches!(n.kind(), "list" | "grid") => {
            if let Some(gap) = n.num("gap").filter(|g| *g >= 8.0) {
                n.set("bleed", num(gap));
            }
        }
        Role::Shadow | Role::Text | Role::Other => {}
    }
    // running text and names of fields are set in the body face
    if role == Role::Field {
        let s = n.num("scale").unwrap_or(1.0);
        n.set("font", "2");
        n.set("scale", num(if s > 1.0 { 1.08 } else { 0.9 }));
    } else if role == Role::Choice {
        let s = n.num("scale").unwrap_or(1.0);
        n.set("font", "2");
        n.set("scale", num(if s > 1.0 { 0.98 } else { 0.86 }));
    } else {
        letters(n, boxed);
        if matches!(n.word("text"), Some("\u{25c0}" | "\u{25b6}")) {
            n.set("scale", "1.5");
        }
    }
    if n.get("outline").is_some() {
        n.color(
            "outline",
            if role == Role::Card { WHITE } else { LINE },
            1.0,
        );
        n.set("outline_w", "2");
        if n.get("radius").is_none() {
            n.set("radius", "4");
        }
    }
}

/// `ink`, a screen of the Ink theme, in the Clash look. `calm`: how strong
/// the backdrop is (`[where, lean, colour, light]`).
pub fn restyle(ink: &str, calm: &str) -> String {
    let (mut top, nodes) = read(ink);
    let mut out: Vec<Node> = Vec::with_capacity(nodes.len());
    // the kinds of the boxes around the current node, the buttons whose
    // labels turn over with the focus and the rows that light up behind theirs
    let mut family: Vec<String> = Vec::new();
    let mut slabs: Vec<bool> = Vec::new();
    let mut rows: Vec<bool> = Vec::new();
    for (i, n) in nodes.iter().enumerate() {
        let next = nodes[i + 1..]
            .iter()
            .take_while(|m| m.depth >= n.depth)
            .find(|m| m.depth == n.depth);
        let role = role(n, next);
        family.truncate(n.depth);
        slabs.truncate(n.depth);
        rows.truncate(n.depth);
        let around = family.last().cloned().unwrap_or_default();
        let on_slab = slabs.last().copied().unwrap_or(false);
        let on_row = rows.contains(&true);
        family.push(n.kind().to_string());
        // a button whose only children are its label, once per state
        let labels = nodes[i + 1..].iter().take_while(|m| m.depth > n.depth);
        let slab = role == Role::Row
            && labels.clone().next().is_some()
            && labels.clone().all(|m| m.kind() == "text")
            && n.tone("color_focus") != Some(Tone::Paper)
            && n.num("w").is_some_and(|w| w <= 400.0);
        slabs.push(slab);
        rows.push(role == Role::Row && !slab);
        if role == Role::Shadow {
            continue;
        }
        let mut n = n.clone();
        n.drop(&["deck"]);
        if slab {
            label(&mut n);
            n.drop(&["bank", "bank_focus"]);
        } else {
            dress(&mut n, role, &around, calm);
        }
        if on_slab {
            let lit = n.word("when") == Some("focus");
            n.set("bank", if lit { "21" } else { "11" });
            if n.get("when").is_none() {
                n.set("bank_focus", "21");
                n.set("inherit_focus", "true");
            }
        }
        // grey and hot letters would sink in the red of a lit row
        if on_row && role == Role::Text && n.get("when").is_none() {
            let lit = match n.word("bank") {
                Some("8" | "12") => Some("9"),
                Some("10") => Some("14"),
                _ => None,
            };
            if let Some(bank) = lit {
                n.set("bank_focus", bank);
                n.set("inherit_focus", "true");
            }
        }
        out.push(n);
    }
    for l in &mut top {
        if l.starts_with("background") {
            *l = format!("background = {}", rgba(NIGHT, 1.0));
        } else if l.starts_with("exit_time") {
            l.clear();
        }
    }
    top.retain(|l| !l.is_empty());
    top.push("exit_time = 14".into());
    top.push("focus_time = 7".into());
    top.push("radius = 5".into());
    top.push(format!(
        "blades = [{}, {}]",
        rgba(HOT, 1.0),
        rgba(COLD, 1.0)
    ));
    write(&top, &out)
}

/// Colours of `ink` that no [`Tone`] stands for.
#[cfg(test)]
pub fn unknown_colours(ink: &str) -> Vec<String> {
    let (_, nodes) = read(ink);
    let mut out: Vec<String> = nodes
        .iter()
        .flat_map(|n| &n.keys)
        .filter(|(k, v)| {
            (k.contains("color") || k == "caret" || k == "outline") && v.starts_with('[')
        })
        .filter(|(_, v)| tone(v).is_none())
        .map(|(k, v)| format!("{k} = {v}"))
        .collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"# a page
background = [0.95, 0.94, 0.89, 1.0]
exit_time = 8

[[node]]
kind = "image"
image = "ui/paper.webp"
w = "100%"
h = "100%"

# a card over its shadow
[[node]]
kind = "panel"
x = 58
y = 108
w = 560
h = 542
color = [0.078, 0.071, 0.063, 1.0]

[[node]]
kind = "panel"
x = 48
y = 98
w = 560
h = 542
border = 4
border_color = [0.078, 0.071, 0.063, 1.0]
color = [1.0, 1.0, 1.0, 1.0]

  [[node.children]]
  kind = "text"
  y = 100
  alpha = 0.72
  bank = 9
  font = 1
  scale = 1
  text = "@online.host"

  [[node.children]]
  kind = "button"
  id = "go"
  # the thing to do
  h = 48
  border = 4
  border_color = [0.784, 0.063, 0.102, 1.0]
  color = [1.0, 1.0, 1.0, 1.0]
  color_focus = [0.784, 0.063, 0.102, 1.0]
  shadow_focus = [6, 6]
  font = 1
  scale = 2
  bank = 10
  text = "@online.join"
  on_press = "room:go"
"#;

    #[test]
    fn a_page_keeps_its_places_and_actions() {
        let out = restyle(PAGE, "[0.5, 0.3, 0.2, 0.4]");
        rugen_ui::ScreenDef::parse(&out).unwrap();
        // the shadow went, its comment stayed with the backdrop's neighbour
        assert_eq!(out.matches("[[node]]").count(), 2, "{out}");
        assert!(!out.contains("shadow_focus") && !out.contains("paper.webp"));
        assert!(out.contains("fx = \"clash\"") && out.contains("on_press = \"room:go\""));
        assert!(out.contains("  # the thing to do\n"), "{out}");
        // small text: the body face, on the same middle (100 + 11 / 2)
        let y = 100.0 + (11.0 - 23.0 * 0.86) / 2.0;
        assert!(out.contains(&format!("y = {}", num(y))), "{out}");
        assert!(out.contains("bank = 12") && !out.contains("alpha"));
    }

    #[test]
    fn every_colour_of_the_ink_screens_has_a_tone() {
        for (name, text) in crate::clashgen::FROM_INK {
            assert_eq!(unknown_colours(text), Vec::<String>::new(), "{name}");
            let out = restyle(text, "[0.5, 0.3, 0.2, 0.4]");
            rugen_ui::ScreenDef::parse(&out).unwrap_or_else(|e| panic!("{name}: {e}"));
            // nothing of the pixel theme is left behind
            assert!(
                !out.contains(".webp\"") || out.contains("ui/avatar.webp"),
                "{name}"
            );
        }
    }
}
