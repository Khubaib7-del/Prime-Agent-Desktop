//! Zero-dependency single-pass syntax and log line highlighter backed by `SyntaxColors`.
//!
//! Produces one `StyledText` per line (with strictly non-overlapping UTF-8 byte ranges) so GPUI
//! renders colored shell commands, Python/Rust/JS/TS/JSON/TOML/SQL code blocks, file previews,
//! and ANSI-stripped tool output without extra per-token DOM elements.

use std::ops::Range;

use gpui::{HighlightStyle, Hsla, StyledText};

use crate::theme::SyntaxColors;

/// Strips ANSI CSI (`\x1b[...`) and OSC (`\x1b]...\x07`/`\x1b\\`) escape sequences from a line.
pub fn strip_ansi(line: &str) -> String {
    if !line.as_bytes().contains(&0x1b) {
        return line.to_owned();
    }
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1b {
            i += 1;
            if i < bytes.len() && bytes[i] == b'[' {
                i += 1;
                while i < bytes.len() && !(0x40..=0x7e).contains(&bytes[i]) {
                    i += 1;
                }
                if i < bytes.len() {
                    i += 1;
                }
            } else if i < bytes.len() && bytes[i] == b']' {
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == 0x07 {
                        i += 1;
                        break;
                    }
                    if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                        i += 2;
                        break;
                    }
                    i += 1;
                }
            } else if i < bytes.len() {
                i += 1;
            }
        } else {
            let ch = line[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn hl(color: Hsla) -> HighlightStyle {
    HighlightStyle {
        color: Some(color),
        ..HighlightStyle::default()
    }
}

fn push_span(spans: &mut Vec<(Range<usize>, HighlightStyle)>, range: Range<usize>, color: Hsla) {
    if range.start < range.end
        && spans.last().is_none_or(|(prev, _)| prev.end <= range.start)
    {
        spans.push((range, hl(color)));
    }
}

fn scan_quoted(bytes: &[u8], start: usize, quote: u8) -> usize {
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if bytes[i] == quote {
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_cont(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Highlights a single shell command line (`$`, command verb, flags, env vars, strings, redirects,
/// paths, numbers, and `#` comments).
pub fn highlight_shell(line: &str, c: &SyntaxColors) -> StyledText {
    let mut spans: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut expect_cmd = true;

    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if i == 0 && b == b'$' && bytes.get(1).is_some_and(|n| n.is_ascii_whitespace()) {
            push_span(&mut spans, 0..1, c.comment);
            i = 1;
            expect_cmd = true;
            continue;
        }
        if b == b'#' {
            push_span(&mut spans, i..bytes.len(), c.comment);
            break;
        }
        if b == b'"' || b == b'\'' || b == b'`' {
            let end = scan_quoted(bytes, i, b);
            push_span(&mut spans, i..end, c.string);
            i = end;
            expect_cmd = false;
            continue;
        }
        if b == b'$' {
            let mut end = i + 1;
            if end < bytes.len() && bytes[end] == b'{' {
                while end < bytes.len() && bytes[end] != b'}' {
                    end += 1;
                }
                if end < bytes.len() {
                    end += 1;
                }
            } else {
                while end < bytes.len()
                    && (is_ident_cont(bytes[end]) || bytes[end] == b':')
                {
                    end += 1;
                }
            }
            push_span(&mut spans, i..end, c.flag);
            i = end;
            expect_cmd = false;
            continue;
        }
        if matches!(b, b'|' | b'&' | b';' | b'>' | b'<') {
            let mut end = i + 1;
            if end < bytes.len() && bytes[end] == b {
                end += 1;
            } else if b == b'>' && bytes.get(end) == Some(&b'&') {
                end += 1;
            }
            push_span(&mut spans, i..end, c.number);
            if matches!(b, b'|' | b'&' | b';') {
                expect_cmd = true;
            }
            i = end;
            continue;
        }

        // Token up to whitespace or shell delimiter.
        let start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && !matches!(bytes[i], b'|' | b'&' | b';' | b'"' | b'\'' | b'`' | b'#')
        {
            i += 1;
        }
        let tok = &line[start..i];
        if expect_cmd {
            if matches!(
                tok,
                "if" | "then" | "else" | "elif" | "fi" | "for" | "in" | "do" | "done" | "while"
                    | "case" | "esac" | "export" | "local" | "set"
            ) {
                push_span(&mut spans, start..i, c.keyword);
            } else {
                push_span(&mut spans, start..i, c.command);
            }
            expect_cmd = false;
        } else if tok.starts_with('-') && tok.len() > 1 {
            if let Some(eq) = tok.find('=') {
                push_span(&mut spans, start..start + eq, c.flag);
                push_span(&mut spans, start + eq + 1..i, c.string);
            } else {
                push_span(&mut spans, start..i, c.flag);
            }
        } else if tok.contains('/') || tok.contains('\\') || tok.starts_with("~/") {
            push_span(&mut spans, start..i, c.path);
        } else if tok.chars().all(|ch| ch.is_ascii_digit() || ch == '.') && !tok.is_empty() {
            push_span(&mut spans, start..i, c.number);
        }
    }

    StyledText::new(line.to_owned()).with_highlights(spans)
}

fn is_keyword(lang: &str, word: &str) -> bool {
    match lang {
        "python" | "py" => matches!(
            word,
            "False" | "None" | "True" | "and" | "as" | "assert" | "async" | "await" | "break"
                | "class" | "continue" | "def" | "del" | "elif" | "else" | "except" | "finally"
                | "for" | "from" | "global" | "if" | "import" | "in" | "is" | "lambda"
                | "nonlocal" | "not" | "or" | "pass" | "raise" | "return" | "try" | "while"
                | "with" | "yield"
        ),
        "rust" | "rs" => matches!(
            word,
            "as" | "async" | "await" | "break" | "const" | "continue" | "crate" | "dyn"
                | "else" | "enum" | "extern" | "false" | "fn" | "for" | "if" | "impl" | "in"
                | "let" | "loop" | "match" | "mod" | "move" | "mut" | "pub" | "ref" | "return"
                | "self" | "Self" | "static" | "struct" | "super" | "trait" | "true" | "type"
                | "unsafe" | "use" | "where" | "while"
        ),
        "js" | "javascript" | "ts" | "typescript" | "tsx" | "jsx" => matches!(
            word,
            "as" | "async" | "await" | "break" | "case" | "catch" | "class" | "const"
                | "continue" | "default" | "delete" | "do" | "else" | "export" | "extends"
                | "false" | "finally" | "for" | "from" | "function" | "if" | "import" | "in"
                | "instanceof" | "interface" | "let" | "new" | "null" | "of" | "return"
                | "switch" | "this" | "throw" | "true" | "try" | "type" | "typeof"
                | "undefined" | "var" | "void" | "while"
        ),
        "sql" => {
            matches!(
                word.to_ascii_uppercase().as_str(),
                "SELECT" | "FROM" | "WHERE" | "JOIN" | "LEFT" | "RIGHT" | "INNER" | "ON"
                    | "GROUP" | "BY" | "ORDER" | "LIMIT" | "INSERT" | "INTO" | "VALUES"
                    | "UPDATE" | "SET" | "DELETE" | "CREATE" | "TABLE" | "DROP" | "ALTER"
                    | "AS" | "AND" | "OR" | "NOT" | "NULL" | "IS" | "IN" | "DISTINCT" | "COUNT"
            )
        }
        "json" | "toml" | "yaml" | "yml" => matches!(word, "true" | "false" | "null"),
        "c" | "cpp" | "cc" | "h" | "hpp" => matches!(
            word,
            "auto" | "break" | "case" | "char" | "const" | "continue" | "default" | "do"
                | "double" | "else" | "enum" | "extern" | "false" | "float" | "for" | "if"
                | "inline" | "int" | "long" | "nullptr" | "return" | "short" | "signed"
                | "sizeof" | "static" | "struct" | "switch" | "true" | "typedef" | "union"
                | "unsigned" | "void" | "volatile" | "while" | "class" | "namespace"
                | "template" | "typename" | "using"
        ),
        _ => matches!(
            word,
            "fn" | "def" | "function" | "class" | "struct" | "enum" | "impl" | "let" | "const"
                | "var" | "if" | "else" | "for" | "while" | "return" | "import" | "from"
                | "export" | "use" | "pub" | "async" | "await" | "true" | "false" | "null"
                | "None"
        ),
    }
}

/// Highlights one line of code according to `lang`, preserving plain unstyled text cleanly on empty
/// or unknown tokens.
pub fn highlight_code(lang: &str, line: &str, c: &SyntaxColors) -> StyledText {
    let norm = lang.trim().to_ascii_lowercase();
    if matches!(
        norm.as_str(),
        "bash" | "sh" | "zsh" | "shell" | "pwsh" | "powershell" | "ps1" | "cmd"
    ) {
        return highlight_shell(line, c);
    }

    let mut spans: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];
        // Line comments (`//`, `#`, SQL `--`)
        if (b == b'/' && bytes.get(i + 1) == Some(&b'/'))
            || (b == b'#'
                && !matches!(norm.as_str(), "c" | "cpp" | "cc" | "h" | "hpp" | "rust" | "rs"))
            || (norm == "sql" && b == b'-' && bytes.get(i + 1) == Some(&b'-'))
        {
            push_span(&mut spans, i..bytes.len(), c.comment);
            break;
        }
        // C/Rust attributes `#...`
        if b == b'#' && matches!(norm.as_str(), "c" | "cpp" | "cc" | "h" | "hpp" | "rust" | "rs") {
            let mut end = i + 1;
            if bytes.get(end) == Some(&b'[') {
                while end < bytes.len() && bytes[end] != b']' {
                    end += 1;
                }
                if end < bytes.len() {
                    end += 1;
                }
            } else {
                while end < bytes.len() && is_ident_cont(bytes[end]) {
                    end += 1;
                }
            }
            push_span(&mut spans, i..end, c.flag);
            i = end;
            continue;
        }
        if b == b'"' || b == b'\'' || b == b'`' {
            let end = scan_quoted(bytes, i, b);
            let is_json_key = norm == "json" && bytes.get(end..).is_some_and(|rest| {
                rest.iter()
                    .find(|ch| !ch.is_ascii_whitespace())
                    .copied()
                    == Some(b':')
            });
            push_span(&mut spans, i..end, if is_json_key { c.flag } else { c.string });
            i = end;
            continue;
        }
        if b == b'@' && bytes.get(i + 1).is_some_and(|n| is_ident_start(*n)) {
            let mut end = i + 1;
            while end < bytes.len() && is_ident_cont(bytes[end]) {
                end += 1;
            }
            push_span(&mut spans, i..end, c.flag);
            i = end;
            continue;
        }
        if b.is_ascii_digit()
            && (i == 0 || !is_ident_cont(bytes[i - 1]))
        {
            let mut end = i + 1;
            while end < bytes.len()
                && (bytes[end].is_ascii_alphanumeric() || matches!(bytes[end], b'.' | b'_'))
            {
                end += 1;
            }
            push_span(&mut spans, i..end, c.number);
            i = end;
            continue;
        }
        if is_ident_start(b) {
            let start = i;
            i += 1;
            while i < bytes.len() && is_ident_cont(bytes[i]) {
                i += 1;
            }
            let word = &line[start..i];
            if is_keyword(&norm, word) {
                push_span(&mut spans, start..i, c.keyword);
            } else if bytes.get(i) == Some(&b'(') {
                push_span(&mut spans, start..i, c.command);
            } else if norm == "rust" && bytes.get(i) == Some(&b'!') {
                push_span(&mut spans, start..i + 1, c.flag);
                i += 1;
            } else if matches!(norm.as_str(), "toml" | "yaml" | "yml")
                && bytes.get(i..).is_some_and(|rest| {
                    rest.iter()
                        .find(|ch| !ch.is_ascii_whitespace())
                        .is_some_and(|c| *c == b':' || *c == b'=')
                })
            {
                push_span(&mut spans, start..i, c.flag);
            } else if word.chars().next().is_some_and(char::is_uppercase)
                && word.chars().any(char::is_lowercase)
            {
                push_span(&mut spans, start..i, c.path);
            }
            continue;
        }
        let ch = line[i..].chars().next().unwrap();
        i += ch.len_utf8();
    }

    StyledText::new(line.to_owned()).with_highlights(spans)
}

/// Highlights one line of tool output (stripping ANSI escapes and applying semantic error/warning/diff
/// colors).
pub fn highlight_output_line(line: &str, is_stderr: bool, c: &SyntaxColors) -> StyledText {
    let clean = strip_ansi(line);
    if clean.is_empty() {
        return StyledText::new(" ".to_owned());
    }
    let lower = clean.to_ascii_lowercase();
    let trimmed = clean.trim_start();
    let whole_color = if trimmed.starts_with('+') && !trimmed.starts_with("+++") {
        Some(c.success)
    } else if trimmed.starts_with('-') && !trimmed.starts_with("---") {
        Some(c.error)
    } else if trimmed.starts_with("@@") {
        Some(c.flag)
    } else if is_stderr
        || lower.contains("error:")
        || lower.contains("error[")
        || lower.contains("traceback")
        || lower.contains("panic")
        || lower.starts_with("failed")
        || lower.contains(" fatal ")
        || lower.starts_with("fatal:")
    {
        Some(c.error)
    } else if lower.contains("warning:") || lower.starts_with("warn") {
        Some(c.warning)
    } else if lower.starts_with("finished ")
        || lower.starts_with("test result: ok")
        || trimmed.ends_with(" ... ok")
    {
        Some(c.success)
    } else {
        None
    };

    if let Some(color) = whole_color {
        let len = clean.len();
        StyledText::new(clean).with_highlights(vec![(0..len, hl(color))])
    } else {
        StyledText::new(clean)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{PRIME_DARK, SyntaxColors};

    #[test]
    fn strip_ansi_removes_sgr_and_osc_keeping_utf8() {
        let raw = "\x1b[31merror:\x1b[0m failed at π = 3.14 \x1b]0;title\x07done";
        assert_eq!(strip_ansi(raw), "error: failed at π = 3.14 done");
    }

    #[test]
    fn shell_and_code_highlighters_are_utf8_safe() {
        let c = SyntaxColors::from_theme(&PRIME_DARK);
        let _ = highlight_shell("cargo test --locked 'π/α' && git status | rg \"foo\"", &c);
        let _ = highlight_code("rust", "pub fn demo(x: &str) -> bool { /* π */ true }", &c);
        let _ = highlight_code("python", "def solve(n): # café\n    return n + 1", &c);
        let _ = highlight_output_line("\x1b[31merror[E0001]: bad café\x1b[0m", false, &c);
    }
}
