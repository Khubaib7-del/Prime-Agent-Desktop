//! App preferences that are not provider settings, in
//! `%LOCALAPPDATA%\Prime Agent Desktop\app.json`: the theme and the accent colour (Settings >
//! Appearance).
//! `PRIME_DESKTOP_THEME=light|dark|system` overrides the saved choice for one run (CI
//! screenshots) without saving it.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    #[default]
    Dark,
    Light,
    /// Follows Windows' app mode (light or dark), live.
    System,
}

impl ThemeChoice {
    pub const ALL: [ThemeChoice; 3] = [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::System];

    pub fn label(self) -> &'static str {
        match self {
            ThemeChoice::Dark => "Dark",
            ThemeChoice::Light => "Light",
            ThemeChoice::System => "System",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "dark" => Some(ThemeChoice::Dark),
            "light" => Some(ThemeChoice::Light),
            "system" => Some(ThemeChoice::System),
            _ => None,
        }
    }

    /// Whether this choice draws dark when the system is (or is not) in dark mode.
    pub fn is_dark(self, system_dark: bool) -> bool {
        match self {
            ThemeChoice::Dark => true,
            ThemeChoice::Light => false,
            ThemeChoice::System => system_dark,
        }
    }
}

/// The accent colour: the send button, primary buttons and the selected marks. `Mono` is
/// Prime's own monochrome (Oxyn's accent token in the Prime themes); the rest are fixed hues that
/// read on both themes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    #[default]
    Mono,
    Blue,
    Violet,
    Green,
    Amber,
    Rose,
}

impl Accent {
    pub const ALL: [Accent; 6] = [Accent::Mono, Accent::Blue, Accent::Violet, Accent::Green, Accent::Amber, Accent::Rose];

    pub fn label(self) -> &'static str {
        match self {
            Accent::Mono => "Mono",
            Accent::Blue => "Blue",
            Accent::Violet => "Violet",
            Accent::Green => "Green",
            Accent::Amber => "Amber",
            Accent::Rose => "Rose",
        }
    }

    /// The hue as 0xRRGGBB and whether text on it is dark; `None` for `Mono` (the theme's own).
    pub fn rgb(self) -> Option<(u32, bool)> {
        match self {
            Accent::Mono => None,
            Accent::Blue => Some((0x3b82f6, false)),
            Accent::Violet => Some((0x8b5cf6, false)),
            Accent::Green => Some((0x16a34a, false)),
            Accent::Amber => Some((0xf59e0b, true)),
            Accent::Rose => Some((0xf43f5e, false)),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Prefs {
    pub theme: ThemeChoice,
    pub accent: Accent,
}

impl Prefs {
    pub fn path() -> io::Result<PathBuf> {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|dir| dir.join("Prime Agent Desktop").join("app.json"))
            .ok_or_else(|| io::Error::other("Windows local application data is unavailable."))
    }

    /// The saved preferences (defaults when there are none or the file is unreadable), with the
    /// `PRIME_DESKTOP_THEME` override applied.
    pub fn load() -> Self {
        let mut prefs = Self::path().ok().and_then(|path| Self::load_from(&path)).unwrap_or_default();
        if let Some(theme) = std::env::var("PRIME_DESKTOP_THEME").ok().and_then(|v| ThemeChoice::parse(&v)) {
            prefs.theme = theme;
        }
        prefs
    }

    pub fn load_from(path: &Path) -> Option<Self> {
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }

    pub fn save(&self) -> io::Result<()> {
        self.save_to(&Self::path()?)
    }

    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&temporary, serde_json::to_vec_pretty(self)?)?;
        fs::rename(temporary, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_choice_parses_and_resolves() {
        assert_eq!(ThemeChoice::parse(" Light "), Some(ThemeChoice::Light));
        assert_eq!(ThemeChoice::parse("system"), Some(ThemeChoice::System));
        assert_eq!(ThemeChoice::parse("blue"), None);
        assert!(ThemeChoice::System.is_dark(true) && !ThemeChoice::System.is_dark(false));
        assert!(ThemeChoice::Dark.is_dark(false) && !ThemeChoice::Light.is_dark(true));
        assert_eq!(ThemeChoice::default(), ThemeChoice::Dark);
    }

    #[test]
    fn accents_are_distinct_and_mono_keeps_the_theme() {
        assert_eq!(Accent::default(), Accent::Mono);
        assert_eq!(Accent::Mono.rgb(), None);
        let hues: std::collections::HashSet<u32> = Accent::ALL.iter().filter_map(|a| a.rgb()).map(|(c, _)| c).collect();
        assert_eq!(hues.len(), Accent::ALL.len() - 1);
        assert_eq!(Accent::Amber.rgb().map(|(_, dark_text)| dark_text), Some(true));
    }

    #[test]
    fn prefs_round_trip() {
        let dir = std::env::temp_dir().join(format!("prime-prefs-{}", std::process::id()));
        let path = dir.join("app.json");
        let prefs = Prefs { theme: ThemeChoice::System, accent: Accent::Violet };
        prefs.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"system\"") && text.contains("\"violet\""));
        assert_eq!(Prefs::load_from(&path), Some(prefs));
        // An app.json from before the accent setting still loads, on the default accent.
        fs::write(&path, r#"{"theme":"light"}"#).unwrap();
        assert_eq!(Prefs::load_from(&path), Some(Prefs { theme: ThemeChoice::Light, accent: Accent::Mono }));
        assert_eq!(Prefs::load_from(&dir.join("missing.json")), None);
        let _ = fs::remove_dir_all(dir);
    }
}
