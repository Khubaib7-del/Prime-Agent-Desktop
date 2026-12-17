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

/// Visual pasted attachment cards created when pasting structured tables or large blocks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PastedTable {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub raw: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PastedItem {
    Table(PastedTable),
    LargeText {
        line_count: usize,
        char_count: usize,
        preview: String,
        raw: String,
    },
}

/// Parses either a GFM pipe table or a uniform multi-column TSV snippet (`>= 2` rows x `>= 2` cols).
pub fn parse_table(text: &str) -> Option<PastedTable> {
    let raw_lines: Vec<&str> = text
        .lines()
        .map(|l| l.trim_end_matches(['\r', '\n']))
        .filter(|l| !l.trim().is_empty())
        .collect();
    if raw_lines.len() < 2 {
        return None;
    }

    // 1. Try GFM pipe table (`| a | b |` + `|---|---|`).
    if raw_lines[0].contains('|') && raw_lines[1].contains('|') {
        let split_pipe = |line: &str| -> Vec<String> {
            let trimmed = line.trim();
            let inner = trimmed.strip_prefix('|').unwrap_or(trimmed);
            let inner = inner.strip_suffix('|').unwrap_or(inner);
            inner.split('|').map(|c| c.trim().to_owned()).collect()
        };
        let headers = split_pipe(raw_lines[0]);
        let sep = split_pipe(raw_lines[1]);
        let is_sep = sep.len() == headers.len()
            && headers.len() >= 2
            && sep.iter().all(|c| {
                !c.is_empty()
                    && c.contains('-')
                    && c.chars().all(|ch| matches!(ch, '-' | ':' | ' '))
            });
        if is_sep {
            let mut rows = Vec::new();
            for line in &raw_lines[2..] {
                if !line.contains('|') {
                    return None;
                }
                let mut cells = split_pipe(line);
                cells.resize(headers.len(), String::new());
                rows.push(cells);
            }
            return Some(PastedTable {
                headers,
                rows,
                raw: text.to_owned(),
            });
        }
    }

    // 2. Try TSV (Excel / Sheets / HTML-copied tables). Preserve trailing empty `\t` columns!
    if raw_lines.iter().all(|l| l.contains('\t')) {
        let parsed: Vec<Vec<String>> = raw_lines
            .iter()
            .map(|l| l.split('\t').map(|c| c.trim().to_owned()).collect())
            .collect();
        let cols = parsed[0].len();
        if cols >= 2
            && parsed.iter().all(|r| r.len() == cols)
            && !parsed[0].iter().all(|h| h.is_empty())
        {
            let headers = parsed[0].clone();
            let rows = parsed[1..].to_vec();
            return Some(PastedTable {
                headers,
                rows,
                raw: text.to_owned(),
            });
        }
    }

    None
}

/// Extracts any embedded GFM pipe tables or contiguous TSV blocks from mixed prose+table clipboard
/// text, returning `(remaining_prose, tables)` when at least one valid table is found.
pub fn extract_paste_tables(text: &str) -> Option<(String, Vec<PastedTable>)> {
    if let Some(whole) = parse_table(text) {
        return Some((String::new(), vec![whole]));
    }
    let lines: Vec<&str> = text
        .lines()
        .map(|l| l.trim_end_matches(['\r', '\n']))
        .collect();
    let mut prose_lines: Vec<&str> = Vec::new();
    let mut tables: Vec<PastedTable> = Vec::new();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        // Check contiguous GFM pipe table starting at `i`.
        if line.contains('|') && i + 1 < lines.len() && lines[i + 1].contains('|') {
            let mut end = i + 2;
            while end < lines.len() && lines[end].contains('|') && !lines[end].trim().is_empty() {
                end += 1;
            }
            let slice = lines[i..end].join("\n");
            if let Some(tbl) = parse_table(&slice) {
                tables.push(tbl);
                i = end;
                continue;
            }
        }
        // Check contiguous TSV block starting at `i` (tolerating 1 blank line after header row).
        if line.contains('\t') {
            let mut end = i + 1;
            while end < lines.len() {
                if lines[end].contains('\t') {
                    end += 1;
                } else if lines[end].trim().is_empty()
                    && end == i + 1
                    && end + 1 < lines.len()
                    && lines[end + 1].contains('\t')
                {
                    end += 1;
                } else {
                    break;
                }
            }
            let slice = lines[i..end].join("\n");
            if let Some(tbl) = parse_table(&slice) {
                tables.push(tbl);
                i = end;
                continue;
            }
        }
        prose_lines.push(line);
        i += 1;
    }

    if tables.is_empty() {
        return None;
    }
    let trimmed_prose = prose_lines
        .join("\n")
        .trim_matches(['\r', '\n', ' '])
        .to_owned();
    Some((trimmed_prose, tables))
}

/// Formats a [`PastedTable`] as clean Markdown for wire prompts or inline editing.
pub fn format_markdown_table(table: &PastedTable) -> String {
    let esc = |s: &str| -> String { s.replace('\r', "").replace('\n', " ").replace('|', "\\|") };
    let mut out = String::new();
    out.push_str("| ");
    out.push_str(
        &table
            .headers
            .iter()
            .map(|h| esc(h))
            .collect::<Vec<_>>()
            .join(" | "),
    );
    out.push_str(" |\n| ");
    out.push_str(&vec!["---"; table.headers.len()].join(" | "));
    out.push_str(" |");
    for row in &table.rows {
        out.push_str("\n| ");
        let mut cells: Vec<String> = row.iter().take(table.headers.len()).map(|c| esc(c)).collect();
        cells.resize(table.headers.len(), String::new());
        out.push_str(&cells.join(" | "));
        out.push_str(" |");
    }
    out
}

/// Classifies large multiline (`>= 12` lines) or long (`>= 1500` chars) clipboard text as a chip.
pub fn classify_large_paste(text: &str) -> Option<PastedItem> {
    let line_count = text.lines().count().max(1);
    let char_count = text.chars().count();
    if line_count < 12 && char_count < 1500 {
        return None;
    }
    let first = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("Pasted text");
    let preview: String = if first.chars().count() > 56 {
        let mut s: String = first.chars().take(55).collect();
        s.push('…');
        s
    } else {
        first.to_owned()
    };
    Some(PastedItem::LargeText {
        line_count,
        char_count,
        preview,
        raw: text.to_owned(),
    })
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

    #[test]
    fn parses_tsv_and_gfm_tables_and_large_pastes() {
        let tsv = "Name\tRole\tScore\nAlice\tEng\t98\nBob\tDesign\t95";
        let tbl = parse_table(tsv).expect("TSV must parse");
        assert_eq!(tbl.headers, vec!["Name", "Role", "Score"]);
        assert_eq!(tbl.rows.len(), 2);
        let md = format_markdown_table(&tbl);
        assert!(md.contains("| Name | Role | Score |\n| --- | --- | --- |\n| Alice | Eng | 98 |"));

        let gfm = parse_table(&md).expect("GFM must parse");
        assert_eq!(gfm.headers, tbl.headers);
        assert_eq!(gfm.rows, tbl.rows);

        assert!(parse_table("just one line\twith tab").is_none());
        assert!(parse_table("plain paragraph text").is_none());

        let short = "1\n2\n3";
        assert!(classify_large_paste(short).is_none());
        let long_lines = (0..12).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
        let Some(PastedItem::LargeText { line_count, .. }) = classify_large_paste(&long_lines) else {
            panic!("expected large text item");
        };
        assert_eq!(line_count, 12);

        let mixed = "4. Recommended startup commands\nThese stay here.\nCommand\tBehaviour\t\nrecall\tOpen home\t\nrecall .\tOpen dir\t";
        let (prose, tables) = extract_paste_tables(mixed).expect("mixed prose + TSV must extract");
        assert!(prose.contains("Recommended startup commands"));
        assert_eq!(tables.len(), 1);
        assert_eq!(tables[0].headers, vec!["Command", "Behaviour", ""]);
        assert_eq!(tables[0].rows.len(), 2);
    }
}
