//! How the empty-state butterfly flies: wing beats and the vertical motion they cause.
//!
//! Pure and deterministic (no clock, no GPUI): [`Flight::advance_ms`] feeds real elapsed time into
//! a fixed 4 ms step, so the motion is the same at 30, 60 or 144 Hz and for the same seed every
//! run; [`Flight::pose`] reads the result and [`place`] turns a pose into the scale / rotation /
//! translation GPUI's `svg().with_transformation(..)` takes.
//!
//! - **Wing beat.** Beats come in bursts of 2 or 3, each ~0.26 s (±12 %), then a glide of
//!   0.55 to 1.35 s with the wings nearly open and breathing slightly. In a beat the wings fold
//!   toward the body axis (horizontal scale down to 0.50 to 0.62, with a touch of vertical
//!   stretch for perspective) over the first 55 % — the upstroke — and snap open over the rest —
//!   the downstroke. The hindwing layer follows the forewing through a short low-pass, so it
//!   trails it a few hundredths of a second and folds a little less.
//! - **Vertical motion.** Semi-implicit Euler on `y` (px, down positive): gravity, air drag and a
//!   soft spring toward a hover point. Each downstroke adds an upward impulse to the velocity.
//!   The hover point sits [`SAG`] px below centre (where the butterfly settles if it stops
//!   beating); the average lift of the beats raises the mean back to centre. A tanh soft limit
//!   keeps the drawn offset within [`LIFT_LIMIT`] px however the beats line up.
//! - **Tilt** follows vertical velocity through a low-pass: nose up while rising, down while
//!   sinking, at most [`MAX_TILT`] rad. A slow two-sine sway of under 2 px adds life sideways.
//!
//! With reduced motion the caller uses [`Pose::REST`], which [`place`] maps to the identity.

/// Physics step, in microseconds (250 Hz).
pub const STEP_US: u64 = 4_000;
/// Longest frame gap fed into the simulation; longer gaps (a hidden or stalled window) are cut so
/// the butterfly never lurches when it comes back.
pub const MAX_GAP_MS: u64 = 100;

/// Downward acceleration, px/s².
pub const GRAVITY: f32 = 240.;
/// Air drag, 1/s (velocity lost per second, proportionally).
pub const DRAG: f32 = 2.6;
/// Spring toward the hover point, 1/s² (ω ≈ 5.8 rad/s, damping ratio ≈ 0.22).
pub const SPRING: f32 = 34.;
/// Upward velocity one downstroke adds, px/s (±15 % per beat).
pub const IMPULSE: f32 = 42.;
/// Mean beat length, s, and its jitter (fraction).
pub const BEAT: f32 = 0.26;
pub const BEAT_JITTER: f32 = 0.12;
/// Share of a beat spent on the upstroke (wings folding); the rest is the downstroke.
pub const UPSTROKE: f32 = 0.55;
/// Glide between bursts, s.
pub const GLIDE_MIN: f32 = 0.55;
pub const GLIDE_MAX: f32 = 1.35;
/// How far a beat folds the forewing (fraction of its width), per beat in this range.
pub const FOLD_MIN: f32 = 0.38;
pub const FOLD_MAX: f32 = 0.50;
/// The hindwing folds this share of the forewing's fold, lagging it by this time constant (s).
pub const HIND_SHARE: f32 = 0.8;
pub const HIND_LAG: f32 = 0.035;
/// Vertical stretch per unit of fold (the wing edge turning toward the viewer).
pub const PERSPECTIVE: f32 = 0.12;
/// Tilt per px/s of vertical speed, its limit, and its smoothing time constant (s).
pub const TILT_PER_SPEED: f32 = 0.0018;
pub const MAX_TILT: f32 = 0.10;
pub const TILT_LAG: f32 = 0.15;
/// The drawn vertical offset never exceeds this, px.
pub const LIFT_LIMIT: f32 = 14.;

/// Mean beats per second the scheduler produces (2.5 per burst; a burst plus its glide lasts
/// 2.5 × BEAT + the mean glide).
const BEAT_RATE: f32 = 2.5 / (2.5 * BEAT + (GLIDE_MIN + GLIDE_MAX) / 2.);
/// Where the spring would leave the butterfly with no beats: below centre by the mean lift the
/// beats give (rate × impulse / spring), so on average it hovers at centre.
pub const SAG: f32 = BEAT_RATE * IMPULSE / SPRING;

const TAU: f32 = std::f32::consts::TAU;

/// What the butterfly looks like at an instant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// Forewing layer's horizontal scale about the body axis (1 = fully open).
    pub fore: f32,
    /// Hindwing layer's horizontal scale.
    pub hind: f32,
    /// Vertical offset from the hover point, px, down positive.
    pub lift: f32,
    /// Rotation, radians, clockwise positive (GPUI's convention).
    pub tilt: f32,
    /// Horizontal offset, px.
    pub sway: f32,
}

impl Pose {
    /// Wings open, centred, level: the static mark.
    pub const REST: Pose = Pose { fore: 1., hind: 1., lift: 0., tilt: 0., sway: 0. };
}

/// SplitMix64: small, seedable, the same on every platform.
#[derive(Clone, Debug)]
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in [0, 1).
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Wings {
    /// Beating: `left` beats after this one remain in the burst.
    Beat { length: f32, fold: f32, left: u8, struck: bool },
    Glide { length: f32 },
}

/// The butterfly's state.
#[derive(Clone, Debug)]
pub struct Flight {
    rng: Rng,
    acc_us: u64,
    /// Time since the start, s (for the sway).
    t: f32,
    wings: Wings,
    /// Time into the current beat or glide, s.
    phase_t: f32,
    fore: f32,
    hind: f32,
    y: f32,
    vy: f32,
    tilt: f32,
    sway_phase: [f32; 2],
}

impl Flight {
    pub fn new(seed: u64) -> Self {
        let mut rng = Rng(seed);
        let sway_phase = [rng.range(0., TAU), rng.range(0., TAU)];
        Self {
            rng,
            acc_us: 0,
            t: 0.,
            // A short glide first, so the window opens on a still mark that then takes off.
            wings: Wings::Glide { length: 0.35 },
            phase_t: 0.,
            fore: 1.,
            hind: 1.,
            y: 0.,
            vy: 0.,
            tilt: 0.,
            sway_phase,
        }
    }

    /// Feeds `ms` of real time (capped at [`MAX_GAP_MS`]) into the fixed-step simulation.
    pub fn advance_ms(&mut self, ms: u64) {
        self.acc_us += ms.min(MAX_GAP_MS) * 1000;
        while self.acc_us >= STEP_US {
            self.acc_us -= STEP_US;
            self.step();
        }
    }

    fn next_burst(&mut self) -> Wings {
        let beats = if self.rng.unit() < 0.5 { 2 } else { 3 };
        self.beat(beats - 1)
    }

    fn beat(&mut self, left: u8) -> Wings {
        Wings::Beat {
            length: BEAT * self.rng.range(1. - BEAT_JITTER, 1. + BEAT_JITTER),
            fold: self.rng.range(FOLD_MIN, FOLD_MAX),
            left,
            struck: false,
        }
    }

    /// One fixed step.
    fn step(&mut self) {
        let dt = STEP_US as f32 / 1e6;
        self.t += dt;
        self.phase_t += dt;

        // Wings: where the beat or glide is, and whether a downstroke starts now.
        let mut kick = 0.;
        let target = match &mut self.wings {
            Wings::Beat { length, fold, struck, .. } => {
                let p = (self.phase_t / *length).min(1.);
                if p < UPSTROKE {
                    1. - *fold * smoothstep(p / UPSTROKE)
                } else {
                    if !*struck {
                        *struck = true;
                        kick = 1.;
                    }
                    1. - *fold * (1. - smoothstep((p - UPSTROKE) / (1. - UPSTROKE)))
                }
            }
            Wings::Glide { length } => {
                // A slow breath, starting and ending near fully open.
                let breath = 0.5 - 0.5 * (TAU * self.phase_t / *length).cos();
                1. - 0.04 * breath
            }
        };
        if kick > 0. {
            self.vy -= IMPULSE * self.rng.range(0.85, 1.15);
        }
        match self.wings {
            Wings::Beat { length, left, .. } if self.phase_t >= length => {
                self.phase_t -= length;
                self.wings = if left > 0 {
                    self.beat(left - 1)
                } else {
                    Wings::Glide { length: self.rng.range(GLIDE_MIN, GLIDE_MAX) }
                };
            }
            Wings::Glide { length } if self.phase_t >= length => {
                self.phase_t = 0.;
                self.wings = self.next_burst();
            }
            _ => {}
        }
        self.fore += (target - self.fore) * (dt / 0.012).min(1.);
        let hind_target = 1. - HIND_SHARE * (1. - self.fore);
        self.hind += (hind_target - self.hind) * (dt / HIND_LAG).min(1.);

        // Body: semi-implicit Euler (velocity first, then position with the new velocity).
        // The spring's rest length offsets gravity exactly at `SAG`.
        let accel = GRAVITY - SPRING * (self.y - (SAG - GRAVITY / SPRING)) - DRAG * self.vy;
        self.vy += accel * dt;
        self.y += self.vy * dt;

        let tilt_target = (self.vy * TILT_PER_SPEED).clamp(-MAX_TILT, MAX_TILT);
        self.tilt += (tilt_target - self.tilt) * (dt / TILT_LAG).min(1.);
    }

    /// The pose now.
    pub fn pose(&self) -> Pose {
        let [a, b] = self.sway_phase;
        Pose {
            fore: self.fore,
            hind: self.hind,
            lift: LIFT_LIMIT * (self.y / LIFT_LIMIT).tanh(),
            tilt: self.tilt,
            sway: 1.2 * (TAU * self.t / 3.1 + a).sin() + 0.6 * (TAU * self.t / 1.9 + b).sin(),
        }
    }

    /// Vertical offset before the soft limit, px (for tests).
    #[cfg(test)]
    fn raw_y(&self) -> f32 {
        self.y
    }
}

fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}

/// A layer's transformation in GPUI's terms: scale about the element's centre, then rotate, then
/// translate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub scale: (f32, f32),
    pub rotate: f32,
    pub translate: (f32, f32),
}

/// Where a layer goes for `pose`: folded to horizontal scale `fold` about the body axis at
/// `pivot` (px from the layer's centre, x right, y down), tilted about that same point, and moved
/// by the pose's sway and lift. GPUI maps a point `q` (relative to the centre) to
/// `translate + R·S·q`, so the pivot stays put when `translate = pivot − R·S·pivot`.
pub fn place(pose: Pose, fold: f32, pivot: (f32, f32)) -> Placement {
    let sx = fold;
    let sy = 1. + PERSPECTIVE * (1. - fold);
    let (sin, cos) = pose.tilt.sin_cos();
    let (px, py) = (pivot.0 * sx, pivot.1 * sy);
    let moved = (cos * px - sin * py, sin * px + cos * py);
    Placement {
        scale: (sx, sy),
        rotate: pose.tilt,
        translate: (pivot.0 - moved.0 + pose.sway, pivot.1 - moved.1 + pose.lift),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(seed: u64, seconds: u64) -> Vec<Pose> {
        let mut flight = Flight::new(seed);
        (0..seconds * 60)
            .map(|i| {
                // Uneven frames: 16 and 17 ms.
                flight.advance_ms(16 + (i % 3 == 0) as u64);
                flight.pose()
            })
            .collect()
    }

    #[test]
    fn stays_bounded_and_centred_over_a_long_flight() {
        for seed in [1, 7, 42, 0xDEAD_BEEF] {
            let mut flight = Flight::new(seed);
            let mut sum = 0.;
            let n = 250 * 600; // ten minutes of steps
            for _ in 0..n {
                flight.advance_ms(4);
                let pose = flight.pose();
                assert!(flight.raw_y().abs() < 30., "raw y {}", flight.raw_y());
                assert!(pose.lift.abs() <= LIFT_LIMIT);
                assert!(pose.tilt.abs() <= MAX_TILT + 1e-6);
                assert!(pose.sway.abs() <= 1.8 + 1e-6);
                assert!((1. - FOLD_MAX - 1e-3..=1.0001).contains(&pose.fore), "fore {}", pose.fore);
                assert!((1. - HIND_SHARE * FOLD_MAX - 1e-3..=1.0001).contains(&pose.hind), "hind {}", pose.hind);
                sum += flight.raw_y();
            }
            let mean = sum / n as f32;
            assert!(mean.abs() < 1.5, "seed {seed}: drifted to mean {mean}");
        }
    }

    #[test]
    fn actually_flies() {
        let poses = run(3, 20);
        let lo = poses.iter().map(|p| p.lift).fold(f32::MAX, f32::min);
        let hi = poses.iter().map(|p| p.lift).fold(f32::MIN, f32::max);
        assert!(hi - lo > 6., "bob of only {} px", hi - lo);
        let folded = poses.iter().map(|p| p.fore).fold(f32::MAX, f32::min);
        assert!(folded < 0.7, "wings never folded ({folded})");
    }

    #[test]
    fn same_seed_same_flight_at_any_frame_rate() {
        assert_eq!(run(9, 10), run(9, 10));
        let mut at_60 = Flight::new(5);
        let mut at_144 = Flight::new(5);
        let mut at_30 = Flight::new(5);
        // 12 s fed as 16 ms, 7 ms + 9 ms... different chunks, same total and same steps.
        for _ in 0..750 {
            at_60.advance_ms(16);
        }
        for i in 0..1500 {
            at_144.advance_ms(if i % 2 == 0 { 7 } else { 9 });
        }
        for _ in 0..375 {
            at_30.advance_ms(32);
        }
        assert_eq!(at_60.pose(), at_144.pose());
        assert_eq!(at_60.pose(), at_30.pose());
        assert_ne!(run(9, 10), run(10, 10));
    }

    /// `cargo test flight::tests::trace -- --ignored --nocapture` prints 6 s of poses at 60 Hz.
    #[test]
    #[ignore]
    fn trace() {
        for (i, p) in run(1, 6).iter().enumerate() {
            println!("{:5.3} fore {:.3} hind {:.3} lift {:6.2} tilt {:6.3} sway {:5.2}", i as f32 / 60., p.fore, p.hind, p.lift, p.tilt, p.sway);
        }
    }

    #[test]
    fn long_gaps_are_cut() {
        let mut a = Flight::new(2);
        let mut b = Flight::new(2);
        a.advance_ms(60_000);
        b.advance_ms(MAX_GAP_MS);
        assert_eq!(a.pose(), b.pose());
    }

    #[test]
    fn settles_after_impulses() {
        let mut flight = Flight::new(11);
        flight.advance_ms(MAX_GAP_MS);
        // Strike hard a few times, then stop beating (an endless glide) and let it settle.
        flight.vy -= 3. * IMPULSE;
        flight.wings = Wings::Glide { length: f32::INFINITY };
        flight.phase_t = 0.;
        for _ in 0..250 * 8 {
            flight.advance_ms(4);
        }
        assert!((flight.raw_y() - SAG).abs() < 0.3, "y {} vs rest {SAG}", flight.raw_y());
        assert!(flight.vy.abs() < 1.);
        assert!(flight.pose().tilt.abs() < 0.005);
    }

    #[test]
    fn rest_pose_is_the_identity() {
        for pivot in [(0., 0.), (-12.5, 4.), (30., -7.)] {
            let placed = place(Pose::REST, 1., pivot);
            assert_eq!(placed.scale, (1., 1.));
            assert_eq!(placed.rotate, 0.);
            assert!(placed.translate.0.abs() < 1e-6 && placed.translate.1.abs() < 1e-6);
        }
    }

    #[test]
    fn the_body_axis_stays_put_while_the_wings_fold() {
        let pose = Pose { fore: 0.55, hind: 0.6, lift: 3., tilt: 0.07, sway: -1. };
        let pivot = (-9., 4.);
        let placed = place(pose, pose.fore, pivot);
        let (sin, cos) = placed.rotate.sin_cos();
        let (x, y) = (pivot.0 * placed.scale.0, pivot.1 * placed.scale.1);
        let mapped = (placed.translate.0 + cos * x - sin * y, placed.translate.1 + sin * x + cos * y);
        assert!((mapped.0 - (pivot.0 + pose.sway)).abs() < 1e-4);
        assert!((mapped.1 - (pivot.1 + pose.lift)).abs() < 1e-4);
    }
}
