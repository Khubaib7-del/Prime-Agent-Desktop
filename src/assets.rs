//! App assets: the Lucide outline icons and the Prime Agent mark (embedded), with Oxyn's brand
//! marks behind them so `brand/<id>.svg` keeps resolving for model logos.

use std::borrow::Cow;

use gpui::{AssetSource, Hsla, IntoElement, Result, SharedString, Styled, Svg, px, svg};
use oxyn_gpui::BrandAssets;

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        const ICONS: &[(&str, &[u8])] = &[
            $(($name, include_bytes!(concat!("../assets/icons/", $name, ".svg")))),*
        ];
    };
}

icons!(
    "arrow-down",
    "arrow-up",
    "arrow-up-right",
    "at-sign",
    "ban",
    "bell",
    "bot",
    "brain",
    "camera",
    "check",
    "chevron-down",
    "chevron-right",
    "circle-alert",
    "clock",
    "code",
    "copy",
    "cpu",
    "ellipsis",
    "external-link",
    "file",
    "file-text",
    "files",
    "folder",
    "folder-open",
    "folder-plus",
    "gauge",
    "git-compare",
    "git-fork",
    "globe",
    "history",
    "list-checks",
    "loader-circle",
    "maximize-2",
    "message-square",
    "mic",
    "moon",
    "move",
    "network",
    "panel-left",
    "panel-right",
    "paperclip",
    "pencil",
    "plug",
    "plus",
    "refresh-cw",
    "rotate-ccw",
    "search",
    "settings",
    "shield",
    "sparkles",
    "square",
    "square-pen",
    "sun",
    "terminal",
    "trash-2",
    "user",
    "wrench",
    "x",
);

const PRIME_MARK: &[u8] = include_bytes!("../assets/brand/prime-mark.svg");

/// Serves `icons/<name>.svg`, `brand/prime-mark.svg`, then Oxyn's brand marks.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == "brand/prime-mark.svg" {
            return Ok(Some(Cow::Borrowed(PRIME_MARK)));
        }
        if let Some(name) = path
            .strip_prefix("icons/")
            .and_then(|p| p.strip_suffix(".svg"))
        {
            return Ok(ICONS
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, bytes)| Cow::Borrowed(*bytes)));
        }
        BrandAssets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut all: Vec<SharedString> = ICONS
            .iter()
            .map(|(n, _)| SharedString::from(format!("icons/{n}.svg")))
            .filter(|p| p.starts_with(path))
            .collect();
        all.extend(BrandAssets.list(path)?);
        Ok(all)
    }
}

/// True when an icon of that name ships with the app.
pub fn has_icon(name: &str) -> bool {
    ICONS.iter().any(|(n, _)| *n == name)
}

/// An outline icon `size` px square in `color`.
pub fn icon(name: &'static str, size: f32, color: Hsla) -> Svg {
    debug_assert!(has_icon(name), "missing icon {name}");
    svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .size(px(size))
        .flex_none()
        .text_color(color)
}

/// The Prime Agent mark.
pub fn prime_mark(size: f32, color: Hsla) -> impl IntoElement {
    svg()
        .path("brand/prime-mark.svg")
        .size(px(size))
        .flex_none()
        .text_color(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_and_mark_resolve() {
        for (name, _) in ICONS {
            let bytes = Assets.load(&format!("icons/{name}.svg")).unwrap().unwrap();
            assert!(std::str::from_utf8(&bytes).unwrap().contains("<svg"));
        }
        assert!(Assets.load("brand/prime-mark.svg").unwrap().is_some());
        assert!(Assets.load("icons/does-not-exist.svg").unwrap().is_none());
    }
}
