//! 3MF, what printers are given.
use super::*;
use crate::papers::Zip;
use std::collections::HashMap;
use std::io::Cursor;

#[derive(Default)]
struct Thing {
    points: Vec<V>,
    faces: Vec<([usize; 3], [u8; 4])>,
    /// Others it is put together from, and where they go.
    made: Vec<((String, String), M)>,
}
/// A value of an element, without reading all of it into a tree: there are millions of them.
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(i) = tag[from..].find(name) {
        let (at, end) = (from + i, from + i + name.len());
        from = end;
        if tag[..at].ends_with([' ', '\n', '\t', '\r', ':']) {
            if let Some(v) = tag[end..].strip_prefix("=\"") {
                return v.split('"').next();
            }
        }
    }
    None
}
fn place(s: Option<&str>) -> M {
    let v: Vec<f64> = s.map(|s| numbers(s).collect()).unwrap_or_default();
    if v.len() != 12 {
        SAME
    } else {
        std::array::from_fn(|i| std::array::from_fn(|k| v[k * 3 + i]))
    }
}
pub fn read(b: &[u8], k: &mut Kit) -> Option<()> {
    let mut z = Zip::open(Cursor::new(b))?;
    let names: Vec<String> = z.all.iter().map(|e| e.name.trim_start_matches('/').to_string()).filter(|n| n.to_lowercase().ends_with(".model")).collect();
    let mut all: HashMap<(String, String), Thing> = HashMap::new();
    let mut shown = vec![];
    for name in &names {
        let text = z.read(name)?;
        let text = String::from_utf8_lossy(&text);
        let mut groups: HashMap<String, Vec<[u8; 4]>> = HashMap::new();
        let (mut group, mut id) = (String::new(), None);
        let (mut own, mut now) = ((None, 0usize), Thing::default());
        let path = |t: &str| attr(t, "path").map_or(name.clone(), |p| p.trim_start_matches('/').into());
        for t in text.split('<').skip(1) {
            let t = t.split('>').next().unwrap_or("");
            let word = t.split([' ', '\n', '\r', '\t', '/']).find(|w| !w.is_empty()).unwrap_or("");
            let n = |a: &str| attr(t, a).and_then(|v| v.parse::<f64>().ok());
            match (t.starts_with('/'), word.rsplit(':').next().unwrap_or(word)) {
                (false, "basematerials" | "colorgroup") => group = attr(t, "id").unwrap_or("").into(),
                (false, "base" | "color") => {
                    let c = attr(t, "displaycolor").or(attr(t, "color")).and_then(|c| c.trim_start_matches('#').get(..6)).and_then(|c| u32::from_str_radix(c, 16).ok());
                    groups.entry(group.clone()).or_default().push(c.map_or(PLAIN, |c| [(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]));
                }
                (false, "object") => {
                    id = attr(t, "id").map(String::from);
                    own = (attr(t, "pid").map(String::from), n("pindex").unwrap_or(0.0) as usize);
                }
                (false, "vertex") => now.points.push([n("x")? as f32, n("y")? as f32, n("z")? as f32]),
                (false, "triangle") => {
                    let g = attr(t, "pid").map(String::from).or(own.0.clone());
                    let c = g.and_then(|g| groups.get(&g)?.get(n("p1").map_or(own.1, |p| p as usize)).copied()).unwrap_or(PLAIN);
                    now.faces.push(([n("v1")? as usize, n("v2")? as usize, n("v3")? as usize], c));
                    if now.faces.len() > MOST {
                        return None;
                    }
                }
                (false, "component") => now.made.push(((path(t), attr(t, "objectid")?.into()), place(attr(t, "transform")))),
                (true, "object") => {
                    if let Some(i) = id.take() {
                        all.insert((name.clone(), i), std::mem::take(&mut now));
                    }
                }
                (false, "item") => shown.push(((path(t), attr(t, "objectid")?.to_string()), place(attr(t, "transform")))),
                _ => {}
            }
        }
    }
    let plain = k.add(Stuff::default());
    let mut todo: Vec<_> = shown.into_iter().map(|(o, m)| (o, mul(&UPRIGHT, &m), 0)).collect();
    while let Some((o, m, deep)) = todo.pop() {
        let Some(t) = all.get(&o) else { continue };
        if deep < 20 && todo.len() < 10000 {
            todo.extend(t.made.iter().map(|(o, own)| (o.clone(), mul(&m, own), deep + 1)));
        }
        let tris: Vec<_> = t.faces.iter().map(|(f, c)| (f.map(|i| Point { at: i, color: Some(*c), ..Default::default() }), plain)).collect();
        k.mesh(&t.points, &m, &tris);
        if k.full {
            return None;
        }
    }
    Some(())
}
