//! Things that move: how fast, as the settings say, and a clock that only ticks while something does.
use smooth_core::config::{Animations, Config, MotionSpeed, MotionStyle};
use smooth_motion::{Motion, Speed, Style};
use smooth_platform::util;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{s, w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromWindow, DEVMODEW, ENUM_CURRENT_SETTINGS, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION};

/// How things move in all of Edgewise.
pub fn motion() -> Motion {
    let look = Config::load(&util::data_dir().join("config.toml")).look;
    let mut windows = 1i32;
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut windows as *mut _ as _), Default::default()) };
    Motion {
        style: if look.style == MotionStyle::Calm { Style::Calm } else { Style::Springy },
        speed: match look.speed {
            MotionSpeed::Relaxed => Speed::Relaxed,
            MotionSpeed::Normal => Speed::Normal,
            MotionSpeed::Snappy => Speed::Snappy,
        },
        reduced: match look.animations {
            Animations::Windows => windows == 0,
            Animations::On => false,
            Animations::Off => true,
        },
    }
}

/// Waits for the next picture that Windows puts together. Since Windows 11 there is a clock for that which goes as fast as the
/// fastest screen, and one that can go faster is asked to while something moves. Before, there is the next best thing.
#[derive(Clone, Copy)]
struct Clock {
    wait: Option<unsafe extern "system" fn(u32, *const isize, u32) -> u32>,
    boost: Option<unsafe extern "system" fn(i32) -> i32>,
}
impl Clock {
    fn get() -> Clock {
        static ONE: std::sync::OnceLock<Clock> = std::sync::OnceLock::new();
        *ONE.get_or_init(|| unsafe {
            let h = LoadLibraryExW(w!("dcomp.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).unwrap_or_default();
            let (wait, boost) = (GetProcAddress(h, s!("DCompositionWaitForCompositorClock")), GetProcAddress(h, s!("DCompositionBoostCompositorClock")));
            Clock {
                wait: std::mem::transmute::<Option<unsafe extern "system" fn() -> isize>, Option<unsafe extern "system" fn(u32, *const isize, u32) -> u32>>(wait),
                boost: std::mem::transmute::<Option<unsafe extern "system" fn() -> isize>, Option<unsafe extern "system" fn(i32) -> i32>>(boost),
            }
        })
    }
    fn boost(self, on: bool) {
        if let Some(f) = self.boost {
            unsafe { f(on as i32) };
        }
    }
    fn tick(self) {
        let t = Instant::now();
        let ok = match self.wait {
            // The number of what was waited for: nothing but the clock itself.
            Some(f) => unsafe { f(0, std::ptr::null(), 100) == 0 },
            None => unsafe { DwmFlush() }.is_ok(),
        };
        // With the screen off there is nothing to wait for.
        if !ok || t.elapsed() < Duration::from_micros(500) {
            std::thread::sleep(Duration::from_millis(8));
        }
    }
}
/// How long the screen that a window is on shows each picture.
fn picture(h: HWND) -> Duration {
    unsafe {
        let mut m = MONITORINFOEXW::default();
        m.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m.monitorInfo);
        let mut d = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        // 0 and 1 stand for "whatever the screen does".
        let hz = if EnumDisplaySettingsW(PCWSTR(m.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut d).as_bool() && d.dmDisplayFrequency > 1 { d.dmDisplayFrequency } else { 60 };
        Duration::from_secs_f64(1.0 / hz as f64)
    }
}

/// Sends a message to a window with every picture of the screen, for as long as it is asked to. One message at a time: what
/// the user does comes in between. As often as the screen of the window shows a new one, whichever that is.
#[derive(Clone)]
pub struct Beat {
    start: Instant,
    until: Arc<AtomicU64>,
    on: Arc<AtomicBool>,
    due: Arc<AtomicBool>,
}
impl Beat {
    pub fn new() -> Beat {
        Beat { start: Instant::now(), until: Default::default(), on: Default::default(), due: Default::default() }
    }
    fn now(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }
    pub fn keep(&self, h: HWND, message: u32, time: Duration) {
        self.until.fetch_max(self.now() + time.as_millis() as u64, SeqCst);
        if self.on.swap(true, SeqCst) {
            return;
        }
        let (b, h) = (self.clone(), h.0 as isize);
        util::thread("motion", move || loop {
            let (clock, each) = (Clock::get(), picture(HWND(h as _)));
            clock.boost(true);
            let mut last = Instant::now() - each;
            while b.now() < b.until.load(SeqCst) {
                clock.tick();
                // The clock goes as fast as the fastest screen. The one this is on may be slower.
                if last.elapsed() < each.mul_f32(0.75) {
                    continue;
                }
                last = Instant::now();
                if !b.due.swap(true, SeqCst) && unsafe { PostMessageW(Some(HWND(h as _)), message, WPARAM(0), LPARAM(0)) }.is_err() {
                    break;
                }
            }
            clock.boost(false);
            b.on.store(false, SeqCst);
            // Asked again in just that moment.
            if b.now() >= b.until.load(SeqCst) || b.on.swap(true, SeqCst) {
                return;
            }
        });
    }
    /// The message has come.
    pub fn heard(&self) {
        self.due.store(false, SeqCst);
    }
    pub fn stop(&self) {
        self.until.store(0, SeqCst);
    }
}
