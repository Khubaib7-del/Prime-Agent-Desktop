//! The attachment strip above the composer's text field: what each attached file is (an image
//! shows its picture, other files their kind's icon and a coloured type badge) and the links typed in the draft.
//!
//! Links are shown as they were typed, host first: the app does not fetch them (no title, no
//! picture), so the chip never claims more than the URL says. Prime Agent receives them as part
//! of the prompt text, as before.

use url::Url;

/// What kind of file an attachment is: its icon, its badge colour, and whether it shows a
/// picture. The app attaches pictures and UTF-8 text (src/workspace.rs); the other kinds are
/// recognised so a chip or a menu never shows a wrong icon for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Image,
    Pdf,
    /// Spreadsheets and tables: CSV, TSV, XLSX, ODS, Numbers.
    Sheet,
    /// Word processing: DOC, DOCX, ODT, RTF, Pages.
    Doc,
    Slides,
    Code,
    Archive,
    Audio,
    Video,
    /// Plain text and markdown.
    Text,
    Other,
}

impl FileKind {
    /// The Hugeicons glyph (assets/icons) drawn for the kind.
    pub fn glyph(self) -> &'static str {
        match self {
            FileKind::Image => "image",
            FileKind::Pdf => "file-pdf",
            FileKind::Sheet => "file-sheet",
            FileKind::Doc => "file-doc",
            FileKind::Slides => "file-slides",
            FileKind::Code => "code",
            FileKind::Archive => "file-archive",
            FileKind::Audio => "file-audio",
            FileKind::Video => "file-video",
            FileKind::Text => "file-text",
            FileKind::Other => "file",
        }
    }

    /// The badge colour (0xRRGGBB), one per kind; `None` keeps the neutral text colour.
    pub fn tint(self) -> Option<u32> {
        match self {
            FileKind::Image => Some(0x8B5CF6),
            FileKind::Pdf => Some(0xE5484D),
            FileKind::Sheet => Some(0x30A46C),
            FileKind::Doc => Some(0x3E7BFA),
            FileKind::Slides => Some(0xF76B15),
            FileKind::Code => Some(0x0EA5E9),
            FileKind::Archive => Some(0xB08A3E),
            FileKind::Audio => Some(0xD6409F),
            FileKind::Video => Some(0x6E56CF),
            FileKind::Text | FileKind::Other => None,
        }
    }
}

/// The colour a code file's badge takes for its language (by extension, lower case), when the
/// language has a well-known one; other code keeps [`FileKind::Code`]'s.
pub fn language_tint(ext: &str) -> Option<u32> {
    Some(match ext {
        "rs" => 0xDEA584,
        "py" => 0x3572A5,
        "ts" | "tsx" => 0x3178C6,
        "js" | "jsx" | "mjs" => 0xD4B830,
        "go" => 0x00ADD8,
        "c" | "h" => 0x8E9AAF,
        "cpp" | "hpp" | "cc" => 0xF34B7D,
        "cs" => 0x178600,
        "java" | "kt" => 0xB07219,
        "swift" => 0xF05138,
        "rb" => 0xCC342D,
        "php" => 0x777BB4,
        "sh" | "ps1" | "bat" => 0x89E051,
        "html" => 0xE34C26,
        "css" | "scss" => 0x663399,
        "json" | "toml" | "yaml" | "yml" => 0xCB8A2F,
        "sql" => 0xE38C00,
        "lua" => 0x5A6FD6,
        "zig" => 0xEC915C,
        _ => return None,
    })
}

/// The file's extension in lower case ("" for none, or for a dot file like `.gitignore`).
pub fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(stem, ext)| if stem.is_empty() { "" } else { ext })
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// The kind and the short badge (`RS`, `MD`, `PNG`) for a file name.
pub fn file_kind(name: &str) -> (FileKind, String) {
    let ext = extension(name);
    let kind = match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "heic" | "avif" => FileKind::Image,
        "pdf" => FileKind::Pdf,
        "csv" | "tsv" | "xls" | "xlsx" | "ods" | "numbers" => FileKind::Sheet,
        "doc" | "docx" | "odt" | "rtf" | "pages" => FileKind::Doc,
        "ppt" | "pptx" | "odp" | "key" => FileKind::Slides,
        "zip" | "tar" | "gz" | "tgz" | "7z" | "rar" | "xz" | "bz2" => FileKind::Archive,
        "mp3" | "wav" | "flac" | "m4a" | "ogg" | "aac" | "opus" => FileKind::Audio,
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v" => FileKind::Video,
        "rs" | "py" | "ts" | "tsx" | "js" | "jsx" | "mjs" | "go" | "c" | "h" | "cc" | "cpp" | "hpp" | "cs"
        | "java" | "kt" | "swift" | "rb" | "php" | "sh" | "ps1" | "bat" | "toml" | "json" | "yaml" | "yml"
        | "sql" | "html" | "css" | "scss" | "lua" | "zig" | "svg" | "xml" => FileKind::Code,
        "md" | "markdown" | "txt" | "rst" | "adoc" | "log" => FileKind::Text,
        "" => FileKind::Text,
        _ => FileKind::Other,
    };
    let badge = if ext.is_empty() {
        "TXT".to_owned()
    } else if ext.len() > 4 {
        if kind == FileKind::Other { "FILE".to_owned() } else { ext[..4].to_ascii_uppercase() }
    } else {
        ext.to_ascii_uppercase()
    };
    (kind, badge)
}

/// `name` shortened to at most `max` characters by cutting its middle (`q3-revenue-f…region.csv`),
/// keeping the start and the end, extension included, so similar names stay apart.
pub fn middle_truncate(name: &str, max: usize) -> String {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= max || max < 5 {
        return name.to_owned();
    }
    let keep = max - 1;
    let head = keep / 2;
    let tail = keep - head;
    let mut out: String = chars[..head].iter().collect();
    out.push('…');
    out.extend(&chars[chars.len() - tail..]);
    out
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
        assert_eq!(file_kind("data.parquet"), (FileKind::Other, "FILE".into()));
        assert_eq!(file_kind("report.PDF").0, FileKind::Pdf);
        assert_eq!(file_kind("q3.xlsx"), (FileKind::Sheet, "XLSX".into()));
        assert_eq!(file_kind("q3.csv").0, FileKind::Sheet);
        assert_eq!(file_kind("brief.docx").0, FileKind::Doc);
        assert_eq!(file_kind("deck.pptx").0, FileKind::Slides);
        assert_eq!(file_kind("src.zip").0, FileKind::Archive);
        assert_eq!(file_kind("memo.m4a").0, FileKind::Audio);
        assert_eq!(file_kind("demo.mp4").0, FileKind::Video);
        assert_eq!(file_kind("train.py").0, FileKind::Code);
        assert_eq!(file_kind("schema.markdown"), (FileKind::Text, "MARK".into()));
    }

    #[test]
    fn every_kind_has_an_icon_and_code_has_language_colours() {
        for kind in [
            FileKind::Image,
            FileKind::Pdf,
            FileKind::Sheet,
            FileKind::Doc,
            FileKind::Slides,
            FileKind::Code,
            FileKind::Archive,
            FileKind::Audio,
            FileKind::Video,
            FileKind::Text,
            FileKind::Other,
        ] {
            assert!(crate::assets::has_icon(kind.glyph()), "{kind:?}");
        }
        assert!(language_tint("rs").is_some() && language_tint("py") != language_tint("rs"));
        assert_eq!(language_tint("parquet"), None);
    }

    #[test]
    fn truncates_the_middle_keeping_the_extension() {
        assert_eq!(middle_truncate("main.rs", 24), "main.rs");
        let cut = middle_truncate("q3-revenue-forecast-by-region.csv", 20);
        assert_eq!(cut.chars().count(), 20);
        assert!(cut.starts_with("q3-revenu") && cut.ends_with("region.csv") && cut.contains('…'));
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
