//! Files can be dropped on the tabs and on the places in the address. A tab that they are held over comes forward.
use crate::frame::Frame;
use std::cell::{Cell, RefCell};
use std::rc::Weak;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{CoCreateInstance, IDataObject, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::*;

#[implement(IDropTarget)]
pub struct Drops {
    h: HWND,
    frame: Weak<Frame>,
    /// Draws what is dragged while it is over this.
    picture: Option<IDropTargetHelper>,
    data: RefCell<Option<IDataObject>>,
    /// What is under the pointer, since when, and what takes the files there.
    over: RefCell<Option<(usize, Instant, Option<IDropTarget>)>>,
    came: Cell<bool>,
}
impl Drops {
    pub fn put(h: HWND, frame: Weak<Frame>) -> Result<()> {
        unsafe {
            let d: IDropTarget =
                Drops { h, frame, picture: CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok(), data: Default::default(), over: Default::default(), came: Cell::new(false) }
                    .into();
            RegisterDragDrop(h, &d)
        }
    }
    /// What dropping here would do, as the folder there says.
    fn look(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) {
        let all = unsafe { *effect };
        unsafe { *effect = DROPEFFECT_NONE };
        let (Some(f), Some(data)) = (self.frame.upgrade(), self.data.borrow().clone()) else { return };
        let mut p = POINT { x: at.x, y: at.y };
        let _ = unsafe { ScreenToClient(self.h, &mut p) };
        let now = f.takes_drop(p);
        let same = self.over.borrow().as_ref().map(|o| o.0) == now.as_ref().map(|n| n.0);
        if !same {
            self.leave();
            if let Some((id, place)) = now {
                let to = unsafe { place.BindToHandler::<_, IShellFolder>(None, &BHID_SFObject).and_then(|s| s.CreateViewObject::<IDropTarget>(self.h)) }.ok();
                let mut e = all;
                let to = to.filter(|t| unsafe { t.DragEnter(&data, keys, *at, &mut e) }.is_ok());
                *self.over.borrow_mut() = Some((id, Instant::now(), to));
            }
        }
        let o = self.over.borrow();
        let Some((id, since, to)) = &*o else { return };
        if let Some(t) = to {
            let mut e = all;
            if unsafe { t.DragOver(keys, *at, &mut e) }.is_ok() {
                unsafe { *effect = e };
            }
        }
        if since.elapsed() > Duration::from_millis(600) && !self.came.replace(true) {
            let id = *id;
            drop(o);
            f.held_over(id);
        }
    }
    fn leave(&self) {
        let old = self.over.take();
        self.came.set(false);
        if let Some((_, _, Some(t))) = old {
            let _ = unsafe { t.DragLeave() };
        }
    }
    fn over(&self) {
        self.leave();
        *self.data.borrow_mut() = None;
        if let Some(f) = self.frame.upgrade() {
            f.takes_drop(POINT { x: -1, y: -1 });
        }
    }
}
fn point(p: &POINTL) -> POINT {
    POINT { x: p.x, y: p.y }
}
impl IDropTarget_Impl for Drops_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        *self.data.borrow_mut() = data.cloned();
        self.look(keys, at, effect);
        if let (Some(h), Some(d)) = (&self.picture, data.as_ref()) {
            let _ = unsafe { h.DragEnter(self.h, d, &point(at), *effect) };
        }
        Ok(())
    }
    fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.look(keys, at, effect);
        if let Some(h) = &self.picture {
            let _ = unsafe { h.DragOver(&point(at), *effect) };
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        self.over();
        if let Some(h) = &self.picture {
            let _ = unsafe { h.DragLeave() };
        }
        Ok(())
    }
    fn Drop(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        if let (Some(h), Some(d)) = (&self.picture, data.as_ref()) {
            let _ = unsafe { h.Drop(d, &point(at), *effect) };
        }
        let to = self.over.take().and_then(|o| o.2);
        unsafe {
            match (to, data.as_ref()) {
                (Some(t), Some(d)) => {
                    let _ = t.Drop(d, keys, *at, effect);
                }
                _ => *effect = DROPEFFECT_NONE,
            }
        }
        self.over();
        Ok(())
    }
}
