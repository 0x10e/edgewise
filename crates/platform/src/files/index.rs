//! An index of our own: the name of every file and how much is in every folder, one file for each drive.
//!
//! It is written once a day by a process that only gets what nobody else wants of the computer, and goes away afterwards.
//! Whoever asks reads the file in place, so that it takes next to no memory. It may be a day behind: who searches looks
//! through the folders as well, and only gets the first answers from here.
//!
//! The file: a head of 32 bytes, the names, and the folders. Folders stand in the order in which a walk comes to them, so
//! everything below a folder is one piece of it. Of each there is first its own name and then those of its files, as
//! [`plain`] makes them, each ended by a zero; names with more than that are followed by how they are really written.
use smooth_core::search::plain;
use std::collections::BinaryHeap;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Threading::*;

/// The option that makes the program write the index and nothing else.
pub const OPTION: &str = "--index";
const MAGIC: u64 = u64::from_le_bytes(*b"EDGEIDX1");
const HEAD: usize = 32;
/// Between the two ways a name is written.
const REAL: u8 = 1;
const DAY: i64 = 24 * 60 * 60;

/// What a folder says about something in it.
#[derive(Clone, Copy, Debug, Default)]
pub struct About {
    pub folder: bool,
    pub size: u64,
    /// When it was changed, in seconds of UTC.
    pub written: i64,
    /// It is somewhere else, and would have to be fetched to be read.
    pub away: bool,
}
/// Everything in a folder, as quickly as Windows can tell. What only leads elsewhere, such as a junction, counts as a file.
pub fn list(dir: &str, mut f: impl FnMut(&[u16], bool, u64)) {
    list_all(dir, |name, a| f(name, a.folder, a.size));
}
fn list_all(dir: &str, mut f: impl FnMut(&[u16], About)) {
    unsafe {
        let mut d = WIN32_FIND_DATAW::default();
        let at = if dir.starts_with(r"\\") { format!(r"{}\*", dir.trim_end_matches('\\')) } else { format!(r"\\?\{}\*", dir.trim_end_matches('\\')) };
        let Ok(h) = FindFirstFileExW(&HSTRING::from(at), FindExInfoBasic, &mut d as *mut _ as _, FindExSearchNameMatch, None, FIND_FIRST_EX_LARGE_FETCH) else { return };
        loop {
            let n = d.cFileName.iter().position(|c| *c == 0).unwrap_or(d.cFileName.len());
            let (name, about) = (&d.cFileName[..n], FILE_FLAGS_AND_ATTRIBUTES(d.dwFileAttributes));
            if name != [46] && name != [46, 46] {
                // One bit of the tag says that it stands for something elsewhere. Folders of a cloud that are not here stay there.
                let leads = about.contains(FILE_ATTRIBUTE_REPARSE_POINT) && d.dwReserved0 & 0x2000_0000 != 0 || about.contains(FILE_ATTRIBUTE_RECALL_ON_OPEN);
                let time = (d.ftLastWriteTime.dwHighDateTime as u64) << 32 | d.ftLastWriteTime.dwLowDateTime as u64;
                f(
                    name,
                    About {
                        folder: about.contains(FILE_ATTRIBUTE_DIRECTORY) && !leads,
                        size: (d.nFileSizeHigh as u64) << 32 | d.nFileSizeLow as u64,
                        written: time as i64 / 10_000_000 - 11_644_473_600,
                        away: about.contains(FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS) || about.contains(FILE_ATTRIBUTE_OFFLINE),
                    },
                );
            }
            if FindNextFileW(h, &mut d).is_err() {
                break;
            }
        }
        let _ = FindClose(h);
    }
}
pub fn join(dir: &str, name: &str) -> String {
    format!("{}\\{name}", dir.trim_end_matches('\\'))
}
/// How much is in a folder and how many folders, counted now. Nothing if it was stopped.
pub fn measure(dir: &str, stop: &dyn Fn() -> bool) -> Option<(u64, u32)> {
    let (mut bytes, mut folders, mut todo) = (0, 0, vec![dir.to_string()]);
    while let Some(d) = todo.pop() {
        if stop() {
            return None;
        }
        list(&d, |name, folder, size| {
            bytes += size;
            if folder {
                folders += 1;
                todo.push(join(&d, &String::from_utf16_lossy(name)));
            }
        });
    }
    Some((bytes, folders))
}

/// What somebody looks for: every word has to be in the name, or the name has to look like it where there are stars in it.
pub struct Query {
    words: Vec<String>,
    /// The longest piece without stars. Every name that fits has it.
    piece: String,
}
impl Query {
    pub fn new(text: &str) -> Option<Query> {
        let words: Vec<String> = plain(text).split_whitespace().map(|w| w.replace(['"', '\0', REAL as char], "")).filter(|w| !w.is_empty()).collect();
        let piece = words.iter().flat_map(|w| w.split(['*', '?'])).max_by_key(|p| p.len())?.to_string();
        Some(Query { words, piece })
    }
    /// Whether a name fits, written the plain way.
    pub fn fits(&self, name: &str) -> bool {
        self.words.iter().all(|w| if w.contains(['*', '?']) { looks_like(name.as_bytes(), w.as_bytes()) } else { name.contains(w.as_str()) })
    }
    /// The same when a word may also be in `text`, which is written the plain way too.
    pub fn fits_either(&self, name: &str, text: &str) -> bool {
        self.words.iter().all(|w| if w.contains(['*', '?']) { looks_like(name.as_bytes(), w.as_bytes()) } else { name.contains(w.as_str()) || text.contains(w.as_str()) })
    }
    /// How far a name is from what was meant; the smallest is the best.
    fn far(&self, name: &str) -> u32 {
        let w = &self.words[0];
        let stem = name.rsplit_once('.').map_or(name, |n| n.0);
        match name.find(w.as_str()) {
            _ if name == w || stem == w => 0,
            Some(0) => 1,
            Some(i) if !name.as_bytes()[i - 1].is_ascii_alphanumeric() => 2,
            _ => 3,
        }
    }
}
/// `*` stands for anything, `?` for one letter.
fn looks_like(name: &[u8], like: &[u8]) -> bool {
    let (mut n, mut l, mut back) = (0, 0, None);
    while n < name.len() {
        match like.get(l) {
            Some(b'*') => {
                back = Some((l, n));
                l += 1;
            }
            Some(b'?') => {
                l += 1;
                n += 1;
                while name.get(n).is_some_and(|b| b & 0xc0 == 0x80) {
                    n += 1;
                }
            }
            Some(c) if *c == name[n] => {
                l += 1;
                n += 1;
            }
            _ => {
                let Some((bl, bn)) = back else { return false };
                (l, n) = (bl + 1, bn + 1);
                back = Some((bl, bn + 1));
            }
        }
    }
    like[l..].iter().all(|c| *c == b'*')
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
#[repr(C)]
struct Folder {
    /// All that is in it, however deep.
    bytes: u64,
    /// Where its name begins, and with it all that it has.
    name: u32,
    parent: u32,
    /// The first folder that does not lie in it any more.
    end: u32,
    spare: u32,
}
pub struct Found {
    pub path: String,
    pub folder: bool,
}

pub struct Index {
    at: *const u8,
    len: usize,
    names: usize,
    folders: usize,
    pub written: i64,
}
// It is only ever read.
unsafe impl Send for Index {}
unsafe impl Sync for Index {}
impl Drop for Index {
    fn drop(&mut self) {
        let _ = unsafe { UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.at as _ }) };
    }
}
impl Index {
    /// The latest one of a drive.
    pub fn of(letter: char) -> Option<Index> {
        Index::open(&kept(letter).pop()?.1)
    }
    fn open(file: &Path) -> Option<Index> {
        unsafe {
            let h = CreateFileW(&HSTRING::from(file), GENERIC_READ.0, FILE_SHARE_READ | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None).ok()?;
            let mut len = 0;
            let size = GetFileSizeEx(h, &mut len);
            let m = CreateFileMappingW(h, None, PAGE_READONLY, 0, 0, None);
            let _ = CloseHandle(h);
            let m = m.ok()?;
            let at = MapViewOfFile(m, FILE_MAP_READ, 0, 0, 0).Value as *const u8;
            let _ = CloseHandle(m);
            if at.is_null() {
                return None;
            }
            let mut i = Index { at, len: len as usize, names: 0, folders: 0, written: 0 };
            size.ok().filter(|()| i.len >= HEAD)?;
            let n = [0, 1, 2, 3].map(|k| u64::from_le_bytes(i.all()[k * 8..k * 8 + 8].try_into().unwrap()));
            (i.names, i.folders, i.written) = (n[1] as usize, n[2] as usize, n[3] as i64);
            // A file that was cut off says nothing.
            let whole = n[0] == MAGIC && i.names < u32::MAX as usize && i.folders > 0 && i.len == head(i.names) + i.folders * size_of::<Folder>();
            whole.then_some(i)
        }
    }
    fn all(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.at, self.len) }
    }
    fn names(&self) -> &[u8] {
        &self.all()[HEAD..HEAD + self.names]
    }
    fn folders(&self) -> &[Folder] {
        unsafe { std::slice::from_raw_parts(self.at.add(head(self.names)) as *const Folder, self.folders) }
    }
    /// A name as it is compared and as it is written, and where the next one begins.
    fn name(&self, at: usize) -> (&str, &str, usize) {
        let rest = &self.names()[at..];
        let n = rest.iter().position(|b| *b == 0).unwrap_or(rest.len());
        let s = std::str::from_utf8(&rest[..n]).unwrap_or_default();
        let (a, b) = s.split_once(REAL as char).unwrap_or((s, s));
        (a, b, at + n + 1)
    }
    fn path(&self, mut f: usize) -> String {
        let mut way = vec![];
        loop {
            way.push(self.name(self.folders()[f].name as usize).1);
            if f == 0 {
                break;
            }
            f = self.folders()[f].parent as usize;
        }
        way.reverse();
        way.join("\\")
    }
    fn folder(&self, path: &str) -> Option<usize> {
        let all = self.folders();
        let root = self.name(0).1;
        let rest = path.get(..root.len()).filter(|p| p.eq_ignore_ascii_case(root)).map(|_| &path[root.len()..])?;
        let mut at = 0;
        for part in rest.split('\\').filter(|p| !p.is_empty()) {
            let (low, end) = (part.to_lowercase(), all[at].end as usize);
            at += 1;
            while at < end && self.name(all[at].name as usize).1.to_lowercase() != low {
                at = all[at].end as usize;
            }
            (at < end).then_some(())?;
        }
        Some(at)
    }
    /// How much was in a folder, and how many folders.
    pub fn size(&self, path: &str) -> Option<(u64, u32)> {
        let f = self.folder(path)?;
        let d = self.folders()[f];
        Some((d.bytes, d.end - f as u32 - 1))
    }
    /// What fits in a folder and below it, the best first.
    pub fn find(&self, scope: &str, q: &Query, max: usize, use_of: impl Fn(&str) -> bool) -> Vec<Found> {
        let Some(f) = self.folder(scope) else { return vec![] };
        let all = self.folders();
        let (_, _, from) = self.name(all[f].name as usize);
        let to = all.get(all[f].end as usize).map_or(self.names, |d| d.name as usize);
        let names = &self.names()[..to];
        let finder = memchr::memmem::Finder::new(q.piece.as_bytes());
        // The worst of those kept is on top, and makes room for a better one.
        let mut best: BinaryHeap<(u32, usize, usize)> = BinaryHeap::new();
        let (mut at, mut d) = (from, f);
        while at < to {
            let Some(hit) = finder.find(&names[at..]) else { break };
            let begin = memchr::memrchr(0, &names[at..at + hit]).map_or(at, |n| at + n + 1);
            let (low, _, next) = self.name(begin);
            at = next;
            if !q.fits(low) {
                continue;
            }
            d += all[d..].partition_point(|x| x.name as usize <= begin) - 1;
            let far = q.far(low) * 1000 + low.len().min(999) as u32;
            if best.len() < max {
                best.push((far, begin, d));
            } else if best.peek().is_some_and(|b| b.0 > far) && use_of(&self.path(d)) {
                best.pop();
                best.push((far, begin, d));
            }
        }
        let path = |(_, begin, d): (u32, usize, usize)| {
            let folder = all[d].name as usize == begin;
            let dir = self.path(d);
            Found { path: if folder { dir } else { join(&dir, self.name(begin).1) }, folder }
        };
        best.into_sorted_vec().into_iter().map(path).filter(|f| use_of(&f.path)).collect()
    }
}
/// Where the folders begin: behind the names, at an address that divides by eight.
fn head(names: usize) -> usize {
    (HEAD + names).next_multiple_of(8)
}

fn home() -> PathBuf {
    crate::util::data_dir().join("index")
}
/// What there is for a drive, the latest last. One that somebody reads cannot be replaced, so each has a name of its own.
fn kept(letter: char) -> Vec<(i64, PathBuf)> {
    let begin = format!("{}-", letter.to_ascii_lowercase());
    let Ok(all) = std::fs::read_dir(home()) else { return vec![] };
    let mut all: Vec<_> = all.flatten().filter_map(|e| Some((e.file_name().to_str()?.strip_prefix(&begin)?.strip_suffix(".bin")?.parse().ok()?, e.path()))).collect();
    all.sort();
    all
}
fn old(letter: char) -> bool {
    kept(letter).pop().is_none_or(|k| !(0..DAY).contains(&(crate::util::now() - k.0)))
}
/// Whether it is time to write it again. A computer that saves energy waits.
pub fn due() -> bool {
    crate::stats::fixed().into_iter().any(old) && !crate::power::battery().is_some_and(|b| b.saver || !b.plugged)
}
/// Only the latest is of any use. One that somebody was reading at the time goes the next time.
fn clean(letter: char) {
    let mut all = kept(letter);
    all.pop();
    for (_, before) in all {
        let _ = std::fs::remove_file(before);
    }
}
/// Without the program nobody needs it.
pub fn remove() {
    let _ = std::fs::remove_dir_all(home());
}
/// Let a process of its own do it.
pub fn refresh() {
    crate::stats::fixed().into_iter().for_each(clean);
    if due() {
        if let Ok(own) = std::env::current_exe() {
            let _ = std::process::Command::new(own).arg(OPTION).spawn();
        }
    }
}
/// What that process does.
pub fn write_due() {
    unsafe {
        let Ok(_one) = CreateMutexW(None, true, w!("EdgewiseIndex")) else { return };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        let _ = SetPriorityClass(GetCurrentProcess(), PROCESS_MODE_BACKGROUND_BEGIN);
    }
    for letter in crate::stats::fixed().into_iter().filter(|l| old(*l)) {
        let now = crate::util::now();
        let part = home().join(format!("{}.part", letter.to_ascii_lowercase()));
        let whole = home().join(format!("{}-{now}.bin", letter.to_ascii_lowercase()));
        if std::fs::create_dir_all(home()).and_then(|()| write(&format!("{letter}:"), now, &part)).and_then(|()| std::fs::rename(&part, &whole)).is_ok() {
            clean(letter);
        }
    }
}
fn write(root: &str, now: i64, to: &Path) -> std::io::Result<()> {
    let mut out = std::io::BufWriter::with_capacity(1 << 18, std::fs::File::create(to)?);
    out.write_all(&[0; HEAD])?;
    let mut len = 0usize;
    let mut put = |out: &mut std::io::BufWriter<std::fs::File>, name: &str| -> std::io::Result<u32> {
        let (at, low) = (len, plain(name));
        out.write_all(low.as_bytes())?;
        len += low.len() + 1;
        if low != name {
            out.write_all(&[REAL])?;
            out.write_all(name.as_bytes())?;
            len += name.len() + 1;
        }
        out.write_all(&[0])?;
        u32::try_from(at).map_err(|_| std::io::ErrorKind::FileTooLarge.into())
    };
    let mut all: Vec<Folder> = vec![];
    // The folders we are in, with what is still to be seen of each.
    let mut way: Vec<(usize, String, std::vec::IntoIter<String>)> = vec![];
    let mut next = Some((0, root.to_string(), root.to_string()));
    loop {
        if let Some((parent, name, path)) = next.take() {
            let me = all.len();
            all.push(Folder { name: put(&mut out, &name)?, parent: parent as u32, ..Default::default() });
            let (mut inner, mut bytes, mut bad) = (vec![], 0, Ok(0));
            list(&path, |n, folder, size| {
                let n = String::from_utf16_lossy(n);
                bytes += size;
                if folder {
                    inner.push(n);
                } else if bad.is_ok() {
                    bad = put(&mut out, &n);
                }
            });
            bad?;
            all[me].bytes = bytes;
            way.push((me, path, inner.into_iter()));
        }
        let Some((me, path, inner)) = way.last_mut() else { break };
        if let Some(n) = inner.next() {
            next = Some((*me, n.clone(), join(path, &n)));
            continue;
        }
        let me = *me;
        all[me].end = all.len() as u32;
        way.pop();
        if let Some(over) = way.last() {
            let b = all[me].bytes;
            all[over.0].bytes += b;
        }
    }
    out.write_all(&[0; 8][..head(len) - HEAD - len])?;
    out.write_all(unsafe { std::slice::from_raw_parts(all.as_ptr() as *const u8, size_of_val(&all[..])) })?;
    out.seek(SeekFrom::Start(0))?;
    for n in [MAGIC, len as u64, all.len() as u64, now as u64] {
        out.write_all(&n.to_le_bytes())?;
    }
    out.flush()
}

/// Look through a folder and all below it right now, with a few threads, until `stop`. `f` gets everything with its path and its
/// name, and says of a folder whether to go into it.
pub fn walk(dir: &str, stop: &AtomicBool, f: &(dyn Fn(&str, &str, &About) -> bool + Sync)) {
    let work = std::sync::Mutex::new((vec![dir.to_string()], 0usize));
    let more = std::sync::Condvar::new();
    let look = || loop {
        let d = {
            let mut w = work.lock().unwrap();
            loop {
                if stop.load(Ordering::Relaxed) {
                    w.0.clear();
                }
                if let Some(d) = w.0.pop() {
                    w.1 += 1;
                    break d;
                }
                if w.1 == 0 {
                    more.notify_all();
                    return;
                }
                w = more.wait(w).unwrap();
            }
        };
        let mut inner = vec![];
        list_all(&d, |name, a| {
            let name = String::from_utf16_lossy(name);
            let path = join(&d, &name);
            // Reading what is in files takes time.
            if !stop.load(Ordering::Relaxed) && f(&path, &name, &a) && a.folder {
                inner.push(path);
            }
        });
        let mut w = work.lock().unwrap();
        w.1 -= 1;
        w.0.extend(inner);
        more.notify_all();
    };
    std::thread::scope(|s| {
        for _ in 0..3 {
            s.spawn(|| unsafe {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                look()
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("edgewise-index-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for d in ["Işık/alt", "Photos/2026/Trip", "Photos/2027"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        for (f, n) in [("Işık/alt/Şarkı.mp3", 300), ("Photos/trip.txt", 5), ("Photos/2026/Trip/IMG_1.PNG", 1000), ("Photos/2026/Trip/img_2.png", 2000), ("top.txt", 7)] {
            std::fs::write(dir.join(f), vec![b'x'; n]).unwrap();
        }
        dir
    }
    #[test]
    fn writes_down_names_and_sizes() {
        let dir = sample("sizes");
        let (root, file) = (dir.to_str().unwrap().to_string(), dir.with_extension("bin"));
        write(&root, 77, &file).unwrap();
        let i = Index::open(&file).unwrap();
        assert_eq!(i.written, 77);
        assert_eq!(i.size(&root), Some((3312, 6)));
        assert_eq!(i.size(&format!(r"{root}\PHOTOS")), Some((3005, 3)));
        assert_eq!(i.size(&format!(r"{root}\IŞıK\ALT")), Some((300, 0)));
        assert_eq!(i.size(&format!(r"{root}\Photos\none")), None);
        assert_eq!(measure(&root, &|| false), Some((3312, 6)));
        assert_eq!(measure(&root, &|| true), None);
        drop(i);
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn finds_the_same_as_a_walk_does() {
        let dir = sample("find");
        let (root, file) = (dir.to_str().unwrap().to_string(), dir.with_extension("bin"));
        write(&root, 1, &file).unwrap();
        let i = Index::open(&file).unwrap();
        let cut = |p: &str| p[root.len() + 1..].to_string();
        for (query, want) in [
            ("sarki", vec![r"Işık\alt\Şarkı.mp3"]),
            ("TRIP", vec![r"Photos\2026\Trip", r"Photos\trip.txt"]),
            ("img png", vec![r"Photos\2026\Trip\IMG_1.PNG", r"Photos\2026\Trip\img_2.png"]),
            ("*.txt", vec![r"Photos\trip.txt", "top.txt"]),
            ("img_?.p*", vec![r"Photos\2026\Trip\IMG_1.PNG", r"Photos\2026\Trip\img_2.png"]),
            ("nothing", vec![]),
        ] {
            let q = Query::new(query).unwrap();
            let mut a: Vec<String> = i.find(&root, &q, 10, |_| true).iter().map(|f| cut(&f.path)).collect();
            let b = std::sync::Mutex::new(vec![]);
            walk(&root, &AtomicBool::new(false), &|path, name, _| {
                if q.fits(&plain(name)) {
                    b.lock().unwrap().push(cut(path));
                }
                true
            });
            let mut b = b.into_inner().unwrap();
            a.sort();
            b.sort();
            assert_eq!(a, want, "{query}");
            assert_eq!(b, want, "{query}");
        }
        // Only below the folder, and the best of them when there is no room for all.
        let q = Query::new("trip").unwrap();
        assert_eq!(i.find(&format!(r"{root}\Photos\2026"), &q, 10, |_| true).len(), 1);
        assert!(i.find(&root, &q, 1, |_| true)[0].folder);
        drop(i);
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn a_file_that_was_cut_off_is_no_index() {
        let dir = sample("cut");
        let file = dir.with_extension("bin");
        write(dir.to_str().unwrap(), 1, &file).unwrap();
        let all = std::fs::read(&file).unwrap();
        for n in [0, 10, HEAD, all.len() - 1] {
            std::fs::write(&file, &all[..n]).unwrap();
            assert!(Index::open(&file).is_none(), "{n}");
        }
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
