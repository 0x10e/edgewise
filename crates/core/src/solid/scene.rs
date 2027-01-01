//! Scenes of older programs: 3DS and Collada.
use super::*;
use crate::papers::{parse, Node};
use std::collections::HashMap;

/// 3DS: pieces within pieces, each with its kind and its length.
pub fn studio(b: &[u8], beside: Beside, k: &mut Kit) -> Option<()> {
    fn pieces(mut b: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
        std::iter::from_fn(move || {
            let kind = u16::from_le_bytes(b.get(..2)?.try_into().ok()?);
            let long = u32::from_le_bytes(b.get(2..6)?.try_into().ok()?) as usize;
            let own = b.get(6..long)?;
            b = &b[long..];
            Some((kind, own))
        })
    }
    fn find(b: &[u8], kind: u16) -> Option<&[u8]> {
        pieces(b).find(|p| p.0 == kind).map(|p| p.1)
    }
    /// A name, and what comes after it.
    fn name(b: &[u8]) -> (String, &[u8]) {
        let n = b.iter().position(|c| *c == 0).unwrap_or(b.len());
        (String::from_utf8_lossy(&b[..n]).into(), b.get(n + 1..).unwrap_or(&[]))
    }
    let word = |b: &[u8], at: usize| b.get(at..at + 2).map(|w| u16::from_le_bytes([w[0], w[1]]) as usize);
    let float = |b: &[u8], at: usize| b.get(at..at + 4).map(|w| f32::from_le_bytes([w[0], w[1], w[2], w[3]]));
    let all = find(find(b, 0x4d4d).or((b.len() > 6).then(|| &b[6..]))?, 0x3d3d)?;
    let mut named = HashMap::new();
    for (_, m) in pieces(all).filter(|p| p.0 == 0xafff) {
        let mut s = Stuff::default();
        let n = find(m, 0xa000).map(|n| name(n).0).unwrap_or_default();
        if let Some(c) = find(m, 0xa020) {
            if let Some([r, g, b, ..]) = find(c, 0x0011) {
                s.color = [*r, *g, *b, 255];
            } else if let Some(f) = find(c, 0x0010) {
                s.color = color([float(f, 0)? as f64, float(f, 4)? as f64, float(f, 8)? as f64, 1.0]);
            }
        }
        if let Some(f) = find(m, 0xa200).and_then(|t| find(t, 0xa300)) {
            s.picture = k.picture(beside(&name(f).0));
            if s.picture.is_some() {
                s.color = [255; 4];
            }
        }
        named.insert(n, k.add(s));
    }
    let plain = k.add(Stuff::default());
    for (_, o) in pieces(all).filter(|p| p.0 == 0x4000) {
        let Some(m) = find(name(o).1, 0x4100) else { continue };
        let (Some(v), Some(f)) = (find(m, 0x4110), find(m, 0x4120)) else { continue };
        let points: Vec<V> = (0..word(v, 0)?).map_while(|i| Some([float(v, 2 + i * 12)?, float(v, 6 + i * 12)?, float(v, 10 + i * 12)?])).collect();
        let uv = find(m, 0x4140);
        let uv = |i: usize| uv.and_then(|u| Some([float(u, 2 + i * 8)?, 1.0 - float(u, 6 + i * 8)?])).unwrap_or_default();
        let count = word(f, 0)?;
        let mut tris: Vec<([Point; 3], usize)> =
            (0..count).map_while(|i| Some(([word(f, 2 + i * 8)?, word(f, 4 + i * 8)?, word(f, 6 + i * 8)?].map(|p| Point { at: p, uv: uv(p), ..Default::default() }), plain))).collect();
        for (_, g) in pieces(f.get(2 + count * 8..).unwrap_or(&[])).filter(|p| p.0 == 0x4130) {
            let (n, rest) = name(g);
            let Some(s) = named.get(&n) else { continue };
            for i in 0..word(rest, 0).unwrap_or(0) {
                if let Some(t) = word(rest, 2 + i * 2).and_then(|t| tris.get_mut(t)) {
                    t.1 = *s;
                }
            }
        }
        k.mesh(&points, &UPRIGHT, &tris);
    }
    Some(())
}

/// The number written in an element, or the numbers.
fn nums(n: &Node) -> Vec<f64> {
    numbers(&n.text).collect()
}
struct Scene<'a> {
    by: HashMap<&'a str, &'a Node>,
    stuff: HashMap<&'a str, usize>,
    plain: usize,
}
pub fn collada(b: &[u8], beside: Beside, k: &mut Kit) -> Option<()> {
    let top = parse(&String::from_utf8_lossy(b))?;
    let mut by = HashMap::new();
    let mut todo = vec![&top];
    while let Some(n) = todo.pop() {
        if !n.attr("id").is_empty() {
            by.insert(n.attr("id"), n);
        }
        todo.extend(&n.kids);
    }
    let to = |u: &str| by.get(u.trim_start_matches('#')).copied();
    let mut stuff = HashMap::new();
    for m in top.kid("library_materials").iter().flat_map(|l| l.all("material")) {
        let Some(e) = m.kid("instance_effect").and_then(|e| to(e.attr("url"))) else { continue };
        let mut s = Stuff::default();
        if let Some(d) = e.find("diffuse") {
            if let Some([r, g, b, ..]) = d.kid("color").map(nums).as_deref() {
                s.color = color([*r, *g, *b, 1.0]);
            }
            if let Some(t) = d.kid("texture") {
                // By way of two more names, or the picture itself.
                let param = |sid: &str| e.find("profile_COMMON")?.all("newparam").find(|p| p.attr("sid") == sid);
                let image = param(t.attr("texture")).and_then(|p| p.find("source")).and_then(|s| param(&s.text)).and_then(|p| p.find("init_from")).map_or(t.attr("texture"), |i| &i.text);
                let file = to(image.trim()).and_then(|i| i.find("init_from")).map(|i| i.find("ref").unwrap_or(i).text.trim().replace("%20", " "));
                s.picture = k.picture(file.and_then(|f| beside(f.trim_start_matches("file:///").trim_start_matches("./"))));
                if s.picture.is_some() {
                    s.color = [255; 4];
                }
            }
        }
        stuff.insert(m.attr("id"), k.add(s));
    }
    let plain = k.add(Stuff::default());
    let s = Scene { by, stuff, plain };
    let stand = match top.at("asset/up_axis").map(|u| u.text.trim()) {
        Some("Z_UP") => UPRIGHT,
        Some("X_UP") => turned([0.0, 0.0, 1.0], 90.0),
        _ => SAME,
    };
    let start = top.at("scene/instance_visual_scene").and_then(|i| s.to(i.attr("url"))).or(top.at("library_visual_scenes/visual_scene"));
    match start {
        Some(v) => v.all("node").for_each(|n| s.node(n, &stand, k, 0)),
        None => top.kid("library_geometries")?.all("geometry").for_each(|g| s.shape(g, &stand, None, k)),
    }
    Some(())
}
impl Scene<'_> {
    fn to(&self, u: &str) -> Option<&Node> {
        self.by.get(u.trim_start_matches('#')).copied()
    }
    fn node(&self, n: &Node, up: &M, k: &mut Kit, deep: usize) {
        if deep > 100 || k.full {
            return;
        }
        let mut m = *up;
        for t in &n.kids {
            let v = nums(t);
            let own = match (t.name.as_str(), &v[..]) {
                ("matrix", v) if v.len() == 16 => std::array::from_fn(|i| std::array::from_fn(|k| v[i * 4 + k])),
                ("translate", [x, y, z]) => moved([*x, *y, *z]),
                ("rotate", [x, y, z, a]) => turned([*x, *y, *z], *a),
                ("scale", [x, y, z]) => stretched([*x, *y, *z]),
                _ => continue,
            };
            m = mul(&m, &own);
        }
        for t in &n.kids {
            match t.name.as_str() {
                "node" => self.node(t, &m, k, deep + 1),
                "instance_node" => {
                    if let Some(n) = self.to(t.attr("url")) {
                        self.node(n, &m, k, deep + 1);
                    }
                }
                "instance_geometry" => {
                    if let Some(g) = self.to(t.attr("url")) {
                        self.shape(g, &m, Some(t), k);
                    }
                }
                "instance_controller" => {
                    let Some(skin) = self.to(t.attr("url")).and_then(|c| c.kid("skin")) else { continue };
                    let own = skin.kid("bind_shape_matrix").map(nums).filter(|v| v.len() == 16).map_or(SAME, |v| std::array::from_fn(|i| std::array::from_fn(|k| v[i * 4 + k])));
                    if let Some(g) = self.to(skin.attr("source")) {
                        self.shape(g, &mul(&m, &own), Some(t), k);
                    }
                }
                _ => {}
            }
        }
    }
    /// The numbers of a source, and how many belong together.
    fn source(&self, u: &str) -> Option<(Vec<f64>, usize)> {
        let s = self.to(u)?;
        let n = s.at("technique_common/accessor").and_then(|a| a.num("stride")).map_or(3, |v| v as usize).max(1);
        Some((nums(s.kid("float_array")?), n))
    }
    fn shape(&self, g: &Node, m: &M, by: Option<&Node>, k: &mut Kit) {
        let Some(mesh) = g.kid("mesh") else { return };
        let bound = |sign: &str| {
            let to = by.and_then(|i| i.find("technique_common")).and_then(|t| t.all("instance_material").find(|m| m.attr("symbol") == sign)).map_or(sign, |m| m.attr("target"));
            self.stuff.get(to.trim_start_matches('#')).copied().unwrap_or(self.plain)
        };
        for p in mesh.kids.iter().filter(|p| matches!(p.name.as_str(), "triangles" | "polylist" | "polygons")) {
            let (mut at, mut up, mut uvs, mut step) = (None, None, None, 1);
            for i in p.all("input") {
                let off = i.num("offset").unwrap_or(0.0) as usize;
                step = step.max(off + 1);
                let s = i.attr("source");
                match i.attr("semantic") {
                    "VERTEX" => {
                        for v in self.to(s).iter().flat_map(|v| v.all("input")) {
                            match v.attr("semantic") {
                                "POSITION" => at = self.source(v.attr("source")).map(|s| (s, off)),
                                "NORMAL" => up = self.source(v.attr("source")).map(|s| (s, off)),
                                _ => {}
                            }
                        }
                    }
                    "NORMAL" => up = self.source(s).map(|s| (s, off)),
                    "TEXCOORD" if uvs.is_none() => uvs = self.source(s).map(|s| (s, off)),
                    _ => {}
                }
            }
            let Some(((at, n), off)) = at else { continue };
            let points: Vec<V> = at.chunks_exact(n.max(3)).map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]).collect();
            let index: Vec<usize> = p.all("p").flat_map(nums).map(|v| v.max(0.0) as usize).collect();
            let counts: Vec<usize> = match p.name.as_str() {
                "polylist" => p.kid("vcount").map(nums).unwrap_or_default().iter().map(|v| *v as usize).collect(),
                "polygons" => p.all("p").map(|p| numbers(&p.text).count() / step).collect(),
                _ => vec![3; index.len() / step / 3],
            };
            let s = bound(p.attr("material"));
            let (mut all, mut from) = (vec![], 0);
            for c in counts {
                let Some(list) = index.get(from * step..(from + c) * step) else { break };
                from += c;
                let of = |l: &Option<((Vec<f64>, usize), usize)>, i: usize, k: usize| l.as_ref().and_then(|((v, n), off)| v.get(list[i * step + off].checked_mul(*n)? + k).map(|v| *v as f32));
                let face: Vec<Point> = (0..c)
                    .map(|i| Point {
                        at: list[i * step + off],
                        normal: of(&up, i, 2).map(|z| [of(&up, i, 0).unwrap_or(0.0), of(&up, i, 1).unwrap_or(0.0), z]),
                        uv: [of(&uvs, i, 0).unwrap_or(0.0), 1.0 - of(&uvs, i, 1).unwrap_or(0.0)],
                        color: None,
                    })
                    .collect();
                if let Some(places) = face.iter().map(|p| points.get(p.at).copied()).collect::<Option<Vec<V>>>() {
                    all.extend(cut(&places).into_iter().map(|t| (t.map(|i| face[i]), s)));
                }
                if all.len() > MOST {
                    k.full = true;
                    return;
                }
            }
            k.mesh(&points, m, &all);
        }
    }
}
