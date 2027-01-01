//! What a search leaves out: how deep it goes, and when something was changed, what kind it is and how large.
use smooth_core::date::Date;
use smooth_platform::files::index::About;
use smooth_platform::util;
use windows::core::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyDescription, IPropertyEnumTypeList, PSGetPropertyDescriptionByName};

/// What holds for every search, where the File Explorer keeps it as well.
const KEPT: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Search\Preferences";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Also {
    /// The folders of Windows and of programs.
    System,
    /// What is in archives.
    Zips,
    /// What files say, and not only what they are called.
    Contents,
}
impl Also {
    fn name(self) -> &'static str {
        match self {
            Also::System => "SystemFolders",
            Also::Zips => "ArchivedFiles",
            Also::Contents => "WholeFileSystem",
        }
    }
    pub fn on(self) -> bool {
        util::reg_u32(HKEY_CURRENT_USER, KEPT, self.name()).map_or(self == Also::System, |v| v != 0)
    }
    pub fn toggle(self) {
        let _ = util::reg_set_u32(HKEY_CURRENT_USER, KEPT, self.name(), !self.on() as u32);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    Today,
    Yesterday,
    ThisWeek,
    LastWeek,
    ThisMonth,
    LastMonth,
    ThisYear,
    LastYear,
}
/// With the number of its name in `propsys.dll`.
pub const WHEN: [(When, u32, &str); 8] = [
    (When::Today, 106, "Today"),
    (When::Yesterday, 105, "Yesterday"),
    (When::ThisWeek, 500, "This week"),
    (When::LastWeek, 104, "Last week"),
    (When::ThisMonth, 501, "This month"),
    (When::LastMonth, 502, "Last month"),
    (When::ThisYear, 503, "This year"),
    (When::LastYear, 504, "Last year"),
];
impl When {
    /// `first` is the day weeks begin with.
    fn has(self, d: Date, today: Date, first: usize) -> bool {
        let week = || (today.week_start(first).days() - d.week_start(first).days()) / 7;
        let month = || (today.y * 12 + today.m as i32) - (d.y * 12 + d.m as i32);
        match self {
            When::Today => d == today,
            When::Yesterday => d == today.add(-1),
            When::ThisWeek => week() == 0,
            When::LastWeek => week() == 1,
            When::ThisMonth => month() == 0,
            When::LastMonth => month() == 1,
            When::ThisYear => d.y == today.y,
            When::LastYear => d.y == today.y - 1,
        }
    }
}

/// From the first size up to the last, in the steps of Windows, with the number of its name in `propsys.dll`.
pub const SIZES: [(u64, u64, u32, &str); 7] = [
    (0, 0, 38576, "Empty (0 KB)"),
    (1, 16 << 10, 38577, "Tiny (0 - 16 KB)"),
    ((16 << 10) + 1, 1 << 20, 38578, "Small (16 KB - 1 MB)"),
    ((1 << 20) + 1, 128 << 20, 38579, "Medium (1 - 128 MB)"),
    ((128 << 20) + 1, 1 << 30, 38580, "Large (128 MB - 1 GB)"),
    ((1 << 30) + 1, 4 << 30, 38581, "Huge (1 - 4 GB)"),
    ((4 << 30) + 1, u64::MAX, 38582, "Gigantic (>4 GB)"),
];

/// What is asked of everything that is found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sift {
    /// Only what lies in the folder itself.
    pub flat: bool,
    pub when: Option<When>,
    /// As Windows calls it among programs: `picture`.
    pub kind: Option<String>,
    /// One of `SIZES`.
    pub size: Option<usize>,
}
impl Sift {
    /// Whether everything passes.
    pub fn open(&self) -> bool {
        self.when.is_none() && self.kind.is_none() && self.size.is_none()
    }
    pub fn passes(&self, name: &str, a: &About, today: Date) -> bool {
        self.size.is_none_or(|n| !a.folder && (SIZES[n].0..=SIZES[n].1).contains(&a.size))
            && self.when.is_none_or(|w| w.has(Date::of(util::to_local(a.written)), today, util::first_day()))
            && self.kind.as_ref().is_none_or(|k| kinds(name, a.folder).split(';').any(|x| x == k))
    }
}
/// What kinds a name belongs to, as Windows has written them down.
fn kinds(name: &str, folder: bool) -> String {
    if folder {
        return "folder".into();
    }
    let of = || {
        let ending = name.rsplit_once('.')?.1;
        util::reg_text(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\KindMap", &format!(".{ending}"))
    };
    of().map_or("unknown".into(), |k| k.to_lowercase())
}
/// The kinds there are and what Windows calls them, in its order.
pub fn all_kinds() -> Vec<(String, String)> {
    let all = || -> Result<Vec<(String, String)>> {
        unsafe {
            let mut d = std::ptr::null_mut();
            PSGetPropertyDescriptionByName(w!("System.Kind"), &IPropertyDescription::IID, &mut d)?;
            let d = IPropertyDescription::from_raw(d);
            let list: IPropertyEnumTypeList = d.GetEnumTypeList()?;
            let mut out = vec![];
            for i in 0..list.GetCount()? {
                let t = list.GetAt::<windows::Win32::UI::Shell::PropertiesSystem::IPropertyEnumType>(i)?;
                let text = t.GetDisplayText()?;
                let shown = text.to_string().unwrap_or_default();
                CoTaskMemFree(Some(text.0 as _));
                let value = t.GetValue()?.to_string();
                if !value.is_empty() && !shown.trim().is_empty() {
                    out.push((value.to_lowercase(), shown.trim().into()));
                }
            }
            Ok(out)
        }
    };
    all().unwrap_or_default()
}
/// The folders of Windows and of programs, for those who do not look for anything there. Who looks in one of them does.
pub fn left_out(scope: &str) -> Vec<String> {
    if Also::System.on() {
        return vec![];
    }
    let begins = |p: &str| below(scope, p);
    let mut all: Vec<String> = ["windir", "ProgramFiles", "ProgramFiles(x86)", "ProgramData"].iter().filter_map(|v| std::env::var(v).ok()).collect();
    all.extend(std::env::var("LOCALAPPDATA").into_iter().flat_map(|p| ["INetCache", "History"].map(|n| format!(r"{p}\Microsoft\Windows\{n}"))));
    all.retain(|p| !begins(p));
    all
}
/// Whether a path is that folder or lies in it.
pub fn below(path: &str, folder: &str) -> bool {
    let f = folder.trim_end_matches('\\');
    path.get(..f.len()).is_some_and(|p| p.eq_ignore_ascii_case(f)) && matches!(path.as_bytes().get(f.len()), None | Some(b'\\'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_weeks_and_months() {
        // A Friday, and weeks that begin on Monday.
        let today = Date::new(2027, 1, 1);
        let of = |y, m, d| WHEN.iter().filter(|w| w.0.has(Date::new(y, m, d), today, 0)).map(|w| w.0).collect::<Vec<_>>();
        use When::*;
        assert_eq!(of(2027, 1, 1), [Today, ThisWeek, ThisMonth, ThisYear]);
        assert_eq!(of(2026, 12, 31), [Yesterday, ThisWeek, LastMonth, LastYear]);
        assert_eq!(of(2026, 12, 27), [LastWeek, LastMonth, LastYear]);
        assert_eq!(of(2026, 3, 1), [LastYear]);
        assert!(of(2025, 12, 31).is_empty());
        assert!(When::ThisWeek.has(Date::new(2026, 12, 27), today, 6), "where weeks begin on Sunday");
    }
    #[test]
    fn sizes_leave_no_gap() {
        assert!(SIZES.windows(2).all(|w| w[0].1 + 1 == w[1].0));
        let s = Sift { size: Some(1), ..Default::default() };
        let of = |size, folder| s.passes("a", &About { folder, size, ..Default::default() }, Date::new(2027, 1, 1));
        assert!(of(1, false) && of(16384, false) && !of(0, false) && !of(16385, false) && !of(10, true));
    }
    #[test]
    fn kinds_are_those_of_windows() {
        let of = |n: &str, folder, k: &str| Sift { kind: Some(k.into()), ..Default::default() }.passes(n, &About { folder, ..Default::default() }, Date::new(2027, 1, 1));
        assert!(of("a.PNG", false, "picture") && of("a.mp3", false, "music") && of("a.png", true, "folder") && of("a.qqq", false, "unknown"));
        assert!(!of("a.png", false, "music") && !of("a.png", true, "picture"));
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let all = all_kinds();
        assert!(["picture", "music", "document", "folder", "video"].iter().all(|k| all.iter().any(|a| a.0 == *k)), "{all:?}");
    }
    #[test]
    fn folders_that_are_left_out() {
        assert!(below(r"C:\Windows\x", r"c:\windows") && below(r"C:\Windows", r"C:\Windows\") && !below(r"C:\WindowsApps", r"C:\Windows"));
    }
}
