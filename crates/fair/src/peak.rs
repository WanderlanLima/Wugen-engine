//! What an expression can be worth at most, and how to write it lower.
//!
//! The servers' reading of a number ([`crate::profile`]) takes the first
//! digits of an expression it cannot fold, so `cond(numhelper(1520), 14, 12)`
//! counts as 1520. Here every branch is followed instead.

use rugen_cns::code::Op;
use rugen_cns::state::Controller;
use rugen_cns::trigger::Trigger;
use rugen_cns::{Code, Value};

/// The values an expression can take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Range {
    pub lo: f64,
    pub hi: f64,
    /// A part depends on something not known here (a variable, a distance):
    /// `lo` and `hi` leave it out.
    pub vague: bool,
}

/// Steps before an expression with many `||` counts as unknown.
const STEPS: usize = 20_000;
/// The usual life; triggers that ask for one get this.
const LIFE: f64 = 1000.0;

impl Range {
    fn of(lo: f64, hi: f64) -> Self {
        Self {
            lo,
            hi,
            vague: false,
        }
    }
    const VAGUE: Self = Self {
        lo: 0.0,
        hi: 0.0,
        vague: true,
    };
    pub(crate) fn exact(self) -> Option<f64> {
        (!self.vague && self.lo == self.hi).then_some(self.lo)
    }
    /// Either of the two. One that is only unknown says nothing.
    fn or(self, o: Self) -> Self {
        let vague = self.vague || o.vague;
        match (self == Self::VAGUE, o == Self::VAGUE) {
            (true, _) => Self { vague, ..o },
            (_, true) => Self { vague, ..self },
            _ => Self {
                lo: self.lo.min(o.lo),
                hi: self.hi.max(o.hi),
                vague,
            },
        }
    }
    fn corners(self, o: Self, f: impl Fn(f64, f64) -> f64) -> Self {
        let v = [
            f(self.lo, o.lo),
            f(self.lo, o.hi),
            f(self.hi, o.lo),
            f(self.hi, o.hi),
        ];
        if v.iter().any(|x| !x.is_finite()) {
            return Self::VAGUE;
        }
        Self {
            lo: v.iter().copied().fold(f64::INFINITY, f64::min),
            hi: v.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            vague: self.vague || o.vague,
        }
    }
    fn map(self, f: impl Fn(f64) -> f64) -> Self {
        Self::of(f(self.lo), f(self.hi)).with(self.vague)
    }
    fn with(self, vague: bool) -> Self {
        Self { vague, ..self }
    }
}

fn trigger(t: &Trigger) -> Range {
    match t {
        Trigger::Random => Range::of(0.0, 999.0),
        Trigger::LifeMax => Range::of(LIFE, LIFE),
        Trigger::Life | Trigger::P2Life => Range::of(0.0, LIFE),
        _ => Range::VAGUE,
    }
}

/// Every value `code` can have; `None`: too many ways through it.
pub(crate) fn range(code: &Code) -> Option<Range> {
    if let Some(v) = code.as_const() {
        return (!v.is_bottom()).then(|| {
            let v = match v {
                Value::Int(i) => f64::from(i),
                v => f64::from(v.to_f()),
            };
            Range::of(v, v)
        });
    }
    let mut out: Option<Range> = None;
    let mut open: Vec<(usize, Vec<Range>)> = vec![(0, Vec::new())];
    let mut steps = 0;
    while let Some((mut pc, mut st)) = open.pop() {
        while let Some(op) = code.ops.get(pc) {
            steps += 1;
            if steps > STEPS {
                return None;
            }
            pc += 1;
            let mut pop = || st.pop().unwrap_or(Range::VAGUE);
            let v = match op {
                Op::Int(i) => Range::of(f64::from(*i), f64::from(*i)),
                Op::Float(f) => Range::of(f64::from(*f), f64::from(*f)),
                Op::Neg => {
                    let a = pop();
                    Range::of(-a.hi, -a.lo).with(a.vague)
                }
                Op::Add => {
                    let (b, a) = (pop(), pop());
                    a.corners(b, |x, y| x + y)
                }
                Op::Sub => {
                    let (b, a) = (pop(), pop());
                    a.corners(b, |x, y| x - y)
                }
                Op::Mul => {
                    let (b, a) = (pop(), pop());
                    a.corners(b, |x, y| x * y)
                }
                Op::Div => {
                    let (b, a) = (pop(), pop());
                    if b.lo <= 0.0 && b.hi >= 0.0 {
                        Range::VAGUE
                    } else {
                        a.corners(b, |x, y| x / y)
                    }
                }
                Op::Mod => {
                    let (b, a) = (pop(), pop());
                    match b.exact() {
                        Some(n) if n != 0.0 => {
                            let top = n.abs() - 1.0;
                            if a.vague {
                                Range::of(0.0, top)
                            } else {
                                let lo = if a.lo < 0.0 { -top } else { 0.0 };
                                Range::of(lo.max(a.lo), top.min(a.hi.max(0.0)))
                            }
                        }
                        _ => Range::VAGUE,
                    }
                }
                Op::Pow => {
                    let (b, a) = (pop(), pop());
                    match (a.exact(), b.exact()) {
                        (Some(a), Some(b)) if a.powf(b).is_finite() => {
                            Range::of(a.powf(b), a.powf(b))
                        }
                        _ => Range::VAGUE,
                    }
                }
                Op::Floor => pop().map(f64::floor),
                Op::Ceil => pop().map(f64::ceil),
                Op::Abs => {
                    let a = pop();
                    let far = a.lo.abs().max(a.hi.abs());
                    let near = if a.lo <= 0.0 && a.hi >= 0.0 {
                        0.0
                    } else {
                        a.lo.abs().min(a.hi.abs())
                    };
                    Range::of(near, far).with(a.vague)
                }
                Op::Lt | Op::Le | Op::Gt | Op::Ge | Op::Eq | Op::Ne | Op::LXor => {
                    pop();
                    pop();
                    Range::of(0.0, 1.0)
                }
                Op::LNot | Op::ToBool | Op::ProjClause { .. } => {
                    pop();
                    Range::of(0.0, 1.0)
                }
                Op::Range { .. } => {
                    pop();
                    pop();
                    pop();
                    Range::of(0.0, 1.0)
                }
                Op::Jz(n) | Op::Jnz(n) => {
                    let top = st.last().copied().unwrap_or(Range::VAGUE);
                    let on = matches!(op, Op::Jnz(_));
                    match top.exact().map(|v| v != 0.0) {
                        Some(v) if v == on => pc += *n as usize,
                        Some(_) => {}
                        None => open.push((pc + *n as usize, st.clone())),
                    }
                    continue;
                }
                Op::Jmp(n) => {
                    pc += *n as usize;
                    continue;
                }
                // (a missing opponent or helper: the number is not used)
                Op::Jbottom(_) => continue,
                Op::Pop => {
                    pop();
                    continue;
                }
                Op::IfElse => {
                    let (f, t, c) = (pop(), pop(), pop());
                    match c.exact() {
                        Some(v) if v != 0.0 => t,
                        Some(_) => f,
                        None => t.or(f),
                    }
                }
                Op::GetVar(_) => {
                    pop();
                    Range::VAGUE
                }
                Op::SetVar(_) => {
                    let v = pop();
                    pop();
                    v
                }
                Op::Trigger(t) => {
                    for _ in 0..t.arity() {
                        pop();
                    }
                    trigger(t)
                }
                // (its expression follows and is read as if it were ours)
                Op::Redirect { with_id, .. } => {
                    if *with_id {
                        pop();
                    }
                    continue;
                }
                Op::BitAnd | Op::BitOr | Op::BitXor | Op::Log => {
                    pop();
                    pop();
                    Range::VAGUE
                }
                Op::BitNot
                | Op::Exp
                | Op::Ln
                | Op::Sin
                | Op::Cos
                | Op::Tan
                | Op::Asin
                | Op::Acos
                | Op::Atan => {
                    pop();
                    Range::VAGUE
                }
            };
            st.push(v);
        }
        let end = st.pop().unwrap_or(Range::VAGUE);
        out = Some(out.map_or(end, |o| o.or(end)));
    }
    out
}

/// The parts of `raw` between the commas outside brackets.
pub(crate) fn split_args(raw: &str) -> Vec<&str> {
    let (mut out, mut depth, mut from, mut quoted) = (Vec::new(), 0i32, 0, false);
    for (i, ch) in raw.char_indices() {
        match ch {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth <= 0 => {
                out.push(raw[from..i].trim());
                from = i + 1;
            }
            _ => {}
        }
    }
    out.push(raw[from..].trim());
    out
}

pub(crate) fn of_text(text: &str) -> Option<Range> {
    // `cond(x < n, n, x)`, as the balanced copies limit a loss: never under n
    // (read branch by branch, the last would still be all of x)
    if let Some((_, c, a, b)) = branches(text.trim())
        && let Some((x, n)) = c.rsplit_once('<')
        && (x.trim(), n.trim()) == (b.trim(), a.trim())
        && let (Some(x), Some(n)) = (of_text(x), of_text(n).and_then(Range::exact))
    {
        return Some(x.map(|v| v.max(n)));
    }
    range(&rugen_cns::compile(text).ok()?)
}

/// What the first value of a parameter can be.
pub(crate) fn of_param(c: &Controller, key: &str) -> Option<Range> {
    of_text(split_args(c.param(key)?).first()?)
}

/// `text` written so that it is never over `most`: each branch of a `cond`
/// on its own, so the others keep their value. The servers read the first
/// digits, so the true highest value goes there (as a condition that always
/// holds). `None`: nothing to lower and nothing they misread.
pub(crate) fn capped(text: &str, most: i32) -> Option<String> {
    let low = lower(text, f64::from(most));
    let top = of_text(&low).filter(|r| !r.vague);
    let read = crate::profile::first_number(&low);
    let top = top.map(|r| r.hi.ceil().max(0.0) as i32);
    match (top, read) {
        (Some(0), _) if low != "0" => Some("0".into()),
        (Some(t), Some(r)) if libm::ceilf(r) as i32 != t => Some(format!("cond({t}, {low}, {t})")),
        // not known in full: what the servers read is all there is to go by
        (None, Some(r)) if r > most as f32 => Some(format!("cond({most}, {low}, {most})")),
        _ => (low != text).then_some(low),
    }
}

/// `text` with every branch of a `cond` put through `to`; the order of
/// `to`'s results must be that of its inputs, and none higher.
pub(crate) fn bent(text: &str, to: &impl Fn(f64) -> f64) -> String {
    let t = text.trim();
    let Some(r) = of_text(t) else {
        return t.into();
    };
    if to(r.hi) >= r.hi {
        return t.into();
    }
    if let Some((f, c, a, b)) = branches(t) {
        return format!("{f}({c}, {}, {})", bent(a, to), bent(b, to));
    }
    if t.starts_with('(') && closes_at_end(t) {
        return format!("({})", bent(&t[1..t.len() - 1], to));
    }
    match r.exact() {
        Some(v) => (to(v).round() as i64).to_string(),
        // (a random part keeps its spread)
        None => format!("floor(({t}) * {:.5})", to(r.hi) / r.hi),
    }
}

/// The parts of a text that is one `cond` or `ifelse`.
fn branches(t: &str) -> Option<(&'static str, &str, &str, &str)> {
    let l = t.to_ascii_lowercase();
    ["cond", "ifelse"].into_iter().find_map(|f| {
        let rest = l.strip_prefix(f)?.trim_start();
        if !rest.starts_with('(') || !closes_at_end(rest) {
            return None;
        }
        match split_args(&t[t.len() - rest.len() + 1..t.len() - 1])[..] {
            [c, a, b] => Some((f, c, a, b)),
            _ => None,
        }
    })
}

fn lower(text: &str, most: f64) -> String {
    let t = text.trim();
    if of_text(t).is_some_and(|r| r.hi <= most) {
        return t.into(); // (a part that is not known stays)
    }
    if let Some((f, c, a, b)) = branches(t) {
        return format!("{f}({c}, {}, {})", lower(a, most), lower(b, most));
    }
    if t.starts_with('(') && closes_at_end(t) {
        return format!("({})", lower(&t[1..t.len() - 1], most));
    }
    (most as i32).to_string()
}

/// Is the last character the one that closes the first?
fn closes_at_end(s: &str) -> bool {
    let mut depth = 0;
    for (i, ch) in s.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1 == s.len();
                }
            }
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hi(s: &str) -> f64 {
        of_text(s).expect(s).hi
    }

    /// Lines of real fighters the servers' reading gets wrong.
    #[test]
    fn numbers_that_are_no_damage() {
        assert_eq!(hi("cond(numhelper(1520), 14, 12)"), 14.0);
        assert_eq!(hi("Cond(prevstateno=1100,70,50)"), 70.0);
        assert_eq!(hi("cond((prevstateno != [5000, 5999]), 20, 0)"), 20.0);
        assert_eq!(hi("20*9999"), 199_980.0);
        assert_eq!(
            hi(
                "cond(ishelper(1352), (70 + (random % 11)), cond(ishelper(1351), (190 + (random % 40)), 140))"
            ),
            229.0
        );
        assert_eq!(hi("cond(numhelper(1311), (enemy, lifemax), 110)"), 1000.0);
        assert_eq!(
            hi("cond(power >= 3000 && random < 333, lifemax * 2, 80)"),
            2000.0
        );
        let r = of_text("30 + var(5)").unwrap();
        assert!(r.vague && r.hi == 30.0);
    }

    #[test]
    fn only_what_is_over_comes_down() {
        // no less, no more than before
        assert_eq!(
            capped("cond(numhelper(1520), 14, 12)", 350).as_deref(),
            Some("cond(14, cond(numhelper(1520), 14, 12), 14)")
        );
        // the common hit stays, the deadly one is capped
        assert_eq!(
            capped("cond(random < 333, lifemax * 2, 80)", 350).as_deref(),
            Some("cond(350, cond(random < 333, 350, 80), 350)")
        );
        assert_eq!(capped("9999", 350).as_deref(), Some("350"));
        assert_eq!(capped("300", 350), None);
        for (t, most) in [
            ("cond(numhelper(1520), 14, 12)", 350),
            ("ifelse(var(3)=7000, 5000, 60)", 350),
            ("(cond(var(1), 9*114514, 40))", 350),
        ] {
            let c = capped(t, most).unwrap();
            let top = hi(&c);
            assert!(top <= f64::from(most), "{c}");
            assert_eq!(crate::profile::first_number(&c), Some(top as f32), "{c}");
            assert_eq!(capped(&c, most), None, "{c}");
        }
    }
}
