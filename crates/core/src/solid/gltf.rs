//! glTF, in one piece or with its files beside it.
use super::*;
use serde_json::Value;

struct File<'a> {
    top: Value,
    /// What comes behind the description.
    own: &'a [u8],
    data: Vec<Option<Vec<u8>>>,
}
fn n(v: &Value, k: &str) -> Option<usize> {
    v[k].as_u64().map(|v| v as usize)
}
fn list(v: &Value, k: &str) -> Option<Vec<f64>> {
    v[k].as_array().map(|a| a.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect())
}
impl File<'_> {
    fn view(&self, i: usize) -> Option<(&[u8], usize)> {
        let v = &self.top["bufferViews"][i];
        let b = n(v, "buffer")?;
        let all: &[u8] = self.data.get(b)?.as_deref().unwrap_or(self.own);
        let from = n(v, "byteOffset").unwrap_or(0);
        Some((all.get(from..from.checked_add(n(v, "byteLength")?)?)?, n(v, "byteStride").unwrap_or(0)))
    }
    /// Numbers, so many together.
    fn read(&self, i: usize) -> Option<(usize, Vec<f32>)> {
        let a = &self.top["accessors"][i];
        let (count, kind) = (n(a, "count")?, n(a, "componentType")?);
        let size = match kind {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            _ => 4,
        };
        let many = match a["type"].as_str()? {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "MAT4" => 16,
            _ => 4,
        };
        if count > MOST * 3 {
            return None;
        }
        let Some(view) = n(a, "bufferView") else { return Some((many, vec![0.0; count * many])) };
        let (b, step) = self.view(view)?;
        let (from, step) = (n(a, "byteOffset").unwrap_or(0), if step == 0 { size * many } else { step });
        let whole = a["normalized"].as_bool() == Some(true);
        let mut out = Vec::with_capacity(count * many);
        for i in 0..count {
            let r = b.get(from + i * step..from + i * step + size * many)?;
            for c in r.chunks_exact(size) {
                let (v, most) = match kind {
                    5120 => (c[0] as i8 as f32, 127.0),
                    5121 => (c[0] as f32, 255.0),
                    5122 => (i16::from_le_bytes([c[0], c[1]]) as f32, 32767.0),
                    5123 => (u16::from_le_bytes([c[0], c[1]]) as f32, 65535.0),
                    // Up to 16 million of these are exact, and there are never more.
                    5125 => (u32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f32, 1.0),
                    _ => (f32::from_le_bytes([c[0], c[1], c[2], c[3]]), 1.0),
                };
                out.push(if whole { (v / most).max(-1.0) } else { v });
            }
        }
        Some((many, out))
    }
}
/// What a program for light means by a colour, as screens show it.
pub fn shown(v: f64) -> f64 {
    if v <= 0.0031308 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}
fn place(v: &Value) -> M {
    if let Some(m) = list(v, "matrix").filter(|m| m.len() == 16) {
        return std::array::from_fn(|i| std::array::from_fn(|k| m[k * 4 + i]));
    }
    let three = |k: &str, or: f64| list(v, k).filter(|l| l.len() == 3).map_or([or; 3], |l| [l[0], l[1], l[2]]);
    let q = list(v, "rotation").filter(|q| q.len() == 4).unwrap_or(vec![0.0, 0.0, 0.0, 1.0]);
    let turn = turned([q[0], q[1], q[2]], 2.0 * (q[0] * q[0] + q[1] * q[1] + q[2] * q[2]).sqrt().atan2(q[3]).to_degrees());
    mul(&mul(&moved(three("translation", 0.0)), &turn), &stretched(three("scale", 1.0)))
}
fn packed(uri: &str, beside: Beside) -> Option<Vec<u8>> {
    match uri.strip_prefix("data:") {
        Some(d) => letters(d.split_once(";base64,")?.1),
        None => beside(&uri.replace("%20", " ")),
    }
}
/// Bytes written as letters.
pub fn letters(s: &str) -> Option<Vec<u8>> {
    let (mut out, mut all, mut have) = (Vec::with_capacity(s.len() * 3 / 4), 0u32, 0);
    for c in s.bytes().filter(|c| !matches!(c, b'=' | b'\n' | b'\r')) {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        (all, have) = (all << 6 | v as u32, have + 6);
        if have >= 8 {
            have -= 8;
            out.push((all >> have) as u8);
        }
    }
    Some(out)
}

pub fn read(b: &[u8], beside: Beside, k: &mut Kit) -> Option<()> {
    let word = |at: usize| b.get(at..at + 4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]) as usize);
    let (top, own) = if b.starts_with(b"glTF") {
        let long = word(12)?;
        let own = word(20 + long).and_then(|n| b.get(28 + long..28 + long + n)).unwrap_or(&[]);
        (b.get(20..20 + long)?, own)
    } else {
        (b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(b), &[][..])
    };
    let top: Value = serde_json::from_slice(top).ok()?;
    let data = top["buffers"].as_array()?.iter().map(|b| b["uri"].as_str().and_then(|u| packed(u, beside))).collect();
    let f = File { top, own, data };
    let none = vec![];
    let all = |k: &str| f.top[k].as_array().unwrap_or(&none);

    let mut stuff = vec![];
    for m in all("materials") {
        let old = &m["extensions"]["KHR_materials_pbrSpecularGlossiness"];
        let (pbr, c, t) = if old.is_object() { (old, "diffuseFactor", "diffuseTexture") } else { (&m["pbrMetallicRoughness"], "baseColorFactor", "baseColorTexture") };
        let c = list(pbr, c).filter(|c| c.len() == 4).unwrap_or(vec![1.0; 4]);
        let picture = n(&pbr[t], "index").and_then(|i| {
            let t = &f.top["textures"][i];
            let i = &f.top["images"][n(t, "source").or(n(&t["extensions"]["EXT_texture_webp"], "source"))?];
            match n(i, "bufferView") {
                Some(v) => f.view(v).map(|v| v.0.to_vec()),
                None => packed(i["uri"].as_str()?, beside),
            }
        });
        let (mode, picture) = (m["alphaMode"].as_str().unwrap_or("OPAQUE"), k.picture(picture));
        let a = if mode == "BLEND" { c[3] } else { 1.0 };
        let mut own = color([shown(c[0]), shown(c[1]), shown(c[2]), a]);
        if picture.is_none() && own[..3] == [255; 3] && a == 1.0 {
            own = PLAIN;
        }
        stuff.push(k.add(Stuff { color: own, picture, holes: mode != "OPAQUE" }));
    }
    let plain = k.add(Stuff::default());

    // Where everything is, from the top of the scene down.
    let nodes = all("nodes");
    let mut at: Vec<Option<M>> = vec![None; nodes.len()];
    let scene = &f.top["scenes"][n(&f.top, "scene").unwrap_or(0)];
    let mut todo: Vec<(usize, M)> = list(scene, "nodes").map_or_else(|| (0..nodes.len()).collect(), |l| l.iter().map(|v| *v as usize).collect::<Vec<_>>()).into_iter().map(|i| (i, SAME)).collect();
    while let Some((i, up)) = todo.pop() {
        let Some(node) = nodes.get(i).filter(|_| at[i].is_none()) else { continue };
        let m = mul(&up, &place(node));
        at[i] = Some(m);
        todo.extend(list(node, "children").iter().flatten().map(|c| (*c as usize, m)));
    }
    for (node, m) in nodes.iter().zip(&at) {
        let (Some(m), Some(mesh)) = (m, n(node, "mesh")) else { continue };
        // Figures stand the way their bones do.
        let bones: Option<Vec<M>> = n(node, "skin").and_then(|s| {
            let s = &f.top["skins"][s];
            let back = n(s, "inverseBindMatrices").and_then(|i| f.read(i)).map(|b| b.1);
            let own = |i: usize| back.as_ref().and_then(|b| b.get(i * 16..i * 16 + 16)).map_or(SAME, |b| std::array::from_fn(|r| std::array::from_fn(|c| b[c * 4 + r] as f64)));
            Some(list(s, "joints")?.iter().enumerate().map(|(i, j)| at.get(*j as usize).copied().flatten().map_or(SAME, |m| mul(&m, &own(i)))).collect())
        });
        for p in f.top["meshes"][mesh]["primitives"].as_array().unwrap_or(&none) {
            let mode = n(p, "mode").unwrap_or(4);
            let a = &p["attributes"];
            let of = |k: &str| n(a, k).and_then(|i| f.read(i));
            let Some((3, points)) = of("POSITION") else { continue };
            if !(4..=6).contains(&mode) {
                continue;
            }
            let mut points: Vec<V> = points.as_chunks().0.to_vec();
            let mut up: Option<Vec<V>> = of("NORMAL").filter(|n| n.0 == 3).map(|n| n.1.as_chunks().0.to_vec());
            let (uvs, colors) = (of("TEXCOORD_0"), of("COLOR_0"));
            let mut m = *m;
            if let (Some(b), Some((4, j)), Some((4, w))) = (&bones, of("JOINTS_0"), of("WEIGHTS_0")) {
                m = SAME;
                for (i, (j, w)) in j.as_chunks::<4>().0.iter().zip(w.as_chunks::<4>().0).enumerate().take(points.len()) {
                    let all = w.iter().sum::<f32>().max(1e-6) as f64;
                    let mut own = [[0.0; 4]; 3];
                    for (j, w) in j.iter().zip(w) {
                        let b = b.get(*j as usize).unwrap_or(&SAME);
                        (0..12).for_each(|c| own[c / 4][c % 4] += b[c / 4][c % 4] * *w as f64 / all);
                    }
                    points[i] = put(&own, points[i]);
                    if let Some(n) = up.as_mut().and_then(|u| u.get_mut(i)) {
                        *n = put(&normals(&own), *n);
                    }
                }
            }
            let index: Vec<usize> = match n(p, "indices") {
                Some(i) => match f.read(i) {
                    Some(r) => r.1.iter().map(|v| *v as usize).collect(),
                    None => continue,
                },
                None => (0..points.len()).collect(),
            };
            let s = n(p, "material").and_then(|i| stuff.get(i)).copied().unwrap_or(plain);
            let point = |i: usize| Point {
                at: i,
                normal: up.as_ref().and_then(|u| u.get(i)).copied(),
                uv: uvs.as_ref().and_then(|(n, u)| Some([*u.get(i * n)?, *u.get(i * n + 1)?])).unwrap_or_default(),
                color: colors.as_ref().and_then(|(n, c)| c.get(i * n..i * n + 3)).map(|c| color([shown(c[0] as f64), shown(c[1] as f64), shown(c[2] as f64), 1.0])),
            };
            let tris: Vec<[usize; 3]> = match mode {
                4 => index.as_chunks::<3>().0.to_vec(),
                5 => index.windows(3).enumerate().map(|(i, t)| if i % 2 == 0 { [t[0], t[1], t[2]] } else { [t[1], t[0], t[2]] }).collect(),
                _ => index.windows(2).skip(1).map(|t| [index[0], t[0], t[1]]).collect(),
            };
            k.mesh(&points, &m, &tris.into_iter().map(|t| (t.map(point), s)).collect::<Vec<_>>());
            if k.full {
                return None;
            }
        }
    }
    Some(())
}
