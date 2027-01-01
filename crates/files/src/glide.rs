//! The list of files glides. By itself it jumps a few rows with every notch of the wheel, whatever the screen could show in
//! between. Its bar knows places between the rows, though, so the list is led along that, a step with every picture.
use smooth_motion::{Motion, Spring};
use std::cell::Cell;
use std::time::Instant;
use windows::core::BOOL;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Controls::SetScrollInfo;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy)]
struct Way {
    bar: HWND,
    /// Where it is and where it goes, in the units of the bar, and how fast.
    at: f32,
    to: f32,
    speed: f32,
    /// What the bar was told last. Anything else there means that somebody took it.
    told: i32,
    spring: Spring,
    last: Instant,
}
#[derive(Default)]
pub struct Glide(Cell<Option<Way>>);

impl Glide {
    /// A turn of the wheel over this window: 120 is a notch. False when that is for Windows to deal with.
    pub fn wheel(&self, over: HWND, delta: i32, m: &Motion) -> bool {
        let Some(list) = list_at(over) else { return false };
        let Some(bar) = bar_of(list) else { return false };
        let Some(i) = about(bar) else { return false };
        let mut r = RECT::default();
        let _ = unsafe { GetClientRect(list, &mut r) };
        let lines = lines();
        let end = (i.nMax - i.nPage as i32 + 1).max(i.nMin) as f32;
        let page = i.nPage as f32;
        if r.bottom <= 0 || lines == 0 || end <= i.nMin as f32 {
            return false;
        }
        // As far as Windows goes with small rows. In a tall window or with large pictures that would be tiresome.
        let tall = r.bottom as f32;
        let notch = if lines == u32::MAX { tall * 0.9 } else { (lines as f32 * 22.0 * scale(list)).max(tall * 0.13 * lines as f32 / 3.0) };
        let by = -delta as f32 / 120.0 * notch * page / tall;
        let was = self.0.get().filter(|w| w.bar == bar && w.told == i.nPos);
        let (at, to, speed) = was.map_or((i.nPos as f32, i.nPos as f32, 0.0), |w| (w.at, w.to, w.speed));
        let to = (to + by).clamp(i.nMin as f32, end);
        // A touchpad brings its own momentum: a spring on top would trail behind the fingers.
        let spring = m.follow().filter(|_| delta % 120 == 0);
        let mut w = Way { bar, at, to, speed, told: i.nPos, spring: Spring::new(spring.map_or(0.0, |s| s.omega), 1.0), last: was.map_or_else(Instant::now, |w| w.last) };
        if spring.is_none() {
            (w.at, w.speed) = (to, 0.0);
            lead(&mut w);
        }
        self.0.set(spring.map(|_| w));
        true
    }
    /// One picture further. Whether there is more to come.
    pub fn step(&self) -> bool {
        let Some(mut w) = self.0.get() else { return false };
        // The bar was dragged, a key was pressed, or there is another folder now.
        if about(w.bar).is_none_or(|i| i.nPos != w.told) {
            self.0.set(None);
            return false;
        }
        let now = Instant::now();
        let t = (now - w.last).as_secs_f32().min(0.05);
        w.last = now;
        (w.at, w.speed) = w.spring.sample(w.at, w.speed, w.to, t);
        let on = (w.at - w.to).abs() > 1.0 || w.speed.abs() > 20.0;
        if !on {
            w.at = w.to;
        }
        lead(&mut w);
        self.0.set(on.then_some(w));
        on
    }
    pub fn stop(&self) {
        self.0.set(None);
    }
}

/// Put the bar there, and the list with it.
fn lead(w: &mut Way) {
    let to = w.at.round() as i32;
    if to == w.told {
        return;
    }
    unsafe {
        let i = SCROLLINFO { cbSize: size_of::<SCROLLINFO>() as u32, fMask: SIF_POS, nPos: to, ..Default::default() };
        SetScrollInfo(w.bar, SB_CTL, &i, false);
        if let Ok(p) = GetParent(w.bar) {
            SendMessageW(p, WM_VSCROLL, Some(WPARAM((to as usize & 0xffff) << 16 | SB_THUMBPOSITION.0 as usize)), Some(LPARAM(w.bar.0 as isize)));
        }
        w.told = about(w.bar).map_or(to, |i| i.nPos);
    }
}
fn about(bar: HWND) -> Option<SCROLLINFO> {
    let mut i = SCROLLINFO { cbSize: size_of::<SCROLLINFO>() as u32, fMask: SIF_RANGE | SIF_PAGE | SIF_POS, ..Default::default() };
    unsafe { GetScrollInfo(bar, SB_CTL, &mut i).ok()? };
    Some(i)
}
pub fn is(h: HWND, class: &str) -> bool {
    let mut c = [0u16; 32];
    let n = unsafe { GetClassNameW(h, &mut c) } as usize;
    c[..n].iter().copied().eq(class.encode_utf16())
}
/// The list of files that a window is, or is in.
pub fn list_at(h: HWND) -> Option<HWND> {
    let mut h = h;
    for _ in 0..4 {
        if is(h, "DirectUIHWND") {
            let over = unsafe { GetParent(h) }.ok()?;
            return is(over, "SHELLDLL_DefView").then_some(h);
        }
        h = unsafe { GetParent(h) }.ok()?;
    }
    None
}
/// Its bar at the side, if there is more than what fits.
fn bar_of(list: HWND) -> Option<HWND> {
    unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
        let up = GetWindowLongW(h, GWL_STYLE) as u32;
        if up & SBS_VERT as u32 != 0 && up & WS_VISIBLE.0 != 0 && is(h, "ScrollBar") && IsWindowVisible(h).as_bool() {
            *(out.0 as *mut Option<HWND>) = Some(h);
            return false.into();
        }
        true.into()
    }
    let mut out = None;
    let _ = unsafe { EnumChildWindows(Some(list), Some(each), LPARAM(&mut out as *mut _ as isize)) };
    out
}
fn scale(h: HWND) -> f32 {
    unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(h) as f32 / 96.0 }
}
/// How many rows a notch is, as set in Windows. The most there can be stands for a whole page.
fn lines() -> u32 {
    let mut n = 3u32;
    let _ = unsafe { SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, Some(&mut n as *mut _ as _), Default::default()) };
    n
}
