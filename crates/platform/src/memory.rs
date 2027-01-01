//! Take back memory that programs hold and do not use. Nothing of it is lost: Windows keeps what they had, and they fetch what
//! they still need, which costs them a moment.
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::{SE_INCREASE_QUOTA_NAME, SE_PROF_SINGLE_PROCESS_NAME};
use windows::Win32::System::Memory::SetSystemFileCacheSize;
use windows::Win32::System::ProcessStatus::{EmptyWorkingSet, EnumProcesses};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

/// What the program is started with to do it as administrator.
pub const OPTION: &str = "--free-memory";

fn available() -> u64 {
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    let _ = unsafe { GlobalMemoryStatusEx(&mut m) };
    m.ullAvailPhys
}

/// Take it back, and say how many bytes more there are now. `all`: from Windows and its services too, for which Windows asks
/// whether it may; `None` if not. Blocks.
pub fn free(all: bool) -> Option<u64> {
    let before = available();
    if all {
        as_admin().then_some(())?;
    } else {
        from_programs();
    }
    // Windows counts what it has to write away first a little later.
    std::thread::sleep(Duration::from_millis(500));
    Some(available().saturating_sub(before))
}

/// From every program of whoever is signed in. Not from our own, or the bar would stutter at the next touch.
fn from_programs() {
    let mut pids = vec![0u32; 8192];
    let mut n = 0;
    if unsafe { EnumProcesses(pids.as_mut_ptr(), size_of_val(&pids[..]) as u32, &mut n) }.is_err() {
        return;
    }
    pids.truncate(n as usize / size_of::<u32>());
    pids.into_iter().filter(|p| *p != std::process::id()).for_each(|p| {
        from(p);
    });
}
fn from(pid: u32) -> bool {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA, false, pid) else { return false };
        let done = EmptyWorkingSet(p).is_ok();
        let _ = CloseHandle(p);
        done
    }
}

/// From everything there is, and from the cache of files. What is kept for later stays: it counts as free already, and without
/// it everything would start slower. `false` without the rights of an administrator.
pub fn from_all() -> bool {
    /// `SystemMemoryListInformation`, and what can be asked of it.
    const MEMORY_LIST: i32 = 80;
    const EMPTY_WORKING_SETS: i32 = 2;
    const PURGE_LOW_PRIORITY: i32 = 5;
    windows_core::link!("ntdll.dll" "system" fn NtSetSystemInformation(what: i32, with: *const i32, len: u32) -> NTSTATUS);
    let list = |command: i32| unsafe { NtSetSystemInformation(MEMORY_LIST, &command, size_of::<i32>() as u32) }.is_ok();
    for right in [SE_PROF_SINGLE_PROCESS_NAME, SE_INCREASE_QUOTA_NAME] {
        let _ = crate::util::session::allow(right);
    }
    if !list(EMPTY_WORKING_SETS) {
        return false;
    }
    let _ = unsafe { SetSystemFileCacheSize(usize::MAX, usize::MAX, 0) };
    list(PURGE_LOW_PRIORITY)
}

/// Start this program once more, only to do that, and wait for it.
fn as_admin() -> bool {
    let Ok(own) = std::env::current_exe() else { return false };
    let (own, option) = (HSTRING::from(own.as_path()), HSTRING::from(OPTION));
    let mut s = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        hwnd: crate::util::own_window().unwrap_or_default(),
        lpVerb: w!("runas"),
        lpFile: PCWSTR(own.as_ptr()),
        lpParameters: PCWSTR(option.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        if ShellExecuteExW(&mut s).is_err() || s.hProcess.is_invalid() {
            return false;
        }
        let mut code = 1;
        let done = WaitForSingleObject(s.hProcess, 60_000) == WAIT_OBJECT_0 && GetExitCodeProcess(s.hProcess, &mut code).is_ok() && code == 0;
        let _ = CloseHandle(s.hProcess);
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};

    fn held() -> usize {
        let mut m = PROCESS_MEMORY_COUNTERS::default();
        unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut m, size_of_val(&m) as u32) }.unwrap();
        m.WorkingSetSize
    }
    #[test]
    fn what_was_taken_back_is_still_there() {
        const MB: usize = 1 << 20;
        let mut much = vec![0u8; 64 * MB];
        much.iter_mut().step_by(4096).enumerate().for_each(|(i, b)| *b = i as u8);
        let before = held();
        assert!(from(std::process::id()));
        assert!(held() + 48 * MB < before, "{before} -> {}", held());
        assert!(much.iter().step_by(4096).enumerate().all(|(i, b)| *b == i as u8));
    }
    #[test]
    fn nobody_is_asked_for_what_is_not_there() {
        assert!(!from(u32::MAX - 3));
    }
    /// Takes part of it back where the tests run as administrator, as they do at GitHub.
    #[test]
    fn windows_itself_needs_an_administrator() {
        assert_eq!(from_all(), crate::wins::elevated(std::process::id()));
    }
}
