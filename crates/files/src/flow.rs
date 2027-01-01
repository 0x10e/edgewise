//! Things that move: how fast, as the settings say, and a clock that only ticks while something does.
use smooth_core::config::{Animations, Config, MotionSpeed, MotionStyle};
use smooth_motion::{Motion, Speed, Style};
use smooth_platform::util;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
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

/// Sends a message to a window with every picture of the screen, for as long as it is asked to. One message at a time: what
/// the user does comes in between.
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
            while b.now() < b.until.load(SeqCst) {
                let t = Instant::now();
                // With the screen off there is nothing to wait for.
                if unsafe { DwmFlush() }.is_err() || t.elapsed() < Duration::from_millis(1) {
                    std::thread::sleep(Duration::from_millis(8));
                }
                if !b.due.swap(true, SeqCst) && unsafe { PostMessageW(Some(HWND(h as _)), message, WPARAM(0), LPARAM(0)) }.is_err() {
                    return;
                }
            }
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
