//! App assets: Hugeicons stroke-rounded icons (MIT), the Prime Agent butterfly, the working
//! pulse diamonds and the window chrome (caption glyphs, glass grain), all embedded, with the kit's
//! brand marks behind them so `brand/<id>.svg` keeps resolving for model logos. Third-party
//! colour logos (`brands/…`) are served by `crate::brands`.

use std::borrow::Cow;

use gpui::{AssetSource, Hsla, IntoElement, Result, SharedString, Styled, Svg, px, svg};
use prime_ui::BrandAssets;

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        const ICONS: &[(&str, &[u8])] = &[
            $(($name, include_bytes!(concat!("../assets/icons/", $name, ".svg")))),*
        ];
    };
}

icons!(
    "add-circle",
    "archive",
    "arrow-down",
    "arrow-left",
    "arrow-up",
    "arrow-up-right",
    "at-sign",
    "ban",
    "bell",
    "bot",
    "brain",
    "camera",
    "chart-ring",
    "check",
    "chevron-down",
    "chevron-left",
    "chevron-right",
    "circle-alert",
    "clock",
    "cloud-upload",
    "code",
    "command",
    "copy",
    "cpu",
    "crop",
    "download",
    "ellipsis",
    "external-link",
    "file",
    "file-archive",
    "file-audio",
    "file-doc",
    "file-pdf",
    "file-sheet",
    "file-slides",
    "file-text",
    "file-video",
    "files",
    "folder",
    "folder-open",
    "folder-plus",
    "gauge",
    "git-compare",
    "git-fork",
    "globe",
    "hard-drive",
    "history",
    "image",
    "layers",
    "link",
    "list-checks",
    "loader-circle",
    "lock",
    "maximize-2",
    "message-square",
    "message-unread",
    "mic",
    "minimize-2",
    "moon",
    "move",
    "network",
    "paint-board",
    "panel-left",
    "panel-right",
    "paperclip",
    "pause",
    "pencil",
    "pin",
    "pin-off",
    "play",
    "plug",
    "plus",
    "refresh-cw",
    "rotate-ccw",
    "search",
    "security-check",
    "settings",
    "shield",
    "shield-edit",
    "shield-lock",
    "shield-question",
    "shield-zap",
    "sparkles",
    "square",
    "square-pen",
    "sun",
    "terminal",
    "trash-2",
    "unarchive",
    "undo",
    "user",
    "wrench",
    "x",
);

const BRAND: &[(&str, &[u8])] = &[
    ("brand/prime-mark.svg", include_bytes!("../assets/brand/prime-mark.svg")),
    ("brand/prime-mark-fore.svg", include_bytes!("../assets/brand/prime-mark-fore.svg")),
    ("brand/prime-mark-hind.svg", include_bytes!("../assets/brand/prime-mark-hind.svg")),
    ("brand/diamond.svg", include_bytes!("../assets/brand/diamond.svg")),
    ("brand/diamond-outline.svg", include_bytes!("../assets/brand/diamond-outline.svg")),
    ("brand/diamond-dot.svg", include_bytes!("../assets/brand/diamond-dot.svg")),
    // Window chrome: the caption glyphs and the glass grain tile (src/caption.rs, src/glass.rs).
    ("chrome/caption-minimize.svg", include_bytes!("../assets/chrome/caption-minimize.svg")),
    ("chrome/caption-maximize.svg", include_bytes!("../assets/chrome/caption-maximize.svg")),
    ("chrome/caption-restore.svg", include_bytes!("../assets/chrome/caption-restore.svg")),
    ("chrome/caption-close.svg", include_bytes!("../assets/chrome/caption-close.svg")),
    ("chrome/glass-noise.svg", include_bytes!("../assets/chrome/glass-noise.svg")),
];

/// The butterfly's width over its height (the cropped mark's viewBox, 178 x 114).
pub const MARK_ASPECT: f32 = 178. / 114.;

/// Serves `icons/<name>.svg`, the app's `brand/*.svg`, then the kit's brand marks.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = BRAND.iter().find(|(p, _)| *p == path) {
            return Ok(Some(Cow::Borrowed(*bytes)));
        }
        if path.starts_with("brands/") {
            return Ok(crate::brands::load(path));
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
        all.extend(BRAND.iter().map(|(p, _)| SharedString::from(*p)).filter(|p| p.starts_with(path)));
        all.extend(crate::brands::paths().map(SharedString::from).filter(|p| p.starts_with(path)));
        all.extend(BrandAssets.list(path)?);
        Ok(all)
    }
}

/// True when an icon of that name ships with the app.
pub fn has_icon(name: &str) -> bool {
    ICONS.iter().any(|(n, _)| *n == name)
}

/// An outline icon `size` px square in `color`.
pub fn icon(name: impl AsRef<str>, size: f32, color: Hsla) -> Svg {
    let name = name.as_ref();
    debug_assert!(has_icon(name), "missing icon {name}");
    svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .size(px(size))
        .flex_none()
        .text_color(color)
}

/// The Prime Agent butterfly, `height` px tall (it is wider than tall).
pub fn prime_mark(height: f32, color: Hsla) -> impl IntoElement {
    svg()
        .path("brand/prime-mark.svg")
        .w(px(height * MARK_ASPECT))
        .h(px(height))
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
        for (path, _) in BRAND {
            let bytes = Assets.load(path).unwrap().unwrap();
            assert!(std::str::from_utf8(&bytes).unwrap().contains("currentColor"));
        }
        assert!(Assets.load("icons/does-not-exist.svg").unwrap().is_none());
    }
}
