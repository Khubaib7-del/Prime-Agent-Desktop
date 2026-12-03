//! Reduced motion: Windows' "Show animations in Windows" setting (`SPI_GETCLIENTAREAANIMATION`),
//! or `PRIME_DESKTOP_REDUCED_MOTION=1` to force it anywhere. Read once at startup.

use std::sync::OnceLock;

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

#[cfg(test)]
mod tests {
    #[test]
    fn flag_values() {
        assert_eq!(super::parse_flag(" On "), Some(true));
        assert_eq!(super::parse_flag("0"), Some(false));
        assert_eq!(super::parse_flag("maybe"), None);
    }
}
