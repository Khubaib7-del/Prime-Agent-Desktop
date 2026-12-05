//! The attachment strip above the composer's text field: what each attached file is (an image
//! shows its picture, other files a type badge) and the links typed in the draft.
//!
//! Links are shown as they were typed, host first: the app does not fetch them (no title, no
//! picture), so the chip never claims more than the URL says. Prime Agent receives them as part
//! of the prompt text, as before.

use url::Url;

/// How an attachment chip is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Image,
    Code,
    Text,
}

/// The kind and the short badge (`RS`, `MD`, `PNG`) for a file name.
pub fn file_kind(name: &str) -> (FileKind, String) {
    let ext = name
        .rsplit_once('.')
        .map(|(stem, ext)| if stem.is_empty() { "" } else { ext })
        .unwrap_or_default()
        .to_ascii_lowercase();
    let kind = match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" => FileKind::Image,
        "rs" | "py" | "ts" | "tsx" | "js" | "jsx" | "go" | "c" | "h" | "cpp" | "hpp" | "cs" | "java" | "kt"
        | "swift" | "rb" | "php" | "sh" | "ps1" | "toml" | "json" | "yaml" | "yml" | "sql" | "html"
        | "css" | "lua" | "zig" => FileKind::Code,
        _ => FileKind::Text,
    };
    let badge = if ext.is_empty() || ext.len() > 4 { "TXT".to_owned() } else { ext.to_ascii_uppercase() };
    (kind, badge)
}

/// A link typed in the draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub url: String,
    /// `docs.subq.ai` (without `www.`).
    pub host: String,
    /// `/v1/models`, empty for the site root.
    pub path: String,
}

/// The http(s) links in `text`, each once, in order, at most `max`.
pub fn links(text: &str, max: usize) -> Vec<Link> {
    let mut found: Vec<Link> = Vec::new();
    for word in text.split(char::is_whitespace) {
        if found.len() >= max {
            break;
        }
        let word = word.trim_start_matches(['(', '<', '"', '\'', '[']);
        let lower = word.to_ascii_lowercase();
        if !(lower.starts_with("http://") || lower.starts_with("https://")) {
            continue;
        }
        let word = word.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', '>', '"', '\'', ']']);
        let Ok(url) = Url::parse(word) else { continue };
        let Some(host) = url.host_str().filter(|h| !h.is_empty()) else { continue };
        let host = host.strip_prefix("www.").unwrap_or(host).to_owned();
        let mut path = url.path().trim_end_matches('/').to_owned();
        if let Some(query) = url.query() {
            path.push('?');
            path.push_str(query);
        }
        let url = url.to_string();
        if !found.iter().any(|l| l.url == url) {
            found.push(Link { url, host, path });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_and_badges() {
        assert_eq!(file_kind("shot.PNG"), (FileKind::Image, "PNG".into()));
        assert_eq!(file_kind("main.rs"), (FileKind::Code, "RS".into()));
        assert_eq!(file_kind("notes.md"), (FileKind::Text, "MD".into()));
        assert_eq!(file_kind("LICENSE"), (FileKind::Text, "TXT".into()));
        assert_eq!(file_kind(".gitignore"), (FileKind::Text, "TXT".into()));
        assert_eq!(file_kind("data.parquet"), (FileKind::Text, "TXT".into()));
    }

    #[test]
    fn finds_links_once_without_trailing_punctuation() {
        let text = "Read https://docs.subq.ai/v1/models, then (https://www.openrouter.ai/) and \
                    https://docs.subq.ai/v1/models again; not ftp://x or example.com";
        let found = links(text, 4);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].host.as_str(), found[0].path.as_str()), ("docs.subq.ai", "/v1/models"));
        assert_eq!((found[1].host.as_str(), found[1].path.as_str()), ("openrouter.ai", ""));
        assert_eq!(found[1].url, "https://www.openrouter.ai/");
        assert!(links("http://a.com http://b.com http://c.com", 2).len() == 2);
        assert!(links("https://", 3).is_empty());
    }

    #[test]
    fn keeps_the_query() {
        assert_eq!(links("see https://x.dev/search?q=gpui", 3)[0].path, "/search?q=gpui");
    }
}
