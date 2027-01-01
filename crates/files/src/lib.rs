//! A file window like that of Windows, around the folder view of Windows.
pub mod browser;
mod drop;
mod flow;
mod flyout;
mod frame;
mod glide;
mod inside;
mod look;
mod menu;
mod model;
mod peek;
mod place;
mod search;
mod sift;
mod sizes;
mod stage;
mod words;
mod work;

use frame::{start, Frame};
pub use place::{flag, set_flag};
use smooth_platform::util;
use std::os::windows::process::CommandExt;
use windows::core::*;
use windows::Win32::Globalization::{SetProcessPreferredUILanguages, MUI_LANGUAGE_NAME};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::Ole::{OleFlushClipboard, OleInitialize, OleUninitialize};
use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;

/// How the program is told to be a file window.
pub const OPTION: &str = util::FILES;

/// Menus and lists of Windows are only dark in a program that says it wants them so. There is no documented way to say it.
fn follow_theme(dark: bool) {
    unsafe {
        let Ok(h) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return };
        let of = |n: usize| GetProcAddress(h, PCSTR(n as *const u8));
        if let (Some(set), Some(flush)) = (of(135), of(136)) {
            // 2 is always dark, 3 always light.
            let set: extern "system" fn(i32) -> i32 = std::mem::transmute(set);
            set(if dark { 2 } else { 3 });
            let flush: extern "system" fn() = std::mem::transmute(flush);
            flush();
        }
    }
}
/// In front of a path: for a window of its own, whoever asks.
const OWN: &str = "/new,";
/// A window of its own for this place, or for where windows begin.
pub fn another(place: &str) {
    if let Ok(own) = std::env::current_exe() {
        let quoted = format!("\"{OWN}{place}\"");
        let _ = std::process::Command::new(own).arg(OPTION).raw_arg(quoted).spawn();
    }
}

/// Show what these paths lead to, each in a tab, until the window is closed.
pub fn run(paths: &[String]) -> Result<()> {
    unsafe {
        // For pictures in another language than that of Windows.
        if let Ok(name) = std::env::var("EDGEWISE_LANG") {
            let _ = SetProcessPreferredUILanguages(MUI_LANGUAGE_NAME, &HSTRING::from(format!("{name}\0")), None);
            smooth_core::i18n::set_language(smooth_core::i18n::detect(&name));
        }
        let back = paths.first().and_then(|p| p.strip_prefix(place::AGAIN)).map(place::come_back);
        let own = back.is_some() || paths.iter().any(|p| p.starts_with(OWN));
        let paths = back.as_deref().unwrap_or(paths);
        let paths: Vec<_> = paths.iter().map(|p| p.trim_start_matches(OWN).to_string()).filter(|p| !p.is_empty()).collect();
        if !own && !paths.is_empty() && frame::hand_over(&paths) {
            return Ok(());
        }
        OleInitialize(None)?;
        // On a taskbar these windows belong to the button people know for files.
        let _ = SetCurrentProcessExplicitAppUserModelID(w!("Microsoft.Windows.Explorer"));
        follow_theme(look::Look::now().dark);
        let hold = work::Hold::new();
        let _queue = CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })?;
        // The way Explorer is asked to show a file in its folder.
        let select = paths.first().and_then(|p| p.strip_prefix("/select,")).map(place::expand);
        if let Some(file) = select.as_ref().and_then(|p| browser::item(p).ok()) {
            if let Ok(folder) = file.GetParent() {
                let f = Frame::open(&[folder])?;
                f.select(file);
                f.run();
                leave(f, hold);
            }
        }
        let mut all: Vec<_> = paths.iter().map(|p| place::expand(p)).filter(|p| !p.is_empty()).filter_map(|p| browser::item(&p).ok()).collect();
        if all.is_empty() {
            all.push(start()?);
        }
        let f = Frame::open(&all)?;
        f.run();
        leave(f, hold)
    }
}
/// The window is closed. What was copied in it stays in the clipboard. What Windows draws PDF pages with falls over its own
/// feet when a program says goodbye to it, so it is not asked to.
fn leave(f: std::rc::Rc<Frame>, hold: work::Hold) -> ! {
    drop(f);
    hold.finish();
    unsafe {
        let _ = OleFlushClipboard();
        OleUninitialize();
    }
    util::end_process(0)
}
