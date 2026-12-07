//! File export naming, atomic file writing, and WhatsApp-style quoted reply helpers.

use std::{fs, io, path::Path};

use serde::{Deserialize, Serialize};

/// Maps a markdown fenced code-block language tag to a standard file extension (without leading dot).
pub fn language_extension(lang: &str) -> &'static str {
    let normalized = lang
        .trim()
        .split([' ', ',', ';', '{'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match normalized.as_str() {
        "python" | "py" | "python3" | "py3" => "py",
        "rust" | "rs" => "rs",
        "typescript" | "ts" => "ts",
        "tsx" => "tsx",
        "javascript" | "js" | "mjs" | "cjs" => "js",
        "jsx" => "jsx",
        "json" | "jsonc" => "json",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "html" | "htm" => "html",
        "css" => "css",
        "scss" => "scss",
        "sql" => "sql",
        "bash" | "sh" | "zsh" | "shell" => "sh",
        "powershell" | "ps1" | "pwsh" => "ps1",
        "c" => "c",
        "cpp" | "c++" | "cc" | "cxx" | "hpp" => "cpp",
        "csharp" | "cs" | "c#" => "cs",
        "go" | "golang" => "go",
        "java" => "java",
        "kotlin" | "kt" => "kt",
        "swift" => "swift",
        "ruby" | "rb" => "rb",
        "php" => "php",
        "markdown" | "md" => "md",
        "xml" | "svg" => "xml",
        _ => "txt",
    }
}

/// Sanitizes an untrusted filename candidate into a single safe basename (no directory traversal,
/// no Windows reserved/illegal characters).
fn sanitize_basename(candidate: &str) -> Option<String> {
    let leaf = candidate
        .trim()
        .trim_matches(|c| matches!(c, '"' | '\'' | '`' | '<' | '>'))
        .rsplit(['/', '\\'])
        .next()?
        .trim();
    if leaf.is_empty() || leaf == "." || leaf == ".." {
        return None;
    }
    let cleaned: String = leaf
        .chars()
        .filter(|&c| {
            !c.is_control() && !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        })
        .collect();
    let trimmed = cleaned.trim_matches([' ', '.']);
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return None;
    }
    // Require a reasonable filename extension so stray prose words aren't misread as filenames.
    let (_, ext) = trimmed.rsplit_once('.')?;
    if ext.is_empty() || ext.len() > 12 || !ext.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some(trimmed.to_owned())
}

/// Checks the first few lines of a code snippet for a `filename:` / `file:` comment hint or bare
/// path comment, falling back cleanly to `snippet.<ext>`.
pub fn infer_code_filename(lang: &str, code: &str) -> String {
    for line in code
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(3)
    {
        let stripped = line
            .trim_start_matches("//!")
            .trim_start_matches("///")
            .trim_start_matches("//")
            .trim_start_matches('#')
            .trim_start_matches("--")
            .trim_start_matches("/*")
            .trim_start_matches("<!--")
            .trim_end_matches("*/")
            .trim_end_matches("-->")
            .trim();
        let candidate = if let Some((_, rhs)) = stripped.split_once(':') {
            let lhs = stripped[..stripped.len() - rhs.len() - 1].trim().to_ascii_lowercase();
            if matches!(lhs.as_str(), "file" | "filename" | "path") {
                rhs.trim()
            } else {
                ""
            }
        } else if stripped.split_whitespace().count() == 1 {
            stripped
        } else {
            ""
        };
        if !candidate.is_empty()
            && let Some(safe) = sanitize_basename(candidate)
        {
            return safe;
        }
    }
    format!("snippet.{}", language_extension(lang))
}

/// Suggests a clean `.md` filename derived from the turn prompt.
pub fn infer_response_filename(prompt: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in prompt.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
        if slug.len() >= 40 {
            break;
        }
    }
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        "response.md".to_owned()
    } else {
        format!("{slug}.md")
    }
}

/// Atomically writes `content` to `path` via a sibling temporary file so interrupted writes never
/// leave partial artifacts behind.
pub fn write_exported_file(path: &Path, content: &str) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "export".to_owned());
    let tmp = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    if let Err(err) = fs::write(&tmp, content.as_bytes()) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplySender {
    User,
    Assistant,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuotedReply {
    pub sender: ReplySender,
    pub turn_index: usize,
    pub snippet: String,
}

pub fn make_reply_snippet(text: &str, max_chars: usize) -> String {
    let collapsed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if max_chars == 0 || collapsed.chars().count() <= max_chars {
        return collapsed;
    }
    let head: String = collapsed.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{head}…")
}

pub fn format_reply_prompt(reply: &QuotedReply, user_message: &str) -> String {
    let who = match reply.sender {
        ReplySender::User => "previous prompt",
        ReplySender::Assistant => "previous response",
    };
    if user_message.trim().is_empty() {
        format!("> [Replying to {who}]: {}", reply.snippet)
    } else {
        format!("> [Replying to {who}]: {}\n\n{user_message}", reply.snippet)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn infers_language_extensions_and_header_filenames_safely() {
        assert_eq!(language_extension("python"), "py");
        assert_eq!(language_extension("rust"), "rs");
        assert_eq!(language_extension("TypeScript"), "ts");
        assert_eq!(language_extension("unknown-lang"), "txt");

        assert_eq!(
            infer_code_filename("python", "# filename: src/johnson.py\nprint('hi')"),
            "johnson.py"
        );
        assert_eq!(
            infer_code_filename("rust", "// ../secret/main.rs\nfn main() {}"),
            "main.rs"
        );
        // Malicious traversal or illegal Windows filename falls back cleanly.
        assert_eq!(
            infer_code_filename("python", "# filename: ../../.."),
            "snippet.py"
        );
        assert_eq!(
            infer_code_filename("python", "def test():\n    pass"),
            "snippet.py"
        );
    }

    #[test]
    fn infers_response_filenames_and_writes_atomically() {
        assert_eq!(
            infer_response_filename("Write a Python script for Johnson's algorithm"),
            "write-a-python-script-for-johnson-s-algo.md"
        );
        assert_eq!(infer_response_filename("   ???  "), "response.md");

        let dir = env::temp_dir().join(format!("pad-export-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let file = dir.join("nested").join("johnson.py");
        write_exported_file(&file, "print(42)\n").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "print(42)\n");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn formats_quoted_reply_context() {
        let q = QuotedReply {
            sender: ReplySender::Assistant,
            turn_index: 0,
            snippet: make_reply_snippet("Line 1\n\nLine 2   with spaces", 120),
        };
        assert_eq!(q.snippet, "Line 1 Line 2 with spaces");
        assert_eq!(
            format_reply_prompt(&q, "Explain step 2"),
            "> [Replying to previous response]: Line 1 Line 2 with spaces\n\nExplain step 2"
        );
    }
}
