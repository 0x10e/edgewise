//! The window: tabs, the address, the commands, and around what Windows brings along.
use crate::browser::*;
use crate::flow::{motion, Beat};
use crate::flyout::{choose, style, Icon, Item, Tip};
use crate::look::{sign, Look, Sign};
use crate::peek::{Peek, ASKS};
use crate::sizes::SIZED;
use crate::words::{bare, Words};
use smooth_compose::{Align, Bitmap, Gfx, Layer, Painter, TextStyle};
use smooth_core::i18n::tr;
use smooth_motion::Motion;
use smooth_platform::{image, util};
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::IsClipboardFormatAvailable;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemServices::*;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::ContainerVisual;
use windows::UI::Composition::Desktop::DesktopWindowTarget;

/// Heights: the tabs, the row with the address, the one with the commands, each with the line below it.
const STRIP: f32 = 39.0;
const ROW: f32 = 48.0;
const TOP: f32 = STRIP + ROW + 1.0 + 46.0 + 1.0;
/// One of the three buttons at the end.
const CAPTION: f32 = 46.0;
const TAB: f32 = 240.0;
/// The next picture of something that moves.
const MOVES: u32 = WM_APP + 51;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Tab(usize),
    CloseTab(usize),
    NewTab,
    Min,
    Max,
    Close,
    Back,
    Forward,
    Up,
    Refresh,
    Crumb(usize),
    Inside(usize),
    Hidden,
    Address,
    Search,
    New,
    Cut,
    Copy,
    Paste,
    Rename,
    Share,
    Delete,
    Sort,
    View,
    Filter,
    More,
    Details,
}
#[derive(Clone)]
enum Do {
    Go(IShellItem),
    Folder,
    Shortcut,
    Mode(FOLDERVIEWMODE, i32),
    SortBy(PROPERTYKEY),
    Upwards(bool),
    GroupBy(Option<PROPERTYKEY>),
    GroupUpwards(bool),
    Only(Filter),
    Preview,
    Peek,
    Peeks,
    Sizes,
    Tree,
    Boxes,
    Endings,
    Secret,
    Undo,
    Pin,
    Path,
    All,
    Nothing,
    Others,
    About,
    Options,
}

struct Tab {
    id: usize,
    b: Browser,
    name: RefCell<String>,
    icon: RefCell<Option<Rc<Bitmap>>>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Typed {
    Address,
    Search,
}

pub struct Frame {
    h: HWND,
    gfx: Rc<Gfx>,
    _target: DesktopWindowTarget,
    _root: ContainerVisual,
    top: Layer,
    words: Words,
    look: Cell<Look>,
    scale: Cell<f32>,
    ways: Rc<Ways>,
    tabs: RefCell<Vec<Rc<Tab>>>,
    at: Cell<usize>,
    next: Cell<usize>,
    spots: RefCell<Vec<(Rect, Hit)>>,
    hot: Cell<Option<Hit>>,
    down: Cell<Option<Hit>>,
    edit: Cell<Option<(HWND, Typed)>>,
    font: Cell<HFONT>,
    back: Cell<HBRUSH>,
    tip: RefCell<Option<Tip>>,
    peek: RefCell<Option<Rc<Peek>>>,
    /// One that is on its way back into its file.
    gone: RefCell<Option<Rc<Peek>>>,
    motion: Cell<Motion>,
    beat: Beat,
    /// How much of its light each thing under the pointer has, and those it has just left.
    glow: RefCell<Vec<(Hit, f32)>>,
    /// Where each tab is drawn: it glides to its place.
    lanes: RefCell<Vec<(usize, f32, f32)>>,
    last: Cell<Instant>,
}

impl Frame {
    pub fn open(at: &[IShellItem]) -> Result<Rc<Frame>> {
        unsafe {
            let own = GetModuleHandleW(None)?;
            let class = w!("EdgewiseFiles");
            let icon = |n| ExtractAssociated(n);
            RegisterClassExW(&WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wnd),
                hInstance: own.into(),
                lpszClassName: class,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                hIcon: icon(GetSystemMetrics(SM_CXICON)),
                hIconSm: icon(GetSystemMetrics(SM_CXSMICON)),
                ..Default::default()
            });
            let (r, big) = crate::place::last();
            let h = CreateWindowExW(Default::default(), class, None, WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, r.left, r.top, r.right - r.left, r.bottom - r.top, None, None, Some(own.into()), None)?;
            // With the icon people know for files, on our own bar too, which cannot see what a process says of itself.
            let _ = smooth_platform::wins::belongs_to(util::id(h), smooth_core::tasks::EXPLORER);
            let gfx = Gfx::new()?;
            let target = gfx.compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(h, false)?;
            let root = gfx.compositor.CreateContainerVisual()?;
            target.SetRoot(&root)?;
            let top = gfx.layer()?;
            root.Children()?.InsertAtTop(&top.visual)?;
            let ways = Rc::new(Ways::default());
            ways.tree.set(crate::place::flag("tree", true));
            ways.preview.set(crate::place::flag("preview", false));
            let f = Rc::new(Frame {
                h,
                gfx,
                _target: target,
                _root: root,
                top,
                words: Words::new(),
                look: Cell::new(Look::now()),
                scale: Cell::new(GetDpiForWindow(h) as f32 / 96.0),
                ways,
                tabs: Default::default(),
                at: Cell::new(0),
                next: Cell::new(1),
                spots: Default::default(),
                hot: Cell::new(None),
                down: Cell::new(None),
                edit: Cell::new(None),
                font: Cell::new(HFONT::default()),
                back: Cell::new(HBRUSH::default()),
                tip: RefCell::new(None),
                peek: RefCell::new(None),
                gone: RefCell::new(None),
                motion: Cell::new(motion()),
                beat: Beat::new(),
                glow: Default::default(),
                lanes: Default::default(),
                last: Cell::new(Instant::now()),
            });
            SetWindowLongPtrW(h, GWLP_USERDATA, Rc::as_ptr(&f) as isize);
            f.dress();
            SetWindowPos(h, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE)?;
            if let Ok(i) = item(&util::system("")) {
                crate::sizes::ON.store(crate::place::flag("sizes", true), std::sync::atomic::Ordering::Relaxed);
                let _ = crate::sizes::begin(h, &i);
            }
            // The window comes first, and the files as soon as Windows has them.
            f.paint();
            let _ = ShowWindow(h, if big { SW_SHOWMAXIMIZED } else { SW_SHOWDEFAULT });
            let _ = UpdateWindow(h);
            for i in at {
                f.add(i, false);
            }
            f.show_tab(0);
            // When everything else is done.
            SetTimer(Some(h), 3, 5000, None);
            Ok(f)
        }
    }
    fn dress(&self) {
        unsafe {
            let l = self.look.get();
            let dark = BOOL(l.dark as i32);
            let _ = DwmSetWindowAttribute(self.h, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, 4);
            let _ = DwmSetWindowAttribute(self.h, DWMWA_SYSTEMBACKDROP_TYPE, &DWMSBT_TABBEDWINDOW as *const _ as _, 4);
            let m = MARGINS { cyTopHeight: self.px(STRIP + ROW), ..Default::default() };
            let _ = DwmExtendFrameIntoClientArea(self.h, &m);
            let _ = DeleteObject(self.back.replace(CreateSolidBrush(colorref(l.typing))).into());
            let font = CreateFontW(-self.px(14.0), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI Variable Text"));
            let _ = DeleteObject(self.font.replace(font).into());
        }
    }
    fn px(&self, v: f32) -> i32 {
        (v * self.scale.get()).round() as i32
    }
    fn size(&self) -> (f32, f32) {
        let mut r = RECT::default();
        let _ = unsafe { GetClientRect(self.h, &mut r) };
        (r.right as f32 / self.scale.get(), r.bottom as f32 / self.scale.get())
    }
    fn body(&self) -> RECT {
        let mut r = RECT::default();
        let _ = unsafe { GetClientRect(self.h, &mut r) };
        r.top = self.px(TOP).min(r.bottom);
        r
    }
    fn tab(&self) -> Option<Rc<Tab>> {
        self.tabs.borrow().get(self.at.get()).cloned()
    }

    fn add(&self, to: &IShellItem, front: bool) {
        let id = self.next.replace(self.next.get() + 1);
        let Ok(b) = Browser::new(self.h, id, self.body(), self.ways.clone()) else { return };
        b.show(false);
        let t = Rc::new(Tab { id, b, name: name(to, SIGDN_NORMALDISPLAY).into(), icon: small_icon(to).into() });
        let n = self.tabs.borrow().len();
        self.tabs.borrow_mut().push(t.clone());
        let _ = t.b.go(to);
        if front {
            self.show_tab(n);
        }
    }
    /// Select this as soon as its folder is there.
    pub fn select(&self, i: IShellItem) {
        if let Some(t) = self.tab() {
            *t.b.wanted.borrow_mut() = Some(i);
        }
    }
    fn show_tab(&self, n: usize) {
        self.stop_typing();
        let all = self.tabs.borrow().clone();
        let n = n.min(all.len().saturating_sub(1));
        self.at.set(n);
        for (i, t) in all.iter().enumerate() {
            if i == n {
                t.b.resize(self.body());
            }
            t.b.show(i == n);
        }
        self.named();
        self.paint();
        if let Some(t) = all.get(n) {
            t.b.focus();
        }
        self.follow();
    }
    fn close_tab(&self, n: usize) {
        if self.tabs.borrow().len() < 2 {
            let _ = unsafe { PostMessageW(Some(self.h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            return;
        }
        // The folder view says goodbye while it goes, so nothing may be held then.
        let gone = self.tabs.borrow_mut().remove(n);
        self.counted();
        let at = self.at.get();
        self.show_tab(if n < at { at - 1 } else { at });
        drop(gone);
    }
    fn counted(&self) {
        let tabs = self.tabs.borrow();
        crate::sizes::keep(tabs.iter().filter_map(|t| t.b.place()).map(|i| name(&i, SIGDN_FILESYSPATH)).collect());
    }
    fn named(&self) {
        let Some(t) = self.tab() else { return };
        let title = format!("{} - {}", t.name.borrow(), self.words.frame(50003, "File Explorer"));
        let _ = unsafe { SetWindowTextW(self.h, &HSTRING::from(title)) };
    }
    fn told(&self, id: usize, what: isize) {
        let Some(n) = self.tabs.borrow().iter().position(|t| t.id == id) else { return };
        let t = self.tabs.borrow()[n].clone();
        if what == Told::Arrived as isize {
            if !t.b.arrived() {
                return;
            }
            *t.name.borrow_mut() = t.b.title(&self.words);
            *t.icon.borrow_mut() = t.b.place().and_then(|i| small_icon(&i));
            self.counted();
            if n == self.at.get() {
                self.named();
                // The window had the keyboard before there were files to give it to.
                if unsafe { GetFocus() } == self.h {
                    t.b.focus();
                }
            }
        } else if what == Told::Opens as isize {
            self.put_away();
            t.b.open_selected();
        } else if what == Told::Found as isize {
            // Everything else that waits is between two helpings.
            if t.b.found() {
                let _ = unsafe { PostMessageW(Some(self.h), TOLD, WPARAM(id), LPARAM(what)) };
            }
            return;
        }
        if n == self.at.get() {
            self.follow();
        }
        self.paint();
    }
    /// Look into what is selected, or stop looking.
    fn peek(&self) {
        if self.peek.borrow().is_some() {
            return self.put_back();
        }
        if !crate::place::flag("peek", true) {
            return;
        }
        if let Ok(p) = Peek::new(&self.gfx, self.h) {
            *self.peek.borrow_mut() = Some(p);
            self.follow();
        }
    }
    /// Gone at once, as the file is needed.
    fn put_away(&self) {
        let all = (self.peek.take(), self.gone.take());
        drop(all);
    }
    /// It goes back to where it came from.
    fn put_back(&self) {
        let Some(p) = self.peek.take() else { return };
        p.comes_from(self.tab().and_then(|t| t.b.selected_at()));
        let on = p.go_home();
        let old = self.gone.replace(on.then_some(p));
        drop(old);
    }
    /// The preview shows what is selected now.
    fn follow(&self) {
        let (Some(p), Some(t)) = (self.peek.borrow().clone(), self.tab()) else { return };
        p.comes_from(t.b.selected_at());
        p.look_at(t.b.selected().first().map(|i| (name(i, SIGDN_DESKTOPABSOLUTEPARSING), name(i, SIGDN_NORMALDISPLAY))));
    }

    // What is where, and how it looks.

    fn paint(&self) {
        let (w, _) = self.size();
        let mut spots = vec![];
        let _ = self.top.paint(w.max(1.0), TOP, self.scale.get(), |p| self.draw(p, w, &mut spots));
        *self.spots.borrow_mut() = spots;
    }
    fn draw(&self, p: &mut Painter, w: f32, spots: &mut Vec<(Rect, Hit)>) {
        let l = self.look.get();
        let down = self.down.get();
        // What the pointer does to something that can be pressed.
        let touch = |p: &Painter, r: Rect, h: Hit, q: f32| {
            self.light(p, r, q, h, if down == Some(h) { l.press } else { l.hover });
        };
        self.draw_tabs(p, w, spots, &l);

        p.fill(rect(0.0, STRIP, w, ROW), 0.0, l.layer);
        let t = self.tab();
        let steps = t.as_ref().map_or((0, 0), |t| t.b.moves());
        let way = t.as_ref().map(|t| t.b.here.borrow().clone()).unwrap_or_default();
        let y = STRIP + 6.0;
        for (i, (g, h, on)) in [
            ('\u{e72b}', Hit::Back, steps.0 > 0),
            ('\u{e72a}', Hit::Forward, steps.1 > 0),
            ('\u{e74a}', Hit::Up, t.as_ref().is_some_and(|t| t.b.over.borrow().is_some())),
            ('\u{e72c}', Hit::Refresh, true),
        ]
        .into_iter()
        .enumerate()
        {
            let r = rect(7.0 + 48.0 * i as f32, y, 40.0, 36.0);
            if on {
                touch(p, r, h, 5.2);
                spots.push((r, h));
            }
            p.icon(g, r, 12.5, if on { l.text } else { l.faint });
        }
        let search = rect((w - 288.0).max(460.0), y + 2.0, 277.0f32.min(w - 471.0).max(40.0), 32.0);
        let address = rect(201.0, y + 2.0, search.x - 8.0 - 201.0, 32.0);
        let typed = self.edit.get().map(|e| e.1);
        for (r, h, what) in [(address, Hit::Address, Typed::Address), (search, Hit::Search, Typed::Search)] {
            if typed == Some(what) {
                p.fill(r, 5.2, l.typing);
                p.clip(rect(r.x, r.bottom() - 2.0, r.w, 2.0));
                p.fill(r, 5.2, l.accent);
                p.unclip();
            } else {
                p.fill(r, 5.2, l.field);
                self.light(p, r, 5.2, h, l.press);
                spots.push((r, h));
            }
        }
        if way.is_empty() && typed != Some(Typed::Address) {
            // What was found is in no place.
            let mut q = address.inset(11.0, 0.0);
            p.icon('\u{e721}', q.cut_left(20.0), 15.0, l.text);
            q.cut_left(12.0);
            p.text(&t.as_ref().map(|t| t.name.borrow().clone()).unwrap_or_default(), q, style(14.0, l.text, Align::Left));
        } else if typed != Some(Typed::Address) {
            self.draw_way(p, address, &way, spots, &l);
        }
        if typed != Some(Typed::Search) {
            let s = rect(search.x + 11.0, search.y, search.w - 42.0, search.h);
            match t.as_ref().and_then(|t| t.b.asked()) {
                Some(text) => p.text(&text, s, style(14.0, l.text, Align::Left)),
                None => {
                    let here = t.as_ref().map(|t| t.name.borrow().clone()).unwrap_or_default();
                    p.text(&self.words.frame(13830, "Search %1").replace("%1", &here), s, style(14.0, l.dim, Align::Left));
                }
            }
        }
        p.icon('\u{e721}', rect(search.right() - 35.0, search.y, 30.0, 32.0), 12.0, l.text);

        let y = STRIP + ROW;
        p.fill(rect(0.0, y, w, TOP - y), 0.0, l.ground);
        p.fill(rect(0.0, y, w, 1.0), 0.0, l.line);
        p.fill(rect(0.0, TOP - 1.0, w, 1.0), 0.0, l.line);
        self.draw_commands(p, rect(0.0, y + 1.0, w, 46.0), t.as_deref(), spots, &l);
    }
    fn draw_tabs(&self, p: &mut Painter, w: f32, spots: &mut Vec<(Rect, Hit)>, l: &Look) {
        let hot = self.hot.get();
        let tabs = self.tabs.borrow();
        let each = self.each();
        let mut lanes = self.lanes.borrow_mut();
        // A new one opens up from a narrow one, unless it is among the first.
        let first = lanes.is_empty() || self.motion.get().reduced;
        lanes.retain(|a| !first && tabs.iter().any(|t| t.id == a.0));
        for (i, t) in tabs.iter().enumerate() {
            let x = 8.0 + each * i as f32;
            let (_, x, each) = *lanes.iter().find(|a| a.0 == t.id).unwrap_or(&(t.id, x, if first { each } else { each * 0.3 }));
            if !lanes.iter().any(|a| a.0 == t.id) {
                lanes.push((t.id, x, each));
            }
            let r = rect(x, 7.0, each, STRIP - 7.0);
            let open = i == self.at.get();
            if open {
                p.clip(r);
                p.fill(rect(r.x, r.y, r.w, r.h + 16.0), 10.4, l.layer);
                p.unclip();
                // It spreads to both sides where it meets the row below.
                let foot = |side: f32, x: f32| -> Vec<(f32, f32)> {
                    let mut o = vec![(x, STRIP)];
                    o.extend((0..=8).map(|k| {
                        let (s, c) = (k as f32 / 8.0 * std::f32::consts::FRAC_PI_2).sin_cos();
                        (x + side * 4.0 * (1.0 - c), STRIP - 4.0 + 4.0 * s)
                    }));
                    o
                };
                p.contours(&[foot(-1.0, r.x)], rect(0.0, 0.0, w, TOP), l.layer);
                p.contours(&[foot(1.0, r.right())], rect(0.0, 0.0, w, TOP), l.layer);
            } else {
                if matches!(hot, Some(Hit::Tab(n) | Hit::CloseTab(n)) if n == i) {
                    p.fill(rect(r.x + 1.0, r.y, r.w - 2.0, r.h - 4.0), 7.8, l.hover);
                } else if i + 1 != self.at.get() && i + 1 < tabs.len() {
                    p.fill(rect(r.right() - 0.5, r.cy() - 8.0, 1.0, 16.0), 0.0, l.line);
                }
            }
            spots.push((r, Hit::Tab(i)));
            let mut q = rect(r.x + 9.0, r.y, r.w - 12.0, r.h - 1.0);
            if let Some(b) = &*t.icon.borrow() {
                p.image_fit(b, q.cut_left(16.0).center(16.0, 16.0), 1.0);
                q.cut_left(9.0);
            }
            if open || each > 110.0 {
                let c = q.cut_right(32.0);
                let c = rect(c.x, c.cy() - 12.0, 32.0, 24.0);
                self.light(p, c, 5.2, Hit::CloseTab(i), l.hover);
                p.icon('\u{e711}', rect(c.x - 1.0, c.y - 1.0, c.w, c.h), 11.5, l.text);
                spots.push((c, Hit::CloseTab(i)));
            }
            p.text(&t.name.borrow(), q, TextStyle { weight: if open { 600 } else { 400 }, ..style(12.0, l.text, Align::Left) });
        }
        let end = tabs.last().and_then(|t| lanes.iter().find(|a| a.0 == t.id)).map_or(8.0, |a| a.1 + a.2);
        let places = tabs.iter().enumerate().map(|(i, t)| (t.id, 8.0 + each * i as f32, each));
        if places.into_iter().any(|a| !lanes.contains(&a)) {
            self.beat.keep(self.h, MOVES, Duration::from_millis(60));
        }
        let plus = rect(end + 6.0, 9.0, 32.0, 26.0);
        self.light(p, plus, 5.2, Hit::NewTab, l.hover);
        p.icon('\u{e710}', rect(plus.x + 1.0, plus.y, plus.w, plus.h), 13.0, l.text);
        spots.push((plus, Hit::NewTab));
        let big = unsafe { IsZoomed(self.h).as_bool() };
        for (i, (g, h)) in [('\u{e921}', Hit::Min), (if big { '\u{e923}' } else { '\u{e922}' }, Hit::Max), ('\u{e8bb}', Hit::Close)].into_iter().enumerate() {
            let r = rect(w - CAPTION * (3 - i) as f32, 0.0, CAPTION, 29.0);
            let on = hot == Some(h);
            self.light(p, r, 0.0, h, if h == Hit::Close { rgb(0xc42b1c) } else { l.hover });
            p.icon(g, r, 10.0, if on && h == Hit::Close { Color::WHITE } else { l.text });
            spots.push((r, h));
        }
    }
    fn draw_way(&self, p: &mut Painter, r: Rect, way: &[IShellItem], spots: &mut Vec<(Rect, Hit)>, l: &Look) {
        let names: Vec<String> = way.iter().map(|i| name(i, SIGDN_NORMALDISPLAY)).collect();
        let wide: Vec<f32> = names.iter().map(|n| p.measure(n, 14.0, 400).ceil() + 16.0 + 26.0).collect();
        // The end of the way counts the most; what has no room waits behind the dots.
        let room = r.w - 80.0;
        let (mut from, mut sum) = (way.len(), 0.0);
        while from > 0 && (from == way.len() || sum + wide[from - 1] <= room) {
            from -= 1;
            sum += wide[from];
        }
        let mut q = rect(r.x + 7.0, r.y + 3.0, r.w - 14.0, r.h - 6.0);
        let first = q.cut_left(28.0);
        p.icon(way.first().map_or('\u{e8b7}', |f| glyph(if from > 0 { &way[from] } else { f })), first, 15.0, l.text);
        let chevron = |p: &Painter, q: &mut Rect, h: Hit, spots: &mut Vec<(Rect, Hit)>| {
            let c = q.cut_left(26.0);
            self.light(p, c, 5.2, h, l.hover);
            p.icon(if self.down.get() == Some(h) { '\u{e70d}' } else { '\u{e76c}' }, c, 9.0, l.text);
            spots.push((c, h));
        };
        if from > 0 {
            let d = q.cut_left(28.0);
            self.light(p, d, 5.2, Hit::Hidden, l.hover);
            p.icon('\u{e712}', d, 14.0, l.text);
            spots.push((d, Hit::Hidden));
        } else {
            let c = q.cut_left(30.0);
            p.icon('\u{e76c}', rect(c.x + 1.0, c.y, c.w, c.h), 9.0, l.text);
        }
        for i in from..way.len() {
            let c = q.cut_left((wide[i] - 26.0).min(q.w - 26.0).max(0.0));
            self.light(p, c, 5.2, Hit::Crumb(i), l.hover);
            p.text(&names[i], c.inset(8.0, 0.0), style(14.0, l.text, Align::Left));
            spots.push((c, Hit::Crumb(i)));
            chevron(p, &mut q, Hit::Inside(i), spots);
        }
    }
    fn draw_commands(&self, p: &mut Painter, r: Rect, t: Option<&Tab>, spots: &mut Vec<(Rect, Hit)>, l: &Look) {
        let can = self.can(t);
        let mut x = 7.0;
        let button = |p: &mut Painter, x: &mut f32, s: Sign, text: &str, more: bool, on: bool, h: Hit, spots: &mut Vec<(Rect, Hit)>| {
            let tw = if text.is_empty() { 0.0 } else { p.measure(text, 12.0, 400).ceil() + 9.0 };
            let b = rect(*x, r.cy() - 18.0, if text.is_empty() { 40.0 } else { 26.0 + tw + if more { 24.0 } else { 10.0 } }, 36.0);
            if on {
                self.light(p, b, 5.2, h, if self.down.get() == Some(h) { l.press } else { l.hover });
                spots.push((b, h));
            }
            let (c, a) = if on { (l.text, l.accent) } else { (l.faint, l.accent.alpha(0.4)) };
            let i = if text.is_empty() { b } else { rect(b.x + 10.0, b.y, 16.0, b.h) };
            sign(p, s, i, c, a);
            if !text.is_empty() {
                p.text(text, rect(b.x + 35.0, b.y, tw, b.h), style(12.0, c, Align::Left));
            }
            if more {
                p.icon('\u{e70d}', rect(b.right() - 20.0, b.y, 12.0, b.h), 8.0, c);
            }
            *x = b.right() + 8.0;
        };
        let bar = |p: &mut Painter, x: &mut f32| {
            p.fill(rect(*x - 2.0, r.y + 7.0, 1.0, r.h - 14.0), 0.0, l.line.alpha(0.6));
            *x += 6.0;
        };
        button(p, &mut x, Sign::New, &self.words.frame(50195, "New"), true, can.make, Hit::New, spots);
        bar(p, &mut x);
        for (s, h, on) in [
            (Sign::Cut, Hit::Cut, can.take),
            (Sign::Copy, Hit::Copy, can.copy),
            (Sign::Paste, Hit::Paste, can.paste),
            (Sign::Rename, Hit::Rename, can.rename),
            (Sign::Share, Hit::Share, can.share),
            (Sign::Delete, Hit::Delete, can.delete),
        ] {
            button(p, &mut x, s, "", false, on, h, spots);
        }
        bar(p, &mut x);
        let at_home = t.and_then(|t| t.b.place()).is_some_and(|i| home(&i));
        let lines = if !at_home && t.and_then(|t| t.b.mode()).is_some_and(|m| m.0 == FVM_DETAILS) { Sign::Lines } else { Sign::View };
        // What does not fit any more is in the menu with the dots.
        let end = r.right() - 60.0 - 120.0;
        for (s, text, h, on) in
            [(Sign::Sort, tr("Sort").to_string(), Hit::Sort, can.sort), (lines, self.words.frame(49933, "View"), Hit::View, true), (Sign::Filter, self.words.frame(50290, "Filter"), Hit::Filter, true)]
        {
            if (h != Hit::Filter || at_home) && x + p.measure(&text, 12.0, 400) + 70.0 < end {
                button(p, &mut x, s, &text, true, on, h, spots);
            }
        }
        bar(p, &mut x);
        let m = rect(x - 3.0, r.cy() - 18.0, 40.0, 36.0);
        self.light(p, m, 5.2, Hit::More, l.hover);
        p.icon('\u{e712}', m, 19.0, l.text);
        spots.push((m, Hit::More));
        let text = self.words.frame(41733, "Details");
        let w = p.measure(&text, 12.0, 400).ceil() + 46.0;
        let mut x = (r.right() - w - 12.0).max(m.right() + 4.0);
        if self.ways.preview.get() {
            p.fill(rect(x, r.cy() - 18.0, w, 36.0), 5.2, l.hover);
        }
        button(p, &mut x, Sign::Details, &text, false, true, Hit::Details, spots);
    }
    fn can(&self, t: Option<&Tab>) -> Can {
        let Some(t) = t else { return Can::default() };
        let real = t.b.place().is_some_and(|i| can(&i, SFGAO_FILESYSTEM) || can(&i, SFGAO_STORAGE));
        let all = t.b.selected();
        let every = |f: SFGAO_FLAGS| !all.is_empty() && all.iter().all(|i| can(i, f));
        // Files that were copied, by what they are called on the clipboard.
        let paste = unsafe { IsClipboardFormatAvailable(15) }.is_ok();
        Can {
            make: real,
            take: every(SFGAO_CANMOVE),
            copy: every(SFGAO_CANCOPY),
            paste: real && paste,
            rename: every(SFGAO_CANRENAME),
            share: every(SFGAO_STREAM),
            delete: every(SFGAO_CANDELETE),
            sort: !t.b.place().is_some_and(|i| home(&i)),
        }
    }

    // What the pointer and the keys do.

    fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        self.spots.borrow().iter().rev().find(|(r, _)| r.contains(x, y)).map(|s| s.1)
    }
    fn hover(&self, h: Option<Hit>) {
        if self.hot.replace(h) != h {
            self.hush();
            if let Some(h) = h.filter(|h| !self.glow.borrow().iter().any(|g| g.0 == *h)) {
                self.glow.borrow_mut().push((h, 0.0));
            }
            self.beat.keep(self.h, MOVES, Duration::from_millis(60));
            if h.is_some() {
                unsafe { SetTimer(Some(self.h), 1, 600, None) };
            }
        }
    }
    /// What lights up under the pointer does so softly, and goes out softly.
    fn light(&self, p: &Painter, r: Rect, q: f32, h: Hit, c: Color) {
        if let Some((_, k)) = self.glow.borrow().iter().find(|g| g.0 == h) {
            p.fill(r, q, c.alpha(c.a * k));
        }
    }
    /// One picture further for all that is not where it belongs yet.
    fn move_on(&self) {
        let now = Instant::now();
        let dt = (now - self.last.replace(now)).as_secs_f32().min(0.03);
        let m = self.motion.get();
        let pace = match m.speed {
            smooth_motion::Speed::Relaxed => 0.72,
            smooth_motion::Speed::Normal => 1.0,
            smooth_motion::Speed::Snappy => 1.4,
        };
        let near = |time: f32| if m.reduced { 1.0 } else { 1.0 - (-dt * pace / time).exp() };
        let mut moving = false;
        let mut ease = |v: &mut f32, to: f32, time: f32, eps: f32| {
            *v += (to - *v) * near(time);
            if (to - *v).abs() < eps {
                *v = to;
            } else {
                moving = true;
            }
        };
        let hot = self.hot.get();
        for (h, k) in self.glow.borrow_mut().iter_mut() {
            // It comes at once and stays for a moment, as in Windows.
            let on = hot == Some(*h);
            ease(k, on as u8 as f32, if on { 0.022 } else { 0.055 }, 0.02);
        }
        self.glow.borrow_mut().retain(|g| g.1 > 0.0 || hot == Some(g.0));
        let (each, tabs) = (self.each(), self.tabs.borrow());
        for (id, x, w) in self.lanes.borrow_mut().iter_mut() {
            if let Some(i) = tabs.iter().position(|t| t.id == *id) {
                ease(x, 8.0 + each * i as f32, 0.055, 0.4);
                ease(w, each, 0.055, 0.4);
            }
        }
        drop(tabs);
        if moving {
            self.beat.keep(self.h, MOVES, Duration::from_millis(60));
        }
        self.paint();
    }
    /// How wide a tab is.
    fn each(&self) -> f32 {
        let room = (self.size().0 - 8.0 - CAPTION * 3.0 - 40.0 - 24.0).max(60.0);
        (room / self.tabs.borrow().len().max(1) as f32).min(TAB)
    }
    fn hush(&self) {
        let _ = unsafe { KillTimer(Some(self.h), 1) };
        if let Some(t) = self.tip.take() {
            t.hide();
        }
    }
    fn say(&self) {
        let _ = unsafe { KillTimer(Some(self.h), 1) };
        let Some(h) = self.hot.get() else { return };
        let Some(r) = self.spots.borrow().iter().find(|s| s.1 == h).map(|s| s.0) else { return };
        let w = &self.words;
        let text = match h {
            Hit::Back => w.frame(14348, "Back (Alt + Left Arrow)"),
            Hit::Forward => w.frame(14349, "Forward (Alt + Right Arrow)"),
            Hit::Up => w.frame(14343, "Up (Alt + Up Arrow)"),
            Hit::Cut => w.frame(50217, "Cut (Ctrl+X)"),
            Hit::Copy => w.frame(50219, "Copy (Ctrl+C)"),
            Hit::Paste => w.frame(50218, "Paste (Ctrl+V)"),
            Hit::Rename => w.frame(50220, "Rename (F2)"),
            Hit::Share => w.frame(49928, "Share"),
            Hit::Delete => w.frame(50228, "Delete (Ctrl+D)"),
            Hit::Details => w.frame(50234, "Details pane"),
            Hit::Tab(n) => self.tabs.borrow().get(n).map(|t| t.name.borrow().clone()).unwrap_or_default(),
            _ => return,
        };
        let mut p = POINT { x: self.px(r.cx()), y: self.px(r.bottom() + 6.0) };
        let _ = unsafe { ClientToScreen(self.h, &mut p) };
        *self.tip.borrow_mut() = Tip::new(&self.gfx, self.h, &self.look.get(), &text, p.x, p.y).ok();
    }
    fn press(&self, h: Hit) {
        let t = self.tab();
        let b = t.as_ref().map(|t| &t.b);
        match h {
            Hit::Tab(n) => {
                if n != self.at.get() {
                    self.show_tab(n);
                }
            }
            Hit::CloseTab(n) => self.close_tab(n),
            Hit::NewTab => {
                if let Ok(i) = start() {
                    self.add(&i, true);
                }
            }
            Hit::Min => unsafe {
                let _ = ShowWindow(self.h, SW_MINIMIZE);
            },
            Hit::Max => unsafe {
                let _ = ShowWindow(self.h, if IsZoomed(self.h).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
            },
            Hit::Close => unsafe {
                let _ = PostMessageW(Some(self.h), WM_CLOSE, WPARAM(0), LPARAM(0));
            },
            Hit::Address => self.start_typing(Typed::Address),
            Hit::Search => self.start_typing(Typed::Search),
            _ => {
                let Some(b) = b else { return };
                match h {
                    Hit::Back => b.back(-1),
                    Hit::Forward => b.back(1),
                    Hit::Up => b.up(),
                    Hit::Refresh => b.refresh(),
                    Hit::Crumb(n) => {
                        let to = b.here.borrow().get(n).cloned();
                        if let Some(to) = to {
                            let _ = b.go(&to);
                        }
                    }
                    Hit::Cut => b.verb(s!("cut")),
                    Hit::Copy => b.verb(s!("copy")),
                    Hit::Paste => b.ground(s!("paste")),
                    Hit::Rename => b.rename(),
                    Hit::Share => b.verb(s!("Windows.ModernShare")),
                    Hit::Delete => b.verb(s!("delete")),
                    Hit::Details => self.carry_out(Do::Preview),
                    Hit::Inside(_) | Hit::Hidden | Hit::New | Hit::Sort | Hit::View | Hit::Filter | Hit::More => self.menu(h, b),
                    _ => {}
                }
            }
        }
    }
    fn menu(&self, h: Hit, b: &Browser) {
        self.hush();
        let Some(r) = self.spots.borrow().iter().find(|s| s.1 == h).map(|s| s.0) else { return };
        let w = &self.words;
        let g = Icon::Glyph;
        let all: Vec<Item<Do>> = match h {
            Hit::Inside(n) => {
                let Some(i) = b.here.borrow().get(n).cloned() else { return };
                folders(&i).into_iter().map(|f| Item::new(g(glyph(&f)), name(&f, SIGDN_NORMALDISPLAY), Do::Go(f))).collect()
            }
            Hit::Hidden => {
                let seen = self.spots.borrow().iter().filter_map(|s| if let Hit::Crumb(n) = s.1 { Some(n) } else { None }).min().unwrap_or(0);
                b.here.borrow()[..seen].iter().rev().map(|f| Item::new(g(glyph(f)), name(f, SIGDN_NORMALDISPLAY), Do::Go(f.clone()))).collect()
            }
            Hit::New => vec![Item::new(g('\u{e8f4}'), bare(&w.frame(50221, "New folder")), Do::Folder).keys("Ctrl+Shift+N"), Item::new(g('\u{e71b}'), w.shell(30397, "Shortcut"), Do::Shortcut)],
            Hit::Sort => {
                let (by, up) = b.sorted().unwrap_or_default();
                let group = b.grouped();
                let columns = b.columns();
                let mut all: Vec<_> = columns.iter().map(|c| Item::new(Icon::None, &c.name, Do::SortBy(c.key)).dot(c.key == by)).collect();
                all.push(Item::line());
                all.push(Item::new(Icon::None, w.shell(37468, "Ascending"), Do::Upwards(true)).dot(up));
                all.push(Item::new(Icon::None, w.shell(37470, "Descending"), Do::Upwards(false)).dot(!up));
                all.push(Item::line());
                let mut groups: Vec<_> = columns.iter().map(|c| Item::new(Icon::None, &c.name, Do::GroupBy(Some(c.key))).dot(group.is_some_and(|g| g.0 == c.key))).collect();
                groups.push(Item::new(Icon::None, w.shell(9808, "(None)"), Do::GroupBy(None)).dot(group.is_none()));
                groups.push(Item::line());
                groups.push(Item::new(Icon::None, w.shell(37468, "Ascending"), Do::GroupUpwards(true)).dot(group.is_some_and(|g| g.1)).usable(group.is_some()));
                groups.push(Item::new(Icon::None, w.shell(37470, "Descending"), Do::GroupUpwards(false)).dot(group.is_some_and(|g| !g.1)).usable(group.is_some()));
                all.push(Item::opens(Icon::None, w.shell(37462, "Group by"), groups));
                all
            }
            Hit::View => {
                let now = b.mode();
                let is = |m: FOLDERVIEWMODE, s: i32| now.is_some_and(|(n, z)| n == m && (m != FVM_ICON || z == s));
                let mut all: Vec<_> = [
                    (41728, "Extra large icons", '\u{e91b}', FVM_ICON, 256, "Ctrl+Shift+1"),
                    (41729, "Large icons", '\u{e739}', FVM_ICON, 96, "Ctrl+Shift+2"),
                    (41730, "Medium icons", '\u{f0e2}', FVM_ICON, 48, "Ctrl+Shift+3"),
                    (41731, "Small icons", '\u{e80a}', FVM_SMALLICON, 16, "Ctrl+Shift+4"),
                    (41732, "List", '\u{e8fd}', FVM_LIST, 16, "Ctrl+Shift+5"),
                    (41733, "Details", '\u{e9d5}', FVM_DETAILS, 16, "Ctrl+Shift+6"),
                    (41734, "Tiles", '\u{eca5}', FVM_TILE, 48, "Ctrl+Shift+7"),
                    (41735, "Content", '\u{e8a4}', FVM_CONTENT, 32, "Ctrl+Shift+8"),
                ]
                .into_iter()
                .map(|(id, or, i, m, s, k)| Item::new(g(i), w.frame(id, or), Do::Mode(m, s)).dot(is(m, s)).keys(k))
                .collect();
                let s = shown();
                all.push(Item::line());
                all.push(Item::new(Icon::Sign(Sign::Details), bare(&w.frame(50224, "Preview pane")), Do::Preview).tick(self.ways.preview.get()).keys("Alt+P"));
                let peeks = crate::place::flag("peek", true);
                if peeks {
                    all.push(Item::new(g('\u{e7b3}'), tr("Quick preview"), Do::Peek).keys("Alt+Space"));
                }
                all.push(Item::line());
                all.push(Item::opens(
                    Icon::None,
                    w.frame(49937, "Show"),
                    vec![
                        Item::new(Icon::None, w.frame(50194, "Navigation pane"), Do::Tree).tick(self.ways.tree.get()),
                        Item::new(Icon::None, w.shell(37588, "Item check boxes"), Do::Boxes).tick(s.0),
                        Item::new(Icon::None, w.shell(37570, "File name extensions"), Do::Endings).tick(s.1),
                        Item::new(Icon::None, w.shell(37572, "Hidden items"), Do::Secret).tick(s.2),
                        Item::new(Icon::None, tr("Sizes of folders"), Do::Sizes).tick(crate::place::flag("sizes", true)),
                        Item::new(Icon::None, tr("Quick preview"), Do::Peeks).tick(peeks),
                    ],
                ));
                all
            }
            Hit::Filter => {
                let now = self.ways.filter.get();
                let mut all = vec![Item::new(Icon::None, w.frame(50292, "All file types"), Do::Only(&[])).dot(now.is_empty()), Item::line()];
                all.extend(KINDS.iter().map(|(id, e)| Item::new(Icon::None, w.frame(*id, e[0]), Do::Only(e)).dot(now == *e)));
                all
            }
            _ => {
                let some = b.count(true) > 0;
                vec![
                    Item::new(g('\u{e7a7}'), bare(&w.frame(50229, "Undo")), Do::Undo).keys("Ctrl+Z"),
                    Item::line(),
                    Item::new(g('\u{e718}'), w.shell(51601, "Pin to Quick access"), Do::Pin).usable(b.selected_folder().is_some() || !some),
                    Item::new(g('\u{e62f}'), w.shell(30329, "Copy path"), Do::Path).keys("Ctrl+Shift+C").usable(some),
                    Item::line(),
                    Item::new(g('\u{e8b3}'), bare(&w.frame(50223, "Select all")), Do::All).keys("Ctrl+A"),
                    Item::new(g('\u{e8e6}'), w.shell(37378, "Select none"), Do::Nothing).usable(some),
                    Item::new(Icon::None, w.shell(37380, "Invert selection"), Do::Others),
                    Item::line(),
                    Item::new(g('\u{e946}'), bare(&w.frame(50222, "Properties")), Do::About).keys("Alt+Enter"),
                    Item::new(g('\u{e713}'), w.shell(37459, "Options"), Do::Options),
                ]
            }
        };
        if all.is_empty() {
            return;
        }
        let mut p = POINT { x: self.px(r.x), y: self.px(r.bottom() + 4.0) };
        let _ = unsafe { ClientToScreen(self.h, &mut p) };
        let chosen = choose(&self.gfx, self.h, &self.look.get(), &all, p.x, p.y).cloned();
        self.down.set(None);
        self.hover(None);
        self.paint();
        if let Some(d) = chosen {
            self.carry_out(d);
        }
    }
    fn carry_out(&self, d: Do) {
        let Some(t) = self.tab() else { return };
        let b = &t.b;
        match d {
            Do::Go(i) => {
                let _ = b.go(&i);
            }
            Do::Folder => b.ground(s!("NewFolder")),
            Do::Shortcut => b.ground(s!("NewLink")),
            Do::Mode(m, s) => b.set_mode(m, s),
            Do::SortBy(k) => {
                let up = b.sorted().is_none_or(|s| s.1);
                b.sort(k, up);
            }
            Do::Upwards(up) => {
                if let Some((k, _)) = b.sorted() {
                    b.sort(k, up);
                }
            }
            Do::GroupBy(k) => b.group(k, b.grouped().is_none_or(|g| g.1)),
            Do::GroupUpwards(up) => b.group(b.grouped().map(|g| g.0), up),
            Do::Only(f) => b.filter(f),
            Do::Preview | Do::Tree => {
                let (w, n) = if matches!(d, Do::Tree) { (&self.ways.tree, "tree") } else { (&self.ways.preview, "preview") };
                w.set(!w.get());
                crate::place::set_flag(n, w.get());
                for t in self.tabs.borrow().clone() {
                    t.b.again();
                }
            }
            Do::Peek => self.peek(),
            Do::Peeks => {
                crate::place::set_flag("peek", !crate::place::flag("peek", true));
                self.put_away();
            }
            Do::Sizes => {
                let on = !crate::place::flag("sizes", true);
                crate::place::set_flag("sizes", on);
                crate::sizes::ON.store(on, std::sync::atomic::Ordering::Relaxed);
                b.refresh();
            }
            Do::Boxes | Do::Endings | Do::Secret => {
                toggle(&d);
                b.refresh();
            }
            Do::Undo => b.undo(),
            Do::Pin => {
                if b.count(true) > 0 {
                    b.verb(s!("pintohome"));
                } else if let Some(i) = b.place() {
                    let _ = unsafe {
                        i.BindToHandler::<_, IContextMenu>(None, &BHID_SFUIObject)
                            .and_then(|m| m.InvokeCommand(&CMINVOKECOMMANDINFO { cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32, hwnd: self.h, lpVerb: s!("pintohome"), ..Default::default() }))
                    };
                }
            }
            Do::Path => b.verb(s!("copyaspath")),
            Do::All => b.select(false),
            Do::Nothing => {
                if let Ok(v) = b.view() {
                    let _ = unsafe { v.SelectItem(-1, SVSI_DESELECTOTHERS.0 as u32) };
                }
            }
            Do::Others => b.select(true),
            Do::About => {
                if b.count(true) > 0 {
                    b.verb(s!("properties"));
                } else {
                    b.ground(s!("properties"));
                }
            }
            Do::Options => {
                util::run(&util::system("rundll32.exe"), "shell32.dll,Options_RunDLL 0", false);
            }
        }
        self.paint();
    }

    // Typing an address or something to look for.

    fn start_typing(&self, what: Typed) {
        self.stop_typing();
        let Some(r) = self.spots.borrow().iter().find(|s| s.1 == if what == Typed::Address { Hit::Address } else { Hit::Search }).map(|s| s.0) else { return };
        let Some(t) = self.tab() else { return };
        let text = if what == Typed::Address { t.b.place().map(|i| name(&i, SIGDN_DESKTOPABSOLUTEEDITING)).unwrap_or_default() } else { t.b.asked().unwrap_or_default() };
        let r = rect(r.x + 9.0, r.y + 6.0, r.w - if what == Typed::Search { 46.0 } else { 18.0 }, 20.0);
        unsafe {
            // Above the glass of Windows only a window with a surface of its own keeps its letters.
            let made = CreateWindowExW(
                WS_EX_LAYERED,
                w!("EDIT"),
                &HSTRING::from(text),
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                self.px(r.x),
                self.px(r.y),
                self.px(r.w),
                self.px(r.h),
                Some(self.h),
                None,
                None,
                None,
            );
            let Ok(e) = made else { return };
            let _ = SetLayeredWindowAttributes(e, COLORREF(0), 255, LWA_ALPHA);
            SendMessageW(e, WM_SETFONT, Some(WPARAM(self.font.get().0 as usize)), Some(LPARAM(1)));
            SendMessageW(e, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
            if what == Typed::Address {
                let _ = SHAutoComplete(e, SHACF_FILESYS_DIRS | SHACF_AUTOSUGGEST_FORCE_ON | SHACF_AUTOAPPEND_FORCE_OFF);
            }
            self.edit.set(Some((e, what)));
            let _ = SetFocus(Some(e));
        }
        self.paint();
    }
    fn stop_typing(&self) {
        if let Some((e, _)) = self.edit.take() {
            let _ = unsafe { DestroyWindow(e) };
            self.paint();
        }
    }
    fn typed(&self) {
        let Some((e, what)) = self.edit.get() else { return };
        let mut b = vec![0u16; 4096];
        let n = unsafe { GetWindowTextW(e, &mut b) } as usize;
        let text = String::from_utf16_lossy(&b[..n]).trim().trim_matches('"').to_string();
        self.stop_typing();
        let Some(t) = self.tab() else { return };
        if !text.is_empty() {
            match what {
                Typed::Address => self.go_to(&t.b, &text),
                Typed::Search => {
                    let _ = t.b.find(&text);
                }
            }
        }
        t.b.focus();
    }
    fn go_to(&self, b: &Browser, text: &str) {
        let full = crate::place::expand(text);
        match item(&full) {
            Ok(i) if can(&i, SFGAO_FOLDER) => {
                let _ = b.go(&i);
            }
            _ => {
                // A file, a program or a page, started as if from this folder.
                let here = b.place().filter(|i| can(i, SFGAO_FILESYSTEM)).map(|i| name(&i, SIGDN_FILESYSPATH)).unwrap_or_default();
                let (what, rest) = crate::place::command(&full);
                unsafe { ShellExecuteW(Some(self.h), None, &HSTRING::from(what), &HSTRING::from(rest), &HSTRING::from(here), SW_SHOWNORMAL) };
            }
        }
    }

    /// Whether a key is for the window, and then what it does. Everything else belongs to the files.
    fn key(&self, m: &MSG) -> bool {
        let k = VIRTUAL_KEY(m.wParam.0 as u16);
        if let Some((e, _)) = self.edit.get() {
            if m.hwnd == e {
                match k {
                    VK_RETURN => self.typed(),
                    VK_ESCAPE => {
                        self.stop_typing();
                        if let Some(t) = self.tab() {
                            t.b.focus();
                        }
                    }
                    _ => return false,
                }
                return true;
            }
        }
        let (ctrl, shift, alt) = (held(VK_CONTROL), held(VK_SHIFT), held(VK_MENU));
        let Some(t) = self.tab() else { return false };
        // While a file gets a new name the keys are for that.
        let naming = unsafe {
            let mut c = [0u16; 16];
            let n = GetClassNameW(GetFocus(), &mut c) as usize;
            c[..n] == *w!("Edit").as_wide()
        };
        let count = self.tabs.borrow().len();
        match (ctrl, shift, alt, k) {
            (true, false, false, VK_T) => self.press(Hit::NewTab),
            (true, false, false, VK_W | VK_F4) => self.close_tab(self.at.get()),
            (true, false, false, VK_N) => {
                let p = t.b.place().map(|i| name(&i, SIGDN_DESKTOPABSOLUTEPARSING)).unwrap_or_default();
                crate::another(&p);
            }
            (true, true, false, VK_N) => self.carry_out(Do::Folder),
            (true, _, false, VK_TAB) => self.show_tab((self.at.get() + if shift { count - 1 } else { 1 }) % count),
            (true, false, false, VK_L) | (false, false, true, VK_D) | (false, false, false, VK_F4) => self.start_typing(Typed::Address),
            (true, false, false, VK_F | VK_E) | (false, false, false, VK_F3) => self.start_typing(Typed::Search),
            (false, false, true, VK_LEFT) => t.b.back(-1),
            (false, false, true, VK_RIGHT) => t.b.back(1),
            (false, false, false, VK_BACK) if !naming => t.b.back(-1),
            (false, false, true, VK_UP) => t.b.up(),
            (false, false, true, VK_P) => self.carry_out(Do::Preview),
            (false, false, true, VK_SPACE) if crate::place::flag("peek", true) => {
                // Held down it stays as it is.
                if m.lParam.0 & 1 << 30 == 0 {
                    self.peek();
                }
            }
            (false, false, false, VK_ESCAPE) if !naming && self.peek.borrow().is_some() => self.put_back(),
            (false, false, false, VK_SPACE) if !naming && self.peek.borrow().as_ref().is_some_and(|p| p.play()) => {}
            // A file that is being looked at could not be changed.
            (_, _, false, VK_DELETE) | (false, false, false, VK_F2) => {
                if let Some(p) = &*self.peek.borrow() {
                    p.leave();
                }
                return false;
            }
            (false, false, false, VK_F5) | (true, false, false, VK_R) if !naming => t.b.refresh(),
            (true, false, false, VIRTUAL_KEY(n @ 0x31..=0x39)) => self.show_tab(if n == 0x39 { count - 1 } else { (n - 0x31) as usize }),
            _ => return false,
        }
        true
    }

    fn message(&self, m: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        let here = || ((l.0 & 0xffff) as i16 as i32, (l.0 >> 16) as i16 as i32);
        let dip = |(x, y): (i32, i32)| (x as f32 / self.scale.get(), y as f32 / self.scale.get());
        let inner = || {
            let (x, y) = here();
            let mut p = POINT { x, y };
            let _ = unsafe { ScreenToClient(self.h, &mut p) };
            dip((p.x, p.y))
        };
        unsafe {
            match m {
                TOLD => self.told(w.0, l.0),
                ASKS if w.0 == 2 => {
                    let p = self.gone.take();
                    drop(p);
                }
                MOVES => {
                    self.beat.heard();
                    self.move_on();
                }
                ASKS => {
                    if w.0 == 1 {
                        if let Some(t) = self.tab() {
                            if t.b.selected_folder().is_some() {
                                t.b.open_selected();
                            } else {
                                t.b.verb(PCSTR::null());
                            }
                        }
                    }
                    self.put_back();
                }
                // Not right away: more may follow, and a view that is still filling takes it amiss.
                SIZED => {
                    SetTimer(Some(self.h), 2, 400, None);
                }
                WM_TIMER if w.0 == 2 => {
                    let _ = KillTimer(Some(self.h), 2);
                    if let Some(t) = self.tab() {
                        t.b.freshen(&crate::sizes::news());
                    }
                }
                WM_NCCALCSIZE if w.0 != 0 => {
                    let p = &mut *(l.0 as *mut NCCALCSIZE_PARAMS);
                    let top = p.rgrc[0].top;
                    let r = DefWindowProcW(self.h, m, w, l);
                    // No bar of Windows at the top; a window that fills the screen hangs over its edge by this much.
                    p.rgrc[0].top = top;
                    if IsZoomed(self.h).as_bool() {
                        let d = GetDpiForWindow(self.h);
                        p.rgrc[0].top += GetSystemMetricsForDpi(SM_CYSIZEFRAME, d) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, d);
                    }
                    return Some(r);
                }
                WM_NCHITTEST => {
                    let r = DefWindowProcW(self.h, m, w, l);
                    if r.0 != HTCLIENT as isize {
                        return Some(r);
                    }
                    let (x, y) = inner();
                    let hit = self.hit(x, y);
                    let at = match hit {
                        Some(Hit::Max) => HTMAXBUTTON,
                        Some(Hit::Min) => HTMINBUTTON,
                        Some(Hit::Close) => HTCLOSE,
                        _ if y < 5.0 && !IsZoomed(self.h).as_bool() => HTTOP,
                        None if y < STRIP => HTCAPTION,
                        _ => HTCLIENT,
                    };
                    return Some(LRESULT(at as isize));
                }
                WM_MOUSEMOVE | WM_NCMOUSEMOVE => {
                    let (x, y) = if m == WM_MOUSEMOVE { dip(here()) } else { inner() };
                    let flags = TME_LEAVE | if m == WM_MOUSEMOVE { Default::default() } else { TME_NONCLIENT };
                    let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: flags, hwndTrack: self.h, dwHoverTime: 0 });
                    if let (Some(Hit::Tab(n)), true) = (self.down.get(), m == WM_MOUSEMOVE) {
                        self.drag_tab(n, x);
                    } else {
                        self.hover(self.hit(x, y));
                    }
                    if m == WM_NCMOUSEMOVE {
                        return None;
                    }
                }
                WM_MOUSELEAVE | WM_NCMOUSELEAVE => self.hover(None),
                WM_LBUTTONDOWN | WM_NCLBUTTONDOWN => {
                    let (x, y) = if m == WM_LBUTTONDOWN { dip(here()) } else { inner() };
                    let h = self.hit(x, y);
                    if m == WM_NCLBUTTONDOWN && !matches!(h, Some(Hit::Min | Hit::Max | Hit::Close)) {
                        return None;
                    }
                    self.hush();
                    self.down.set(h);
                    self.paint();
                    match h {
                        // Menus open at once, and a tab comes forward before it is dragged.
                        Some(Hit::Inside(_) | Hit::Hidden | Hit::New | Hit::Sort | Hit::View | Hit::Filter | Hit::More) => self.press(h.unwrap()),
                        Some(Hit::Tab(_)) => {
                            self.press(h.unwrap());
                            self.down.set(h);
                            SetCapture(self.h);
                        }
                        None => self.stop_typing(),
                        _ => {}
                    }
                }
                WM_LBUTTONUP | WM_NCLBUTTONUP => {
                    let (x, y) = if m == WM_LBUTTONUP { dip(here()) } else { inner() };
                    let (h, d) = (self.hit(x, y), self.down.take());
                    if GetCapture() == self.h {
                        let _ = ReleaseCapture();
                    }
                    self.paint();
                    match h {
                        Some(Hit::Tab(_)) => {}
                        Some(h) if d == Some(h) => self.press(h),
                        _ if m == WM_NCLBUTTONUP => return None,
                        _ => {}
                    }
                }
                WM_MBUTTONUP => {
                    let (x, y) = dip(here());
                    if let Some(Hit::Tab(n) | Hit::CloseTab(n)) = self.hit(x, y) {
                        self.close_tab(n);
                    }
                }
                WM_TIMER if w.0 == 1 => self.say(),
                WM_TIMER if w.0 == 3 => {
                    let _ = KillTimer(Some(self.h), 3);
                    util::thread("index", smooth_platform::files::index::refresh);
                }
                WM_APPCOMMAND => {
                    let t = self.tab()?;
                    match (l.0 >> 16) as u32 & 0xfff {
                        1 => t.b.back(-1),
                        2 => t.b.back(1),
                        3 => t.b.refresh(),
                        _ => return None,
                    }
                    return Some(LRESULT(1));
                }
                WM_ACTIVATE => {
                    if w.0 & 0xffff == 0 {
                        self.hush();
                        if GetCapture() == self.h {
                            // A menu that is open closes.
                            let _ = ReleaseCapture();
                            let _ = PostMessageW(Some(self.h), WM_NULL, WPARAM(0), LPARAM(0));
                        }
                    } else {
                        self.paint();
                    }
                }
                WM_SETFOCUS => {
                    if let Some(t) = self.tab() {
                        t.b.focus();
                    }
                }
                WM_COMMAND if (w.0 >> 16) as u32 == EN_KILLFOCUS && self.edit.get().is_some_and(|e| e.0 .0 as isize == l.0) => {
                    // Not from inside of its own message.
                    let _ = PostMessageW(Some(self.h), LEFT, WPARAM(l.0 as usize), LPARAM(0));
                }
                LEFT => {
                    if self.edit.get().is_some_and(|e| e.0 .0 as usize == w.0 && GetFocus() != e.0) {
                        self.stop_typing();
                    }
                }
                WM_CTLCOLOREDIT => {
                    let k = self.look.get();
                    let dc = HDC(w.0 as _);
                    SetTextColor(dc, colorref(if k.dark { Color::WHITE } else { Color::BLACK }));
                    SetBkColor(dc, colorref(k.typing));
                    return Some(LRESULT(self.back.get().0 as isize));
                }
                WM_ERASEBKGND => {
                    let mut r = RECT::default();
                    let _ = GetClientRect(self.h, &mut r);
                    let (dc, all) = (HDC(w.0 as _), r);
                    r.bottom = self.px(STRIP + ROW);
                    // Black is where the glass of Windows shows.
                    FillRect(dc, &r, HBRUSH(GetStockObject(BLACK_BRUSH).0));
                    let b = CreateSolidBrush(colorref(self.look.get().ground));
                    FillRect(dc, &RECT { top: r.bottom, ..all }, b);
                    let _ = DeleteObject(b.into());
                    return Some(LRESULT(1));
                }
                WM_SIZE => {
                    self.stop_typing();
                    if let Some(t) = self.tab() {
                        t.b.resize(self.body());
                    }
                    self.lanes.borrow_mut().clear();
                    self.paint();
                }
                WM_DPICHANGED => {
                    self.scale.set((w.0 & 0xffff) as f32 / 96.0);
                    self.dress();
                    let r = &*(l.0 as *const RECT);
                    let _ = SetWindowPos(self.h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                }
                WM_SETTINGCHANGE => {
                    let l = Look::now();
                    if self.look.replace(l) != l {
                        crate::follow_theme(l.dark);
                        self.dress();
                        if let Some(p) = &*self.peek.borrow() {
                            p.dress(l);
                        }
                        let _ = InvalidateRect(Some(self.h), None, true);
                        self.paint();
                    }
                    return None;
                }
                WM_CLOSE => {
                    self.hush();
                    self.put_away();
                    crate::place::remember(self.h);
                    self.stop_typing();
                    let all = std::mem::take(&mut *self.tabs.borrow_mut());
                    drop(all);
                    let _ = DestroyWindow(self.h);
                }
                WM_DESTROY => PostQuitMessage(0),
                _ => return None,
            }
        }
        Some(LRESULT(0))
    }
    fn drag_tab(&self, n: usize, x: f32) {
        let to = { self.spots.borrow().iter().find(|(r, h)| matches!(h, Hit::Tab(i) if *i != n) && x > r.x + r.w * 0.25 && x < r.right() - r.w * 0.25).map(|s| s.1) };
        if let Some(Hit::Tab(to)) = to {
            self.tabs.borrow_mut().swap(n, to);
            self.at.set(to);
            self.down.set(Some(Hit::Tab(to)));
            self.paint();
        }
    }

    pub fn run(&self) {
        let mut m = MSG::default();
        unsafe {
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                if matches!(m.message, WM_KEYDOWN | WM_SYSKEYDOWN) && self.key(&m) {
                    continue;
                }
                if (WM_KEYFIRST..=WM_KEYLAST).contains(&m.message) && self.tab().is_some_and(|t| t.b.holds(m.hwnd) && t.b.takes(&m)) {
                    continue;
                }
                if m.message == WM_MBUTTONUP {
                    if let Some(f) = self.tab().and_then(|t| under(&t.b, &m)) {
                        self.add(&f, false);
                        self.paint();
                        continue;
                    }
                }
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
    }
}
/// The field that was typed into has lost the keyboard.
const LEFT: u32 = TOLD + 1;

#[derive(Default)]
struct Can {
    make: bool,
    take: bool,
    copy: bool,
    paste: bool,
    rename: bool,
    share: bool,
    delete: bool,
    sort: bool,
}

/// The folder among the files that the middle button was pressed on.
fn under(b: &Browser, m: &MSG) -> Option<IShellItem> {
    unsafe {
        let mut c = [0u16; 16];
        let n = GetClassNameW(m.hwnd, &mut c) as usize;
        if !b.holds(m.hwnd) || c[..n] != *w!("DirectUIHWND").as_wide() {
            return None;
        }
        // Selected first, the way a click does it: that is the only way the view tells what lies where.
        SendMessageW(m.hwnd, WM_LBUTTONDOWN, Some(WPARAM(MK_LBUTTON.0 as usize)), Some(m.lParam));
        SendMessageW(m.hwnd, WM_LBUTTONUP, Some(WPARAM(0)), Some(m.lParam));
        b.selected_folder()
    }
}
fn held(k: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(k.0 as i32) < 0 }
}
fn colorref(c: Color) -> COLORREF {
    let b = |v: f32| (v * 255.0).round() as u32;
    COLORREF(b(c.r) | b(c.g) << 8 | b(c.b) << 16)
}
#[allow(non_snake_case)]
fn ExtractAssociated(size: i32) -> HICON {
    let mut i = HICON::default();
    unsafe { PrivateExtractIconsW(&wide_path(&util::explorer()), 0, size, size, Some(std::slice::from_mut(&mut i)), None, 0) };
    i
}
fn wide_path(p: &str) -> [u16; 260] {
    let mut b = [0u16; 260];
    p.encode_utf16().take(259).enumerate().for_each(|(i, c)| b[i] = c);
    b
}
fn small_icon(i: &IShellItem) -> Option<Rc<Bitmap>> {
    unsafe {
        let id = SHGetIDListFromObject(i).ok()?;
        let mut s = SHFILEINFOW::default();
        let n = SHGetFileInfoW(PCWSTR(id as _), Default::default(), Some(&mut s), size_of::<SHFILEINFOW>() as u32, SHGFI_PIDL | SHGFI_ICON | SHGFI_SMALLICON);
        windows::Win32::System::Com::CoTaskMemFree(Some(id as _));
        if n == 0 {
            return None;
        }
        let p = image::from_hicon(s.hIcon);
        let _ = DestroyIcon(s.hIcon);
        p.map(|p| Bitmap::new(p.w, p.h, p.bgra))
    }
}
fn home(i: &IShellItem) -> bool {
    HOME.ends_with(&name(i, SIGDN_DESKTOPABSOLUTEPARSING).to_lowercase())
}
/// The sign of a place in front of its address.
fn glyph(i: &IShellItem) -> char {
    let p = name(i, SIGDN_DESKTOPABSOLUTEPARSING).to_lowercase();
    let known = |id: &GUID| unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.map(|p| util::take(p).to_lowercase()).is_ok_and(|k| k == p);
    for (id, g) in [("f874310e", '\u{e80f}'), ("e88865ea", '\u{e91b}'), ("20d04fe0", '\u{e7f4}'), ("645ff040", '\u{e74d}'), ("f02c1a0d", '\u{ec27}')] {
        if p.starts_with("::{") && p[3..].starts_with(id) {
            return g;
        }
    }
    for (id, g) in [
        (&FOLDERID_Downloads, '\u{e896}'),
        (&FOLDERID_Documents, '\u{e8a5}'),
        (&FOLDERID_Pictures, '\u{e8b9}'),
        (&FOLDERID_Music, '\u{ec4f}'),
        (&FOLDERID_Videos, '\u{e714}'),
        (&FOLDERID_Desktop, '\u{e8fc}'),
    ] {
        if known(id) {
            return g;
        }
    }
    match p.len() {
        3 if p.ends_with(":\\") => '\u{eda2}',
        _ => '\u{e8b7}',
    }
}
/// The folders in a folder, as its arrow in the address lists them.
fn folders(i: &IShellItem) -> Vec<IShellItem> {
    let mut all = vec![];
    unsafe {
        let Ok(e) = i.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else { return all };
        let mut one = [None];
        let mut looked = 0;
        // More than this many nobody finds anything in, and a slow place must not hold up the window.
        while all.len() < 40 && looked < 4000 && e.Next(&mut one, None).is_ok() {
            let Some(f) = one[0].take() else { break };
            looked += 1;
            let about = f.GetAttributes(SFGAO_FOLDER | SFGAO_STREAM | SFGAO_HIDDEN).unwrap_or_default();
            if about.contains(SFGAO_FOLDER) && !about.contains(SFGAO_STREAM) && !about.contains(SFGAO_HIDDEN) {
                all.push(f);
            }
        }
    }
    all.sort_by_cached_key(|f| name(f, SIGDN_NORMALDISPLAY).to_lowercase());
    all
}
/// Where a new window begins, as set in the options of the File Explorer.
pub fn start() -> Result<IShellItem> {
    let to = util::reg_u32(windows::Win32::System::Registry::HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", "LaunchTo");
    match to {
        Some(1) => item(THIS_PC),
        Some(3) => unsafe { SHGetKnownFolderItem(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None) },
        _ => item(HOME).or_else(|_| item(THIS_PC)),
    }
}
/// What the File Explorer shows everywhere: boxes to tick, the endings of names, and hidden files.
fn shown() -> (bool, bool, bool) {
    let mut s = SHELLSTATEA::default();
    unsafe { SHGetSetSettings(Some(&mut s), SSF_SHOWALLOBJECTS | SSF_SHOWEXTENSIONS | SSF_AUTOCHECKSELECT, false) };
    (s._bitfield2 & 1 << 3 != 0, s._bitfield1 & 1 << 1 != 0, s._bitfield1 & 1 != 0)
}
fn toggle(d: &Do) {
    let mut s = SHELLSTATEA::default();
    unsafe {
        let all = SSF_SHOWALLOBJECTS | SSF_SHOWEXTENSIONS | SSF_AUTOCHECKSELECT;
        SHGetSetSettings(Some(&mut s), all, false);
        let which = match d {
            Do::Boxes => {
                s._bitfield2 ^= 1 << 3;
                SSF_AUTOCHECKSELECT
            }
            Do::Endings => {
                s._bitfield1 ^= 1 << 1;
                SSF_SHOWEXTENSIONS
            }
            _ => {
                s._bitfield1 ^= 1;
                SSF_SHOWALLOBJECTS
            }
        };
        SHGetSetSettings(Some(&mut s), which, true);
    }
}

unsafe extern "system" fn wnd(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let f = GetWindowLongPtrW(h, GWLP_USERDATA) as *const Frame;
    if let Some(f) = f.as_ref() {
        if let Some(r) = f.message(m, w, l) {
            return r;
        }
    }
    DefWindowProcW(h, m, w, l)
}
