//! The folder view of Windows and its navigation pane, the same parts the File Explorer is made of. Menus, renaming, dragging,
//! columns, pictures of files and everything else in them is therefore what it always was.
use crate::menu::Menu;
use crate::search::Search;
use crate::sift::Sift;
use crate::words::Words;
use smooth_platform::util;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::IDispatch;
use windows::Win32::System::Com::StructuredStorage::IPropertyBag;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::{IDropTarget, IObjectWithSite, DROPEFFECT_COPY};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::SystemServices::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{AccessibleObjectFromWindow, IAccessible};
use windows::Win32::UI::Controls::{NMHDR, NM_RCLICK, TVGN_DROPHILITE, TVM_GETITEMRECT, TVM_GETNEXTITEM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_SHIFT};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// What a tab tells the window, as a message with the number of the tab.
pub const TOLD: u32 = WM_APP + 1;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(isize)]
pub enum Told {
    /// It has gone to another folder.
    Arrived,
    Selected,
    /// Somebody opens what is selected.
    Opens,
    /// The search has something.
    Found,
    /// It is about to go to another folder, and still shows this one.
    Leaves,
    /// It could not go there.
    Stays,
}

pub const HOME: &str = "shell:::{f874310e-b6b7-47dc-bc84-b9e6b38f5903}";
pub const THIS_PC: &str = "shell:::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";
/// A folder of Windows that lies nowhere and holds what is put into it.
const RESULTS: &str = "shell:::{2965e715-eb66-4719-b53f-1672673bbefa}";
/// Where the folder view looks up what its window is like.
const LOOKS: GUID = GUID::from_u128(0xa3b24a0a_7b68_448d_9979_c700059c3ad1);

/// What a folder leaves out, by the endings of the names; nothing for none.
pub type Filter = &'static [&'static str];

/// What goes for all tabs of a window.
#[derive(Default)]
pub struct Ways {
    pub tree: Cell<bool>,
    pub preview: Cell<bool>,
    pub details: Cell<bool>,
    pub filter: Cell<Filter>,
}

/// The looks a folder can have, from the smallest to the largest.
const ZOOM: [(FOLDERVIEWMODE, i32); 13] = [
    (FVM_CONTENT, 32),
    (FVM_TILE, 48),
    (FVM_DETAILS, 16),
    (FVM_LIST, 16),
    (FVM_SMALLICON, 16),
    (FVM_ICON, 48),
    (FVM_ICON, 64),
    (FVM_ICON, 80),
    (FVM_ICON, 96),
    (FVM_ICON, 128),
    (FVM_ICON, 160),
    (FVM_ICON, 192),
    (FVM_ICON, 256),
];

/// Names of kinds of files the filter knows, in the order of the File Explorer: the number of its name, and the endings.
pub const KINDS: [(u32, Filter); 6] = [
    (50293, &["doc", "docx", "docm", "dot", "dotx", "rtf", "odt"]),
    (50294, &["xls", "xlsx", "xlsm", "xlsb", "csv", "ods"]),
    (50295, &["ppt", "pptx", "pptm", "pps", "ppsx", "odp"]),
    (50314, &["pdf"]),
    (50296, &["png", "jpg", "jpeg", "gif", "bmp", "webp", "tif", "tiff", "heic", "svg", "ico", "avif", "raw", "dng"]),
    (50313, &["mp4", "mkv", "avi", "mov", "wmv", "webm", "m4v", "mpg", "mpeg", "ts", "3gp"]),
];
/// Whether a file with that name passes.
pub fn passes(filter: Filter, name: &str) -> bool {
    filter.is_empty() || name.rsplit_once('.').is_some_and(|(_, e)| filter.iter().any(|f| e.eq_ignore_ascii_case(f)))
}

#[implement(IServiceProvider, IExplorerPaneVisibility, IExplorerBrowserEvents, ICommDlgBrowser3)]
struct Site {
    frame: HWND,
    tab: usize,
    ways: Rc<Ways>,
}
impl Site {
    fn tell(&self, what: Told) {
        let _ = unsafe { PostMessageW(Some(self.frame), TOLD, WPARAM(self.tab), LPARAM(what as isize)) };
    }
}
impl IServiceProvider_Impl for Site_Impl {
    fn QueryService(&self, service: *const GUID, riid: *const GUID, out: *mut *mut core::ffi::c_void) -> Result<()> {
        unsafe {
            // What the headers call `SID_ExplorerPaneVisibility` and `SID_SExplorerBrowserFrame`.
            if [IExplorerPaneVisibility::IID, ICommDlgBrowser::IID].contains(&*service) {
                let me: IUnknown = self.to_interface();
                return me.query(riid, out).ok();
            }
            *out = std::ptr::null_mut();
        }
        Err(E_NOINTERFACE.into())
    }
}
impl IExplorerPaneVisibility_Impl for Site_Impl {
    fn GetPaneState(&self, pane: *const GUID) -> Result<u32> {
        let on = match unsafe { *pane } {
            p if p == EP_NavPane => self.ways.tree.get(),
            p if p == EP_PreviewPane => self.ways.preview.get(),
            p if p == EP_DetailsPane => self.ways.details.get(),
            p => p == EP_StatusBar && util::reg_u32(HKEY_CURRENT_USER, crate::place::ADVANCED, "ShowStatusBar") != Some(0),
        };
        Ok((if on { EPS_DEFAULT_ON } else { EPS_DEFAULT_OFF }.0 | EPS_FORCE.0) as u32)
    }
}
impl IExplorerBrowserEvents_Impl for Site_Impl {
    fn OnNavigationPending(&self, _: *const ITEMIDLIST) -> Result<()> {
        // Right now, while it can still be seen.
        unsafe { SendMessageW(self.frame, TOLD, Some(WPARAM(self.tab)), Some(LPARAM(Told::Leaves as isize))) };
        Ok(())
    }
    fn OnViewCreated(&self, view: Ref<IShellView>) -> Result<()> {
        if let Some(h) = view.as_ref().and_then(|v| unsafe { v.GetWindow() }.ok()) {
            let _ = unsafe { SetWindowSubclass(h, Some(asked), 1, self.frame.0 as usize) };
        }
        Ok(())
    }
    fn OnNavigationComplete(&self, _: *const ITEMIDLIST) -> Result<()> {
        self.tell(Told::Arrived);
        Ok(())
    }
    fn OnNavigationFailed(&self, _: *const ITEMIDLIST) -> Result<()> {
        self.tell(Told::Stays);
        Ok(())
    }
}
thread_local! {
    /// Whether the older menu is asked for.
    static CLASSIC: Cell<bool> = const { Cell::new(false) };
}
const ZIP: GUID = GUID::from_u128(0x888dca60_fc0a_11cf_8f0f_00c04fd7d062);
/// The right button was pressed on the files of the tab in front, or on the tree. The window gets it with where that was, and
/// which window of Windows would have shown a menu.
pub const CONTEXT: u32 = WM_APP + 4;
/// Before the view shows its menu. Only Windows 11 has another one than that, and some people have gone back to it.
unsafe extern "system" fn asked(h: HWND, m: u32, w: WPARAM, l: LPARAM, _: usize, frame: usize) -> LRESULT {
    // The tree does not wait for that message.
    let tree = m == WM_NOTIFY && (*(l.0 as *const NMHDR)).code == NM_RCLICK;
    if (m == WM_CONTEXTMENU || tree) && !CLASSIC.get() && util::win11() && GetKeyState(VK_SHIFT.0 as i32) >= 0 && !older() {
        if tree {
            // Beside the names it has a menu about itself. What was hit is lit up while the button is down.
            let from = (*(l.0 as *const NMHDR)).hwndFrom;
            let hit = SendMessageW(from, TVM_GETNEXTITEM, Some(WPARAM(TVGN_DROPHILITE as usize)), None).0;
            // The place to fill in begins with what it is for.
            let mut r = RECT::default();
            (&mut r as *mut _ as *mut isize).write_unaligned(hit);
            if hit == 0 || SendMessageW(from, TVM_GETITEMRECT, Some(WPARAM(0)), Some(LPARAM(&mut r as *mut _ as isize))).0 == 0 {
                return DefSubclassProc(h, m, w, l);
            }
            let (at, mut c) = (GetMessagePos(), [POINT { x: r.left, y: r.top }, POINT { x: r.right - 1, y: r.bottom - 1 }]);
            windows::Win32::Graphics::Gdi::MapWindowPoints(Some(from), None, &mut c);
            let (x, y) = ((at as i16 as i32).clamp(c[0].x, c[1].x), ((at >> 16) as i16 as i32).clamp(c[0].y, c[1].y));
            let _ = PostMessageW(Some(HWND(frame as _)), CONTEXT, WPARAM(h.0 as usize), LPARAM((x & 0xffff | y << 16) as isize));
            return LRESULT(1);
        }
        let _ = PostMessageW(Some(HWND(frame as _)), CONTEXT, WPARAM(h.0 as usize), l);
        return LRESULT(0);
    }
    DefSubclassProc(h, m, w, l)
}
/// The older menu of Windows, where the right button was pressed.
pub fn classic(h: HWND, at: LPARAM) {
    CLASSIC.set(true);
    unsafe { SendMessageW(h, WM_CONTEXTMENU, Some(WPARAM(h.0 as usize)), Some(at)) };
    CLASSIC.set(false);
}
/// Whether the older menu is switched on for all of Windows, with the well-known empty entry in the registry.
fn older() -> bool {
    util::reg_text(HKEY_CURRENT_USER, r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\InprocServer32", "").is_some_and(|t| t.is_empty())
}
/// "Do what you always do."
fn as_ever() -> Result<()> {
    Err(S_FALSE.into())
}
impl ICommDlgBrowser_Impl for Site_Impl {
    fn OnDefaultCommand(&self, view: Ref<IShellView>) -> Result<()> {
        // A folder opens right here, whichever program folders belong to. Everything else is up to Windows.
        let all = view.as_ref().and_then(|v| v.cast::<IFolderView2>().ok()).map(|v| folders_among(&v)).unwrap_or_default();
        if all.is_empty() {
            return as_ever();
        }
        self.tell(Told::Opens);
        Ok(())
    }
    fn OnStateChange(&self, _: Ref<IShellView>, change: u32) -> Result<()> {
        if change == CDBOSC_SELCHANGE {
            self.tell(Told::Selected);
        }
        Ok(())
    }
    fn IncludeObject(&self, view: Ref<IShellView>, item: *const ITEMIDLIST) -> Result<()> {
        let filter = self.ways.filter.get();
        if filter.is_empty() {
            return Ok(());
        }
        let known = || -> Option<bool> {
            unsafe {
                let folder: IShellFolder = view.as_ref()?.cast::<IFolderView>().ok()?.GetFolder().ok()?;
                let mut about = SFGAO_FOLDER.0 | SFGAO_STREAM.0;
                folder.GetAttributesOf(&[item], &mut about).ok()?;
                if about & SFGAO_FOLDER.0 != 0 && about & SFGAO_STREAM.0 == 0 {
                    return Some(true);
                }
                let mut name = Common::STRRET::default();
                folder.GetDisplayNameOf(item, SHGDNF(SHGDN_INFOLDER.0 | SHGDN_FORPARSING.0), &mut name).ok()?;
                let mut text = PWSTR::null();
                StrRetToStrW(&mut name, Some(item), &mut text).ok()?;
                Some(passes(filter, &util::take(text)))
            }
        };
        if known().unwrap_or(true) {
            Ok(())
        } else {
            as_ever()
        }
    }
}
impl ICommDlgBrowser2_Impl for Site_Impl {
    fn Notify(&self, _: Ref<IShellView>, _: u32) -> Result<()> {
        as_ever()
    }
    fn GetDefaultMenuText(&self, _: Ref<IShellView>, _: PWSTR, _: i32) -> Result<()> {
        as_ever()
    }
    fn GetViewFlags(&self) -> Result<u32> {
        // This is no dialog where something is to be chosen.
        Ok(CDB2GVF_NOSELECTVERB)
    }
}
impl ICommDlgBrowser3_Impl for Site_Impl {
    fn OnColumnClicked(&self, _: Ref<IShellView>, _: i32) -> Result<()> {
        as_ever()
    }
    fn GetCurrentFilter(&self, _: PWSTR, _: i32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn OnPreViewCreated(&self, _: Ref<IShellView>) -> Result<()> {
        Ok(())
    }
}

/// What is selected, if all of it is folders, or archives that Windows itself looks into.
fn folders_among(v: &IFolderView2) -> Vec<IShellItem> {
    unsafe {
        let Ok(all) = v.Items::<IShellItemArray>(SVGIO_SELECTION) else { return vec![] };
        // More tabs than this nobody wants to open at once.
        let n = all.GetCount().unwrap_or(0);
        (0..n).filter(|_| n <= 20).map(|i| all.GetItemAt(i).ok().and_then(|i| folder(&i).or_else(|| archive(&i)))).collect::<Option<_>>().unwrap_or_default()
    }
}
/// The folder that is selected, if it is the only thing that is.
fn folder_among(v: &IFolderView2) -> Option<IShellItem> {
    unsafe {
        let all: IShellItemArray = v.Items(SVGIO_SELECTION).ok()?;
        (all.GetCount().ok()? == 1).then_some(())?;
        folder(&all.GetItemAt(0).ok()?)
    }
}
fn archive(i: &IShellItem) -> Option<IShellItem> {
    can(i, SFGAO_FOLDER | SFGAO_STREAM).then_some(())?;
    let path = name(i, SIGDN_FILESYSPATH);
    let (mut b, mut n) = ([0u16; 260], 260);
    let ending = HSTRING::from(&path[path.rfind('.')?..]);
    unsafe { AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_EXECUTABLE, &ending, w!("open"), Some(PWSTR(b.as_mut_ptr())), &mut n).ok().ok()? };
    util::text(&b).to_lowercase().ends_with("\\explorer.exe").then(|| i.clone())
}
/// The folder something is or leads to.
fn folder(one: &IShellItem) -> Option<IShellItem> {
    unsafe {
        let about = one.GetAttributes(SFGAO_FOLDER | SFGAO_STREAM | SFGAO_BROWSABLE | SFGAO_LINK).unwrap_or_default();
        // A link to a folder leads there too, and an archive counts as a file.
        if about.contains(SFGAO_LINK) {
            let to: IShellItem = one.BindToHandler(None, &BHID_LinkTargetItem).ok()?;
            return to.GetAttributes(SFGAO_FOLDER | SFGAO_STREAM).ok().filter(|a| a.contains(SFGAO_FOLDER) && !a.contains(SFGAO_STREAM)).map(|_| to);
        }
        (about.contains(SFGAO_FOLDER) && !about.contains(SFGAO_STREAM)).then(|| one.clone())
    }
}

/// The name of something as people read it, or the one that leads back to it.
pub fn name(i: &IShellItem, how: SIGDN) -> String {
    unsafe { i.GetDisplayName(how).map(util::take).unwrap_or_default() }
}
pub fn item(path: &str) -> Result<IShellItem> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }
}
/// Whether that much can be done with something. An empty answer means no.
pub fn can(i: &IShellItem, what: SFGAO_FLAGS) -> bool {
    unsafe { i.GetAttributes(what).is_ok_and(|a| a.contains(what)) }
}

/// One way to sort or to group by.
pub struct Column {
    pub key: PROPERTYKEY,
    pub name: String,
}

/// What Windows brings along, until it is dropped.
struct Pane {
    it: IExplorerBrowser,
    cookie: u32,
}
impl Pane {
    fn new(site: Site, r: RECT) -> Result<Pane> {
        unsafe {
            let it: IExplorerBrowser = CoCreateInstance(&ExplorerBrowser, None, CLSCTX_INPROC_SERVER)?;
            let frame = site.frame;
            let site: IServiceProvider = site.into();
            it.cast::<IObjectWithSite>()?.SetSite(&site)?;
            it.SetOptions(EBO_SHOWFRAMES | EBO_NOBORDER)?;
            let how = FOLDERSETTINGS { ViewMode: FVM_AUTO.0 as u32, fFlags: FWF_NOHEADERINALLVIEWS.0 as u32 };
            it.Initialize(frame, &r, Some(&how))?;
            // What was found stays white in the dark for windows from before there was a ribbon.
            if let Ok(b) = it.cast::<IServiceProvider>().and_then(|s| s.QueryService::<IPropertyBag>(&LOOKS)) {
                let _ = b.Write(w!("RibbonVisible"), &VARIANT::from(true));
            }
            let cookie = it.Advise(&site.cast::<IExplorerBrowserEvents>()?)?;
            Ok(Pane { it, cookie })
        }
    }
    fn window(&self) -> Option<HWND> {
        unsafe { self.it.cast::<windows::Win32::System::Ole::IOleWindow>().ok()?.GetWindow().ok() }
    }
    fn show(&self, on: bool) {
        if let Some(h) = self.window() {
            let _ = unsafe { ShowWindow(h, if on { SW_SHOW } else { SW_HIDE }) };
        }
    }
}
impl Drop for Pane {
    fn drop(&mut self) {
        unsafe {
            let _ = self.it.Unadvise(self.cookie);
            let _ = self.it.cast::<IObjectWithSite>().and_then(|s| s.SetSite(None));
            let _ = self.it.Destroy();
        }
    }
}
/// Steps that do not count: away for a moment, and back.
const AWAY: isize = isize::MIN;
const STAY: isize = isize::MIN + 1;

/// What was looked for, and where.
#[derive(Clone)]
struct Asked {
    text: String,
    from: IShellItem,
    sift: Sift,
}

pub struct Browser {
    pane: Pane,
    ways: Rc<Ways>,
    /// Where it is, and the way from the top to there. Nothing while it shows what was found.
    pub here: RefCell<Vec<IShellItem>>,
    /// What it lies in.
    pub over: RefCell<Option<IShellItem>>,
    /// How many steps back and forward there are.
    steps: Cell<(usize, usize)>,
    /// The step that is being made: back, forward, or to somewhere new.
    step: Cell<isize>,
    /// Steps of the same kind that come after it.
    hops: Cell<isize>,
    /// What all these steps lead to, with the sign of each.
    trail: RefCell<Vec<(IShellItem, String)>>,
    /// What it is about to look for, what it does look for, and at which of the steps that was.
    ask: RefCell<Option<Asked>>,
    search: RefCell<Option<(Asked, Search)>>,
    asked: RefCell<BTreeMap<usize, Asked>>,
    /// To be selected when it arrives.
    pub wanted: RefCell<Option<IShellItem>>,
    tell: (HWND, usize),
}
impl Browser {
    pub fn new(frame: HWND, tab: usize, r: RECT, ways: Rc<Ways>) -> Result<Browser> {
        let pane = Pane::new(Site { frame, tab, ways: ways.clone() }, r)?;
        pane.show(false);
        Ok(Browser {
            pane,
            ways,
            here: Default::default(),
            over: Default::default(),
            steps: Default::default(),
            step: Cell::new(0),
            hops: Cell::new(0),
            trail: Default::default(),
            ask: Default::default(),
            search: Default::default(),
            asked: Default::default(),
            wanted: Default::default(),
            tell: (frame, tab),
        })
    }
    /// What was looked for, while that is what it shows.
    pub fn asked(&self) -> Option<String> {
        self.search.borrow().as_ref().map(|s| s.0.text.clone())
    }
    /// What the search leaves out.
    pub fn sift(&self) -> Sift {
        self.search.borrow().as_ref().map(|s| s.0.sift.clone()).unwrap_or_default()
    }
    /// The same search again, leaving out something else.
    pub fn set_sift(&self, sift: Sift) {
        let asked = self.search.borrow().as_ref().map(|s| s.0.clone());
        if let Some(a) = asked {
            self.look_for(Asked { sift, ..a });
        }
    }
    pub fn moves(&self) -> (usize, usize) {
        self.steps.get()
    }
    pub fn go(&self, to: &IShellItem) -> Result<()> {
        self.step.set(0);
        unsafe { self.pane.it.BrowseToObject(to, SBSP_ABSOLUTE) }
    }
    pub fn back(&self, by: isize) {
        let (b, f) = self.steps.get();
        if by < 0 && b == 0 || by > 0 && f == 0 {
            return;
        }
        self.step.set(by);
        let _ = unsafe { self.pane.it.BrowseToIDList(std::ptr::null(), if by < 0 { SBSP_NAVIGATEBACK } else { SBSP_NAVIGATEFORWARD }) };
    }
    pub fn up(&self) {
        let to = self.over.borrow().clone();
        if let Some(to) = to {
            let _ = self.go(&to);
        }
    }
    /// Several steps back or forward at once.
    pub fn back_by(&self, by: isize) {
        self.hops.set(by - by.signum());
        self.back(by.signum());
    }
    /// The next of several steps. Whether there is one.
    pub fn hop(&self) -> bool {
        let n = self.hops.get();
        self.hops.set(n - n.signum());
        if n != 0 {
            self.back(n.signum());
        }
        n != 0
    }
    /// What lies behind and ahead, as far as the steps lead there, with how many steps it takes.
    pub fn trail(&self) -> Vec<(isize, IShellItem, String)> {
        let now = self.steps.get().0 as isize;
        self.trail.borrow().iter().enumerate().map(|(n, (i, t))| (n as isize - now, i.clone(), t.clone())).collect()
    }
    /// Remember where this step has led.
    pub fn trodden(&self, title: &str) {
        let Some(i) = self.place().or_else(|| self.over.borrow().clone()) else { return };
        let (now, more) = self.steps.get();
        let mut t = self.trail.borrow_mut();
        t.truncate(now + 1 + more);
        match t.get_mut(now) {
            Some(x) => *x = (i, title.into()),
            None => t.push((i, title.into())),
        }
    }
    /// It has come to another folder: remember the way there. Not if it only passes through.
    pub fn arrived(&self) -> bool {
        let Ok(v) = self.view() else { return false };
        if self.step.get() == AWAY {
            self.step.set(STAY);
            let _ = unsafe { self.pane.it.BrowseToIDList(std::ptr::null(), SBSP_NAVIGATEBACK) };
            return false;
        }
        if unsafe { v.GetFolder::<IResultsFolder>() }.is_ok() {
            self.stepped(false);
            let now = self.steps.get().0;
            let ask = self.ask.take().or_else(|| self.asked.borrow().get(&now).cloned());
            self.here.borrow_mut().clear();
            if let Some(a) = ask {
                unsafe {
                    let _ = v.SetViewModeAndIconSize(FVM_DETAILS, 16);
                    // The names are what people look at, and here they get next to no room by themselves.
                    let c = CM_COLUMNINFO { cbSize: size_of::<CM_COLUMNINFO>() as u32, dwMask: CM_MASK_WIDTH.0 as u32, uWidth: 260, ..Default::default() };
                    let _ = v.cast::<IColumnManager>().and_then(|m| m.SetColumnInfo(&PROPERTYKEY { pid: 10, ..crate::sizes::SIZE }, &c));
                }
                self.look_for(a);
            }
            return true;
        }
        let Ok(mut i) = (unsafe {
            v.GetFolder::<IPersistFolder2>().and_then(|f| f.GetCurFolder()).and_then(|p| {
                let i = SHCreateItemFromIDList::<IShellItem>(p);
                CoTaskMemFree(Some(p as _));
                i
            })
        }) else {
            return false;
        };
        // Drives that can be taken out also lie on the desktop by themselves. By its path everything is where people expect it.
        let plain = name(&i, SIGDN_FILESYSPATH);
        if let (false, Ok(p)) = (plain.is_empty(), item(&plain)) {
            i = p;
        }
        let mut way = vec![i.clone()];
        while let Ok(p) = unsafe { i.GetParent() } {
            if matches!(name(&i, SIGDN_FILESYSPATH).as_bytes(), [_, b':', b'\\']) {
                way.extend(item(THIS_PC));
            }
            way.push(p.clone());
            i = p;
        }
        way.dedup_by_key(|i| name(i, SIGDN_DESKTOPABSOLUTEPARSING));
        *self.over.borrow_mut() = way.get(1).cloned();
        way.reverse();
        // Everything lies on the desktop; only there is that worth a word.
        if way.len() > 1 {
            way.remove(0);
        }
        let same = { self.here.borrow().last().is_some_and(|h| unsafe { h.Compare(&way[way.len() - 1], SICHINT_CANONICAL.0 as u32) }.is_ok_and(|d| d == 0)) };
        self.stepped(same);
        self.search.take();
        if let Some(h) = self.tree_window() {
            let _ = unsafe { SetWindowSubclass(h, Some(asked), 1, self.tell.0 .0 as usize) };
        }
        if self.ways.tree.get() {
            self.unfold(&way);
        }
        *self.here.borrow_mut() = way;
        if let Some(id) = self.wanted.take().and_then(|i| unsafe { SHGetIDListFromObject(&i) }.ok()) {
            unsafe {
                let _ = v.cast::<IShellView>().and_then(|v| v.SelectItem(ILFindLastID(id), SVSI_SELECT.0 as u32 | SVSI_FOCUSED.0 as u32 | SVSI_ENSUREVISIBLE.0 as u32));
                CoTaskMemFree(Some(id as _));
            }
        }
        true
    }
    fn stepped(&self, same: bool) {
        let first = self.here.borrow().is_empty() && self.search.borrow().is_none();
        let (b, f) = self.steps.get();
        match self.step.replace(0) {
            STAY => self.steps.set((b, 0)),
            s if s < 0 => self.steps.set((b.saturating_sub(1), f + 1)),
            s if s > 0 => self.steps.set((b + 1, f.saturating_sub(1))),
            _ if first || same => {}
            _ => {
                // What came after this step is forgotten.
                self.asked.borrow_mut().split_off(&(b + 1));
                self.steps.set((b + 1, 0));
            }
        }
    }

    /// Look for something in this folder and below it.
    pub fn find(&self, text: &str) -> Result<()> {
        let from = self.search.borrow().as_ref().map(|s| s.0.from.clone());
        let again = from.is_some();
        let Some(from) = from.or_else(|| self.place()) else { return Ok(()) };
        let ask = Asked { text: text.into(), from, sift: self.sift() };
        if again {
            self.look_for(ask);
            self.tell(Told::Arrived);
            return Ok(());
        }
        *self.ask.borrow_mut() = Some(ask);
        self.go(&item(RESULTS)?)
    }
    /// The list is there, and what it is for is found out now.
    fn look_for(&self, a: Asked) {
        let Ok(v) = self.view() else { return };
        unsafe {
            if let Ok(f) = v.GetFolder::<IResultsFolder>() {
                let _ = f.RemoveAll();
            }
            let _ = v.SetText(FVST_EMPTYTEXT, &HSTRING::from(Words::new().frame(41480, "Working on it...")));
        }
        let place = Some(name(&a.from, SIGDN_FILESYSPATH)).filter(|p| !p.is_empty());
        let (h, tab) = (util::id(self.tell.0), self.tell.1);
        let tell = move || {
            let _ = unsafe { PostMessageW(Some(util::hwnd(h)), TOLD, WPARAM(tab), LPARAM(Told::Found as isize)) };
        };
        *self.over.borrow_mut() = Some(a.from.clone());
        self.asked.borrow_mut().insert(self.steps.get().0, a.clone());
        *self.search.borrow_mut() = Search::new(&a.text, place, a.sift.clone(), tell).map(|s| (a, s));
    }
    fn tell(&self, what: Told) {
        let _ = unsafe { PostMessageW(Some(self.tell.0), TOLD, WPARAM(self.tell.1), LPARAM(what as isize)) };
    }
    /// Show what was found in the meantime. Whether there may be more.
    pub fn found(&self) -> bool {
        let Some((all, over)) = self.search.borrow().as_ref().map(|s| s.1.take()) else { return false };
        unsafe {
            let Ok(v) = self.view() else { return false };
            let Ok(f) = v.GetFolder::<IResultsFolder>() else { return false };
            for i in &all {
                let _ = f.AddIDList(i.get(), None);
            }
            if over {
                let _ = v.SetText(FVST_EMPTYTEXT, &HSTRING::from(Words::new().shell(13333, "No items match your search.")));
            }
        }
        !over && !all.is_empty()
    }
    /// The name of what it shows.
    pub fn title(&self, words: &Words) -> String {
        match self.place() {
            Some(i) => name(&i, SIGDN_NORMALDISPLAY),
            None => format!("{} - {}", self.asked().unwrap_or_default(), self.results(words)),
        }
    }
    /// What stands in the address while it shows what was found.
    pub fn results(&self, words: &Words) -> String {
        let from = self.over.borrow().as_ref().map(|i| name(i, SIGDN_NORMALDISPLAY)).unwrap_or_default();
        words.frame(13833, "Search Results in %1").replace("%1", &from)
    }
    /// Open the tree down to where it is, for those who have that switched on in Windows. What is clicked there stays where it is.
    fn unfold(&self, way: &[IShellItem]) {
        if util::reg_u32(HKEY_CURRENT_USER, crate::place::ADVANCED, "NavPaneExpandToCurrentFolder") == Some(1) {
            self.open_tree(way);
        }
    }
    /// The same when somebody asks for it.
    pub fn unfold_here(&self) {
        self.open_tree(&self.here.borrow());
    }
    fn open_tree(&self, way: &[IShellItem]) {
        let Some(last) = way.last() else { return };
        unsafe {
            let Ok(t) = self.tree() else { return };
            for i in &way[..way.len() - 1] {
                let _ = t.SetItemState(i, NSTCIS_EXPANDED.0 as u32, NSTCIS_EXPANDED.0 as u32);
            }
            let _ = t.SetItemState(last, NSTCIS_SELECTED.0 as u32, NSTCIS_SELECTED.0 as u32);
            let _ = t.EnsureItemVisible(last);
        }
    }
    pub fn place(&self) -> Option<IShellItem> {
        self.here.borrow().last().cloned()
    }
    /// The folders that are selected, if nothing else is.
    pub fn selected_folders(&self) -> Vec<IShellItem> {
        self.view().map(|v| folders_among(&v)).unwrap_or_default()
    }
    /// Whether what is selected opens in this window.
    pub fn opens_here(&self) -> bool {
        !self.selected_folders().is_empty()
    }
    pub fn selected_folder(&self) -> Option<IShellItem> {
        folder_among(&self.view().ok()?)
    }

    /// Where the files are, in the window around it.
    pub fn list(&self) -> Option<RECT> {
        unsafe {
            let h = self.view().ok()?.cast::<IShellView>().ok()?.GetWindow().ok()?;
            let mut r = RECT::default();
            GetClientRect(h, &mut r).ok()?;
            let mut p = [POINT::default()];
            windows::Win32::Graphics::Gdi::MapWindowPoints(Some(h), Some(self.tell.0), &mut p);
            Some(RECT { left: p[0].x, top: p[0].y, right: p[0].x + r.right, bottom: p[0].y + r.bottom })
        }
    }
    pub fn resize(&self, r: RECT) {
        let _ = unsafe { self.pane.it.SetRect(None, r) };
    }
    pub fn show(&self, on: bool) {
        self.pane.show(on);
    }
    pub fn view(&self) -> Result<IFolderView2> {
        unsafe { self.pane.it.GetCurrentView() }
    }
    pub fn focus(&self) {
        if let Ok(v) = self.view().and_then(|v| v.cast::<IShellView>()) {
            let _ = unsafe { v.UIActivate(SVUIA_ACTIVATE_FOCUS.0 as u32) };
        }
    }
    /// Whether the view does something with a key.
    pub fn takes(&self, m: &MSG) -> bool {
        // "No" is no failure, so the answer itself counts.
        self.pane.it.cast::<IInputObject>().is_ok_and(|i| unsafe { (i.vtable().TranslateAcceleratorIO)(i.as_raw(), m) } == S_OK)
    }
    pub fn holds(&self, h: HWND) -> bool {
        self.pane.window().is_some_and(|w| w == h || unsafe { IsChild(w, h).as_bool() })
    }

    pub fn selected(&self) -> Vec<IShellItem> {
        let all = || -> Result<Vec<IShellItem>> {
            unsafe {
                let a: IShellItemArray = self.view()?.Items(SVGIO_SELECTION)?;
                (0..a.GetCount()?.min(64)).map(|i| a.GetItemAt(i)).collect()
            }
        };
        all().unwrap_or_default()
    }
    /// Where on the screen the selected file is. The view itself does not say, only what it tells those who cannot see it.
    pub fn selected_at(&self) -> Option<POINT> {
        unsafe {
            let v = self.view().ok()?.cast::<IShellView>().ok()?.GetWindow().ok()?;
            let list = FindWindowExW(Some(v), None, w!("DirectUIHWND"), None).ok()?;
            let mut a = None::<IAccessible>;
            AccessibleObjectFromWindow(list, OBJID_CLIENT.0 as u32, &IAccessible::IID, &mut a as *mut _ as _).ok()?;
            let a = a?;
            let f = IDispatch::try_from(&a.accFocus().ok()?).ok()?.cast::<IAccessible>().ok()?;
            let (mut x, mut y, mut w, mut h) = (0, 0, 0, 0);
            f.accLocation(&mut x, &mut y, &mut w, &mut h, &VARIANT::from(0)).ok()?;
            // A line begins with its icon, and a tile has it in the middle.
            Some(POINT { x: if w > h * 3 { x } else { x + w / 4 }, y: y + h / 2 })
        }
    }
    pub fn count(&self, selected: bool) -> i32 {
        let what = if selected { SVGIO_SELECTION } else { SVGIO_ALLVIEW };
        self.view().and_then(|v| unsafe { v.ItemCount(what) }).unwrap_or(0)
    }
    /// Do something with what is selected, by the name every menu knows it by.
    pub fn verb(&self, verb: PCSTR) {
        if let Ok(v) = self.view() {
            let _ = unsafe { v.InvokeVerbOnSelection(verb) };
        }
    }
    /// Delete what is selected, without the window having to wait for it. What is not simply a file is up to the view.
    pub fn delete(&self, forever: bool) {
        let files = self.place().is_some_and(|i| can(&i, SFGAO_FILESYSTEM)) && self.selected().iter().all(|i| can(i, SFGAO_FILESYSTEM | SFGAO_CANDELETE));
        let all = self.view().and_then(|v| unsafe { v.Items::<IShellItemArray>(SVGIO_SELECTION) });
        match all {
            Ok(a) if files => {
                let _ = crate::work::delete(&a, forever);
            }
            _ => self.verb(s!("delete")),
        }
    }
    /// Something the place itself can do, as it is done to it from outside.
    pub fn place_verb(&self, verb: PCSTR) {
        if let Some(i) = self.place() {
            unsafe {
                let m = i.BindToHandler::<_, IContextMenu>(None, &BHID_SFUIObject);
                let _ = m.and_then(|m| {
                    m.InvokeCommand(&CMINVOKECOMMANDINFO { cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32, hwnd: self.tell.0, lpVerb: verb, nShow: SW_SHOWNORMAL.0, ..Default::default() })
                });
            }
        }
    }
    /// What Windows has in its menu for what is selected, or for the folder.
    pub fn menu(&self, selected: bool) -> Result<Menu> {
        Menu::new(&self.view()?.cast()?, selected)
    }
    fn tree(&self) -> Result<INameSpaceTreeControl> {
        unsafe { self.pane.it.cast::<IServiceProvider>()?.QueryService(&INameSpaceTreeControl::IID) }
    }
    fn tree_window(&self) -> Option<HWND> {
        unsafe { self.tree().ok()?.cast::<windows::Win32::System::Ole::IOleWindow>().ok()?.GetWindow().ok() }
    }
    /// What the tree shows at a point of the screen, if it was the tree that was asked for a menu.
    pub fn in_tree(&self, h: HWND, mut p: POINT) -> Option<IShellItem> {
        let t = self.tree_window().filter(|t| *t == h)?;
        unsafe {
            let _ = ScreenToClient(t, &mut p);
            self.tree().ok()?.HitTest(&p).ok()
        }
    }
    /// Put what is selected into an archive beside it, as "Send to" does.
    pub fn zip(&self) -> Result<()> {
        unsafe {
            let d: IDataObject = self.view()?.cast::<IShellView>()?.GetItemObject(SVGIO_SELECTION)?;
            let t: IDropTarget = CoCreateInstance(&ZIP, None, CLSCTX_INPROC_SERVER)?;
            let mut what = DROPEFFECT_COPY;
            t.DragEnter(&d, MK_LBUTTON, POINTL::default(), &mut what)?;
            t.Drop(&d, MK_LBUTTON, POINTL::default(), &mut what)
        }
    }
    /// The same with the folder itself, such as pasting into it.
    pub fn ground(&self, verb: PCSTR) {
        let run = || -> Result<()> {
            unsafe {
                let v: IShellView = self.view()?.cast()?;
                let m: IContextMenu = v.GetItemObject(SVGIO_BACKGROUND)?;
                // Through the view a new folder is selected and waits for its name.
                let site = m.cast::<IObjectWithSite>();
                if let Ok(s) = &site {
                    let _ = s.SetSite(&v);
                }
                let menu = CreatePopupMenu()?;
                let _ = m.QueryContextMenu(menu, 0, 1, 0x7fff, CMF_NORMAL);
                let r = m.InvokeCommand(&CMINVOKECOMMANDINFO { cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32, hwnd: v.GetWindow()?, lpVerb: verb, nShow: SW_SHOWNORMAL.0, ..Default::default() });
                let _ = DestroyMenu(menu);
                if let Ok(s) = site {
                    let _ = s.SetSite(None);
                }
                r
            }
        };
        let _ = run();
    }
    /// These things in the folder look different now.
    pub fn freshen(&self, paths: &[String]) {
        let Ok(v) = self.view() else { return };
        let (Ok(f), Ok(v)) = (unsafe { v.GetFolder::<IShellFolder>() }, v.cast::<IShellFolderView>()) else { return };
        for (_, n) in paths.iter().filter_map(|p| p.rsplit_once('\\')) {
            let mut id = std::ptr::null_mut();
            unsafe {
                if f.ParseDisplayName(HWND::default(), None, &HSTRING::from(n), None, &mut id, std::ptr::null_mut()).is_ok() {
                    let _ = v.UpdateObject(id, id);
                    CoTaskMemFree(Some(id as _));
                }
            }
        }
    }
    pub fn rename(&self) {
        if let Ok(v) = self.view() {
            let _ = unsafe { v.DoRename() };
        }
    }
    /// Select everything, or everything that is not.
    pub fn select(&self, others: bool) {
        let Ok(v) = self.view() else { return };
        for i in 0..self.count(false) {
            unsafe {
                let on = others
                    && v.Item(i).is_ok_and(|id| {
                        let s = v.GetSelectionState(id);
                        CoTaskMemFree(Some(id as _));
                        s.is_ok_and(|s| s & SVSI_SELECT.0 as u32 != 0)
                    });
                let _ = v.SelectItem(i, if on { SVSI_DESELECT } else { SVSI_SELECT }.0 as u32);
            }
        }
    }
    /// Take back the last thing that was done to files. The view has no name for this command.
    pub fn undo(&self) {
        self.command(28699);
    }
    pub fn redo(&self) {
        self.command(28704);
    }
    fn command(&self, id: usize) {
        if let Ok(h) = self.view().and_then(|v| v.cast::<IShellView>()).and_then(|v| unsafe { v.GetWindow() }) {
            unsafe { SendMessageW(h, WM_COMMAND, Some(WPARAM(id)), None) };
        }
    }
    pub fn refresh(&self) {
        let asked = self.search.borrow().as_ref().map(|s| s.0.clone());
        if let Some(a) = asked {
            return self.look_for(a);
        }
        if let Ok(v) = self.view().and_then(|v| v.cast::<IShellView>()) {
            let _ = unsafe { v.Refresh() };
        }
    }
    /// Panes that came or went are only there after going somewhere, so it goes away and comes back at once.
    pub fn again(&self) {
        let away = if self.search.borrow().is_some() { THIS_PC } else { RESULTS };
        if item(away).and_then(|i| self.go(&i)).is_ok() {
            self.step.set(AWAY);
        }
    }

    /// How the files look: the kind of view and the size of the icons.
    pub fn mode(&self) -> Option<(FOLDERVIEWMODE, i32)> {
        let (mut m, mut s) = (FVM_AUTO, 0);
        unsafe { self.view().ok()?.GetViewModeAndIconSize(&mut m, &mut s).ok()? };
        Some((m, s))
    }
    pub fn set_mode(&self, m: FOLDERVIEWMODE, size: i32) {
        if let Ok(v) = self.view() {
            let _ = unsafe { v.SetViewModeAndIconSize(m, size) };
        }
    }
    /// The next larger or smaller look, as the wheel goes through them with Ctrl. Whether there is one.
    pub fn zoom(&self, up: bool) -> bool {
        let Some(n) = self.mode().and_then(|(m, s)| {
            let of = |(n, z): &(FOLDERVIEWMODE, i32)| if *n == m { (z - s).abs() } else { i32::MAX };
            ZOOM.iter().enumerate().min_by_key(|(_, z)| of(z)).filter(|(_, z)| z.0 == m).map(|z| z.0)
        }) else {
            return false;
        };
        let to = if up { n.checked_add(1) } else { n.checked_sub(1) };
        let Some((m, s)) = to.and_then(|n| ZOOM.get(n)) else { return false };
        self.set_mode(*m, *s);
        true
    }
    /// The columns this folder has, as its details show them.
    pub fn columns(&self) -> Vec<Column> {
        let all = || -> Result<Vec<Column>> {
            unsafe {
                let m: IColumnManager = self.view()?.cast()?;
                let mut keys = vec![PROPERTYKEY::default(); m.GetColumnCount(CM_ENUM_VISIBLE)? as usize];
                m.GetColumns(CM_ENUM_VISIBLE, &mut keys)?;
                let mut out = vec![];
                for key in keys {
                    let mut c = CM_COLUMNINFO { cbSize: size_of::<CM_COLUMNINFO>() as u32, dwMask: CM_MASK_NAME.0 as u32, ..Default::default() };
                    m.GetColumnInfo(&key, &mut c)?;
                    out.push(Column { key, name: util::text(&{ c.wszName }) });
                }
                Ok(out)
            }
        };
        all().unwrap_or_default()
    }
    /// What it is sorted by, and whether upwards.
    pub fn sorted(&self) -> Option<(PROPERTYKEY, bool)> {
        let mut c = [SORTCOLUMN::default()];
        unsafe { self.view().ok()?.GetSortColumns(&mut c).ok()? };
        Some((c[0].propkey, c[0].direction == SORT_ASCENDING))
    }
    pub fn sort(&self, by: PROPERTYKEY, up: bool) {
        if let Ok(v) = self.view() {
            let _ = unsafe { v.SetSortColumns(&[SORTCOLUMN { propkey: by, direction: if up { SORT_ASCENDING } else { SORT_DESCENDING } }]) };
        }
    }
    pub fn grouped(&self) -> Option<(PROPERTYKEY, bool)> {
        let (mut k, mut up) = (PROPERTYKEY::default(), BOOL(0));
        unsafe { self.view().ok()?.GetGroupBy(&mut k, Some(&mut up)).ok()? };
        (k.fmtid != GUID::zeroed()).then_some((k, up.as_bool()))
    }
    /// By nothing when there is no key.
    pub fn group(&self, by: Option<PROPERTYKEY>, up: bool) {
        if let Ok(v) = self.view() {
            let _ = unsafe { v.SetGroupBy(&by.unwrap_or_default(), up) };
        }
    }
    pub fn filter(&self, f: Filter) {
        self.ways.filter.set(f);
        self.refresh();
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filter_goes_by_the_ending() {
        let pictures = KINDS[4].1;
        assert!(passes(pictures, "a.PNG") && passes(pictures, "holiday.2026.jpg"));
        assert!(!passes(pictures, "png") && !passes(pictures, "a.txt") && !passes(pictures, "a."));
        assert!(passes(&[], "anything"));
    }
}
