//! Charts of slides, documents and sheets, drawn from the numbers the file keeps beside them.
use crate::papers::{color, filling, form, written, Form, Node, Para, Scheme, Shape, Side};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Bars,
    Lines,
    Area,
    Pie,
    Dots,
}
struct Row {
    name: String,
    color: u32,
    /// Those of single values, where they have their own.
    own: Vec<(usize, u32)>,
    values: Vec<Option<f64>>,
    /// Where they stand to the right, if they say so themselves.
    along: Vec<Option<f64>>,
    /// Whether its line or its bars are.
    seen: bool,
    /// Whether each value has a dot.
    marked: bool,
}
struct Group {
    kind: Kind,
    /// On top of each other, and then as parts of a whole.
    stacked: bool,
    whole: bool,
    /// Bars that lie.
    flat: bool,
    gap: f32,
    lap: f32,
    /// How much of the middle of a pie is missing.
    hole: f32,
    turn: f32,
    told: bool,
    axis: String,
    rows: Vec<Row>,
}
/// The most one chart may be made of.
const MOST: usize = 4000;

/// The numbers or names kept under an element, by their place. With how they are to be written.
fn kept(n: Option<&Node>) -> (Vec<Option<String>>, String) {
    let Some(c) = n.and_then(|n| ["numCache", "strCache", "numLit", "strLit", "multiLvlStrCache"].iter().find_map(|k| n.find(k))) else { return (vec![], String::new()) };
    // Of names in several levels the first is the nearest.
    let level = c.kid("lvl").unwrap_or(c);
    let count = c.kid("ptCount").and_then(|p| p.num("val")).unwrap_or(0.0) as usize;
    let mut all = vec![None; count.min(MOST)];
    for p in level.all("pt") {
        if let (Some(at), Some(v)) = (p.num("idx").and_then(|i| all.get_mut(i as usize)), p.kid("v")) {
            *at = Some(v.text.clone());
        }
    }
    (all, c.kid("formatCode").map(|f| f.text.clone()).unwrap_or_default())
}
fn numbers(n: Option<&Node>) -> Vec<Option<f64>> {
    kept(n).0.into_iter().map(|v| v?.trim().parse().ok().filter(|v: &f64| v.is_finite())).collect()
}
/// All the words below an element.
fn words(n: &Node) -> String {
    let mut s = if matches!(n.name.as_str(), "t" | "v") { n.text.clone() } else { String::new() };
    n.kids.iter().filter(|k| k.name != "formatCode" && k.name != "f").for_each(|k| s += &words(k));
    s
}
fn on(n: &Node, k: &str) -> bool {
    n.kid(k).is_some_and(|k| !matches!(k.attr("val"), "0" | "false"))
}
fn paint(pr: Option<&Node>, s: &Scheme) -> Option<u32> {
    let pr = pr?;
    let of = |n: &Node| n.kids.iter().find(|k| k.name.ends_with("Fill")).and_then(|f| filling(f, s, None).0.first().map(|c| c.1));
    of(pr).or_else(|| of(pr.kid("ln")?))
}

/// The steps an axis is marked in, so that there are about so many: 1, 2 or 5 and noughts.
fn step(span: f64, about: f64) -> f64 {
    let raw = (span / about).max(1e-12);
    let ten = 10f64.powf(raw.log10().floor());
    ten * [1.0, 2.0, 5.0, 10.0].into_iter().find(|s| ten * s >= raw * 0.999).unwrap_or(10.0)
}
#[allow(clippy::too_many_arguments)]
fn label(x: f32, y: f32, w: f32, h: f32, text: String, size: f32, color: u32, side: Side) -> Shape {
    Shape { x, y, w, h, stand: 0.5, text: vec![Para { text, size, color: Some(color), side, ..Default::default() }], ..Default::default() }
}
fn way(points: &[(f32, f32)], width: f32, color: u32) -> Shape {
    Shape { w: 1.0, h: 1.0, line: Some((width, color)), outline: vec![points.to_vec()], open: true, ..Default::default() }
}
fn area(points: Vec<(f32, f32)>, color: u32) -> Shape {
    Shape { w: 1.0, h: 1.0, fill: vec![(0.0, color)], outline: vec![points], ..Default::default() }
}
fn plate(x: f32, y: f32, w: f32, h: f32, color: u32) -> Shape {
    Shape { x, y, w, h, fill: vec![(0.0, color)], ..Default::default() }
}
fn mix(a: u32, b: u32, t: f32) -> u32 {
    [16, 8, 0].iter().fold(0, |n, i| n << 8 | ((a >> i & 255) as f32 * (1.0 - t) + (b >> i & 255) as f32 * t).round() as u32)
}

fn groups(plot: &Node, s: &Scheme) -> Vec<Group> {
    let mut out: Vec<Group> = vec![];
    let mut count = 0;
    for g in &plot.kids {
        let kind = match g.name.trim_end_matches("Chart").trim_end_matches("3D") {
            "bar" => Kind::Bars,
            "line" | "stock" | "radar" => Kind::Lines,
            "area" => Kind::Area,
            "pie" | "doughnut" | "ofPie" => Kind::Pie,
            "scatter" | "bubble" => Kind::Dots,
            _ => continue,
        };
        let val = |k: &str| g.kid(k).map_or("", |k| k.attr("val"));
        let num = |k: &str, or: f32| g.kid(k).and_then(|k| k.num("val")).unwrap_or(or);
        let marks = val("scatterStyle") != "marker";
        let marks_on = g.name != "lineChart" || on(g, "marker");
        let rows = g.all("ser").take(64).map(|r| {
            let n = r.kid("idx").and_then(|i| i.num("val")).map_or(count, |v| v as usize);
            count += 1;
            // The colours of the design, and then the same a little darker.
            let of = |n: usize| mix(s.get(&format!("accent{}", n % 6 + 1)).copied().unwrap_or(0x4472c4), 0, (n / 6 % 4) as f32 * 0.2);
            let pr = r.kid("spPr");
            let along = numbers(r.kid("xVal"));
            let mut values = numbers(r.kid("val").or(r.kid("yVal")));
            if kind == Kind::Area {
                // What is missing is nothing there.
                values.iter_mut().for_each(|v| *v = v.or(Some(0.0)));
            }
            let marked = marks_on && r.at("marker/symbol").is_none_or(|m| m.attr("val") != "none");
            let mut own: Vec<(usize, u32)> = r.all("dPt").filter_map(|d| Some((d.kid("idx")?.num("val")? as usize, paint(d.kid("spPr"), s)?))).collect();
            if kind == Kind::Pie || kind == Kind::Bars && on(g, "varyColors") && g.all("ser").count() == 1 {
                for i in 0..values.len() {
                    if !own.iter().any(|o| o.0 == i) {
                        own.push((i, of(i)));
                    }
                }
            }
            // Bars that are not seen hold up those that are.
            let filled = matches!(kind, Kind::Bars | Kind::Area);
            let bare = if filled { pr } else { pr.and_then(|p| p.kid("ln")) }.is_some_and(|l| l.kid("noFill").is_some());
            Row { name: r.kid("tx").map(words).unwrap_or_default(), color: paint(pr, s).unwrap_or_else(|| of(n)), own, values, along, seen: marks && !bare, marked }
        });
        let rows: Vec<_> = rows.collect();
        let told = g.kid("dLbls").into_iter().chain(g.all("ser").filter_map(|r| r.kid("dLbls"))).any(|d| on(d, "showVal") || on(d, "showPercent"));
        out.push(Group {
            kind,
            stacked: matches!(val("grouping"), "stacked" | "percentStacked"),
            whole: val("grouping") == "percentStacked",
            flat: val("barDir") == "bar",
            gap: num("gapWidth", 150.0) / 100.0,
            lap: num("overlap", 0.0) / 100.0,
            hole: if g.name == "doughnutChart" { num("holeSize", 50.0).clamp(10.0, 90.0) / 100.0 } else { 0.0 },
            turn: num("firstSliceAng", 0.0),
            told,
            axis: g.all("axId").last().map(|a| a.attr("val").to_string()).unwrap_or_default(),
            rows,
        });
    }
    out
}
impl Group {
    /// From where to where each value goes, one on the other if that is how it is.
    fn spans(&self) -> Vec<Vec<Option<(f64, f64)>>> {
        if !self.stacked {
            return self.rows.iter().map(|r| r.values.iter().map(|v| v.map(|v| (0.0, v))).collect()).collect();
        }
        let n = self.rows.iter().map(|r| r.values.len()).max().unwrap_or(0);
        let (mut up, mut down) = (vec![0.0; n], vec![0.0; n]);
        let all: Vec<f64> = (0..n).map(|i| self.rows.iter().filter_map(|r| r.values.get(i).copied().flatten()).map(f64::abs).sum()).collect();
        let one = |(i, v): (usize, &Option<f64>), up: &mut Vec<f64>, down: &mut Vec<f64>| {
            let v = (*v)? / if self.whole { all[i].max(1e-12) } else { 1.0 };
            let at = if v < 0.0 { &mut down[i] } else { &mut up[i] };
            *at += v;
            Some((*at - v, *at))
        };
        self.rows.iter().map(|r| r.values.iter().enumerate().map(|v| one(v, &mut up, &mut down)).collect()).collect()
    }
}
struct Axis {
    low: f64,
    high: f64,
    step: f64,
    form: Form,
}
impl Axis {
    fn new(values: impl Iterator<Item = f64>, n: Option<&Node>, form: Form, zero: bool, about: f64) -> Axis {
        let (mut low, mut high) = values.fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(v), b.max(v)));
        if low > high {
            (low, high) = (0.0, 1.0);
        }
        // Far from nought the difference counts, near it the whole.
        if zero || low > 0.0 && low < high * 0.83 || high < 0.0 && high > low * 0.83 {
            (low, high) = (low.min(0.0), high.max(0.0));
        }
        if high - low < 1e-12 {
            high = low + 1.0;
        }
        let set = |k: &str| n.and_then(|n| n.at("scaling")?.kid(k)?.attr("val").parse::<f64>().ok());
        let unit = n.and_then(|n| n.kid("majorUnit")?.attr("val").parse::<f64>().ok());
        let (a, b) = (set("min"), set("max"));
        let s = unit.filter(|u| *u > 0.0 && (high - low) / u < 60.0).unwrap_or_else(|| step(b.unwrap_or(high) - a.unwrap_or(low), about));
        let top = (high / s).ceil() * s;
        let low = a.unwrap_or_else(|| (low / s).floor() * s);
        // A little room above the highest one.
        let whole = matches!(form, Form::Number(_, _, true)) && high <= 1.0;
        let high = b.unwrap_or(if top - high < (high - low) * 0.05 && high > 0.0 && !whole { top + s } else { top }).max(low + 1e-9);
        Axis { low, high, step: s, form }
    }
    fn at(&self, v: f64) -> f32 {
        ((v - self.low) / (self.high - self.low)).clamp(0.0, 1.0) as f32
    }
    fn marks(&self) -> impl Iterator<Item = f64> + '_ {
        let n = ((self.high - self.low) / self.step + 0.001).floor() as usize;
        (0..=n.min(60)).map(|i| self.low + i as f64 * self.step)
    }
    fn text(&self, v: f64, mark: char) -> String {
        // What is left of counting in steps is no number anybody meant.
        written((v / self.step * 1000.0).round() / 1000.0 * self.step, self.form, mark)
    }
}

/// What a chart is drawn of, in a box that begins at the top left corner. `mark`: what stands before decimals.
pub(crate) fn chart(top: &Node, s: &Scheme, w: f32, h: f32, mark: char) -> Vec<Shape> {
    let Some(c) = top.kid("chart") else { return vec![] };
    let Some(plot) = c.kid("plotArea") else { return vec![] };
    let all = groups(plot, s);
    let ground = top.kid("spPr").and_then(|p| p.kids.iter().find(|k| k.name.ends_with("Fill"))).and_then(|f| color(f, s, None));
    let back = ground.or(s.get("bg1").copied()).unwrap_or(0xffffff);
    let full = s.get("tx1").copied().unwrap_or(0);
    let (ink, faint) = (mix(full, back, 0.35), mix(full, back, 0.85));
    let asked = top.kid("txPr").and_then(|t| t.find("defRPr")).and_then(|d| d.num("sz")).map(|v| v / 100.0);
    let size = asked.unwrap_or(10.0).min(h / 15.0).min(w / 22.0).max(4.0);
    let mut out = vec![];
    if let Some(g) = ground {
        out.push(plate(0.0, 0.0, w, h, g));
    }
    let wide = |t: &str, size: f32| t.chars().count() as f32 * size * 0.56;
    let (mut l, mut t, mut r, mut b) = (size * 0.8, size * 0.8, w - size * 0.8, h - size * 0.8);

    // What it is called.
    let first = all.first().and_then(|g| g.rows.first());
    let single = all.len() == 1 && all[0].rows.len() == 1;
    let title = match c.kid("title") {
        Some(t) => Some(words(t)).filter(|t| !t.trim().is_empty()).or_else(|| first.filter(|_| single).map(|r| r.name.clone())),
        None => first.filter(|_| single && !on(c, "autoTitleDeleted")).map(|r| r.name.clone()),
    };
    if let Some(text) = title.filter(|t| !t.trim().is_empty()) {
        let big = size * 1.45;
        out.push(label(0.0, t, w, big * 1.5, text.trim().into(), big, ink, Side::Middle));
        t += big * 1.9;
    }

    // Which colour is what.
    let cat = plot.kids.iter().find_map(|g| g.kid("ser")).and_then(|r| r.kid("cat"));
    let (names, code) = kept(cat);
    let dates = cat.is_some_and(|c| c.find("numCache").is_some()).then(|| form(0, Some(&code)));
    let named = |i: usize| {
        let t = names.get(i).cloned().flatten().unwrap_or_else(|| (i + 1).to_string());
        match (dates, t.parse::<f64>()) {
            (Some(f), Ok(v)) => written(v, f, mark),
            _ => t,
        }
    };
    if let Some(leg) = c.kid("legend") {
        let entries: Vec<(String, u32)> = match all.first() {
            Some(g) if g.kind == Kind::Pie => g.rows.first().map(|r| (0..r.values.len()).map(|i| (named(i), r.own.iter().find(|o| o.0 == i).map_or(r.color, |o| o.1))).collect()).unwrap_or_default(),
            _ => all.iter().flat_map(|g| &g.rows).enumerate().map(|(i, r)| (if r.name.is_empty() { format!("{}", i + 1) } else { r.name.clone() }, r.color)).collect(),
        };
        let (box_, line) = (size * 0.7, size * 1.6);
        let each = |n: &str| box_ + size * 0.5 + wide(n, size) + size * 1.2;
        let put = |out: &mut Vec<Shape>, x: f32, y: f32, n: &str, c: u32, w: f32, line: f32| {
            out.push(plate(x, y + (line - box_) / 2.0, box_, box_, c));
            out.push(label(x + box_ + size * 0.5, y, w, line, n.into(), size, ink, Side::Left));
        };
        match leg.kid("legendPos").map_or("r", |p| p.attr("val")) {
            at @ ("b" | "t") => {
                let mut rows: Vec<(f32, Vec<&(String, u32)>)> = vec![(0.0, vec![])];
                for e in &entries {
                    let n = each(&e.0);
                    if rows.last().is_some_and(|r| r.0 + n > r.0.max(1.0) && r.0 + n > w - size * 2.0 && !r.1.is_empty()) {
                        rows.push((0.0, vec![]));
                    }
                    if let Some(r) = rows.last_mut() {
                        r.0 += n;
                        r.1.push(e);
                    }
                }
                rows.truncate(((h * 0.3 / line) as usize).max(1));
                let tall = rows.len() as f32 * line;
                let mut y = if at == "b" { b - tall } else { t };
                for (long, r) in rows {
                    let mut x = ((w - long) / 2.0).max(size * 0.5);
                    for (n, c) in r {
                        put(&mut out, x, y, n, *c, wide(n, size) + size * 2.0, line);
                        x += each(n);
                    }
                    y += line;
                }
                if at == "b" {
                    b -= tall + size * 0.5;
                } else {
                    t += tall + size * 0.5;
                }
            }
            at => {
                let long = entries.iter().map(|e| each(&e.0)).fold(0.0, f32::max).min(w * 0.35);
                // Closer together before one is left out.
                let line = line.min((b - t) / entries.len().max(1) as f32).max(size * 1.15);
                let shown = (((b - t) / line + 0.01) as usize).min(entries.len());
                let x = if at == "l" { l } else { r - long };
                let y = (t + b - shown as f32 * line) / 2.0;
                for (i, (n, c)) in entries.iter().take(shown).enumerate() {
                    put(&mut out, x, y + i as f32 * line, n, *c, long - box_ - size * 0.5, line);
                }
                if at == "l" {
                    l += long + size * 0.5;
                } else {
                    r -= long + size * 0.5;
                }
            }
        }
    }
    if r - l < size * 2.0 || b - t < size * 2.0 {
        return out;
    }

    if let Some(g) = all.first().filter(|g| g.kind == Kind::Pie) {
        pie(g, (l, t, r, b), size, back, &mut out);
        return out;
    }
    let count = all.iter().flat_map(|g| &g.rows).map(|r| r.values.len()).max().unwrap_or(0);
    if count == 0 {
        return out;
    }
    let flat = all.iter().any(|g| g.flat);
    let about = if flat { ((r - l) / (size * 6.0)).clamp(2.0, 8.0) } else { ((b - t) / (size * 2.6)).clamp(2.0, 8.0) } as f64;
    // Groups can have a scale each: the first stands on the left, another on the right.
    let mut ids: Vec<&str> = vec![];
    all.iter().for_each(|g| {
        if !ids.contains(&g.axis.as_str()) {
            ids.push(&g.axis)
        }
    });
    let scales: Vec<Axis> = ids
        .iter()
        .map(|id| {
            let own: Vec<&Group> = all.iter().filter(|g| g.axis == *id).collect();
            let spans: Vec<(f64, f64)> = own.iter().flat_map(|g| g.spans()).flatten().flatten().collect();
            let based = own.iter().any(|g| g.stacked || matches!(g.kind, Kind::Bars | Kind::Area));
            let n = plot.kids.iter().find(|a| a.name == "valAx" && a.kid("axId").is_some_and(|i| i.attr("val") == *id));
            let code = n.and_then(|n| n.kid("numFmt")).map(|f| f.attr("formatCode")).filter(|c| !c.is_empty() && *c != "General");
            let said = plot.kids.iter().filter_map(|g| g.kid("ser")).find_map(|r| r.kid("val").or(r.kid("yVal"))).map(|v| kept(Some(v)).1).unwrap_or_default();
            let f = if own.iter().any(|g| g.whole) { Form::Number(0, false, true) } else { form(0, Some(code.unwrap_or(&said))) };
            Axis::new(spans.iter().flat_map(|s| if based { vec![s.0, s.1] } else { vec![s.1] }), n, f, based, about)
        })
        .collect();
    let hidden = |kind: &str| plot.kids.iter().filter(|a| a.name == kind).any(|a| on(a, "delete"));
    let dots = all.iter().all(|g| g.kind == Kind::Dots);
    let across = dots.then(|| {
        let n = plot.all("valAx").find(|a| a.kid("axPos").is_some_and(|p| matches!(p.attr("val"), "b" | "t")));
        let most = ((r - l) / (size * 5.0)).clamp(2.0, 10.0) as f64;
        let said = plot.kids.iter().filter_map(|g| g.kid("ser")).find_map(|r| r.kid("xVal")).map(|v| kept(Some(v)).1).unwrap_or_default();
        Axis::new(all.iter().flat_map(|g| &g.rows).flat_map(|r| &r.along).flatten().copied(), n, form(0, Some(&said)), false, most)
    });

    // The room that what is written beside it takes.
    let scale_wide = |a: &Axis| a.marks().map(|v| wide(&a.text(v, mark), size)).fold(0.0, f32::max) + size * 0.6;
    let values_shown = !hidden("valAx");
    if flat {
        l += (0..count).map(|i| wide(&named(i), size)).fold(0.0, f32::max).min((r - l) * 0.35) + size * 0.6;
        b -= size * 1.7;
    } else {
        if values_shown {
            l += scale_wide(&scales[0]);
        }
        if let Some(a) = scales.get(1) {
            r -= scale_wide(a);
        }
        b -= size * 1.7;
    }
    let (pw, ph) = ((r - l).max(1.0), (b - t).max(1.0));

    for v in scales[0].marks() {
        let k = scales[0].at(v);
        let text = scales[0].text(v, mark);
        if flat {
            let x = l + pw * k;
            out.push(way(&[(x, t), (x, b)], 0.6, faint));
            if values_shown {
                out.push(label(x - size * 4.0, b + size * 0.2, size * 8.0, size * 1.5, text, size, ink, Side::Middle));
            }
        } else {
            let y = b - ph * k;
            out.push(way(&[(l, y), (r, y)], 0.6, faint));
            if values_shown {
                out.push(label(0.0, y - size * 0.8, l - size * 0.5, size * 1.6, text, size, ink, Side::Right));
            }
        }
    }
    if let (Some(a), false) = (scales.get(1), flat) {
        for v in a.marks() {
            out.push(label(r + size * 0.5, b - ph * a.at(v) - size * 0.8, w - r, size * 1.6, a.text(v, mark), size, ink, Side::Left));
        }
    }
    // The first one of lying bars is at the bottom, unless the axis is turned around.
    let turned = plot.kids.iter().any(|a| a.name == "catAx" && a.at("scaling/orientation").is_some_and(|o| o.attr("val") == "maxMin"));
    let up = |i: usize| if flat && turned { count - 1 - i } else { i } as f32;
    let each = if flat { ph } else { pw } / count as f32;
    if let Some(a) = &across {
        for v in a.marks() {
            let x = l + pw * a.at(v);
            out.push(way(&[(x, t), (x, b)], 0.6, faint));
            out.push(label(x - size * 4.0, b + size * 0.2, size * 8.0, size * 1.5, a.text(v, mark), size, ink, Side::Middle));
        }
    } else {
        // Only as many names as there is room for.
        let long = if flat { size * 1.5 } else { (0..count).map(|i| wide(&named(i), size)).fold(0.0, f32::max).min(pw * 0.25) + size * 0.8 };
        let skip = (long / each).ceil().max(1.0) as usize;
        for i in (0..count).step_by(skip) {
            if flat {
                let y = b - each * (up(i) + 0.5);
                out.push(label(0.0, y - size * 0.8, l - size * 0.5, size * 1.6, named(i), size, ink, Side::Right));
            } else {
                let room = (each * skip as f32).max(size * 2.0);
                out.push(label(l + each * (i as f32 + 0.5) - room / 2.0, b + size * 0.2, room, size * 1.5, named(i), size, ink, Side::Middle));
            }
        }
    }

    // Areas lie behind bars, and lines in front of everything.
    let order = |k: Kind| [Kind::Area, Kind::Bars, Kind::Lines, Kind::Dots].iter().position(|o| *o == k);
    let mut sorted: Vec<&Group> = all.iter().collect();
    sorted.sort_by_key(|g| order(g.kind));
    for g in sorted {
        let a = &scales[ids.iter().position(|i| *i == g.axis).unwrap_or(0)];
        let spans = g.spans();
        let n = g.rows.len();
        for (k, (row, spans)) in g.rows.iter().zip(&spans).enumerate() {
            let point = |i: usize, v: f64| {
                let x = match (&across, row.along.get(i).copied().flatten()) {
                    (Some(x), Some(v)) => l + pw * x.at(v),
                    _ => l + each * (i as f32 + 0.5),
                };
                (x, b - ph * a.at(v))
            };
            match g.kind {
                Kind::Bars | Kind::Area if !row.seen => {}
                Kind::Bars => {
                    let lap = if g.stacked { 1.0 } else { g.lap.clamp(-1.0, 1.0) };
                    let parts = n as f32 - (n as f32 - 1.0) * lap;
                    let bar = each / (parts + g.gap.clamp(0.0, 5.0));
                    for (i, s) in spans.iter().enumerate() {
                        let Some((from, to)) = s else { continue };
                        let c = row.own.iter().find(|o| o.0 == i).map_or(row.color, |o| o.1);
                        let off = (each - bar * parts) / 2.0 + bar * (1.0 - lap) * k as f32;
                        let (p, q) = (a.at(from.min(*to)), a.at(from.max(*to)));
                        let text = if g.whole { String::new() } else { a.text_of(*to - *from, mark) };
                        if flat {
                            let y = b - each * up(i) - off - bar;
                            out.push(plate(l + pw * p, y, (pw * (q - p)).max(0.3), bar, c));
                            if g.told {
                                out.push(label(l + pw * q + size * 0.3, y, size * 8.0, bar, text, size * 0.9, ink, Side::Left));
                            }
                        } else {
                            let x = l + each * i as f32 + off;
                            out.push(plate(x, b - ph * q, bar, (ph * (q - p)).max(0.3), c));
                            if g.told {
                                out.push(label(x + bar / 2.0 - size * 4.0, b - ph * q - size * 1.4, size * 8.0, size * 1.4, text, size * 0.9, ink, Side::Middle));
                            }
                        }
                    }
                }
                Kind::Area => {
                    let all: Vec<(usize, f64, f64)> = spans.iter().enumerate().filter_map(|(i, s)| s.map(|s| (i, s.0, s.1))).collect();
                    let mut line: Vec<_> = all.iter().map(|s| point(s.0, s.2)).collect();
                    line.extend(all.iter().rev().map(|s| point(s.0, s.1)));
                    if all.len() > 1 {
                        out.push(area(line, row.color));
                    }
                }
                _ => {
                    // A value that is missing leaves a gap.
                    let mut runs = vec![vec![]];
                    for (i, s) in spans.iter().enumerate() {
                        match (s, runs.last_mut()) {
                            (Some(s), Some(r)) => r.push(point(i, s.1)),
                            _ => runs.push(vec![]),
                        }
                    }
                    let lines = row.seen;
                    for r in runs.iter().filter(|r| r.len() > 1 && lines) {
                        out.push(way(r, (size * 0.2).clamp(1.0, 2.6), row.color));
                    }
                    let d = (size * 0.55).clamp(2.5, 7.0);
                    if row.marked && (g.kind == Kind::Dots || spans.len() <= 60) {
                        out.extend(runs.iter().flatten().take(MOST).map(|(x, y)| Shape { round: f32::MAX, ..plate(x - d / 2.0, y - d / 2.0, d, d, row.color) }));
                    }
                    if g.told && g.kind == Kind::Lines {
                        for (i, s) in spans.iter().enumerate() {
                            if let Some(s) = s {
                                let (x, y) = point(i, s.1);
                                out.push(label(x - size * 4.0, y - size * 1.9, size * 8.0, size * 1.4, a.text_of(s.1 - s.0, mark), size * 0.9, ink, Side::Middle));
                            }
                        }
                    }
                }
            }
            if out.len() > MOST {
                return out;
            }
        }
    }
    let zero = scales[0].at(0.0);
    out.push(if flat { way(&[(l + pw * zero, t), (l + pw * zero, b)], 0.8, mix(ink, back, 0.5)) } else { way(&[(l, b - ph * zero), (r, b - ph * zero)], 0.8, mix(ink, back, 0.5)) });
    out
}
impl Axis {
    fn text_of(&self, v: f64, mark: char) -> String {
        written((v * 1e6).round() / 1e6, self.form, mark)
    }
}
fn pie(g: &Group, (l, t, r, b): (f32, f32, f32, f32), size: f32, back: u32, out: &mut Vec<Shape>) {
    let (cx, cy, far) = ((l + r) / 2.0, (t + b) / 2.0, (r - l).min(b - t) / 2.0);
    let rings = if g.hole > 0.0 { g.rows.len().max(1) } else { 1 };
    let deep = far * (1.0 - g.hole) / rings as f32;
    for (k, row) in g.rows.iter().take(rings).enumerate() {
        let (out_r, in_r) = (far * g.hole + deep * (k + 1) as f32, if g.hole > 0.0 { far * g.hole + deep * k as f32 } else { 0.0 });
        let out_r = if g.hole > 0.0 { out_r } else { far };
        let all: f64 = row.values.iter().flatten().map(|v| v.abs()).sum();
        if all <= 0.0 {
            continue;
        }
        let mut at = g.turn / 360.0;
        for (i, v) in row.values.iter().enumerate() {
            let part = (v.unwrap_or(0.0).abs() / all) as f32;
            if part <= 0.0 {
                continue;
            }
            let on = |turn: f32, r: f32| {
                let (s, c) = (turn * std::f32::consts::TAU).sin_cos();
                (cx + s * r, cy - c * r)
            };
            let n = (part * 96.0).ceil() as usize + 1;
            let mut o: Vec<_> = (0..=n).map(|i| on(at + part * i as f32 / n as f32, out_r)).collect();
            if in_r > 0.0 {
                o.extend((0..=n).rev().map(|i| on(at + part * i as f32 / n as f32, in_r)));
            } else {
                o.push((cx, cy));
            }
            let c = row.own.iter().find(|o| o.0 == i).map_or(row.color, |o| o.1);
            // A thin line sets them apart.
            out.push(Shape { line: Some((1.0, back)), ..area(o, c) });
            if part > 0.03 && (g.told || rings == 1) && out_r - in_r > size * 2.2 {
                let (x, y) = on(at + part / 2.0, if in_r > 0.0 { (in_r + out_r) / 2.0 } else { out_r * 0.66 });
                let light = [16, 8, 0].iter().map(|s| (c >> s & 255) as f32).zip([0.3, 0.59, 0.11]).map(|(v, k)| v * k).sum::<f32>() > 160.0;
                out.push(label(x - size * 3.0, y - size * 0.8, size * 6.0, size * 1.6, format!("{:.0}%", part * 100.0), size * 0.95, if light { 0x303030 } else { 0xffffff }, Side::Middle));
            }
            at += part;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::papers::parse;

    fn draw(inner: &str) -> Vec<Shape> {
        let s: Scheme = [("accent1", 0x0000ff), ("accent2", 0xff0000), ("bg1", 0xffffff)].iter().map(|(k, v)| (k.to_string(), *v)).collect();
        chart(&parse(&format!("<chartSpace><chart><autoTitleDeleted val=\"1\"/><plotArea>{inner}</plotArea></chart></chartSpace>")).unwrap(), &s, 400.0, 300.0, ',')
    }
    fn row(name: &str, values: &[f64]) -> String {
        let all: String = values.iter().enumerate().map(|(i, v)| format!("<pt idx=\"{i}\"><v>{v}</v></pt>")).collect();
        format!("<ser><tx><strRef><strCache><pt idx=\"0\"><v>{name}</v></pt></strCache></strRef></tx><cat><strRef><strCache><ptCount val=\"2\"/><pt idx=\"0\"><v>Mon</v></pt><pt idx=\"1\"><v>Tue</v></pt></strCache></strRef></cat><val><numRef><numCache><ptCount val=\"{}\"/>{all}</numCache></numRef></val></ser>", values.len())
    }
    fn of(all: &[Shape], c: u32) -> Vec<&Shape> {
        all.iter().filter(|s| s.fill.first().is_some_and(|f| f.1 == c)).collect()
    }
    fn texts(all: &[Shape]) -> Vec<&str> {
        all.iter().flat_map(|s| &s.text).map(|t| t.text.as_str()).collect()
    }

    #[test]
    fn bars_are_as_long_as_their_values() {
        let all = draw(&format!("<barChart><barDir val=\"col\"/><grouping val=\"clustered\"/>{}{}</barChart>", row("a", &[10.0, 20.0]), row("b", &[5.0, -5.0])));
        let (a, b) = (of(&all, 0x0000ff), of(&all, 0xff0000));
        assert!((a[1].h / a[0].h - 2.0).abs() < 0.01 && (a[0].h / b[0].h - 2.0).abs() < 0.01);
        // Below the line, and beside the other.
        assert!((b[1].y - (a[1].y + a[1].h)).abs() < 0.01 && b[1].x >= a[1].x + a[1].w - 0.01);
        assert!(["Mon", "Tue", "0", "-5"].iter().all(|t| texts(&all).contains(t)), "{:?}", texts(&all));
    }
    #[test]
    fn stacked_bars_stand_on_each_other() {
        let all = draw(&format!("<barChart><barDir val=\"bar\"/><grouping val=\"percentStacked\"/>{}{}</barChart>", row("a", &[1.0, 3.0]), row("b", &[3.0, 1.0])));
        let (a, b) = (of(&all, 0x0000ff), of(&all, 0xff0000));
        assert!((b[0].x - a[0].x - a[0].w).abs() < 0.01 && (b[0].w / a[0].w - 3.0).abs() < 0.01);
        assert!((a[0].w + b[0].w - a[1].w - b[1].w).abs() < 0.01 && texts(&all).contains(&"100%"));
    }
    #[test]
    fn lines_leave_out_what_is_missing() {
        let s = row("a", &[1.0, 2.0, 3.0, 4.0, 5.0]).replace("<pt idx=\"2\"><v>3</v></pt>", "");
        let all = draw(&format!("<lineChart><grouping val=\"standard\"/>{s}</lineChart>"));
        let lines: Vec<_> = all.iter().filter(|s| s.open && s.line.is_some_and(|l| l.1 == 0x0000ff)).collect();
        assert_eq!(lines.iter().map(|l| l.outline[0].len()).collect::<Vec<_>>(), [2, 2]);
    }
    #[test]
    fn pies_are_whole() {
        let all = draw(&format!("<pieChart><varyColors val=\"1\"/>{}</pieChart>", row("a", &[1.0, 3.0])));
        assert!(texts(&all).contains(&"25%") && texts(&all).contains(&"75%"));
        assert_eq!((of(&all, 0x0000ff).len(), of(&all, 0xff0000).len()), (1, 1));
    }
    #[test]
    fn axes_have_round_steps() {
        assert_eq!([(10.0, 5.0), (7.3, 5.0), (0.03, 4.0), (1200.0, 6.0)].map(|(a, b)| step(a, b)), [2.0, 2.0, 0.01, 200.0]);
        let a = Axis::new([3.0, 97.0].into_iter(), None, Form::General, true, 5.0);
        assert_eq!((a.low, a.high, a.text(0.1 + 0.2, ',').len() < 6), (0.0, 120.0, true));
        // Nothing to draw, or nothing that can be.
        assert!(draw("").len() < 2 && draw("<barChart/>").len() < 2 && !draw(&format!("<barChart>{}</barChart>", row("a", &[f64::MAX, 0.0]))).is_empty());
    }
}
