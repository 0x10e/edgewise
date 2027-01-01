//! Menus and words beside the pointer, drawn as Windows 11 draws them.
use crate::look::{sign, Look, Sign};
use smooth_compose::{Align, Gfx, Layer, Painter, TextStyle};
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::cell::Cell;
use std::rc::Rc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    None,
    Glyph(char),
    Sign(Sign),
}
/// Whether it is the one of several that holds, or something that is switched on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    None,
    Dot,
    Tick,
}
pub struct Item<T> {
    pub icon: Icon,
    pub text: String,
    pub keys: &'static str,
    pub mark: Mark,
    pub usable: bool,
    pub what: What<T>,
}
pub enum What<T> {
    Does(T),
    Opens(Vec<Item<T>>),
    Line,
}
impl<T> Item<T> {
    pub fn new(icon: Icon, text: impl Into<String>, does: T) -> Self {
        Item { icon, text: text.into(), keys: "", mark: Mark::None, usable: true, what: What::Does(does) }
    }
    pub fn line() -> Self {
        Item { icon: Icon::None, text: String::new(), keys: "", mark: Mark::None, usable: false, what: What::Line }
    }
    pub fn opens(icon: Icon, text: impl Into<String>, all: Vec<Item<T>>) -> Self {
        Item { icon, text: text.into(), keys: "", mark: Mark::None, usable: !all.is_empty(), what: What::Opens(all) }
    }
    pub fn dot(mut self, on: bool) -> Self {
        self.mark = if on { Mark::Dot } else { Mark::None };
        self
    }
    pub fn tick(mut self, on: bool) -> Self {
        self.mark = if on { Mark::Tick } else { Mark::None };
        self
    }
    pub fn keys(mut self, k: &'static str) -> Self {
        self.keys = k;
        self
    }
    pub fn usable(mut self, on: bool) -> Self {
        self.usable = on;
        self
    }
}

const ROW: f32 = 32.0;
const LINE: f32 = 9.0;
const PAD: f32 = 4.0;

pub fn style(size: f32, color: Color, align: Align) -> TextStyle {
    TextStyle { size, weight: 400, align, color, wrap: false }
}

/// A small window above all others that never takes the keyboard.
struct Popup {
    h: HWND,
    layer: Layer,
    _target: DesktopWindowTarget,
    scale: f32,
}
impl Popup {
    fn new(gfx: &Rc<Gfx>, owner: HWND, look: &Look) -> Result<Popup> {
        unsafe {
            let class = w!("EdgewiseFlyout");
            static ONCE: std::sync::Once = std::sync::Once::new();
            let own = GetModuleHandleW(None)?;
            ONCE.call_once(|| {
                RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(quiet),
                    hInstance: own.into(),
                    lpszClassName: class,
                    style: CS_DROPSHADOW,
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    ..Default::default()
                });
            });
            let h = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP, class, None, WS_POPUP, 0, 0, 1, 1, Some(owner), None, Some(own.into()), None)?;
            let _ = DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND as *const _ as _, 4);
            let dark = BOOL(look.dark as i32);
            let _ = DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, 4);
            let target = gfx.compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(h, false)?;
            let layer = gfx.layer()?;
            target.SetRoot(&layer.visual)?;
            Ok(Popup { h, layer, _target: target, scale: GetDpiForWindow(owner) as f32 / 96.0 })
        }
    }
    /// At this point of the screen, or as near to it as the screen allows. `over`: what it must not cover sideways.
    fn place(&self, x: i32, y: i32, w: f32, h: f32, over: Option<i32>) {
        unsafe {
            let (pw, ph) = ((w * self.scale).ceil() as i32, (h * self.scale).ceil() as i32);
            let r = crate::place::work(x, y);
            let x = match over {
                Some(left) if x + pw > r.right => left - pw,
                _ => x.min(r.right - pw).max(r.left),
            };
            let y = y.min(r.bottom - ph).max(r.top);
            let _ = SetWindowPos(self.h, Some(HWND_TOPMOST), x, y, pw, ph, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
    }
    fn frame(&self) -> RECT {
        let mut r = RECT::default();
        let _ = unsafe { GetWindowRect(self.h, &mut r) };
        r
    }
}
impl Drop for Popup {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.h) };
    }
}
unsafe extern "system" fn quiet(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => DefWindowProcW(h, m, w, l),
    }
}

/// Words about what is under the pointer.
pub struct Tip(Popup);
impl Tip {
    pub fn new(gfx: &Rc<Gfx>, owner: HWND, look: &Look, text: &str, x: i32, y: i32) -> Result<Tip> {
        let p = Popup::new(gfx, owner, look)?;
        let w = gfx.shared.measure(text, 12.0, 400, None).0.ceil() + 18.0;
        p.layer.paint(w, 30.0, p.scale, |q| {
            q.fill(q.area(), 0.0, look.menu);
            q.text(text, q.area(), style(12.0, look.text, Align::Center));
        })?;
        p.place(x - (w * p.scale) as i32 / 2, y, w, 30.0, None);
        Ok(Tip(p))
    }
    pub fn hide(self) {
        drop(self.0);
    }
}

struct Level<'a, T> {
    all: &'a [Item<T>],
    popup: Popup,
    size: (f32, f32),
    hot: Cell<Option<usize>>,
    /// Whether there is a column for marks, and one for signs.
    columns: (bool, bool),
}
impl<'a, T> Level<'a, T> {
    fn new(gfx: &Rc<Gfx>, owner: HWND, look: &Look, all: &'a [Item<T>], x: i32, y: i32, over: Option<i32>) -> Result<Self> {
        let popup = Popup::new(gfx, owner, look)?;
        let columns = (all.iter().any(|i| i.mark != Mark::None), all.iter().any(|i| i.icon != Icon::None));
        let wide = |s: &str, size| gfx.shared.measure(s, size, 400, None).0;
        let text =
            all.iter().map(|i| wide(&i.text, 14.0) + if i.keys.is_empty() { 0.0 } else { 28.0 + wide(i.keys, 12.0) } + if matches!(i.what, What::Opens(_)) { 28.0 } else { 0.0 }).fold(0.0, f32::max);
        let w = (PAD * 2.0 + 22.0 + if columns.0 { 26.0 } else { 0.0 } + if columns.1 { 28.0 } else { 0.0 } + text.ceil() + 10.0).max(150.0);
        let h = PAD * 2.0 + all.iter().map(|i| if matches!(i.what, What::Line) { LINE } else { ROW }).sum::<f32>();
        let l = Level { all, popup, size: (w, h), hot: Cell::new(None), columns };
        l.paint(look)?;
        l.popup.place(x, y, w, h, over);
        Ok(l)
    }
    fn rows(&self) -> impl Iterator<Item = (usize, Rect, &'a Item<T>)> + '_ {
        let mut y = PAD;
        self.all.iter().enumerate().map(move |(n, i)| {
            let h = if matches!(i.what, What::Line) { LINE } else { ROW };
            y += h;
            (n, rect(0.0, y - h, self.size.0, h), i)
        })
    }
    fn paint(&self, look: &Look) -> Result<()> {
        self.popup.layer.paint(self.size.0, self.size.1, self.popup.scale, |p: &mut Painter| {
            p.fill(p.area(), 0.0, look.menu);
            for (n, r, i) in self.rows() {
                if matches!(i.what, What::Line) {
                    p.fill(rect(0.0, r.cy().floor(), r.w, 1.0), 0.0, if look.dark { Color::WHITE.alpha(0.08) } else { Color::BLACK.alpha(0.08) });
                    continue;
                }
                if self.hot.get() == Some(n) && i.usable {
                    p.fill(r.inset(PAD, 2.0), 5.0, look.hover);
                }
                let col = if i.usable { look.text } else { look.faint };
                let mut q = r.inset(PAD + 11.0, 0.0);
                if self.columns.0 {
                    let m = q.cut_left(16.0);
                    q.cut_left(10.0);
                    match i.mark {
                        Mark::Dot => p.circle(m.cx(), m.cy(), 2.5, col),
                        Mark::Tick => p.icon('\u{e73e}', m, 12.0, col),
                        Mark::None => {}
                    }
                }
                if self.columns.1 {
                    let s = q.cut_left(16.0);
                    q.cut_left(12.0);
                    match i.icon {
                        Icon::Glyph(g) => p.icon(g, s, 16.0, col),
                        Icon::Sign(k) => sign(p, k, s, col, if i.usable { look.accent } else { look.faint }),
                        Icon::None => {}
                    }
                }
                if matches!(i.what, What::Opens(_)) {
                    p.icon('\u{e76c}', q.cut_right(12.0), 10.0, col);
                }
                if !i.keys.is_empty() {
                    let w = p.measure(i.keys, 12.0, 400) + 2.0;
                    p.text(i.keys, q.cut_right(w), style(12.0, look.dim, Align::Right));
                }
                p.text(&i.text, q, style(14.0, col, Align::Left));
            }
        })
    }
    /// What is under a point of the screen. `None` outside of it.
    fn at(&self, x: i32, y: i32) -> Option<Option<usize>> {
        let f = self.popup.frame();
        if x < f.left || x >= f.right || y < f.top || y >= f.bottom {
            return None;
        }
        let (u, v) = ((x - f.left) as f32 / self.popup.scale, (y - f.top) as f32 / self.popup.scale);
        Some(self.rows().find(|(_, r, i)| r.contains(u, v) && i.usable).map(|(n, _, _)| n))
    }
    fn light(&self, look: &Look, n: Option<usize>) {
        if self.hot.replace(n) != n {
            let _ = self.paint(look);
        }
    }
    fn step(&self, look: &Look, by: isize) {
        let all = self.all.len() as isize;
        let mut n = self.hot.get().map_or(if by > 0 { -1 } else { all }, |n| n as isize);
        for _ in 0..all {
            n = (n + by).rem_euclid(all);
            if self.all[n as usize].usable {
                return self.light(look, Some(n as usize));
            }
        }
    }
    fn open(&self, gfx: &Rc<Gfx>, owner: HWND, look: &Look, n: usize) -> Option<Level<'a, T>> {
        let What::Opens(all) = &self.all[n].what else { return None };
        let f = self.popup.frame();
        let r = self.rows().find(|r| r.0 == n)?.1;
        let k = self.popup.scale;
        Level::new(gfx, owner, look, all, f.right - (4.0 * k) as i32, f.top + ((r.y - PAD) * k) as i32, Some(f.left + (4.0 * k) as i32)).ok()
    }
}

/// Show a menu with its corner at a point of the screen, and wait until something is chosen or it is left.
pub fn choose<'a, T>(gfx: &Rc<Gfx>, owner: HWND, look: &Look, all: &'a [Item<T>], x: i32, y: i32) -> Option<&'a T> {
    let mut levels = vec![Level::new(gfx, owner, look, all, x, y, None).ok()?];
    unsafe { SetCapture(owner) };
    let mut chosen = None;
    let mut m = MSG::default();
    let at = |m: &MSG| {
        let mut p = POINT { x: (m.lParam.0 & 0xffff) as i16 as i32, y: (m.lParam.0 >> 16) as i16 as i32 };
        let _ = unsafe { ClientToScreen(m.hwnd, &mut p) };
        p
    };
    loop {
        if !unsafe { GetMessageW(&mut m, None, 0, 0) }.as_bool() {
            unsafe { PostQuitMessage(m.wParam.0 as i32) };
            break;
        }
        // Another window has come forward, or something else took the mouse. What the message was about comes after the menu.
        if unsafe { GetCapture() } != owner || m.message == WM_CLOSE {
            if !(WM_MOUSEFIRST..=WM_MOUSELAST).contains(&m.message) && !matches!(m.message, WM_TIMER | WM_PAINT) {
                let _ = unsafe { PostMessageW(Some(m.hwnd), m.message, m.wParam, m.lParam) };
            }
            break;
        }
        match m.message {
            WM_MOUSEMOVE => {
                let p = at(&m);
                let Some((n, hot)) = levels.iter().enumerate().rev().find_map(|(n, l)| l.at(p.x, p.y).map(|h| (n, h))) else { continue };
                if levels[n].hot.get() == hot {
                    continue;
                }
                levels.truncate(n + 1);
                levels[n].light(look, hot);
                if let Some(next) = hot.and_then(|h| levels[n].open(gfx, owner, look, h)) {
                    levels.push(next);
                }
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
                let p = at(&m);
                if !levels.iter().any(|l| l.at(p.x, p.y).is_some()) {
                    break;
                }
            }
            WM_LBUTTONUP => {
                let p = at(&m);
                if let Some(i) = levels.iter().rev().find_map(|l| l.at(p.x, p.y).map(|h| h.map(|h| &l.all[h]))).flatten() {
                    if let What::Does(t) = &i.what {
                        chosen = Some(t);
                        break;
                    }
                }
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let last = &levels[levels.len() - 1];
                match VIRTUAL_KEY(m.wParam.0 as u16) {
                    VK_DOWN | VK_TAB => last.step(look, 1),
                    VK_UP => last.step(look, -1),
                    VK_LEFT if levels.len() > 1 => {
                        levels.pop();
                    }
                    k @ (VK_RIGHT | VK_RETURN | VK_SPACE) => {
                        let Some(n) = last.hot.get() else { continue };
                        if let Some(next) = last.open(gfx, owner, look, n) {
                            next.step(look, 1);
                            levels.push(next);
                        } else if let (true, What::Does(t)) = (k != VK_RIGHT, &last.all[n].what) {
                            chosen = Some(t);
                            break;
                        }
                    }
                    VK_ESCAPE if levels.len() > 1 => {
                        levels.pop();
                    }
                    _ => break,
                }
            }
            WM_KEYUP | WM_SYSKEYUP | WM_CHAR => {}
            _ => unsafe {
                DispatchMessageW(&m);
            },
        }
    }
    drop(levels);
    let _ = unsafe { ReleaseCapture() };
    chosen
}
