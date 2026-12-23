//! Notices when someone moves the computer's clock. Without internet the app cannot know the true time,
//! but it can tell that the clock and the uptime counter stopped agreeing.

pub const TOLERANCE_SECS: i64 = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Jump {
    /// Positive: the clock was moved forward.
    pub seconds: i64,
}

/// Compares wall time against a monotonic counter while the app is running.
#[derive(Debug)]
pub struct ClockGuard {
    wall: i64,
    tick: i64,
}

impl ClockGuard {
    pub fn new(wall: i64, tick: i64) -> Self {
        ClockGuard { wall, tick }
    }

    pub fn observe(&mut self, wall: i64, tick: i64) -> Option<Jump> {
        let seconds = (wall - self.wall) - (tick - self.tick);
        // The anchor only moves on a jump, so many small nudges still add up to a detection.
        (seconds.abs() > TOLERANCE_SECS).then(|| {
            *self = ClockGuard { wall, tick };
            Jump { seconds }
        })
    }
}

/// Seconds on a counter that ignores clock changes but does count time asleep. `Instant` will not do:
/// it stops during sleep on macOS and Linux, and every nap would look like someone moved the clock.
#[cfg(unix)]
pub fn uptime_secs() -> i64 {
    #[cfg(target_os = "macos")]
    const CLOCK: libc::clockid_t = libc::CLOCK_MONOTONIC_RAW;
    #[cfg(not(target_os = "macos"))]
    const CLOCK: libc::clockid_t = libc::CLOCK_BOOTTIME;
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: `t` is valid for writing, and these clocks always exist on the systems we ship to.
    unsafe { libc::clock_gettime(CLOCK, &mut t) };
    t.tv_sec
}

#[cfg(windows)]
pub fn uptime_secs() -> i64 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetTickCount64() -> u64;
    }
    // SAFETY: takes no arguments and cannot fail.
    (unsafe { GetTickCount64() } / 1000) as i64
}
