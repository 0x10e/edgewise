//! Models in three dimensions, read into triangles with colours and pictures.
//!
//! Whatever a file looks like, this ends with the same thing: corners three by three, in a ball of radius 1 around the middle,
//! with y up. Files come from anywhere, so every place in them is checked before it is used.
mod fbx;
mod gltf;
mod mesh;
mod print;
mod scene;

/// Reads another file by the name this one has for it. Who calls decides which ones may be read.
pub type Beside<'a> = &'a dyn Fn(&str) -> Option<Vec<u8>>;
type V = [f32; 3];
/// Turn, stretch and move: three rows of four.
type M = [[f64; 4]; 3];
const SAME: M = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
/// The most triangles that are shown.
const MOST: usize = 2_500_000;
/// What nothing else is said about.
const PLAIN: [u8; 4] = [0xbd, 0xc2, 0xca, 255];

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Corner {
    pub at: V,
    /// Each part from -127 to 127.
    pub normal: [i8; 4],
    pub uv: [f32; 2],
    pub color: [u8; 4],
}
/// Triangles that are drawn together.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub from: u32,
    pub count: u32,
    pub picture: Option<usize>,
    /// What is clear in the picture is a hole.
    pub holes: bool,
    /// What is behind it can be seen through it.
    pub clear: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Solid {
    pub corners: Vec<Corner>,
    pub parts: Vec<Part>,
    /// As they are in their files.
    pub pictures: Vec<Vec<u8>>,
}

pub const ENDINGS: &str = " obj fbx glb gltf stl ply off 3mf dae 3ds ";

pub fn read(ending: &str, b: &[u8], beside: Beside) -> Option<Solid> {
    let mut k = Kit::default();
    match ending {
        "obj" => mesh::obj(b, beside, &mut k)?,
        "stl" => mesh::stl(b, &mut k)?,
        "ply" => mesh::ply(b, &mut k)?,
        "off" => mesh::off(b, &mut k)?,
        "3ds" => scene::studio(b, beside, &mut k)?,
        "dae" => scene::collada(b, beside, &mut k)?,
        "glb" | "gltf" => gltf::read(b, beside, &mut k)?,
        "fbx" => fbx::read(b, beside, &mut k)?,
        "3mf" => print::read(b, &mut k)?,
        _ => return None,
    }
    k.done()
}

/// A kind of picture that models often come with and Windows does not know: how wide and high it is, and its pixels.
pub fn tga(b: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let h = b.get(..18)?;
    let n = |i: usize| h[i] as usize | (h[i + 1] as usize) << 8;
    let (w, t, each) = (n(12), n(14), h[16] as usize / 8);
    let packed = match h[2] {
        2 | 3 => false,
        10 | 11 => true,
        _ => return None,
    };
    if h[1] != 0 || w == 0 || t == 0 || w > 16384 || t > 16384 || !matches!(each, 1 | 3 | 4) {
        return None;
    }
    let mut from = b.get(18 + h[0] as usize..)?;
    // So few bytes never make so many pixels.
    if from.len() < w * t * each / if packed { 128 } else { 1 } / each.max(1) {
        return None;
    }
    let pixel = |p: &[u8]| if each == 1 { [p[0], p[0], p[0], 255] } else { [p[0], p[1], p[2], if each == 4 { p[3] } else { 255 }] };
    let mut out: Vec<u8> = Vec::with_capacity(w * t * 4);
    while out.len() < w * t * 4 {
        let (run, same) = if packed {
            let (c, rest) = from.split_first()?;
            from = rest;
            ((*c & 127) as usize + 1, *c > 127)
        } else {
            (w * t, false)
        };
        let (own, rest) = from.split_at_checked(if same { each } else { run * each })?;
        from = rest;
        if same {
            (0..run).for_each(|_| out.extend(pixel(own)));
        } else {
            own.chunks_exact(each).for_each(|p| out.extend(pixel(p)));
        }
    }
    out.truncate(w * t * 4);
    // Most begin at the bottom.
    if h[17] & 32 == 0 {
        out = out.chunks_exact(w * 4).rev().flatten().copied().collect();
    }
    Some((w as u32, t as u32, out))
}

/// What a surface is made of.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stuff {
    color: [u8; 4],
    picture: Option<usize>,
    holes: bool,
}
impl Default for Stuff {
    fn default() -> Self {
        Stuff { color: PLAIN, picture: None, holes: false }
    }
}
#[derive(Clone, Copy, Debug, Default)]
struct Point {
    at: usize,
    normal: Option<V>,
    uv: [f32; 2],
    color: Option<[u8; 4]>,
}
/// Collects what is read.
#[derive(Default)]
struct Kit {
    stuff: Vec<Stuff>,
    pictures: Vec<Vec<u8>>,
    /// With the number of what it is made of.
    corners: Vec<(u32, [Corner; 3])>,
    /// More than can be shown.
    full: bool,
}
impl Kit {
    fn add(&mut self, s: Stuff) -> usize {
        self.stuff.iter().position(|o| *o == s).unwrap_or_else(|| {
            self.stuff.push(s);
            self.stuff.len() - 1
        })
    }
    fn picture(&mut self, b: Option<Vec<u8>>) -> Option<usize> {
        let b = b.filter(|b| !b.is_empty())?;
        Some(self.pictures.iter().position(|p| *p == b).unwrap_or_else(|| {
            self.pictures.push(b);
            self.pictures.len() - 1
        }))
    }
    /// Triangles between points, with the number of what each is made of. Where a file says nothing about how light falls on
    /// it, edges stay sharp and the rest is round.
    fn mesh(&mut self, points: &[V], m: &M, all: &[([Point; 3], usize)]) {
        if self.corners.len() + all.len() > MOST {
            self.full = true;
            return;
        }
        let at: Vec<V> = points.iter().map(|p| put(m, *p)).collect();
        // Seen in a mirror what was outside is inside.
        let flip = det(m) < 0.0;
        let good: Vec<&([Point; 3], usize)> = all.iter().filter(|t| t.0.iter().all(|p| at.get(p.at).is_some_and(|p| p.iter().all(|v| v.is_finite())))).collect();
        let faces: Vec<V> = good
            .iter()
            .map(|(t, _)| {
                let n = cross(sub(at[t[1].at], at[t[0].at]), sub(at[t[2].at], at[t[0].at]));
                if flip {
                    n.map(|v| -v)
                } else {
                    n
                }
            })
            .collect();
        // Which triangles meet at each point, one list after the other.
        let mut from = vec![0u32; at.len() + 1];
        good.iter().flat_map(|t| &t.0).for_each(|p| from[p.at + 1] += 1);
        (1..from.len()).for_each(|i| from[i] += from[i - 1]);
        let mut next = from.clone();
        let mut meet = vec![0u32; good.len() * 3];
        for (i, t) in good.iter().enumerate() {
            for p in &t.0 {
                meet[next[p.at] as usize] = i as u32;
                next[p.at] += 1;
            }
        }
        let units: Vec<V> = faces.iter().map(|f| unit(*f)).collect();
        let turn = normals(m);
        for (i, (t, s)) in good.iter().enumerate() {
            let own = self.stuff.get(*s).copied().unwrap_or_default();
            let corner = |p: &Point| {
                let said = p.normal.map(|n| unit(put(&turn, n))).filter(|n| dot(*n, *n) > 0.5);
                let n = said.unwrap_or_else(|| {
                    let all = &meet[from[p.at] as usize..from[p.at + 1] as usize];
                    if all.len() > 200 {
                        return units[i];
                    }
                    unit(all.iter().filter(|o| dot(units[**o as usize], units[i]) > 0.7).fold([0.0; 3], |n, o| sum(n, faces[*o as usize])))
                });
                let c = p.color.map_or(own.color, |c| std::array::from_fn(|i| (c[i] as u32 * if own == Stuff::default() { 255 } else { own.color[i] as u32 } / 255) as u8));
                let uv = p.uv.map(|v| if v.is_finite() { v } else { 0.0 });
                Corner { at: at[p.at], normal: [n[0], n[1], n[2], 0.0].map(|v| (v * 127.0) as i8), uv, color: c }
            };
            self.corners.push((*s as u32, [corner(&t[0]), corner(&t[1]), corner(&t[2])]));
        }
    }
    fn done(mut self) -> Option<Solid> {
        if self.full || self.corners.is_empty() {
            return None;
        }
        let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in self.corners.iter().flat_map(|c| &c.1) {
            for i in 0..3 {
                (low[i], high[i]) = (low[i].min(p.at[i]), high[i].max(p.at[i]));
            }
        }
        let middle: V = std::array::from_fn(|i| low[i] / 2.0 + high[i] / 2.0);
        let far = self.corners.iter().flat_map(|c| &c.1).map(|p| length(sub(p.at, middle))).fold(0.0, f32::max);
        if !far.is_finite() || far <= 0.0 {
            return None;
        }
        // What can be seen through comes last, so that the rest is there already.
        let clear = |s: u32| self.stuff.get(s as usize).is_some_and(|s| s.color[3] < 250);
        self.corners.sort_by_key(|c| (clear(c.0), c.0));
        let mut out = Solid { pictures: std::mem::take(&mut self.pictures), ..Default::default() };
        out.corners.reserve_exact(self.corners.len() * 3);
        let mut last = None;
        for (s, all) in &self.corners {
            if last != Some(*s) {
                let own = self.stuff.get(*s as usize).copied().unwrap_or_default();
                out.parts.push(Part { from: out.corners.len() as u32, count: 0, picture: own.picture, holes: own.holes, clear: clear(*s) });
                last = Some(*s);
            }
            out.corners.extend(all.iter().map(|c| Corner { at: sub(c.at, middle).map(|v| v / far), ..*c }));
            if let Some(p) = out.parts.last_mut() {
                p.count += 3;
            }
        }
        Some(out)
    }
}

fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}
fn sum(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] + b[i])
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn length(a: V) -> f32 {
    // Tiny and huge models would leave the range of the squares.
    let most = a.iter().fold(0f32, |m, v| m.max(v.abs()));
    if most == 0.0 {
        return 0.0;
    }
    let s = a.map(|v| v / most);
    dot(s, s).sqrt() * most
}
fn unit(a: V) -> V {
    let l = length(a);
    if l > 0.0 && l.is_finite() {
        a.map(|v| v / l)
    } else {
        [0.0; 3]
    }
}
fn put(m: &M, p: V) -> V {
    std::array::from_fn(|i| (m[i][0] * p[0] as f64 + m[i][1] * p[1] as f64 + m[i][2] * p[2] as f64 + m[i][3]) as f32)
}
/// First `b`, then `a`.
fn mul(a: &M, b: &M) -> M {
    std::array::from_fn(|i| std::array::from_fn(|k| (0..3).map(|n| a[i][n] * b[n][k]).sum::<f64>() + if k == 3 { a[i][3] } else { 0.0 }))
}
fn det(m: &M) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}
/// How what stands upright on a surface turns when the surface does.
fn normals(m: &M) -> M {
    let c = |a: usize, b: usize, x: usize, y: usize| m[a][x] * m[b][y] - m[a][y] * m[b][x];
    let s = if det(m) < 0.0 { -1.0 } else { 1.0 };
    [[c(1, 2, 1, 2) * s, c(1, 2, 2, 0) * s, c(1, 2, 0, 1) * s, 0.0], [c(2, 0, 1, 2) * s, c(2, 0, 2, 0) * s, c(2, 0, 0, 1) * s, 0.0], [c(0, 1, 1, 2) * s, c(0, 1, 2, 0) * s, c(0, 1, 0, 1) * s, 0.0]]
}
fn inverse(m: &M) -> Option<M> {
    let d = det(m);
    if d.abs() < 1e-30 || !d.is_finite() {
        return None;
    }
    let n = normals(m);
    let s = if d < 0.0 { -1.0 } else { 1.0 };
    let r: M = std::array::from_fn(|i| std::array::from_fn(|k| if k < 3 { n[k][i] * s / d } else { 0.0 }));
    Some(std::array::from_fn(|i| std::array::from_fn(|k| if k < 3 { r[i][k] } else { -(0..3).map(|n| r[i][n] * m[n][3]).sum::<f64>() })))
}
fn moved(t: [f64; 3]) -> M {
    std::array::from_fn(|i| std::array::from_fn(|k| if k == 3 { t[i] } else { (i == k) as u8 as f64 }))
}
fn stretched(s: [f64; 3]) -> M {
    std::array::from_fn(|i| std::array::from_fn(|k| if i == k { s[i] } else { 0.0 }))
}
/// Around an axis, by degrees.
fn turned(axis: [f64; 3], by: f64) -> M {
    let l = axis.iter().map(|v| v * v).sum::<f64>().sqrt();
    if l <= 0.0 {
        return SAME;
    }
    let [x, y, z] = axis.map(|v| v / l);
    let (s, c) = by.to_radians().sin_cos();
    let t = 1.0 - c;
    [[t * x * x + c, t * x * y - s * z, t * x * z + s * y, 0.0], [t * x * y + s * z, t * y * y + c, t * y * z - s * x, 0.0], [t * x * z - s * y, t * y * z + s * x, t * z * z + c, 0.0]]
}
/// For files in which z is up.
const UPRIGHT: M = [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, -1.0, 0.0, 0.0]];

/// The triangles of a face with more corners, by their places in it. Faces can be bent inwards.
fn cut(p: &[V]) -> Vec<[usize; 3]> {
    let n = p.len();
    let fan = || (1..n.saturating_sub(1)).map(|i| [0, i, i + 1]).collect();
    if !(4..=600).contains(&n) {
        return fan();
    }
    let up = (0..n).fold([0.0; 3], |s, i| sum(s, cross(sub(p[i], p[0]), sub(p[(i + 1) % n], p[0]))));
    // Looked at from the side where it is largest it is flat.
    let big = (0..3).max_by(|a, b| up[*a].abs().total_cmp(&up[*b].abs())).unwrap_or(2);
    let (x, y) = ((big + 1) % 3, (big + 2) % 3);
    let s = if up[big] < 0.0 { -1.0 } else { 1.0 };
    let side = |a: usize, b: usize, c: usize| ((p[b][x] - p[a][x]) * (p[c][y] - p[a][y]) - (p[b][y] - p[a][y]) * (p[c][x] - p[a][x])) * s;
    if (0..n).all(|i| side(i, (i + 1) % n, (i + 2) % n) >= 0.0) {
        return fan();
    }
    let mut left: Vec<usize> = (0..n).collect();
    let mut out = vec![];
    while left.len() > 3 {
        let k = left.len();
        let ear = (0..k).find(|i| {
            let (a, b, c) = (left[(i + k - 1) % k], left[*i], left[(i + 1) % k]);
            side(a, b, c) > 0.0 && left.iter().all(|o| [a, b, c].contains(o) || side(a, b, *o) < 0.0 || side(b, c, *o) < 0.0 || side(c, a, *o) < 0.0)
        });
        let i = ear.unwrap_or(0);
        out.push([left[(i + k - 1) % k], left[i], left[(i + 1) % k]]);
        left.remove(i);
    }
    out.push([left[0], left[1], left[2]]);
    out
}
fn color(c: [f64; 4]) -> [u8; 4] {
    c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}
/// Numbers in a text, whatever stands between them.
fn numbers(s: &str) -> impl Iterator<Item = f64> + '_ {
    s.split(|c: char| c.is_whitespace() || c == ',').filter(|s| !s.is_empty()).map(|s| s.parse().unwrap_or(0.0))
}

#[cfg(test)]
mod tests;
