//! The colours and signs of the File Explorer.
use smooth_compose::Painter;
use smooth_platform::util;
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::{rect, Rect};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub dark: bool,
    pub text: Color,
    /// What cannot be used right now.
    pub faint: Color,
    /// A text that stands in for what is to be typed.
    pub dim: Color,
    pub accent: Color,
    /// Files, folders and the commands for them.
    pub ground: Color,
    pub line: Color,
    /// The tab that is open and the row below it, over the glass of Windows.
    pub layer: Color,
    pub field: Color,
    pub typing: Color,
    pub hover: Color,
    pub press: Color,
    pub menu: Color,
}
impl Look {
    pub fn now() -> Look {
        let dark = match std::env::var("EDGEWISE_THEME").as_deref() {
            Ok("dark") => true,
            Ok("light") => false,
            _ => util::reg_u32(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme") == Some(0),
        };
        // Windows keeps the shades of its colour ready: three lighter ones, the colour, three darker ones.
        let shades = util::reg_bytes(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent", "AccentPalette").filter(|b| b.len() >= 28);
        let shade = |n: usize, or: u32| shades.as_ref().map_or(rgb(or), |b| rgb(u32::from_be_bytes([0, b[n * 4], b[n * 4 + 1], b[n * 4 + 2]])));
        let (w, b) = (Color::WHITE, Color::BLACK);
        if dark {
            Look {
                dark,
                text: w,
                faint: w.alpha(0.36),
                dim: w.alpha(0.79),
                accent: shade(1, 0x4cc2ff),
                ground: rgb(0x191919),
                line: rgb(0x3a3a3a),
                layer: rgb(0x3a3a3a).alpha(0.45),
                field: w.alpha(0.06),
                typing: rgb(0x1f1f1f),
                hover: w.alpha(0.06),
                press: w.alpha(0.04),
                menu: rgb(0x2c2c2c),
            }
        } else {
            Look {
                dark,
                text: b.alpha(0.9),
                faint: b.alpha(0.36),
                dim: b.alpha(0.61),
                accent: shade(4, 0x0067c0),
                ground: w,
                line: rgb(0xe5e5e5),
                layer: w.alpha(0.7),
                field: w.alpha(0.7),
                typing: w,
                hover: b.alpha(0.04),
                press: b.alpha(0.025),
                menu: rgb(0xf9f9f9),
            }
        }
    }
}

/// The signs of two colours on the commands. The others come from the typeface of Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    New,
    Cut,
    Copy,
    Paste,
    Rename,
    Share,
    Delete,
    Sort,
    View,
    Lines,
    Filter,
    Details,
    Seek,
    Ended,
    /// One of the typeface after all.
    Glyph(char),
}
/// Draw a sign of 16×16 in the middle of `a`: most of it in `line`, what matters in `accent`.
pub fn sign(p: &Painter, s: Sign, a: Rect, line: Color, accent: Color) {
    let (x, y) = ((a.cx() - 8.0).round(), (a.cy() - 8.0).round());
    let at = |u: f32, v: f32| (x + u, y + v);
    let go = |points: &[(f32, f32)], c: Color| p.line(&points.iter().map(|q| at(q.0, q.1)).collect::<Vec<_>>(), 1.0, c);
    let frame = |u: f32, v: f32, w: f32, h: f32, r: f32, c: Color| p.stroke(rect(x + u, y + v, w, h), r, 1.0, c);
    match s {
        Sign::Glyph(g) => p.icon(g, a, 16.0, line),
        Sign::New => {
            p.arc(x + 8.0, y + 8.0, 7.0, 1.0, 0.0, 1.0, line);
            go(&[(8.0, 4.8), (8.0, 11.2)], accent);
            go(&[(4.8, 8.0), (11.2, 8.0)], accent);
        }
        Sign::Cut => {
            go(&[(4.2, 1.0), (10.2, 11.2)], line);
            go(&[(11.8, 1.0), (5.8, 11.2)], line);
            p.arc(x + 4.0, y + 13.0, 2.4, 1.0, 0.0, 1.0, accent);
            p.arc(x + 12.0, y + 13.0, 2.4, 1.0, 0.0, 1.0, accent);
        }
        Sign::Copy => {
            go(&[(4.0, 4.5), (3.2, 4.5), (1.9, 5.2), (1.5, 6.4), (1.5, 12.4), (2.2, 14.0), (3.8, 14.5), (8.4, 14.5), (9.8, 14.0), (10.4, 13.2)], line);
            frame(5.0, 1.0, 9.5, 11.0, 2.5, accent);
        }
        Sign::Paste => {
            go(&[(6.4, 14.5), (3.4, 14.5), (2.2, 14.0), (1.5, 12.8), (1.5, 4.2), (2.2, 2.9), (3.4, 2.5), (4.6, 2.5)], line);
            go(&[(9.4, 2.5), (10.8, 2.6), (12.0, 3.4), (12.4, 4.6)], line);
            frame(4.5, 1.0, 5.0, 3.0, 1.5, line);
            frame(7.5, 5.5, 7.5, 9.5, 1.8, accent);
        }
        Sign::Rename => {
            go(&[(8.6, 2.5), (3.2, 2.5), (1.4, 3.2), (0.7, 4.8), (0.7, 11.2), (1.4, 12.8), (3.2, 13.5), (8.6, 13.5)], line);
            go(&[(13.2, 2.8), (14.6, 3.6), (15.2, 5.0), (15.2, 11.0), (14.6, 12.4), (13.2, 13.2)], line);
            go(&[(3.4, 10.8), (5.6, 5.0), (7.8, 10.8)], accent);
            go(&[(4.2, 8.8), (7.0, 8.8)], accent);
            go(&[(11.0, 1.0), (11.0, 15.0)], accent);
            go(&[(9.4, 0.8), (12.6, 0.8)], accent);
            go(&[(9.4, 15.2), (12.6, 15.2)], accent);
        }
        Sign::Share => {
            go(&[(6.0, 2.5), (3.4, 2.5), (1.9, 3.2), (1.3, 4.8), (1.3, 12.0), (1.9, 13.8), (3.6, 14.5), (11.0, 14.5), (12.7, 13.8), (13.3, 12.0), (13.3, 11.0)], line);
            go(&[(9.8, 1.6), (14.8, 6.2), (9.8, 10.6), (9.8, 8.2), (7.4, 8.4), (5.6, 9.4), (4.4, 11.2), (4.8, 8.4), (6.2, 5.8), (8.2, 4.4), (9.8, 4.0), (9.8, 1.6)], accent);
        }
        Sign::Delete => {
            go(&[(1.4, 3.5), (14.6, 3.5)], line);
            go(&[(5.6, 3.3), (6.0, 1.8), (7.2, 1.0), (8.8, 1.0), (10.0, 1.8), (10.4, 3.3)], line);
            go(&[(2.8, 3.7), (3.9, 13.2), (4.6, 14.4), (5.8, 15.0), (10.2, 15.0), (11.4, 14.4), (12.1, 13.2), (13.2, 3.7)], line);
            go(&[(6.5, 6.8), (6.5, 11.8)], line);
            go(&[(9.5, 6.8), (9.5, 11.8)], line);
        }
        Sign::Sort => {
            go(&[(4.5, 14.0), (4.5, 2.2)], line);
            go(&[(0.9, 5.6), (4.5, 2.0), (8.1, 5.6)], line);
            go(&[(11.5, 2.0), (11.5, 13.8)], accent);
            go(&[(7.9, 10.4), (11.5, 14.0), (15.1, 10.4)], accent);
        }
        Sign::View => {
            frame(0.0, 2.0, 5.0, 5.0, 1.7, line);
            frame(0.0, 9.0, 5.0, 5.0, 1.7, line);
            go(&[(7.5, 4.5), (15.2, 4.5)], line);
            go(&[(7.5, 11.5), (15.2, 11.5)], line);
        }
        Sign::Lines => {
            for v in [3.5, 6.5, 9.5, 12.5] {
                go(&[(0.0, v), (16.0, v)], line);
            }
        }
        Sign::Filter => go(&[(0.8, 1.5), (15.2, 1.5), (15.2, 3.2), (9.8, 9.0), (9.8, 13.0), (6.2, 15.0), (6.2, 9.0), (0.8, 3.2), (0.8, 1.5)], line),
        Sign::Seek => {
            p.arc(x + 8.5, y + 6.5, 5.5, 1.0, 0.0, 0.52, line);
            p.arc(x + 8.5, y + 6.5, 5.5, 1.0, 0.74, 1.0, line);
            go(&[(12.5, 10.5), (16.0, 14.5)], line);
            p.arc(x + 4.5, y + 11.5, 2.6, 2.0, 0.0, 1.0, accent);
        }
        Sign::Ended => {
            p.arc(x + 6.5, y + 6.5, 5.5, 1.0, 0.0, 1.0, line);
            go(&[(10.5, 10.5), (15.0, 15.0)], line);
            go(&[(4.6, 4.6), (8.4, 8.4)], accent);
            go(&[(8.4, 4.6), (4.6, 8.4)], accent);
        }
        Sign::Details => {
            go(&[(9.5, 2.5), (3.0, 2.5), (1.3, 3.2), (0.6, 4.9), (0.6, 11.1), (1.3, 12.8), (3.0, 13.5), (9.5, 13.5)], line);
            go(&[(9.5, 2.5), (13.0, 2.5), (14.7, 3.2), (15.4, 4.9), (15.4, 11.1), (14.7, 12.8), (13.0, 13.5), (9.5, 13.5), (9.5, 2.5)], accent);
            for v in [5.5, 8.0, 10.5] {
                go(&[(11.4, v), (13.4, v)], accent);
            }
        }
    }
}
