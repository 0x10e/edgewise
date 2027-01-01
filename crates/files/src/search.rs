//! Looking for files in a folder and below it: first in the index, which answers at once, and then in the folders themselves,
//! as something may be there since it was written.
use smooth_platform::files::index::{walk, Found, Index, Query};
use smooth_platform::{stats, util};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use windows::core::HSTRING;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::SHParseDisplayName;

/// As many as anybody would look through.
const MOST: usize = 3000;

/// Something in the file system the way the shell names it.
pub struct Id(*mut ITEMIDLIST);
// A piece of memory that only one thread has at a time.
unsafe impl Send for Id {}
impl Id {
    fn of(path: &str) -> Option<Id> {
        let mut p = std::ptr::null_mut();
        unsafe { SHParseDisplayName(&HSTRING::from(path), None, &mut p, 0, None).ok()? };
        (!p.is_null()).then_some(Id(p))
    }
    pub fn get(&self) -> *const ITEMIDLIST {
        self.0
    }
}
impl Drop for Id {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0 as _)) }
    }
}

/// Goes on until everything has been looked at, or this is dropped.
pub struct Search {
    found: Receiver<Option<Id>>,
    stop: Arc<AtomicBool>,
}
impl Drop for Search {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
impl Search {
    /// `place`: a folder, or nothing for all that is on this computer. `tell` is called when there is something to fetch.
    pub fn new(text: &str, place: Option<String>, tell: impl Fn() + Send + Sync + 'static) -> Option<Search> {
        let q = Query::new(text)?;
        let (tx, found) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let ended = stop.clone();
        util::thread("search", move || look(&q, place, &ended, &Out { tx: Mutex::new(tx), tell, seen: Default::default() }));
        Some(Search { found, stop })
    }
    /// What has come in, but not more than can be shown in one go. The last is whether it is over.
    pub fn take(&self) -> (Vec<Id>, bool) {
        let mut all = vec![];
        for i in self.found.try_iter().take(150) {
            match i {
                Some(i) => all.push(i),
                None => return (all, true),
            }
        }
        (all, false)
    }
}

struct Out<F> {
    tx: Mutex<Sender<Option<Id>>>,
    tell: F,
    /// Paths that are on their way already.
    seen: Mutex<HashSet<String>>,
}
impl<F: Fn()> Out<F> {
    fn give(&self, f: Found) {
        let full = {
            let mut seen = self.seen.lock().unwrap();
            seen.len() >= MOST || !seen.insert(f.path.to_lowercase())
        };
        // What is not there any more has no name.
        if let Some(id) = (!full).then(|| Id::of(&f.path)).flatten() {
            let _ = self.tx.lock().unwrap().send(Some(id));
            (self.tell)();
        }
    }
}
fn look<F: Fn() + Sync>(q: &Query, place: Option<String>, stop: &AtomicBool, out: &Out<F>) {
    let scopes = place.map_or_else(|| stats::drives().into_iter().map(|d| format!("{d}:\\")).collect(), |p| vec![p]);
    for s in &scopes {
        for f in s.chars().next().and_then(Index::of).map(|i| i.find(s, q, MOST, |_| true)).unwrap_or_default() {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            out.give(f);
        }
    }
    for s in &scopes {
        walk(s, q, stop, &|f| out.give(f));
    }
    let _ = out.tx.lock().unwrap().send(None);
    (out.tell)();
}
