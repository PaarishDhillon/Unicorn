use gpui::prelude::*;
use gpui::{
    App, Context, CursorStyle, EventEmitter, FocusHandle, Focusable, KeyDownEvent, MouseButton,
    SharedString, Window, div, px, rgb,
};

/// Events a TextField emits for its owner (composer submit / typing signals).
pub enum TextFieldEvent {
    EnterPressed,
    Changed,
}

impl EventEmitter<TextFieldEvent> for TextField {}

use crate::theme;

/// Minimal single-line text field adapted from the GPUI `input.rs` example
/// pattern (focus handle + key actions + mouse focus). Phase 0 scope:
/// typing/backspace and focus rings. IME marked-text support from the full
/// `input.rs` example is ported in the chat-composer phase.
pub struct TextField {
    focus_handle: FocusHandle,
    id: &'static str,
    content: String,
    placeholder: SharedString,
    masked: bool,
}

impl TextField {
    pub fn new(
        cx: &mut Context<Self>,
        id: &'static str,
        initial: &str,
        placeholder: &str,
        masked: bool,
    ) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            id,
            content: initial.to_string(),
            placeholder: placeholder.into(),
            masked,
        }
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if !self.content.is_empty() {
            self.content.clear();
            cx.emit(TextFieldEvent::Changed);
            cx.notify();
        }
    }

    fn on_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.content.clone();
        match event.keystroke.key.as_str() {
            "backspace" => {
                self.content.pop();
            }
            "enter" => {
                cx.emit(TextFieldEvent::EnterPressed);
            }
            "tab" | "escape" => {}
            _ => {
                if let Some(ch) = &event.keystroke.key_char {
                    if ch.chars().all(|c| !c.is_control()) {
                        self.content.push_str(ch);
                    }
                }
            }
        }
        if self.content != before {
            cx.emit(TextFieldEvent::Changed);
        }
        cx.notify();
    }
}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        let (display, color) = if self.content.is_empty() {
            (self.placeholder.clone(), rgb(theme::TEXT_PLACEHOLDER))
        } else if self.masked {
            (
                SharedString::from("•".repeat(self.content.chars().count())),
                rgb(theme::TEXT_BODY),
            )
        } else {
            (
                SharedString::from(self.content.clone()),
                rgb(theme::TEXT_BODY),
            )
        };

        div()
            .id(self.id)
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    window.focus(&this.focus_handle, cx);
                }),
            )
            .on_key_down(cx.listener(Self::on_key_down))
            .w_full()
            .rounded_md()
            .border_1()
            .border_color(if focused { rgb(theme::ACCENT) } else { rgb(0x111214) })
            .bg(rgb(theme::BG_INPUT))
            .px_3()
            .py_2()
            .text_size(px(14.0))
            .text_color(color)
            .child(if focused {
                format!("{display}▏")
            } else {
                display.to_string()
            })
    }
}
