//! Reduced motion: Windows' "Show animations in Windows" setting (`SPI_GETCLIENTAREAANIMATION`),
//! or `PRIME_DESKTOP_REDUCED_MOTION=1` to force it anywhere (both read once at startup), or the
//! app's own Settings > Appearance > Reduce motion switch.

use std::{
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

static USER_REDUCED: AtomicBool = AtomicBool::new(false);

/// True when animations should hold still.
pub fn reduced() -> bool {
    system_reduced() || USER_REDUCED.load(Ordering::Relaxed)
}

/// Windows (or the environment override) asks for reduced motion.
pub fn system_reduced() -> bool {
    static REDUCED: OnceLock<bool> = OnceLock::new();
    *REDUCED.get_or_init(|| {
        if let Some(forced) = std::env::var("PRIME_DESKTOP_REDUCED_MOTION").ok().and_then(|v| parse_flag(&v)) {
            return forced;
        }
        !system_animations_on()
    })
}

/// The app's own Reduce motion switch (app.json).
pub fn set_user_reduced(on: bool) {
    USER_REDUCED.store(on, Ordering::Relaxed);
}

pub fn user_reduced() -> bool {
    USER_REDUCED.load(Ordering::Relaxed)
}

/// How a [`Tween`] eases.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    /// The kit's `ease.out`.
    Out,
    /// Ease-out-back with a small overshoot: a thumb settling into its stop.
    Spring,
}

impl Curve {
    pub fn ease(self, t: f32) -> f32 {
        let t = t.clamp(0., 1.);
        match self {
            Curve::Out => {
                use prime_ui_core::ease::Ease;
                prime_ui_tokens::motion::ease::OUT.ease(t)
            }
            Curve::Spring => {
                let (c1, c3) = (0.9_f32, 1.9_f32);
                1. + c3 * (t - 1.).powi(3) + c1 * (t - 1.).powi(2)
            }
        }
    }
}

/// A rectangle (or any four numbers) moving from where it is to a new target: the gliding hover
/// highlight and the effort thumb. A retarget starts from the current (possibly mid-flight)
/// value, so a quick run of targets never jumps.
#[derive(Clone, Copy, Debug)]
pub struct Tween {
    from: [f32; 4],
    to: Option<[f32; 4]>,
    started: Option<Instant>,
    duration: Duration,
    curve: Curve,
}

impl Tween {
    pub const fn new(duration: Duration, curve: Curve) -> Self {
        Self { from: [0.; 4], to: None, started: None, duration, curve }
    }

    pub fn target(&self) -> Option<[f32; 4]> {
        self.to
    }

    /// Moves toward `to`; the first target (or `animate` false) is taken at once.
    pub fn retarget(&mut self, to: [f32; 4], now: Instant, animate: bool) {
        if self.to == Some(to) {
            return;
        }
        match self.to {
            Some(_) if animate => {
                self.from = self.value(now).0;
                self.started = Some(now);
            }
            _ => {
                self.from = to;
                self.started = None;
            }
        }
        self.to = Some(to);
    }

    /// Forgets the target: the next one is taken at once.
    pub fn reset(&mut self) {
        self.to = None;
        self.started = None;
    }

    /// The current value and whether it is still moving.
    pub fn value(&self, now: Instant) -> ([f32; 4], bool) {
        let Some(to) = self.to else { return (self.from, false) };
        let Some(started) = self.started else { return (to, false) };
        let t = now.saturating_duration_since(started).as_secs_f32() / self.duration.as_secs_f32().max(1e-6);
        if t >= 1. {
            return (to, false);
        }
        let k = self.curve.ease(t);
        let mut out = [0.; 4];
        for i in 0..4 {
            out[i] = self.from[i] + (to[i] - self.from[i]) * k;
        }
        (out, true)
    }
}

fn parse_flag(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// How long a composer menu's gooey opening takes.
pub const GOOEY: Duration = Duration::from_millis(280);
/// How long a composer menu's reverse close takes.
pub const GOOEY_CLOSE: Duration = Duration::from_millis(160);

/// One frame of the gooey opening, each part from 0 (a small round drop) to 1 (the open sheet);
/// width and height overshoot a little before they settle, the height trailing the width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Morph {
    pub width: f32,
    pub height: f32,
    /// Corner radius from round to the sheet's.
    pub shape: f32,
    /// The rows' opacity: they fade in once the sheet has mostly formed.
    pub content: f32,
}

impl Morph {
    pub const OPEN: Morph = Morph { width: 1., height: 1., shape: 1., content: 1. };
    pub const CLOSED: Morph = Morph { width: 0., height: 0., shape: 0., content: 0. };
}

/// The gooey opening `elapsed` after the menu opened (open at once under reduced motion).
pub fn gooey(elapsed: Duration, reduced: bool) -> Morph {
    if reduced || elapsed >= GOOEY {
        return Morph::OPEN;
    }
    let t = elapsed.as_secs_f32() / GOOEY.as_secs_f32();
    // Ease-out-back: a soft overshoot, like a drop settling.
    let back = |x: f32| {
        let (c1, c3) = (1.2_f32, 2.2_f32);
        1. + c3 * (x - 1.).powi(3) + c1 * (x - 1.).powi(2)
    };
    let out = |x: f32| 1. - (1. - x).powi(3);
    Morph {
        width: back((t / 0.75).min(1.)),
        height: back(((t - 0.15) / 0.85).clamp(0., 1.)),
        shape: out((t / 0.6).min(1.)),
        content: ((t - 0.55) / 0.45).clamp(0., 1.),
    }
}

/// Smooth reverse gooey exit `elapsed` after the menu closed.
pub fn gooey_close(elapsed: Duration, reduced: bool) -> Morph {
    if reduced || elapsed >= GOOEY_CLOSE {
        return Morph::CLOSED;
    }
    let t = (elapsed.as_secs_f32() / GOOEY_CLOSE.as_secs_f32()).clamp(0., 1.);
    let inv = 1. - t * t;
    Morph {
        width: (1. - (t * 0.92).powi(2)).max(0.08),
        height: (inv * 0.92 + 0.08).clamp(0., 1.),
        shape: inv,
        content: (1. - (t / 0.45).min(1.)).max(0.),
    }
}

/// `a` to `b` by `t` (not clamped, so an overshoot shows).
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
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
/// 1 is fully shown. Opens with the kit's `ease.out` over `dur.base`, closes with `ease.in` over
/// `dur.fast`, and reverses from wherever it is. Under reduced motion it jumps.
#[derive(Clone, Copy, Debug)]
pub struct Reveal {
    shown: bool,
    from: f32,
    started: Option<Instant>,
    reduced: bool,
    open: Duration,
    close: Duration,
}

pub const REVEAL_OPEN: Duration = prime_ui_tokens::motion::dur::BASE;
pub const REVEAL_CLOSE: Duration = prime_ui_tokens::motion::dur::FAST;

impl Reveal {
    pub fn new(reduced: bool) -> Self {
        Self {
            shown: false,
            from: 0.,
            started: None,
            reduced,
            open: REVEAL_OPEN,
            close: REVEAL_CLOSE,
        }
    }

    /// The same with its own opening and closing times (Settings: 200 ms in, 150 ms out).
    pub fn with_durations(reduced: bool, open: Duration, close: Duration) -> Self {
        Self { open, close, ..Self::new(reduced) }
    }

    pub fn shown(&self) -> bool {
        self.shown
    }

    pub fn set_reduced(&mut self, reduced: bool) {
        self.reduced = reduced;
        if reduced {
            self.started = None;
        }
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
        let duration = if self.shown { self.open } else { self.close };
        let t = now.saturating_duration_since(started).as_secs_f32() / duration.as_secs_f32();
        if t >= 1. {
            return (target, false);
        }
        use prime_ui_core::ease::Ease;
        let curve = if self.shown {
            prime_ui_tokens::motion::ease::OUT
        } else {
            prime_ui_tokens::motion::ease::IN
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
    fn tween_glides_from_where_it_is() {
        let t0 = Instant::now();
        let d = Duration::from_millis(140);
        let mut tw = Tween::new(d, Curve::Out);
        tw.retarget([0., 10., 100., 30.], t0, true);
        assert_eq!(tw.value(t0), ([0., 10., 100., 30.], false), "the first target is taken at once");
        tw.retarget([0., 50., 100., 30.], t0, true);
        let (mid, moving) = tw.value(t0 + d / 2);
        assert!(moving && mid[1] > 30. && mid[1] < 50.);
        // Retargeting mid-flight starts from the current value.
        let t1 = t0 + d / 2;
        tw.retarget([0., 90., 100., 30.], t1, true);
        assert!((tw.value(t1).0[1] - mid[1]).abs() < 1e-3);
        assert_eq!(tw.value(t1 + d).0[1], 90.);
        tw.retarget([0., 0., 100., 30.], t1, false);
        assert_eq!(tw.value(t1), ([0., 0., 100., 30.], false));
    }

    #[test]
    fn spring_overshoots_a_little_and_settles() {
        let peak = (0..=100).map(|i| Curve::Spring.ease(i as f32 / 100.)).fold(0., f32::max);
        assert!(peak > 1. && peak < 1.08, "{peak}");
        assert_eq!(Curve::Spring.ease(1.), 1.);
        assert_eq!(Curve::Spring.ease(0.), 0.);
    }

    #[test]
    fn user_switch_reduces_motion() {
        set_user_reduced(true);
        assert!(reduced() && user_reduced());
        set_user_reduced(false);
        assert!(!user_reduced());
    }

    #[test]
    fn flag_values() {
        assert_eq!(parse_flag(" On "), Some(true));
        assert_eq!(parse_flag("0"), Some(false));
        assert_eq!(parse_flag("maybe"), None);
    }

    #[test]
    fn gooey_opens_from_a_drop_and_settles_open() {
        let start = gooey(Duration::ZERO, false);
        assert_eq!((start.width, start.height, start.content), (0., 0., 0.));
        assert_eq!(gooey(GOOEY, false), Morph::OPEN);
        assert_eq!(gooey(Duration::ZERO, true), Morph::OPEN, "reduced motion opens at once");
        // The height trails the width, the rows wait for the sheet, and it overshoots a little.
        let early = gooey(GOOEY / 4, false);
        assert!(early.height < early.width && early.content == 0.);
        let peak = (1..28).map(|ms| gooey(Duration::from_millis(ms * 10), false).width).fold(0., f32::max);
        assert!(peak > 1. && peak < 1.12, "{peak}");
        assert_eq!(lerp(30., 300., 1.), 300.);
    }
}
