//! Reduced motion: Windows' "Show animations in Windows" setting (`SPI_GETCLIENTAREAANIMATION`),
//! or `PRIME_DESKTOP_REDUCED_MOTION=1` to force it anywhere. Read once at startup.

use std::{
    sync::OnceLock,
    time::{Duration, Instant},
};

/// True when animations should hold still.
pub fn reduced() -> bool {
    static REDUCED: OnceLock<bool> = OnceLock::new();
    *REDUCED.get_or_init(|| {
        if let Some(forced) = std::env::var("PRIME_DESKTOP_REDUCED_MOTION").ok().and_then(|v| parse_flag(&v)) {
            return forced;
        }
        !system_animations_on()
    })
}

fn parse_flag(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

#[cfg(windows)]
fn system_animations_on() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};
    let mut on: i32 = 1;
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL through the pointer we pass.
    let ok = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
    ok == 0 || on != 0
}

#[cfg(not(windows))]
fn system_animations_on() -> bool {
    true
}

/// An overlay fading and sliding in and out (the command palette, the `@` popover): 0 is hidden,
/// 1 is fully shown. Opens with Oxyn's `ease.out` over `dur.base`, closes with `ease.in` over
/// `dur.fast`, and reverses from wherever it is. Under reduced motion it jumps.
#[derive(Clone, Copy, Debug)]
pub struct Reveal {
    shown: bool,
    from: f32,
    started: Option<Instant>,
    reduced: bool,
}

pub const REVEAL_OPEN: Duration = oxyn_tokens::motion::dur::BASE;
pub const REVEAL_CLOSE: Duration = oxyn_tokens::motion::dur::FAST;

impl Reveal {
    pub fn new(reduced: bool) -> Self {
        Self {
            shown: false,
            from: 0.,
            started: None,
            reduced,
        }
    }

    pub fn shown(&self) -> bool {
        self.shown
    }

    pub fn set(&mut self, shown: bool, now: Instant) {
        if shown == self.shown {
            return;
        }
        self.from = self.value(now).0;
        self.shown = shown;
        self.started = (!self.reduced).then_some(now);
    }

    /// The eased value and whether it is still moving.
    pub fn value(&self, now: Instant) -> (f32, bool) {
        let target = if self.shown { 1. } else { 0. };
        let Some(started) = self.started else {
            return (target, false);
        };
        let duration = if self.shown { REVEAL_OPEN } else { REVEAL_CLOSE };
        let t = now.saturating_duration_since(started).as_secs_f32() / duration.as_secs_f32();
        if t >= 1. {
            return (target, false);
        }
        use oxyn_core::ease::Ease;
        let curve = if self.shown {
            oxyn_tokens::motion::ease::OUT
        } else {
            oxyn_tokens::motion::ease::IN
        };
        (self.from + (target - self.from) * curve.ease(t), true)
    }

    /// Hidden and at rest: the overlay can be dropped.
    pub fn gone(&self, now: Instant) -> bool {
        !self.shown && !self.value(now).1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reveal_eases_in_out_and_reverses() {
        let t0 = Instant::now();
        let mut r = Reveal::new(false);
        assert!(r.gone(t0));
        r.set(true, t0);
        let (mid, moving) = r.value(t0 + REVEAL_OPEN / 2);
        assert!(moving && mid > 0.5 && mid < 1., "ease-out is past halfway at half time: {mid}");
        assert_eq!(r.value(t0 + REVEAL_OPEN), (1., false));
        // Closing halfway through opening starts from where it is.
        let t1 = t0 + REVEAL_OPEN / 2;
        r.set(false, t1);
        let (start, _) = r.value(t1);
        assert!((start - mid).abs() < 1e-4);
        assert!(!r.gone(t1));
        assert!(r.gone(t1 + REVEAL_CLOSE));
    }

    #[test]
    fn reduced_motion_jumps() {
        let t0 = Instant::now();
        let mut r = Reveal::new(true);
        r.set(true, t0);
        assert_eq!(r.value(t0), (1., false));
        r.set(false, t0);
        assert!(r.gone(t0));
    }

    #[test]
    fn flag_values() {
        assert_eq!(parse_flag(" On "), Some(true));
        assert_eq!(parse_flag("0"), Some(false));
        assert_eq!(parse_flag("maybe"), None);
    }
}
