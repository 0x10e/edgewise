//! What is in slides, documents and tables, for looking at them without the programs that make them.
//!
//! All three are archives of XML. This reads what matters for a look: texts and how big they are, pictures, colours and places.
//! Every limit here is against files that were made to be a burden; a real one does not come near.
use crate::charts::chart;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};

/// What a part points to, by the name it uses for it: the kind and the name in the archive.
type Links = HashMap<String, (String, String)>;
/// The most one file of an archive may unpack to.
const MOST: usize = 64 << 20;
const DEEPEST: usize = 200;

pub struct Entry {
    pub name: String,
    pub size: u64,
    /// The day and the time it was changed, the way DOS writes them.
    pub stamp: u32,
    packed: u64,
    at: u64,
    method: u16,
}
/// An archive that is read piece by piece.
pub struct Zip<R> {
    from: R,
    pub all: Vec<Entry>,
}
impl<R: Read + Seek> Zip<R> {
    pub fn open(mut from: R) -> Option<Self> {
        let len = from.seek(SeekFrom::End(0)).ok()?;
        let tail = len.min(65557);
        let mut b = vec![0; tail as usize];
        from.seek(SeekFrom::Start(len - tail)).ok()?;
        from.read_exact(&mut b).ok()?;
        let end = b.windows(4).rposition(|w| w == b"PK\x05\x06")?;
        let (size, at) = (num(&b, end + 12, 4)?, num(&b, end + 16, 4)?);
        if at + size > len || size > MOST as u64 {
            return None;
        }
        let mut b = vec![0; size as usize];
        from.seek(SeekFrom::Start(at)).ok()?;
        from.read_exact(&mut b).ok()?;
        let (mut all, mut i) = (vec![], 0);
        while b.get(i..i + 4) == Some(b"PK\x01\x02") {
            let n = |o, l| num(&b, i + o, l);
            let (name, extra, note) = (n(28, 2)? as usize, n(30, 2)? as usize, n(32, 2)? as usize);
            all.push(Entry {
                name: String::from_utf8_lossy(b.get(i + 46..i + 46 + name)?).replace('\\', "/"),
                size: n(24, 4)?,
                stamp: n(12, 4)? as u32,
                packed: n(20, 4)?,
                at: n(42, 4)?,
                method: n(10, 2)? as u16,
            });
            i += 46 + name + extra + note;
        }
        Some(Zip { from, all })
    }
    pub fn read(&mut self, name: &str) -> Option<Vec<u8>> {
        let e = self.all.iter().find(|e| e.name.eq_ignore_ascii_case(name))?;
        if e.packed > MOST as u64 || e.size > MOST as u64 {
            return None;
        }
        let mut head = [0; 30];
        self.from.seek(SeekFrom::Start(e.at)).ok()?;
        self.from.read_exact(&mut head).ok()?;
        self.from.seek(SeekFrom::Current((num(&head, 26, 2)? + num(&head, 28, 2)?) as i64)).ok()?;
        let mut b = vec![];
        (&mut self.from).take(e.packed).read_to_end(&mut b).ok()?;
        match e.method {
            0 => Some(b),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(&b, e.size as usize).ok(),
            _ => None,
        }
    }
    fn xml(&mut self, name: &str) -> Option<Node> {
        parse(&String::from_utf8_lossy(&self.read(name)?))
    }
    /// What the parts are called that this one points to.
    fn links(&mut self, name: &str) -> Links {
        let (dir, file) = name.rsplit_once('/').unwrap_or(("", name));
        let Some(x) = self.xml(&format!("{dir}/_rels/{file}.rels")) else { return Links::new() };
        x.kids.iter().filter(|k| k.attr("TargetMode") != "External").map(|k| (k.attr("Id").into(), (k.attr("Type").rsplit('/').next().unwrap_or("").into(), join(dir, k.attr("Target"))))).collect()
    }
}
impl<R: Read + Seek> Zip<R> {
    fn colors(&mut self, l: &Links) -> Scheme {
        scheme(self.parts(l, &["theme"]).values().next(), None)
    }
    /// What is linked to by these kinds of links.
    fn parts(&mut self, l: &Links, kinds: &[&str]) -> HashMap<String, Node> {
        l.values().filter(|l| kinds.contains(&l.0.as_str())).filter_map(|l| Some((l.1.clone(), self.xml(&l.1)?))).collect()
    }
}
/// Every word in slides, documents and tables, for looking for some of them.
pub fn said<R: Read + Seek>(z: &mut Zip<R>) -> String {
    let parts = ["word/", "ppt/slides/", "ppt/notesSlides/"];
    let has = |n: &str| n.ends_with(".xml") && parts.iter().any(|p| n.strip_prefix(p).is_some_and(|n| !n.contains('/'))) || n == "xl/sharedStrings.xml" || n == "content.xml";
    let names: Vec<String> = z.all.iter().filter(|e| has(&e.name)).map(|e| e.name.clone()).collect();
    let mut out = String::new();
    for b in names.iter().filter_map(|n| z.read(n)) {
        if out.len() > MOST {
            break;
        }
        between(&String::from_utf8_lossy(&b), &mut out);
    }
    out
}
/// What stands between the tags. A word may be in several pieces, and ends with its paragraph.
fn between(xml: &str, out: &mut String) {
    let mut rest = xml;
    while let Some((text, tail)) = rest.split_once('<') {
        out.push_str(&text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&"));
        let Some((tag, tail)) = tail.split_once('>') else { return };
        let name = tag.trim_matches('/').split_whitespace().next().unwrap_or_default();
        if matches!(name.rsplit(':').next(), Some("p" | "h" | "si" | "tab" | "br" | "s")) {
            out.push(' ');
        }
        rest = tail;
    }
}
fn num(b: &[u8], at: usize, len: usize) -> Option<u64> {
    Some(b.get(at..at + len)?.iter().rev().fold(0, |n, b| n << 8 | *b as u64))
}
fn join(dir: &str, to: &str) -> String {
    if let Some(p) = to.strip_prefix('/') {
        return p.into();
    }
    let mut all: Vec<&str> = dir.split('/').collect();
    for p in to.split('/') {
        match p {
            ".." => {
                all.pop();
            }
            "." => {}
            p => all.push(p),
        }
    }
    all.join("/")
}

/// An element without the prefix of its name.
#[derive(Debug, Default)]
pub(crate) struct Node {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub kids: Vec<Node>,
    pub text: String,
    /// Where it stands in the text of the one it is in.
    pub from: usize,
}
impl Node {
    pub fn attr(&self, name: &str) -> &str {
        self.attrs.iter().find(|a| a.0 == name).map_or("", |a| &a.1)
    }
    /// The same by the name without its prefix.
    pub fn any(&self, name: &str) -> &str {
        self.attrs.iter().find(|a| bare(&a.0) == name).map_or("", |a| &a.1)
    }
    pub fn num(&self, name: &str) -> Option<f32> {
        self.attr(name).parse().ok()
    }
    pub fn kid(&self, name: &str) -> Option<&Node> {
        self.kids.iter().find(|k| k.name == name)
    }
    pub fn at(&self, path: &str) -> Option<&Node> {
        path.split('/').try_fold(self, |n, p| n.kid(p))
    }
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.kids.iter().filter(move |k| k.name == name)
    }
    /// Somewhere below.
    pub fn find(&self, name: &str) -> Option<&Node> {
        self.kids.iter().find_map(|k| if k.name == name { Some(k) } else { k.find(name) })
    }
}
fn bare(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}
fn plain(s: &str) -> String {
    if !s.contains('&') {
        return s.into();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.find(';').filter(|e| *e < 12);
        let c = end.and_then(|e| match &rest[1..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            n => n.strip_prefix("#x").map_or_else(|| n.strip_prefix('#')?.parse().ok(), |h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32),
        });
        match (c, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}
/// The element at the top. One that is cut off in the middle ends there.
pub(crate) fn parse(s: &str) -> Option<Node> {
    let mut open = vec![Node::default()];
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        if i > 0 {
            open.last_mut()?.text.push_str(&plain(&rest[..i]));
        }
        rest = &rest[i..];
        if let Some(r) = rest.strip_prefix("<![CDATA[") {
            let e = r.find("]]>")?;
            open.last_mut()?.text.push_str(&r[..e]);
            rest = &r[e + 3..];
            continue;
        }
        if let Some(r) = rest.strip_prefix("<!--") {
            rest = &r[r.find("-->")? + 3..];
            continue;
        }
        // A bracket inside of quotes does not end it.
        let mut quote = None;
        let Some(e) = rest.bytes().position(|c| match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
                false
            }
            None if c == b'"' || c == b'\'' => {
                quote = Some(c);
                false
            }
            None => c == b'>',
        }) else {
            break;
        };
        let tag = &rest[1..e];
        rest = &rest[e + 1..];
        if tag.starts_with(['?', '!']) {
            continue;
        }
        if tag.starts_with('/') {
            if open.len() > 1 {
                let n = open.pop()?;
                open.last_mut()?.kids.push(n);
            }
            continue;
        }
        let (tag, closed) = tag.strip_suffix('/').map_or((tag, false), |t| (t, true));
        let (name, mut more) = tag.split_once(|c: char| c.is_ascii_whitespace()).unwrap_or((tag, ""));
        let mut n = Node { name: bare(name).into(), from: open.last()?.text.len(), ..Default::default() };
        while let Some((k, v)) = more.split_once('=') {
            let v = v.trim_start();
            let Some(q) = v.chars().next().filter(|q| matches!(q, '"' | '\'')) else { break };
            let Some(e) = v[1..].find(q) else { break };
            n.attrs.push((k.trim().into(), plain(&v[1..1 + e])));
            more = &v[e + 2..];
        }
        if closed {
            open.last_mut()?.kids.push(n);
        } else if open.len() < DEEPEST {
            open.push(n);
        } else {
            return None;
        }
    }
    while open.len() > 1 {
        let n = open.pop()?;
        open.last_mut()?.kids.push(n);
    }
    open.pop()?.kids.into_iter().next()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    #[default]
    Left,
    Middle,
    Right,
}
/// A paragraph, in one style: that of where it begins. Lengths are points.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Para {
    pub text: String,
    pub size: f32,
    pub bold: bool,
    pub color: Option<u32>,
    pub side: Side,
    /// The mark or number in front of it.
    pub mark: String,
    pub indent: f32,
    /// Room above it.
    pub gap: f32,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shape {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Colours from 0 to 1; one of them alone is plain.
    pub fill: Vec<(f32, u32)>,
    pub across: bool,
    pub line: Option<(f32, u32)>,
    /// The radius of its corners; more than half of its size is an oval.
    pub round: f32,
    /// What it looks like when it is not a box, in parts of its size.
    pub outline: Vec<Vec<(f32, f32)>>,
    /// That is a line, which does not go back to where it began.
    pub open: bool,
    /// Just a line from corner to corner; whether it goes up.
    pub stroke: Option<bool>,
    pub picture: Option<String>,
    pub text: Vec<Para>,
    /// Where its text stands: 0 at the top, 1 at the bottom.
    pub stand: f32,
    /// Left, top, right, bottom.
    pub inset: [f32; 4],
    pub wrap: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slide {
    pub shapes: Vec<Shape>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Deck {
    pub w: f32,
    pub h: f32,
    pub slides: Vec<Slide>,
}
const EMU: f32 = 12700.0;

/// The colours of a design, by the names slides use for them.
pub(crate) type Scheme = HashMap<String, u32>;
fn scheme(theme: Option<&Node>, map: Option<&Node>) -> Scheme {
    let mut s = Scheme::new();
    for k in theme.and_then(|t| t.at("themeElements/clrScheme")).iter().flat_map(|c| &c.kids) {
        if let Some(c) = k.kids.first() {
            let hex = if c.name == "sysClr" { c.attr("lastClr") } else { c.attr("val") };
            s.insert(k.name.clone(), u32::from_str_radix(hex, 16).unwrap_or(0));
        }
    }
    for (a, b) in [("bg1", "lt1"), ("tx1", "dk1"), ("bg2", "lt2"), ("tx2", "dk2")] {
        let to = map.map(|m| m.attr(a)).filter(|m| !m.is_empty()).unwrap_or(b);
        if let Some(c) = s.get(to).copied() {
            s.insert(a.into(), c);
        }
    }
    s
}
/// The colour an element like `solidFill` holds. `ph`: what stands in for "the one of the shape".
pub(crate) fn color(of: &Node, s: &Scheme, ph: Option<u32>) -> Option<u32> {
    let c = of.kids.iter().find(|k| matches!(k.name.as_str(), "srgbClr" | "schemeClr" | "sysClr" | "prstClr"))?;
    let base = match c.name.as_str() {
        "srgbClr" => u32::from_str_radix(c.attr("val"), 16).ok()?,
        "sysClr" => u32::from_str_radix(c.attr("lastClr"), 16).ok()?,
        "prstClr" => match c.attr("val") {
            "white" => 0xffffff,
            "red" => 0xff0000,
            "green" => 0x008000,
            "blue" => 0x0000ff,
            "yellow" => 0xffff00,
            "gray" => 0x808080,
            _ => 0,
        },
        _ if c.attr("val") == "phClr" => ph?,
        _ => *s.get(c.attr("val"))?,
    };
    let mut p = [16, 8, 0].map(|i| (base >> i & 255) as f32);
    for m in &c.kids {
        let v = m.num("val").unwrap_or(100000.0) / 100000.0;
        p = match m.name.as_str() {
            "lumMod" | "shade" => p.map(|c| c * v),
            "lumOff" => p.map(|c| c + 255.0 * v),
            "tint" => p.map(|c| c * v + 255.0 * (1.0 - v)),
            "alpha" if v < 0.04 => return None,
            _ => p,
        };
    }
    Some(p.iter().fold(0, |n, c| n << 8 | c.round().clamp(0.0, 255.0) as u32))
}
pub(crate) fn filling(of: &Node, s: &Scheme, ph: Option<u32>) -> (Vec<(f32, u32)>, bool) {
    match of.name.as_str() {
        "solidFill" | "bgRef" | "fillRef" => (color(of, s, ph).map(|c| (0.0, c)).into_iter().collect(), false),
        "gradFill" => {
            let mut all: Vec<_> = of.kid("gsLst").iter().flat_map(|l| &l.kids).filter_map(|g| Some((g.num("pos")? / 100000.0, color(g, s, ph)?))).collect();
            all.sort_by(|a, b| a.0.total_cmp(&b.0));
            let turn = of.kid("lin").and_then(|l| l.num("ang")).unwrap_or(5400000.0) / 60000.0 % 180.0;
            (all, !(45.0..=135.0).contains(&turn))
        }
        _ => (vec![], false),
    }
}

/// Where the parts of a group end up.
#[derive(Clone, Copy)]
struct Group {
    x: f32,
    y: f32,
    kx: f32,
    ky: f32,
}
/// What a slide takes over from its layout and that from its master.
struct Basis<'a> {
    layout: Option<&'a Node>,
    master: Option<&'a Node>,
    colors: &'a Scheme,
    links: &'a Links,
    /// Charts and drawings that are files of their own.
    parts: &'a HashMap<String, Node>,
    mark: char,
}
impl Basis<'_> {
    /// The places for text that this one stands for, nearest first.
    fn above(&self, ph: &Node) -> Vec<&Node> {
        let (kind, idx) = (ph.attr("type"), ph.attr("idx"));
        let wide = |k: &str| match k {
            "ctrTitle" | "title" => "title",
            "" | "obj" | "subTitle" | "body" => "body",
            _ => "other",
        };
        let find = |of: Option<&'static str>, n: Option<&'_ Node>| -> Option<usize> {
            let tree = n?.at("cSld/spTree")?;
            tree.kids.iter().position(|s| {
                s.at("nvSpPr/nvPr/ph").is_some_and(|p| match of {
                    None => (!idx.is_empty() && p.attr("idx") == idx) || (idx.is_empty() && (p.attr("type") == kind || wide(kind) == "title" && wide(p.attr("type")) == "title")),
                    Some(k) => wide(p.attr("type")) == k,
                })
            })
        };
        let first = find(None, self.layout).and_then(|i| self.layout?.at("cSld/spTree")?.kids.get(i));
        let kind = first.and_then(|f| f.at("nvSpPr/nvPr/ph")).map(|p| wide(p.attr("type"))).filter(|k| *k != "body").unwrap_or(wide(kind));
        let second = find(Some(kind), self.master).and_then(|i| self.master?.at("cSld/spTree")?.kids.get(i));
        first.into_iter().chain(second).collect()
    }
    fn shapes(&self, tree: &Node, g: Group, own: bool, out: &mut Vec<Shape>) {
        for n in &tree.kids {
            if out.len() > 2000 {
                return;
            }
            match n.name.as_str() {
                "AlternateContent" => {
                    if let Some(k) = n.kid("Fallback").filter(|f| !f.kids.is_empty()).or(n.kid("Choice")) {
                        self.shapes(k, g, own, out);
                    }
                }
                "grpSp" => {
                    let x = n.at("grpSpPr/xfrm");
                    let v = |k: &str, a: &str| x.and_then(|x| x.kid(k)).and_then(|k| k.num(a)).unwrap_or(0.0) / EMU;
                    let k = |a: &str| if v("chExt", a) > 0.0 { v("ext", a) / v("chExt", a) } else { 1.0 };
                    let (kx, ky) = (k("cx"), k("cy"));
                    let inner = if x.is_some() {
                        Group { x: g.x + (v("off", "x") - v("chOff", "x") * kx) * g.kx, y: g.y + (v("off", "y") - v("chOff", "y") * ky) * g.ky, kx: g.kx * kx, ky: g.ky * ky }
                    } else {
                        g
                    };
                    self.shapes(n, inner, own, out);
                }
                "sp" | "pic" | "cxnSp" => {
                    // The places for text in a layout only say where text goes.
                    let ph = n.at("nvSpPr/nvPr/ph").or(n.at("nvPicPr/nvPr/ph"));
                    if own || ph.is_none() {
                        out.extend(self.shape(n, ph, g));
                    }
                }
                "graphicFrame" => self.frame(n, g, out),
                _ => {}
            }
        }
    }
    fn place(&self, x: &Node, g: Group) -> Option<Shape> {
        let v = |k: &str, a: &str| Some(x.kid(k)?.num(a)? / EMU);
        Some(Shape { x: g.x + v("off", "x")? * g.kx, y: g.y + v("off", "y")? * g.ky, w: v("ext", "cx")? * g.kx, h: v("ext", "cy")? * g.ky, wrap: true, ..Default::default() })
    }
    fn shape(&self, n: &Node, ph: Option<&Node>, g: Group) -> Option<Shape> {
        let above = ph.map(|p| self.above(p)).unwrap_or_default();
        let pr = n.kid("spPr")?;
        let x = pr.kid("xfrm").or_else(|| above.iter().find_map(|a| a.at("spPr/xfrm")))?;
        let mut s = self.place(x, g)?;
        let style = n.kid("style");
        let from = |k: &str| style.and_then(|s| s.kid(k)).filter(|f| f.attr("idx") != "0").and_then(|f| color(f, self.colors, None));
        let fills = |p: &Node| p.kids.iter().find(|k| matches!(k.name.as_str(), "solidFill" | "gradFill" | "noFill" | "blipFill")).map(|f| filling(f, self.colors, None));
        (s.fill, s.across) = fills(pr).or_else(|| above.iter().find_map(|a| fills(a.kid("spPr")?))).unwrap_or_else(|| (from("fillRef").map(|c| (0.0, c)).into_iter().collect(), false));
        let line = pr.kid("ln");
        s.line = match line.and_then(|l| l.kids.iter().find(|k| matches!(k.name.as_str(), "solidFill" | "noFill"))) {
            Some(f) => color(f, self.colors, None),
            None => from("lnRef"),
        }
        .map(|c| (line.and_then(|l| l.num("w")).unwrap_or(9525.0) / EMU, c));
        let least = s.w.min(s.h);
        if let Some(c) = pr.kid("custGeom") {
            s.outline = outline(c);
        }
        let adj = |or: f32| pr.at("prstGeom/avLst/gd").and_then(|g| g.attr("fmla").strip_prefix("val ")?.parse::<f32>().ok()).map_or(or, |v| v / 100000.0);
        let one = |p: &[(f32, f32)]| vec![p.to_vec()];
        let tip = (least * 0.5 / s.w.max(1.0)).min(1.0);
        match pr.kid("prstGeom").map_or("", |p| p.attr("prst")) {
            "roundRect" => s.round = adj(0.16667).clamp(0.0, 0.5) * least,
            "ellipse" => s.round = f32::MAX,
            "triangle" => s.outline = one(&[(0.5, 0.0), (1.0, 1.0), (0.0, 1.0)]),
            "rtTriangle" => s.outline = one(&[(0.0, 0.0), (1.0, 1.0), (0.0, 1.0)]),
            "diamond" => s.outline = one(&[(0.5, 0.0), (1.0, 0.5), (0.5, 1.0), (0.0, 0.5)]),
            "parallelogram" => s.outline = one(&[(tip / 2.0, 0.0), (1.0, 0.0), (1.0 - tip / 2.0, 1.0), (0.0, 1.0)]),
            "hexagon" => s.outline = one(&[(tip / 2.0, 0.0), (1.0 - tip / 2.0, 0.0), (1.0, 0.5), (1.0 - tip / 2.0, 1.0), (tip / 2.0, 1.0), (0.0, 0.5)]),
            "chevron" => s.outline = one(&[(0.0, 0.0), (1.0 - tip, 0.0), (1.0, 0.5), (1.0 - tip, 1.0), (0.0, 1.0), (tip, 0.5)]),
            "homePlate" => s.outline = one(&[(0.0, 0.0), (1.0 - tip, 0.0), (1.0, 0.5), (1.0 - tip, 1.0), (0.0, 1.0)]),
            "rightArrow" => s.outline = one(&[(0.0, 0.25), (1.0 - tip, 0.25), (1.0 - tip, 0.0), (1.0, 0.5), (1.0 - tip, 1.0), (1.0 - tip, 0.75), (0.0, 0.75)]),
            "leftArrow" => s.outline = one(&[(1.0, 0.25), (tip, 0.25), (tip, 0.0), (0.0, 0.5), (tip, 1.0), (tip, 0.75), (1.0, 0.75)]),
            "line" | "straightConnector1" => s.stroke = Some((x.attr("flipV") == "1") != (x.attr("flipH") == "1")),
            // Ways around other things; a box in their place would be wrong.
            p if p.contains("Connector") => return None,
            _ => {}
        }
        let blip = n.at("blipFill/blip").or(pr.at("blipFill/blip"));
        s.picture = blip.and_then(|b| self.links.get(b.any("embed"))).map(|l| l.1.clone());
        if let Some(t) = n.kid("txBody") {
            self.write(&mut s, t, ph, &above, from("fontRef"));
        }
        let seen = !s.fill.is_empty() || s.line.is_some() || s.picture.is_some() || s.text.iter().any(|p| !p.text.trim().is_empty());
        seen.then_some(s)
    }
    fn write(&self, s: &mut Shape, t: &Node, ph: Option<&Node>, above: &[&Node], own: Option<u32>) {
        let body: Vec<&Node> = t.kid("bodyPr").into_iter().chain(above.iter().filter_map(|a| a.at("txBody/bodyPr"))).collect();
        let first = |a: &str| body.iter().map(|b| b.attr(a)).find(|v| !v.is_empty());
        s.stand = match first("anchor") {
            Some("ctr") => 0.5,
            Some("b") => 1.0,
            _ => 0.0,
        };
        s.inset = [("lIns", 7.2), ("tIns", 3.6), ("rIns", 7.2), ("bIns", 3.6)].map(|(a, or)| first(a).and_then(|v| v.parse::<f32>().ok()).map_or(or, |v| v / EMU));
        s.wrap = first("wrap") != Some("none");
        let shrink = body.iter().find_map(|b| b.kid("normAutofit")).and_then(|f| f.num("fontScale")).map_or(1.0, |v| v / 100000.0);
        let kind = ph.map(|p| above.last().and_then(|a| a.at("nvSpPr/nvPr/ph")).map_or(p.attr("type"), |p| p.attr("type")));
        let general = match kind {
            Some("title" | "ctrTitle") => "txStyles/titleStyle",
            Some(_) => "txStyles/bodyStyle",
            None => "txStyles/otherStyle",
        };
        let mut count = 0;
        for p in t.all("p").take(500) {
            let own_style = p.kid("pPr");
            let level = own_style.and_then(|p| p.num("lvl")).unwrap_or(0.0) as usize;
            let name = format!("lvl{}pPr", level + 1);
            // From what is nearest to what is furthest.
            let ways: Vec<&Node> = own_style
                .into_iter()
                .chain(t.kid("lstStyle").and_then(|l| l.kid(&name)))
                .chain(above.iter().filter_map(|a| a.at("txBody/lstStyle")?.kid(&name)))
                .chain(self.master.and_then(|m| m.at(general)?.kid(&name)))
                .collect();
            let run = p.kids.iter().filter(|r| matches!(r.name.as_str(), "r" | "fld")).find(|r| r.kid("t").is_some_and(|t| !t.text.trim().is_empty())).and_then(|r| r.kid("rPr"));
            let looks: Vec<&Node> = run.into_iter().chain(ways.iter().filter_map(|w| w.kid("defRPr"))).collect();
            let of = |a: &str| looks.iter().map(|l| l.attr(a)).find(|v| !v.is_empty());
            let way = |a: &str| ways.iter().map(|l| l.attr(a)).find(|v| !v.is_empty());
            let length = |a: &str| way(a).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) / EMU;
            let size = of("sz").and_then(|v| v.parse::<f32>().ok()).unwrap_or(1800.0) / 100.0 * shrink;
            let text: String = p
                .kids
                .iter()
                .filter_map(|r| match r.name.as_str() {
                    "r" | "fld" => r.kid("t").map(|t| t.text.as_str()),
                    "br" => Some("\n"),
                    _ => None,
                })
                .collect();
            let bullet = ways.iter().find_map(|w| w.kids.iter().find(|k| matches!(k.name.as_str(), "buNone" | "buChar" | "buAutoNum")));
            let mark = match bullet.map(|b| b.name.as_str()) {
                _ if text.trim().is_empty() => String::new(),
                // Marks of a typeface for signs are letters in any other.
                Some("buChar") => bullet.map(|b| b.attr("char")).filter(|c| matches!(*c, "–" | "-" | "»" | "•" | "○" | "■")).unwrap_or("•").into(),
                Some("buAutoNum") => {
                    count += 1;
                    format!("{count}.")
                }
                _ => String::new(),
            };
            let paint = |l: &Node| color(l.kid("solidFill")?, self.colors, None);
            let gap = ways.iter().find_map(|w| w.kid("spcBef")).and_then(|b| b.kids.first().map(|k| (k.name == "spcPct", k.num("val").unwrap_or(0.0)))).map_or(0.0, |(part, v)| {
                if part {
                    size * v / 100000.0
                } else {
                    v / 100.0
                }
            });
            s.text.push(Para {
                text,
                size,
                bold: of("b") == Some("1"),
                color: run.and_then(paint).or(own).or_else(|| ways.iter().filter_map(|w| w.kid("defRPr")).find_map(paint)).or(self.colors.get("tx1").copied()),
                side: match way("algn") {
                    Some("ctr") => Side::Middle,
                    Some("r") => Side::Right,
                    _ => Side::Left,
                },
                indent: if mark.is_empty() { (length("marL") + length("indent")).max(0.0) } else { length("marL") },
                mark,
                gap,
            });
        }
    }
    /// A table, a chart or a drawing of boxes and arrows.
    fn frame(&self, n: &Node, g: Group, out: &mut Vec<Shape>) {
        let (Some(d), Some(at)) = (n.at("graphic/graphicData"), n.kid("xfrm").and_then(|x| self.place(x, g))) else { return };
        let part = |id: &str| self.parts.get(&self.links.get(id)?.1);
        if let Some(c) = d.kid("chart").and_then(|c| part(c.any("id"))) {
            out.extend(chart(c, self.colors, at.w, at.h, self.mark).into_iter().map(|s| Shape { x: s.x + at.x, y: s.y + at.y, ..s }));
        } else if let Some(t) = d.kid("relIds").and_then(|r| part(r.any("dm"))?.find("dataModelExt")).and_then(|e| part(e.attr("relId"))?.kid("spTree")) {
            self.shapes(t, Group { x: at.x, y: at.y, ..g }, true, out);
        } else if let Some(t) = d.kid("tbl") {
            self.table(t, at, g, out);
        }
    }
    fn table(&self, t: &Node, at: Shape, g: Group, out: &mut Vec<Shape>) {
        let wide: Vec<f32> = t.kid("tblGrid").iter().flat_map(|g| g.all("gridCol")).map(|c| c.num("w").unwrap_or(0.0) / EMU * g.kx).collect();
        let edge = self.colors.get("tx1").copied().unwrap_or(0);
        let mut y = at.y;
        for r in t.all("tr").take(200) {
            let h = r.num("h").unwrap_or(0.0) / EMU * g.ky;
            let mut x = at.x;
            for (c, w) in r.all("tc").zip(&wide) {
                let w = *w;
                let mut s = Shape { x, y, w, h, wrap: true, line: Some((0.5, edge)), ..Default::default() };
                if let Some(t) = c.kid("txBody") {
                    self.write(&mut s, t, None, &[], None);
                }
                if let Some(p) = c.kid("tcPr") {
                    (s.fill, s.across) = p.kids.iter().find(|k| k.name == "solidFill").map(|f| filling(f, self.colors, None)).unwrap_or_default();
                    s.stand = if p.attr("anchor") == "ctr" { 0.5 } else { 0.0 };
                }
                out.push(s);
                x += w;
            }
            y += h;
        }
    }
}
fn outline(c: &Node) -> Vec<Vec<(f32, f32)>> {
    let mut out = vec![];
    for p in c.kid("pathLst").iter().flat_map(|l| l.all("path")) {
        let (w, h) = (p.num("w").filter(|v| *v > 0.0).unwrap_or(1.0), p.num("h").filter(|v| *v > 0.0).unwrap_or(1.0));
        let mut now: Vec<(f32, f32)> = vec![];
        for k in &p.kids {
            let pts: Vec<_> = k.all("pt").map(|p| (p.num("x").unwrap_or(0.0) / w, p.num("y").unwrap_or(0.0) / h)).collect();
            let last = now.last().copied().unwrap_or_default();
            match (k.name.as_str(), &pts[..]) {
                ("moveTo", [a]) => {
                    if now.len() > 2 {
                        out.push(std::mem::take(&mut now));
                    }
                    now = vec![*a];
                }
                ("lnTo", [a]) => now.push(*a),
                ("cubicBezTo", [a, b, c]) => now.extend((1..=12).map(|i| {
                    let t = i as f32 / 12.0;
                    let u = 1.0 - t;
                    let m = |p: f32, a: f32, b: f32, c: f32| u * u * u * p + 3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t * c;
                    (m(last.0, a.0, b.0, c.0), m(last.1, a.1, b.1, c.1))
                })),
                ("quadBezTo", [a, b]) => now.extend((1..=8).map(|i| {
                    let t = i as f32 / 8.0;
                    let u = 1.0 - t;
                    (u * u * last.0 + 2.0 * u * t * a.0 + t * t * b.0, u * u * last.1 + 2.0 * u * t * a.1 + t * t * b.1)
                })),
                _ => {}
            }
        }
        if now.len() > 2 {
            out.push(now);
        }
    }
    out
}

/// The slides of a presentation.
pub fn deck<R: Read + Seek>(z: &mut Zip<R>, mark: char) -> Option<Deck> {
    let top = z.xml("ppt/presentation.xml")?;
    let links = z.links("ppt/presentation.xml");
    let size = top.kid("sldSz")?;
    let mut d = Deck { w: size.num("cx")? / EMU, h: size.num("cy")? / EMU, slides: vec![] };
    if !(10.0..10000.0).contains(&d.w) || !(10.0..10000.0).contains(&d.h) {
        return None;
    }
    // Most slides share these.
    type Part = (Option<Node>, Links);
    let mut kept: HashMap<String, Part> = HashMap::new();
    fn keep<R: Read + Seek>(z: &mut Zip<R>, kept: &mut HashMap<String, Part>, name: &str) {
        if !kept.contains_key(name) {
            kept.insert(name.into(), (z.xml(name), z.links(name)));
        }
    }
    for id in top.kid("sldIdLst")?.all("sldId").take(1000) {
        let Some((_, name)) = links.get(id.attr("r:id")) else { continue };
        let Some(slide) = z.xml(name) else { continue };
        let own = z.links(name);
        let next = |l: &Links, kind: &str| l.values().find(|l| l.0 == kind).map(|l| l.1.clone()).unwrap_or_default();
        let layout = next(&own, "slideLayout");
        keep(z, &mut kept, &layout);
        let master = next(&kept[&layout].1, "slideMaster");
        keep(z, &mut kept, &master);
        let theme = next(&kept[&master].1, "theme");
        keep(z, &mut kept, &theme);
        let (l, m) = (&kept[&layout], &kept[&master]);
        let colors = scheme(kept[&theme].0.as_ref(), m.0.as_ref().and_then(|m| m.kid("clrMap")));
        let g = Group { x: 0.0, y: 0.0, kx: 1.0, ky: 1.0 };
        let mut out = vec![];
        // What is behind everything: that of the slide, or else of the layout, or else of the master.
        let parts = [(Some(&slide), &own), (l.0.as_ref(), &l.1), (m.0.as_ref(), &m.1)];
        let mut back = Shape { w: d.w, h: d.h, fill: vec![(0.0, colors.get("bg1").copied().unwrap_or(0xffffff))], ..Default::default() };
        for (n, links) in parts {
            let Some(bg) = n.and_then(|n| n.at("cSld/bg")) else { continue };
            let f = bg.kid("bgPr").and_then(|p| p.kids.iter().find(|k| k.name.ends_with("Fill"))).or(bg.kid("bgRef"));
            if let Some(f) = f {
                let (c, across) = filling(f, &colors, None);
                if !c.is_empty() {
                    (back.fill, back.across) = (c, across);
                }
                back.picture = f.kid("blip").and_then(|b| links.get(b.any("embed"))).map(|l| l.1.clone());
            }
            break;
        }
        out.push(back);
        let shows = |n: Option<&Node>| n.is_none_or(|n| n.attr("showMasterSp") != "0");
        let more = z.parts(&own, &["chart", "diagramData", "diagramDrawing"]);
        let basis = |links| Basis { layout: l.0.as_ref(), master: m.0.as_ref(), colors: &colors, links, parts: &more, mark };
        for (n, links, on) in [(m.0.as_ref(), &m.1, shows(Some(&slide)) && shows(l.0.as_ref())), (l.0.as_ref(), &l.1, shows(Some(&slide))), (Some(&slide), &own, true)] {
            if let Some(t) = n.filter(|_| on).and_then(|n| n.at("cSld/spTree")) {
                basis(links).shapes(t, g, std::ptr::eq(links, &own), &mut out);
            }
        }
        d.slides.push(Slide { shapes: out });
    }
    Some(d)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Text(Para),
    Picture(String, f32, f32),
    /// What it is drawn of, and how large that is.
    Chart(Vec<Shape>, f32, f32),
    /// The cells of a row with the part of the width each has.
    Row(Vec<(f32, Vec<Para>)>),
}
#[derive(Clone, Copy, Default)]
struct Manner {
    size: Option<f32>,
    bold: Option<bool>,
    color: Option<u32>,
    side: Option<Side>,
    gap: Option<f32>,
}
impl Manner {
    fn of(n: &Node) -> Manner {
        let r = if n.name == "rPr" { Some(n) } else { n.kid("rPr") };
        let p = if n.name == "pPr" { Some(n) } else { n.kid("pPr") };
        Manner {
            size: r.and_then(|r| r.kid("sz")?.num("w:val")).map(|v| v / 2.0),
            bold: r.and_then(|r| r.kid("b")).map(|b| !matches!(b.attr("w:val"), "0" | "false")),
            color: r.and_then(|r| u32::from_str_radix(r.kid("color")?.attr("w:val"), 16).ok()),
            side: p.and_then(|p| p.kid("jc")).map(|j| match j.attr("w:val") {
                "center" => Side::Middle,
                "right" | "end" => Side::Right,
                _ => Side::Left,
            }),
            gap: p.and_then(|p| p.kid("spacing")?.num("w:before")).map(|v| v / 20.0),
        }
    }
    fn over(self, b: Manner) -> Manner {
        Manner { size: self.size.or(b.size), bold: self.bold.or(b.bold), color: self.color.or(b.color), side: self.side.or(b.side), gap: self.gap.or(b.gap) }
    }
}
struct Writing {
    styles: HashMap<String, Manner>,
    /// The lists that styles belong to, with the level in them.
    listed: HashMap<String, (String, usize)>,
    base: Manner,
    normal: String,
    /// By list and level: whether it counts.
    lists: HashMap<(String, usize), bool>,
    counts: HashMap<(String, usize), usize>,
    links: Links,
    charts: HashMap<String, Node>,
    colors: Scheme,
    mark: char,
}
impl Writing {
    fn para(&mut self, p: &Node, pictures: &mut Vec<Block>) -> Para {
        let pr = p.kid("pPr");
        let id = pr.and_then(|p| p.kid("pStyle")).map_or(self.normal.as_str(), |s| s.attr("w:val"));
        let mut text = String::new();
        let mut first = None;
        self.runs(p, &mut text, &mut first, pictures);
        let m = first.unwrap_or_default().over(pr.map(Manner::of).unwrap_or_default()).over(self.styles.get(id).copied().unwrap_or_default()).over(self.base);
        let mut mark = String::new();
        let mut indent = pr.and_then(|p| p.kid("ind")).and_then(|i| i.num("w:left").or(i.num("w:start"))).unwrap_or(0.0) / 20.0;
        let list = pr.and_then(|p| p.kid("numPr")).map(listing).or_else(|| self.listed.get(id).cloned());
        if let Some((list, level)) = list.filter(|_| !text.trim().is_empty()) {
            if list != "0" {
                mark = if self.lists.get(&(list.clone(), level)) == Some(&true) {
                    self.counts.retain(|k, _| k.0 != list || k.1 <= level);
                    let c = self.counts.entry((list, level)).or_default();
                    *c += 1;
                    format!("{c}.")
                } else {
                    "•".into()
                };
                indent = indent.max(18.0 * (level + 1) as f32);
            }
        }
        let size = m.size.unwrap_or(11.0);
        Para { text, size, bold: m.bold == Some(true), color: m.color, side: m.side.unwrap_or_default(), mark, indent: indent.max(0.0), gap: m.gap.unwrap_or(0.0).max(size * 0.45) }
    }
    fn runs(&self, n: &Node, text: &mut String, first: &mut Option<Manner>, pictures: &mut Vec<Block>) {
        for r in &n.kids {
            match r.name.as_str() {
                "t" => {
                    if first.is_none() && !r.text.trim().is_empty() {
                        *first = Some(n.kid("rPr").map(Manner::of).unwrap_or_default());
                    }
                    text.push_str(&r.text);
                }
                "tab" if n.name == "r" => text.push_str("    "),
                "br" | "cr" => text.push('\n'),
                "drawing" => {
                    let size = r.find("extent");
                    let v = |a: &str| size.and_then(|s| s.num(a)).unwrap_or(0.0) / EMU;
                    if let Some((_, to)) = r.find("blip").and_then(|b| self.links.get(b.any("embed"))) {
                        pictures.push(Block::Picture(to.clone(), v("cx"), v("cy")));
                    } else if let Some(c) = r.find("chart").and_then(|c| self.charts.get(&self.links.get(c.any("id"))?.1)) {
                        pictures.push(Block::Chart(chart(c, &self.colors, v("cx"), v("cy"), self.mark), v("cx"), v("cy")));
                    }
                }
                "pPr" | "rPr" | "del" | "instrText" => {}
                "AlternateContent" => {
                    if let Some(c) = r.kid("Choice") {
                        self.runs(c, text, first, pictures);
                    }
                }
                _ => self.runs(r, text, first, pictures),
            }
        }
    }
    fn blocks(&mut self, body: &Node, out: &mut Vec<Block>) {
        for n in &body.kids {
            if out.len() > 20000 {
                return;
            }
            match n.name.as_str() {
                "p" => {
                    let mut pictures = vec![];
                    let p = self.para(n, &mut pictures);
                    if pictures.is_empty() || !p.text.trim().is_empty() {
                        out.push(Block::Text(p));
                    }
                    out.append(&mut pictures);
                }
                "tbl" => {
                    for r in n.all("tr") {
                        let mut row: Vec<(f32, Vec<Para>)> = vec![];
                        for c in r.all("tc") {
                            let wide = c.at("tcPr/tcW").and_then(|w| w.num("w:w")).filter(|w| *w > 0.0).unwrap_or(1000.0);
                            let mut inner = vec![];
                            self.blocks(c, &mut inner);
                            let text = inner.into_iter().flat_map(|b| match b {
                                Block::Text(p) => vec![p],
                                Block::Row(r) => r.into_iter().flat_map(|c| c.1).collect(),
                                Block::Picture(..) | Block::Chart(..) => vec![],
                            });
                            row.push((wide, text.collect()));
                        }
                        let all: f32 = row.iter().map(|c| c.0).sum();
                        row.iter_mut().for_each(|c| c.0 /= all.max(1.0));
                        out.push(Block::Row(row));
                    }
                }
                "sdt" => {
                    if let Some(c) = n.kid("sdtContent") {
                        self.blocks(c, out);
                    }
                }
                _ => {}
            }
        }
    }
}
fn listing(n: &Node) -> (String, usize) {
    let v = |k: &str| n.kid(k).map_or("0", |k| k.attr("w:val"));
    (v("numId").into(), v("ilvl").parse().unwrap_or(0))
}
/// The text of a document from top to bottom.
pub fn document<R: Read + Seek>(z: &mut Zip<R>, mark: char) -> Option<Vec<Block>> {
    let name = "word/document.xml";
    let top = z.xml(name)?;
    let links = z.links(name);
    let (charts, colors) = (z.parts(&links, &["chart"]), z.colors(&links));
    let mut w = Writing { styles: HashMap::new(), listed: HashMap::new(), base: Manner::default(), normal: String::new(), lists: HashMap::new(), counts: HashMap::new(), links, charts, colors, mark };
    if let Some(s) = z.xml("word/styles.xml") {
        let d = |k: &str| s.at(k).map(Manner::of).unwrap_or_default();
        w.base = d("docDefaults/rPrDefault/rPr").over(d("docDefaults/pPrDefault/pPr"));
        let all: HashMap<&str, &Node> = s.all("style").map(|s| (s.attr("w:styleId"), s)).collect();
        for (id, n) in &all {
            let (mut m, mut up) = (Manner::of(n), n.kid("basedOn"));
            let mut list = n.at("pPr/numPr");
            for _ in 0..12 {
                let Some(b) = up.and_then(|u| all.get(u.attr("w:val"))) else { break };
                m = m.over(Manner::of(b));
                list = list.or(b.at("pPr/numPr"));
                up = b.kid("basedOn");
            }
            w.styles.insert(id.to_string(), m);
            if let Some(l) = list {
                w.listed.insert(id.to_string(), listing(l));
            }
            if n.attr("w:default") == "1" && n.attr("w:type") == "paragraph" {
                w.normal = id.to_string();
            }
        }
    }
    if let Some(n) = z.xml("word/numbering.xml") {
        for list in n.all("num") {
            let of = list.kid("abstractNumId").map_or("", |a| a.attr("w:val"));
            for l in n.all("abstractNum").filter(|a| a.attr("w:abstractNumId") == of).flat_map(|a| a.all("lvl")) {
                let counts = l.kid("numFmt").is_some_and(|f| !matches!(f.attr("w:val"), "bullet" | "none"));
                w.lists.insert((list.attr("w:numId").into(), l.attr("w:ilvl").parse().unwrap_or(0)), counts);
            }
        }
    }
    let mut out = vec![];
    w.blocks(top.kid("body")?, &mut out);
    Some(out)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    pub column: usize,
    pub text: String,
    /// Numbers stand on the right.
    pub number: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub names: Vec<String>,
    /// How many letters wide, where the file says so.
    pub wide: HashMap<usize, f32>,
    /// With the number each has in the file.
    pub rows: Vec<(usize, Vec<Cell>)>,
    /// There is more than what is here.
    pub more: bool,
    /// What lies over the cells, from the corner of the first one.
    pub over: Vec<Over>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Over {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub picture: Option<String>,
    pub shapes: Vec<Shape>,
}
const ROWS: usize = 2000;
/// How high a row is shown.
pub const ROW: f32 = 25.0;
impl Table {
    /// How wide a column is shown.
    pub fn width(&self, i: usize) -> f32 {
        self.wide.get(&i).map_or(72.0, |w| if *w > 0.0 { (w * 7.4 + 8.0).min(600.0) } else { 0.0 })
    }
    /// Puts what a sheet has lying on it where it belongs.
    fn lay<R: Read + Seek>(&mut self, z: &mut Zip<R>, name: &str, colors: &Scheme, mark: char) {
        let Some(top) = z.xml(name) else { return };
        let links = z.links(name);
        let charts = z.parts(&links, &["chart"]);
        // A point has 12700 of their units, and what is shown here 9525.
        let px = |n: Option<&Node>, a: &str| n.and_then(|n| n.num(a)).unwrap_or(0.0) / 9525.0;
        let spot = |t: &Table, n: &Node| {
            let v = |k: &str| n.kid(k).and_then(|k| k.text.trim().parse::<f32>().ok()).unwrap_or(0.0);
            let (c, r) = (v("col").clamp(0.0, 400.0) as usize, v("row").clamp(0.0, ROWS as f32) as usize);
            ((0..c).map(|i| t.width(i)).sum::<f32>() + (v("colOff") / 9525.0).min(t.width(c)), r as f32 * ROW + (v("rowOff") / 9525.0).min(ROW))
        };
        for a in top.kids.iter().take(200) {
            let (x, y) = a.kid("from").map_or_else(|| (px(a.kid("pos"), "x"), px(a.kid("pos"), "y")), |f| spot(self, f));
            let (w, h) = a.kid("to").map(|t| spot(self, t)).map_or_else(|| (px(a.kid("ext"), "cx"), px(a.kid("ext"), "cy")), |t| (t.0 - x, t.1 - y));
            let (w, h) = if w < 1.0 || h < 1.0 { (900.0, 560.0) } else { (w, h) };
            let of = |id: &str| links.get(id).map(|l| l.1.clone());
            let picture = a.kid("pic").and_then(|p| p.find("blip")).and_then(|b| of(b.any("embed")));
            let shapes = a.kid("graphicFrame").and_then(|g| g.find("chart")).and_then(|c| charts.get(&of(c.any("id"))?)).map(|c| {
                let all = chart(c, colors, w * 0.75, h * 0.75, mark);
                let back = Shape { w: w * 0.75, h: h * 0.75, fill: vec![(0.0, colors.get("bg1").copied().unwrap_or(0xffffff))], line: Some((0.75, 0xd0d0d0)), ..Default::default() };
                std::iter::once(back).chain(all).collect::<Vec<_>>()
            });
            if picture.is_some() || shapes.is_some() {
                self.over.push(Over { x, y, w, h, picture, shapes: shapes.unwrap_or_default() });
            }
        }
        // They stand beside rows that have nothing in them, so those are needed too.
        let Some(last) = self.over.iter().map(|o| ((o.y + o.h) / ROW) as usize + 1).max() else { return };
        let last = last.max(self.rows.last().map_or(0, |r| r.0)).min(ROWS);
        let mut have = std::mem::take(&mut self.rows).into_iter().peekable();
        self.rows = (1..=last).map(|n| have.next_if(|r| r.0 == n).unwrap_or((n, vec![]))).collect();
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Form {
    #[default]
    General,
    Date,
    Time,
    Both,
    /// Decimals, whether thousands are set apart, whether it is a percentage.
    Number(usize, bool, bool),
}
pub(crate) fn form(id: usize, own: Option<&str>) -> Form {
    let code = match (own, id) {
        (Some(c), _) => c,
        (_, 1) => "0",
        (_, 2) => "0.00",
        (_, 3 | 37 | 38) => "#,##0",
        (_, 4 | 39 | 40) => "#,##0.00",
        (_, 9) => "0%",
        (_, 10) => "0.00%",
        (_, 14..=17) => "d/m/y",
        (_, 18..=21 | 45..=47) => "h:mm",
        (_, 22) => "d/m/y h:mm",
        _ => return Form::General,
    };
    // Words in quotes and colours in brackets are no signs of a form.
    let (mut c, mut quoted, mut inside) = (String::new(), false, false);
    for x in code.split(';').next().unwrap_or("").chars() {
        match x {
            '"' => quoted = !quoted,
            '[' => inside = true,
            ']' => inside = false,
            x if !quoted && !inside => c.push(x.to_ascii_lowercase()),
            _ => {}
        }
    }
    let (day, hour) = (c.contains(['y', 'd']), c.contains(['h', 's']));
    match (day, hour) {
        (true, true) => Form::Both,
        (true, false) => Form::Date,
        (false, true) => Form::Time,
        _ if c.contains(['0', '#']) => Form::Number(c.split_once('.').map_or(0, |d| d.1.chars().take_while(|c| matches!(c, '0' | '#')).count()), c.contains(','), c.contains('%')),
        _ => Form::General,
    }
}
/// A number the way the cell shows it. `mark`: what stands before decimals.
pub(crate) fn written(v: f64, f: Form, mark: char) -> String {
    let day = || crate::date::Date::from_days(v.floor() as i64 - 25569).key();
    let time = || {
        let m = (v.fract() * 1440.0).round() as i64 % 1440;
        format!("{:02}:{:02}", m / 60, m % 60)
    };
    let real = (0.0..2958466.0).contains(&v);
    match f {
        Form::Date if real => day(),
        Form::Time if real => time(),
        Form::Both if real => format!("{} {}", day(), time()),
        Form::Number(n, apart, part) => {
            let s = format!("{:.*}", n.min(12), if part { v * 100.0 } else { v });
            let (whole, rest) = s.split_once('.').map_or((s.as_str(), None), |(a, b)| (a, Some(b)));
            let (minus, whole) = whole.strip_prefix('-').map_or(("", whole), |w| ("-", w));
            let mut out = String::from(minus);
            for (i, c) in whole.chars().enumerate() {
                if apart && i > 0 && (whole.len() - i) % 3 == 0 {
                    out.push(if mark == ',' { '.' } else { ',' });
                }
                out.push(c);
            }
            if let Some(r) = rest {
                out.push(mark);
                out.push_str(r);
            }
            out + if part { "%" } else { "" }
        }
        // As many digits as people see in a cell, not the tail a fraction leaves.
        _ => {
            let s = format!("{:.10}", v);
            s.trim_end_matches('0').trim_end_matches('.').replace('.', &mark.to_string())
        }
    }
}
/// One sheet of a workbook. `mark`: what stands before decimals.
pub fn sheet<R: Read + Seek>(z: &mut Zip<R>, which: usize, mark: char) -> Option<Table> {
    let top = z.xml("xl/workbook.xml")?;
    let links = z.links("xl/workbook.xml");
    let all: Vec<&Node> = top.kid("sheets")?.all("sheet").collect();
    let (_, name) = links.get(all.get(which)?.attr("r:id"))?;
    let mut t = Table { names: all.iter().map(|s| s.attr("name").to_string()).collect(), ..Default::default() };
    let text = |n: &Node| -> String { n.kid("t").map(|t| t.text.clone()).unwrap_or_else(|| n.all("r").filter_map(|r| r.kid("t")).map(|t| t.text.as_str()).collect()) };
    let words: Vec<String> = z.xml("xl/sharedStrings.xml").map(|s| s.all("si").map(text).collect()).unwrap_or_default();
    let forms: Vec<Form> = z
        .xml("xl/styles.xml")
        .map(|s| {
            let own: HashMap<&str, &str> = s.kid("numFmts").iter().flat_map(|f| &f.kids).map(|f| (f.attr("numFmtId"), f.attr("formatCode"))).collect();
            s.kid("cellXfs").iter().flat_map(|x| &x.kids).map(|x| form(x.attr("numFmtId").parse().unwrap_or(0), own.get(x.attr("numFmtId")).copied())).collect()
        })
        .unwrap_or_default();
    let raw = z.read(name)?;
    let raw = String::from_utf8_lossy(&raw);
    // A sheet can have a million rows; nobody looks at them in a preview.
    let end = raw.match_indices("<row ").nth(ROWS).map(|r| r.0);
    t.more = end.is_some();
    let n = parse(&raw[..end.unwrap_or(raw.len())])?;
    for c in n.kid("cols").iter().flat_map(|c| &c.kids) {
        let v = |a: &str| c.num(a).unwrap_or(0.0);
        for i in v("min") as usize..=(v("max") as usize).min(200) {
            t.wide.insert(i.saturating_sub(1), if c.attr("hidden") == "1" { 0.0 } else { v("width") });
        }
    }
    for (i, r) in n.kid("sheetData").iter().flat_map(|s| s.all("row")).enumerate() {
        let mut row = vec![];
        for (k, c) in r.all("c").enumerate() {
            let column = c.attr("r").bytes().take_while(u8::is_ascii_uppercase).fold(0usize, |n, b| (n * 26 + (b - b'A') as usize + 1).min(1 << 20));
            let column = if column == 0 { k } else { column - 1 };
            if column > 200 {
                break;
            }
            let v = c.kid("v").map_or("", |v| &v.text);
            let (text, number) = match c.attr("t") {
                "s" => (v.parse().ok().and_then(|i: usize| words.get(i)).cloned().unwrap_or_default(), false),
                "inlineStr" => (c.kid("is").map(text).unwrap_or_default(), false),
                "str" | "e" => (v.to_string(), false),
                "b" => (if v == "1" { "TRUE" } else { "FALSE" }.to_string(), false),
                _ => match v.parse::<f64>() {
                    Ok(v) => (written(v, c.attr("s").parse().ok().and_then(|i: usize| forms.get(i)).copied().unwrap_or_default(), mark), true),
                    Err(_) => (v.to_string(), false),
                },
            };
            if number {
                // A number that does not fit is no use to anybody.
                let w = t.wide.entry(column).or_insert(9.0);
                if *w > 0.0 {
                    *w = w.max(text.len() as f32 + 1.5);
                }
            }
            if !text.is_empty() {
                row.push(Cell { column, text, number });
            }
        }
        t.rows.push((r.attr("r").parse().unwrap_or(i + 1), row));
    }
    // It stands behind all the rows, where the reading may have stopped before.
    if let Some(d) = raw.rfind("<drawing ").and_then(|at| parse(&raw[at..])) {
        if let Some((_, to)) = z.links(name).get(d.any("id")) {
            let colors = z.colors(&links);
            t.lay(z, to, &colors, mark);
        }
    }
    Some(t)
}
/// `A`, `Z`, `AA`: what a column is called.
pub fn letters(mut n: usize) -> String {
    let mut s = vec![];
    loop {
        s.push((b'A' + (n % 26) as u8) as char);
        if n < 26 {
            return s.iter().rev().collect();
        }
        n = n / 26 - 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// An archive with these files, every second one packed.
    fn zip(files: &[(&str, &str)]) -> Zip<Cursor<Vec<u8>>> {
        let (mut b, mut list) = (vec![], vec![]);
        for (i, (name, text)) in files.iter().enumerate() {
            let packed = if i % 2 == 0 { text.as_bytes().to_vec() } else { miniz_oxide::deflate::compress_to_vec(text.as_bytes(), 6) };
            let method = if i % 2 == 0 { 0u16 } else { 8 };
            let at = b.len() as u32;
            let mut head = vec![];
            head.extend(method.to_le_bytes());
            head.extend([0; 8]);
            head.extend((packed.len() as u32).to_le_bytes());
            head.extend((text.len() as u32).to_le_bytes());
            head.extend((name.len() as u16).to_le_bytes());
            head.extend([0; 2]);
            b.extend(b"PK\x03\x04\x14\0\0\0");
            b.extend(&head);
            b.extend(name.as_bytes());
            b.extend(packed);
            list.extend(b"PK\x01\x02\x14\0\x14\0\0\0");
            list.extend(&head);
            list.extend([0; 10]);
            list.extend(at.to_le_bytes());
            list.extend(name.as_bytes());
        }
        let at = b.len() as u32;
        b.extend(&list);
        b.extend(b"PK\x05\x06\0\0\0\0");
        b.extend([(files.len() as u16).to_le_bytes(), (files.len() as u16).to_le_bytes()].concat());
        b.extend((list.len() as u32).to_le_bytes());
        b.extend(at.to_le_bytes());
        b.extend([0; 2]);
        Zip::open(Cursor::new(b)).unwrap()
    }

    #[test]
    fn words_of_papers() {
        let of = |f: &[(&str, &str)]| said(&mut zip(f));
        let word = of(&[("word/document.xml", "<w:p><w:r><w:t>a ze</w:t></w:r><w:r><w:t>bra &amp; I</w:t></w:r></w:p><w:p><w:t>walk</w:t></w:p>"), ("word/theme/x.xml", "<a>no</a>")]);
        assert_eq!(word.split_whitespace().collect::<Vec<_>>(), ["a", "zebra", "&", "I", "walk"]);
        assert_eq!(of(&[("xl/sharedStrings.xml", "<sst><si><t>one</t></si><si><t>two</t></si></sst>")]).trim(), "one  two".trim());
        assert_eq!(of(&[("a.xml", "<p>no</p>"), ("content.xml", "<text:p>yes")]).trim(), "");
    }
    #[test]
    fn archives_are_read_and_nonsense_is_refused() {
        let mut z = zip(&[("a.txt", "one"), ("dir/b.txt", "two two two two two two")]);
        assert_eq!(z.all.iter().map(|e| (e.name.as_str(), e.size)).collect::<Vec<_>>(), [("a.txt", 3), ("dir/b.txt", 23)]);
        assert_eq!(z.read("a.txt").unwrap(), b"one");
        assert_eq!(z.read("DIR/B.txt").unwrap(), b"two two two two two two");
        assert!(z.read("c").is_none());
        // One that says it is smaller than it is does not get more room.
        z.all[1].size = 4;
        assert!(z.read("dir/b.txt").is_none());
        for b in [&b""[..], b"PK", b"PK\x05\x06", &[0xff; 400], b"PK\x05\x06\0\0\0\0\x01\0\x01\0\xff\xff\xff\xff\xff\xff\xff\xff\0\0"] {
            assert!(Zip::open(Cursor::new(b)).is_none());
        }
    }

    #[test]
    fn xml_is_read_even_when_it_is_cut_off() {
        let n = parse("<?xml version=\"1.0\"?><!-- <x> --><a:top k='1 > 0' b:c=\"&lt;&#65;&#x42;&amp;\"><t>x &amp; y</t><t/><u>1<v/>2</u></a:top>").unwrap();
        assert_eq!((n.name.as_str(), n.attr("k"), n.any("c")), ("top", "1 > 0", "<AB&"));
        assert_eq!(n.kids.iter().map(|k| k.text.as_str()).collect::<Vec<_>>(), ["x & y", "", "12"]);
        assert_eq!(parse("<a><b><c>x</c><d").unwrap().at("b/c").unwrap().text, "x");
        assert!(parse("").is_none() && parse(&"<a>".repeat(5000)).is_none());
        assert_eq!(plain("a & b &nope; &#xzz;"), "a & b &nope; &#xzz;");
    }

    #[test]
    fn slides_take_over_places_and_looks() {
        let rel = |id: &str, kind: &str, to: &str| format!("<Relationship Id=\"{id}\" Type=\"http://x/{kind}\" Target=\"{to}\"/>");
        let rels = |all: &[String]| format!("<Relationships>{}</Relationships>", all.concat());
        let files = [
            ("ppt/presentation.xml", "<p:presentation><p:sldIdLst><p:sldId id=\"256\" r:id=\"r1\"/></p:sldIdLst><p:sldSz cx=\"12192000\" cy=\"6858000\"/></p:presentation>".to_string()),
            ("ppt/_rels/presentation.xml.rels", rels(&[rel("r1", "slide", "slides/slide1.xml")])),
            ("ppt/slides/slide1.xml", "<p:sld><p:cSld><p:spTree>\
                <p:sp><p:nvSpPr><p:nvPr><p:ph type=\"title\"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:p><a:r><a:rPr b=\"1\"/><a:t>Hello</a:t></a:r></a:p></p:txBody></p:sp>\
                <p:grpSp><p:grpSpPr><a:xfrm><a:off x=\"127000\" y=\"0\"/><a:ext cx=\"254000\" cy=\"254000\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"127000\" cy=\"127000\"/></a:xfrm></p:grpSpPr>\
                <p:sp><p:spPr><a:xfrm><a:off x=\"12700\" y=\"12700\"/><a:ext cx=\"25400\" cy=\"25400\"/></a:xfrm><a:prstGeom prst=\"ellipse\"/><a:solidFill><a:schemeClr val=\"accent1\"><a:lumMod val=\"50000\"/></a:schemeClr></a:solidFill></p:spPr></p:sp></p:grpSp>\
                <p:pic><p:blipFill><a:blip r:embed=\"p\"/></p:blipFill><p:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"12700\" cy=\"12700\"/></a:xfrm></p:spPr></p:pic>\
                </p:spTree></p:cSld></p:sld>".into()),
            ("ppt/slides/_rels/slide1.xml.rels", rels(&[rel("l", "slideLayout", "../slideLayouts/l.xml"), rel("p", "image", "../media/i.png")])),
            ("ppt/slideLayouts/l.xml", "<p:sldLayout><p:cSld><p:spTree><p:sp><p:nvSpPr><p:nvPr><p:ph type=\"title\"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"12700\" y=\"25400\"/><a:ext cx=\"1270000\" cy=\"127000\"/></a:xfrm></p:spPr>\
                <p:txBody><a:bodyPr anchor=\"b\"/><a:p><a:r><a:t>Click to add</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sldLayout>".into()),
            ("ppt/slideLayouts/_rels/l.xml.rels", rels(&[rel("m", "slideMaster", "../slideMasters/m.xml")])),
            ("ppt/slideMasters/m.xml", "<p:sldMaster><p:cSld><p:bg><p:bgPr><a:solidFill><a:schemeClr val=\"bg1\"/></a:solidFill></p:bgPr></p:bg><p:spTree/></p:cSld><p:clrMap bg1=\"dk1\" tx1=\"lt1\"/>\
                <p:txStyles><p:titleStyle><a:lvl1pPr algn=\"ctr\"><a:defRPr sz=\"4400\"><a:solidFill><a:schemeClr val=\"tx1\"/></a:solidFill></a:defRPr></a:lvl1pPr></p:titleStyle></p:txStyles></p:sldMaster>".into()),
            ("ppt/slideMasters/_rels/m.xml.rels", rels(&[rel("t", "theme", "../theme/t.xml")])),
            ("ppt/theme/t.xml", "<a:theme><a:themeElements><a:clrScheme><a:dk1><a:sysClr val=\"windowText\" lastClr=\"101010\"/></a:dk1><a:lt1><a:srgbClr val=\"FAFAFA\"/></a:lt1><a:accent1><a:srgbClr val=\"204060\"/></a:accent1></a:clrScheme></a:themeElements></a:theme>".into()),
        ];
        let files: Vec<(&str, &str)> = files.iter().map(|f| (f.0, f.1.as_str())).collect();
        let d = deck(&mut zip(&files), '.').unwrap();
        assert_eq!((d.w, d.h, d.slides.len()), (960.0, 540.0, 1));
        let [back, title, dot, pic] = &d.slides[0].shapes[..] else { panic!("{:?}", d.slides[0].shapes) };
        assert_eq!(back.fill, [(0.0, 0x101010)]);
        assert_eq!((title.x, title.y, title.w, title.h, title.stand), (1.0, 2.0, 100.0, 10.0, 1.0));
        let t = &title.text[0];
        assert_eq!((t.text.as_str(), t.size, t.bold, t.color, t.side), ("Hello", 44.0, true, Some(0xfafafa), Side::Middle));
        assert_eq!((dot.x, dot.y, dot.w, dot.round, &dot.fill[..]), (12.0, 2.0, 4.0, f32::MAX, &[(0.0, 0x102030)][..]));
        assert_eq!(pic.picture.as_deref(), Some("ppt/media/i.png"));
    }

    #[test]
    fn documents_keep_their_order() {
        let files = [
            ("word/document.xml", "<w:document><w:body><w:p><w:pPr><w:pStyle w:val=\"H\"/></w:pPr><w:r><w:t>Title</w:t></w:r></w:p>\
                <w:p><w:pPr><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr></w:pPr><w:r><w:t xml:space=\"preserve\">one </w:t></w:r><w:r><w:t>two</w:t></w:r></w:p>\
                <w:p><w:pPr><w:pStyle w:val=\"L\"/></w:pPr><w:del><w:r><w:t>gone</w:t></w:r></w:del><w:r><w:t>next</w:t></w:r></w:p>\
                <w:p><w:r><w:drawing><wp:inline><wp:extent cx=\"1270000\" cy=\"635000\"/><a:blip r:embed=\"i\"/></wp:inline></w:drawing></w:r></w:p>\
                <w:tbl><w:tr><w:tc><w:tcPr><w:tcW w:w=\"3000\"/></w:tcPr><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc><w:tc><w:tcPr><w:tcW w:w=\"1000\"/></w:tcPr><w:p/></w:tc></w:tr></w:tbl></w:body></w:document>"),
            ("word/_rels/document.xml.rels", "<Relationships><Relationship Id=\"i\" Type=\"x/image\" Target=\"media/a.png\"/></Relationships>"),
            ("word/styles.xml", "<w:styles><w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val=\"24\"/></w:rPr></w:rPrDefault></w:docDefaults><w:style w:type=\"paragraph\" w:styleId=\"B\"><w:rPr><w:b/></w:rPr></w:style>\
                <w:style w:type=\"paragraph\" w:styleId=\"H\"><w:basedOn w:val=\"B\"/><w:rPr><w:sz w:val=\"40\"/></w:rPr></w:style>\
                <w:style w:type=\"paragraph\" w:styleId=\"L\"><w:pPr><w:numPr><w:numId w:val=\"1\"/></w:numPr></w:pPr></w:style></w:styles>"),
            ("word/numbering.xml", "<w:numbering><w:abstractNum w:abstractNumId=\"7\"><w:lvl w:ilvl=\"0\"><w:numFmt w:val=\"decimal\"/></w:lvl></w:abstractNum><w:num w:numId=\"1\"><w:abstractNumId w:val=\"7\"/></w:num></w:numbering>"),
        ];
        let all = document(&mut zip(&files), '.').unwrap();
        let [Block::Text(a), Block::Text(b), Block::Text(c), Block::Picture(p, w, h), Block::Row(r)] = &all[..] else { panic!("{all:?}") };
        assert_eq!((a.text.as_str(), a.size, a.bold), ("Title", 20.0, true));
        assert_eq!((b.text.as_str(), b.mark.as_str(), b.size, b.bold), ("one two", "1.", 12.0, false));
        assert_eq!((c.text.as_str(), c.mark.as_str()), ("next", "2."));
        assert_eq!((p.as_str(), *w, *h), ("word/media/a.png", 100.0, 50.0));
        assert_eq!((r[0].0, r[0].1[0].text.as_str(), r[1].0), (0.75, "a", 0.25));
    }

    #[test]
    fn cells_look_as_they_do_in_the_sheet() {
        let files = [
            ("xl/workbook.xml", "<workbook><sheets><sheet name=\"Costs\" r:id=\"a\"/><sheet name=\"Plan\" r:id=\"b\"/></sheets></workbook>"),
            ("xl/_rels/workbook.xml.rels", "<Relationships><Relationship Id=\"a\" Type=\"x/worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>"),
            ("xl/sharedStrings.xml", "<sst><si><t>Rent</t></si><si><r><t>Two </t></r><r><t>runs</t></r></si></sst>"),
            ("xl/styles.xml", "<styleSheet><numFmts><numFmt numFmtId=\"170\" formatCode=\"[Red]#,##0.00\\ &quot;day&quot;\"/></numFmts><cellXfs><xf numFmtId=\"0\"/><xf numFmtId=\"14\"/><xf numFmtId=\"170\"/><xf numFmtId=\"9\"/></cellXfs></styleSheet>"),
            ("xl/worksheets/sheet1.xml", "<worksheet><cols><col min=\"1\" max=\"2\" width=\"20\"/></cols><sheetData><row r=\"1\"><c r=\"A1\" t=\"s\"><v>0</v></c><c r=\"C1\" t=\"s\"><v>1</v></c></row>\
                <row r=\"3\"><c r=\"A3\" s=\"1\"><v>46388</v></c><c r=\"B3\" s=\"2\"><v>-1234567.5</v></c><c r=\"C3\" s=\"3\"><v>0.25</v></c><c r=\"AA3\"><v>0.30000000000000004</v></c></row></sheetData></worksheet>"),
        ];
        let t = sheet(&mut zip(&files), 0, '.').unwrap();
        assert_eq!(t.names, ["Costs", "Plan"]);
        assert_eq!((t.wide[&0], t.wide[&1], t.more), (20.0, 20.0, false));
        let row = |i: usize| t.rows[i].1.iter().map(|c| (c.column, c.text.as_str(), c.number)).collect::<Vec<_>>();
        assert_eq!(row(0), [(0, "Rent", false), (2, "Two runs", false)]);
        assert_eq!(t.rows[1].0, 3);
        assert_eq!(row(1), [(0, "2027-01-01", true), (1, "-1,234,567.50", true), (2, "25%", true), (26, "0.3", true)]);
        assert_eq!(written(1234.5, Form::Number(2, true, false), ','), "1.234,50");
        assert_eq!([0, 25, 26, 701, 702].map(letters), ["A", "Z", "AA", "ZZ", "AAA"]);
        assert!(sheet(&mut zip(&files), 1, '.').is_none());
    }
}
