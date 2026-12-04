//! Third-party brand logos, in their owners' official colours (assets/brands/README.md lists
//! each file, where it came from and the trademark note).
//!
//! Standing rule for this app: wherever a third-party brand appears (model providers, services,
//! MCP servers, plugins, IDEs) it is drawn with the brand's original full-colour logo, never a
//! monogram or a tinted glyph. Brands whose official mark is single-colour (OpenAI, Anthropic,
//! GitHub, MCP, Prime Intellect) ship their official dark-on-light and light-on-dark variants
//! and the theme picks one, so the mark stays legible on both.
//!
//! Colour logos are drawn with `img()`, which rasterises an SVG at its intrinsic size times two.
//! Every file is a square viewBox declared 32 x 32; the asset source rewrites that size to the
//! size the logo is drawn at (`brands/<file>.svg@<px>`), so the raster is exactly 2x the drawn
//! size at every call site (crisp at 200 % scaling, a clean 2:1 downsample at 100 %). Only the
//! neutral "custom endpoint" glyph is monochrome, and it is tinted like the app's own icons.

use std::borrow::Cow;

use gpui::{AnyElement, Hsla, IntoElement, SharedString, Styled, img, px, svg};

use crate::{providers, theme::Palette};

/// How a brand's files are laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Art {
    /// One full-colour file that reads on dark and light: `brands/<id>.svg`.
    Colour,
    /// Official single-colour mark in two official variants:
    /// `brands/<id>-on-dark.svg` (light mark) and `brands/<id>-on-light.svg` (dark mark).
    Themed,
    /// A neutral app glyph, tinted with the text colour (not a brand).
    Glyph,
}

/// One brand the app can draw.
#[derive(Debug)]
pub struct Brand {
    pub id: &'static str,
    /// The brand's name (README, tests).
    #[allow(dead_code)]
    pub name: &'static str,
    pub art: Art,
}

pub const SUBQ: &str = "subq";
pub const PRIME_INTELLECT: &str = "prime-intellect";
pub const OPENAI: &str = "openai";
pub const ANTHROPIC: &str = "anthropic";
pub const OPENROUTER: &str = "openrouter";
pub const CUSTOM_ENDPOINT: &str = "custom-endpoint";
pub const VSCODE: &str = "vscode";
pub const GITHUB: &str = "github";
pub const MCP: &str = "mcp";

pub static BRANDS: &[Brand] = &[
    Brand { id: SUBQ, name: "SubQ (Subquadratic)", art: Art::Colour },
    Brand { id: PRIME_INTELLECT, name: "Prime Intellect", art: Art::Themed },
    Brand { id: OPENAI, name: "OpenAI", art: Art::Themed },
    Brand { id: ANTHROPIC, name: "Anthropic", art: Art::Themed },
    Brand { id: OPENROUTER, name: "OpenRouter", art: Art::Themed },
    Brand { id: CUSTOM_ENDPOINT, name: "Custom OpenAI-compatible endpoint", art: Art::Glyph },
    Brand { id: VSCODE, name: "Visual Studio Code", art: Art::Colour },
    Brand { id: GITHUB, name: "GitHub", art: Art::Themed },
    Brand { id: MCP, name: "Model Context Protocol", art: Art::Themed },
];

macro_rules! files {
    ($($name:literal),* $(,)?) => {
        const FILES: &[(&str, &[u8])] = &[
            $((concat!("brands/", $name, ".svg"), include_bytes!(concat!("../assets/brands/", $name, ".svg")))),*
        ];
    };
}

files!(
    "subq",
    "prime-intellect-on-dark",
    "prime-intellect-on-light",
    "openai-on-dark",
    "openai-on-light",
    "anthropic-on-dark",
    "anthropic-on-light",
    "openrouter-on-dark",
    "openrouter-on-light",
    "custom-endpoint",
    "vscode",
    "github-on-dark",
    "github-on-light",
    "mcp-on-dark",
    "mcp-on-light",
);

/// The declared size every colour file carries on its root element.
const DECLARED: &str = r#"width="32" height="32""#;

pub fn brand(id: &str) -> Option<&'static Brand> {
    BRANDS.iter().find(|brand| brand.id == id)
}

/// The asset path of a brand's file for the current theme.
pub fn file(id: &str, dark: bool) -> Option<String> {
    let brand = brand(id)?;
    Some(match brand.art {
        Art::Colour | Art::Glyph => format!("brands/{}.svg", brand.id),
        Art::Themed if dark => format!("brands/{}-on-dark.svg", brand.id),
        Art::Themed => format!("brands/{}-on-light.svg", brand.id),
    })
}

/// Serves `brands/<file>.svg`, and `brands/<file>.svg@<px>` with the root size set to `<px>`.
pub fn load(path: &str) -> Option<Cow<'static, [u8]>> {
    let (file, size) = match path.rsplit_once('@') {
        Some((file, size)) => (file, Some(size.parse::<u32>().ok().filter(|px| (1..=1024).contains(px))?)),
        None => (path, None),
    };
    let (_, bytes) = FILES.iter().find(|(p, _)| *p == file)?;
    match size {
        None => Some(Cow::Borrowed(*bytes)),
        Some(px) => {
            let text = std::str::from_utf8(bytes).ok()?;
            Some(Cow::Owned(
                text.replacen(DECLARED, &format!(r#"width="{px}" height="{px}""#), 1).into_bytes(),
            ))
        }
    }
}

/// Every brand asset path, for `AssetSource::list`.
pub fn paths() -> impl Iterator<Item = &'static str> {
    FILES.iter().map(|(p, _)| *p)
}

/// A brand's logo, `size` px square. `None` for an unknown id.
pub fn logo(id: &str, size: f32, p: Palette) -> Option<AnyElement> {
    let brand = brand(id)?;
    let path = file(id, p.dark)?;
    Some(match brand.art {
        Art::Glyph => glyph(path, size, p.fg),
        Art::Colour | Art::Themed => {
            let px_size = size.round().max(1.) as u32;
            img(SharedString::from(format!("{path}@{px_size}")))
                .size(px(size))
                .flex_none()
                .into_any_element()
        }
    })
}

fn glyph(path: String, size: f32, color: Hsla) -> AnyElement {
    svg().path(SharedString::from(path)).size(px(size)).flex_none().text_color(color).into_any_element()
}

fn normalise(s: &str) -> String {
    s.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

/// The brand behind a provider label as Prime Agent shows it in a model name
/// (`"subq-savant-latest (SubQ)"` → `"SubQ"`), or a provider id.
pub fn for_provider(label: &str) -> Option<&'static str> {
    let key = normalise(label);
    if key.is_empty() {
        return None;
    }
    if let Some(spec) = providers::PROVIDERS
        .iter()
        .find(|spec| normalise(spec.id) == key || normalise(spec.name) == key)
    {
        return Some(spec.logo);
    }
    // Prime Agent's own spellings ("Prime Intellect", "pinference", "Claude", …).
    [
        ("subq", SUBQ),
        ("subquadratic", SUBQ),
        ("openrouter", OPENROUTER),
        ("anthropic", ANTHROPIC),
        ("claude", ANTHROPIC),
        ("pinference", PRIME_INTELLECT),
        ("prime", PRIME_INTELLECT),
        ("openaicompatible", CUSTOM_ENDPOINT),
        ("openai", OPENAI),
    ]
    .into_iter()
    .find(|(needle, _)| key.contains(needle))
    .map(|(_, id)| id)
}

/// The brand that makes a model, from its name, for the brands this app ships.
pub fn for_model(model: &str) -> Option<&'static str> {
    // OpenRouter-style ids carry the maker first ("anthropic/claude-sonnet-4.5").
    let key = model.trim().to_ascii_lowercase();
    let key = key.rsplit('/').next().unwrap_or_default();
    const MAKERS: &[(&str, &str)] = &[
        ("subq", SUBQ),
        ("claude", ANTHROPIC),
        ("gpt", OPENAI),
        ("chatgpt", OPENAI),
        ("codex", OPENAI),
        ("o1", OPENAI),
        ("o3", OPENAI),
        ("o4", OPENAI),
        ("intellect", PRIME_INTELLECT),
    ];
    MAKERS.iter().find(|(prefix, _)| key.starts_with(prefix)).map(|(_, id)| *id)
}

/// A provider's logo by its label (model menu group headers).
pub fn provider_logo(label: &str, size: f32, p: Palette) -> Option<AnyElement> {
    logo(for_provider(label)?, size, p)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Through the app's asset source, the way GPUI asks for it.
    fn via_assets(path: &str) -> Option<Cow<'static, [u8]>> {
        use gpui::AssetSource as _;
        crate::assets::Assets.load(path).unwrap()
    }

    fn parse(bytes: &[u8]) -> usvg::Tree {
        usvg::Tree::from_data(bytes, &usvg::Options::default()).expect("svg parses")
    }

    #[test]
    fn every_brand_has_files_for_both_themes_that_load() {
        for brand in BRANDS {
            for dark in [true, false] {
                let path = file(brand.id, dark).unwrap();
                let bytes = via_assets(&path).unwrap_or_else(|| panic!("{path} missing"));
                let text = std::str::from_utf8(&bytes).unwrap();
                // resvg in GPUI has no filter support; keep the files plain.
                for banned in ["<filter", "<style", "class=", "<image", "<text", "<script"] {
                    assert!(!text.contains(banned), "{path} contains {banned}");
                }
                let tree = parse(&bytes);
                assert!(tree.root().has_children(), "{path} draws nothing");
                let size = tree.size();
                assert!(size.width() > 0. && (size.width() - size.height()).abs() < 0.01, "{path} not square");
                match brand.art {
                    Art::Glyph => assert!(text.contains("currentColor"), "{path} glyph must tint"),
                    Art::Colour | Art::Themed => {
                        assert!(text.contains(DECLARED), "{path} must declare {DECLARED}");
                        assert!(!text.contains("currentColor"), "{path} must keep its own colours");
                        let sized = via_assets(&format!("{path}@20")).unwrap();
                        let tree = parse(&sized);
                        assert_eq!(tree.size().width(), 20.);
                        assert_eq!(tree.size().height(), 20.);
                    }
                }
            }
        }
    }

    #[test]
    fn every_provider_has_a_brand_asset() {
        for spec in providers::PROVIDERS {
            let brand = brand(spec.logo).unwrap_or_else(|| panic!("{} has no brand", spec.id));
            assert!(file(brand.id, true).is_some() && file(brand.id, false).is_some());
            assert_eq!(for_provider(spec.name), Some(spec.logo), "{}", spec.name);
            assert_eq!(for_provider(spec.id), Some(spec.logo), "{}", spec.id);
        }
    }

    #[test]
    fn every_file_belongs_to_a_brand() {
        for path in paths() {
            assert!(
                BRANDS.iter().any(|b| file(b.id, true).as_deref() == Some(path) || file(b.id, false).as_deref() == Some(path)),
                "{path} is not used"
            );
        }
    }

    #[test]
    fn provider_labels_and_models_resolve() {
        assert_eq!(for_provider("SubQ"), Some(SUBQ));
        assert_eq!(for_provider("Prime Intellect"), Some(PRIME_INTELLECT));
        assert_eq!(for_provider("Prime Inference"), Some(PRIME_INTELLECT));
        assert_eq!(for_provider("openai"), Some(OPENAI));
        assert_eq!(for_provider("openai-compatible"), Some(CUSTOM_ENDPOINT));
        assert_eq!(for_provider("Anthropic"), Some(ANTHROPIC));
        assert_eq!(for_provider("OpenRouter"), Some(OPENROUTER));
        assert_eq!(for_provider("mistral"), None);
        assert_eq!(for_model("claude-sonnet-4-5"), Some(ANTHROPIC));
        assert_eq!(for_model("gpt-5"), Some(OPENAI));
        assert_eq!(for_model("subq-savant-latest"), Some(SUBQ));
        assert_eq!(for_model("gemini-2.5-pro"), None);
        assert_eq!(for_model("anthropic/claude-sonnet-4.5"), Some(ANTHROPIC));
        assert!(load("brands/openai-on-dark.svg@0").is_none());
        assert!(load("brands/openai-on-dark.svg@x").is_none());
        assert!(load("brands/nope.svg").is_none());
    }
}
