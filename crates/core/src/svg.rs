//! Drawings made of lines (SVG), put into the few words that Windows understands.
//!
//! Windows draws shapes, colours and gradients, but it knows no styles, no units, nothing that is used twice, and no text. All of
//! that is worked out here, and only what is known is written down again. So nothing outside of the file is ever asked for.
use crate::papers::{parse, Node};
use std::collections::HashMap;
use std::fmt::Write;
use std::rc::Rc;

/// The most one drawing may unpack to, and what is written for Windows.
const MOST: usize = 48 << 20;
/// The most elements that are drawn. A file of a few lines can ask for billions.
const MANY: usize = 300_000;

/// Across, then down: `x * 0 + y * 2 + 4`.
pub type M = [f32; 6];
const SAME: M = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    /// What Windows draws.
    pub xml: String,
    pub size: (f32, f32),
    pub words: Vec<Words>,
}
/// A line of text from one place on.
#[derive(Clone, Debug, PartialEq)]
pub struct Words {
    pub at: M,
    pub x: f32,
    pub y: f32,
    /// How much of it is to the left of that place: nothing, half or all.
    pub side: f32,
    pub runs: Vec<Run>,
}
/// Letters that look the same.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub text: String,
    pub size: f32,
    pub fonts: Vec<String>,
    pub weight: u16,
    pub slanted: bool,
    pub color: u32,
    pub part: f32,
    /// How far it is moved from where it would be.
    pub off: (f32, f32),
}

/// First `b`, then `a`.
fn mul(a: &M, b: &M) -> M {
    [a[0] * b[0] + a[2] * b[1], a[1] * b[0] + a[3] * b[1], a[0] * b[2] + a[2] * b[3], a[1] * b[2] + a[3] * b[3], a[0] * b[4] + a[2] * b[5] + a[4], a[1] * b[4] + a[3] * b[5] + a[5]]
}
/// A number from here on. They may stand without anything between them: `1.5.5-3`.
fn number(b: &[u8], i: &mut usize) -> Option<f32> {
    while b.get(*i).is_some_and(|c| c.is_ascii_whitespace() || *c == b',') {
        *i += 1;
    }
    let (from, mut dot) = (*i, false);
    let mut at = from;
    if matches!(b.get(at), Some(b'+' | b'-')) {
        at += 1;
    }
    while let Some(c) = b.get(at) {
        match c {
            b'0'..=b'9' => {}
            b'.' if !dot => dot = true,
            b'e' | b'E' if b.get(at + 1).is_some_and(u8::is_ascii_digit) || matches!(b.get(at + 1), Some(b'+' | b'-')) && b.get(at + 2).is_some_and(u8::is_ascii_digit) => {
                at += 2;
                while b.get(at).is_some_and(u8::is_ascii_digit) {
                    at += 1;
                }
                break;
            }
            _ => break,
        }
        at += 1;
    }
    let v = std::str::from_utf8(&b[from..at]).ok()?.parse::<f32>().ok().filter(|v| v.is_finite())?;
    *i = at;
    Some(v)
}
/// All the numbers, whatever else there is.
fn numbers(s: &str) -> Vec<f32> {
    let (b, mut i, mut out) = (s.as_bytes(), 0, vec![]);
    while i < b.len() {
        match number(b, &mut i) {
            Some(v) => out.push(v),
            None => i += 1,
        }
    }
    out
}
fn transform(s: &str) -> M {
    let mut m = SAME;
    for p in s.split(')') {
        let Some((name, v)) = p.split_once('(') else { continue };
        let v = numbers(v);
        let n = |i: usize, or: f32| v.get(i).copied().unwrap_or(or);
        let turn = |a: f32| {
            let (s, c) = a.to_radians().sin_cos();
            [c, s, -s, c, 0.0, 0.0]
        };
        let own = match name.trim_matches(|c: char| c.is_whitespace() || c == ',') {
            "matrix" if v.len() == 6 => [v[0], v[1], v[2], v[3], v[4], v[5]],
            "translate" => [1.0, 0.0, 0.0, 1.0, n(0, 0.0), n(1, 0.0)],
            "translateX" => [1.0, 0.0, 0.0, 1.0, n(0, 0.0), 0.0],
            "translateY" => [1.0, 0.0, 0.0, 1.0, 0.0, n(0, 0.0)],
            "scale" => [n(0, 1.0), 0.0, 0.0, n(1, n(0, 1.0)), 0.0, 0.0],
            "rotate" => mul(&mul(&[1.0, 0.0, 0.0, 1.0, n(1, 0.0), n(2, 0.0)], &turn(n(0, 0.0))), &[1.0, 0.0, 0.0, 1.0, -n(1, 0.0), -n(2, 0.0)]),
            "skewX" => [1.0, 0.0, n(0, 0.0).to_radians().tan(), 1.0, 0.0, 0.0],
            "skewY" => [1.0, n(0, 0.0).to_radians().tan(), 0.0, 1.0, 0.0, 0.0],
            _ => continue,
        };
        m = mul(&m, &own);
    }
    m
}
fn matrix(m: &M) -> String {
    format!("matrix({} {} {} {} {} {})", m[0], m[1], m[2], m[3], m[4], m[5])
}
/// The same way with everything set apart, as far as it can be understood.
fn path(s: &str) -> String {
    let (b, mut i, mut out) = (s.as_bytes(), 0, String::with_capacity(s.len() + s.len() / 4));
    let mut now = None;
    loop {
        while b.get(i).is_some_and(|c| c.is_ascii_whitespace() || *c == b',') {
            i += 1;
        }
        let Some(c) = b.get(i) else { break };
        if c.is_ascii_alphabetic() {
            now = Some(*c);
            i += 1;
        }
        let Some(c) = now.filter(|c| !out.is_empty() || matches!(c, b'M' | b'm')) else { break };
        let count = match c.to_ascii_lowercase() {
            b'm' | b'l' | b't' => 2,
            b'h' | b'v' => 1,
            b'c' => 6,
            b's' | b'q' => 4,
            b'a' => 7,
            b'z' => 0,
            _ => break,
        };
        let mut v = [0.0; 7];
        for (k, v) in v.iter_mut().enumerate().take(count) {
            if count == 7 && (k == 3 || k == 4) {
                // These two are one digit each, and often nothing stands behind them.
                while b.get(i).is_some_and(|c| c.is_ascii_whitespace() || *c == b',') {
                    i += 1;
                }
                let Some(c @ (b'0' | b'1')) = b.get(i) else { return out };
                *v = (c - b'0') as f32;
                i += 1;
            } else {
                let Some(n) = number(b, &mut i) else { return out };
                *v = n;
            }
        }
        out.push(c as char);
        for v in &v[..count] {
            let _ = write!(out, "{v} ");
        }
        now = match c {
            b'M' => Some(b'L'),
            b'm' => Some(b'l'),
            b'z' | b'Z' => None,
            c => Some(c),
        };
    }
    out
}
/// The box around a way as `path` writes it. Where a curve is led to counts as well, so it can be a little large.
fn around(s: &str) -> [f32; 4] {
    let (b, mut i) = (s.as_bytes(), 0);
    let ((mut x, mut y), mut first) = ((0.0, 0.0), (0.0, 0.0));
    let mut out = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    while let Some(c) = b.get(i).copied() {
        i += 1;
        let mut v = vec![];
        while let Some(n) = number(b, &mut i) {
            v.push(n);
        }
        i += b[i..].iter().take_while(|c| **c == b' ').count();
        let base = if c.is_ascii_lowercase() { (x, y) } else { (0.0, 0.0) };
        let points: Vec<(f32, f32)> = match c.to_ascii_lowercase() {
            b'h' => vec![(base.0 + v[0], y)],
            b'v' => vec![(x, base.1 + v[0])],
            b'a' => vec![(base.0 + v[5], base.1 + v[6])],
            b'z' => vec![first],
            _ => v.as_chunks::<2>().0.iter().map(|p| (base.0 + p[0], base.1 + p[1])).collect(),
        };
        // A bow can go this far beyond its ends.
        let more = if c.eq_ignore_ascii_case(&b'a') { v[0].abs().max(v[1].abs()) * 2.0 } else { 0.0 };
        for p in [(x, y)].iter().filter(|_| more > 0.0).chain(&points) {
            out = [out[0].min(p.0 - more), out[1].min(p.1 - more), out[2].max(p.0 + more), out[3].max(p.1 + more)];
        }
        if let Some(p) = points.last() {
            (x, y) = *p;
        }
        if c.eq_ignore_ascii_case(&b'm') {
            first = (x, y);
        }
    }
    out
}
fn inverse(m: &M) -> Option<M> {
    let d = m[0] * m[3] - m[1] * m[2];
    let [a, b, c, e] = [m[3] / d, -m[1] / d, -m[2] / d, m[0] / d];
    (d != 0.0 && d.is_finite()).then_some([a, b, c, e, -(a * m[4] + c * m[5]), -(b * m[4] + e * m[5])])
}
fn named(s: &str) -> Option<u32> {
    let mut all = NAMES.split_ascii_whitespace();
    while let (Some(n), Some(v)) = (all.next(), all.next()) {
        if n.eq_ignore_ascii_case(s) {
            return u32::from_str_radix(v, 16).ok();
        }
    }
    None
}
/// A colour and how much of it there is.
fn color(s: &str) -> Option<(u32, f32)> {
    if let Some(h) = s.strip_prefix('#') {
        let v = u32::from_str_radix(h, 16).ok()?;
        let wide = |v: u32, n: u32| (0..n).rev().fold(0, |o, i| (o << 8) | (((v >> (i * 4)) & 15) * 17));
        return match h.len() {
            3 => Some((wide(v, 3), 1.0)),
            4 => Some((wide(v >> 4, 3), (v & 15) as f32 / 15.0)),
            6 => Some((v, 1.0)),
            8 => Some((v >> 8, (v & 255) as f32 / 255.0)),
            _ => None,
        };
    }
    let Some((name, rest)) = s.split_once('(') else { return if s.eq_ignore_ascii_case("transparent") { Some((0, 0.0)) } else { named(s).map(|c| (c, 1.0)) } };
    let part = |s: &str, of: f32| match s.strip_suffix('%') {
        Some(p) => p.parse::<f32>().ok().map(|v| v / 100.0 * of),
        None => s.trim_end_matches("deg").parse().ok(),
    };
    let v: Vec<&str> = rest.trim_end_matches(')').split([' ', ',', '/']).filter(|s| !s.is_empty()).collect();
    let a = v.get(3).and_then(|a| part(a, 1.0)).unwrap_or(1.0).clamp(0.0, 1.0);
    let byte = |v: f32| v.round().clamp(0.0, 255.0) as u32;
    let rgb = match name.to_ascii_lowercase().as_str() {
        "rgb" | "rgba" => [byte(part(v.first()?, 255.0)?), byte(part(v.get(1)?, 255.0)?), byte(part(v.get(2)?, 255.0)?)],
        "hsl" | "hsla" => {
            let (h, s, l) = (part(v.first()?, 360.0)?.rem_euclid(360.0), part(v.get(1)?, 1.0)?.clamp(0.0, 1.0), part(v.get(2)?, 1.0)?.clamp(0.0, 1.0));
            [0.0, 8.0, 4.0].map(|n: f32| {
                let k = (n + h / 30.0) % 12.0;
                byte((l - s * l.min(1.0 - l) * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)) * 255.0)
            })
        }
        _ => return None,
    };
    Some((rgb[0] << 16 | rgb[1] << 8 | rgb[2], a))
}
/// What `url(#name)` names, and what comes behind it.
fn link(s: &str) -> Option<(&str, &str)> {
    let (id, rest) = s.trim().strip_prefix("url(")?.split_once(')')?;
    Some((id.trim().trim_matches(['"', '\'']).strip_prefix('#')?, rest.trim()))
}
/// How a box of its own numbers is laid into the room there is.
fn fit(b: &[f32], w: f32, h: f32, how: &str) -> M {
    let [x, y, bw, bh] = b[..] else { return SAME };
    if bw <= 0.0 || bh <= 0.0 {
        return SAME;
    }
    let (mut kx, mut ky) = (w / bw, h / bh);
    if !how.contains("none") {
        let k = if how.contains("slice") { kx.max(ky) } else { kx.min(ky) };
        (kx, ky) = (k, k);
    }
    let part = |least: &str, most: &str| {
        if how.contains(least) {
            0.0
        } else if how.contains(most) {
            1.0
        } else {
            0.5
        }
    };
    [kx, 0.0, 0.0, ky, (w - bw * kx) * part("xMin", "xMax") - x * kx, (h - bh * ky) * part("YMin", "YMax") - y * ky]
}

// Styles.

/// One element of a path of them: its name, and the classes and numbers it must have.
struct Step {
    tag: String,
    parts: Vec<String>,
    /// The one before is right above it.
    child: bool,
}
struct Rule {
    steps: Vec<Step>,
    weight: (usize, usize, usize),
    sets: Rc<Vec<(String, String)>>,
}
fn sets(s: &str) -> Vec<(String, String)> {
    // What is packed into the file can have these in the middle.
    let mut out = vec![];
    let (mut from, mut deep, mut quote) = (0, 0, None);
    for (i, c) in s.bytes().chain(*b";").enumerate() {
        match (quote, c) {
            (Some(q), c) if q == c => quote = None,
            (None, b'"' | b'\'') => quote = Some(c),
            (None, b'(') => deep += 1,
            (None, b')') => deep -= 1,
            _ => {}
        }
        if i == s.len() || c == b';' && deep <= 0 && quote.is_none() {
            if let Some((k, v)) = s[from..i].split_once(':') {
                out.push((k.trim().to_string(), v.split("!important").next().unwrap_or("").trim().to_string()));
            }
            from = i + 1;
        }
    }
    out
}
fn rules(s: &str, out: &mut Vec<Rule>) {
    let mut text = String::with_capacity(s.len());
    let mut rest = s;
    while let Some((a, b)) = rest.split_once("/*") {
        text.push_str(a);
        rest = b.split_once("*/").map_or("", |b| b.1);
    }
    text.push_str(rest);
    let text = text.replace("<!--", "").replace("-->", "");
    let mut rest = &text[..];
    while let Some(open) = rest.find('{') {
        let head = rest[..open].trim();
        if let Some(i) = head.rfind(';').filter(|_| head.starts_with('@')) {
            // One that stands alone.
            rest = &rest[rest.find('@').unwrap_or(0) + i + 1..];
            continue;
        }
        let mut deep = 0;
        let end = rest[open..].bytes().position(|c| {
            deep += (c == b'{') as i32 - (c == b'}') as i32;
            deep == 0
        });
        let end = end.map_or(rest.len(), |e| open + e);
        let body = &rest[open + 1..end];
        rest = rest.get(end + 1..).unwrap_or("");
        // For paper, for the dark, for things that move: this is how it looks without all that.
        if head.starts_with('@') {
            continue;
        }
        let own = Rc::new(sets(body));
        for one in head.split(',') {
            if out.len() >= 5000 {
                return;
            }
            if let Some(steps) = steps(one) {
                let count = |f: fn(&Step) -> usize| steps.iter().map(f).sum();
                let weight =
                    (count(|s| s.parts.iter().filter(|p| p.starts_with('#')).count()), count(|s| s.parts.iter().filter(|p| p.starts_with('.')).count()), count(|s| !s.tag.is_empty() as usize));
                out.push(Rule { steps, weight, sets: own.clone() });
            }
        }
    }
}
fn steps(s: &str) -> Option<Vec<Step>> {
    let (mut out, mut child) = (vec![], false);
    for w in s.replace('>', " > ").split_whitespace() {
        if w == ">" {
            child = true;
            continue;
        }
        let w = if w == ":root" { "svg" } else { w };
        if w.contains([':', '[', '+', '~']) {
            return None;
        }
        let first = w.find(['.', '#']).unwrap_or(w.len());
        let (tag, mut rest) = w.split_at(first);
        let mut parts = vec![];
        while !rest.is_empty() {
            let end = rest[1..].find(['.', '#']).map_or(rest.len(), |e| e + 1);
            parts.push(rest[..end].to_string());
            rest = &rest[end..];
        }
        out.push(Step { tag: tag.trim_matches('*').into(), parts, child: std::mem::take(&mut child) });
    }
    (!out.is_empty()).then_some(out)
}
fn fits(s: &Step, n: &Node) -> bool {
    (s.tag.is_empty() || s.tag == n.name) && s.parts.iter().all(|p| if let Some(id) = p.strip_prefix('#') { n.attr("id") == id } else { n.attr("class").split_whitespace().any(|c| c == &p[1..]) })
}

/// What goes on from an element to what is inside of it, as far as this has to know it.
#[derive(Clone)]
struct Look {
    at: M,
    /// What per cents are of.
    room: (f32, f32),
    color: u32,
    fill: Option<(u32, f32)>,
    part: f32,
    size: f32,
    fonts: Rc<Vec<String>>,
    weight: u16,
    slanted: bool,
    side: f32,
    /// How far below the line it is meant to be, in parts of its size.
    low: f32,
    hidden: bool,
}
type Own = Vec<(String, String)>;
fn of<'a>(own: &'a Own, k: &str) -> Option<&'a str> {
    own.iter().rev().find(|o| o.0 == k).map(|o| o.1.as_str()).filter(|v| !v.is_empty())
}
/// The number in front of a unit, in pixels. `all`: what per cents are of.
fn length(s: &str, all: f32, size: f32) -> Option<f32> {
    let (b, mut i) = (s.as_bytes(), 0);
    let v = number(b, &mut i)?;
    Some(
        v * match s[i..].trim() {
            "%" => return Some(v * all / 100.0),
            "pt" => 96.0 / 72.0,
            "pc" => 16.0,
            "in" => 96.0,
            "cm" => 96.0 / 2.54,
            "mm" => 96.0 / 25.4,
            "em" => size,
            "ex" | "ch" => size / 2.0,
            "rem" => 16.0,
            _ => 1.0,
        },
    )
}
fn share(s: &str) -> Option<f32> {
    length(s, 1.0, 0.0).map(|v| v.clamp(0.0, 1.0))
}

struct Work<'a> {
    ids: HashMap<&'a str, &'a Node>,
    /// Which one each is inside of.
    above: HashMap<*const Node, &'a Node>,
    rules: Vec<Rule>,
    /// The rules by what the last element must be called.
    by: HashMap<String, Vec<usize>>,
    /// Values that have names of their own.
    values: HashMap<String, String>,
    /// What is pointed to, by the number it gets, and the colour that stands for it.
    paints: HashMap<&'a str, (usize, (u32, f32))>,
    clips: HashMap<&'a str, usize>,
    /// Clips that were made for something that is filled with pictures.
    made: usize,
    out: String,
    words: Vec<Words>,
    left: usize,
}

pub fn read(b: &[u8]) -> Option<Drawing> {
    let open;
    let b = if b.starts_with(&[0x1f, 0x8b, 8]) {
        open = unpacked(b)?;
        &open[..]
    } else {
        b
    };
    if b.len() > MOST {
        return None;
    }
    let text = String::from_utf8_lossy(b);
    let top = parse(&entities(&text))?;
    if top.name != "svg" {
        return None;
    }
    let mut w = Work {
        ids: HashMap::new(),
        above: HashMap::new(),
        rules: vec![],
        by: HashMap::new(),
        values: HashMap::new(),
        paints: HashMap::new(),
        clips: HashMap::new(),
        made: 0,
        out: String::new(),
        words: vec![],
        left: MANY,
    };
    let (mut todo, mut later) = (vec![&top], vec![]);
    while let Some(n) = todo.pop() {
        if !n.attr("id").is_empty() {
            w.ids.entry(n.attr("id")).or_insert(n);
        }
        match n.name.as_str() {
            "style" => rules(&n.text, &mut w.rules),
            "linearGradient" | "radialGradient" | "clipPath" | "mask" => later.push(n),
            _ => {}
        }
        for k in &n.kids {
            w.above.insert(k, n);
        }
        todo.extend(n.kids.iter().rev());
    }
    for (i, r) in w.rules.iter().enumerate() {
        let s = &r.steps[r.steps.len() - 1];
        w.by.entry(s.parts.first().unwrap_or(&s.tag).clone()).or_default().push(i);
    }
    for (k, v) in w.rules.iter().flat_map(|r| r.sets.iter()).chain(&sets(top.attr("style"))).filter(|s| s.0.starts_with("--")) {
        w.values.insert(k.clone(), v.clone());
    }

    let own = w.own(&top);
    let ruler = numbers(of(&own, "viewBox").unwrap_or(""));
    let ruler = if ruler.len() == 4 && ruler[2] > 0.0 && ruler[3] > 0.0 { ruler } else { vec![] };
    let side = |k: &str| of(&own, k).filter(|v| !v.ends_with('%')).and_then(|v| length(v, 0.0, 16.0)).filter(|v| *v > 0.0);
    // One side is enough when the shape is known.
    let size = match (side("width"), side("height"), &ruler[..]) {
        (Some(w), Some(h), _) => (w, h),
        (Some(w), None, [_, _, bw, bh]) => (w, w * bh / bw),
        (None, Some(h), [_, _, bw, bh]) => (h * bw / bh, h),
        (_, _, [_, _, bw, bh]) => (*bw, *bh),
        (w, h, _) => (w.unwrap_or(300.0), h.unwrap_or(150.0)),
    };
    let at = fit(&ruler, size.0, size.1, of(&own, "preserveAspectRatio").unwrap_or(""));
    let room = if let [_, _, w, h] = ruler[..] { (w, h) } else { size };
    let look = Look { at, room, color: 0, fill: Some((0, 1.0)), part: 1.0, size: 16.0, fonts: Rc::new(vec![]), weight: 400, slanted: false, side: 0.0, low: 0.0, hidden: false };

    // What others point to comes first.
    w.out.push_str(r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"><defs>"#);
    for (i, n) in later.iter().enumerate() {
        let id = n.attr("id");
        match n.name.as_str() {
            _ if id.is_empty() => {}
            "clipPath" | "mask" => {
                if n.name == "clipPath" || w.plain(n, None, 0) {
                    w.clips.entry(id).or_insert(i);
                }
            }
            _ => w.gradient(n, i, &look),
        }
    }
    for n in later.iter().filter(|n| matches!(n.name.as_str(), "clipPath" | "mask")) {
        let Some(i) = w.clips.get(n.attr("id")).copied() else { continue };
        let own = w.own(n);
        let _ = write!(w.out, r#"<clipPath id="c{i}""#);
        let inside = if n.name == "mask" { "maskContentUnits" } else { "clipPathUnits" };
        if of(&own, inside) == Some("objectBoundingBox") {
            w.out.push_str(r#" clipPathUnits="objectBoundingBox""#);
        }
        w.out.push('>');
        let m = of(&own, "transform").map_or(SAME, transform);
        for k in &n.kids {
            w.element(k, &look, Some(&m), 0)?;
        }
        w.out.push_str("</clipPath>");
    }
    let _ = write!(w.out, r#"</defs><g transform="{}">"#, matrix(&at));
    let look = w.look(&own, &look);
    w.group(&top, &own, &look, None, None, 0)?;
    w.out.push_str("</g></svg>");
    Some(Drawing { xml: w.out, size, words: w.words })
}
/// GZIP: what is inside, without the head.
fn unpacked(b: &[u8]) -> Option<Vec<u8>> {
    let (flags, mut i) = (*b.get(3)?, 10);
    if flags & 4 != 0 {
        i += 2 + u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?]) as usize;
    }
    for bit in [8, 16] {
        if flags & bit != 0 {
            i += b.get(i..)?.iter().position(|c| *c == 0)? + 1;
        }
    }
    i += (flags & 2) as usize;
    miniz_oxide::inflate::decompress_to_vec_with_limit(b.get(i..)?, MOST).ok()
}
/// Some programs give names to what they write often. Names within those are left alone, as they could go on for ever.
fn entities(s: &str) -> std::borrow::Cow<'_, str> {
    let mut all = vec![];
    for p in s.split("<!ENTITY").skip(1) {
        let Some((name, rest)) = p.trim_start().split_once(char::is_whitespace) else { continue };
        let rest = rest.trim_start();
        let Some(q) = rest.chars().next().filter(|q| matches!(q, '"' | '\'')) else { continue };
        if let Some((v, _)) = rest[1..].split_once(q).filter(|v| v.0.len() < 2000) {
            all.push((name, v));
        }
    }
    if all.is_empty() {
        return s.into();
    }
    let mut out = String::with_capacity(s.len());
    let mut parts = s.split('&');
    out.push_str(parts.next().unwrap_or(""));
    for p in parts {
        match p.split_once(';').and_then(|(n, rest)| Some((all.iter().find(|a| a.0 == n)?.1, rest))) {
            Some((v, rest)) if out.len() < MOST => {
                out.push_str(v);
                out.push_str(rest);
            }
            _ => {
                out.push('&');
                out.push_str(p);
            }
        }
    }
    out.into()
}

impl<'a> Work<'a> {
    /// Everything that is said about an element, the last word last.
    fn own(&self, n: &Node) -> Own {
        let mut out: Own = n.attrs.iter().map(|(k, v)| (k.strip_prefix("xlink:").unwrap_or(k).to_string(), v.trim().to_string())).collect();
        if !self.rules.is_empty() {
            let id = format!("#{}", n.attr("id"));
            let names = n.attr("class").split_whitespace().map(|c| format!(".{c}")).chain([id, n.name.clone(), String::new()]);
            let mut all: Vec<usize> = names.filter_map(|k| self.by.get(&k)).flatten().copied().filter(|i| self.meets(&self.rules[*i].steps, n)).collect();
            all.sort_by_key(|i| (self.rules[*i].weight, *i));
            all.dedup();
            out.extend(all.iter().flat_map(|i| self.rules[*i].sets.iter().cloned()));
        }
        out.extend(sets(n.attr("style")));
        for v in out.iter_mut().filter(|v| v.1.contains("var(")) {
            // The value of that name, or what is to be taken if there is none.
            let Some((a, rest)) = v.1.split_once("var(") else { continue };
            let Some((inner, b)) = rest.rsplit_once(')') else { continue };
            let (name, or) = inner.split_once(',').unwrap_or((inner, ""));
            v.1 = format!("{a}{}{b}", self.values.get(name.trim()).map_or(or.trim(), |v| v));
        }
        out
    }
    fn meets(&self, steps: &[Step], n: &Node) -> bool {
        let Some((s, rest)) = steps.split_last() else { return true };
        if !fits(s, n) {
            return false;
        }
        let Some(before) = rest.last() else { return true };
        let mut up = self.above.get(&(n as *const Node));
        while let Some(n) = up {
            if fits(before, n) && self.meets(rest, n) {
                return true;
            }
            if s.child {
                return false;
            }
            up = self.above.get(&(*n as *const Node));
        }
        false
    }
    /// A mask that only says "here" and "not here", so that it is a clip as well.
    fn plain(&self, n: &Node, fill: Option<&str>, deep: usize) -> bool {
        deep < 20
            && n.kids.iter().all(|k| {
                let own = self.own(k);
                let fill = of(&own, "fill").or(fill);
                match k.name.as_str() {
                    "g" | "clipPath" => self.plain(k, fill, deep + 1),
                    "title" | "desc" | "defs" => true,
                    "path" | "rect" | "circle" | "ellipse" | "polygon" => {
                        let light = fill.and_then(color).is_some_and(|(c, a)| a == 1.0 && [c >> 16, c >> 8, c].iter().all(|v| v & 255 > 200));
                        light && of(&own, "stroke").is_none_or(|s| s == "none") && of(&own, "opacity").is_none_or(|o| o == "1")
                    }
                    _ => false,
                }
            })
    }
    fn gradient(&mut self, n: &'a Node, i: usize, look: &Look) {
        // One can go on from another.
        let (mut own, mut stops, mut now): (Own, &[Node], _) = (vec![], &[], n);
        for _ in 0..10 {
            own.splice(0..0, self.own(now));
            if !stops.iter().any(|s| s.name == "stop") {
                stops = &now.kids;
            }
            let to = self.own(now);
            match of(&to, "href").and_then(|h| self.ids.get(h.strip_prefix('#')?)).filter(|t| t.name.ends_with("Gradient")) {
                Some(t) => now = t,
                None => break,
            }
        }
        let stops: Vec<Own> = stops.iter().filter(|s| s.name == "stop").map(|s| self.own(s)).collect();
        let colors: Vec<(u32, f32)> = stops
            .iter()
            .map(|s| {
                let (c, a) = match of(s, "stop-color").unwrap_or("black") {
                    c if c.eq_ignore_ascii_case("currentcolor") => (of(s, "color").and_then(color).map_or(look.color, |c| c.0), 1.0),
                    c => color(c).unwrap_or((0, 1.0)),
                };
                (c, a * of(s, "stop-opacity").and_then(share).unwrap_or(1.0))
            })
            .collect();
        let id = n.attr("id");
        if self.paints.contains_key(id) || colors.is_empty() {
            return;
        }
        self.paints.insert(id, (i, colors[colors.len() / 2]));
        let _ = write!(self.out, r#"<{} id="p{i}""#, n.name);
        let whole = of(&own, "gradientUnits") == Some("userSpaceOnUse");
        let (w, h) = if whole { look.room } else { (1.0, 1.0) };
        let all: &[(&str, f32)] =
            if n.name == "linearGradient" { &[("x1", w), ("y1", h), ("x2", w), ("y2", h)] } else { &[("cx", w), ("cy", h), ("r", w.hypot(h) / 2f32.sqrt()), ("fx", w), ("fy", h)] };
        for (k, all) in all {
            if let Some(v) = of(&own, k).and_then(|v| length(v, *all, 16.0)) {
                let _ = write!(self.out, r#" {k}="{v}""#);
            }
        }
        if whole {
            self.out.push_str(r#" gradientUnits="userSpaceOnUse""#);
        }
        if let Some(t) = of(&own, "gradientTransform") {
            let _ = write!(self.out, r#" gradientTransform="{}""#, matrix(&transform(t)));
        }
        if let Some(s) = of(&own, "spreadMethod").filter(|s| matches!(*s, "reflect" | "repeat")) {
            let _ = write!(self.out, r#" spreadMethod="{s}""#);
        }
        self.out.push('>');
        let mut last = 0.0;
        for (s, (c, a)) in stops.iter().zip(&colors) {
            last = of(s, "offset").and_then(share).unwrap_or(0.0).max(last);
            let _ = write!(self.out, r##"<stop offset="{last}" stop-color="#{c:06x}" stop-opacity="{a}"/>"##);
        }
        let _ = write!(self.out, "</{}>", n.name);
    }
    /// What goes on to the elements inside.
    fn look(&self, own: &Own, up: &Look) -> Look {
        let mut l = up.clone();
        let get = |k: &str| of(own, k).filter(|v| *v != "inherit");
        if let Some(c) = get("color").and_then(color) {
            l.color = c.0;
        }
        if let Some(f) = get("fill") {
            l.fill = self.paint(f, &l).and_then(|(_, seen)| seen);
        }
        if let (Some(a), Some(f)) = (get("fill-opacity").and_then(share), &mut l.fill) {
            f.1 *= a;
        }
        if let Some(a) = get("opacity").and_then(share) {
            l.part *= a;
        }
        let mut family = get("font-family");
        if let Some(f) = get("font") {
            // `italic bold 12px/1.4 Arial, serif`
            if let Some((at, size)) = f.match_indices(|c: char| c.is_ascii_digit() || c == '.').find_map(|(i, _)| {
                let end = f[i..].find([' ', '/']).map_or(f.len(), |e| i + e);
                (i == 0 || f[..i].ends_with(' ')).then(|| f[i..end].ends_with(|c: char| c.is_ascii_alphabetic() || c == '%').then(|| length(&f[i..end], up.size, up.size))?).flatten().map(|v| (i, v))
            }) {
                l.size = size;
                family = family.or(f[at..].split_once(' ').map(|f| f.1));
                l.slanted = f[..at].contains("italic") || f[..at].contains("oblique");
                l.weight = f[..at].split_whitespace().find_map(weight).unwrap_or(400);
            }
        }
        if let Some(s) = get("font-size") {
            l.size = length(s, up.size, up.size).unwrap_or(match s {
                "small" => 13.0,
                "large" => 18.0,
                "x-large" => 24.0,
                _ => up.size,
            });
        }
        if let Some(f) = family {
            l.fonts = Rc::new(f.split(',').map(|f| f.trim().trim_matches(['"', '\'']).to_string()).collect());
        }
        if let Some(w) = get("font-weight").and_then(weight) {
            l.weight = w;
        }
        if let Some(s) = get("font-style") {
            l.slanted = s != "normal";
        }
        if let Some(s) = get("text-anchor") {
            l.side = if s == "middle" {
                0.5
            } else if s == "end" {
                1.0
            } else {
                0.0
            };
        }
        if let Some(b) = get("dominant-baseline").or(get("alignment-baseline")) {
            l.low = match b {
                "middle" => 0.27,
                "central" => 0.35,
                "hanging" | "text-before-edge" | "before-edge" | "text-top" => 0.8,
                _ => 0.0,
            };
        }
        if let Some(v) = get("visibility") {
            l.hidden = v != "visible";
        }
        if let Some(t) = get("transform") {
            l.at = mul(&l.at, &transform(t));
        }
        l
    }
    /// How Windows has to be told what to fill something with, and the one colour that is most like it.
    #[allow(clippy::type_complexity)]
    fn paint(&self, s: &str, look: &Look) -> Option<(String, Option<(u32, f32)>)> {
        if s.eq_ignore_ascii_case("none") {
            return Some(("none".into(), None));
        }
        if s.eq_ignore_ascii_case("currentcolor") {
            return Some((format!("#{:06x}", look.color), Some((look.color, 1.0))));
        }
        if let Some((id, or)) = link(s) {
            return match self.paints.get(id) {
                Some((i, c)) => Some((format!("url(#p{i})"), Some(*c))),
                None => self.paint(if or.is_empty() { "none" } else { or }, look),
            };
        }
        let (c, a) = color(s)?;
        Some((format!("#{c:06x}"), Some((c, a))))
    }
    /// What Windows is told about how an element looks.
    fn say(&mut self, own: &Own, l: &Look) {
        for (k, more) in [("fill", "fill-opacity"), ("stroke", "stroke-opacity")] {
            let mut part = of(own, more).and_then(share);
            if let Some((p, c)) = of(own, k).and_then(|v| self.paint(v, l)) {
                let _ = write!(self.out, r#" {k}="{p}""#);
                if let Some((_, a)) = c.filter(|c| c.1 < 1.0 && !p.starts_with("url")) {
                    part = Some(part.unwrap_or(1.0) * a);
                }
            }
            if let Some(p) = part {
                let _ = write!(self.out, r#" {more}="{p}""#);
            }
        }
        let all = l.room.0.hypot(l.room.1) / 2f32.sqrt();
        for k in ["stroke-width", "stroke-dashoffset", "stroke-miterlimit"] {
            if let Some(v) = of(own, k).and_then(|v| length(v, all, l.size)) {
                let _ = write!(self.out, r#" {k}="{v}""#);
            }
        }
        if let Some(d) = of(own, "stroke-dasharray") {
            let mut v: Vec<f32> = d.split([' ', ',']).filter_map(|d| length(d, all, l.size)).map(|d| d.max(0.0)).collect();
            if v.len() % 2 == 1 {
                v.extend_from_within(..);
            }
            if v.iter().sum::<f32>() > 0.0 {
                let _ = write!(self.out, r#" stroke-dasharray="{}""#, v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(" "));
            } else {
                self.out.push_str(r#" stroke-dasharray="none""#);
            }
        }
        for (k, all) in [("fill-rule", "nonzero evenodd"), ("stroke-linecap", "butt round square"), ("stroke-linejoin", "miter round bevel"), ("visibility", "visible hidden collapse")] {
            if let Some(v) = of(own, k).filter(|v| all.split(' ').any(|a| a == *v)) {
                let _ = write!(self.out, r#" {k}="{v}""#);
            }
        }
        if let Some(a) = of(own, "opacity").and_then(share).filter(|a| *a < 1.0) {
            let _ = write!(self.out, r#" opacity="{a}""#);
        }
        if let Some(i) = of(own, "clip-path").or(of(own, "mask")).and_then(link).and_then(|l| self.clips.get(l.0)) {
            let _ = write!(self.out, r#" clip-path="url(#c{i})""#);
        }
    }
    /// An element and what is inside of it. `clip`: it only says where others may be seen, and is moved by this. Nothing when
    /// there is too much of it.
    fn element(&mut self, n: &Node, up: &Look, clip: Option<&M>, deep: usize) -> Option<()> {
        self.left = self.left.checked_sub(1)?;
        if deep > 150 || self.out.len() > MOST {
            return None;
        }
        let shape = match n.name.as_str() {
            "g" | "a" | "switch" | "svg" | "use" | "text" | "image" => false,
            "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" => true,
            _ => return Some(()),
        };
        let mut own = self.own(n);
        if of(&own, "display") == Some("none") {
            return Some(());
        }
        let mut l = self.look(&own, up);
        if !shape {
            return match n.name.as_str() {
                "text" => {
                    if clip.is_none() {
                        self.text(n, &l);
                    }
                    Some(())
                }
                "image" => {
                    if clip.is_none() {
                        self.image(&own, &l);
                    }
                    Some(())
                }
                "svg" => self.inner(n, own, &mut l, clip, None, deep),
                "use" => {
                    let Some(to) = of(&own, "href").and_then(|h| self.ids.get(h.strip_prefix('#')?)).copied() else { return Some(()) };
                    let by = |k: &str, all: f32| of(&own, k).and_then(|v| length(v, all, l.size)).unwrap_or(0.0);
                    let m = [1.0, 0.0, 0.0, 1.0, by("x", l.room.0), by("y", l.room.1)];
                    l.at = mul(&l.at, &m);
                    own.push(("transform".into(), format!("{} {}", of(&own, "transform").unwrap_or(""), matrix(&m))));
                    self.group(to, &own, &l, clip, Some(&own), deep)
                }
                _ => self.group(n, &own, &l, clip, None, deep),
            };
        }
        let (w, h) = l.room;
        let all = w.hypot(h) / 2f32.sqrt();
        let mut body = String::new();
        let sides: &[(&str, f32)] = match n.name.as_str() {
            "path" => {
                // Styles can hold the way as well.
                body = of(&own, "d").map(|d| path(d.trim_start_matches("path(").trim_matches(['"', '\'', ')']))).unwrap_or_default();
                &[]
            }
            "polyline" | "polygon" => {
                let v = numbers(of(&own, "points").unwrap_or(""));
                v.as_chunks::<2>().0.iter().for_each(|p| {
                    let _ = write!(body, "{} {} ", p[0], p[1]);
                });
                &[]
            }
            "rect" => &[("x", w), ("y", h), ("width", w), ("height", h), ("rx", w), ("ry", h)],
            "circle" => &[("cx", w), ("cy", h), ("r", all)],
            "ellipse" => &[("cx", w), ("cy", h), ("rx", w), ("ry", h)],
            _ => &[("x1", w), ("y1", h), ("x2", w), ("y2", h)],
        };
        if sides.is_empty() && body.is_empty() {
            return Some(());
        }
        let mut made = format!("<{}", n.name);
        if sides.is_empty() {
            let _ = write!(made, r#" {}="{}""#, if n.name == "path" { "d" } else { "points" }, body.trim_end());
        }
        for (k, all) in sides {
            // Corners that are round one way are round the other way too.
            let other = match *k {
                "rx" => of(&own, "ry"),
                "ry" => of(&own, "rx"),
                _ => None,
            };
            if let Some(v) = of(&own, k).filter(|v| *v != "auto").or(other).and_then(|v| length(v, *all, l.size)) {
                let _ = write!(made, r#" {k}="{}""#, if k.len() == 1 && *k != "r" || k.starts_with('c') || n.name == "line" { v } else { v.max(0.0) });
            }
        }
        let t = of(&own, "transform").map(transform);
        let tiles = of(&own, "fill").and_then(link).and_then(|i| self.ids.get(i.0)).copied().filter(|p| p.name == "pattern" && clip.is_none());
        if let Some(p) = tiles {
            let v = |k: &str, all: f32| of(&own, k).and_then(|v| length(v, all, l.size)).unwrap_or(0.0);
            let (cx, cy, r) = (v("cx", w), v("cy", h), v("r", all));
            let b = match n.name.as_str() {
                "path" => around(&body),
                "rect" => [v("x", w), v("y", h), v("x", w) + v("width", w), v("y", h) + v("height", h)],
                "circle" => [cx - r, cy - r, cx + r, cy + r],
                "ellipse" => [cx - v("rx", w), cy - v("ry", h), cx + v("rx", w), cy + v("ry", h)],
                _ => around(&format!("M{body}")),
            };
            self.made += 1;
            let _ = write!(self.out, r##"<clipPath id="m{}">{made}/></clipPath><g clip-path="url(#m{})""##, self.made, self.made);
            if let Some(t) = t {
                let _ = write!(self.out, r#" transform="{}""#, matrix(&t));
            }
            self.out.push('>');
            self.tiles(p, b, &l, deep)?;
            self.out.push_str("</g>");
        }
        self.out.push_str(&made);
        match clip {
            Some(m) => {
                let m = t.map_or(*m, |t| mul(m, &t));
                if m != SAME {
                    let _ = write!(self.out, r#" transform="{}""#, matrix(&m));
                }
                if of(&own, "clip-rule") == Some("evenodd") {
                    self.out.push_str(r#" clip-rule="evenodd""#);
                }
            }
            None => {
                if let Some(t) = t {
                    let _ = write!(self.out, r#" transform="{}""#, matrix(&t));
                }
                self.say(&own, &l);
            }
        }
        self.out.push_str("/>");
        Some(())
    }
    /// Fills the box `b` with a picture, again and again.
    fn tiles(&mut self, n: &Node, [x0, y0, x1, y1]: [f32; 4], l: &Look, deep: usize) -> Option<()> {
        let own = self.own(n);
        let (bw, bh) = (x1 - x0, y1 - y0);
        let by_box = of(&own, "patternUnits") != Some("userSpaceOnUse");
        let (w, h) = if by_box { (1.0, 1.0) } else { l.room };
        let get = |k: &str, all: f32| of(&own, k).and_then(|v| length(v, all, l.size)).unwrap_or(0.0);
        let (mut x, mut y, mut w, mut h) = (get("x", w), get("y", h), get("width", w), get("height", h));
        if by_box {
            (x, y, w, h) = (x0 + x * bw, y0 + y * bh, w * bw, h * bh);
        }
        let turn = of(&own, "patternTransform").map_or(SAME, transform);
        let Some(back) = inverse(&turn).filter(|_| w > 0.0 && h > 0.0 && bw > 0.0 && bh > 0.0) else { return Some(()) };
        let ruler = numbers(of(&own, "viewBox").unwrap_or(""));
        let inner = match of(&own, "patternContentUnits") {
            _ if ruler.len() == 4 => fit(&ruler, w, h, of(&own, "preserveAspectRatio").unwrap_or("")),
            Some("objectBoundingBox") => [bw, 0.0, 0.0, bh, 0.0, 0.0],
            _ => SAME,
        };
        // Which ones are needed, as the pattern sees the box.
        let all = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].map(|(x, y)| (back[0] * x + back[2] * y + back[4], back[1] * x + back[3] * y + back[5]));
        let span = |f: fn(&(f32, f32)) -> f32, at: f32, size: f32| {
            let (low, high) = all.iter().map(f).fold((f32::MAX, f32::MIN), |m, v| (m.0.min(v), m.1.max(v)));
            (((low - at) / size + 0.001).floor() as i32, ((high - at) / size - 0.001).ceil() as i32)
        };
        let ((i0, i1), (k0, k1)) = (span(|p| p.0, x, w), span(|p| p.1, y, h));
        // More than this cannot be told apart.
        if (i1 as i64 - i0 as i64) * (k1 as i64 - k0 as i64) > 20_000 {
            return Some(());
        }
        let inside = Look { fill: Some((0, 1.0)), ..l.clone() };
        for (i, k) in (i0..i1).flat_map(|i| (k0..k1).map(move |k| (i, k))) {
            let m = mul(&mul(&turn, &[1.0, 0.0, 0.0, 1.0, x + i as f32 * w, y + k as f32 * h]), &inner);
            let _ = write!(self.out, r#"<g transform="{}">"#, matrix(&m));
            let inside = Look { at: mul(&l.at, &m), ..inside.clone() };
            for n in &n.kids {
                self.element(n, &inside, None, deep + 1)?;
            }
            self.out.push_str("</g>");
        }
        Some(())
    }
    /// What is inside of `n`, together. `by`: it is shown because somebody points to it.
    fn group(&mut self, n: &Node, own: &Own, l: &Look, clip: Option<&M>, by: Option<&Own>, deep: usize) -> Option<()> {
        let t = of(own, "transform").map(transform);
        let inner = clip.map(|m| t.map_or(*m, |t| mul(m, &t)));
        if clip.is_none() {
            self.out.push_str("<g");
            if let Some(t) = t {
                let _ = write!(self.out, r#" transform="{}""#, matrix(&t));
            }
            self.say(own, l);
            self.out.push('>');
        }
        match by {
            Some(by) if matches!(n.name.as_str(), "symbol" | "svg") => {
                let own = self.own(n);
                let mut l = self.look(&own, l);
                self.inner(n, own, &mut l, inner.as_ref(), Some(by), deep + 1)?;
            }
            Some(_) => self.element(n, l, inner.as_ref(), deep + 1)?,
            None => {
                for k in &n.kids {
                    self.element(k, l, inner.as_ref(), deep + 1)?;
                }
            }
        }
        if clip.is_none() {
            self.out.push_str("</g>");
        }
        Some(())
    }
    /// A drawing within the drawing, with a ruler of its own. `by`: what points to it can say how large it is.
    fn inner(&mut self, n: &Node, mut own: Own, l: &mut Look, clip: Option<&M>, by: Option<&Own>, deep: usize) -> Option<()> {
        let get = |k: &str, all: f32| by.and_then(|b| of(b, k)).or(of(&own, k)).filter(|v| *v != "auto").and_then(|v| length(v, all, l.size));
        let (w, h) = (get("width", l.room.0).unwrap_or(l.room.0), get("height", l.room.1).unwrap_or(l.room.1));
        let ruler = numbers(of(&own, "viewBox").unwrap_or(""));
        let mut m = fit(&ruler, w, h, of(&own, "preserveAspectRatio").unwrap_or(""));
        if by.is_none() {
            m = mul(&[1.0, 0.0, 0.0, 1.0, get("x", l.room.0).unwrap_or(0.0), get("y", l.room.1).unwrap_or(0.0)], &m);
        }
        l.room = if let [_, _, w, h] = ruler[..] { (w, h) } else { (w, h) };
        l.at = mul(&l.at, &m);
        own.push(("transform".into(), format!("{} {}", of(&own, "transform").unwrap_or(""), matrix(&m))));
        self.group(n, &own, l, clip, None, deep)
    }
    /// Only one that is in the file itself.
    fn image(&mut self, own: &Own, l: &Look) {
        let Some(data) = of(own, "href").filter(|h| ["png", "jpeg", "jpg", "gif", "bmp"].iter().any(|k| h.strip_prefix("data:image/").is_some_and(|h| h.starts_with(k) && h.contains(";base64,"))))
        else {
            return;
        };
        let data: String = data.chars().filter(|c| c.is_ascii_alphanumeric() || "+/=:;,".contains(*c)).collect();
        let _ = write!(self.out, r#"<image xlink:href="{data}""#);
        for (k, all) in [("x", l.room.0), ("y", l.room.1), ("width", l.room.0), ("height", l.room.1)] {
            if let Some(v) = of(own, k).and_then(|v| length(v, all, l.size)) {
                let _ = write!(self.out, r#" {k}="{v}""#);
            }
        }
        if of(own, "preserveAspectRatio").is_some_and(|p| p.contains("none")) {
            self.out.push_str(r#" preserveAspectRatio="none""#);
        }
        if let Some(t) = of(own, "transform") {
            let _ = write!(self.out, r#" transform="{}""#, matrix(&transform(t)));
        }
        self.say(own, l);
        self.out.push_str("/>");
    }
    fn text(&mut self, n: &Node, l: &Look) {
        if l.hidden {
            return;
        }
        let from = self.words.len();
        self.words.push(Words { at: l.at, x: 0.0, y: 0.0, side: l.side, runs: vec![] });
        let own = self.own(n);
        let keep = own.iter().any(|(k, v)| k == "xml:space" && v == "preserve" || k == "white-space" && v.starts_with("pre"));
        self.letters(n, &own, l, keep, 0);
        for w in &mut self.words[from..] {
            if let Some(r) = w.runs.last_mut().filter(|_| !keep) {
                r.text.truncate(r.text.trim_end().len());
            }
            w.runs.retain(|r| !r.text.is_empty());
        }
        self.words.retain(|w| !w.runs.is_empty());
    }
    /// The text of an element and of those inside, in the order it is written in.
    fn letters(&mut self, n: &Node, own: &Own, l: &Look, keep: bool, deep: usize) {
        let list = |k: &str, all: f32| of(own, k).map_or(vec![], |v| v.split([' ', ',']).filter_map(|v| length(v, all, l.size)).collect::<Vec<_>>());
        let (xs, ys) = (list("x", l.room.0), list("y", l.room.1));
        let mut off = (list("dx", l.room.0).first().copied().unwrap_or(0.0), list("dy", l.room.1).first().copied().unwrap_or(0.0));
        let Some(last) = self.words.last() else { return };
        let (at, y) = (last.at, ys.first().copied().unwrap_or(last.y));
        match xs.first() {
            Some(x) => self.words.push(Words { at, x: *x, y, side: l.side, runs: vec![] }),
            // Only up or down from where the last one ended.
            None if last.runs.is_empty() => {
                if let Some(w) = self.words.last_mut() {
                    (w.y, w.side) = (y, l.side);
                }
            }
            None => off.1 += y - last.y,
        }
        let mut count = 0;
        // `new`: what comes now does not look like what was before.
        let mut say = |w: &mut Work, s: &str, mut new: bool| {
            for c in s.chars() {
                let Some(now) = w.words.last_mut() else { return };
                let gap = c.is_whitespace() || c == '\u{feff}';
                let empty = now.runs.iter().all(|r| r.text.is_empty());
                if !keep && gap && (empty || now.runs.last().is_some_and(|r| r.text.ends_with(' '))) {
                    continue;
                }
                // Some say for every letter where it is.
                if count > 0 && count < xs.len() {
                    if w.words.len() > 100_000 {
                        return;
                    }
                    w.words.push(Words { at, x: xs[count], y: ys.get(count).copied().unwrap_or(y), side: l.side, runs: vec![] });
                }
                new |= count < xs.len();
                count += 1;
                let Some(now) = w.words.last_mut() else { return };
                if std::mem::take(&mut new) {
                    let (color, part) = l.fill.unwrap_or((0, 0.0));
                    let low = l.low * l.size;
                    now.runs.push(Run { text: String::new(), size: l.size, fonts: l.fonts.to_vec(), weight: l.weight, slanted: l.slanted, color, part: part * l.part, off: (off.0, off.1 + low) });
                    off = (0.0, 0.0);
                }
                if let Some(r) = now.runs.last_mut() {
                    r.text.push(if gap { ' ' } else { c });
                }
            }
        };
        let mut done = 0;
        let mut parts = vec![];
        for k in &n.kids {
            parts.push((&n.text[done..k.from], Some(k)));
            done = k.from;
        }
        parts.push((&n.text[done..], None));
        for (s, k) in parts {
            say(self, s, true);
            let Some(k) = k.filter(|k| matches!(k.name.as_str(), "tspan" | "a") && deep < 50) else { continue };
            let own = self.own(k);
            let inner = self.look(&own, l);
            if of(&own, "display") != Some("none") && !inner.hidden {
                self.letters(k, &own, &inner, keep, deep + 1);
            }
        }
    }
}
fn weight(s: &str) -> Option<u16> {
    match s {
        "bold" | "bolder" => Some(700),
        "normal" => Some(400),
        "lighter" => Some(300),
        s => s.parse().ok().filter(|w| (1..=999).contains(w)),
    }
}

const NAMES: &str = "black 000000 white ffffff red ff0000 green 008000 blue 0000ff gray 808080 grey 808080 aliceblue f0f8ff antiquewhite faebd7 aqua 00ffff \
aquamarine 7fffd4 azure f0ffff beige f5f5dc bisque ffe4c4 blanchedalmond ffebcd blueviolet 8a2be2 brown a52a2a burlywood deb887 cadetblue 5f9ea0 chartreuse 7fff00 \
chocolate d2691e coral ff7f50 cornflowerblue 6495ed cornsilk fff8dc crimson dc143c cyan 00ffff darkblue 00008b darkcyan 008b8b darkgoldenrod b8860b darkgray a9a9a9 \
darkgreen 006400 darkgrey a9a9a9 darkkhaki bdb76b darkmagenta 8b008b darkolivegreen 556b2f darkorange ff8c00 darkorchid 9932cc darkred 8b0000 darksalmon e9967a \
darkseagreen 8fbc8f darkslateblue 483d8b darkslategray 2f4f4f darkslategrey 2f4f4f darkturquoise 00ced1 darkviolet 9400d3 deeppink ff1493 deepskyblue 00bfff dimgray 696969 \
dimgrey 696969 dodgerblue 1e90ff firebrick b22222 floralwhite fffaf0 forestgreen 228b22 fuchsia ff00ff gainsboro dcdcdc ghostwhite f8f8ff gold ffd700 goldenrod daa520 \
greenyellow adff2f honeydew f0fff0 hotpink ff69b4 indianred cd5c5c indigo 4b0082 ivory fffff0 khaki f0e68c lavender e6e6fa lavenderblush fff0f5 lawngreen 7cfc00 \
lemonchiffon fffacd lightblue add8e6 lightcoral f08080 lightcyan e0ffff lightgoldenrodyellow fafad2 lightgray d3d3d3 lightgreen 90ee90 lightgrey d3d3d3 lightpink ffb6c1 \
lightsalmon ffa07a lightseagreen 20b2aa lightskyblue 87cefa lightslategray 778899 lightslategrey 778899 lightsteelblue b0c4de lightyellow ffffe0 lime 00ff00 limegreen 32cd32 \
linen faf0e6 magenta ff00ff maroon 800000 mediumaquamarine 66cdaa mediumblue 0000cd mediumorchid ba55d3 mediumpurple 9370db mediumseagreen 3cb371 mediumslateblue 7b68ee \
mediumspringgreen 00fa9a mediumturquoise 48d1cc mediumvioletred c71585 midnightblue 191970 mintcream f5fffa mistyrose ffe4e1 moccasin ffe4b5 navajowhite ffdead navy 000080 \
oldlace fdf5e6 olive 808000 olivedrab 6b8e23 orange ffa500 orangered ff4500 orchid da70d6 palegoldenrod eee8aa palegreen 98fb98 paleturquoise afeeee palevioletred db7093 \
papayawhip ffefd5 peachpuff ffdab9 peru cd853f pink ffc0cb plum dda0dd powderblue b0e0e6 purple 800080 rebeccapurple 663399 rosybrown bc8f8f royalblue 4169e1 saddlebrown 8b4513 \
salmon fa8072 sandybrown f4a460 seagreen 2e8b57 seashell fff5ee sienna a0522d silver c0c0c0 skyblue 87ceeb slateblue 6a5acd slategray 708090 slategrey 708090 snow fffafa \
springgreen 00ff7f steelblue 4682b4 tan d2b48c teal 008080 thistle d8bfd8 tomato ff6347 turquoise 40e0d0 violet ee82ee wheat f5deb3 whitesmoke f5f5f5 yellow ffff00 yellowgreen 9acd32";

#[cfg(test)]
mod tests {
    use super::*;

    fn xml(s: &str) -> String {
        read(s.as_bytes()).unwrap().xml
    }
    fn size(s: &str) -> (f32, f32) {
        read(format!("<svg {s}/>").as_bytes()).unwrap().size
    }

    #[test]
    fn numbers_need_nothing_between_them() {
        assert_eq!(numbers("1.5.5-3e-2,+4 10px"), [1.5, 0.5, -0.03, 4.0, 10.0]);
        assert_eq!(path("m1-2.5.5.5h3zM0 0 1 1"), "m1 -2.5 l0.5 0.5 h3 zM0 0 L1 1 ");
        assert_eq!(path("M0 0a1 1 0 01.5.5z"), "M0 0 a1 1 0 0 1 0.5 0.5 z");
        assert_eq!(path("M0 0 5 5zm1 1 2 2"), "M0 0 L5 5 zm1 1 l2 2 ");
        // As far as it can be read, and nothing that does not begin.
        assert_eq!((path("M1 1L2 x"), path("L1 1"), path("")), ("M1 1 ".into(), String::new(), String::new()));
    }
    #[test]
    fn colours_in_every_way() {
        let of = |s: &str| color(s).unwrap();
        assert_eq!((of("#f80"), of("#FF8800"), of("#ff880080").0), ((0xff8800, 1.0), (0xff8800, 1.0), 0xff8800));
        assert_eq!((of("rgb(255, 136,0)"), of("rgb(100% 50% 0% / 50%)")), ((0xff8800, 1.0), (0xff8000, 0.5)));
        assert_eq!((of("hsl(120,100%,25%)"), of("hsla(0deg 100% 50% / .5)")), ((0x008000, 1.0), (0xff0000, 0.5)));
        assert_eq!((of("DarkSlateGray"), of("transparent").1), ((0x2f4f4f, 1.0), 0.0));
        assert!(color("nonsense").is_none() && color("#12").is_none() && color("rgb(1)").is_none());
    }
    #[test]
    fn how_large_it_is() {
        assert_eq!((size(r#"width="2in" height="10mm""#).0, size(r#"viewBox="0 0 24 12""#)), (192.0, (24.0, 12.0)));
        assert_eq!((size(r#"width="48" viewBox="0 0 24 12""#), size(r#"width="100%" height="100%" viewBox="0 0 7 8""#)), ((48.0, 24.0), (7.0, 8.0)));
        assert_eq!((size(""), size(r#"width="50" viewBox="0 0 0 0""#)), ((300.0, 150.0), (50.0, 150.0)));
        // Kept in shape and in the middle.
        assert_eq!(fit(&[10.0, 0.0, 10.0, 10.0], 40.0, 20.0, ""), [2.0, 0.0, 0.0, 2.0, -10.0, 0.0]);
        assert_eq!(fit(&[0.0, 0.0, 10.0, 10.0], 40.0, 20.0, "none"), [4.0, 0.0, 0.0, 2.0, 0.0, 0.0]);
        assert_eq!(fit(&[0.0, 0.0, 10.0, 10.0], 40.0, 20.0, "xMaxYMin meet"), [2.0, 0.0, 0.0, 2.0, 20.0, 0.0]);
    }
    #[test]
    fn styles_are_written_out() {
        let s = xml(r##"<svg viewBox="0 0 9 9"><style>/* { */ @import url("http://a.b/c.css"); @media print { .a { fill: lime } }
            path { fill: blue } .a, .b { fill: #f00; stroke-width: 2px } #x { fill: rgba(0,0,0,.5) } g > .c { fill: teal } g.d .e { fill: pink } .a:hover { fill: gold }</style>
            <path d="M0 0" class="a"/><path d="M1 0" class="b" id="x"/><path d="M2 0" class="a" style="fill: white !important"/>
            <path d="M3 0" fill="green"/><path d="M4 0" class="c"/><g class="d"><path d="M5 0" class="c"/><a><path d="M6 0" class="e"/></a></g></svg>"##);
        let fill = |at: &str| s.split(&format!(r#"d="M{at} 0""#)).nth(1).unwrap().split("/>").next().unwrap().trim().to_string();
        assert_eq!((fill("0"), fill("1")), (r##"fill="#ff0000" stroke-width="2""##.into(), r##"fill="#000000" fill-opacity="0.5" stroke-width="2""##.into()));
        assert_eq!((fill("2"), fill("3")), (r##"fill="#ffffff" stroke-width="2""##.into(), r##"fill="#0000ff""##.into()));
        assert_eq!((fill("4"), fill("5"), fill("6")), (r##"fill="#0000ff""##.into(), r##"fill="#008080""##.into(), r##"fill="#ffc0cb""##.into()));
        assert!(!s.contains("http://a.b") && !s.contains("class"));
    }
    #[test]
    fn values_with_names() {
        let s = xml(r#"<svg color="red"><style>:root{--one:#123456}</style><rect fill="var(--one)"/><rect fill="var(--two, blue)"/><rect fill="currentColor"/></svg>"#);
        assert!(s.contains("#123456") && s.contains("#0000ff") && s.contains("#ff0000"), "{s}");
        let s = xml("<!DOCTYPE svg [<!ENTITY st \"fill:#abcdef\">]><svg><rect style=\"&st;\"/></svg>");
        assert!(s.contains("#abcdef"), "{s}");
    }
    #[test]
    fn what_is_used_twice_is_drawn_twice() {
        let s = xml(r##"<svg viewBox="0 0 100 100"><defs><symbol id="s" viewBox="0 0 10 10"><circle r="5"/></symbol><rect id="r" width="50%" height="3"/></defs>
            <use href="#s" x="20" width="20" height="20"/><use xlink:href="#r" y="7" fill="red"/><use href="#none"/></svg>"##);
        assert!(s.contains(r#"<g transform="matrix(1 0 0 1 20 0)"><g transform="matrix(2 0 0 2 0 0)"><circle r="5"/></g></g>"#), "{s}");
        assert!(s.contains(r##"<g transform="matrix(1 0 0 1 0 7)" fill="#ff0000"><rect width="50" height="3"/></g>"##), "{s}");
    }
    #[test]
    fn gradients_go_on_from_others() {
        let s = xml(r##"<svg><linearGradient id="a" x2="50%"><stop offset="0" stop-color="red"/><stop offset="80%" style="stop-color:#00f;stop-opacity:.5"/></linearGradient>
            <linearGradient id="b" href="#a" gradientTransform="rotate(90)"/><rect fill="url(#b)"/><rect fill="url('#gone') lime"/><rect fill="url(#gone)"/></svg>"##);
        assert!(s.contains(r##"<linearGradient id="p1" x2="0.5" gradientTransform="matrix("##), "{s}");
        assert_eq!(s.matches(r##"<stop offset="0.8" stop-color="#0000ff" stop-opacity="0.5"/>"##).count(), 2);
        assert!(s.contains(r#"<rect fill="url(#p1)"/>"#) && s.contains(r##"<rect fill="#00ff00"/>"##) && s.contains(r#"<rect fill="none"/>"#), "{s}");
    }
    #[test]
    fn clips_and_simple_masks() {
        let s = xml(r##"<svg><clipPath id="a"><use href="#r" transform="scale(2)"/></clipPath><mask id="m"><path fill="white" d="M0 0h5v5z"/></mask><mask id="soft"><rect fill="#888"/></mask>
            <rect id="r" width="4"/><g clip-path="url(#a)"/><g mask="url(#m)"/><g mask="url(#soft)"/></svg>"##);
        assert!(s.contains(r#"<clipPath id="c0"><rect width="4" transform="matrix(2 0 0 2 0 0)"/></clipPath>"#), "{s}");
        assert!(s.contains(r#"<g clip-path="url(#c0)"></g><g clip-path="url(#c1)"></g><g></g>"#), "{s}");
    }
    #[test]
    fn patterns_are_laid_out() {
        let s = xml(
            r##"<svg viewBox="0 0 100 100"><pattern id="p" width="1" height="1" patternContentUnits="objectBoundingBox"><use href="#i" transform="scale(.1)"/></pattern><image id="i" width="10" height="10" href="data:image/png;base64,AA=="/>
            <pattern id="q" width="10" height="10" patternUnits="userSpaceOnUse"><rect width="5" height="5"/></pattern>
            <rect x="20" y="30" width="40" height="50" fill="url(#p)"/><path d="M5 5h20v10H5z" fill="url(#q)" stroke="red"/></svg>"##,
        );
        assert!(s.contains(r#"<clipPath id="m1"><rect x="20" y="30" width="40" height="50"/></clipPath><g clip-path="url(#m1)"><g transform="matrix(40 0 0 50 20 30)"><g transform="matrix(0.1 0 0 0.1 0 0)"><image "#), "{s}");
        // From 0 to 30 and from 0 to 20.
        assert_eq!(s.matches(r#"<rect width="5" height="5"/>"#).count(), 6);
        assert!(s.contains(r##"</g><path d="M5 5 h20 v10 H5 z" fill="none" stroke="#ff0000"/>"##), "{s}");
        assert_eq!((around("M5 5 h20 v10 H5 z"), around("m1 1 c0 5 5 5 5 0 zl-2 0 ")), ([5.0, 5.0, 25.0, 15.0], [-1.0, 1.0, 6.0, 6.0]));
        let m = transform("rotate(30) scale(2,3) translate(4)");
        assert!(mul(&m, &inverse(&m).unwrap()).iter().zip(SAME).all(|(a, b)| (a - b).abs() < 1e-5));
    }
    #[test]
    fn text_in_its_order() {
        let d = read(
            br#"<svg viewBox="0 0 10 10" width="20" height="20" font-family="'My Font', serif"><style>text{font:bold 12px/1 Arial}</style>
            <text x="1" y="2" text-anchor="middle">
               One <tspan fill="red" font-weight="400">two</tspan> three </text><text x="1 2 3" y="5" style="font-size:2em" transform="translate(5)">abcd</text><text><tspan x="0" y="1">p</tspan><tspan x="0" dy="1em">q</tspan></text></svg>"#,
        )
        .unwrap();
        let w = &d.words;
        assert_eq!((w[0].at, w[0].x, w[0].y, w[0].side), ([2.0, 0.0, 0.0, 2.0, 0.0, 0.0], 1.0, 2.0, 0.5));
        assert_eq!(w[0].runs.iter().map(|r| (r.text.as_str(), r.weight, r.color)).collect::<Vec<_>>(), [("One ", 700, 0), ("two", 400, 0xff0000), (" three", 700, 0)]);
        assert_eq!((w[0].runs[0].size, &w[0].runs[0].fonts[..]), (12.0, &["Arial".to_string()][..]));
        assert_eq!(w[1..4].iter().map(|w| (w.x, w.at[4], w.runs[0].text.as_str())).collect::<Vec<_>>(), [(1.0, 10.0, "a"), (2.0, 10.0, "b"), (3.0, 10.0, "cd")]);
        assert_eq!((w[1].runs[0].size, w[4].runs[0].text.as_str(), w[5].y, w[5].runs[0].off.1), (32.0, "p", 1.0, 12.0));
    }
    #[test]
    fn nothing_from_outside_and_no_endless_work() {
        let s = xml(
            r#"<svg><image href="http://a.b/c.png"/><image href="file:///c:/x.png"/><image href="data:image/svg+xml;base64,AA"/><image href="data:image/png;base64,AA=="/><script>x</script><foreignObject/><use href="http://a.b/#c"/></svg>"#,
        );
        assert_eq!((s.matches("<image").count(), s.contains("a.b"), s.contains("file:")), (1, false, false));
        // Each of these draws the one before ten times.
        let mut s = String::from(r#"<svg><rect id="a0"/>"#);
        for i in 1..12 {
            s += &format!(r#"<g id="a{i}">{}</g>"#, format!(r##"<use href="#a{}"/>"##, i - 1).repeat(10));
        }
        assert!(read((s + "</svg>").as_bytes()).is_none());
        assert!(read(br##"<svg><g id="a"><use href="#a"/></g></svg>"##).is_none());
        for s in ["", "hello", "<html/>", "<svg", "\u{1f}\u{8b}\u{8}"] {
            assert!(read(s.as_bytes()).is_none(), "{s}");
        }
    }
    #[test]
    fn packed_ones() {
        let s = br#"<svg width="5" height="6"/>"#;
        let mut b = vec![0x1f, 0x8b, 8, 8, 0, 0, 0, 0, 0, 0, b'a', 0];
        b.extend(miniz_oxide::deflate::compress_to_vec(s, 6));
        b.extend([0; 8]);
        assert_eq!(read(&b).unwrap().size, (5.0, 6.0));
    }
}
