//! Files that hold little more than the triangles.
use super::*;
use std::collections::HashMap;

#[allow(clippy::type_complexity)]
pub fn obj(b: &[u8], beside: Beside, k: &mut Kit) -> Option<()> {
    let s = String::from_utf8_lossy(b);
    let (mut at, mut uvs, mut normals, mut colors): (Vec<V>, Vec<[f32; 2]>, Vec<V>, Vec<Option<[u8; 4]>>) = Default::default();
    let mut all = vec![];
    let mut named: HashMap<String, usize> = HashMap::new();
    let mut now = k.add(Stuff::default());
    let three = |r: &str| {
        let mut n = numbers(r).map(|v| v as f32);
        [n.next().unwrap_or(0.0), n.next().unwrap_or(0.0), n.next().unwrap_or(0.0)]
    };
    for line in s.lines() {
        let line = line.trim();
        let Some((word, rest)) = line.split_once(char::is_whitespace) else { continue };
        match word {
            "v" => {
                at.push(three(rest));
                let n: Vec<f64> = numbers(rest).skip(3).take(4).collect();
                colors.push((n.len() == 3).then(|| color(if n.iter().any(|v| *v > 1.0) { [n[0] / 255.0, n[1] / 255.0, n[2] / 255.0, 1.0] } else { [n[0], n[1], n[2], 1.0] })));
            }
            "vt" => {
                let [u, v, _] = three(rest);
                uvs.push([u, 1.0 - v]);
            }
            "vn" => normals.push(three(rest)),
            "f" => {
                // From 1 on, or backwards from the last one.
                let place =
                    |s: Option<&str>, n: usize| s?.parse::<i64>().ok().and_then(|i| if i < 0 { n.checked_sub(i.unsigned_abs() as usize) } else { (i as usize).checked_sub(1) }).filter(|i| *i < n);
                let face: Option<Vec<Point>> = rest
                    .split_whitespace()
                    .map(|c| {
                        let mut c = c.split('/');
                        let p = place(c.next(), at.len())?;
                        let uv = place(c.next(), uvs.len()).map_or([0.0; 2], |i| uvs[i]);
                        Some(Point { at: p, uv, normal: place(c.next(), normals.len()).map(|i| normals[i]), color: colors[p] })
                    })
                    .collect();
                if let Some(f) = face {
                    let places: Vec<V> = f.iter().map(|p| at[p.at]).collect();
                    all.extend(cut(&places).into_iter().map(|t| (t.map(|i| f[i]), now)));
                }
                if all.len() > MOST {
                    return None;
                }
            }
            "usemtl" => now = named.get(rest.trim()).copied().unwrap_or(0),
            "mtllib" => {
                if let Some(m) = beside(rest.trim()) {
                    materials(&String::from_utf8_lossy(&m), beside, k, &mut named);
                }
            }
            _ => {}
        }
    }
    k.mesh(&at, &SAME, &all);
    Some(())
}
fn materials(s: &str, beside: Beside, k: &mut Kit, named: &mut HashMap<String, usize>) {
    let mut now: Option<(String, Stuff)> = None;
    // Blender writes down how much light there is, others what a screen shows.
    let light = s.starts_with("# Blender");
    let mut keep = |k: &mut Kit, m: Option<(String, Stuff)>| {
        if let Some((n, s)) = m {
            named.insert(n, k.add(s));
        }
    };
    for line in s.lines() {
        let Some((word, rest)) = line.trim().split_once(char::is_whitespace) else { continue };
        let rest = rest.trim();
        if word == "newmtl" {
            keep(k, now.replace((rest.into(), Stuff::default())));
            continue;
        }
        let Some((_, m)) = &mut now else { continue };
        match word {
            "Kd" if m.picture.is_none() => {
                let n: Vec<f64> = numbers(rest).map(|v| if light { gltf::shown(v) } else { v }).collect();
                if let [r, g, b, ..] = n[..] {
                    m.color = [color([r, g, b, 1.0])[0], color([r, g, b, 1.0])[1], color([r, g, b, 1.0])[2], m.color[3]];
                }
            }
            "d" | "Tr" => {
                let v = numbers(rest).last().unwrap_or(1.0);
                let v = if word == "Tr" { 1.0 - v } else { v };
                // Many programs write 0 for a picture that says it.
                m.color[3] = if v > 0.0 { color([v; 4])[0] } else { 255 };
            }
            "map_Kd" => {
                // Before the name there can be settings.
                let name = if rest.starts_with('-') { rest.rsplit(char::is_whitespace).next().unwrap_or("") } else { rest };
                m.picture = k.picture(beside(name));
                if m.picture.is_some() {
                    m.color = [255, 255, 255, m.color[3]];
                }
            }
            "map_d" => m.holes = true,
            _ => {}
        }
    }
    keep(k, now);
}

fn float(b: &[u8], at: usize) -> Option<f32> {
    Some(f32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}
pub fn stl(b: &[u8], k: &mut Kit) -> Option<()> {
    let s = k.add(Stuff::default());
    let mut known: HashMap<[u32; 3], usize> = HashMap::new();
    let (mut at, mut all) = (vec![], vec![]);
    // Every triangle brings its own points, but where they meet they are the same.
    let mut point = |p: V, at: &mut Vec<V>| {
        *known.entry(p.map(|v| (v + 0.0).to_bits())).or_insert_with(|| {
            at.push(p);
            at.len() - 1
        })
    };
    let count = b.get(80..84).map_or(0, |n| u32::from_le_bytes([n[0], n[1], n[2], n[3]]) as usize);
    // Some of these begin with the word that stands for the other kind, so the size decides.
    if count > 0 && count.checked_mul(50).is_some_and(|n| n + 84 <= b.len()) && (b.len() < count * 50 + 84 + 4096 || !b.starts_with(b"solid")) {
        if count > MOST {
            return None;
        }
        for t in b[84..].as_chunks::<50>().0.iter().take(count) {
            let p = |i: usize| Some([float(t, 12 + i * 12)?, float(t, 16 + i * 12)?, float(t, 20 + i * 12)?]);
            all.push(([p(0)?, p(1)?, p(2)?].map(|p| Point { at: point(p, &mut at), ..Default::default() }), s));
        }
    } else {
        let text = String::from_utf8_lossy(b);
        let mut now = vec![];
        for l in text.lines() {
            if let Some(r) = l.trim().strip_prefix("vertex") {
                let n: Vec<f64> = numbers(r).collect();
                if let [x, y, z] = n[..] {
                    now.push(Point { at: point([x as f32, y as f32, z as f32], &mut at), ..Default::default() });
                }
                if let [a, b, c] = now[..] {
                    all.push(([a, b, c], s));
                    now.clear();
                }
                if all.len() > MOST {
                    return None;
                }
            }
        }
    }
    k.mesh(&at, &UPRIGHT, &all);
    Some(())
}

/// A file that says itself how it is laid out.
#[allow(clippy::type_complexity)]
pub fn ply(b: &[u8], k: &mut Kit) -> Option<()> {
    let end = b.windows(10).take(1 << 16).position(|w| w == b"end_header")?;
    let head = String::from_utf8_lossy(&b[..end]);
    let mut from = end + 10;
    from += if b.get(from) == Some(&b'\r') { 2 } else { 1 };
    enum Kind {
        One(u8),
        Many(u8, u8),
    }
    let size = |s: &str| match s {
        "char" | "int8" => b'b',
        "uchar" | "uint8" => b'B',
        "short" | "int16" => b'h',
        "ushort" | "uint16" => b'H',
        "int" | "int32" => b'i',
        "uint" | "uint32" => b'I',
        "double" | "float64" => b'd',
        _ => b'f',
    };
    let (mut form, mut parts): (&str, Vec<(String, usize, Vec<(String, Kind)>)>) = ("", vec![]);
    for l in head.lines() {
        let w: Vec<&str> = l.split_whitespace().collect();
        match w[..] {
            ["format", f, ..] => {
                form = if f == "ascii" {
                    "a"
                } else if f.contains("big") {
                    "b"
                } else {
                    "l"
                }
            }
            ["element", n, c, ..] => parts.push((n.into(), c.parse().ok()?, vec![])),
            ["property", "list", c, t, n] => parts.last_mut()?.2.push((n.into(), Kind::Many(size(c), size(t)))),
            ["property", t, n] => parts.last_mut()?.2.push((n.into(), Kind::One(size(t)))),
            _ => {}
        }
    }
    let body = b.get(from..)?;
    let text = if form == "a" { String::from_utf8_lossy(body) } else { Default::default() };
    let mut words = text.split_ascii_whitespace();
    let mut i = 0;
    let mut next = |t: u8| -> Option<f64> {
        if form == "a" {
            return words.next()?.parse().ok();
        }
        let n = match t {
            b'b' | b'B' => 1,
            b'h' | b'H' => 2,
            b'd' => 8,
            _ => 4,
        };
        let mut r = [0; 8];
        r[..n].copy_from_slice(body.get(i..i + n)?);
        i += n;
        if form == "b" {
            r[..n].reverse();
        }
        Some(match t {
            b'b' => r[0] as i8 as f64,
            b'B' => r[0] as f64,
            b'h' => i16::from_le_bytes([r[0], r[1]]) as f64,
            b'H' => u16::from_le_bytes([r[0], r[1]]) as f64,
            b'i' => i32::from_le_bytes([r[0], r[1], r[2], r[3]]) as f64,
            b'I' => u32::from_le_bytes([r[0], r[1], r[2], r[3]]) as f64,
            b'd' => f64::from_le_bytes(r),
            _ => f32::from_le_bytes([r[0], r[1], r[2], r[3]]) as f64,
        })
    };
    // Nothing says what is up, and Blender leaves it as it has it.
    let stand = if head.contains("Created in Blender") { UPRIGHT } else { SAME };
    let s = k.add(Stuff::default());
    let (mut at, mut looks, mut all): (Vec<V>, Vec<(Option<V>, Option<[u8; 4]>)>, Vec<_>) = (vec![], vec![], vec![]);
    for (name, count, props) in &parts {
        for _ in 0..*count {
            let mut own = [None::<f64>; 9];
            for (n, kind) in props {
                match kind {
                    Kind::One(t) => {
                        let v = next(*t)?;
                        let c = if matches!(t, b'f' | b'd') { v * 255.0 } else { v };
                        match n.trim_start_matches("diffuse_") {
                            "x" => own[0] = Some(v),
                            "y" => own[1] = Some(v),
                            "z" => own[2] = Some(v),
                            "nx" => own[3] = Some(v),
                            "ny" => own[4] = Some(v),
                            "nz" => own[5] = Some(v),
                            "red" => own[6] = Some(c),
                            "green" => own[7] = Some(c),
                            "blue" => own[8] = Some(c),
                            _ => {}
                        }
                    }
                    Kind::Many(c, t) => {
                        let many = next(*c)?;
                        if !(0.0..1e6).contains(&many) {
                            return None;
                        }
                        let list: Vec<usize> = (0..many as usize).map(|_| next(*t).map(|v| v.max(0.0) as usize)).collect::<Option<_>>()?;
                        if name == "face" && n.starts_with("vert") && list.iter().all(|i| *i < at.len()) {
                            let places: Vec<V> = list.iter().map(|i| at[*i]).collect();
                            all.extend(cut(&places).into_iter().map(|t| {
                                let p = |i: usize| Point { at: list[i], normal: looks[list[i]].0, color: looks[list[i]].1, ..Default::default() };
                                (t.map(p), s)
                            }));
                            if all.len() > MOST {
                                return None;
                            }
                        }
                    }
                }
            }
            if name == "vertex" {
                let v = |i: usize| own[i].unwrap_or(0.0) as f32;
                at.push([v(0), v(1), v(2)]);
                looks.push((own[3].map(|_| [v(3), v(4), v(5)]), own[6].map(|_| [v(6) as u8, v(7) as u8, v(8) as u8, 255])));
            }
        }
    }
    k.mesh(&at, &stand, &all);
    Some(())
}

pub fn off(b: &[u8], k: &mut Kit) -> Option<()> {
    let s = String::from_utf8_lossy(b);
    let mut lines = s.lines().map(|l| l.split('#').next().unwrap_or("").trim()).filter(|l| !l.is_empty());
    let first = lines.next()?;
    let rest = first.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    let counts: Vec<f64> = numbers(if rest.trim().is_empty() { lines.next()? } else { rest }).collect();
    let (points, faces) = (*counts.first()? as usize, *counts.get(1)? as usize);
    let stuff = k.add(Stuff::default());
    let at: Vec<V> = lines
        .by_ref()
        .take(points)
        .map(|l| {
            let n: Vec<f32> = numbers(l).map(|v| v as f32).collect();
            [0, 1, 2].map(|i| n.get(i).copied().unwrap_or(0.0))
        })
        .collect();
    let mut all = vec![];
    for l in lines.take(faces) {
        let n: Vec<f64> = numbers(l).collect();
        let many = *n.first()? as usize;
        let Some(list) = n.get(1..1 + many) else { continue };
        let c = n.get(1 + many..4 + many).map(|c| color(if c.iter().any(|v| *v > 1.0) { [c[0] / 255.0, c[1] / 255.0, c[2] / 255.0, 1.0] } else { [c[0], c[1], c[2], 1.0] }));
        let Some(places) = list.iter().map(|i| at.get(*i as usize).copied()).collect::<Option<Vec<V>>>() else { continue };
        all.extend(cut(&places).into_iter().map(|t| (t.map(|i| Point { at: list[i] as usize, color: c, ..Default::default() }), stuff)));
        if all.len() > MOST {
            return None;
        }
    }
    k.mesh(&at, &SAME, &all);
    Some(())
}
