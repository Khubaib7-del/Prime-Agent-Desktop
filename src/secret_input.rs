//! A masked one-line field for pasting an API key. Oxyn's `ImeInput` draws its text in the clear
//! and copies it out on Ctrl+C, and Pro's `PasswordFieldEl` only draws a value it is handed, so
//! the app keeps this small entity (docs/oxyn-feedback.md): paste (Ctrl+V or the Paste button),
//! typing, Backspace, Ctrl+Backspace to clear, Enter to save, Escape to cancel. It shows dots
//! and the length, never the key, and has no copy or cut.

use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, KeyBinding, KeyDownEvent,
    Render, Window, actions, div, prelude::*, px,
};

use crate::{
    secret::Secret,
    theme::{Palette, radius, text},
};

actions!(secret_input, [Paste, Backspace, Clear, Submit, Cancel]);

const CONTEXT: &str = "SecretInput";
/// Dots drawn before the length takes over.
const MAX_DOTS: usize = 32;

pub fn bind_keys(cx: &mut App) {
    let ctx = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("ctrl-v", Paste, ctx),
        KeyBinding::new("cmd-v", Paste, ctx),
        KeyBinding::new("shift-insert", Paste, ctx),
        KeyBinding::new("backspace", Backspace, ctx),
        KeyBinding::new("ctrl-backspace", Clear, ctx),
        KeyBinding::new("delete", Clear, ctx),
        KeyBinding::new("enter", Submit, ctx),
        KeyBinding::new("escape", Cancel, ctx),
    ]);
}

pub enum SecretEvent {
    Submit,
    Cancel,
}

impl EventEmitter<SecretEvent> for SecretInput {}

pub struct SecretInput {
    focus: FocusHandle,
    value: String,
    placeholder: String,
    palette: Palette,
}

impl SecretInput {
    pub fn new(cx: &mut Context<Self>, placeholder: impl Into<String>, palette: Palette) -> Self {
        Self { focus: cx.focus_handle(), value: String::new(), placeholder: placeholder.into(), palette }
    }

    pub fn set_palette(&mut self, palette: Palette, cx: &mut Context<Self>) {
        self.palette = palette;
        cx.notify();
    }

    /// The typed value as a key, or why it is not one.
    pub fn secret(&self) -> Result<Secret, &'static str> {
        Secret::parse(&self.value)
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        wipe(&mut self.value);
        cx.notify();
    }

    pub fn paste_clipboard(&mut self, cx: &mut Context<Self>) {
        if let Some(mut text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.value.push_str(text.trim());
            wipe(&mut text);
            cx.notify();
        }
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        self.paste_clipboard(cx);
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        self.value.pop();
        cx.notify();
    }

    fn clear_all(&mut self, _: &Clear, _: &mut Window, cx: &mut Context<Self>) {
        self.clear(cx);
    }

    fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(SecretEvent::Submit);
    }

    fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(SecretEvent::Cancel);
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let m = &event.keystroke.modifiers;
        if m.control || m.platform || m.alt || m.function {
            return;
        }
        if let Some(ch) = event.keystroke.key_char.as_deref()
            && !ch.chars().any(char::is_control)
            && self.value.len() < 1024
        {
            self.value.push_str(ch);
            cx.stop_propagation();
            cx.notify();
        }
    }

    /// What the field shows for a value of `n` characters.
    pub fn mask(n: usize) -> String {
        if n <= MAX_DOTS { "•".repeat(n) } else { format!("{} {n} characters", "•".repeat(MAX_DOTS)) }
    }
}

fn wipe(text: &mut String) {
    // SAFETY: zero bytes keep the String valid UTF-8.
    for byte in unsafe { text.as_bytes_mut() } {
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    text.clear();
}

impl Drop for SecretInput {
    fn drop(&mut self) {
        wipe(&mut self.value);
    }
}

impl Focusable for SecretInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SecretInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let focused = self.focus.is_focused(window);
        let n = self.value.chars().count();
        div()
            .id("secret-input")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::clear_all))
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::cancel))
            .on_key_down(cx.listener(Self::key_down))
            .on_click(cx.listener(|input, _, window, cx| {
                window.focus(&input.focus, cx);
            }))
            .flex_1()
            .min_w_0()
            .h(px(34.))
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(2.))
            .rounded(px(radius::CHIP))
            .bg(p.surface)
            .border_1()
            .border_color(if focused { p.muted } else { p.border })
            .cursor_text()
            .text_size(px(text::UI))
            .child(if n == 0 {
                div().text_color(p.subtle).truncate().child(self.placeholder.clone())
            } else {
                div().text_color(p.fg).truncate().child(Self::mask(n))
            })
            .when(focused, |field| field.child(div().w(px(1.5)).h(px(16.)).bg(p.fg)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_never_shows_the_key() {
        assert_eq!(SecretInput::mask(0), "");
        assert_eq!(SecretInput::mask(3), "•••");
        let long = SecretInput::mask(51);
        assert!(long.ends_with(" 51 characters"));
        assert_eq!(long.chars().filter(|c| *c == '•').count(), MAX_DOTS);
    }
}
