//! One monotonic millisecond clock for the run, the epoch the kit's `ClockMs` values use here.

use std::{sync::OnceLock, time::Instant};

use prime_ui_core::ClockMs;

fn start() -> Instant {
    static START: OnceLock<Instant> = OnceLock::new();
    *START.get_or_init(Instant::now)
}

/// Milliseconds since the app started.
pub fn now_ms() -> u64 {
    start().elapsed().as_millis() as u64
}

/// The same instant as the kit's clock type.
pub fn now() -> ClockMs {
    ClockMs(now_ms())
}

/// `h:mm:ss` / `m:ss` / `Ns` for elapsed time.
pub fn format_elapsed(ms: u64) -> String {
    let s = ms / 1000;
    let (h, m, s) = (s / 3600, (s / 60) % 60, s % 60);
    if h > 0 {
        format!("{h}h {m:02}m {s:02}s")
    } else if m > 0 {
        format!("{m}m {s:02}s")
    } else {
        format!("{s}s")
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn elapsed_reads_like_the_run_header() {
        assert_eq!(super::format_elapsed(5_400), "5s");
        assert_eq!(super::format_elapsed(65_000), "1m 05s");
        assert_eq!(super::format_elapsed(2_711_000), "45m 11s");
        assert_eq!(super::format_elapsed(3_725_000), "1h 02m 05s");
    }
}
