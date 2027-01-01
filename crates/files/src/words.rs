//! What the File Explorer calls things, in the language of Windows. The texts come from Windows itself; what stands here in
//! English is for a version that has moved them.
use windows::core::*;
use windows::Win32::Foundation::HINSTANCE;
use windows::Win32::System::LibraryLoader::{LoadLibraryExW, LOAD_LIBRARY_AS_DATAFILE, LOAD_LIBRARY_AS_IMAGE_RESOURCE};
use windows::Win32::UI::WindowsAndMessaging::LoadStringW;

pub struct Words {
    frame: Option<HINSTANCE>,
    shell: Option<HINSTANCE>,
    /// Only Windows 11 has this one.
    more: Option<HINSTANCE>,
    /// What things can be: kinds, sizes and days.
    props: Option<HINSTANCE>,
}
impl Words {
    pub fn new() -> Words {
        let open = |n: PCWSTR| unsafe { LoadLibraryExW(n, None, LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE) }.ok().map(Into::into);
        Words { frame: open(w!("explorerframe.dll")), shell: open(w!("shell32.dll")), more: open(w!("windows.ui.fileexplorer.dll")), props: open(w!("propsys.dll")) }
    }
    fn of(from: Option<HINSTANCE>, id: u32, or: &str) -> String {
        let mut b = [0u16; 400];
        let n = from.map_or(0, |h| unsafe { LoadStringW(Some(h), id, PWSTR(b.as_mut_ptr()), b.len() as i32) });
        if n > 0 {
            plain(&String::from_utf16_lossy(&b[..n as usize]))
        } else {
            or.into()
        }
    }
    pub fn frame(&self, id: u32, or: &str) -> String {
        Self::of(self.frame, id, or)
    }
    pub fn shell(&self, id: u32, or: &str) -> String {
        Self::of(self.shell, id, or)
    }
    pub fn props(&self, id: u32, or: &str) -> String {
        Self::of(self.props, id, or)
    }
    pub fn more(&self, id: u32) -> Option<String> {
        Some(Self::of(self.more, id, "")).filter(|t| !t.is_empty())
    }
}
impl Default for Words {
    fn default() -> Self {
        Self::new()
    }
}

/// Without the sign for the key that chooses it in a menu: `&Open`, or `開く(&O)`.
pub fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut c = s.chars().peekable();
    while let Some(x) = c.next() {
        match x {
            '(' if c.clone().next() == Some('&') && c.clone().nth(1) != Some('&') && c.clone().nth(2) == Some(')') => {
                c.nth(2);
            }
            '&' => {
                if let Some(x) = c.next() {
                    out.push(x);
                }
            }
            '\t' => break,
            x => out.push(x),
        }
    }
    out.trim().into()
}
/// The same without the keys behind it: `Copy (Ctrl+C)`.
pub fn bare(s: &str) -> &str {
    s.rsplit_once(" (").filter(|(_, k)| k.ends_with(')') && k.contains('+')).map_or(s, |(t, _)| t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_of_menus_are_cleaned() {
        assert_eq!(plain("&Hızlı erişime sabitle"), "Hızlı erişime sabitle");
        assert_eq!(plain("開く(&O)"), "開く");
        assert_eq!(plain("Undo\tCtrl+Z"), "Undo");
        assert_eq!(plain("Salt && pepper"), "Salt & pepper");
    }
    #[test]
    fn keys_are_told_from_other_brackets() {
        assert_eq!(bare("Kes (Ctrl+X)"), "Kes");
        assert_eq!(bare("Local disk (C:)"), "Local disk (C:)");
    }
    #[test]
    fn windows_has_them() {
        let w = Words::new();
        for id in [13830, 14342, 14343, 50003, 50195, 50217, 50290, 50292] {
            assert_ne!(w.frame(id, "-"), "-", "{id}");
        }
        for id in crate::sift::WHEN.iter().map(|x| x.1).chain(crate::sift::SIZES.iter().map(|x| x.2)) {
            assert_ne!(w.props(id, "-"), "-", "{id}");
        }
    }
}
