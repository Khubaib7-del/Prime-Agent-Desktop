//! Unified diff hunk parsing and conflict-checked per-hunk revert.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HunkLine {
    Context(String),
    Added(String),
    Removed(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffHunk {
    pub index: usize,
    pub header: String,
    pub old_start: usize,
    pub old_count: usize,
    pub new_start: usize,
    pub new_count: usize,
    pub lines: Vec<HunkLine>,
    /// True when the old file ended without a trailing newline at this hunk.
    pub old_no_newline: bool,
    /// True when the new file ended without a trailing newline at this hunk.
    pub new_no_newline: bool,
}

fn parse_range(spec: &str) -> Option<(usize, usize)> {
    let body = spec.strip_prefix('-').or_else(|| spec.strip_prefix('+'))?;
    match body.split_once(',') {
        Some((start, count)) => Some((start.parse().ok()?, count.parse().ok()?)),
        None => Some((body.parse().ok()?, 1)),
    }
}

fn parse_hunk_header(line: &str) -> Option<(usize, usize, usize, usize)> {
    let rest = line.strip_prefix("@@ ")?;
    let end = rest.find(" @@")?;
    let ranges = &rest[..end];
    let (old_spec, new_spec) = ranges.split_once(' ')?;
    let (old_start, old_count) = parse_range(old_spec)?;
    let (new_start, new_count) = parse_range(new_spec)?;
    Some((old_start, old_count, new_start, new_count))
}

/// Parses `@@ ... @@` hunks from a unified diff for one file.
pub fn parse_hunks(unified_diff: &str) -> Vec<DiffHunk> {
    let mut hunks = Vec::new();
    let mut current: Option<DiffHunk> = None;
    let mut last_tag: Option<char> = None;

    for raw_line in unified_diff.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if let Some((old_start, old_count, new_start, new_count)) = parse_hunk_header(line) {
            if let Some(done) = current.take() {
                hunks.push(done);
            }
            current = Some(DiffHunk {
                index: hunks.len(),
                header: line.to_owned(),
                old_start,
                old_count,
                new_start,
                new_count,
                lines: Vec::new(),
                old_no_newline: false,
                new_no_newline: false,
            });
            last_tag = None;
            continue;
        }
        let Some(hunk) = current.as_mut() else {
            continue;
        };
        if let Some(rest) = line.strip_prefix(' ') {
            hunk.lines.push(HunkLine::Context(rest.to_owned()));
            last_tag = Some(' ');
        } else if let Some(rest) = line.strip_prefix('+') {
            hunk.lines.push(HunkLine::Added(rest.to_owned()));
            last_tag = Some('+');
        } else if let Some(rest) = line.strip_prefix('-') {
            hunk.lines.push(HunkLine::Removed(rest.to_owned()));
            last_tag = Some('-');
        } else if line.starts_with("\\ No newline at end of file") {
            match last_tag {
                Some('-') => hunk.old_no_newline = true,
                Some('+') => hunk.new_no_newline = true,
                Some(' ') => {
                    hunk.old_no_newline = true;
                    hunk.new_no_newline = true;
                }
                _ => {}
            }
        }
    }
    if let Some(done) = current.take() {
        hunks.push(done);
    }
    hunks
}

#[derive(Clone, Debug)]
struct FileLine {
    text: String,
    ending: &'static str,
}

fn split_preserving_endings(text: &str) -> (Vec<FileLine>, &'static str) {
    let mut lines = Vec::new();
    let mut dominant = "\n";
    let mut saw_crlf = false;
    let mut saw_lf = false;
    let bytes = text.as_bytes();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
            saw_crlf = true;
            lines.push(FileLine {
                text: text[start..i].to_owned(),
                ending: "\r\n",
            });
            i += 2;
            start = i;
        } else if bytes[i] == b'\n' {
            saw_lf = true;
            lines.push(FileLine {
                text: text[start..i].to_owned(),
                ending: "\n",
            });
            i += 1;
            start = i;
        } else {
            i += 1;
        }
    }
    if start < text.len() {
        lines.push(FileLine {
            text: text[start..].to_owned(),
            ending: "",
        });
    }
    if saw_crlf && !saw_lf {
        dominant = "\r\n";
    } else if saw_crlf {
        dominant = "\r\n";
    }
    (lines, dominant)
}

/// Reverts a single [`DiffHunk`] inside `current` bytes after verifying that every context and
/// added line in `hunk` still matches at `new_start`. Preserves `\r\n` vs `\n` and trailing
/// newlines byte-for-byte.
pub fn revert_hunk_in_bytes(current: &[u8], hunk: &DiffHunk) -> Result<Vec<u8>, String> {
    let text = std::str::from_utf8(current)
        .map_err(|_| "Cannot revert a hunk inside a binary or non-UTF-8 file.".to_owned())?;
    let (mut file_lines, dominant_ending) = split_preserving_endings(text);

    let expected_new: Vec<&str> = hunk
        .lines
        .iter()
        .filter_map(|line| match line {
            HunkLine::Context(s) | HunkLine::Added(s) => Some(s.as_str()),
            HunkLine::Removed(_) => None,
        })
        .collect();
    let reverted_old: Vec<(&str, bool)> = hunk
        .lines
        .iter()
        .filter_map(|line| match line {
            HunkLine::Context(s) => Some((s.as_str(), false)),
            HunkLine::Removed(s) => Some((s.as_str(), true)),
            HunkLine::Added(_) => None,
        })
        .collect();

    let start_idx = if hunk.new_count == 0 {
        hunk.new_start.min(file_lines.len())
    } else {
        hunk.new_start.saturating_sub(1)
    };
    let end_idx = start_idx + expected_new.len();
    if end_idx > file_lines.len() {
        return Err("Hunk no longer fits within the current file.".into());
    }
    for (offset, expected) in expected_new.iter().enumerate() {
        if file_lines[start_idx + offset].text != *expected {
            return Err("Hunk cannot be reverted cleanly because those lines changed.".into());
        }
    }

    // Collect line endings from any retained context lines in the matched slice so CRLF stays exact.
    let existing_slice: Vec<FileLine> = file_lines[start_idx..end_idx].to_vec();
    let mut replacement = Vec::with_capacity(reverted_old.len());
    let mut orig_cursor = 0usize;
    let total_old = reverted_old.len();
    for (idx, (line_text, is_removed)) in reverted_old.into_iter().enumerate() {
        let is_last_of_file = end_idx == file_lines.len() && idx + 1 == total_old;
        let ending = if is_last_of_file && hunk.old_no_newline {
            ""
        } else if !is_removed {
            // Advance cursor past any Added lines to find this matching context line's original ending.
            let mut matched_ending = dominant_ending;
            while orig_cursor < hunk.lines.len() {
                if matches!(hunk.lines[orig_cursor], HunkLine::Context(_)) {
                    let new_pos = hunk.lines[..=orig_cursor]
                        .iter()
                        .filter(|l| matches!(l, HunkLine::Context(_) | HunkLine::Added(_)))
                        .count()
                        .saturating_sub(1);
                    if let Some(orig) = existing_slice.get(new_pos)
                        && !orig.ending.is_empty()
                    {
                        matched_ending = orig.ending;
                    }
                    orig_cursor += 1;
                    break;
                }
                orig_cursor += 1;
            }
            matched_ending
        } else {
            dominant_ending
        };
        replacement.push(FileLine {
            text: line_text.to_owned(),
            ending,
        });
    }

    // If we reverted away an added final line without trailing newline and restored context above it,
    // keep the new final line's ending accurate.
    if replacement.is_empty() && start_idx > 0 && end_idx == file_lines.len() && hunk.old_no_newline {
        file_lines[start_idx - 1].ending = "";
    }

    file_lines.splice(start_idx..end_idx, replacement);
    let mut out = String::new();
    for line in &file_lines {
        out.push_str(&line.text);
        out.push_str(line.ending);
    }
    Ok(out.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hunk_revert_round_trip() {
        let diff = "\
@@ -1,3 +1,4 @@
 line 1
-old two
+new two
+extra two
 line 3
@@ -6,3 +7,2 @@
 line 6
-old seven
 line 8
";
        let hunks = parse_hunks(diff);
        assert_eq!(hunks.len(), 2);

        let current_crlf = b"line 1\r\nnew two\r\nextra two\r\nline 3\r\nmid 4\r\nmid 5\r\nline 6\r\nline 8\r\n";
        // Revert only the second hunk while leaving the first hunk intact.
        let after_second = revert_hunk_in_bytes(current_crlf, &hunks[1]).expect("second hunk reverts");
        assert_eq!(
            after_second,
            b"line 1\r\nnew two\r\nextra two\r\nline 3\r\nmid 4\r\nmid 5\r\nline 6\r\nold seven\r\nline 8\r\n"
        );

        // Editing lines in hunk 0 causes strict conflict refusal without mutating bytes.
        let mutated = b"line 1\r\nuser edited line\r\nextra two\r\nline 3\r\n";
        assert!(revert_hunk_in_bytes(mutated, &hunks[0]).is_err());
    }
}
