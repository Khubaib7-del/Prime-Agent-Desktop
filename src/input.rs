//! `PromptInput`: the composer's multiline text field.
//!
//! The kit's `ImeInput` is single-line (it shapes one line and draws a line break as a space), so the
//! composer needs its own field until the kit grows a wrapped layout. This
//! keeps the kit's editing model, `prime_ui_core::kit::edit::TextBuffer`, and the platform input-handler
//! plumbing `ImeInput` uses (IME composition, selection, clipboard), and adds:
//!
//! - soft-wrapped layout over hard line breaks (`TextSystem::shape_text` with a wrap width);
//! - auto-grow between [`MIN_LINES`] and [`MAX_LINES`] visual lines, measured during layout so the
//!   height is right on the first frame, then scrolling inside the field;
//! - Up / Down move between visual lines, and at the first / last line ask the host to recall
//!   history ([`PromptEvent::RecallPrevious`] / [`PromptEvent::RecallNext`]);
//! - Enter submits, Shift+Enter inserts a line break, pasted line breaks are kept;
//! - `@` mention chips: tokens the host registers ([`PromptInput::set_chips`]) draw on a rounded
//!   fill and Backspace / Delete remove a whole chip; while the host's mention popover is open
//!   ([`PromptInput::set_popup`]) Up, Down, Enter, Tab and Escape go to it
//!   ([`PromptEvent::Popup`]) instead of the text.

use std::ops::Range;

use gpui::{
    App, AvailableSpace, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    GlobalElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PaintQuad, Pixels, Point, Render, ScrollEvent, SharedString, Size, Style,
    TextRun, UTF16Selection, UnderlineStyle, Window, WrappedLine, actions, div, fill, point,
    prelude::*, px, relative, size,
};
use prime_ui_core::kit::edit::TextBuffer;

use crate::theme::Palette;

/// Fewest visual lines the field shows.
pub const MIN_LINES: usize = 2;
/// Most visual lines before the field scrolls.
pub const MAX_LINES: usize = 8;

actions!(
    prime_prompt_input,
    [
        Backspace,
        Delete,
        DeleteWordBackward,
        DeleteWordForward,
        Left,
        Right,
        Up,
        Down,
        WordLeft,
        WordRight,
        SelectLeft,
        SelectRight,
        SelectWordLeft,
        SelectWordRight,
        SelectUp,
        SelectDown,
        SelectHome,
        SelectEnd,
        DocStart,
        DocEnd,
        SelectAll,
        Home,
        End,
        Undo,
        Redo,
        Paste,
        Cut,
        Copy,
        Submit,
        QueueSubmit,
        Newline,
        Complete,
        Dismiss,
    ]
);

const CONTEXT: &str = "PrimePromptInput";

/// Key bindings for [`PromptInput`] (call once at app start).
pub fn bind_keys(cx: &mut App) {
    let ctx = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, ctx),
        KeyBinding::new("delete", Delete, ctx),
        KeyBinding::new("ctrl-backspace", DeleteWordBackward, ctx),
        KeyBinding::new("alt-backspace", DeleteWordBackward, ctx),
        KeyBinding::new("ctrl-delete", DeleteWordForward, ctx),
        KeyBinding::new("alt-delete", DeleteWordForward, ctx),
        KeyBinding::new("left", Left, ctx),
        KeyBinding::new("right", Right, ctx),
        KeyBinding::new("up", Up, ctx),
        KeyBinding::new("down", Down, ctx),
        KeyBinding::new("ctrl-left", WordLeft, ctx),
        KeyBinding::new("ctrl-right", WordRight, ctx),
        KeyBinding::new("alt-left", WordLeft, ctx),
        KeyBinding::new("alt-right", WordRight, ctx),
        KeyBinding::new("shift-left", SelectLeft, ctx),
        KeyBinding::new("shift-right", SelectRight, ctx),
        KeyBinding::new("ctrl-shift-left", SelectWordLeft, ctx),
        KeyBinding::new("alt-shift-left", SelectWordLeft, ctx),
        KeyBinding::new("cmd-shift-left", SelectWordLeft, ctx),
        KeyBinding::new("ctrl-shift-right", SelectWordRight, ctx),
        KeyBinding::new("alt-shift-right", SelectWordRight, ctx),
        KeyBinding::new("cmd-shift-right", SelectWordRight, ctx),
        KeyBinding::new("shift-up", SelectUp, ctx),
        KeyBinding::new("shift-down", SelectDown, ctx),
        KeyBinding::new("shift-home", SelectHome, ctx),
        KeyBinding::new("shift-end", SelectEnd, ctx),
        KeyBinding::new("ctrl-home", DocStart, ctx),
        KeyBinding::new("cmd-up", DocStart, ctx),
        KeyBinding::new("ctrl-end", DocEnd, ctx),
        KeyBinding::new("cmd-down", DocEnd, ctx),
        KeyBinding::new("ctrl-a", SelectAll, ctx),
        KeyBinding::new("cmd-a", SelectAll, ctx),
        KeyBinding::new("home", Home, ctx),
        KeyBinding::new("end", End, ctx),
        KeyBinding::new("ctrl-z", Undo, ctx),
        KeyBinding::new("cmd-z", Undo, ctx),
        KeyBinding::new("ctrl-y", Redo, ctx),
        KeyBinding::new("ctrl-shift-z", Redo, ctx),
        KeyBinding::new("cmd-shift-z", Redo, ctx),
        KeyBinding::new("ctrl-v", Paste, ctx),
        KeyBinding::new("cmd-v", Paste, ctx),
        KeyBinding::new("shift-insert", Paste, ctx),
        KeyBinding::new("ctrl-c", Copy, ctx),
        KeyBinding::new("cmd-c", Copy, ctx),
        KeyBinding::new("ctrl-x", Cut, ctx),
        KeyBinding::new("cmd-x", Cut, ctx),
        KeyBinding::new("enter", Submit, ctx),
        KeyBinding::new("ctrl-enter", QueueSubmit, ctx),
        KeyBinding::new("shift-enter", Newline, ctx),
        KeyBinding::new("tab", Complete, ctx),
        KeyBinding::new("escape", Dismiss, ctx),
    ]);
}

/// What the field tells its host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PromptEvent {
    /// The text changed.
    Changed,
    /// Enter outside an IME composition.
    Submit,
    /// Ctrl+Enter outside an IME composition (explicitly queue prompt while working).
    QueueSubmit,
    /// Paste key pressed (`Shell` handles images, files, tables, large text, or inserts plain text).
    Paste,
    /// Up on the first visual line.
    RecallPrevious,
    /// Down on the last visual line.
    RecallNext,
    /// The caret moved without the text changing.
    Moved,
    /// A key meant for the open mention popover.
    Popup(PopupKey),
}

/// Keys the mention popover takes while it is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupKey {
    Up,
    Down,
    /// Enter.
    Accept,
    /// Tab.
    Complete,
    /// Escape.
    Dismiss,
}

impl EventEmitter<PromptEvent> for PromptInput {}

/// The multiline prompt field.
pub struct PromptInput {
    focus: FocusHandle,
    buf: TextBuffer,
    placeholder: SharedString,
    palette: Palette,
    font_px: f32,
    line_px: f32,
    /// Hard lines as shaped in the last paint, each with its byte start in `buf.text`.
    lines: Vec<(usize, WrappedLine)>,
    bounds: Option<Bounds<Pixels>>,
    /// First visible visual line when the text is taller than [`MAX_LINES`].
    scroll_line: usize,
    /// Keep the caret scrolled into view on the next paint (paused by manual wheel scrolling).
    scroll_follow: bool,
    /// Goal x for Up / Down runs.
    goal_x: Option<Pixels>,
    selecting: bool,
    disabled: bool,
    /// Mention tokens drawn as chips.
    chips: Vec<String>,
    /// The host's mention popover is open.
    popup: bool,
}

impl PromptInput {
    /// A new field (create with `cx.new(|cx| PromptInput::new(cx, "…", palette))`).
    pub fn new(cx: &mut Context<Self>, placeholder: impl Into<SharedString>, palette: Palette) -> Self {
        Self {
            focus: cx.focus_handle(),
            buf: TextBuffer::default(),
            placeholder: placeholder.into(),
            palette,
            font_px: 15.,
            line_px: 22.,
            lines: Vec::new(),
            bounds: None,
            scroll_line: 0,
            scroll_follow: true,
            goal_x: None,
            selecting: false,
            disabled: false,
            chips: Vec::new(),
            popup: false,
        }
    }

    /// Byte offset of the caret.
    pub fn caret(&self) -> usize {
        self.buf.cursor()
    }

    /// Current UTF-8 byte selection range and whether the caret sits at `start` (`reversed`).
    pub fn selection(&self) -> (Range<usize>, bool) {
        (self.buf.selected.clone(), self.buf.reversed)
    }

    /// Restores text, caret, and selection safely without emitting `PromptEvent::Changed` or
    /// `PromptEvent::Submit`. Out-of-bounds or mid-codepoint offsets are clamped cleanly.
    pub fn restore_state(
        &mut self,
        text: &str,
        selected: Range<usize>,
        reversed: bool,
        cx: &mut Context<Self>,
    ) {
        let (norm_sel, norm_rev) =
            pad_core::draft_store::normalize_selection(text, selected, reversed);
        self.buf = TextBuffer::new(text);
        self.buf.selected = norm_sel;
        self.buf.reversed = norm_rev;
        self.buf.marked = None;
        self.goal_x = None;
        self.scroll_line = 0;
        self.scroll_follow = true;
        cx.notify();
    }

    /// An IME composition is in progress.
    pub fn is_composing(&self) -> bool {
        self.composing()
    }

    /// Replaces `range` (bytes) with `text` and puts the caret after it.
    pub fn replace_range(&mut self, range: Range<usize>, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let range = range.start.min(self.buf.text.len())..range.end.min(self.buf.text.len());
        self.edit(Some(range), text, window, cx);
    }

    /// Inserts `text` at the caret (over the selection).
    pub fn insert(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(None, text, window, cx);
    }

    /// The mention tokens to draw as chips.
    pub fn set_chips(&mut self, chips: Vec<String>, cx: &mut Context<Self>) {
        if chips != self.chips {
            self.chips = chips;
            cx.notify();
        }
    }

    /// Routes popover keys to the host while `open`.
    pub fn set_popup(&mut self, open: bool) {
        self.popup = open;
    }

    fn chip_ranges(&self) -> Vec<Range<usize>> {
        if self.chips.is_empty() {
            return Vec::new();
        }
        crate::mention::ranges(&self.buf.text, &self.chips)
    }

    /// Current text.
    pub fn text(&self) -> &str {
        &self.buf.text
    }

    /// Replaces the text, caret at the end.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.buf = TextBuffer::new(text);
        self.goal_x = None;
        self.scroll_line = 0;
        self.scroll_follow = true;
        cx.emit(PromptEvent::Changed);
        cx.notify();
    }

    /// Placeholder text.
    pub fn set_placeholder(&mut self, placeholder: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.placeholder = placeholder.into();
        cx.notify();
    }

    /// Colours.
    pub fn set_palette(&mut self, palette: Palette, cx: &mut Context<Self>) {
        self.palette = palette;
        cx.notify();
    }

    /// Focus handle.
    /// Window x of the character at byte `offset` as last painted (the `@` popover opens
    /// there), or `None` before the first paint.
    pub fn x_of(&self, offset: usize) -> Option<Pixels> {
        let bounds = self.bounds?;
        Some(bounds.left() + self.position_for(offset.min(self.buf.text.len()))?.x)
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    fn composing(&self) -> bool {
        self.buf.marked.is_some()
    }

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.goal_x = None;
        self.scroll_follow = true;
        window.notify_text_input_changed(&self.focus);
        cx.emit(PromptEvent::Changed);
        cx.notify();
    }

    fn moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll_follow = true;
        window.notify_text_selection_changed(&self.focus);
        cx.emit(PromptEvent::Moved);
        cx.notify();
    }

    fn edit(&mut self, range: Option<Range<usize>>, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        self.buf.replace(range, text);
        self.changed(window, cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        // Backspace right after a chip removes the whole chip.
        let cursor = self.buf.cursor();
        if self.buf.selected.is_empty()
            && let Some(chip) = self.chip_ranges().into_iter().find(|r| r.end == cursor)
        {
            self.edit(Some(chip), "", window, cx);
        } else if self.buf.backspace() {
            self.changed(window, cx);
        }
    }
    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        let cursor = self.buf.cursor();
        if self.buf.selected.is_empty()
            && let Some(chip) = self.chip_ranges().into_iter().find(|r| r.start == cursor)
        {
            self.edit(Some(chip), "", window, cx);
        } else if self.buf.delete() {
            self.changed(window, cx);
        }
    }
    fn delete_word_backward(&mut self, _: &DeleteWordBackward, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        if !self.buf.selected.is_empty() {
            self.edit(None, "", window, cx);
            return;
        }
        let cursor = self.buf.cursor();
        let start = self.buf.prev_word(cursor);
        if start == cursor {
            return;
        }
        let mut range = start..cursor;
        for chip in self.chip_ranges() {
            if chip.start < range.end && range.start < chip.end {
                range.start = range.start.min(chip.start);
                range.end = range.end.max(chip.end);
            }
        }
        self.edit(Some(range), "", window, cx);
    }
    fn delete_word_forward(&mut self, _: &DeleteWordForward, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        if !self.buf.selected.is_empty() {
            self.edit(None, "", window, cx);
            return;
        }
        let cursor = self.buf.cursor();
        let end = self.buf.next_word(cursor);
        if end == cursor {
            return;
        }
        let mut range = cursor..end;
        for chip in self.chip_ranges() {
            if chip.start < range.end && range.start < chip.end {
                range.start = range.start.min(chip.start);
                range.end = range.end.max(chip.end);
            }
        }
        self.edit(Some(range), "", window, cx);
    }
    fn popup_key(&mut self, key: PopupKey, cx: &mut Context<Self>) -> bool {
        if self.popup && !self.composing() {
            cx.emit(PromptEvent::Popup(key));
            true
        } else {
            false
        }
    }
    fn complete(&mut self, _: &Complete, _: &mut Window, cx: &mut Context<Self>) {
        if !self.popup_key(PopupKey::Complete, cx) {
            cx.propagate();
        }
    }
    fn dismiss(&mut self, _: &Dismiss, _: &mut Window, cx: &mut Context<Self>) {
        if !self.popup_key(PopupKey::Dismiss, cx) {
            cx.propagate();
        }
    }
    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        self.buf.left();
        self.goal_x = None;
        self.moved(window, cx);
    }
    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        self.buf.right();
        self.goal_x = None;
        self.moved(window, cx);
    }
    fn word_left(&mut self, _: &WordLeft, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.buf.prev_word(self.buf.cursor());
        self.buf.move_to(offset);
        self.goal_x = None;
        self.moved(window, cx);
    }
    fn word_right(&mut self, _: &WordRight, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.buf.next_word(self.buf.cursor());
        self.buf.move_to(offset);
        self.goal_x = None;
        self.moved(window, cx);
    }
    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.buf.prev_boundary(self.buf.cursor());
        self.buf.select_to(offset);
        self.moved(window, cx);
    }
    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.buf.next_boundary(self.buf.cursor());
        self.buf.select_to(offset);
        self.moved(window, cx);
    }
    fn select_word_left(&mut self, _: &SelectWordLeft, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.buf.prev_word(self.buf.cursor());
        self.buf.select_to(offset);
        self.goal_x = None;
        self.moved(window, cx);
    }
    fn select_word_right(&mut self, _: &SelectWordRight, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.buf.next_word(self.buf.cursor());
        self.buf.select_to(offset);
        self.goal_x = None;
        self.moved(window, cx);
    }
    fn select_home(&mut self, _: &SelectHome, window: &mut Window, cx: &mut Context<Self>) {
        let cursor = self.buf.cursor();
        let start = self.buf.text[..cursor].rfind('\n').map_or(0, |i| i + 1);
        self.buf.select_to(start);
        self.goal_x = None;
        self.moved(window, cx);
    }
    fn select_end(&mut self, _: &SelectEnd, window: &mut Window, cx: &mut Context<Self>) {
        let cursor = self.buf.cursor();
        let end = self.buf.text[cursor..]
            .find('\n')
            .map_or(self.buf.text.len(), |i| cursor + i);
        self.buf.select_to(end);
        self.goal_x = None;
        self.moved(window, cx);
    }
    fn doc_start(&mut self, _: &DocStart, window: &mut Window, cx: &mut Context<Self>) {
        self.buf.move_to(0);
        self.goal_x = None;
        self.moved(window, cx);
    }
    fn doc_end(&mut self, _: &DocEnd, window: &mut Window, cx: &mut Context<Self>) {
        self.buf.move_to(self.buf.text.len());
        self.goal_x = None;
        self.moved(window, cx);
    }
    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.buf.select_all();
        self.moved(window, cx);
    }
    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        if !self.disabled && self.buf.undo() {
            self.changed(window, cx);
        }
    }
    fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        if !self.disabled && self.buf.redo() {
            self.changed(window, cx);
        }
    }
    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        let cursor = self.buf.cursor();
        let start = self.buf.text[..cursor].rfind('\n').map_or(0, |i| i + 1);
        self.buf.move_to(start);
        self.goal_x = None;
        self.moved(window, cx);
    }
    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        let cursor = self.buf.cursor();
        let end = self.buf.text[cursor..]
            .find('\n')
            .map_or(self.buf.text.len(), |i| cursor + i);
        self.buf.move_to(end);
        self.goal_x = None;
        self.moved(window, cx);
    }

    fn vertical(&mut self, down: bool, select: bool, window: &mut Window, cx: &mut Context<Self>) {
        let line = px(self.line_px);
        let anchor = if !select && !self.buf.selected.is_empty() {
            if down {
                self.buf.selected.end
            } else {
                self.buf.selected.start
            }
        } else {
            self.buf.cursor()
        };
        let Some(caret) = self.position_for(anchor) else {
            if !select {
                cx.emit(if down {
                    PromptEvent::RecallNext
                } else {
                    PromptEvent::RecallPrevious
                });
            }
            return;
        };
        let total = self.visual_line_count();
        let row = (caret.y / line).floor() as usize;
        if (!down && row == 0) || (down && row + 1 >= total) {
            if select {
                let to = if down { self.buf.text.len() } else { 0 };
                self.buf.select_to(to);
                self.moved(window, cx);
            } else {
                cx.emit(if down {
                    PromptEvent::RecallNext
                } else {
                    PromptEvent::RecallPrevious
                });
            }
            return;
        }
        let x = *self.goal_x.get_or_insert(caret.x);
        let y = if down { caret.y + line * 1.5 } else { caret.y - line * 0.5 };
        let target = self.index_for_local(point(x, y));
        if select {
            self.buf.select_to(target);
        } else {
            self.buf.move_to(target);
        }
        self.moved(window, cx);
    }
    fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        if !self.popup_key(PopupKey::Up, cx) {
            self.vertical(false, false, window, cx);
        }
    }
    fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        if !self.popup_key(PopupKey::Down, cx) {
            self.vertical(true, false, window, cx);
        }
    }
    fn select_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        self.vertical(false, true, window, cx);
    }
    fn select_down(&mut self, _: &SelectDown, window: &mut Window, cx: &mut Context<Self>) {
        self.vertical(true, true, window, cx);
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if !self.disabled {
            cx.emit(PromptEvent::Paste);
        }
    }
    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.buf.selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.buf.selection_text().into()));
        }
    }
    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.buf.selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.buf.selection_text().into()));
            self.edit(None, "", window, cx);
        }
    }
    fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        if !self.composing() && !self.popup_key(PopupKey::Accept, cx) {
            cx.emit(PromptEvent::Submit);
        }
    }
    fn queue_submit(&mut self, _: &QueueSubmit, _: &mut Window, cx: &mut Context<Self>) {
        if !self.composing() && !self.popup_key(PopupKey::Accept, cx) {
            cx.emit(PromptEvent::QueueSubmit);
        }
    }
    fn newline(&mut self, _: &Newline, window: &mut Window, cx: &mut Context<Self>) {
        if !self.composing() {
            self.edit(None, "\n", window, cx);
        }
    }

    // ── geometry over the last shaped layout ──

    fn visual_line_count(&self) -> usize {
        self.lines
            .iter()
            .map(|(_, line)| line.wrap_boundaries().len() + 1)
            .sum::<usize>()
            .max(1)
    }

    /// Caret position for a byte offset, relative to the top of the text (unscrolled).
    fn position_for(&self, offset: usize) -> Option<Point<Pixels>> {
        let line = px(self.line_px);
        let mut top = px(0.);
        for (index, (start, shaped)) in self.lines.iter().enumerate() {
            let end = start + shaped.len();
            let last = index + 1 == self.lines.len();
            if offset <= end || last {
                let local = offset.saturating_sub(*start).min(shaped.len());
                let p = shaped.position_for_index(local, line)?;
                return Some(point(p.x, top + p.y));
            }
            top += line * (shaped.wrap_boundaries().len() + 1) as f32;
        }
        None
    }

    /// Byte offset for a point relative to the top-left of the text (unscrolled).
    fn index_for_local(&self, p: Point<Pixels>) -> usize {
        let line = px(self.line_px);
        let mut top = px(0.);
        for (index, (start, shaped)) in self.lines.iter().enumerate() {
            let height = line * (shaped.wrap_boundaries().len() + 1) as f32;
            let last = index + 1 == self.lines.len();
            if p.y < top + height || last {
                let local = point(p.x.max(px(0.)), (p.y - top).max(px(0.)).min(height - px(1.)));
                let i = match shaped.closest_index_for_position(local, line) {
                    Ok(i) | Err(i) => i,
                };
                return (start + i).min(self.buf.text.len());
            }
            top += height;
        }
        self.buf.text.len()
    }

    fn index_at(&self, position: Point<Pixels>) -> usize {
        let Some(bounds) = self.bounds else {
            return self.buf.text.len();
        };
        let line = px(self.line_px);
        let local = point(
            position.x - bounds.left(),
            position.y - bounds.top() + line * self.scroll_line as f32,
        );
        self.index_for_local(local)
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.selecting = true;
        let index = self.index_at(event.position);
        if event.click_count >= 3 {
            let r = self.buf.line_range(index);
            self.buf.move_to(r.start);
            self.buf.select_to(r.end);
        } else if event.click_count == 2 {
            let r = self.buf.word_range(index);
            self.buf.move_to(r.start);
            self.buf.select_to(r.end);
        } else if event.modifiers.shift {
            self.buf.select_to(index);
        } else {
            self.buf.move_to(index);
        }
        self.goal_x = None;
        self.moved(window, cx);
    }
    fn scroll_wheel(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(bounds) = self.bounds else { return };
        let line = px(self.line_px);
        let visible = (bounds.size.height / line).floor().max(1.) as usize;
        let max_scroll = self.visual_line_count().saturating_sub(visible);
        if max_scroll == 0 {
            return;
        }
        let delta_y = event.delta.pixel_delta(line).y;
        let lines = (-f32::from(delta_y) / self.line_px).round() as isize;
        if lines == 0 {
            return;
        }
        let next = (self.scroll_line as isize + lines).clamp(0, max_scroll as isize) as usize;
        if next != self.scroll_line {
            self.scroll_line = next;
            self.scroll_follow = false;
            cx.notify();
        }
    }
    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }
    fn mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.selecting {
            let index = self.index_at(event.position);
            self.buf.select_to(index);
            self.moved(window, cx);
        }
    }
}

/// Visual line count for `text` shaped at `wrap` width (shared by measure and paint).
fn shape(
    text: &str,
    font_px: f32,
    runs: &[TextRun],
    wrap: Option<Pixels>,
    window: &Window,
) -> Vec<(usize, WrappedLine)> {
    let mut out = Vec::new();
    let shown: SharedString = if text.is_empty() { " ".into() } else { text.to_string().into() };
    let Ok(lines) = window
        .text_system()
        .shape_text(shown.clone(), px(font_px), runs, wrap, None)
    else {
        return out;
    };
    let mut start = 0;
    for line in lines {
        let len = line.len();
        out.push((start, line));
        start += len + 1;
    }
    out
}

fn runs_for(input: &PromptInput, text_len: usize, window: &Window) -> Vec<TextRun> {
    let style = window.text_style();
    let color = input.palette.fg;
    let base = TextRun {
        len: text_len.max(1),
        font: style.font(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    match input.buf.marked.as_ref() {
        Some(marked) if text_len > 0 => [
            TextRun { len: marked.start, ..base.clone() },
            TextRun {
                len: marked.end - marked.start,
                underline: Some(UnderlineStyle {
                    color: Some(color),
                    thickness: px(1.),
                    wavy: false,
                }),
                ..base.clone()
            },
            TextRun { len: text_len - marked.end, ..base },
        ]
        .into_iter()
        .filter(|run| run.len > 0)
        .collect(),
        _ => vec![base],
    }
}

struct PromptElement {
    input: Entity<PromptInput>,
}

struct Prepaint {
    placeholder: Option<gpui::ShapedLine>,
    selections: Vec<PaintQuad>,
    chips: Vec<PaintQuad>,
    cursor: Option<PaintQuad>,
    origin: Point<Pixels>,
}

impl Element for PromptElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let input = self.input.read(cx);
        let text = input.buf.text.clone();
        let font_px = input.font_px;
        let line_px = input.line_px;
        let runs = runs_for(input, text.len(), window);
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let id = window.request_measured_layout(style, move |known, available, window, _| {
            let wrap = known.width.or(match available.width {
                AvailableSpace::Definite(width) => Some(width),
                _ => None,
            });
            let lines = shape(&text, font_px, &runs, wrap, window);
            let count: usize = lines
                .iter()
                .map(|(_, line)| line.wrap_boundaries().len() + 1)
                .sum();
            Size {
                width: wrap.unwrap_or(px(320.)),
                height: px(line_px * count.clamp(MIN_LINES, MAX_LINES) as f32),
            }
        });
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Prepaint {
        let (text, font_px, line_px) = {
            let input = self.input.read(cx);
            (input.buf.text.clone(), input.font_px, input.line_px)
        };
        let runs = runs_for(self.input.read(cx), text.len(), window);
        let lines = shape(&text, font_px, &runs, Some(bounds.size.width), window);
        let placeholder = text.is_empty().then(|| {
            let input = self.input.read(cx);
            let style = window.text_style();
            let shown = input.placeholder.clone();
            let run = TextRun {
                len: shown.len(),
                font: style.font(),
                color: input.palette.subtle,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window
                .text_system()
                .shape_line(shown, px(font_px), &[run], None)
        });
        self.input.update(cx, |input, _| {
            input.lines = lines;
            input.bounds = Some(bounds);
            // Keep the caret's visual line inside the visible window.
            let line = px(line_px);
            let visible = (bounds.size.height / line).floor().max(1.) as usize;
            if input.scroll_follow
                && let Some(caret) = input.position_for(input.buf.cursor())
            {
                let row = (caret.y / line).floor() as usize;
                if row < input.scroll_line {
                    input.scroll_line = row;
                } else if row >= input.scroll_line + visible {
                    input.scroll_line = row + 1 - visible;
                }
            }
            let max_scroll = input.visual_line_count().saturating_sub(visible);
            input.scroll_line = input.scroll_line.min(max_scroll);
        });
        let input = self.input.read(cx);
        let line = px(line_px);
        let origin = point(bounds.left(), bounds.top() - line * input.scroll_line as f32);
        // Mention chips: a rounded fill behind each token, one per visual row it spans.
        let mut chips = Vec::new();
        for range in input.chip_ranges() {
            if let (Some(a), Some(b)) = (input.position_for(range.start), input.position_for(range.end)) {
                let rows_a = (a.y / line).floor() as i32;
                let rows_b = (b.y / line).floor() as i32;
                for row in rows_a..=rows_b {
                    let top = line * row as f32;
                    let x0 = if row == rows_a { a.x } else { px(0.) };
                    let x1 = if row == rows_b { b.x } else { bounds.size.width };
                    if x1 > x0 {
                        chips.push(
                            fill(
                                Bounds::from_corners(
                                    point(origin.x + x0 - px(3.), origin.y + top + px(1.)),
                                    point(origin.x + x1 + px(3.), origin.y + top + line - px(1.)),
                                ),
                                input.palette.card,
                            )
                            .corner_radii(px(6.)),
                        );
                    }
                }
            }
        }
        let mut selections = Vec::new();
        let mut cursor = None;
        if input.buf.selected.is_empty() {
            if let Some(p) = input.position_for(input.buf.cursor()) {
                cursor = Some(fill(
                    Bounds::new(point(origin.x + p.x, origin.y + p.y + px(2.)), size(px(1.5), line - px(4.))),
                    input.palette.fg,
                ));
            }
        } else {
            // One quad per visual row the selection crosses.
            let range = input.buf.selected.clone();
            if let (Some(a), Some(b)) = (input.position_for(range.start), input.position_for(range.end)) {
                let rows_a = (a.y / line).floor() as i32;
                let rows_b = (b.y / line).floor() as i32;
                for row in rows_a..=rows_b {
                    let top = line * row as f32;
                    let x0 = if row == rows_a { a.x } else { px(0.) };
                    let x1 = if row == rows_b { b.x } else { bounds.size.width };
                    if x1 > x0 {
                        selections.push(fill(
                            Bounds::from_corners(
                                point(origin.x + x0, origin.y + top),
                                point(origin.x + x1, origin.y + top + line),
                            ),
                            input.palette.selection,
                        ));
                    }
                }
            }
        }
        Prepaint {
            placeholder,
            selections,
            chips,
            cursor,
            origin,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepaint: &mut Prepaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.input.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.input.clone()), cx);
        let line = px(self.input.read(cx).line_px);
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            for quad in prepaint.chips.drain(..).chain(prepaint.selections.drain(..)) {
                window.paint_quad(quad);
            }
            if let Some(placeholder) = prepaint.placeholder.take() {
                let _ = placeholder.paint(bounds.origin, line, gpui::TextAlign::Left, None, window, cx);
            } else {
                let lines = self.input.update(cx, |input, _| std::mem::take(&mut input.lines));
                let mut top = prepaint.origin.y;
                for (_, shaped) in &lines {
                    let rows = shaped.wrap_boundaries().len() + 1;
                    let _ = shaped.paint(
                        point(prepaint.origin.x, top),
                        line,
                        gpui::TextAlign::Left,
                        Some(bounds),
                        window,
                        cx,
                    );
                    top += line * rows as f32;
                }
                self.input.update(cx, |input, _| input.lines = lines);
            }
            if focus.is_focused(window)
                && let Some(cursor) = prepaint.cursor.take()
            {
                window.paint_quad(cursor);
            }
        });
    }
}

impl EntityInputHandler for PromptInput {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.buf.range_from_utf16(&range);
        actual.replace(self.buf.range_to_utf16(&range));
        Some(self.buf.text[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.buf.range_to_utf16(&self.buf.selected),
            reversed: self.buf.reversed,
        })
    }

    fn set_selected_text_range(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.buf.selected = self.buf.range_from_utf16(&range);
        self.buf.reversed = false;
        self.moved(window, cx);
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.buf.len_utf16())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.buf.marked.as_ref().map(|range| self.buf.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.buf.unmark();
        self.changed(window, cx);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range.map(|range| self.buf.range_from_utf16(&range));
        self.edit(range, text, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.disabled {
            return;
        }
        let range = range.map(|range| self.buf.range_from_utf16(&range));
        self.buf.replace_and_mark(range, text, selection);
        self.changed(window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.buf.range_from_utf16(&range);
        let line = px(self.line_px);
        let scroll = line * self.scroll_line as f32;
        let a = self.position_for(range.start)?;
        let b = self.position_for(range.end)?;
        Some(Bounds::from_corners(
            point(bounds.left() + a.x, bounds.top() + a.y - scroll),
            point(bounds.left() + b.x.max(a.x), bounds.top() + b.y - scroll + line),
        ))
    }

    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let index = self.index_at(p);
        Some(self.buf.to_utf16(index))
    }
}

impl Render for PromptInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_word_backward))
            .on_action(cx.listener(Self::delete_word_forward))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::doc_start))
            .on_action(cx.listener(Self::doc_end))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::queue_submit))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::complete))
            .on_action(cx.listener(Self::dismiss))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_scroll(cx.listener(Self::scroll_wheel))
            .w_full()
            .text_size(px(self.font_px))
            .line_height(px(self.line_px))
            .text_color(self.palette.fg)
            .child(PromptElement { input: cx.entity() })
    }
}

impl Focusable for PromptInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

