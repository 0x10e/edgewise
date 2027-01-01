//! The folder view of Windows and its navigation pane, the same parts the File Explorer is made of. Menus, renaming, dragging,
//! columns, pictures of files and everything else in them is therefore what it always was.
use crate::search::Search;
use crate::words::Words;
use smooth_platform::util;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::IDispatch;
use windows::Win32::System::Com::StructuredStorage::IPropertyBag;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::IObjectWithSite;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::SystemServices::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{AccessibleObjectFromWindow, IAccessible};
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
    pub filter: Cell<Filter>,
}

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
            p => p == EP_StatusBar,
        };
        Ok((if on { EPS_DEFAULT_ON } else { EPS_DEFAULT_OFF }.0 | EPS_FORCE.0) as u32)
    }
}
impl IExplorerBrowserEvents_Impl for Site_Impl {
    fn OnNavigationPending(&self, _: *const ITEMIDLIST) -> Result<()> {
        Ok(())
    }
    fn OnViewCreated(&self, _: Ref<IShellView>) -> Result<()> {
        Ok(())
    }
    fn OnNavigationComplete(&self, _: *const ITEMIDLIST) -> Result<()> {
        self.tell(Told::Arrived);
        Ok(())
    }
    fn OnNavigationFailed(&self, _: *const ITEMIDLIST) -> Result<()> {
        Ok(())
    }
}
/// "Do what you always do."
fn as_ever() -> Result<()> {
    Err(S_FALSE.into())
}
impl ICommDlgBrowser_Impl for Site_Impl {
    fn OnDefaultCommand(&self, view: Ref<IShellView>) -> Result<()> {
        // A folder opens right here, whichever program folders belong to. Everything else is up to Windows.
        let one = view.as_ref().and_then(|v| v.cast::<IFolderView2>().ok()).and_then(|v| folder_among(&v));
        if one.is_none() {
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

/// The folder that is selected, if it is the only thing that is.
fn folder_among(v: &IFolderView2) -> Option<IShellItem> {
    unsafe {
        let all: IShellItemArray = v.Items(SVGIO_SELECTION).ok()?;
        (all.GetCount().ok()? == 1).then_some(())?;
        let one = all.GetItemAt(0).ok()?;
        let about = one.GetAttributes(SFGAO_FOLDER | SFGAO_STREAM | SFGAO_BROWSABLE | SFGAO_LINK).unwrap_or_default();
        // A link to a folder leads there too, and an archive counts as a file.
        if about.contains(SFGAO_LINK) {
            let to: IShellItem = one.BindToHandler(None, &BHID_LinkTargetItem).ok()?;
            return to.GetAttributes(SFGAO_FOLDER | SFGAO_STREAM).ok().filter(|a| a.contains(SFGAO_FOLDER) && !a.contains(SFGAO_STREAM)).map(|_| to);
        }
        (about.contains(SFGAO_FOLDER) && !about.contains(SFGAO_STREAM)).then_some(one)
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
        let ask = Asked { text: text.into(), from };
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
        *self.search.borrow_mut() = Search::new(&a.text, place, tell).map(|s| (a, s));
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
            None => {
                let from = self.over.borrow().as_ref().map(|i| name(i, SIGDN_NORMALDISPLAY)).unwrap_or_default();
                words.frame(13833, "Search Results in %1").replace("%1", &from)
            }
        }
    }
    /// Open the tree down to where it is, for those who have that switched on in Windows. What is clicked there stays where it is.
    fn unfold(&self, way: &[IShellItem]) {
        let on = util::reg_u32(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", "NavPaneExpandToCurrentFolder") == Some(1);
        let (true, Some(last)) = (on, way.last()) else { return };
        unsafe {
            let Ok(t) = self.pane.it.cast::<IServiceProvider>().and_then(|s| s.QueryService::<INameSpaceTreeControl>(&INameSpaceTreeControl::IID)) else { return };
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
    /// Go into the folder that is selected.
    pub fn open_selected(&self) {
        if let Some(f) = self.view().ok().and_then(|v| folder_among(&v)) {
            let _ = self.go(&f);
        }
    }
    pub fn selected_folder(&self) -> Option<IShellItem> {
        folder_among(&self.view().ok()?)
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
        if let Ok(h) = self.view().and_then(|v| v.cast::<IShellView>()).and_then(|v| unsafe { v.GetWindow() }) {
            unsafe { SendMessageW(h, WM_COMMAND, Some(WPARAM(28699)), None) };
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
