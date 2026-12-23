//! Notices when someone moves the Windows clock. Without internet the app cannot know the true time,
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

/// Seconds since boot, unaffected by clock changes. On Windows it also counts time asleep.
#[cfg(not(windows))]
pub fn uptime_secs() -> i64 {
    use std::{sync::OnceLock, time::Instant};
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs() as i64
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
