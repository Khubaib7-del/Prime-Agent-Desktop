//! Cheap streaming for the agent trail.
//!
//! - [`coalesce`] merges the text and thought chunks that queued up between two frames, so a burst
//!   of `agent_message_chunk` frames costs one append and one redraw instead of one each.
//! - [`StreamDoc`] parses an answer incrementally. The kit's markdown parser
//!   (`prime_ui_core::chat::markdown::parse`) is line based and every block it knows ends at a blank
//!   line outside a code fence, at a closing fence, or at a heading or rule line. Text before the
//!   last such boundary is parsed once and kept ("sealed"); each new chunk only re-parses the open
//!   block after it. The tests check that this always equals parsing the whole text.
//! - [`inline_runs`] flattens a block's inline runs into one string with styled ranges, so a
//!   paragraph flows and wraps as text instead of as one box per run.

use std::ops::Range;

use prime_ui_core::chat::markdown::{Block, Inline, parse};

use crate::acp::{AcpEnvelope, AcpEvent, coalesce_envelopes as core_coalesce_envelopes, coalesce_events};

/// Merges consecutive `Text` chunks and consecutive `Thought` chunks, keeping every other event
/// and the order of all of them.
pub fn coalesce(events: impl IntoIterator<Item = AcpEvent>) -> Vec<AcpEvent> {
    coalesce_events(events)
}

/// Merges consecutive owned envelopes only when identity and origin match.
pub fn coalesce_envelopes(events: impl IntoIterator<Item = AcpEnvelope>) -> Vec<AcpEnvelope> {
    core_coalesce_envelopes(events)
}

/// An answer's markdown, parsed as it streams.
#[derive(Default, Debug, Clone)]
pub struct StreamDoc {
    sealed: Vec<Block>,
    /// Byte offset where the sealed blocks end (a line start).
    sealed_to: usize,
    /// Byte offset of the first line not yet scanned for boundaries.
    scanned: usize,
    in_fence: bool,
    /// Blocks of the open text after `sealed_to`.
    tail: Vec<Block>,
    /// Length of the text the doc was last updated with.
    len: usize,
}

fn is_heading(line: &str) -> bool {
    let level = line.chars().take_while(|c| *c == '#').count();
    (1..=3).contains(&level) && line[level..].starts_with(' ')
}

impl StreamDoc {
    pub fn new(text: &str) -> Self {
        let mut doc = Self::default();
        doc.update(text);
        doc
    }

    /// Brings the doc up to `text`, which must extend the text it was last updated with.
    /// Anything else (an edit in the middle) starts over.
    pub fn update(&mut self, text: &str) {
        if text.len() < self.len || !text.is_char_boundary(self.scanned) {
            *self = Self::default();
        }
        self.len = text.len();
        while let Some(newline) = text[self.scanned..].find('\n') {
            let end = self.scanned + newline + 1;
            let line = text[self.scanned..end - 1].trim();
            let boundary = if self.in_fence {
                if line.starts_with("```") {
                    self.in_fence = false;
                    true
                } else {
                    false
                }
            } else if line.starts_with("```") {
                self.in_fence = true;
                false
            } else {
                line.is_empty() || is_heading(line) || line == "---" || line == "***"
            };
            self.scanned = end;
            if boundary {
                self.sealed.extend(parse(&text[self.sealed_to..end]));
                self.sealed_to = end;
            }
        }
        self.tail = parse(&text[self.sealed_to..]);
    }

    /// Blocks that will not change as more text arrives.
    pub fn sealed(&self) -> &[Block] {
        &self.sealed
    }

    /// Blocks of the part still being written.
    pub fn tail(&self) -> &[Block] {
        &self.tail
    }

    pub fn blocks(&self) -> impl Iterator<Item = &Block> {
        self.sealed.iter().chain(self.tail.iter())
    }
}

/// How an inline range is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunStyle {
    Bold,
    Italic,
    Code,
    Link,
}

/// One block's inline runs as a single string, its styled ranges and its links (range, url).
pub struct InlineText {
    pub text: String,
    pub styles: Vec<(Range<usize>, RunStyle)>,
    pub links: Vec<(Range<usize>, String)>,
}

pub fn inline_runs(runs: &[Inline]) -> InlineText {
    let mut out = InlineText {
        text: String::new(),
        styles: Vec::new(),
        links: Vec::new(),
    };
    for run in runs {
        let start = out.text.len();
        match run {
            Inline::Text(s) => out.text.push_str(s),
            Inline::Bold(s) => {
                out.text.push_str(s);
                out.styles.push((start..out.text.len(), RunStyle::Bold));
            }
            Inline::Italic(s) => {
                out.text.push_str(s);
                out.styles.push((start..out.text.len(), RunStyle::Italic));
            }
            Inline::Code(s) => {
                // Thin spaces pad the chip so its background doesn't touch the letters.
                out.text.push('\u{2009}');
                out.text.push_str(s);
                out.text.push('\u{2009}');
                out.styles.push((start..out.text.len(), RunStyle::Code));
            }
            Inline::Link(label, url) => {
                out.text.push_str(label);
                out.styles.push((start..out.text.len(), RunStyle::Link));
                out.links.push((start..out.text.len(), url.clone()));
            }
            Inline::Cite(n) => out.text.push_str(&format!("[{n}]")),
        }
    }
    out.styles.retain(|(range, _)| !range.is_empty());
    out.links.retain(|(range, _)| !range.is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOCS: &[&str] = &[
        "## Fixed\nCache entries now **invalidate** on write.\n\nSee `src/cache.rs` and [docs](https://x.dev).\n",
        "Intro line\nstill intro\n\n- one\n- two\n- three\n\n1. first\n2. second\n\nAfter list.",
        "Before\n\n```rust\nfn main() {\n\n    println!(\"hi\");\n}\n```\nAfter fence\n\n> quoted\n---\n### Small\ntext",
        "| a | b |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |\n\nTail para with *italic* and _under_score",
        "```\nopen fence never closes\n\nstill code",
        "# Title\n## Sub\npara one\npara two\n***\nend\r\n\r\nwindows lines\r\n",
    ];

    fn streamed(text: &str, cuts: &[usize]) -> Vec<Block> {
        let mut doc = StreamDoc::default();
        let mut last = 0;
        for &cut in cuts.iter().chain(std::iter::once(&text.len())) {
            if cut < last || !text.is_char_boundary(cut) {
                continue;
            }
            doc.update(&text[..cut]);
            // At every step the doc must equal a fresh parse of what has arrived.
            assert_eq!(doc.blocks().cloned().collect::<Vec<_>>(), parse(&text[..cut]), "at {cut} of {text:?}");
            last = cut;
        }
        doc.blocks().cloned().collect()
    }

    #[test]
    fn incremental_parse_equals_full_parse_at_every_byte() {
        for text in DOCS {
            let cuts: Vec<usize> = (0..=text.len()).collect();
            assert_eq!(streamed(text, &cuts), parse(text));
        }
    }

    #[test]
    fn incremental_parse_equals_full_parse_for_chunked_streams() {
        for text in DOCS {
            for step in [3, 7, 16, 64] {
                let cuts: Vec<usize> = (0..text.len()).step_by(step).collect();
                assert_eq!(streamed(text, &cuts), parse(text));
            }
        }
    }

    #[test]
    fn finished_blocks_are_sealed_and_not_reparsed() {
        let mut doc = StreamDoc::new("## Head\nfirst para\n\nsecond");
        assert_eq!(doc.sealed().len(), 2, "heading and first paragraph are done");
        assert_eq!(doc.tail().len(), 1);
        doc.update("## Head\nfirst para\n\nsecond para grows");
        assert_eq!(doc.sealed().len(), 2);
        // A fence keeps its blank lines open until it closes.
        let mut doc = StreamDoc::new("```\na\n\nb\n");
        assert!(doc.sealed().is_empty());
        doc.update("```\na\n\nb\n```\n");
        assert_eq!(doc.sealed().len(), 1);
    }

    #[test]
    fn a_rewritten_text_starts_over() {
        let mut doc = StreamDoc::new("one\n\ntwo");
        doc.update("other");
        assert_eq!(doc.blocks().cloned().collect::<Vec<_>>(), parse("other"));
    }

    #[test]
    fn chunks_coalesce_without_reordering() {
        use crate::acp::{StopReason, ToolPatch};
        let events = vec![
            AcpEvent::Text { message_id: None, text: "a".into() },
            AcpEvent::Text { message_id: None, text: "b".into() },
            AcpEvent::Thought { message_id: None, text: "x".into() },
            AcpEvent::Thought { message_id: None, text: "y".into() },
            AcpEvent::Tool(ToolPatch { id: "t".into(), ..ToolPatch::default() }),
            AcpEvent::Text { message_id: None, text: "c".into() },
            AcpEvent::TurnEnded { stop_reason: StopReason::EndTurn },
            AcpEvent::Text { message_id: None, text: "late".into() },
        ];
        let merged = coalesce(events);
        assert_eq!(merged.len(), 6);
        assert!(matches!(&merged[0], AcpEvent::Text { text, .. } if text == "ab"));
        assert!(matches!(&merged[1], AcpEvent::Thought { text, .. } if text == "xy"));
        assert!(matches!(&merged[2], AcpEvent::Tool(_)));
        assert!(matches!(&merged[3], AcpEvent::Text { text, .. } if text == "c"));
        assert!(matches!(&merged[4], AcpEvent::TurnEnded { .. }));
        assert!(matches!(&merged[5], AcpEvent::Text { text, .. } if text == "late"));
    }

    #[test]
    fn inline_runs_flatten_with_ranges() {
        let runs = prime_ui_core::chat::markdown::inline("Use **bold**, `code` and [docs](https://x.dev).");
        let flat = inline_runs(&runs);
        assert!(flat.text.starts_with("Use bold, "));
        let (range, _) = flat.styles.iter().find(|(_, s)| *s == RunStyle::Bold).unwrap();
        assert_eq!(&flat.text[range.clone()], "bold");
        let (range, url) = &flat.links[0];
        assert_eq!(&flat.text[range.clone()], "docs");
        assert_eq!(url, "https://x.dev");
        let (range, _) = flat.styles.iter().find(|(_, s)| *s == RunStyle::Code).unwrap();
        assert_eq!(flat.text[range.clone()].trim_matches('\u{2009}'), "code");
    }
}
