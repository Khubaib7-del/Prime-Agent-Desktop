//! The full component set part of `brand.rs`: the items only Pro components use.
#![allow(unused_imports)]

use super::*;

/// The semantic hue of a generic object icon (folder, file, terminal…) for the theme, from
/// `prime_ui_core::icon_tone`.
pub fn tone_color(tone: prime_ui_core::icon_tone::IconTone, dark: bool) -> Hsla {
    rgb(u32::from_str_radix(tone.hex(dark), 16).unwrap_or(0)).into()
}
