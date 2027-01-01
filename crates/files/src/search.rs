//! Looking for files in a folder and below it: first in the index, which answers at once, and then in the folders themselves,
//! as something may be there since it was written.
use crate::sift::{below, left_out, Also, Sift};
use smooth_core::date::Date;
use smooth_core::papers::Zip;
use smooth_core::search::plain;
use smooth_platform::files::index::{walk, About, Found, Index, Query};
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
    pub fn new(text: &str, place: Option<String>, sift: Sift, tell: impl Fn() + Send + Sync + 'static) -> Option<Search> {
        let q = Query::new(text)?;
        let (tx, found) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let ended = stop.clone();
        util::thread("search", move || look(&q, place, &sift, &ended, &Out { tx: Mutex::new(tx), tell, seen: Default::default() }));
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
    fn give(&self, path: &str) {
        let full = {
            let mut seen = self.seen.lock().unwrap();
            seen.len() >= MOST || !seen.insert(path.to_lowercase())
        };
        // What is not there any more has no name.
        if let Some(id) = (!full).then(|| Id::of(path)).flatten() {
            let _ = self.tx.lock().unwrap().send(Some(id));
            (self.tell)();
        }
    }
}
fn look<F: Fn() + Sync>(q: &Query, place: Option<String>, sift: &Sift, stop: &AtomicBool, out: &Out<F>) {
    let scopes = place.map_or_else(|| stats::drives().into_iter().map(|d| format!("{d}:\\")).collect(), |p| vec![p]);
    let (zips, contents, today) = (Also::Zips.on(), Also::Contents.on(), Date::of(util::local_now()));
    for s in &scopes {
        let not = left_out(s);
        let all = |p: &str| !not.iter().any(|n| below(p, n));
        // It knows nothing about what it has but the names.
        let about = |f: &Found| std::fs::symlink_metadata(&f.path).ok().map(|m| About { folder: f.folder, size: m.len(), written: written(&m), away: false });
        for f in s.chars().next().filter(|_| !sift.flat).and_then(Index::of).map(|i| i.find(s, q, MOST, all)).unwrap_or_default() {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let name = f.path.rsplit('\\').next().unwrap_or_default();
            if sift.open() || about(&f).is_some_and(|a| sift.passes(name, &a, today)) {
                out.give(&f.path);
            }
        }
    }
    for s in &scopes {
        let not = left_out(s);
        walk(s, stop, &|path, name, a| {
            if not.iter().any(|n| below(path, n)) {
                return false;
            }
            let (low, passes) = (plain(name), sift.passes(name, a, today));
            let says = || contents && crate::inside::said(path).is_some_and(|t| q.fits_either(&low, &plain(&t)));
            let here = !a.folder && !a.away;
            if passes && (q.fits(&low) || here && says()) || zips && here && low.ends_with(".zip") && packs(path, q, sift, today) {
                out.give(path);
            }
            !sift.flat
        });
    }
    let _ = out.tx.lock().unwrap().send(None);
    (out.tell)();
}
fn written(m: &std::fs::Metadata) -> i64 {
    m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
}
/// Whether something fits in an archive. The list of Windows has no names for what lies in one, so the archive stands for it.
fn packs(path: &str, q: &Query, sift: &Sift, today: Date) -> bool {
    let Some(z) = std::fs::File::open(path).ok().and_then(Zip::open) else { return false };
    z.all.iter().any(|e| {
        let name = e.name.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
        let day = e.stamp >> 16;
        let day = Date::new(1980 + (day >> 9) as i32, (day >> 5 & 15) as u8, (day & 31) as u8);
        // The time in there is that of a clock on the wall, and noon is the same day everywhere.
        let a = About { folder: e.name.ends_with('/'), size: e.size, written: day.at(12 * 60), away: false };
        q.fits(&plain(name)) && sift.passes(name, &a, today)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// What is found in a folder of its own, without the index.
    fn found(text: &str, sift: Sift) -> Vec<String> {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("edgewise-search-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(dir.join("trip")).unwrap();
        for (f, n) in [("trip.txt", 0), ("trip/trip.png", 20_000), ("trip/other.txt", 5)] {
            std::fs::write(dir.join(f), vec![b'x'; n]).unwrap();
        }
        let root = dir.to_str().unwrap().to_string();
        let (tx, rx) = channel();
        let out = Out { tx: Mutex::new(tx), tell: || {}, seen: Default::default() };
        look(&Query::new(text).unwrap(), Some(root.clone()), &sift, &AtomicBool::new(false), &out);
        let mut all: Vec<String> = out.seen.into_inner().unwrap().into_iter().map(|p| p[root.len() + 1..].to_string()).collect();
        assert_eq!(rx.try_iter().filter(|i| i.is_some()).count(), all.len());
        std::fs::remove_dir_all(dir).unwrap();
        all.sort();
        all
    }
    #[test]
    fn archives_stand_for_what_is_in_them() {
        let name = b"in/Trip.PNG";
        let mut b = b"PK\x01\x02".to_vec();
        b.resize(46, 0);
        b[14..16].copy_from_slice(&((2026u16 - 1980) << 9 | 3 << 5 | 1).to_le_bytes());
        (b[24], b[28]) = (9, name.len() as u8);
        b.extend(name);
        let size = b.len() as u32;
        b.extend(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
        b.extend(size.to_le_bytes());
        b.extend([0; 6]);
        let file = std::env::temp_dir().join(format!("edgewise-packs-{}.zip", std::process::id()));
        std::fs::write(&file, b).unwrap();
        let of = |text, sift| packs(file.to_str().unwrap(), &Query::new(text).unwrap(), &sift, Date::new(2027, 1, 1));
        let when = |w| Sift { when: Some(w), ..Default::default() };
        assert!(of("trip", Sift::default()) && of("trip", Sift { kind: Some("picture".into()), size: Some(1), ..when(crate::sift::When::LastYear) }));
        assert!(!of("in", Sift::default()) && !of("trip", when(crate::sift::When::Today)));
        std::fs::remove_file(file).unwrap();
    }
    #[test]
    fn what_is_left_out() {
        assert_eq!(found("trip", Sift::default()), ["trip", "trip.txt", r"trip\trip.png"]);
        assert_eq!(found("trip", Sift { flat: true, ..Default::default() }), ["trip", "trip.txt"]);
        assert_eq!(found("trip", Sift { kind: Some("picture".into()), ..Default::default() }), [r"trip\trip.png"]);
        assert_eq!(found("trip", Sift { size: Some(0), ..Default::default() }), ["trip.txt"]);
        assert_eq!(found("trip", Sift { when: Some(crate::sift::When::Today), ..Default::default() }).len(), 3);
        assert!(found("trip", Sift { when: Some(crate::sift::When::LastYear), ..Default::default() }).is_empty());
    }
}
