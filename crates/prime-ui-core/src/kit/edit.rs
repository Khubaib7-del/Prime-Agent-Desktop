//! A single-line text buffer with a selection and an IME composition (marked) range, shared by
//! the GPUI `ImeInput` and any host that needs the platform input-handler contract. Offsets are
//! UTF-8 byte offsets internally; the `*_utf16` helpers convert for platform IME APIs, which speak
//! UTF-16. Cursor moves step over whole chars (grapheme clusters are the host's refinement).

use std::ops::Range;

const MAX_UNDO: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
struct UndoEntry {
    text: String,
    selected: Range<usize>,
    reversed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditKind {
    Insert,
    Delete,
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Newline,
    Space,
    Word,
    Punct,
}

fn char_class(ch: char) -> CharClass {
    if ch == '\n' || ch == '\r' {
        CharClass::Newline
    } else if ch.is_whitespace() {
        CharClass::Space
    } else if ch.is_alphanumeric() || ch == '_' {
        CharClass::Word
    } else {
        CharClass::Punct
    }
}

/// Text, selection and composition.
#[derive(Clone, Debug, Default)]
pub struct TextBuffer {
    /// Content.
    pub text: String,
    /// Selected byte range (empty = caret).
    pub selected: Range<usize>,
    /// The caret sits at the start of the selection.
    pub reversed: bool,
    /// IME composition range (underlined while composing).
    pub marked: Option<Range<usize>>,
    undo_stack: Vec<UndoEntry>,
    redo_stack: Vec<UndoEntry>,
    last_edit: Option<EditKind>,
    marked_origin: Option<UndoEntry>,
}

impl PartialEq for TextBuffer {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
            && self.selected == other.selected
            && self.reversed == other.reversed
            && self.marked == other.marked
    }
}

impl Eq for TextBuffer {}

impl TextBuffer {
    /// A buffer with the caret at the end.
    pub fn new(text: &str) -> Self {
        Self {
            text: text.into(),
            selected: text.len()..text.len(),
            reversed: false,
            marked: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            last_edit: None,
            marked_origin: None,
        }
    }

    fn snapshot(&self) -> UndoEntry {
        UndoEntry {
            text: self.text.clone(),
            selected: self.selected.clone(),
            reversed: self.reversed,
        }
    }

    fn restore(&mut self, entry: UndoEntry) {
        self.text = entry.text;
        let len = self.text.len();
        self.selected = entry.selected.start.min(len)..entry.selected.end.min(len);
        self.reversed = entry.reversed;
        self.marked = None;
        self.marked_origin = None;
        self.last_edit = None;
    }

    fn record_undo(&mut self, snap: UndoEntry, kind: EditKind) {
        self.redo_stack.clear();
        let coalesce = matches!(
            (self.last_edit, kind),
            (Some(EditKind::Insert), EditKind::Insert)
                | (Some(EditKind::Delete), EditKind::Delete)
        );
        if !coalesce || self.undo_stack.is_empty() {
            if self.undo_stack.len() >= MAX_UNDO {
                self.undo_stack.remove(0);
            }
            self.undo_stack.push(snap);
        }
        self.last_edit = Some(kind);
    }

    /// Clears undo and redo history.
    pub fn clear_history(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.last_edit = None;
        self.marked_origin = None;
    }

    /// Undoes the last edit, restoring the previous text and selection.
    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo_stack.pop() else {
            return false;
        };
        let cur = self.snapshot();
        if self.redo_stack.len() >= MAX_UNDO {
            self.redo_stack.remove(0);
        }
        self.redo_stack.push(cur);
        self.restore(prev);
        true
    }

    /// Reapplies the last undone edit.
    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        let cur = self.snapshot();
        if self.undo_stack.len() >= MAX_UNDO {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(cur);
        self.restore(next);
        true
    }
    /// Caret byte offset.
    pub fn cursor(&self) -> usize {
        if self.reversed {
            self.selected.start
        } else {
            self.selected.end
        }
    }
    /// UTF-16 offset → byte offset.
    pub fn from_utf16(&self, off: usize) -> usize {
        let (mut b, mut u) = (0, 0);
        for ch in self.text.chars() {
            if u >= off {
                break;
            }
            u += ch.len_utf16();
            b += ch.len_utf8();
        }
        b
    }
    /// Byte offset → UTF-16 offset.
    pub fn to_utf16(&self, off: usize) -> usize {
        let (mut b, mut u) = (0, 0);
        for ch in self.text.chars() {
            if b >= off {
                break;
            }
            b += ch.len_utf8();
            u += ch.len_utf16();
        }
        u
    }
    /// Range in UTF-16.
    pub fn range_to_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.to_utf16(r.start)..self.to_utf16(r.end)
    }
    /// Range from UTF-16.
    pub fn range_from_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.from_utf16(r.start)..self.from_utf16(r.end)
    }
    /// Length in UTF-16 code units.
    pub fn len_utf16(&self) -> usize {
        self.text.encode_utf16().count()
    }
    /// Previous char boundary.
    pub fn prev_boundary(&self, off: usize) -> usize {
        self.text[..off.min(self.text.len())]
            .char_indices()
            .next_back()
            .map(|(i, _)| i)
            .unwrap_or(0)
    }
    /// Next char boundary.
    pub fn next_boundary(&self, off: usize) -> usize {
        self.text[off.min(self.text.len())..]
            .chars()
            .next()
            .map(|c| off + c.len_utf8())
            .unwrap_or(self.text.len())
    }
    /// Clamps `off` down to a UTF-8 character boundary.
    fn clamp_boundary(&self, off: usize) -> usize {
        let mut i = off.min(self.text.len());
        while i > 0 && !self.text.is_char_boundary(i) {
            i -= 1;
        }
        i
    }
    /// Previous word start (`Ctrl/Opt+Left`, UTF-8 and punctuation aware).
    pub fn prev_word(&self, off: usize) -> usize {
        let mut i = self.clamp_boundary(off);
        if i == 0 {
            return 0;
        }
        // Step over a single newline break immediately to the left.
        if let Some((idx, ch)) = self.text[..i].char_indices().next_back()
            && char_class(ch) == CharClass::Newline
        {
            if ch == '\n'
                && idx > 0
                && self.text[..idx].ends_with('\r')
            {
                return idx - 1;
            }
            return idx;
        }
        while let Some((idx, ch)) = self.text[..i].char_indices().next_back() {
            if char_class(ch) == CharClass::Space {
                i = idx;
            } else {
                break;
            }
        }
        let Some((_, first)) = self.text[..i].char_indices().next_back() else {
            return i;
        };
        let target_class = char_class(first);
        if target_class == CharClass::Newline {
            return i;
        }
        while let Some((idx, ch)) = self.text[..i].char_indices().next_back() {
            if char_class(ch) == target_class {
                i = idx;
            } else {
                break;
            }
        }
        i
    }
    /// Next word end (`Ctrl/Opt+Right`, UTF-8 and punctuation aware).
    pub fn next_word(&self, off: usize) -> usize {
        let mut i = self.clamp_boundary(off);
        let len = self.text.len();
        if i >= len {
            return len;
        }
        if let Some(ch) = self.text[i..].chars().next()
            && char_class(ch) == CharClass::Newline
        {
            if ch == '\r' && self.text[i + 1..].starts_with('\n') {
                return i + 2;
            }
            return i + ch.len_utf8();
        }
        while let Some(ch) = self.text[i..].chars().next() {
            if char_class(ch) == CharClass::Space {
                i += ch.len_utf8();
            } else {
                break;
            }
        }
        let Some(first) = self.text[i..].chars().next() else {
            return i;
        };
        let target_class = char_class(first);
        if target_class == CharClass::Newline {
            return i;
        }
        while let Some(ch) = self.text[i..].chars().next() {
            if char_class(ch) == target_class {
                i += ch.len_utf8();
            } else {
                break;
            }
        }
        i
    }
    /// Word range around `off` for double-click selection.
    pub fn word_range(&self, off: usize) -> Range<usize> {
        let off = self.clamp_boundary(off);
        if self.text.is_empty() {
            return 0..0;
        }
        let anchor = if let Some(ch) = self.text[off..].chars().next() {
            if char_class(ch) == CharClass::Newline && off > 0 {
                self.prev_boundary(off)
            } else {
                off
            }
        } else {
            self.prev_boundary(off)
        };
        let Some(ch) = self.text[anchor..].chars().next() else {
            return off..off;
        };
        let cls = char_class(ch);
        if cls == CharClass::Newline {
            return anchor..anchor;
        }
        let mut start = anchor;
        while let Some((idx, c)) = self.text[..start].char_indices().next_back() {
            if char_class(c) == cls {
                start = idx;
            } else {
                break;
            }
        }
        let mut end = anchor;
        while let Some(c) = self.text[end..].chars().next() {
            if char_class(c) == cls {
                end += c.len_utf8();
            } else {
                break;
            }
        }
        start..end
    }
    /// Hard line range around `off` for triple-click selection.
    pub fn line_range(&self, off: usize) -> Range<usize> {
        let off = self.clamp_boundary(off);
        let start = self.text[..off].rfind('\n').map_or(0, |i| i + 1);
        let end = self.text[off..]
            .find('\n')
            .map_or(self.text.len(), |i| off + i);
        start..end
    }
    /// Moves the caret (collapses the selection).
    pub fn move_to(&mut self, off: usize) {
        let off = off.min(self.text.len());
        self.selected = off..off;
        self.reversed = false;
    }
    /// Extends the selection to `off`.
    pub fn select_to(&mut self, off: usize) {
        let off = off.min(self.text.len());
        if self.reversed {
            self.selected.start = off;
        } else {
            self.selected.end = off;
        }
        if self.selected.end < self.selected.start {
            self.reversed = !self.reversed;
            self.selected = self.selected.end..self.selected.start;
        }
    }
    /// Left arrow.
    pub fn left(&mut self) {
        if self.selected.is_empty() {
            self.move_to(self.prev_boundary(self.cursor()));
        } else {
            self.move_to(self.selected.start);
        }
    }
    /// Right arrow.
    pub fn right(&mut self) {
        if self.selected.is_empty() {
            self.move_to(self.next_boundary(self.selected.end));
        } else {
            self.move_to(self.selected.end);
        }
    }
    /// Select all.
    pub fn select_all(&mut self) {
        self.selected = 0..self.text.len();
        self.reversed = false;
    }
    /// Selected text.
    pub fn selection_text(&self) -> &str {
        &self.text[self.selected.clone()]
    }
    /// Replaces `range` (or the marked range, or the selection) with `new` and ends composition.
    pub fn replace(&mut self, range: Option<Range<usize>>, new: &str) {
        let snap = self.marked_origin.take().unwrap_or_else(|| self.snapshot());
        let r = range
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        let r = r.start.min(self.text.len())..r.end.min(self.text.len());
        let kind = if new.is_empty() && r.end > r.start && self.text[r.clone()].chars().count() == 1 {
            EditKind::Delete
        } else if r.is_empty() && !new.is_empty() && new.chars().count() == 1 && !new.contains('\n') {
            EditKind::Insert
        } else {
            EditKind::Other
        };
        if !(r.is_empty() && new.is_empty()) {
            self.record_undo(snap, kind);
        }
        self.text.replace_range(r.clone(), new);
        let c = r.start + new.len();
        self.selected = c..c;
        self.reversed = false;
        self.marked = None;
    }
    /// Replace without breaking coalesce behavior helper used internally by `replace`.
    pub fn replace_noncoalescing(&mut self, range: Option<Range<usize>>, new: &str) {
        let snap = self.marked_origin.take().unwrap_or_else(|| self.snapshot());
        let r = range
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        let r = r.start.min(self.text.len())..r.end.min(self.text.len());
        if !(r.is_empty() && new.is_empty()) {
            self.record_undo(snap, EditKind::Other);
        }
        self.text.replace_range(r.clone(), new);
        let c = r.start + new.len();
        self.selected = c..c;
        self.reversed = false;
        self.marked = None;
    }
    /// IME composition: replaces and marks `new`; `sel` is the selection inside `new` in UTF-16.
    pub fn replace_and_mark(
        &mut self,
        range: Option<Range<usize>>,
        new: &str,
        sel: Option<Range<usize>>,
    ) {
        if self.marked.is_none() && self.marked_origin.is_none() {
            self.marked_origin = Some(self.snapshot());
        }
        let r = range
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        let r = r.start.min(self.text.len())..r.end.min(self.text.len());
        self.text.replace_range(r.clone(), new);
        self.marked = (!new.is_empty()).then(|| r.start..r.start + new.len());
        let start16 = self.to_utf16(r.start);
        let n16 = new.encode_utf16().count();
        self.selected = match sel {
            Some(s) => {
                self.range_from_utf16(&(start16 + s.start.min(n16)..start16 + s.end.min(n16)))
            }
            None => r.start + new.len()..r.start + new.len(),
        };
        self.reversed = false;
    }
    /// Ends composition, keeping the text.
    pub fn unmark(&mut self) {
        if let Some(snap) = self.marked_origin.take() {
            if snap.text != self.text {
                self.record_undo(snap, EditKind::Other);
            }
        }
        self.marked = None;
    }
    /// Backspace.
    pub fn backspace(&mut self) -> bool {
        if self.selected.is_empty() {
            let p = self.prev_boundary(self.cursor());
            if p == self.cursor() {
                return false;
            }
            self.select_to(p);
        }
        self.replace(None, "");
        true
    }
    /// Delete forward.
    pub fn delete(&mut self) -> bool {
        if self.selected.is_empty() {
            let n = self.next_boundary(self.cursor());
            if n == self.cursor() {
                return false;
            }
            self.select_to(n);
        }
        self.replace(None, "");
        true
    }
    /// Deletes the selection or one word backward (`Ctrl/Opt+Backspace`).
    pub fn delete_word_backward(&mut self) -> bool {
        if self.selected.is_empty() {
            let p = self.prev_word(self.cursor());
            if p == self.cursor() {
                return false;
            }
            self.select_to(p);
        }
        self.replace_noncoalescing(None, "");
        true
    }
    /// Deletes the selection or one word forward (`Ctrl/Opt+Delete`).
    pub fn delete_word_forward(&mut self) -> bool {
        if self.selected.is_empty() {
            let n = self.next_word(self.cursor());
            if n == self.cursor() {
                return false;
            }
            self.select_to(n);
        }
        self.replace_noncoalescing(None, "");
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_and_compose() {
        let mut b = TextBuffer::new("héllo");
        assert_eq!(b.len_utf16(), 5);
        b.left();
        b.backspace();
        assert_eq!(b.text, "hélo");
        b.move_to(0);
        b.right();
        b.right();
        assert_eq!(b.cursor(), 3);
        // compose "にほん" then commit "日本"
        b.move_to(b.text.len());
        b.replace_and_mark(None, "にほ", None);
        assert_eq!(b.marked, Some(5..11));
        b.replace_and_mark(None, "にほん", Some(3..3));
        assert_eq!(b.text, "héloにほん");
        b.replace(None, "日本");
        assert_eq!(b.text, "hélo日本");
        assert!(b.marked.is_none());
        assert_eq!(b.to_utf16(b.text.len()), 6);
        b.select_to(0);
        assert!(b.reversed);
        assert_eq!(b.selection_text(), "hélo日本");
        assert_eq!(TextBuffer::new("ab cd ef").prev_word(5), 3);
        assert_eq!(TextBuffer::new("ab cd ef").next_word(2), 5);
    }

    #[test]
    fn utf8_words_delete_and_undo_redo() {
        let mut b = TextBuffer::new("héllo 世界 foo.bar");
        // Prev word safely crosses UTF-8 punctuation and multi-byte words.
        assert_eq!(b.prev_word(b.text.len()), b.text.len() - 3);
        assert!(b.delete_word_backward());
        assert_eq!(b.text, "héllo 世界 foo.");
        assert!(b.delete_word_backward());
        assert_eq!(b.text, "héllo 世界 foo");
        assert!(b.undo());
        assert_eq!(b.text, "héllo 世界 foo.");
        assert!(b.undo());
        assert_eq!(b.text, "héllo 世界 foo.bar");
        assert!(b.redo());
        assert_eq!(b.text, "héllo 世界 foo.");

        let mut c = TextBuffer::default();
        c.replace(None, "a");
        c.replace(None, "b");
        c.replace(None, "c");
        assert_eq!(c.text, "abc");
        // Single-char inserts coalesce into one undo step.
        assert!(c.undo());
        assert_eq!(c.text, "");
        assert!(!c.undo());
        assert!(c.redo());
        assert_eq!(c.text, "abc");

        // Double-click word_range & triple-click line_range.
        let d = TextBuffer::new("first line\nsecond_word.baz");
        let w = d.word_range(12);
        assert_eq!(&d.text[w], "second_word");
        let l = d.line_range(15);
        assert_eq!(&d.text[l], "second_word.baz");
    }
}
