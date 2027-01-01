//! FBX, packed or written out.
use super::*;
use std::collections::HashMap;

#[derive(Clone, Debug)]
enum Prop {
    Int(i64),
    Real(f64),
    Text(String),
    All(Vec<f64>),
    Raw(Vec<u8>),
}
impl Prop {
    fn num(&self) -> Option<f64> {
        match self {
            Prop::Int(i) => Some(*i as f64),
            Prop::Real(v) => Some(*v),
            _ => None,
        }
    }
    /// What others call this one by: a number, or in old files its name.
    fn key(&self) -> String {
        match self {
            Prop::Int(i) => i.to_string(),
            Prop::Text(s) => s.clone(),
            _ => String::new(),
        }
    }
    fn text(&self) -> &str {
        if let Prop::Text(s) = self {
            s
        } else {
            ""
        }
    }
}
#[derive(Default)]
struct Node {
    name: String,
    props: Vec<Prop>,
    kids: Vec<Node>,
}
impl Node {
    fn kid(&self, name: &str) -> Option<&Node> {
        self.kids.iter().find(|k| k.name == name)
    }
    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.kids.iter().filter(move |k| k.name == name)
    }
    fn word(&self, name: &str) -> &str {
        self.kid(name).and_then(|k| k.props.first()).map_or("", |p| p.text())
    }
    fn list(&self, name: &str) -> Option<std::borrow::Cow<'_, [f64]>> {
        let k = self.kid(name)?;
        if let Some(Prop::All(a)) = k.props.first() {
            return Some(a.into());
        }
        // Old files have them one by one.
        Some(k.props.iter().filter_map(Prop::num).collect::<Vec<_>>().into())
    }
    /// One of its settings: a list of a name, what kind it is, and the values.
    fn set(&self, name: &str) -> Option<[f64; 3]> {
        let p = self.kids.iter().filter(|k| k.name.starts_with("Properties")).flat_map(|k| &k.kids).find(|p| p.props.first().is_some_and(|n| n.text() == name))?;
        let v: Vec<f64> = p.props.iter().skip(if p.name == "P" { 4 } else { 3 }).filter_map(Prop::num).collect();
        Some([*v.first()?, v.get(1).copied().unwrap_or(0.0), v.get(2).copied().unwrap_or(0.0)])
    }
}

/// The most that is unpacked from one file.
const ROOM: usize = 1 << 30;
struct Packed<'a> {
    b: &'a [u8],
    wide: bool,
    left: usize,
}
impl Packed<'_> {
    fn num(&self, at: &mut usize, n: usize) -> Option<u64> {
        let r = self.b.get(*at..at.checked_add(n)?)?;
        *at += n;
        Some(r.iter().rev().fold(0, |v, b| v << 8 | *b as u64))
    }
    fn node(&mut self, at: &mut usize, deep: usize) -> Option<Node> {
        let w = if self.wide { 8 } else { 4 };
        let end = self.num(at, w)? as usize;
        let count = self.num(at, w)?;
        self.num(at, w)?;
        let long = self.num(at, 1)? as usize;
        if end == 0 || end > self.b.len() || deep > 60 {
            return None;
        }
        let mut n = Node { name: String::from_utf8_lossy(self.b.get(*at..*at + long)?).into(), ..Default::default() };
        *at += long;
        for _ in 0..count {
            n.props.push(self.prop(at)?);
        }
        while *at < end {
            let Some(k) = self.node(at, deep + 1) else { break };
            n.kids.push(k);
        }
        *at = end;
        Some(n)
    }
    fn prop(&mut self, at: &mut usize) -> Option<Prop> {
        let kind = self.num(at, 1)? as u8;
        Some(match kind {
            b'Y' => Prop::Int(self.num(at, 2)? as i16 as i64),
            b'C' | b'B' => Prop::Int(self.num(at, 1)? as i64),
            b'I' => Prop::Int(self.num(at, 4)? as i32 as i64),
            b'L' => Prop::Int(self.num(at, 8)? as i64),
            b'F' => Prop::Real(f32::from_bits(self.num(at, 4)? as u32) as f64),
            b'D' => Prop::Real(f64::from_bits(self.num(at, 8)?)),
            b'S' | b'R' => {
                let n = self.num(at, 4)? as usize;
                let r = self.b.get(*at..at.checked_add(n)?)?;
                *at += n;
                if kind == b'S' {
                    Prop::Text(String::from_utf8_lossy(r).into())
                } else {
                    Prop::Raw(r.to_vec())
                }
            }
            b'f' | b'd' | b'l' | b'i' | b'b' | b'c' => {
                let (n, how, long) = (self.num(at, 4)? as usize, self.num(at, 4)?, self.num(at, 4)? as usize);
                let each = match kind {
                    b'd' | b'l' => 8,
                    b'f' | b'i' => 4,
                    _ => 1,
                };
                let size = n.checked_mul(each)?;
                self.left = self.left.checked_sub(size)?;
                let taken = if how == 1 { long } else { size };
                let raw = self.b.get(*at..at.checked_add(taken)?)?;
                *at += taken;
                let open;
                let raw = if how == 1 {
                    open = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(raw, size).ok()?;
                    &open[..]
                } else {
                    raw
                };
                let all = raw.chunks_exact(each).map(|c| match kind {
                    b'd' => f64::from_le_bytes(c.try_into().unwrap_or_default()),
                    b'l' => i64::from_le_bytes(c.try_into().unwrap_or_default()) as f64,
                    b'f' => f32::from_le_bytes(c.try_into().unwrap_or_default()) as f64,
                    b'i' => i32::from_le_bytes(c.try_into().unwrap_or_default()) as f64,
                    _ => c[0] as f64,
                });
                Prop::All(all.collect())
            }
            _ => return None,
        })
    }
}
/// The same written out: `Name: 1, "two", 3 { Inner: ... }`.
fn written(s: &str) -> Node {
    let b = s.as_bytes();
    let mut i = 0;
    let mut open = vec![Node::default()];
    // A name that waits for what belongs to it.
    let close = |open: &mut Vec<Node>| {
        if open.len() > 1 {
            if let (Some(mut n), Some(up)) = (open.pop(), open.last_mut()) {
                if n.name == "a" {
                    up.props = vec![Prop::All(n.props.iter().filter_map(Prop::num).collect())];
                } else {
                    n.props.shrink_to_fit();
                    up.kids.push(n);
                }
            }
        }
    };
    let mut ready = false;
    while i < b.len() {
        match b[i] {
            b';' => i += b[i..].iter().position(|c| *c == b'\n').unwrap_or(b.len() - i),
            b'"' => {
                let end = b[i + 1..].iter().position(|c| *c == b'"').map_or(b.len(), |n| i + 1 + n);
                if let Some(n) = open.last_mut().filter(|_| ready) {
                    n.props.push(Prop::Text(s[i + 1..end].into()));
                }
                i = end + 1;
            }
            b'{' => {
                ready = false;
                i += 1;
            }
            b'}' => {
                if ready {
                    close(&mut open);
                }
                ready = false;
                close(&mut open);
                i += 1;
            }
            c if c.is_ascii_whitespace() || c == b',' => i += 1,
            _ => {
                let end = b[i..].iter().position(|c| c.is_ascii_whitespace() || matches!(c, b',' | b':' | b'{' | b'}' | b'"')).map_or(b.len(), |n| i + n.max(1));
                let word = &s[i..end];
                i = end;
                if b.get(i) == Some(&b':') {
                    i += 1;
                    if ready {
                        close(&mut open);
                    }
                    if open.len() > 60 {
                        break;
                    }
                    open.push(Node { name: word.into(), ..Default::default() });
                    ready = true;
                } else if let Some(n) = open.last_mut().filter(|_| ready || !word.is_empty()) {
                    n.props.push(word.parse().map(Prop::Int).or_else(|_| word.parse().map(Prop::Real)).unwrap_or_else(|_| Prop::Text(word.into())));
                }
            }
        }
    }
    while open.len() > 1 {
        close(&mut open);
    }
    open.pop().unwrap_or_default()
}

/// How something stands in what it belongs to.
fn place(m: &Node) -> M {
    let v = |k: &str| m.set(k).unwrap_or([0.0; 3]);
    let order = m.set("RotationOrder").map_or(0, |o| o[0] as usize);
    let turn = |r: [f64; 3], order: usize| {
        let axis = |i: usize| turned([0, 1, 2].map(|k| (k == i) as u8 as f64), r[i]);
        // The first one is done first.
        let [a, b, c] = [[0, 1, 2], [0, 2, 1], [1, 2, 0], [1, 0, 2], [2, 0, 1], [2, 1, 0]].get(order).copied().unwrap_or([0, 1, 2]);
        mul(&axis(c), &mul(&axis(b), &axis(a)))
    };
    let back = |a: [f64; 3]| moved(a.map(|v| -v));
    let size = m.set("Lcl Scaling").unwrap_or([1.0; 3]);
    let after = inverse(&turn(v("PostRotation"), 0)).unwrap_or(SAME);
    [
        moved(v("RotationOffset")),
        moved(v("RotationPivot")),
        turn(v("PreRotation"), 0),
        turn(v("Lcl Rotation"), order),
        after,
        back(v("RotationPivot")),
        moved(v("ScalingOffset")),
        moved(v("ScalingPivot")),
        stretched(size),
        back(v("ScalingPivot")),
    ]
    .iter()
    .fold(moved(v("Lcl Translation")), |a, b| mul(&a, b))
}
/// What a layer says about each corner.
struct Layer<'a> {
    values: std::borrow::Cow<'a, [f64]>,
    index: Option<std::borrow::Cow<'a, [f64]>>,
    how: &'a str,
}
impl<'a> Layer<'a> {
    fn of(g: &'a Node, name: &str, values: &str, index: &str) -> Option<Layer<'a>> {
        let l = g.kids.iter().find(|k| k.name == name)?;
        Some(Layer { values: l.list(values)?, index: l.list(index).filter(|_| l.word("ReferenceInformationType") != "Direct"), how: l.word("MappingInformationType") })
    }
    fn at(&self, corner: usize, point: usize, face: usize) -> usize {
        let i = match self.how {
            "ByPolygonVertex" => corner,
            "ByPolygon" => face,
            "AllSame" => 0,
            _ => point,
        };
        self.index.as_ref().map_or(i, |x| x.get(i).map_or(usize::MAX, |v| if *v < 0.0 { usize::MAX } else { *v as usize }))
    }
}

pub fn read(b: &[u8], beside: Beside, k: &mut Kit) -> Option<()> {
    let top = if b.starts_with(b"Kaydara FBX Binary") {
        let wide = u32::from_le_bytes(b.get(23..27)?.try_into().ok()?) >= 7500;
        let (mut p, mut at, mut top) = (Packed { b, wide, left: ROOM }, 27, Node::default());
        while let Some(n) = p.node(&mut at, 0) {
            top.kids.push(n);
        }
        top
    } else {
        written(&String::from_utf8_lossy(b))
    };
    let things = top.kid("Objects")?;
    let by: HashMap<String, &Node> = things.kids.iter().filter_map(|o| Some((o.props.first()?.key(), o))).collect();
    // What belongs to what, and as what.
    let mut up: HashMap<String, String> = HashMap::new();
    let mut down: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for c in top.kid("Connections").iter().flat_map(|c| &c.kids) {
        if let [_, a, b, rest @ ..] = &c.props[..] {
            let (a, b) = (a.key(), b.key());
            down.entry(b.clone()).or_default().push((a.clone(), rest.first().map_or(String::new(), |p| p.text().into())));
            if by.get(&a).is_some_and(|n| n.name == "Model") && by.get(&b).is_some_and(|n| n.name == "Model") {
                up.insert(a, b);
            }
        }
    }
    let none = vec![];
    let under = |id: &str| down.get(id).unwrap_or(&none);
    let world = top.kid("GlobalSettings").or(things.kid("GlobalSettings"));
    let stand = match world.and_then(|w| w.set("UpAxis")).map(|u| u[0] as i32) {
        Some(2) => UPRIGHT,
        Some(0) => turned([0.0, 0.0, 1.0], 90.0),
        _ => SAME,
    };
    // Names end where the kind begins.
    let named = |n: &Node| {
        let s = n.props.iter().find_map(|p| if let Prop::Text(s) = p { Some(s.as_str()) } else { None }).unwrap_or("");
        s.split('\0').next().unwrap_or("").trim_start_matches("Model::").to_lowercase()
    };
    // The same thing for when it is far away, and what it is made of for things that bump into it.
    let detail = |s: &str| s.rfind("_lod").and_then(|i| s[i + 4..].parse::<u32>().ok());
    let several = things.all("Model").any(|m| detail(&named(m)) == Some(0));
    // Blender writes down how much light there is, others what a screen shows.
    let maker = [top.word("Creator"), top.kid("FBXHeaderExtension").map_or("", |h| h.word("Creator"))];
    let light = maker.iter().any(|m| m.contains("Blender"));
    let plain = k.add(Stuff::default());
    let mut made: HashMap<String, usize> = HashMap::new();
    for (id, model) in by.iter().filter(|o| o.1.name == "Model").collect::<std::collections::BTreeMap<_, _>>() {
        let name = named(model);
        if several && detail(&name).is_some_and(|n| n > 0) || ["ucx_", "ubx_", "usp_", "ucp_"].iter().any(|p| name.starts_with(p)) {
            continue;
        }
        let shapes: Vec<&Node> = under(id)
            .iter()
            .filter_map(|c| by.get(&c.0).copied())
            .filter(|g| g.name == "Geometry" && g.kid("PolygonVertexIndex").is_some())
            .chain(model.kid("PolygonVertexIndex").map(|_| *model))
            .collect();
        if shapes.is_empty() {
            continue;
        }
        let mut m = place(model);
        let mut now = id;
        for _ in 0..200 {
            let Some(n) = up.get(now) else { break };
            m = mul(&place(by[n]), &m);
            now = n;
        }
        let own = [
            moved(model.set("GeometricTranslation").unwrap_or([0.0; 3])),
            [2, 1, 0].iter().fold(SAME, |a, i| mul(&a, &turned([0, 1, 2].map(|k| (k == *i) as u8 as f64), model.set("GeometricRotation").unwrap_or([0.0; 3])[*i]))),
            stretched(model.set("GeometricScaling").unwrap_or([1.0; 3])),
        ];
        let m = own.iter().fold(mul(&stand, &m), |a, b| mul(&a, b));
        let stuff: Vec<usize> = under(id)
            .iter()
            .filter(|c| by.get(&c.0).is_some_and(|n| n.name == "Material"))
            .map(|c| *made.entry(c.0.clone()).or_insert_with(|| material(by[&c.0], under(&c.0), &by, &under, beside, light, k)))
            .collect();
        for g in shapes {
            let (Some(at), Some(index)) = (g.list("Vertices"), g.list("PolygonVertexIndex")) else { continue };
            let points: Vec<V> = at.as_chunks::<3>().0.iter().map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]).collect();
            let up = Layer::of(g, "LayerElementNormal", "Normals", "NormalsIndex");
            let uvs = Layer::of(g, "LayerElementUV", "UV", "UVIndex");
            let of = Layer::of(g, "LayerElementMaterial", "Materials", "-");
            let (mut all, mut face, mut faces) = (vec![], vec![], 0);
            for (corner, i) in index.iter().enumerate() {
                let last = *i < 0.0;
                let p = if last { -*i - 1.0 } else { *i } as usize;
                let normal = up.as_ref().and_then(|l| l.values.get(l.at(corner, p, faces).checked_mul(3)?..)?.get(..3)).map(|n| [n[0] as f32, n[1] as f32, n[2] as f32]);
                let uv = uvs.as_ref().and_then(|l| l.values.get(l.at(corner, p, faces).checked_mul(2)?..)?.get(..2)).map_or([0.0; 2], |u| [u[0] as f32, 1.0 - u[1] as f32]);
                face.push(Point { at: p, normal, uv, color: None });
                if last {
                    let s = of.as_ref().and_then(|l| l.values.get(if l.how == "AllSame" { 0 } else { faces })).and_then(|n| stuff.get(*n as usize)).or(stuff.first()).copied().unwrap_or(plain);
                    if let Some(places) = face.iter().map(|p| points.get(p.at).copied()).collect::<Option<Vec<V>>>() {
                        all.extend(cut(&places).into_iter().map(|t| (t.map(|i| face[i]), s)));
                    }
                    face.clear();
                    faces += 1;
                }
                if all.len() > MOST {
                    return None;
                }
            }
            k.mesh(&points, &m, &all);
        }
    }
    Some(())
}
fn material<'a>(m: &Node, parts: &[(String, String)], by: &HashMap<String, &Node>, under: &dyn Fn(&str) -> &'a Vec<(String, String)>, beside: Beside, light: bool, k: &mut Kit) -> usize {
    let c = m.set("DiffuseColor").or(m.set("Diffuse")).unwrap_or([0.8; 3]);
    let part = m.set("DiffuseFactor").map_or(1.0, |f| f[0]);
    let clear = m.set("Opacity").map(|o| o[0]).filter(|o| *o > 0.0).unwrap_or_else(|| {
        // Some write 1 here for what is not clear at all.
        let t = m.set("TransparencyFactor").map_or(0.0, |t| t[0]) * m.set("TransparentColor").map_or(0.0, |t| t[0]);
        if t < 0.999 {
            1.0 - t
        } else {
            1.0
        }
    });
    let file = |t: &Node, id: &str| {
        let inner = under(id).iter().filter_map(|c| by.get(&c.0)).filter(|v| v.name == "Video").find_map(|v| match v.kid("Content")?.props.first()? {
            Prop::Raw(b) if !b.is_empty() => Some(b.clone()),
            _ => None,
        });
        inner.or_else(|| [t.word("RelativeFilename"), t.word("FileName")].iter().filter(|n| !n.is_empty()).find_map(|n| beside(n)))
    };
    let seen = |how: &str| {
        let h = how.to_lowercase().replace('_', "");
        h == "diffusecolor" || h.ends_with("basecolor") || h.ends_with("basecolormap")
    };
    let picture = parts.iter().filter(|c| seen(&c.1)).find_map(|c| file(by.get(&c.0).filter(|t| t.name == "Texture")?, &c.0));
    let picture = k.picture(picture);
    let base = if picture.is_some() { [1.0; 3] } else { c.map(|v| if light { gltf::shown(v * part) } else { v * part }) };
    k.add(Stuff { color: color([base[0], base[1], base[2], clear]), picture, holes: parts.iter().any(|c| c.1 == "TransparentColor" || c.1 == "TransparencyFactor") })
}
