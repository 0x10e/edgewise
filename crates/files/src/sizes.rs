//! How much is in a folder, in the column where Windows leaves it blank.
//!
//! The view asks the folder it shows for the properties of each thing in it. In this process, and only here, that question
//! passes through us: for a folder the answer also has a size. Nothing of Windows is changed for anybody else.
use smooth_platform::files::index::{self, Index};
use smooth_platform::power::battery;
use smooth_platform::util;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SDECIMAL};
use windows::Win32::System::Com::StructuredStorage::{PropVariantToUInt64, PROPVARIANT};
use windows::Win32::System::Memory::{VirtualProtect, PAGE_PROTECTION_FLAGS, PAGE_READWRITE};
use windows::Win32::System::SystemServices::*;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
use windows::Win32::System::Variant::VT_FILETIME;
use windows::Win32::UI::Shell::Common::{ITEMIDLIST, STRRET};
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

type Void = *mut core::ffi::c_void;
type Bind = unsafe extern "system" fn(Void, *const ITEMIDLIST, Void, *const GUID, *mut Void) -> HRESULT;
static BEFORE: AtomicUsize = AtomicUsize::new(0);

/// The size of things, as Windows calls it.
pub const SIZE: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xb725f130_47ef_101a_a5f1_02608c9eebac), pid: 12 };
/// When they were changed.
const DATE: PROPERTYKEY = PROPERTYKEY { pid: 14, ..SIZE };

unsafe extern "system" fn bind(me: Void, id: *const ITEMIDLIST, ctx: Void, iid: *const GUID, out: *mut Void) -> HRESULT {
    let before: Bind = std::mem::transmute(BEFORE.load(Ordering::Relaxed));
    let r = before(me, id, ctx, iid, out);
    if r.is_ok() && *iid == IPropertyStoreFactory::IID {
        if let Some(path) = IShellFolder::from_raw_borrowed(&me).and_then(|f| folder(f, id)) {
            let of = IPropertyStoreFactory::from_raw(*out);
            let ours: IPropertyStoreFactory = Factory { of, path }.into();
            *out = ours.into_raw();
        }
    }
    r
}

type Format = unsafe extern "system" fn(Void, *const PROPVARIANT, PROPDESC_FORMAT_FLAGS, *mut PWSTR) -> HRESULT;
static FORMAT: AtomicUsize = AtomicUsize::new(0);
/// Windows is asked here how to write a value. It writes every size in KB, which for a folder is a row of digits nobody reads.
unsafe extern "system" fn format(me: Void, v: *const PROPVARIANT, how: PROPDESC_FORMAT_FLAGS, out: *mut PWSTR) -> HRESULT {
    let mut key = PROPERTYKEY::default();
    if how.contains(PDFF_ALWAYSKB) && IPropertyDescription::from_raw_borrowed(&me).is_some_and(|d| d.GetPropertyKey(&mut key).is_ok()) && key == SIZE {
        if let Ok(n) = PropVariantToUInt64(v) {
            return SHStrDupW(&HSTRING::from(short(n, &decimal()))).map(|s| *out = s).into();
        }
    }
    let before: Format = std::mem::transmute(FORMAT.load(Ordering::Relaxed));
    before(me, v, how, out)
}
/// What stands before the decimals in this region.
pub fn decimal() -> String {
    let mut b = [0u16; 8];
    unsafe { GetLocaleInfoEx(None, LOCALE_SDECIMAL, Some(&mut b)) };
    util::text(&b)
}
/// `4.2 KB`, `4.3 MB`: one decimal, and none where it says nothing.
pub fn short(bytes: u64, decimal: &str) -> String {
    let (mut n, mut unit) = (bytes as f64, 0);
    while n >= 999.95 && unit < 5 {
        n /= 1024.0;
        unit += 1;
    }
    let unit = ["B", "KB", "MB", "GB", "TB", "PB"][unit];
    let n = format!("{n:.1}");
    format!("{} {unit}", n.strip_suffix(".0").unwrap_or(&n).replace('.', decimal))
}
/// Put a function of ours in the place of one in such a table, and tell which one was there.
unsafe fn instead(slot: *mut usize, ours: usize, before: &AtomicUsize) -> Result<()> {
    let mut old = PAGE_PROTECTION_FLAGS::default();
    VirtualProtect(slot as _, size_of::<usize>(), PAGE_READWRITE, &mut old)?;
    before.store(*slot, Ordering::Relaxed);
    *slot = ours;
    VirtualProtect(slot as _, size_of::<usize>(), old, &mut old)
}
/// The path of a child, if it is a folder in the file system.
unsafe fn folder(f: &IShellFolder, id: *const ITEMIDLIST) -> Option<String> {
    let mut about = SFGAO_FOLDER.0 | SFGAO_STREAM.0 | SFGAO_FILESYSTEM.0;
    f.GetAttributesOf(&[id], &mut about).ok()?;
    if about & (SFGAO_FOLDER.0 | SFGAO_STREAM.0 | SFGAO_FILESYSTEM.0) != (SFGAO_FOLDER.0 | SFGAO_FILESYSTEM.0) {
        return None;
    }
    let (mut name, mut text) = (STRRET::default(), PWSTR::null());
    f.GetDisplayNameOf(id, SHGDN_FORPARSING, &mut name).ok()?;
    StrRetToStrW(&mut name, Some(id), &mut text).ok()?;
    Some(util::take(text))
}

#[implement(IPropertyStoreFactory)]
struct Factory {
    of: IPropertyStoreFactory,
    path: String,
}
impl Factory {
    fn wrap(&self, iid: *const GUID, out: *mut Void) {
        unsafe {
            if *iid == IPropertyStore::IID {
                let ours: IPropertyStore = Store { of: IPropertyStore::from_raw(*out), path: self.path.clone() }.into();
                *out = ours.into_raw();
            }
        }
    }
}
impl IPropertyStoreFactory_Impl for Factory_Impl {
    fn GetPropertyStore(&self, flags: GETPROPERTYSTOREFLAGS, with: Ref<IUnknown>, iid: *const GUID, out: *mut Void) -> Result<()> {
        unsafe { (self.of.vtable().GetPropertyStore)(self.of.as_raw(), flags, std::mem::transmute_copy(&with), iid, out).ok()? };
        self.wrap(iid, out);
        Ok(())
    }
    fn GetPropertyStoreForKeys(&self, keys: *const PROPERTYKEY, n: u32, flags: GETPROPERTYSTOREFLAGS, iid: *const GUID, out: *mut Void) -> Result<()> {
        unsafe { (self.of.vtable().GetPropertyStoreForKeys)(self.of.as_raw(), keys, n, flags, iid, out).ok()? };
        self.wrap(iid, out);
        Ok(())
    }
}
#[implement(IPropertyStore)]
struct Store {
    of: IPropertyStore,
    path: String,
}
impl IPropertyStore_Impl for Store_Impl {
    fn GetCount(&self) -> Result<u32> {
        unsafe { self.of.GetCount() }
    }
    fn GetAt(&self, n: u32, key: *mut PROPERTYKEY) -> Result<()> {
        unsafe { self.of.GetAt(n, key) }
    }
    fn GetValue(&self, key: *const PROPERTYKEY) -> Result<PROPVARIANT> {
        match unsafe { *key } {
            SIZE => size(&self.path).map_or_else(|| unsafe { self.of.GetValue(key) }, |n| Ok(PROPVARIANT::from(n))),
            // A view that takes the size from here takes this too, and by itself a folder does not say it.
            DATE => changed(&self.path).map_or_else(|| unsafe { self.of.GetValue(key) }, Ok),
            _ => unsafe { self.of.GetValue(key) },
        }
    }
    fn SetValue(&self, key: *const PROPERTYKEY, v: *const PROPVARIANT) -> Result<()> {
        unsafe { self.of.SetValue(key, v) }
    }
    fn Commit(&self) -> Result<()> {
        unsafe { self.of.Commit() }
    }
}

fn changed(path: &str) -> Option<PROPVARIANT> {
    use std::os::windows::fs::MetadataExt;
    let t = std::fs::metadata(path).ok()?.last_write_time();
    let mut v = PROPVARIANT::default();
    unsafe {
        let v = &mut *v.Anonymous.Anonymous;
        v.vt = VT_FILETIME;
        v.Anonymous.filetime = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    }
    Some(v)
}

/// What the window is told when there is something in [`news`].
pub const SIZED: u32 = WM_APP + 3;
/// A folder that has more folders in it than this is a large one, and takes more than a moment to count.
const FEW: u32 = 8000;
/// Something may have changed in a folder after this time, so it is counted again when it is asked for.
fn fresh(folders: u32) -> Duration {
    Duration::from_secs(if folders > FEW { 60 * 60 } else { 60 })
}

static WINDOW: AtomicIsize = AtomicIsize::new(0);
pub static ON: AtomicBool = AtomicBool::new(true);
/// Goes up when the window leaves a folder.
static TURN: AtomicU32 = AtomicU32::new(0);
#[derive(Default)]
struct Asked {
    known: HashMap<String, (u64, u32, Instant)>,
    todo: Vec<String>,
    /// The folders that tabs are in.
    shown: Vec<String>,
    news: Vec<String>,
}
static ASKED: Mutex<Option<Asked>> = Mutex::new(None);
static WAKE: Condvar = Condvar::new();

fn asked<T>(f: impl FnOnce(&mut Asked) -> T) -> T {
    f(ASKED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())
}
/// How much is in a folder, if that is known. If not, or not for sure any more, somebody goes and counts.
pub fn size(path: &str) -> Option<u64> {
    if !ON.load(Ordering::Relaxed) {
        return None;
    }
    let at_once = || if near(path) { index(path)?.size(path) } else { None };
    asked(|a| {
        let known = a.known.get(path).copied().or_else(|| at_once().map(|(n, folders)| (n, folders, Instant::now() - fresh(folders))));
        if let Some(k) = known {
            a.known.insert(path.into(), k);
        }
        if known.is_none_or(|k| k.2.elapsed() >= fresh(k.1)) && !a.todo.iter().any(|p| p == path) {
            a.todo.push(path.into());
            WAKE.notify_one();
        }
        known.map(|k| k.0)
    })
}
/// The index for the drive of a path, as it was when it was first asked.
fn index(path: &str) -> Option<Arc<Index>> {
    static ALL: Mutex<Vec<(char, Option<Arc<Index>>)>> = Mutex::new(vec![]);
    let letter = path.chars().next()?.to_ascii_lowercase();
    let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = all.iter().find(|i| i.0 == letter) {
        return i.1.clone();
    }
    all.push((letter, Index::of(letter).map(Arc::new)));
    all.last()?.1.clone()
}
/// The folders whose size has become known.
pub fn news() -> Vec<String> {
    asked(|a| std::mem::take(&mut a.news))
}
/// The tabs are in these folders now. What lies elsewhere does not have to be counted any more.
pub fn keep(shown: Vec<String>) {
    asked(|a| {
        a.todo.retain(|p| within(p, &shown));
        a.shown = shown;
    });
    TURN.fetch_add(1, Ordering::Relaxed);
}
fn within(path: &str, shown: &[String]) -> bool {
    let over = path.rsplit_once('\\').map_or("", |p| p.0);
    shown.iter().any(|s| s.trim_end_matches('\\').eq_ignore_ascii_case(over))
}
fn known(path: String, (n, folders): (u64, u32)) {
    let tell = asked(|a| {
        let new = a.known.insert(path.clone(), (n, folders, Instant::now())).is_none_or(|k| k.0 != n);
        if new {
            a.news.push(path);
        }
        new && a.news.len() == 1
    });
    if tell {
        let _ = unsafe { PostMessageW(Some(util::hwnd(WINDOW.load(Ordering::Relaxed))), SIZED, WPARAM(0), LPARAM(0)) };
    }
}
/// Disks of our own. Nobody wants to wait for a network to count.
fn near(path: &str) -> bool {
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    const REMOVABLE: u32 = 2;
    const FIXED: u32 = 3;
    path.as_bytes().get(1) == Some(&b':') && matches!(unsafe { GetDriveTypeW(&HSTRING::from(format!("{}:\\", &path[..1]))) }, REMOVABLE | FIXED)
}
/// Counts, one folder after the other, with what nobody else wants of the computer. What the index said at once is counted
/// again, as something may have changed since it was written. Large ones come last, and wait for the next
/// index while it is fresh or the battery has to last.
fn count() {
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
    let mut turn = TURN.load(Ordering::Relaxed);
    let mut slow: Vec<(u32, String)> = vec![];
    // Takes what has been asked for.
    let quick = std::cell::RefCell::new(|slow: &mut Vec<(u32, String)>| {
        for path in asked(|a| std::mem::take(&mut a.todo)).into_iter().filter(|p| near(p)) {
            let index = index(&path);
            let folders = asked(|a| a.known.get(&path).map_or(FEW, |k| k.1));
            let soon = || index.as_ref().is_some_and(|i| util::now() - i.written < 60 * 60) || battery().is_some_and(|b| b.saver || !b.plugged);
            if folders <= FEW || !soon() {
                slow.push((folders, path));
            }
        }
        // The smallest are taken first, from the end.
        slow.sort_by_key(|s| std::cmp::Reverse(s.0));
    });
    let quick = |slow: &mut Vec<(u32, String)>| quick.borrow_mut()(slow);
    loop {
        quick(&mut slow);
        let now = TURN.load(Ordering::Relaxed);
        if now != turn {
            turn = now;
            let shown = asked(|a| a.shown.clone());
            slow.retain(|s| within(&s.1, &shown));
        }
        if let Some((_, path)) = slow.pop() {
            let more = std::cell::RefCell::new(vec![]);
            let stop = || {
                quick(&mut more.borrow_mut());
                TURN.load(Ordering::Relaxed) != turn && !asked(|a| within(&path, &a.shown))
            };
            let n = index::measure(&path, &stop);
            slow.extend(more.into_inner());
            if let Some(n) = n {
                known(path, n);
            }
            continue;
        }
        let all = ASKED.lock().unwrap_or_else(|e| e.into_inner());
        drop(WAKE.wait_while(all, |a| a.as_ref().is_none_or(|a| a.todo.is_empty())));
    }
}

/// From now on folders of the file system have a size here, and this window hears about it. `i`: any folder, as they all answer
/// the same way.
pub fn begin(window: HWND, i: &IShellItem) -> Result<()> {
    WINDOW.store(util::id(window), Ordering::Relaxed);
    unsafe {
        let f: IShellFolder = i.BindToHandler(None, &BHID_SFObject)?;
        let slot = (*(f.as_raw() as *const *mut u8)).add(std::mem::offset_of!(IShellFolder_Vtbl, BindToObject));
        instead(slot as _, bind as *const () as usize, &BEFORE)?;
        let mut d = std::ptr::null_mut();
        PSGetPropertyDescription(&SIZE, &IPropertyDescription::IID, &mut d)?;
        let d = IPropertyDescription::from_raw(d);
        let slot = (*(d.as_raw() as *const *mut u8)).add(std::mem::offset_of!(IPropertyDescription_Vtbl, FormatForDisplay));
        instead(slot as _, format as *const () as usize, &FORMAT)?;
    }
    util::thread("sizes", count);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::short;
    #[test]
    fn sizes_are_short() {
        for (n, t) in [(0, "0 B"), (512, "512 B"), (4301, "4,2 KB"), (4_508_877, "4,3 MB"), (48 << 10, "48 KB"), (1023 << 10, "1 MB"), (52_066_530_304, "48,5 GB"), (u64::MAX, "16384 PB")] {
            assert_eq!(short(n, ","), t);
        }
    }
}
