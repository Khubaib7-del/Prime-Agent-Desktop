//! App preferences that are not provider settings, in
//! `%LOCALAPPDATA%\Prime Agent Desktop\app.json`: the theme and the accent colour (Settings >
//! Appearance), and whether to check for updates automatically (Settings > General).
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
/// Prime's own monochrome (the kit's accent token in the Prime themes); the hues are the kit's accent
/// list (`prime_ui_core::kit::themefid::accents`), without its grey Graphite, which Mono replaces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    #[default]
    Mono,
    Blue,
    Violet,
    Green,
    Rose,
    Orange,
}

impl Accent {
    pub const ALL: [Accent; 6] = [Accent::Mono, Accent::Blue, Accent::Violet, Accent::Green, Accent::Rose, Accent::Orange];

    /// The kit's key for the hue (`mono` is the app's own).
    pub fn key(self) -> &'static str {
        match self {
            Accent::Mono => "mono",
            Accent::Blue => "blue",
            Accent::Violet => "violet",
            Accent::Green => "green",
            Accent::Rose => "rose",
            Accent::Orange => "orange",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Accent::Mono => "Mono",
            Accent::Blue => "Blue",
            Accent::Violet => "Violet",
            Accent::Green => "Green",
            Accent::Rose => "Rose",
            Accent::Orange => "Orange",
        }
    }

    /// The hue as 0xRRGGBB from the kit's accent list; `None` for `Mono` (the theme's own).
    pub fn hex(self) -> Option<u32> {
        if self == Accent::Mono {
            return None;
        }
        prime_ui_core::kit::themefid::accents()
            .into_iter()
            .find(|accent| accent.key == self.key())
            .and_then(|accent| u32::from_str_radix(accent.hex, 16).ok())
    }

    /// Whether text on the hue reads better dark (relative luminance above 0.35).
    pub fn dark_text(self) -> bool {
        self.hex().is_some_and(|hex| {
            let channel = |shift: u32| {
                let c = ((hex >> shift) & 0xff) as f32 / 255.;
                if c <= 0.039_28 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0) > 0.35
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Prefs {
    pub theme: ThemeChoice,
    pub accent: Accent,
    /// Settings > General > "Check for updates automatically" (src/update.rs). On by default.
    pub check_updates: bool,
    /// Settings > Appearance > "Reduce motion" (src/motion.rs). Off by default; Windows'
    /// "Show animations" being off reduces motion either way.
    pub reduce_motion: bool,
    /// Session key that was active when the app closed, restored at next launch.
    pub last_active_session: Option<String>,
    /// True when the user explicitly left the app on an untouched blank `New session`
    /// while other saved conversations exist, so relaunch preserves explicit New.
    pub prefer_new_on_launch: bool,
    /// Workspace directory of the last active session.
    pub last_workspace: Option<PathBuf>,
    /// Whether the left sidebar is open.
    pub sidebar_open: bool,
    /// Project folders currently collapsed in the sidebar.
    pub collapsed_projects: Vec<PathBuf>,
    /// Whether the sidebar's Archived section is expanded.
    pub archived_open: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::default(),
            accent: Accent::default(),
            check_updates: true,
            reduce_motion: false,
            last_active_session: None,
            prefer_new_on_launch: false,
            last_workspace: None,
            sidebar_open: true,
            collapsed_projects: Vec::new(),
            archived_open: false,
        }
    }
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
    fn accents_come_from_kit_and_mono_keeps_the_theme() {
        assert_eq!(Accent::default(), Accent::Mono);
        assert_eq!(Accent::Mono.hex(), None);
        let hues: std::collections::HashSet<u32> = Accent::ALL.iter().filter_map(|a| a.hex()).collect();
        assert_eq!(hues.len(), Accent::ALL.len() - 1, "every hue resolves in the kit's list");
        assert_eq!(Accent::Blue.hex(), Some(0x3b82f6));
        assert!(Accent::Green.dark_text() && !Accent::Blue.dark_text() && !Accent::Violet.dark_text());
    }

    #[test]
    fn prefs_round_trip() {
        let dir = std::env::temp_dir().join(format!("prime-prefs-{}", std::process::id()));
        let path = dir.join("app.json");
        let prefs = Prefs {
            theme: ThemeChoice::System,
            accent: Accent::Violet,
            check_updates: false,
            reduce_motion: true,
            last_active_session: Some("12345-99-0".into()),
            prefer_new_on_launch: true,
            last_workspace: Some(PathBuf::from(r"D:\repo")),
            sidebar_open: false,
            collapsed_projects: vec![PathBuf::from(r"D:\other")],
            archived_open: true,
        };
        prefs.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"system\"") && text.contains("\"violet\"") && text.contains("\"checkUpdates\": false"));
        assert!(
            text.contains("\"lastActiveSession\": \"12345-99-0\"")
                && text.contains("\"preferNewOnLaunch\": true")
                && text.contains("\"sidebarOpen\": false")
        );
        assert_eq!(Prefs::load_from(&path), Some(prefs));
        // An app.json from before the accent, update and UI layout settings still loads cleanly.
        fs::write(&path, r#"{"theme":"light"}"#).unwrap();
        assert_eq!(
            Prefs::load_from(&path),
            Some(Prefs { theme: ThemeChoice::Light, prefer_new_on_launch: false, ..Prefs::default() })
        );
        assert_eq!(Prefs::load_from(&dir.join("missing.json")), None);
        let _ = fs::remove_dir_all(dir);
    }
}
