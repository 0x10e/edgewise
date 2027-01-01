//! A look into a file without opening it: a window over the files that follows what is selected and leaves the keyboard alone.
use crate::flow::{motion, Beat};
use crate::inside::{self, Got, Want};
use crate::look::Look;
use crate::model::View;
use smooth_compose::{Align, Bitmap, Gfx, Layer, Painter, TextStyle};
use smooth_core::i18n::tr;
use smooth_core::papers::{letters, Block, Deck, Para, Shape, Side, Table, ROW};
use smooth_motion::{Motion, Spring};
use smooth_platform::image::Pixels;
use smooth_platform::util;
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::mpsc::{channel, Sender};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::Core::MediaSource;
use windows::Media::Playback::{MediaPlaybackState, MediaPlayer, MediaPlayerSurface};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_LOCAL_SERVER, STGM_READ, STGM_SHARE_DENY_NONE};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemServices::SS_WHITERECT;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, ReleaseCapture, SetCapture, VK_SHIFT};
use windows::Win32::UI::Shell::PropertiesSystem::{IInitializeWithFile, IInitializeWithStream};
use windows::Win32::UI::Shell::{IPreviewHandler, SHCreateStreamOnFileEx};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{CompositionStretch, ContainerVisual, SpriteVisual, Visual};
use windows_numerics::{Vector2, Vector3};

/// The window of the files hears that somebody pressed one of the buttons: 0 closes, 1 opens the file. 2: it is gone.
pub const ASKS: u32 = WM_APP + 41;
/// The reader has something.
const GOT: u32 = WM_APP + 42;
/// A film is ready (0), cannot be played (1) or is over (2).
const PLAYS: u32 = WM_APP + 43;
/// The next picture of something that moves.
const STEP: u32 = WM_APP + 44;

const TOP: f32 = 44.0;
const BAR: f32 = 48.0;
/// What the sound takes of it at the right end, without its sign.
const LOUD: f32 = 112.0;
/// One letter of code, and its line.
const CODE: (f32, f32) = (13.0, 19.0);
/// Between pages.
const GAP: f32 = 14.0;
/// How far it is scrolled.
const KNOB: Color = Color { a: 0.7, ..rgb(0x808080) };
/// A point on paper.
const POINT_SIZE: f32 = 96.0 / 72.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    Open,
    Full,
    Close,
    Play,
    Mute,
    Seek,
    /// How loud it is.
    Loud,
    Thumb,
    Sheet(usize),
    Body,
}

struct Film {
    player: MediaPlayer,
    /// The picture of a film, and where the compositor takes it from.
    seen: Option<(SpriteVisual, MediaPlayerSurface)>,
    cover: Option<Rc<Bitmap>>,
    names: Vec<String>,
}
impl Drop for Film {
    fn drop(&mut self) {
        let _ = self.player.Pause();
        // Windows takes half a second to put a player away, and nobody should wait for that.
        let (player, surface) = (self.player.clone(), self.seen.take().map(|s| s.1));
        util::thread("player", move || {
            let _ = player.Close();
            if let Some(s) = surface {
                let _ = s.Close();
            }
        });
    }
}
/// Another program draws in here.
struct Guest {
    h: HWND,
    it: IPreviewHandler,
}
impl Drop for Guest {
    fn drop(&mut self) {
        unsafe {
            let _ = self.it.Unload();
            let _ = DestroyWindow(self.h);
        }
    }
}
enum Show {
    /// Nothing is selected yet.
    Ask,
    Wait,
    Picture(Vec<(Rc<Bitmap>, u32)>, usize),
    Film(Film),
    Pages(Vec<(f32, f32)>),
    Deck(Deck),
    Paper(Vec<Block>),
    Table(Table, usize),
    Solid(Box<View>),
    /// With the lines it has at a width of so many letters.
    Text(String, usize, Vec<(usize, usize)>),
    List(Vec<(String, String)>),
    Guest(Guest),
    Card(Option<Rc<Bitmap>>, Vec<String>),
}

/// White until its picture is there.
struct Sheet {
    layer: Layer,
    done: bool,
}

/// On the way from one place to another.
#[derive(Clone, Copy)]
struct Flight {
    from: RECT,
    to: RECT,
    began: Instant,
    spring: Spring,
    /// Out of the file or back into it, so all of it grows or shrinks.
    whole: bool,
    /// It is gone at the end.
    home: bool,
}

pub struct Peek {
    h: HWND,
    owner: HWND,
    gfx: Rc<Gfx>,
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    /// Behind everything, for where nothing is yet while the size changes.
    plate: SpriteVisual,
    layer: Layer,
    /// What plays has a layer of its own, as it changes all the time.
    bar: Layer,
    /// Below the title. Pages and a picture on the move lie in here, painted once, and the compositor moves them.
    view: ContainerVisual,
    sheets: RefCell<HashMap<String, Sheet>>,
    /// Where a long document is scrolled to, and the size this was painted in.
    knob: Layer,
    knobbed: Cell<(f32, f32)>,
    /// The picture is on the move.
    loose: Cell<bool>,
    motion: Motion,
    beat: Beat,
    flight: Cell<Option<Flight>>,
    /// Where the file is on the screen.
    nest: Cell<Option<POINT>>,
    look: Cell<Look>,
    scale: Cell<f32>,
    /// Goes up with every file, so that what comes late is known.
    turn: Cell<usize>,
    /// Something of this file is shown already.
    there: Cell<bool>,
    path: RefCell<String>,
    name: RefCell<String>,
    about: RefCell<String>,
    show: RefCell<Show>,
    wants: RefCell<Option<Sender<Want>>>,
    parts: RefCell<HashMap<String, Option<Rc<Bitmap>>>>,
    asked: RefCell<HashSet<String>>,
    /// How far it is scrolled, and how far it can be.
    off: Cell<(f32, f32)>,
    most: Cell<(f32, f32)>,
    /// How much larger a picture is than what fits, and what of it is in the middle.
    zoom: Cell<(f32, f32, f32)>,
    /// Where these two are on their way to.
    off_to: Cell<Option<(f32, f32)>>,
    zoom_to: Cell<Option<(f32, f32, f32)>>,
    eased: Cell<Instant>,
    spots: RefCell<Vec<(Rect, Hit)>>,
    hot: Cell<Option<Hit>>,
    down: Cell<Option<(Hit, f32, f32)>>,
    /// It is the other button that is held.
    aside: Cell<bool>,
    /// Where it was before it filled the screen.
    full: Cell<Option<RECT>>,
    volume: Cell<(f64, bool)>,
}

fn words(size: f32, weight: u16, color: Color, align: Align, wrap: bool) -> TextStyle {
    TextStyle { size, weight, align, color, wrap }
}
fn bitmap(p: Pixels) -> Rc<Bitmap> {
    Bitmap::new(p.w, p.h, p.bgra)
}
fn clock(t: i64) -> String {
    let s = t / 10_000_000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

impl Peek {
    pub fn new(gfx: &Rc<Gfx>, owner: HWND) -> Result<Rc<Peek>> {
        unsafe {
            let own = GetModuleHandleW(None)?;
            let class = w!("EdgewisePreview");
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| {
                RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(wnd),
                    hInstance: own.into(),
                    lpszClassName: class,
                    style: CS_DROPSHADOW,
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    ..Default::default()
                });
            });
            let h = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, class, None, WS_POPUP | WS_CLIPCHILDREN, 0, 0, 1, 1, Some(owner), None, Some(own.into()), None)?;
            let _ = DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND as *const _ as _, 4);
            let target = gfx.compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(h, false)?;
            let (all, root, plate) = (gfx.compositor.CreateContainerVisual()?, gfx.compositor.CreateContainerVisual()?, gfx.compositor.CreateSpriteVisual()?);
            target.SetRoot(&all)?;
            for v in [all.cast::<Visual>()?, plate.cast()?] {
                v.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
            }
            all.Children()?.InsertAtTop(&plate)?;
            all.Children()?.InsertAtTop(&root)?;
            let (layer, bar) = (gfx.layer()?, gfx.layer()?);
            root.Children()?.InsertAtTop(&layer.visual)?;
            let (view, knob) = (gfx.compositor.CreateContainerVisual()?, gfx.layer()?);
            view.SetClip(&gfx.compositor.CreateInsetClip()?)?;
            view.Children()?.InsertAtTop(&knob.visual)?;
            root.Children()?.InsertAtTop(&view)?;
            root.Children()?.InsertAtTop(&bar.visual)?;
            let p = Rc::new(Peek {
                h,
                owner,
                gfx: gfx.clone(),
                _target: target,
                root,
                plate,
                layer,
                bar,
                view,
                sheets: Default::default(),
                knob,
                knobbed: Default::default(),
                loose: Cell::new(false),
                motion: motion(),
                beat: Beat::new(),
                flight: Default::default(),
                nest: Default::default(),
                look: Cell::new(Look::now()),
                scale: Cell::new(GetDpiForWindow(owner) as f32 / 96.0),
                turn: Cell::new(0),
                there: Cell::new(false),
                path: Default::default(),
                name: Default::default(),
                about: Default::default(),
                show: RefCell::new(Show::Ask),
                wants: RefCell::new(None),
                parts: Default::default(),
                asked: Default::default(),
                off: Default::default(),
                most: Default::default(),
                zoom: Cell::new((1.0, 0.0, 0.0)),
                off_to: Cell::new(None),
                zoom_to: Cell::new(None),
                eased: Cell::new(Instant::now()),
                spots: Default::default(),
                hot: Cell::new(None),
                down: Cell::new(None),
                aside: Cell::new(false),
                full: Cell::new(None),
                // As it was the last time, whatever was played then.
                volume: Cell::new((crate::place::number("volume", 100).min(100) as f64 / 100.0, crate::place::flag("muted", false))),
            });
            SetWindowLongPtrW(h, GWLP_USERDATA, Rc::as_ptr(&p) as isize);
            p.dress(p.look.get());
            Ok(p)
        }
    }
    /// Where the file is that is looked at next, so that it comes from there and goes back.
    pub fn comes_from(&self, at: Option<POINT>) {
        self.nest.set(at);
    }
    pub fn dress(&self, l: Look) {
        self.look.set(l);
        if let Ok(b) = self.gfx.compositor.CreateColorBrushWithColor(smooth_compose::ui_color(desk(&l))) {
            let _ = self.plate.SetBrush(&b);
        }
        let dark = BOOL(l.dark as i32);
        let _ = unsafe { DwmSetWindowAttribute(self.h, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, 4) };
        self.paint();
    }

    /// Look at this now. `path`: what Windows finds it by. Nothing: whatever is selected next.
    pub fn look_at(&self, file: Option<(String, String)>) {
        let Some((path, name)) = file else {
            if self.turn.get() == 0 {
                self.turn.set(1);
                self.reveal();
            }
            return;
        };
        if path == *self.path.borrow() {
            return;
        }
        self.leave();
        *self.path.borrow_mut() = path.clone();
        *self.name.borrow_mut() = name;
        let turn = self.turn.get();
        let (tell, wants) = channel();
        *self.wants.borrow_mut() = Some(tell);
        let h = self.h.0 as isize;
        let max = {
            let w = self.room();
            ((w.0.max(w.1) * self.scale.get()) as u32 * 3 / 2).min(4096)
        };
        util::thread("preview", move || {
            inside::read(&path, max, &|g| tell_window(h, turn, g), &wants);
        });
        // What was there stays until something takes its place, or until that takes long.
        unsafe { SetTimer(Some(self.h), 2, 180, None) };
    }
    /// Let go of the file, so that it can be renamed or deleted.
    pub fn leave(&self) {
        self.turn.set(self.turn.get() + 1);
        self.there.set(false);
        self.path.borrow_mut().clear();
        *self.wants.borrow_mut() = None;
        self.parts.borrow_mut().clear();
        self.asked.borrow_mut().clear();
        self.about.borrow_mut().clear();
        let busy = matches!(*self.show.borrow(), Show::Film(_) | Show::Guest(_));
        let old = busy.then(|| self.show.replace(Show::Wait));
        if let Some(Show::Film(Film { seen: Some((v, _)), .. })) = &old {
            let _ = self.root.Children().and_then(|c| c.Remove(v));
        }
        unsafe {
            for t in [1, 3] {
                let _ = KillTimer(Some(self.h), t);
            }
        }
    }
    /// The key that starts and stops what plays. False when nothing does.
    pub fn play(&self) -> bool {
        if let Show::Film(f) = &*self.show.borrow() {
            let s = f.player.PlaybackSession();
            let on = s.and_then(|s| s.PlaybackState()).is_ok_and(|s| matches!(s, MediaPlaybackState::Playing | MediaPlaybackState::Opening | MediaPlaybackState::Buffering));
            let _ = if on { f.player.Pause() } else { f.player.Play() };
            unsafe { SetTimer(Some(self.h), 1, 250, None) };
            return true;
        }
        false
    }

    fn got(&self, turn: usize, g: Got) {
        if turn != self.turn.get() {
            return;
        }
        let mut about = String::new();
        let show = match g {
            Got::Part(name, p) => {
                self.parts.borrow_mut().insert(name, p.map(bitmap));
                return self.paint();
            }
            Got::Picture(all, (w, h)) => {
                about = format!("{w} × {h}");
                if all.len() > 1 {
                    unsafe { SetTimer(Some(self.h), 3, all[0].1, None) };
                }
                Show::Picture(all.into_iter().map(|(p, t)| (bitmap(p), t)).collect(), 0)
            }
            Got::Film(source, cover, names) => match self.film(&source, cover, names) {
                Ok(f) => Show::Film(f),
                Err(_) => Show::Card(None, vec![]),
            },
            Got::Pages(p) => Show::Pages(p),
            Got::Deck(d) => Show::Deck(d),
            Got::Paper(p) => Show::Paper(p),
            Got::Table(t) => {
                let at = if let Show::Table(_, at) = &*self.show.borrow() { *at } else { 0 };
                Show::Table(t, at)
            }
            Got::Solid(m) => match self.layer.visual.cast().and_then(|v| View::new(&self.gfx, *m, &self.root, &v, &self.motion)) {
                Ok(v) => {
                    about = format!("{} {}", grouped(v.count()), tr("triangles"));
                    self.stir();
                    Show::Solid(Box::new(v))
                }
                Err(_) => Show::Card(None, vec![]),
            },
            Got::Text(t) => Show::Text(t, 0, vec![]),
            Got::List(l) => Show::List(l),
            Got::Shown(id) => match self.guest(&id) {
                Ok(g) => Show::Guest(g),
                Err(_) => Show::Card(None, vec![]),
            },
            Got::Card(p, t) => Show::Card(p.map(bitmap), t),
        };
        // The size of a folder that became known belongs to what is there already.
        let same = self.there.replace(true);
        *self.about.borrow_mut() = about;
        if !same {
            self.off.set((0.0, 0.0));
            self.zoom.set((1.0, 0.0, 0.0));
            self.off_to.set(None);
            self.zoom_to.set(None);
            self.loose.set(false);
            self.clear(|_| false);
        }
        *self.show.borrow_mut() = show;
        let _ = unsafe { KillTimer(Some(self.h), 2) };
        if same {
            self.paint();
        } else {
            self.reveal();
        }
    }
    fn film(&self, source: &MediaSource, cover: Option<Pixels>, names: Vec<String>) -> Result<Film> {
        let player = MediaPlayer::new()?;
        // The keys for music and the panel of the bar are for what people listen to, not for this.
        player.CommandManager()?.SetIsEnabled(false)?;
        player.SetAutoPlay(true)?;
        player.SetVolume(self.volume.get().0)?;
        player.SetIsMuted(self.volume.get().1)?;
        let (h, turn) = (self.h.0 as isize, self.turn.get());
        let tell = move |what: isize| {
            let _ = unsafe { PostMessageW(Some(util::hwnd(h)), PLAYS, WPARAM(turn), LPARAM(what)) };
        };
        player.MediaOpened(&TypedEventHandler::new(move |_, _| {
            tell(0);
            Ok(())
        }))?;
        player.MediaFailed(&TypedEventHandler::new(move |_, _| {
            tell(1);
            Ok(())
        }))?;
        player.MediaEnded(&TypedEventHandler::new(move |_, _| {
            tell(2);
            Ok(())
        }))?;
        let seen = if inside::sound(&self.path.borrow()) {
            None
        } else {
            let c = &self.gfx.compositor;
            let s = player.GetSurface(c)?;
            let b = c.CreateSurfaceBrushWithSurface(&s.CompositionSurface()?)?;
            b.SetStretch(CompositionStretch::Uniform)?;
            let v = c.CreateSpriteVisual()?;
            v.SetBrush(&b)?;
            self.root.Children()?.InsertAbove(&v, &self.layer.visual)?;
            Some((v, s))
        };
        player.SetSource(source)?;
        Ok(Film { player, seen, cover: cover.map(bitmap), names })
    }
    fn guest(&self, id: &GUID) -> Result<Guest> {
        unsafe {
            let path = HSTRING::from(&*self.path.borrow());
            let it: IPreviewHandler = CoCreateInstance(id, None, CLSCTX_LOCAL_SERVER)?;
            if let Ok(i) = it.cast::<IInitializeWithStream>() {
                i.Initialize(&SHCreateStreamOnFileEx(&path, (STGM_READ | STGM_SHARE_DENY_NONE).0, 0, false, None)?, STGM_READ.0)?;
            } else {
                it.cast::<IInitializeWithFile>()?.Initialize(&path, STGM_READ.0)?;
            }
            let h = CreateWindowExW(Default::default(), w!("Static"), None, WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WINDOW_STYLE(SS_WHITERECT.0), 0, 0, 10, 10, Some(self.h), None, None, None)?;
            let g = Guest { h, it };
            let (w, h) = self.room();
            self.seat(&g, w.min(900.0), h.min(760.0))?;
            g.it.DoPreview()?;
            Ok(g)
        }
    }
    /// Give the other program the room below the title.
    fn seat(&self, g: &Guest, w: f32, h: f32) -> Result<()> {
        let k = self.scale.get();
        let r = RECT { left: 0, top: 0, right: (w * k) as i32, bottom: ((h - TOP) * k) as i32 };
        unsafe {
            SetWindowPos(g.h, None, 0, (TOP * k) as i32, r.right, r.bottom, SWP_NOZORDER | SWP_NOACTIVATE)?;
            g.it.SetWindow(g.h, &r)?;
            g.it.SetRect(&r)
        }
    }

    // Where it stands and how large it is.

    fn work(&self) -> RECT {
        let mut r = RECT::default();
        let h = if unsafe { IsWindowVisible(self.h).as_bool() } { self.h } else { self.owner };
        let _ = unsafe { GetWindowRect(h, &mut r) };
        let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
        let w = crate::place::work(x, y);
        // For trying things out the screen has no end.
        if w.right - w.left > 50000 {
            return RECT { left: x - 1600, top: y - 1000, right: x + 1600, bottom: y + 1000 };
        }
        w
    }
    /// The most it takes of the screen.
    fn room(&self) -> (f32, f32) {
        let (w, k) = (self.work(), self.scale.get());
        ((w.right - w.left) as f32 / k * 0.8, (w.bottom - w.top) as f32 / k * 0.86)
    }
    fn size(&self) -> (f32, f32) {
        let mut r = RECT::default();
        let _ = unsafe { GetClientRect(self.h, &mut r) };
        // Painted once, as it will be in the end.
        if let Some(f) = self.flight.get() {
            r = RECT { right: f.to.right - f.to.left, bottom: f.to.bottom - f.to.top, ..r };
        }
        (r.right as f32 / self.scale.get(), r.bottom as f32 / self.scale.get())
    }
    /// How large the window should be for what it shows.
    fn wish(&self) -> Option<(f32, f32)> {
        let (mw, mh) = self.room();
        // Something of a size of its own, in pixels: as it is, or as large as fits.
        let real = |w: f32, h: f32, more: f32| {
            let (w, h) = (w / self.scale.get(), h / self.scale.get());
            let k = (mw / w).min((mh - more) / h).min(1.0);
            ((w * k).max(360.0), (h * k).max(160.0) + more)
        };
        Some(match &*self.show.borrow() {
            Show::Ask | Show::Card(..) => (480.0, 250.0),
            Show::Wait => return None,
            Show::Picture(all, _) => real(all[0].0.w as f32, all[0].0.h as f32, TOP),
            Show::Film(f) => match &f.seen {
                Some(_) => {
                    let s = f.player.PlaybackSession().ok()?;
                    let (w, h) = (s.NaturalVideoWidth().unwrap_or(0), s.NaturalVideoHeight().unwrap_or(0));
                    if w == 0 || h == 0 {
                        return None;
                    }
                    real(w as f32, h as f32, TOP + BAR)
                }
                None => (420.0, TOP + BAR + if f.cover.is_some() { 400.0 } else { 260.0 }),
            },
            Show::Pages(all) => {
                let (w, h) = all.first().copied().unwrap_or((1.0, 1.0));
                let wide = if w > h { 1060.0 } else { 800.0f32 }.min(mw);
                (wide, if all.len() == 1 { ((wide - GAP * 2.0) * h / w + GAP * 2.0 + TOP).min(mh) } else { mh })
            }
            Show::Deck(d) => {
                let wide = 1060f32.min(mw);
                let one = (wide - GAP * 2.0) * d.h / d.w;
                // A little of the next one tells that there is more.
                (wide, (one + GAP * 2.0 + TOP + if d.slides.len() > 1 { 60.0 } else { 0.0 }).min(mh))
            }
            Show::Paper(_) => (820f32.min(mw), mh),
            Show::Table(..) => (1000f32.min(mw), 680f32.min(mh)),
            Show::Solid(_) => (880f32.min(mw), 660f32.min(mh)),
            Show::Text(t, ..) => {
                let lines = t.lines().take(60).count() as f32;
                (880f32.min(mw), (lines * CODE.1 + 40.0 + TOP).clamp(260.0, 760f32.min(mh)))
            }
            Show::List(l) => (640f32.min(mw), (l.len() as f32 * ROW + 24.0 + TOP).clamp(220.0, 640f32.min(mh))),
            Show::Guest(_) => (900f32.min(mw), 760f32.min(mh)),
        })
    }
    /// Take the size that what is shown wants, around the middle it had, and be there.
    fn reveal(&self) {
        unsafe {
            let seen = IsWindowVisible(self.h).as_bool();
            let k = self.scale.get();
            let wish = self.wish().or((!seen).then_some((480.0, 250.0)));
            if let (Some((w, h)), None) = (wish, self.full.get()) {
                let (w, h) = ((w * k).round() as i32, (h * k).round() as i32);
                let mut r = self.work();
                let s = r;
                let mut now = RECT::default();
                let _ = GetWindowRect(self.h, &mut now);
                if seen {
                    r = self.flight.get().map_or(now, |f| f.to);
                }
                let x = ((r.left + r.right - w) / 2).clamp(s.left, (s.right - w).max(s.left));
                let y = ((r.top + r.bottom - h) / 2).clamp(s.top, (s.bottom - h).max(s.top));
                let to = RECT { left: x, top: y, right: x + w, bottom: y + h };
                let from = if seen { now } else { self.small(to) };
                // Of the same size it still comes in softly.
                match self.motion.panel() {
                    // On its way there already.
                    Some(_) if self.flight.get().is_some_and(|f| f.to == to) => {}
                    Some(spring) => self.fly(Flight { from, to, began: Instant::now(), spring, whole: !seen, home: false }),
                    None => {
                        let _ = SetWindowPos(self.h, None, x, y, w, h, SWP_NOACTIVATE | SWP_NOZORDER);
                    }
                }
            }
            self.arrange();
            if !seen {
                let _ = ShowWindow(self.h, SW_SHOWNOACTIVATE);
            }
        }
    }
    /// As small as a file in the list, where that is. The same shape, so that nothing is squeezed.
    fn small(&self, of: RECT) -> RECT {
        let (w, h) = (of.right - of.left, of.bottom - of.top);
        let at = self.nest.get().unwrap_or(POINT { x: of.left + w / 2, y: of.top + h / 2 });
        let n = (40.0 * self.scale.get()) as i32;
        let m = n * h / w.max(1);
        RECT { left: at.x, top: at.y - m / 4, right: at.x + n, bottom: at.y - m / 4 + m }
    }
    fn fly(&self, f: Flight) {
        self.flight.set(Some(f));
        self.step();
        self.beat.keep(self.h, STEP, Duration::from_secs_f32(f.spring.settle(0.002) + 0.1));
    }
    fn step(&self) {
        let Some(f) = self.flight.get() else { return };
        let t = f.began.elapsed().as_secs_f32();
        let done = t >= f.spring.settle(0.002);
        let e = if done { 1.0 } else { f.spring.sample(0.0, 0.0, 1.0, t).0 };
        let mix = |a: i32, b: i32| (a as f32 + (b - a) as f32 * e).round() as i32;
        let r = RECT { left: mix(f.from.left, f.to.left), top: mix(f.from.top, f.to.top), right: mix(f.from.right, f.to.right), bottom: mix(f.from.bottom, f.to.bottom) };
        let (w, full) = ((r.right - r.left).max(1), if f.home { f.from.right - f.from.left } else { f.to.right - f.to.left } as f32);
        let (k, x, seen) = match (f.whole, f.home) {
            (true, false) => (w as f32 / full, 0.0, (e * 2.5).min(1.0)),
            (true, true) => (w as f32 / full, 0.0, ((1.0 - e) * 4.0).clamp(0.0, 1.0)),
            _ => (1.0, (w as f32 - full) / 2.0, (0.3 + e).min(1.0)),
        };
        unsafe {
            let _ = self.root.SetScale(Vector3 { X: k, Y: k, Z: 1.0 });
            let _ = self.root.SetOffset(Vector3 { X: x, Y: 0.0, Z: 0.0 });
            let _ = self.root.SetOpacity(seen);
            let _ = SetWindowPos(self.h, None, r.left, r.top, w, (r.bottom - r.top).max(1), SWP_NOACTIVATE | SWP_NOZORDER);
            if done {
                self.flight.set(None);
                self.beat.stop();
                if f.home {
                    let _ = ShowWindow(self.h, SW_HIDE);
                    let _ = PostMessageW(Some(self.owner), ASKS, WPARAM(2), LPARAM(0));
                }
            }
        }
    }
    /// Back into the file. False when it can only be gone at once.
    pub fn go_home(&self) -> bool {
        let Some(spring) = self.motion.retreat().filter(|_| unsafe { IsWindowVisible(self.h).as_bool() }) else { return false };
        if let Show::Film(f) = &*self.show.borrow() {
            let _ = f.player.Pause();
        }
        unsafe {
            for t in [1, 2, 3] {
                let _ = KillTimer(Some(self.h), t);
            }
        }
        let mut from = RECT::default();
        let _ = unsafe { GetWindowRect(self.h, &mut from) };
        self.fly(Flight { from, to: self.small(from), began: Instant::now(), spring, whole: true, home: true });
        true
    }
    /// Put the film and the other program where they belong, and paint the rest.
    fn arrange(&self) {
        let ((w, h), k) = (self.size(), self.scale.get());
        match &*self.show.borrow() {
            Show::Film(Film { seen: Some((v, _)), player, .. }) => {
                let (pw, ph) = ((w * k).max(1.0), ((h - TOP - BAR) * k).max(1.0));
                let _ = v.SetOffset(Vector3 { X: 0.0, Y: TOP * k, Z: 0.0 });
                let _ = v.SetSize(Vector2 { X: pw, Y: ph });
                let _ = player.SetSurfaceSize(windows::Foundation::Size { Width: pw, Height: ph });
            }
            Show::Guest(g) => {
                let _ = self.seat(g, w, h);
            }
            Show::Solid(v) => {
                let _ = v.place(TOP * k, w * k, (h - TOP) * k, desk(&self.look.get()));
            }
            _ => {}
        }
        self.paint();
    }
    fn fill_screen(&self) {
        if self.flight.get().is_some() {
            return;
        }
        let r = match self.full.take() {
            Some(r) => r,
            None => {
                let mut r = RECT::default();
                let _ = unsafe { GetWindowRect(self.h, &mut r) };
                self.full.set(Some(r));
                self.work()
            }
        };
        let _ = unsafe { SetWindowPos(self.h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_NOZORDER) };
        if self.full.get().is_none() {
            self.reveal();
        } else {
            self.arrange();
        }
    }

    // What it looks like.

    pub fn paint(&self) {
        let (w, h) = self.size();
        let mut spots = vec![];
        let _ = self.layer.paint(w.max(1.0), h.max(1.0), self.scale.get(), |p| self.draw(p, w, h, &mut spots));
        *self.spots.borrow_mut() = spots;
        self.lay();
        self.paint_bar();
    }
    /// It was scrolled or zoomed.
    fn moved(&self) {
        let what = match &*self.show.borrow() {
            Show::Picture(all, _) if all.len() == 1 => Some(!self.loose.replace(true)),
            Show::Pages(_) => Some(false),
            _ => None,
        };
        // The first time it has to go from where it was painted.
        if what.unwrap_or(true) {
            self.paint();
        } else {
            self.lay();
        }
    }
    /// Let go of the sheets that are not of this kind.
    fn clear(&self, keep: impl Fn(&str) -> bool) {
        self.sheets.borrow_mut().retain(|name, s| {
            let keep = keep(name);
            if !keep {
                let _ = self.view.Children().and_then(|c| c.Remove(&s.layer.visual));
            }
            keep
        });
    }
    /// Put everything that has a layer of its own where it belongs.
    fn lay(&self) {
        let ((w, h), k) = (self.size(), self.scale.get());
        let a = rect(0.0, TOP, w, h - TOP);
        let _ = self.view.SetOffset(Vector3 { X: 0.0, Y: (TOP * k).round(), Z: 0.0 });
        let _ = self.view.SetSize(Vector2 { X: w * k, Y: a.h * k });
        let mut knob = None;
        match &*self.show.borrow() {
            Show::Picture(all, _) if self.loose.get() => {
                let b = &all[0].0;
                let r = self.framed(b, a);
                let _ = self.sheet("", Some(b), rect(r.x * k, (r.y - TOP) * k, r.w * k, r.h * k));
            }
            Show::Picture(..) => {
                if let Some(s) = self.sheets.borrow().get("") {
                    let _ = s.layer.visual.SetIsVisible(false);
                }
            }
            Show::Pages(all) => {
                let mut used = HashSet::new();
                let px = self.leaf(a);
                let mut y = GAP - self.off.get().1;
                for (i, (w, h)) in all.iter().enumerate() {
                    let tall = px / k * h / w;
                    // One more in each direction is ready before it is seen.
                    if y + tall > -a.h && y < a.h * 2.0 {
                        let name = format!("{i}@{px}");
                        let part = self.part(&name, &mut used, || Want::Page(name.clone(), i as u32, px as u32));
                        let _ = self.sheet(&name, part.as_ref(), rect((GAP * k).round(), (y * k).round(), px, (tall * k).round()));
                    }
                    y += tall + GAP;
                }
                self.clear(|n| used.contains(n));
                self.parts.borrow_mut().retain(|n, _| used.contains(n));
                self.asked.borrow_mut().retain(|n| used.contains(n));
                knob = self.thumb(a);
            }
            _ => self.clear(|_| false),
        }
        let _ = self.knob.visual.SetIsVisible(knob.is_some());
        if let Some(r) = knob {
            if self.knobbed.replace((r.w, r.h)) != (r.w, r.h) {
                let _ = self.knob.paint(r.w, r.h, k, |p| p.fill(p.area(), r.w / 2.0, KNOB));
            }
            let _ = self.knob.visual.SetOffset(Vector3 { X: r.x * k, Y: (r.y - TOP) * k, Z: 0.0 });
        }
    }
    /// `r`: where it is in the view, in pixels.
    fn sheet(&self, name: &str, b: Option<&Rc<Bitmap>>, r: Rect) -> Result<()> {
        let mut all = self.sheets.borrow_mut();
        if !all.contains_key(name) {
            let layer = self.gfx.layer()?;
            if b.is_none() {
                layer.paint(1.0, 1.0, 1.0, |p| p.fill(p.area(), 0.0, Color::WHITE))?;
                layer.stretch()?;
            }
            self.view.Children()?.InsertAtBottom(&layer.visual)?;
            all.insert(name.into(), Sheet { layer, done: false });
        }
        let Some(s) = all.get_mut(name) else { return Ok(()) };
        if let Some(b) = b.filter(|_| !s.done || s.layer.stale()) {
            let (w, h) = (b.w as f32, b.h as f32);
            s.layer.paint(w, h, 1.0, |p| p.image_fit(b, rect(0.0, 0.0, w, h), 1.0))?;
            s.layer.stretch()?;
            s.done = true;
        }
        let v = &s.layer.visual;
        v.SetIsVisible(true)?;
        v.SetSize(Vector2 { X: r.w, Y: r.h })?;
        v.SetOffset(Vector3 { X: r.x, Y: r.y, Z: 0.0 })
    }
    /// How wide a page is, in pixels.
    fn leaf(&self, a: Rect) -> f32 {
        ((a.w - GAP * 2.0) * self.scale.get()).round().max(1.0)
    }
    /// Where a picture is.
    fn framed(&self, b: &Bitmap, a: Rect) -> Rect {
        let (z, x, y) = self.zoom.get();
        // Small ones are not blown up.
        let k = (a.w / b.w as f32).min(a.h / b.h as f32).min(1.0 / self.scale.get()) * z;
        let (w, h) = (b.w as f32 * k, b.h as f32 * k);
        rect(a.cx() + x - w / 2.0, a.cy() + y - h / 2.0, w, h)
    }
    /// What shows how far it is scrolled.
    fn thumb(&self, a: Rect) -> Option<Rect> {
        let most = self.most.get().1;
        let long = (a.h * a.h / (a.h + most)).max(36.0);
        let wide = if matches!(self.hot.get(), Some(Hit::Thumb)) { 6.0 } else { 3.0 };
        (most > 0.0).then(|| rect(a.w - 4.0 - wide, a.y + 2.0 + (a.h - 4.0 - long) * self.off.get().1 / most, wide, long))
    }
    fn draw(&self, p: &mut Painter, w: f32, h: f32, spots: &mut Vec<(Rect, Hit)>) {
        let l = self.look.get();
        p.fill(p.area(), 0.0, l.ground);
        let body = rect(0.0, TOP, w, h - TOP);
        p.clip(body);
        let mut used = HashSet::new();
        let most = self.inside(p, body, spots, &mut used);
        p.unclip();
        // What is out of sight is not kept.
        if !used.is_empty() {
            self.parts.borrow_mut().retain(|k, _| used.contains(k));
            self.asked.borrow_mut().retain(|k| used.contains(k));
        }
        self.most.set(most);
        let (x, y) = self.off.get();
        self.off.set((x.min(most.0), y.min(most.1)));
        if let Some(r) = self.thumb(body) {
            // Over pages it has a layer of its own.
            if !matches!(&*self.show.borrow(), Show::Pages(_)) {
                p.fill(r, r.w / 2.0, KNOB);
            }
            spots.push((rect(w - 14.0, body.y, 14.0, body.h), Hit::Thumb));
        }

        for (i, (g, hit)) in [('\u{e8bb}', Hit::Close), (if self.full.get().is_some() { '\u{e73f}' } else { '\u{e740}' }, Hit::Full)].into_iter().enumerate() {
            let r = rect(w - 40.0 - 36.0 * i as f32, 6.0, 32.0, 32.0);
            if self.hot.get() == Some(hit) {
                p.fill(r, 5.0, l.hover);
            }
            p.icon(g, r, 11.0, l.text);
            spots.push((r, hit));
        }
        let mut right = w - 84.0;
        if !self.path.borrow().is_empty() {
            let open = tr("Open");
            let wide = p.measure(open, 13.0, 400) + 24.0;
            let r = rect(right - wide, 8.0, wide, 28.0);
            p.fill(r, 5.0, if self.hot.get() == Some(Hit::Open) { l.press } else { l.field });
            p.stroke(r, 5.0, 1.0, l.line);
            p.text(open, r, words(13.0, 400, l.text, Align::Center, false));
            spots.push((r, Hit::Open));
            right -= wide + 12.0;
        }
        let (name, about) = (self.name.borrow(), self.about.borrow());
        p.verbatim(|| {
            let wide = p.measure(&name, 13.5, 600).min(right - 16.0);
            p.text(&name, rect(16.0, 0.0, wide, TOP), words(13.5, 600, l.text, Align::Left, false));
            p.text(&about, rect(16.0 + wide + 12.0, 0.0, right - wide - 28.0, TOP), words(12.0, 400, l.dim, Align::Left, false));
        });
        spots.push((body, Hit::Body));
    }
    /// A picture or a page, once it is there.
    fn part(&self, name: &str, used: &mut HashSet<String>, want: impl FnOnce() -> Want) -> Option<Rc<Bitmap>> {
        used.insert(name.into());
        if let Some(p) = self.parts.borrow().get(name) {
            return p.clone();
        }
        if self.asked.borrow_mut().insert(name.into()) {
            if let Some(t) = &*self.wants.borrow() {
                let _ = t.send(want());
            }
        }
        None
    }
    /// Draws what there is, and says how far it goes on to the right and below.
    fn inside(&self, p: &mut Painter, a: Rect, spots: &mut Vec<(Rect, Hit)>, used: &mut HashSet<String>) -> (f32, f32) {
        let l = self.look.get();
        let oy = self.off.get().1;
        let mut show = self.show.borrow_mut();
        let end = |tall: f32| (0.0, (tall - a.h).max(0.0));
        match &mut *show {
            Show::Ask => p.text(tr("Select a file to look at it"), a, words(14.0, 400, l.dim, Align::Center, false)),
            Show::Wait | Show::Guest(_) | Show::Solid(_) => {}
            Show::Picture(all, at) => {
                let b = &all[*at].0;
                // On the move it lies in the view.
                if !self.loose.get() {
                    p.image_fit(b, self.framed(b, a), 1.0);
                }
            }
            Show::Film(f) => {
                if f.seen.is_some() {
                    p.fill(rect(a.x, a.y, a.w, a.h - BAR), 0.0, Color::BLACK);
                } else {
                    let under = 24.0 * f.names.len() as f32;
                    let top = rect(a.x, a.y, a.w, a.h - BAR - under - 20.0);
                    let side = (top.h - 40.0).min(top.w - 40.0);
                    let c = rect(top.cx() - side / 2.0, top.cy() - side / 2.0, side, side);
                    match &f.cover {
                        Some(b) => p.image(b, c, 10.0, 1.0),
                        None => p.icon('\u{ec4f}', top, 72.0, l.dim),
                    }
                    p.verbatim(|| {
                        for (i, n) in f.names.iter().enumerate() {
                            let t = if i == 0 { words(15.0, 600, l.text, Align::Center, false) } else { words(13.0, 400, l.dim, Align::Center, false) };
                            p.text(n, rect(20.0, top.bottom() + 24.0 * i as f32, a.w - 40.0, 24.0), t);
                        }
                    });
                }
            }
            Show::Pages(all) => {
                p.fill(a, 0.0, desk(&l));
                // The pages lie in the view.
                let wide = self.leaf(a) / self.scale.get();
                return end(all.iter().map(|(w, h)| wide * h / w + GAP).sum::<f32>() + GAP);
            }
            Show::Deck(d) => {
                p.fill(a, 0.0, desk(&l));
                let wide = a.w - GAP * 2.0;
                let k = wide / d.w;
                let mut y = a.y + GAP - oy;
                for s in &d.slides {
                    let r = rect(GAP, y, wide, d.h * k);
                    if r.bottom() > a.y && r.y < a.bottom() {
                        p.clip(r);
                        for s in &s.shapes {
                            self.shape(p, s, r, k, used);
                        }
                        p.unclip();
                    }
                    y += r.h + GAP;
                }
                return end(y + oy - a.y);
            }
            Show::Paper(all) => {
                p.fill(a, 0.0, desk(&l));
                let side = if a.w > 700.0 { 72.0 } else { 32.0 };
                let (x, wide) = (GAP + side, a.w - (GAP + side) * 2.0);
                p.fill(rect(GAP, a.y, a.w - GAP * 2.0, a.h), 0.0, Color::WHITE);
                let mut y = a.y + 48.0 - oy;
                for b in all.iter() {
                    match b {
                        Block::Text(t) => y += self.para(p, t, rect(x, y, wide, 0.0), POINT_SIZE, 0x202020, a),
                        Block::Picture(name, w, h) => {
                            let (w, h) = (if *w > 0.0 { w * POINT_SIZE } else { 300.0 }, if *h > 0.0 { h * POINT_SIZE } else { 200.0 });
                            let k = (wide / w).min(1.0);
                            let r = rect(x, y + 6.0, w * k, h * k);
                            if r.bottom() > a.y && r.y < a.bottom() {
                                if let Some(b) = self.part(name, used, || Want::Part(name.clone())) {
                                    p.image_fit(&b, r, 1.0);
                                }
                            }
                            y += r.h + 12.0;
                        }
                        Block::Chart(all, w, h) => {
                            let k = (wide / w.max(1.0)).min(POINT_SIZE);
                            let r = rect(x, y + 6.0, w * k, h * k);
                            if r.bottom() > a.y && r.y < a.bottom() {
                                all.iter().for_each(|s| self.shape(p, s, r, k, used));
                            }
                            y += r.h + 12.0;
                        }
                        Block::Row(cells) => {
                            let tall = |p: &Painter, c: &[Para], w: f32| c.iter().map(|t| self.height(p, t, w - 12.0, POINT_SIZE)).sum::<f32>();
                            let h = cells.iter().map(|(part, c)| tall(p, c, wide * part)).fold(22.0, f32::max) + 6.0;
                            if y + h > a.y && y < a.bottom() {
                                let mut at = x;
                                for (part, c) in cells {
                                    let w = wide * part;
                                    p.stroke(rect(at, y, w + 1.0, h + 1.0), 0.0, 1.0, rgb(0xbfbfbf));
                                    let mut cy = y + 1.0;
                                    for t in c {
                                        cy += self.para(p, t, rect(at + 6.0, cy, w - 12.0, 0.0), POINT_SIZE, 0x202020, a);
                                    }
                                    at += w;
                                }
                            }
                            y += h;
                        }
                    }
                }
                return end(y + 48.0 + oy - a.y);
            }
            Show::Table(t, at) => return self.table(p, a, t, *at, spots, used),
            Show::Text(text, cols, lines) => {
                let now = ((a.w - 44.0) / p.shared().letter(CODE.0)).max(20.0) as usize;
                if *cols != now {
                    (*cols, *lines) = (now, broken(text, now));
                }
                let first = ((oy - 12.0) / CODE.1).max(0.0) as usize;
                let last = (first + (a.h / CODE.1) as usize + 2).min(lines.len());
                for (i, (from, to)) in lines[first.min(last)..last].iter().enumerate() {
                    p.code(&text[*from..*to], rect(20.0, a.y + 12.0 + (first + i) as f32 * CODE.1 - oy, a.w - 24.0, CODE.1), CODE.0, l.text);
                }
                return end(lines.len() as f32 * CODE.1 + 24.0);
            }
            Show::List(all) => {
                let first = ((oy - 8.0) / ROW).max(0.0) as usize;
                p.verbatim(|| {
                    for (i, (name, size)) in all.iter().enumerate().skip(first).take((a.h / ROW) as usize + 2) {
                        let y = a.y + 8.0 + i as f32 * ROW - oy;
                        let wide = p.measure(size, 12.0, 400);
                        p.text(name, rect(20.0, y, a.w - wide - 60.0, ROW), words(13.0, 400, l.text, Align::Left, false));
                        p.text(size, rect(a.w - wide - 24.0, y, wide + 2.0, ROW), words(12.0, 400, l.dim, Align::Right, false));
                    }
                });
                return end(all.len() as f32 * ROW + 16.0);
            }
            Show::Card(b, about) => {
                let side = 128.0;
                let r = rect(32.0, a.cy() - side / 2.0, side, side);
                match b {
                    Some(b) => p.image_fit(b, r, 1.0),
                    None => p.icon('\u{e7c3}', r, 72.0, l.dim),
                }
                let (x, wide) = (r.right() + 28.0, a.w - r.right() - 48.0);
                let name = self.name.borrow();
                p.verbatim(|| {
                    let tall = p.height(&name, 17.0, 600, wide).min(70.0);
                    let mut y = a.cy() - (tall + 22.0 * about.len() as f32) / 2.0;
                    p.text(&name, rect(x, y, wide, tall), words(17.0, 600, l.text, Align::Left, true));
                    y += tall + 4.0;
                    for t in about.iter() {
                        p.text(t, rect(x, y, wide, 22.0), words(13.0, 400, l.dim, Align::Left, false));
                        y += 22.0;
                    }
                });
            }
        }
        (0.0, 0.0)
    }
    fn height(&self, p: &Painter, t: &Para, w: f32, k: f32) -> f32 {
        let s = if t.text.is_empty() { " " } else { &t.text };
        t.gap * k + p.height(s, t.size * k, if t.bold { 700 } else { 400 }, (w - t.indent * k).max(20.0))
    }
    /// A paragraph from the top of `a`, and how high it is. Only what is within `seen` is drawn.
    fn para(&self, p: &Painter, t: &Para, a: Rect, k: f32, or: u32, seen: Rect) -> f32 {
        let tall = self.height(p, t, a.w, k);
        if t.text.is_empty() || a.y + tall < seen.y || a.y > seen.bottom() {
            return tall;
        }
        let (weight, color) = (if t.bold { 700 } else { 400 }, rgb(t.color.unwrap_or(or)));
        let (gap, x) = (t.gap * k, t.indent * k);
        let align = match t.side {
            Side::Left => Align::Left,
            Side::Middle => Align::Center,
            Side::Right => Align::Right,
        };
        let r = rect(a.x + x, a.y + gap, (a.w - x).max(20.0), tall - gap + 1.0);
        p.verbatim(|| {
            p.text(&t.text, r, words(t.size * k, weight, color, align, true));
            if !t.mark.is_empty() {
                let w = p.measure(&t.mark, t.size * k, weight) + 2.0;
                p.text(&t.mark, rect((r.x - w - t.size * k * 0.35).max(a.x - 2.0), r.y, w, r.h), words(t.size * k, weight, color, Align::Left, true));
            }
        });
        tall
    }
    /// `page`: where the slide is, `k`: how large a point of it is.
    fn shape(&self, p: &Painter, s: &Shape, page: Rect, k: f32, used: &mut HashSet<String>) {
        let a = rect(page.x + s.x * k, page.y + s.y * k, s.w * k, s.h * k);
        let least = a.w.min(a.h);
        let round = (s.round * k).min(least / 2.0);
        let line = s.line.map(|(w, c)| ((w * k).max(0.7), rgb(c)));
        if let (Some(up), Some((w, c))) = (s.stroke, line) {
            return p.line(&if up { [(a.x, a.bottom()), (a.right(), a.y)] } else { [(a.x, a.y), (a.right(), a.bottom())] }, w, c);
        }
        let oval = s.round > s.w.max(s.h);
        if s.outline.is_empty() {
            match &s.fill[..] {
                [] => {}
                [(_, c)] if oval => p.contours(&[circle(a)], a, rgb(*c)),
                [(_, c)] => p.fill(a, round, rgb(*c)),
                all => p.fill_gradient(a, if oval { least / 2.0 } else { round }, &all.iter().map(|(t, c)| (*t, rgb(*c))).collect::<Vec<_>>(), s.across),
            }
        } else if let Some((_, c)) = s.fill.first() {
            let all: Vec<Vec<_>> = s.outline.iter().map(|o| o.iter().map(|(x, y)| (x * a.w, y * a.h)).collect()).collect();
            p.contours(&all, a, rgb(*c));
        }
        if let Some(name) = &s.picture {
            if let Some(b) = self.part(name, used, || Want::Part(name.clone())) {
                p.image(&b, a, if oval { least / 2.0 } else { round }, 1.0);
            }
        }
        if let Some((w, c)) = line {
            let closed = |mut o: Vec<(f32, f32)>| {
                if !s.open {
                    o.extend(o.first().copied());
                }
                o.iter().map(|(x, y)| (a.x + x, a.y + y)).collect::<Vec<_>>()
            };
            if oval {
                p.line(&closed(circle(a)), w, c);
            } else if s.outline.is_empty() {
                p.stroke(a, round, w, c);
            } else {
                s.outline.iter().for_each(|o| p.line(&closed(o.iter().map(|(x, y)| (x * a.w, y * a.h)).collect()), w, c));
            }
        }
        if s.text.iter().all(|t| t.text.trim().is_empty()) {
            return;
        }
        let [il, it, ir, ib] = s.inset.map(|v| v * k);
        let mut t = rect(a.x + il, a.y + it, (a.w - il - ir).max(1.0), a.h - it - ib);
        if !s.wrap {
            // It goes on past its box, to where there is room.
            let wide = s.text.iter().map(|t| p.measure(&t.text, t.size * k, if t.bold { 700 } else { 400 })).fold(0.0, f32::max) + 4.0;
            if wide > t.w {
                t.x -= match s.text[0].side {
                    Side::Left => 0.0,
                    Side::Middle => (wide - t.w) / 2.0,
                    Side::Right => wide - t.w,
                };
                t.w = wide;
            }
        }
        let tall: f32 = s.text.iter().map(|q| self.height(p, q, t.w, k)).sum();
        let mut y = t.y + (t.h - tall) * s.stand;
        for q in &s.text {
            y += self.para(p, q, rect(t.x, y, t.w, 0.0), k, 0, page);
        }
    }
    fn table(&self, p: &mut Painter, a: Rect, t: &Table, at: usize, spots: &mut Vec<(Rect, Hit)>, used: &mut HashSet<String>) -> (f32, f32) {
        let l = self.look.get();
        let (ox, oy) = self.off.get();
        let tabs = if t.names.len() > 1 { 36.0 } else { 0.0 };
        let b = rect(a.x, a.y, a.w, a.h - tabs);
        let count = t.rows.iter().flat_map(|r| r.1.iter().map(|c| c.column + 1)).max().unwrap_or(1);
        let wide = |i: usize| t.width(i);
        let side = 48.0;
        let edge = l.line.alpha(0.6);
        p.clip(b);
        let first = (oy / ROW) as usize;
        let rows = t.rows.iter().enumerate().skip(first).take((b.h / ROW) as usize + 2);
        let mut starts = vec![];
        let mut x = side - ox;
        let far = t.over.iter().map(|o| side - ox + o.x + o.w).fold(0.0, f32::max);
        for i in 0..300 {
            if i >= count && x >= far {
                break;
            }
            starts.push(x);
            x += wide(i);
        }
        let all = x + ox;
        let y_of = |i: usize| b.y + ROW + i as f32 * ROW - oy;
        p.verbatim(|| {
            for (i, (_, cells)) in rows.clone() {
                let y = y_of(i);
                p.fill(rect(0.0, y + ROW - 1.0, b.w, 1.0), 0.0, edge);
                for (n, c) in cells.iter().enumerate() {
                    let (from, own) = (starts[c.column], wide(c.column));
                    // A long text goes on over the empty cells beside it.
                    let to = if c.number { from + own } else { cells.get(n + 1).map_or(b.w.max(from + own), |c| starts[c.column]) };
                    if to > side && from < b.w && own > 0.0 {
                        p.text(&c.text, rect(from + 6.0, y, to - from - 10.0, ROW), words(13.0, 400, l.text, if c.number { Align::Right } else { Align::Left }, false));
                    }
                }
            }
            let columns = || starts.iter().enumerate().map(|(i, x)| (i, *x)).filter(|(i, x)| *x >= side - 4.0 && *x < b.w && wide(*i) > 0.0);
            for (i, x) in columns() {
                p.fill(rect(x + wide(i) - 1.0, b.y, 1.0, b.h), 0.0, edge);
            }
            for o in &t.over {
                let r = rect(side - ox + o.x, y_of(0) + o.y, o.w, o.h);
                if r.bottom() < b.y || r.y > b.bottom() || r.right() < 0.0 || r.x > b.w {
                    continue;
                }
                if let Some(b) = o.picture.as_ref().and_then(|n| self.part(n, used, || Want::Part(n.clone()))) {
                    p.image_fit(&b, r, 1.0);
                }
                o.shapes.iter().for_each(|s| self.shape(p, s, r, POINT_SIZE, used));
            }
            // The names of rows and columns stay where they are.
            p.fill(rect(0.0, b.y, side, b.h), 0.0, l.menu);
            p.fill(rect(0.0, b.y, b.w, ROW), 0.0, l.menu);
            for (i, (n, _)) in rows {
                if y_of(i) > b.y + ROW - 4.0 {
                    p.text(&n.to_string(), rect(0.0, y_of(i), side - 8.0, ROW), words(12.0, 400, l.dim, Align::Right, false));
                }
            }
            for (i, x) in columns() {
                p.text(&letters(i), rect(x, b.y, wide(i), ROW), words(12.0, 400, l.dim, Align::Center, false));
            }
        });
        p.unclip();
        if tabs > 0.0 {
            p.fill(rect(0.0, b.bottom(), a.w, tabs), 0.0, l.menu);
            let mut x = 12.0;
            for (i, n) in t.names.iter().enumerate() {
                let w = p.measure(n, 13.0, 400) + 24.0;
                let r = rect(x, b.bottom() + 4.0, w, 28.0);
                if i == at || self.hot.get() == Some(Hit::Sheet(i)) {
                    p.fill(r, 5.0, if i == at { l.press } else { l.hover });
                }
                p.text(n, r, words(13.0, 400, if i == at { l.text } else { l.dim }, Align::Center, false));
                spots.push((r, Hit::Sheet(i)));
                x += w + 4.0;
            }
        }
        ((all - b.w + 20.0).max(0.0), (ROW * (t.rows.len() + 1) as f32 - b.h).max(0.0))
    }

    /// Play, where it is, how long it is, and the sound.
    fn paint_bar(&self) {
        let show = self.show.borrow();
        let Show::Film(f) = &*show else {
            let _ = self.bar.visual.SetIsVisible(false);
            return;
        };
        let ((w, h), k, l) = (self.size(), self.scale.get(), self.look.get());
        let _ = self.bar.visual.SetIsVisible(true);
        let _ = self.bar.visual.SetOffset(Vector3 { X: 0.0, Y: (h - BAR) * k, Z: 0.0 });
        let s = f.player.PlaybackSession();
        let of = |g: fn(&windows::Media::Playback::MediaPlaybackSession) -> Result<TimeSpan>| s.as_ref().ok().and_then(|s| g(s).ok()).map_or(0, |t| t.Duration);
        let (at, all) = (of(|s| s.Position()), of(|s| s.NaturalDuration()));
        let on = s.as_ref().is_ok_and(|s| s.PlaybackState() == Ok(MediaPlaybackState::Playing));
        let mut spots = vec![];
        let _ = self.bar.paint(w.max(1.0), BAR, k, |p| {
            p.fill(p.area(), 0.0, l.ground);
            let button = |p: &Painter, r: Rect, g: char, hit: Hit, spots: &mut Vec<(Rect, Hit)>| {
                if self.hot.get() == Some(hit) {
                    p.fill(r, 5.0, l.hover);
                }
                p.icon(g, r, 15.0, l.text);
                spots.push((r.offset(0.0, h - BAR), hit));
            };
            button(p, rect(10.0, 7.0, 34.0, 34.0), if on { '\u{e769}' } else { '\u{e768}' }, Hit::Play, &mut spots);
            let (v, muted) = self.volume.get();
            let sign = match v {
                _ if muted => '\u{e74f}',
                v if v < 0.01 => '\u{e992}',
                v if v < 0.34 => '\u{e993}',
                v if v < 0.67 => '\u{e994}',
                _ => '\u{e995}',
            };
            button(p, rect(w - 34.0 - LOUD, 7.0, 34.0, 34.0), sign, Hit::Mute, &mut spots);
            let slide = |p: &Painter, r: Rect, part: f32, h: Hit| {
                p.fill(rect(r.x, r.cy() - 2.0, r.w, 4.0), 2.0, l.text.alpha(0.18));
                p.fill(rect(r.x, r.cy() - 2.0, r.w * part, 4.0), 2.0, l.accent);
                p.circle(r.x + r.w * part, r.cy(), if self.hot.get() == Some(h) { 7.0 } else { 5.0 }, l.accent);
            };
            let r = rect(w - LOUD + 4.0, 0.0, LOUD - 22.0, BAR);
            slide(p, r, if muted { 0.0 } else { v as f32 }, Hit::Loud);
            spots.push((r.offset(0.0, h - BAR), Hit::Loud));
            let w = w - LOUD + 10.0;
            let (a, b) = (clock(at), clock(all));
            let wide = p.measure(&b, 12.0, 400).max(p.measure(&a, 12.0, 400)) + 4.0;
            p.text(&a, rect(52.0, 0.0, wide, BAR), words(12.0, 400, l.dim, Align::Left, false));
            p.text(&b, rect(w - 54.0 - wide, 0.0, wide, BAR), words(12.0, 400, l.dim, Align::Right, false));
            let r = rect(52.0 + wide + 12.0, 0.0, (w - 54.0 - wide - 12.0 - (52.0 + wide + 12.0)).max(10.0), BAR);
            let part = if all > 0 { (at as f32 / all as f32).clamp(0.0, 1.0) } else { 0.0 };
            slide(p, r, part, Hit::Seek);
            spots.push((r.offset(0.0, h - BAR), Hit::Seek));
        });
        drop(show);
        let mut all = self.spots.borrow_mut();
        all.retain(|s| !matches!(s.1, Hit::Play | Hit::Mute | Hit::Seek | Hit::Loud));
        all.splice(0..0, spots);
    }

    // What people do with it.

    fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        self.spots.borrow().iter().find(|s| s.0.contains(x, y)).map(|s| s.1)
    }
    fn press(&self, h: Hit) {
        match h {
            Hit::Close | Hit::Open => {
                let _ = unsafe { PostMessageW(Some(self.owner), ASKS, WPARAM((h == Hit::Open) as usize), LPARAM(0)) };
            }
            Hit::Full => self.fill_screen(),
            Hit::Play => {
                self.play();
            }
            Hit::Mute => {
                let (v, m) = self.volume.get();
                self.loud(v, !m);
            }
            Hit::Body => {
                if matches!(&*self.show.borrow(), Show::Film(Film { seen: Some(_), .. })) {
                    self.play();
                }
            }
            Hit::Sheet(n) => {
                if let Show::Table(_, at) = &mut *self.show.borrow_mut() {
                    *at = n;
                }
                self.off.set((0.0, 0.0));
                self.off_to.set(None);
                if let Some(t) = &*self.wants.borrow() {
                    let _ = t.send(Want::Sheet(n));
                }
            }
            Hit::Seek | Hit::Thumb | Hit::Loud => {}
        }
    }
    fn loud(&self, v: f64, muted: bool) {
        self.volume.set((v, muted));
        crate::place::set_number("volume", (v * 100.0).round() as u32);
        crate::place::set_flag("muted", muted);
        if let Show::Film(f) = &*self.show.borrow() {
            let _ = f.player.SetVolume(v).and_then(|_| f.player.SetIsMuted(muted));
        }
        self.paint_bar();
    }
    fn drag(&self, h: Hit, x: f32, y: f32) {
        match h {
            Hit::Seek => {
                let Some(r) = self.spots.borrow().iter().find(|s| s.1 == Hit::Seek).map(|s| s.0) else { return };
                if let Show::Film(f) = &*self.show.borrow() {
                    if let Ok(s) = f.player.PlaybackSession() {
                        let all = s.NaturalDuration().map_or(0, |d| d.Duration);
                        let _ = s.SetPosition(TimeSpan { Duration: (all as f64 * ((x - r.x) / r.w).clamp(0.0, 1.0) as f64) as i64 });
                    }
                }
                self.paint_bar();
            }
            Hit::Loud => {
                let Some(r) = self.spots.borrow().iter().find(|s| s.1 == Hit::Loud).map(|s| s.0) else { return };
                self.loud(((x - r.x) / r.w).clamp(0.0, 1.0) as f64, false);
            }
            Hit::Thumb => {
                let (tall, most) = (self.size().1 - TOP, self.most.get().1);
                let long = (tall * tall / (tall + most)).max(36.0);
                self.scroll(None, Some((y - TOP - long / 2.0) / (tall - long).max(1.0) * most));
            }
            Hit::Body => {
                let Some((_, fx, fy)) = self.down.get() else { return };
                let (z, px, py) = self.zoom.get();
                // Let go of it before anything is painted.
                let model = if let Show::Solid(v) = &*self.show.borrow() {
                    v.drag(x - fx, y - fy, self.aside.get());
                    true
                } else {
                    false
                };
                if model {
                    self.down.set(Some((h, x, y)));
                    self.stir();
                } else if z > 1.0 {
                    self.zoom_to.set(None);
                    self.down.set(Some((h, x, y)));
                    self.zoom.set((z, px + x - fx, py + y - fy));
                    self.moved();
                }
            }
            _ => {}
        }
    }
    /// Something moves from now on, until it says that it does not.
    fn stir(&self) {
        if self.eased.get().elapsed() > Duration::from_millis(50) {
            self.eased.set(Instant::now());
        }
        self.beat.keep(self.h, STEP, Duration::from_millis(80));
    }
    /// The next picture of what is on its way.
    fn ease(&self) {
        // The same way for every screen, however many pictures it shows in that time.
        let part = 1.0 - (-18.0 * self.eased.replace(Instant::now()).elapsed().as_secs_f32().min(0.05)).exp();
        let near = |a: f32, b: f32, least: f32| if (b - a).abs() < least { b } else { a + (b - a) * part };
        let (mut on, moved) = (false, self.off_to.get().is_some() || self.zoom_to.get().is_some());
        if let Some(to) = self.off_to.get() {
            let (was, most) = (self.off.get(), self.most.get());
            let to = (to.0.clamp(0.0, most.0), to.1.clamp(0.0, most.1));
            let now = (near(was.0, to.0, 0.4), near(was.1, to.1, 0.4));
            self.off.set(now);
            on = now != to;
            self.off_to.set(on.then_some(to));
        }
        if let Some(to) = self.zoom_to.get() {
            let was = self.zoom.get();
            let now = (near(was.0, to.0, 0.001), near(was.1, to.1, 0.2), near(was.2, to.2, 0.2));
            self.zoom.set(now);
            self.zoom_to.set((now != to).then_some(to));
            on |= now != to;
        }
        if moved {
            self.moved();
        }
        if let Show::Solid(v) = &*self.show.borrow() {
            on |= v.step();
        }
        if on {
            self.stir();
        } else if self.down.get().is_none() && self.loose.replace(false) {
            // It rests, and is painted as well as it can be.
            self.paint();
        }
    }
    fn scroll(&self, x: Option<f32>, y: Option<f32>) {
        self.off_to.set(None);
        let (was, most) = (self.off.get(), self.most.get());
        let now = (x.unwrap_or(was.0).clamp(0.0, most.0), y.unwrap_or(was.1).clamp(0.0, most.1));
        if now != was {
            self.off.set(now);
            self.moved();
        }
    }
    fn wheel(&self, turns: f32, across: bool, x: f32, y: f32) {
        let (ox, oy) = self.off_to.get().unwrap_or(self.off.get());
        let what = match &*self.show.borrow() {
            Show::Picture(..) => 1,
            Show::Film(_) => 2,
            Show::Solid(_) => 3,
            _ => 0,
        };
        match what {
            1 => {
                let (z, px, py) = self.zoom_to.get().unwrap_or(self.zoom.get());
                let (w, h) = self.size();
                let n = (z * 1.2f32.powf(turns)).clamp(1.0, 12.0);
                // What is under the pointer stays there.
                let (dx, dy) = (x - w / 2.0, y - (TOP + h) / 2.0);
                let k = n / z;
                let to = if n == 1.0 { (1.0, 0.0, 0.0) } else { (n, dx - (dx - px) * k, dy - (dy - py) * k) };
                if self.motion.reduced {
                    self.zoom.set(to);
                    return self.paint();
                }
                self.zoom_to.set(Some(to));
                self.stir();
            }
            2 => self.loud((self.volume.get().0 + turns as f64 * 0.05).clamp(0.0, 1.0), false),
            3 => {
                if let Show::Solid(v) = &*self.show.borrow() {
                    v.zoom(turns);
                }
                self.stir();
            }
            _ => {
                let most = self.most.get();
                let (x, y) = if across { (ox + turns * 90.0, oy) } else { (ox, oy - turns * 110.0) };
                let to = (x.clamp(0.0, most.0), y.clamp(0.0, most.1));
                if self.motion.reduced {
                    return self.scroll(Some(to.0), Some(to.1));
                }
                self.off_to.set(Some(to));
                self.stir();
            }
        }
    }

    fn message(&self, m: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        let k = self.scale.get();
        let here = || ((l.0 & 0xffff) as i16 as f32 / k, (l.0 >> 16) as i16 as f32 / k);
        let inner = || {
            let mut p = POINT { x: (l.0 & 0xffff) as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
            let _ = unsafe { ScreenToClient(self.h, &mut p) };
            (p.x as f32 / k, p.y as f32 / k)
        };
        unsafe {
            match m {
                WM_MOUSEACTIVATE => return Some(LRESULT(MA_NOACTIVATE as isize)),
                WM_NCHITTEST => {
                    let (x, y) = inner();
                    return Some(LRESULT(if y < TOP && self.hit(x, y).is_none() && self.full.get().is_none() { HTCAPTION } else { HTCLIENT } as isize));
                }
                WM_NCLBUTTONDBLCLK => self.fill_screen(),
                WM_MOUSEMOVE => {
                    let (x, y) = here();
                    if let Some((h, ..)) = self.down.get() {
                        self.drag(h, x, y);
                    } else {
                        use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
                        let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.h, dwHoverTime: 0 });
                        self.hover(self.hit(x, y));
                    }
                }
                WM_MOUSELEAVE => self.hover(None),
                WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
                    let (x, y) = here();
                    let model = matches!(&*self.show.borrow(), Show::Solid(_));
                    if let Some(h) = self.hit(x, y).filter(|h| m == WM_LBUTTONDOWN || model && *h == Hit::Body) {
                        self.aside.set(m == WM_RBUTTONDOWN);
                        if let (Show::Solid(v), Hit::Body) = (&*self.show.borrow(), h) {
                            v.hold(true);
                        }
                        self.down.set(Some((h, x, y)));
                        SetCapture(self.h);
                        if matches!(h, Hit::Seek | Hit::Thumb | Hit::Loud) {
                            self.drag(h, x, y);
                        }
                    }
                }
                WM_LBUTTONUP | WM_RBUTTONUP => {
                    let (x, y) = here();
                    let d = self.down.take();
                    if let Show::Solid(v) = &*self.show.borrow() {
                        v.hold(false);
                    }
                    self.stir();
                    let _ = ReleaseCapture();
                    if let Some((h, ..)) = d.filter(|d| self.hit(x, y) == Some(d.0)) {
                        self.press(h);
                    }
                }
                WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                    let turns = (w.0 >> 16) as i16 as f32 / 120.0;
                    let (x, y) = inner();
                    let side = m == WM_MOUSEHWHEEL;
                    let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
                    self.wheel(if shift && !side { -turns } else { turns }, side || shift, x, y);
                }
                STEP => {
                    self.beat.heard();
                    self.step();
                    self.ease();
                }
                GOT => {
                    let g = Box::from_raw(l.0 as *mut Got);
                    self.got(w.0, *g);
                }
                PLAYS if w.0 == self.turn.get() => match l.0 {
                    0 => {
                        SetTimer(Some(self.h), 1, 250, None);
                        self.reveal();
                    }
                    1 => {
                        // Windows has nothing that plays it.
                        let path = self.path.borrow().clone();
                        let about = std::fs::metadata(&path).map(|m| crate::sizes::short(m.len(), &crate::sizes::decimal())).ok();
                        self.leave();
                        *self.path.borrow_mut() = path;
                        *self.show.borrow_mut() = Show::Card(None, [tr("Windows cannot play this file").to_string()].into_iter().chain(about).collect());
                        self.reveal();
                    }
                    _ => {
                        if let Show::Film(f) = &*self.show.borrow() {
                            let _ = f.player.Pause();
                        }
                        self.paint_bar();
                    }
                },
                WM_TIMER if w.0 == 1 => {
                    let on = matches!(&*self.show.borrow(), Show::Film(f) if f.player.PlaybackSession().and_then(|s| s.PlaybackState()).is_ok_and(|s| s != MediaPlaybackState::Paused));
                    if !on {
                        let _ = KillTimer(Some(self.h), 1);
                    }
                    self.paint_bar();
                }
                WM_TIMER if w.0 == 2 => {
                    let _ = KillTimer(Some(self.h), 2);
                    *self.show.borrow_mut() = Show::Wait;
                    self.reveal();
                }
                WM_TIMER if w.0 == 3 => {
                    if let Show::Picture(all, at) = &mut *self.show.borrow_mut() {
                        *at = (*at + 1) % all.len();
                        SetTimer(Some(self.h), 3, all[*at].1, None);
                    }
                    self.paint();
                }
                WM_ERASEBKGND => return Some(LRESULT(1)),
                WM_DPICHANGED => {
                    self.scale.set((w.0 & 0xffff) as f32 / 96.0);
                    self.reveal();
                }
                _ => return None,
            }
        }
        Some(LRESULT(0))
    }
    fn hover(&self, h: Option<Hit>) {
        if self.hot.replace(h) != h {
            self.paint();
        }
    }
}
impl Drop for Peek {
    fn drop(&mut self) {
        let _ = unsafe { ShowWindow(self.h, SW_HIDE) };
        self.leave();
        unsafe {
            SetWindowLongPtrW(self.h, GWLP_USERDATA, 0);
            // What is still on its way belongs to nobody.
            let mut m = MSG::default();
            while PeekMessageW(&mut m, Some(self.h), GOT, GOT, PM_REMOVE).as_bool() {
                drop(Box::from_raw(m.lParam.0 as *mut Got));
            }
            let _ = DestroyWindow(self.h);
        }
    }
}
fn tell_window(h: isize, turn: usize, g: Got) {
    let p = Box::into_raw(Box::new(g));
    unsafe {
        if PostMessageW(Some(util::hwnd(h)), GOT, WPARAM(turn), LPARAM(p as isize)).is_err() {
            drop(Box::from_raw(p));
        }
    }
}
/// A number with its thousands set apart.
fn grouped(n: usize) -> String {
    let s = n.to_string();
    s.chars().enumerate().fold(String::new(), |mut out, (i, c)| {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('\u{202f}');
        }
        out.push(c);
        out
    })
}
/// What paper lies on.
fn desk(l: &Look) -> Color {
    if l.dark {
        rgb(0x101010)
    } else {
        rgb(0xe9e9e9)
    }
}
fn circle(a: Rect) -> Vec<(f32, f32)> {
    (0..64).map(|i| (i as f32 / 64.0 * std::f32::consts::TAU).sin_cos()).map(|(s, c)| (a.w / 2.0 * (1.0 + c), a.h / 2.0 * (1.0 + s))).collect()
}
/// Where the lines of a text begin and end when no more than so many letters fit into one.
fn broken(text: &str, cols: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut from = 0;
    for line in text.split('\n') {
        let (mut start, mut n, mut gap) = (0, 0, None);
        for (i, c) in line.char_indices() {
            if n == cols {
                // Between words if there are any.
                let at = gap.filter(|g| *g > start).unwrap_or(i);
                out.push((from + start, from + at));
                n = line[at..i].chars().count();
                (start, gap) = (at, None);
            }
            if c == ' ' {
                gap = Some(i + 1);
            }
            n += 1;
        }
        out.push((from + start, from + line.len()));
        from += line.len() + 1;
    }
    out
}

unsafe extern "system" fn wnd(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let p = GetWindowLongPtrW(h, GWLP_USERDATA) as *const Peek;
    if let Some(p) = p.as_ref() {
        if let Some(r) = p.message(m, w, l) {
            return r;
        }
    }
    DefWindowProcW(h, m, w, l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_break_between_words() {
        let lines = |t: &str, n| broken(t, n).into_iter().map(|(a, b)| t[a..b].to_string()).collect::<Vec<_>>();
        assert_eq!(lines("one two three\n\nx", 8), ["one two ", "three", "", "x"]);
        assert_eq!(lines("abcdefgh", 3), ["abc", "def", "gh"]);
        assert_eq!(lines("çğı öşü", 4), ["çğı ", "öşü"]);
        assert_eq!(lines("", 5), [""]);
    }
    #[test]
    fn times() {
        assert_eq!([7, 999, 12345, 1000000].map(grouped), ["7", "999", "12\u{202f}345", "1\u{202f}000\u{202f}000"]);
        assert_eq!([0, 59, 61, 3725].map(|s| clock(s * 10_000_000)), ["0:00", "0:59", "1:01", "1:02:05"]);
    }
}
