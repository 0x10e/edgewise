//! What was there slides away over what comes: a picture of it, above the windows of Windows, which the compositor moves at the
//! rate of the screen. The folder below it is real all the time.
use smooth_compose::glass::{ease, fade, span};
use smooth_compose::{Bitmap, Gfx, Layer};
use smooth_motion::Motion;
use smooth_shapes::rect;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{CompositionAnimation, ContainerVisual};
use windows_numerics::{Vector2, Vector3};

pub struct Stage {
    h: HWND,
    gfx: Rc<Gfx>,
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    /// Only while it is needed: it is as large as the window.
    sheet: RefCell<Option<(ContainerVisual, Layer)>>,
    going: Cell<bool>,
}
impl Stage {
    pub fn new(gfx: &Rc<Gfx>, h: HWND) -> Result<Stage> {
        unsafe {
            // One above the other windows in this one. The first is below them.
            let target = gfx.compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(h, true)?;
            let root = gfx.compositor.CreateContainerVisual()?;
            target.SetRoot(&root)?;
            Ok(Stage { h, gfx: gfx.clone(), _target: target, root, sheet: RefCell::new(None), going: Cell::new(false) })
        }
    }
    /// Keep what this part of the window shows right now, and show that in its place.
    pub fn hold(&self, r: RECT) {
        if self.sheet.borrow().is_some() && !self.going.get() {
            return;
        }
        self.clear();
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if w < 8 || h < 8 {
            return;
        }
        let Some(b) = picture(self.h, r) else { return };
        let put = || -> Result<(ContainerVisual, Layer)> {
            let (c, layer) = (self.gfx.compositor.CreateContainerVisual()?, self.gfx.layer()?);
            let (pw, ph) = (w as f32, h as f32);
            layer.paint(pw, ph, 1.0, |p| p.image_fit(&b, rect(0.0, 0.0, pw, ph), 1.0))?;
            c.SetOffset(Vector3 { X: r.left as f32, Y: r.top as f32, Z: 0.0 })?;
            c.SetSize(Vector2 { X: pw, Y: ph })?;
            c.SetClip(&self.gfx.compositor.CreateInsetClip()?)?;
            c.Children()?.InsertAtTop(&layer.visual)?;
            self.root.Children()?.InsertAtTop(&c)?;
            Ok((c, layer))
        };
        *self.sheet.borrow_mut() = put().ok();
    }
    /// Let it go to one side: -1 is the left, 1 the right, 0 stays and only fades. How long until `clear` may be called.
    pub fn leave(&self, side: f32, m: &Motion, scale: f32) -> u32 {
        let all = self.sheet.borrow();
        let Some((_, l)) = all.as_ref() else { return 0 };
        let time = m.content_in().mul_f32(1.5);
        if time.is_zero() || self.going.replace(true) {
            return 1;
        }
        let run = || -> Result<()> {
            fade(&l.visual, Some(1.0), 0.0, time.mul_f32(0.55), Default::default())?;
            let c = &self.gfx.compositor;
            let a = c.CreateVector3KeyFrameAnimation()?;
            a.InsertKeyFrame(0.0, Vector3::default())?;
            a.InsertKeyFrameWithEasingFunction(1.0, Vector3 { X: side * 56.0 * scale, Y: 0.0, Z: 0.0 }, &ease(c)?)?;
            a.SetDuration(span(time))?;
            l.visual.StartAnimation(h!("Offset"), &a.cast::<CompositionAnimation>()?)
        };
        let _ = run();
        time.as_millis() as u32 + 30
    }
    pub fn clear(&self) {
        self.going.set(false);
        if let Some((c, _)) = self.sheet.take() {
            let _ = self.root.Children().and_then(|k| k.Remove(&c));
        }
    }
}

/// What a part of a window looks like, with all that lies in it.
fn picture(h: HWND, r: RECT) -> Option<Rc<Bitmap>> {
    let (w, t) = (r.right - r.left, r.bottom - r.top);
    unsafe {
        let from = GetDCEx(Some(h), None, DCX_CACHE);
        let to = CreateCompatibleDC(Some(from));
        let i = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -t, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let made = CreateDIBSection(Some(to), &i, DIB_RGB_COLORS, &mut bits, None, 0);
        let out = made.ok().and_then(|b| {
            let old = SelectObject(to, b.into());
            let ok = BitBlt(to, 0, 0, w, t, Some(from), r.left, r.top, SRCCOPY);
            let _ = GdiFlush();
            let all = ok.ok().map(|_| {
                let mut v = std::slice::from_raw_parts(bits as *const u8, (w * t * 4) as usize).to_vec();
                v.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
                Bitmap::new(w as u32, t as u32, v)
            });
            SelectObject(to, old);
            let _ = DeleteObject(b.into());
            all
        });
        let _ = DeleteDC(to);
        ReleaseDC(Some(h), from);
        out
    }
}
