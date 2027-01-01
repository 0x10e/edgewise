//! Work on files goes on by itself: the window can be used and closed meanwhile. What the program still has to do keeps it
//! alive, without a window, until it is done.
use std::sync::atomic::{AtomicI32, Ordering::SeqCst};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// How many parts of Windows still do something in here. It counts for itself: each of them holds on to this.
static HELD: AtomicI32 = AtomicI32::new(0);
/// The same for what is done here.
static OWN: AtomicI32 = AtomicI32::new(0);

/// Tells Windows how to keep this program from ending. Without it copying would end with the window.
pub struct Hold(Option<IUnknown>);
impl Hold {
    pub fn new() -> Hold {
        let mut it = None;
        unsafe {
            if SHCreateThreadRef(HELD.as_ptr(), &mut it).is_ok() {
                SHSetInstanceExplorer(it.as_ref());
                let _ = SHSetThreadRef(it.as_ref());
            }
        }
        Hold(it)
    }
    /// Wait for everything that is not done yet.
    pub fn finish(mut self) {
        unsafe {
            let _ = SHSetThreadRef(None::<&IUnknown>);
            self.0 = None;
            let mut seen = Instant::now();
            while HELD.load(SeqCst) > 0 || OWN.load(SeqCst) > 0 {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
                // Something that holds on to it for no reason must not keep it forever: work that takes long has a window.
                if OWN.load(SeqCst) > 0 || visible() {
                    seen = Instant::now();
                } else if seen.elapsed() > Duration::from_secs(15) {
                    break;
                }
                MsgWaitForMultipleObjects(None, false, 200, QS_ALLINPUT);
            }
            SHSetInstanceExplorer(None::<&IUnknown>);
        }
    }
}
/// Whether this program has a window that can be seen.
fn visible() -> bool {
    unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
        let mut p = 0;
        GetWindowThreadProcessId(h, Some(&mut p));
        let on = p == GetCurrentProcessId() && IsWindowVisible(h).as_bool();
        if on {
            *(out.0 as *mut bool) = true;
        }
        (!on).into()
    }
    let mut on = false;
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut on as *mut _ as isize)) };
    on
}

/// Names of files that another thread may have.
struct Ids(Vec<*mut ITEMIDLIST>);
unsafe impl Send for Ids {}
impl Drop for Ids {
    fn drop(&mut self) {
        self.0.iter().for_each(|i| unsafe { CoTaskMemFree(Some(*i as _)) });
    }
}
/// Into the bin with these, or away for good. Windows asks what it always asks, but the window does not wait for the answer.
pub fn delete(all: &IShellItemArray, forever: bool) -> Result<()> {
    let ids = unsafe { Ids((0..all.GetCount()?).map(|i| all.GetItemAt(i).and_then(|i| SHGetIDListFromObject(&i))).collect::<Result<_>>()?) };
    OWN.fetch_add(1, SeqCst);
    // Not with the others: work on files needs a thread of the kind that windows have.
    let t = std::thread::Builder::new().name("delete".into()).spawn(move || {
        let ids = ids;
        let run = || -> Result<()> {
            unsafe {
                let all: Vec<*const ITEMIDLIST> = ids.0.iter().map(|i| *i as _).collect();
                let it: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
                it.SetOperationFlags(if forever { FOFX_SHOWELEVATIONPROMPT } else { FOF_ALLOWUNDO | FOFX_ADDUNDORECORD | FOFX_RECYCLEONDELETE | FOF_WANTNUKEWARNING | FOFX_SHOWELEVATIONPROMPT })?;
                it.DeleteItems(&SHCreateShellItemArrayFromIDLists(&all)?)?;
                it.PerformOperations()
            }
        };
        unsafe {
            match OleInitialize(None).and_then(|_| {
                let r = run();
                OleUninitialize();
                r
            }) {
                // That somebody changed their mind is no mistake.
                Err(e) if e.code() != HRESULT::from_win32(ERROR_CANCELLED.0) && e.code() != COPYENGINE_E_USER_CANCELLED => eprintln!("cannot delete: {e}"),
                _ => {}
            }
        }
        OWN.fetch_sub(1, SeqCst);
    });
    if let Err(e) = t {
        OWN.fetch_sub(1, SeqCst);
        return Err(e.into());
    }
    Ok(())
}
