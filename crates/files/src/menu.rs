//! What Windows and the programs on it offer for files, read from the menu that Windows would show for them.
use smooth_compose::Bitmap;
use smooth_platform::{image, util};
use std::rc::Rc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Ole::{IObjectWithSite, OleInitialize, OleUninitialize};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Entry {
    pub id: u32,
    /// The name every menu knows it by, in small letters. Many have none.
    pub verb: String,
    pub text: String,
    /// Ready for the screen.
    pub icon: Option<Rc<Bitmap>>,
    pub usable: bool,
    /// What opens beside it, and at which place it stands.
    pub sub: Option<(HMENU, u32)>,
}
impl Entry {
    pub fn opens(&self) -> bool {
        self.sub.is_some()
    }
}
/// Such a menu, as long as something may be chosen from it.
pub struct Menu {
    m: IContextMenu,
    menu: HMENU,
    h: HWND,
    pub all: Vec<Entry>,
}
impl Menu {
    /// For what is selected, or for the folder itself.
    pub fn new(v: &IShellView, selected: bool) -> Result<Menu> {
        unsafe {
            let m: IContextMenu = v.GetItemObject(if selected { SVGIO_SELECTION } else { SVGIO_BACKGROUND })?;
            // Through the view what is new is selected and waits for its name.
            let _ = m.cast::<IObjectWithSite>().and_then(|s| s.SetSite(v));
            let how = if selected { CMF_EXPLORE | CMF_CANRENAME | CMF_ITEMMENU } else { CMF_NORMAL };
            Menu::of(m, v.GetWindow()?, how)
        }
    }
    /// For something that is not among the files of the view.
    pub fn for_item(i: &IShellItem, h: HWND) -> Result<Menu> {
        Menu::of(unsafe { i.BindToHandler(None, &BHID_SFUIObject)? }, h, CMF_EXPLORE | CMF_ITEMMENU)
    }
    fn of(m: IContextMenu, h: HWND, how: u32) -> Result<Menu> {
        unsafe {
            let mut f = Menu { m, menu: CreatePopupMenu()?, h, all: vec![] };
            let _ = f.m.QueryContextMenu(f.menu, 0, 1, 0x7fff, how);
            f.all = f.list(f.menu);
            Ok(f)
        }
    }
    pub fn find(&self, verb: &str) -> Option<&Entry> {
        self.all.iter().find(|e| e.verb == verb)
    }
    /// What opens beside an entry. It is filled when it is about to open.
    pub fn inside(&self, sub: Option<(HMENU, u32)>) -> Vec<Entry> {
        let Some((sub, at)) = sub else { return vec![] };
        let _ = self.m.cast::<IContextMenu2>().and_then(|m| unsafe { m.HandleMenuMsg(WM_INITMENUPOPUP, WPARAM(sub.0 as usize), LPARAM(at as isize)) });
        self.list(sub)
    }
    fn list(&self, menu: HMENU) -> Vec<Entry> {
        let count = unsafe { GetMenuItemCount(Some(menu)) }.max(0) as u32;
        (0..count).filter_map(|at| self.entry(menu, at)).collect()
    }
    fn entry(&self, menu: HMENU, at: u32) -> Option<Entry> {
        let mut b = [0u16; 200];
        let mask = MIIM_ID | MIIM_STRING | MIIM_FTYPE | MIIM_SUBMENU | MIIM_BITMAP | MIIM_STATE;
        let mut i = MENUITEMINFOW { cbSize: size_of::<MENUITEMINFOW>() as u32, fMask: mask, dwTypeData: PWSTR(b.as_mut_ptr()), cch: 199, ..Default::default() };
        unsafe { GetMenuItemInfoW(menu, at, true, &mut i).ok()? };
        let text = crate::words::plain(&String::from_utf16_lossy(&b[..(i.cch as usize).min(199)]));
        if text.is_empty() || i.fType.contains(MFT_SEPARATOR) {
            return None;
        }
        // The first few numbers stand for signs of Windows.
        let icon = (i.hbmpItem.0 as usize > 12).then(|| image::from_hbitmap(i.hbmpItem)).flatten();
        Some(Entry {
            id: i.wID,
            verb: self.verb(i.wID).to_lowercase(),
            text,
            icon: icon.map(|p| Bitmap::new(p.w, p.h, p.bgra)),
            usable: !i.fState.contains(MFS_DISABLED),
            sub: (!i.hSubMenu.is_invalid()).then_some((i.hSubMenu, at)),
        })
    }
    fn verb(&self, id: u32) -> String {
        let mut b = [0u16; 100];
        if id == 0 || id > 0x7fff || unsafe { self.m.GetCommandString(id as usize - 1, GCS_VERBW, None, PSTR(b.as_mut_ptr() as _), 100) }.is_err() {
            return String::new();
        }
        String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)])
    }
    /// All of it, as menus were before Windows 11.
    pub fn show(&self, owner: HWND, p: POINT) {
        unsafe {
            // What opens beside it is filled and drawn by whoever put it there.
            let _ = SetWindowSubclass(owner, Some(pass), 9, &self.m as *const _ as usize);
            let id = TrackPopupMenuEx(self.menu, TPM_RETURNCMD.0 | TPM_RIGHTBUTTON.0, p.x, p.y, owner, None).0;
            let _ = RemoveWindowSubclass(owner, Some(pass), 9);
            if id > 0 {
                self.run(id as u32);
            }
        }
    }
    pub fn run(&self, id: u32) {
        let i = CMINVOKECOMMANDINFO { cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32, hwnd: self.h, lpVerb: PCSTR((id as usize - 1) as *const u8), nShow: SW_SHOWNORMAL.0, ..Default::default() };
        let _ = unsafe { self.m.InvokeCommand(&i) };
    }
}
impl Drop for Menu {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.menu);
            let _ = self.m.cast::<IObjectWithSite>().and_then(|s| s.SetSite(None));
        }
    }
}
unsafe extern "system" fn pass(h: HWND, m: u32, w: WPARAM, l: LPARAM, _: usize, menu: usize) -> LRESULT {
    if matches!(m, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR) {
        let it = &*(menu as *const IContextMenu);
        let mut r = LRESULT(0);
        if it.cast::<IContextMenu3>().and_then(|i| i.HandleMenuMsg2(m, w, l, Some(&mut r))).or_else(|_| it.cast::<IContextMenu2>()?.HandleMenuMsg(m, w, l)).is_ok() {
            return if m == WM_MENUCHAR { r } else { LRESULT(1) };
        }
    }
    DefSubclassProc(h, m, w, l)
}
/// The first menu takes Windows several times as long as the others, and lacks what apps from the Store add. So this is asked
/// for what nobody sees: on a thread of its own, which brings most of it, and here as soon as nobody would notice.
pub fn warm_up() {
    for p in [util::system(""), util::system("notepad.exe")] {
        let _ = crate::browser::item(&p).and_then(|i| unsafe { i.BindToHandler(None, &BHID_SFUIObject) }).and_then(|m| Menu::of(m, HWND::default(), CMF_EXPLORE));
    }
}
pub fn warm_up_aside() {
    let _ = std::thread::Builder::new().name("menus".into()).spawn(|| unsafe {
        if OleInitialize(None).is_ok() {
            warm_up();
            OleUninitialize();
        }
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_file_has_what_everybody_needs() {
        unsafe {
            let _ = windows::Win32::System::Ole::OleInitialize(None);
            let i = crate::browser::item(&smooth_platform::util::system("notepad.exe")).unwrap();
            let m = Menu::of(i.BindToHandler(None, &BHID_SFUIObject).unwrap(), HWND::default(), CMF_EXPLORE | CMF_CANRENAME | CMF_ITEMMENU).unwrap();
            for v in ["open", "copy", "properties"] {
                assert!(m.find(v).is_some_and(|e| !e.text.is_empty() && !e.opens()), "{v}");
            }
        }
    }
}
