//! Where the window was, what it showed, and what people type into it.
use smooth_platform::util;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const KEY: &str = r"Software\Edgewise\Files";

pub fn flag(name: &str, or: bool) -> bool {
    util::reg_u32(HKEY_CURRENT_USER, KEY, name).map_or(or, |v| v != 0)
}
pub fn set_flag(name: &str, on: bool) {
    let _ = util::reg_set_u32(HKEY_CURRENT_USER, KEY, name, on as u32);
}

/// What is set in the options of the File Explorer.
pub const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";

/// Whether the rows are close together. It holds for all windows, those of the File Explorer as well, so they all hear of it.
pub fn compact() -> bool {
    util::reg_u32(HKEY_CURRENT_USER, ADVANCED, "UseCompactMode") == Some(1)
}
pub fn set_compact(on: bool) {
    let _ = util::reg_set_u32(HKEY_CURRENT_USER, ADVANCED, "UseCompactMode", on as u32);
    let _ = unsafe { SendNotifyMessageW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(w!("ShellState").0 as isize)) };
}

pub fn number(name: &str, or: u32) -> u32 {
    util::reg_u32(HKEY_CURRENT_USER, KEY, name).unwrap_or(or)
}
pub fn set_number(name: &str, v: u32) {
    let _ = util::reg_set_u32(HKEY_CURRENT_USER, KEY, name, v);
}

/// For trying things out: windows go to this point, on a screen or not, and nothing is remembered.
fn aside() -> Option<(i32, i32)> {
    let v = std::env::var("EDGEWISE_PLACE").ok()?;
    let (x, y) = v.split_once(',')?;
    Some((x.parse().ok()?, y.parse().ok()?))
}
/// Where the next window goes, and whether it fills the screen: where the last one was, a step beside one that is still there.
pub fn last() -> (RECT, bool) {
    if let Some(a) = again().filter(|a| a.place.right > a.place.left) {
        return (a.place, a.big);
    }
    if let Some((x, y)) = aside() {
        return (RECT { left: x, top: y, right: x + 1200, bottom: y + 700 }, false);
    }
    unsafe {
        let b = util::reg_bytes(HKEY_CURRENT_USER, KEY, "place").filter(|b| b.len() == 20);
        let n = |i: usize| b.as_ref().map(|b| i32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]));
        let kept = || Some((RECT { left: n(0)?, top: n(1)?, right: n(2)?, bottom: n(3)? }, n(4)? != 0));
        let (mut r, big) = kept().filter(|(r, _)| r.right - r.left > 200 && r.bottom - r.top > 150).unwrap_or_else(|| {
            let (x, y) = util::cursor();
            let w = work(x, y);
            let (cw, ch) = ((w.right - w.left) * 62 / 100, (w.bottom - w.top) * 68 / 100);
            let (x, y) = ((w.left + w.right - cw) / 2, (w.top + w.bottom - ch) / 2);
            (RECT { left: x, top: y, right: x + cw, bottom: y + ch }, false)
        });
        if let Ok(h) = FindWindowW(w!("EdgewiseFiles"), None) {
            let mut o = RECT::default();
            if GetWindowRect(h, &mut o).is_ok() && !IsIconic(h).as_bool() && !IsZoomed(h).as_bool() {
                let (w, h) = (r.right - r.left, r.bottom - r.top);
                r = RECT { left: o.left + 26, top: o.top + 26, right: o.left + 26 + w, bottom: o.top + 26 + h };
            }
        }
        // A screen that is gone, or a window that wanders off it.
        let w = work((r.left + r.right) / 2, r.top + 10);
        let (cw, ch) = ((r.right - r.left).min(w.right - w.left), (r.bottom - r.top).min(w.bottom - w.top));
        let (x, y) = (r.left.clamp(w.left, w.right - cw), r.top.clamp(w.top, w.bottom - ch));
        (RECT { left: x, top: y, right: x + cw, bottom: y + ch }, big)
    }
}
/// The part of the screen there that windows may use.
pub fn work(x: i32, y: i32) -> RECT {
    if aside().is_some() {
        return RECT { left: -30000, top: -30000, right: 30000, bottom: 30000 };
    }
    unsafe {
        let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST), &mut m);
        m.rcWork
    }
}
pub fn remember(h: HWND) {
    if let Some((r, big)) = placed(h).filter(|_| aside().is_none()) {
        let b: Vec<u8> = [r.left, r.top, r.right, r.bottom, big as i32].iter().flat_map(|v| v.to_le_bytes()).collect();
        let _ = util::reg_set_bytes(HKEY_CURRENT_USER, KEY, "place", &b);
    }
}
/// Where a window is when it does not fill the screen, and whether it does.
fn placed(h: HWND) -> Option<(RECT, bool)> {
    unsafe {
        let mut r = RECT::default();
        let big = IsZoomed(h).as_bool();
        if big || IsIconic(h).as_bool() {
            let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            GetWindowPlacement(h, &mut p).ok()?;
            // That counts from the work area.
            let w = work(p.rcNormalPosition.left, p.rcNormalPosition.top);
            let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m);
            let (x, y) = (w.left - m.rcMonitor.left, w.top - m.rcMonitor.top);
            let n = p.rcNormalPosition;
            r = RECT { left: n.left + x, top: n.top + y, right: n.right + x, bottom: n.bottom + y };
        } else {
            GetWindowRect(h, &mut r).ok()?;
        }
        Some((r, big))
    }
}

/// A window that was open when Windows was shut down.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Again {
    pub place: RECT,
    pub big: bool,
    /// The tab that was open, and where each of them was.
    pub at: usize,
    pub tabs: Vec<String>,
}
impl Again {
    fn write(&self) -> String {
        let r = self.place;
        let head = [r.left, r.top, r.right, r.bottom, self.big as i32, self.at as i32].map(|n| n.to_string()).join(",");
        std::iter::once(&head).chain(&self.tabs).cloned().collect::<Vec<_>>().join("\n")
    }
    fn read(text: &str) -> Option<Again> {
        let mut l = text.lines();
        let n: Vec<i32> = l.next()?.split(',').filter_map(|n| n.parse().ok()).collect();
        let [left, top, right, bottom, big, at] = n[..] else { return None };
        Some(Again { place: RECT { left, top, right, bottom }, big: big != 0, at: at.max(0) as usize, tabs: l.map(String::from).collect() })
    }
}
/// In front of the number of such a window.
pub const AGAIN: &str = "/again,";
const ONCE: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
static BACK: std::sync::OnceLock<Again> = std::sync::OnceLock::new();
/// What this window was, if it is one that comes back.
pub fn again() -> Option<Again> {
    BACK.get().cloned()
}
/// Let this window come back after the next start, for those who have the File Explorer do that.
pub fn keep_open(h: HWND, at: usize, tabs: &[String]) {
    let on = util::reg_u32(HKEY_CURRENT_USER, ADVANCED, "PersistBrowsers") == Some(1);
    let (Some((place, big)), Ok(own), true) = (placed(h), std::env::current_exe(), on) else { return };
    let name = format!("again-{}", std::process::id());
    // Windows runs only short commands at its start, so the folders are kept elsewhere.
    let _ = util::reg_set_text(HKEY_CURRENT_USER, KEY, &name, &Again { place, big, at, tabs: tabs.to_vec() }.write());
    let _ = util::reg_set_text(HKEY_CURRENT_USER, ONCE, &format!("Edgewise{name}"), &format!("\"{}\" {} {AGAIN}{}", own.display(), crate::OPTION, std::process::id()));
}
/// The folders of the window with this number, which is this one from now on. They come back once.
pub fn come_back(id: &str) -> Vec<String> {
    let name = format!("again-{id}");
    let Some(a) = util::reg_text(HKEY_CURRENT_USER, KEY, &name).and_then(|t| Again::read(&t)) else { return vec![] };
    util::reg_delete(HKEY_CURRENT_USER, KEY, &name);
    BACK.get_or_init(|| a).tabs.clone()
}

/// An address as people type it: with variables, with quotes, or a drive without its stroke.
pub fn expand(text: &str) -> String {
    let t = text.trim().trim_matches('"');
    let mut b = [0u16; 4096];
    let n = unsafe { ExpandEnvironmentStringsW(&HSTRING::from(t), Some(&mut b)) } as usize;
    let t = if n > 1 && n <= b.len() { String::from_utf16_lossy(&b[..n - 1]) } else { t.to_string() };
    match t.as_bytes() {
        [d, b':'] if d.is_ascii_alphabetic() => t + "\\",
        _ => t,
    }
}
/// A program and what it is given. A path that is there counts as one, blanks and all.
pub fn command(text: &str) -> (String, String) {
    if std::path::Path::new(text).exists() || text.contains("://") {
        return (text.into(), String::new());
    }
    match text.split_once(' ') {
        Some((a, b)) => (a.into(), b.trim().into()),
        None => (text.into(), String::new()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drive_gets_its_stroke() {
        // `"C:\"` is how Windows hands over a drive, and the last quote counts as part of it then.
        for s in ["C:", "C:\"", "\"C:", " c: "] {
            assert_eq!(expand(s).to_uppercase(), "C:\\", "{s}");
        }
        assert_eq!(expand(r#""D:\a b""#), r"D:\a b");
        assert!(expand("%windir%").to_lowercase().ends_with("windows"));
    }
    #[test]
    fn a_window_is_written_down_and_read() {
        let a = Again { place: RECT { left: -1900, top: 5, right: -700, bottom: 705 }, big: true, at: 1, tabs: vec![r"C:\a b".into(), "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}".into()] };
        assert_eq!(Again::read(&a.write()), Some(a));
        assert!(Again::read("").is_none() && Again::read("1,2,x").is_none());
    }
    #[test]
    fn programs_are_told_from_paths() {
        assert_eq!(command("cmd /k dir"), ("cmd".into(), "/k dir".into()));
        assert_eq!(command("https://example.org/a b"), ("https://example.org/a b".into(), String::new()));
        assert_eq!(command(r"C:\Program Files"), (r"C:\Program Files".into(), String::new()));
    }
}
