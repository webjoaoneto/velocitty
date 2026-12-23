//! Single-line text input widget.

use crate::app_state::{CopyAction, PasteAction, SelectAllAction};
use std::ops::Range;

use gpui::{
    Bounds, ClipboardItem, Context, ElementInputHandler, EntityInputHandler, FocusHandle,
    Focusable, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, ShapedLine, SharedString, TextAlign, TextRun, UTF16Selection, UnderlineStyle,
    Window, canvas, div, fill, point, prelude::*, px,
};

use crate::fonts::ui_font;

pub struct TextInput {
    pub focus_handle: FocusHandle,
    pub text: String,
    pub placeholder: SharedString,
    pub selected_range: Range<usize>,
    marked_range: Option<Range<usize>>,
    selection_reversed: bool,
    is_selecting: bool,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    pub text_color: Hsla,
    pub muted_color: Hsla,
    pub bg_color: Hsla,
    pub border_color: Hsla,
    pub focus_border_color: Hsla,
    pub selection_color: Hsla,
    pub error: bool,
    on_change: Option<Box<dyn Fn(&str, &mut Window, &mut Context<Self>)>>,
    on_submit: Option<Box<dyn Fn(&str, bool, &mut Window, &mut Context<Self>)>>,
    on_escape: Option<Box<dyn Fn(&mut Window, &mut Context<Self>)>>,
}

impl TextInput {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            text: String::new(),
            placeholder: placeholder.into(),
            selected_range: 0..0,
            marked_range: None,
            selection_reversed: false,
            is_selecting: false,
            last_layout: None,
            last_bounds: None,
            text_color: gpui::white(),
            muted_color: gpui::white().opacity(0.45),
            bg_color: gpui::black().opacity(0.25),
            border_color: gpui::white().opacity(0.18),
            focus_border_color: gpui::blue(),
            selection_color: gpui::blue().opacity(0.35),
            error: false,
            on_change: None,
            on_submit: None,
            on_escape: None,
        }
    }

    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.text = text.into();
        let len = self.text.len();
        self.selected_range = len..len;
        self
    }

    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.text = text.into();
        let len = self.text.len();
        self.selected_range = 0..len;
        self.marked_range = None;
        self.selection_reversed = false;
        cx.notify();
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selected_range = 0..self.text.len();
        self.selection_reversed = false;
        cx.notify();
    }

    pub fn copy_selection(&self, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            let s = self.text[self.selected_range.clone()].to_string();
            cx.write_to_clipboard(ClipboardItem::new_string(s));
        }
    }

    pub fn paste_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = cx.read_from_clipboard()
            && let Some(text) = item.text()
        {
            let single_line = text.replace(['\r', '\n'], " ");
            self.replace_selection(&single_line, window, cx);
        }
    }

    pub fn on_change(
        mut self,
        f: impl Fn(&str, &mut Window, &mut Context<Self>) + 'static,
    ) -> Self {
        self.on_change = Some(Box::new(f));
        self
    }

    pub fn on_submit(
        mut self,
        f: impl Fn(&str, bool, &mut Window, &mut Context<Self>) + 'static,
    ) -> Self {
        self.on_submit = Some(Box::new(f));
        self
    }

    pub fn on_escape(mut self, f: impl Fn(&mut Window, &mut Context<Self>) + 'static) -> Self {
        self.on_escape = Some(Box::new(f));
        self
    }

    pub fn apply_colors(
        &mut self,
        text_color: Hsla,
        bg_color: Hsla,
        border_color: Hsla,
        focus_border_color: Hsla,
    ) {
        self.text_color = text_color;
        self.muted_color = text_color.opacity(0.45);
        self.bg_color = bg_color;
        self.border_color = border_color;
        self.focus_border_color = focus_border_color;
        self.selection_color = focus_border_color.opacity(0.35);
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn prev_char_boundary(&self, offset: usize) -> usize {
        if offset == 0 {
            return 0;
        }
        let mut idx = offset.min(self.text.len()) - 1;
        while idx > 0 && !self.text.is_char_boundary(idx) {
            idx -= 1;
        }
        idx
    }

    fn next_char_boundary(&self, offset: usize) -> usize {
        let len = self.text.len();
        if offset >= len {
            return len;
        }
        let mut idx = offset + 1;
        while idx < len && !self.text.is_char_boundary(idx) {
            idx += 1;
        }
        idx
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;
        for ch in self.text.chars() {
            if utf16_count >= offset {
                break;
            }
            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }
        utf8_offset
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;
        for ch in self.text.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += ch.len_utf8();
            utf16_offset += ch.len_utf16();
        }
        utf16_offset
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }

    fn notify_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(cb) = self.on_change.take() {
            cb(&self.text, window, cx);
            self.on_change = Some(cb);
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let clamped = offset.min(self.text.len());
        self.selected_range = clamped..clamped;
        self.marked_range = None;
        self.selection_reversed = false;
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let offset = offset.min(self.text.len());
        self.marked_range = None;
        if self.selection_reversed {
            self.selected_range.start = offset;
        } else {
            self.selected_range.end = offset;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        cx.notify();
    }

    fn replace_selection(
        &mut self,
        replacement: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let start = self.selected_range.start.min(self.text.len());
        let end = self.selected_range.end.min(self.text.len());
        self.text.replace_range(start..end, replacement);
        let new_pos = start + replacement.len();
        self.selected_range = new_pos..new_pos;
        self.marked_range = None;
        self.selection_reversed = false;
        self.notify_change(window, cx);
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.text.is_empty() {
            return 0;
        }
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return self.text.len();
        };
        if position.x <= bounds.left() {
            return 0;
        }
        line.closest_index_for_x(position.x - bounds.left())
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_handle.focus(window, cx);
        self.is_selecting = true;
        let idx = self.index_for_mouse_position(event.position);
        if event.modifiers.shift {
            self.select_to(idx, cx);
        } else {
            self.move_to(idx, cx);
        }
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting {
            let idx = self.index_for_mouse_position(event.position);
            self.select_to(idx, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, _cx: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let secondary = if cfg!(target_os = "macos") {
            ks.modifiers.platform
        } else {
            ks.modifiers.control
        };

        if secondary {
            match ks.key.as_str() {
                "a" => {
                    cx.stop_propagation();
                    self.select_all(cx);
                    return;
                }
                "c" => {
                    cx.stop_propagation();
                    self.copy_selection(cx);
                    return;
                }
                "x" => {
                    cx.stop_propagation();
                    self.copy_selection(cx);
                    if !self.selected_range.is_empty() {
                        self.replace_selection("", window, cx);
                    }
                    return;
                }
                "v" => {
                    cx.stop_propagation();
                    self.paste_clipboard(window, cx);
                    return;
                }
                "left" if cfg!(target_os = "macos") => {
                    cx.stop_propagation();
                    if ks.modifiers.shift {
                        self.select_to(0, cx);
                    } else {
                        self.move_to(0, cx);
                    }
                    return;
                }
                "right" if cfg!(target_os = "macos") => {
                    cx.stop_propagation();
                    let len = self.text.len();
                    if ks.modifiers.shift {
                        self.select_to(len, cx);
                    } else {
                        self.move_to(len, cx);
                    }
                    return;
                }
                "backspace" if cfg!(target_os = "macos") => {
                    cx.stop_propagation();
                    if self.selected_range.is_empty() {
                        let cursor = self.cursor_offset();
                        self.selected_range = 0..cursor;
                    }
                    self.replace_selection("", window, cx);
                    return;
                }
                _ => return,
            }
        }

        match ks.key.as_str() {
            "escape" => {
                if let Some(cb) = self.on_escape.take() {
                    cx.stop_propagation();
                    cb(window, cx);
                    self.on_escape = Some(cb);
                }
            }
            "enter" => {
                if let Some(cb) = self.on_submit.take() {
                    cx.stop_propagation();
                    cb(&self.text, ks.modifiers.shift, window, cx);
                    self.on_submit = Some(cb);
                }
            }
            "tab" => {}
            "backspace" => {
                cx.stop_propagation();
                if self.selected_range.is_empty() {
                    let prev = self.prev_char_boundary(self.cursor_offset());
                    self.selected_range = prev..self.cursor_offset();
                }
                self.replace_selection("", window, cx);
            }
            "delete" => {
                cx.stop_propagation();
                if self.selected_range.is_empty() {
                    let next = self.next_char_boundary(self.cursor_offset());
                    self.selected_range = self.cursor_offset()..next;
                }
                self.replace_selection("", window, cx);
            }
            "left" => {
                cx.stop_propagation();
                if ks.modifiers.shift {
                    let prev = self.prev_char_boundary(self.cursor_offset());
                    self.select_to(prev, cx);
                } else if self.selected_range.is_empty() {
                    let prev = self.prev_char_boundary(self.cursor_offset());
                    self.move_to(prev, cx);
                } else {
                    self.move_to(self.selected_range.start, cx);
                }
            }
            "right" => {
                cx.stop_propagation();
                if ks.modifiers.shift {
                    let next = self.next_char_boundary(self.cursor_offset());
                    self.select_to(next, cx);
                } else if self.selected_range.is_empty() {
                    let next = self.next_char_boundary(self.cursor_offset());
                    self.move_to(next, cx);
                } else {
                    self.move_to(self.selected_range.end, cx);
                }
            }
            "home" => {
                cx.stop_propagation();
                if ks.modifiers.shift {
                    self.select_to(0, cx);
                } else {
                    self.move_to(0, cx);
                }
            }
            "end" => {
                cx.stop_propagation();
                let len = self.text.len();
                if ks.modifiers.shift {
                    self.select_to(len, cx);
                } else {
                    self.move_to(len, cx);
                }
            }
            _ => {}
        }
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.text[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_range = self.range_from_utf16(&range_utf16);
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.text.encode_utf16().count())
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        let start = range.start.min(self.text.len());
        let end = range.end.min(self.text.len());

        self.text.replace_range(start..end, new_text);
        let new_pos = start + new_text.len();
        self.selected_range = new_pos..new_pos;
        self.selection_reversed = false;
        self.marked_range = None;
        self.notify_change(window, cx);
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        let start = range.start.min(self.text.len());
        let end = range.end.min(self.text.len());

        self.text.replace_range(start..end, new_text);
        if !new_text.is_empty() {
            self.marked_range = Some(start..start + new_text.len());
        } else {
            self.marked_range = None;
        }
        let insertion_start_utf16 = self.offset_to_utf16(start);
        let inserted_length_utf16 = new_text.encode_utf16().count();
        self.selected_range = new_selected_range_utf16
            .map(|selected| {
                self.range_from_utf16(
                    &(insertion_start_utf16 + selected.start.min(inserted_length_utf16)
                        ..insertion_start_utf16 + selected.end.min(inserted_length_utf16)),
                )
            })
            .unwrap_or_else(|| start + new_text.len()..start + new_text.len());
        self.selection_reversed = false;

        self.notify_change(window, cx);
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let last_layout = self.last_layout.as_ref()?;
        if last_layout.text != self.text {
            return None;
        }
        let range = self.range_from_utf16(&range_utf16);
        Some(Bounds::from_corners(
            point(
                bounds.left() + last_layout.x_for_index(range.start),
                bounds.top(),
            ),
            point(
                bounds.left() + last_layout.x_for_index(range.end),
                bounds.bottom(),
            ),
        ))
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range_utf16, bounds, window, cx)
            .into_iter()
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let line_point = self.last_bounds?.localize(&position)?;
        let last_layout = self.last_layout.as_ref()?;
        if last_layout.text != self.text {
            return None;
        }
        let utf8_index = last_layout.closest_index_for_x(line_point.x);
        Some(self.offset_to_utf16(utf8_index))
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        let border = if self.error {
            gpui::red()
        } else if focused {
            self.focus_border_color
        } else {
            self.border_color
        };

        let display_text: SharedString = if self.text.is_empty() {
            self.placeholder.clone()
        } else {
            self.text.clone().into()
        };
        let is_placeholder = self.text.is_empty();
        let text_color = if is_placeholder {
            self.muted_color
        } else {
            self.text_color
        };
        let selection_color = self.selection_color;
        let selected_range = self.selected_range.clone();
        let marked_range = self.marked_range.clone();
        let cursor_offset = self.cursor_offset();
        let cursor_color = self.text_color;
        let focus_handle = self.focus_handle.clone();
        let entity = cx.entity().clone();
        let paint_entity = entity.clone();

        div()
            .id("text-input")
            .track_focus(&self.focus_handle)
            .key_context("TextInput")
            .on_action(cx.listener(|this, _: &SelectAllAction, _, cx| {
                cx.stop_propagation();
                this.select_all(cx);
            }))
            .on_action(cx.listener(|this, _: &CopyAction, _, cx| {
                cx.stop_propagation();
                this.copy_selection(cx);
            }))
            .on_action(cx.listener(|this, _: &PasteAction, window, cx| {
                cx.stop_propagation();
                this.paste_clipboard(window, cx);
            }))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .cursor_text()
            .h(px(30.0))
            .px_2p5()
            .flex()
            .items_center()
            .rounded_md()
            .bg(self.bg_color)
            .border_1()
            .border_color(border)
            .overflow_hidden()
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let font_size = px(13.0);
                        let mut runs = Vec::new();
                        if !is_placeholder
                            && let Some(marked) = marked_range.as_ref()
                            && marked.start < marked.end
                            && marked.end <= display_text.len()
                        {
                            if marked.start > 0 {
                                runs.push(TextRun {
                                    len: marked.start,
                                    font: ui_font(),
                                    color: text_color,
                                    background_color: None,
                                    underline: None,
                                    strikethrough: None,
                                });
                            }
                            runs.push(TextRun {
                                len: marked.end - marked.start,
                                font: ui_font(),
                                color: text_color,
                                background_color: None,
                                underline: Some(UnderlineStyle {
                                    color: Some(text_color),
                                    thickness: px(1.0),
                                    wavy: false,
                                }),
                                strikethrough: None,
                            });
                            if marked.end < display_text.len() {
                                runs.push(TextRun {
                                    len: display_text.len() - marked.end,
                                    font: ui_font(),
                                    color: text_color,
                                    background_color: None,
                                    underline: None,
                                    strikethrough: None,
                                });
                            }
                        } else {
                            runs.push(TextRun {
                                len: display_text.len(),
                                font: ui_font(),
                                color: text_color,
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            });
                        }
                        let shaped = window.text_system().shape_line(
                            display_text.clone(),
                            font_size,
                            &runs,
                            None,
                        );
                        entity.update(cx, |this, _| {
                            this.last_layout = Some(shaped.clone());
                            this.last_bounds = Some(bounds);
                        });
                        shaped
                    },
                    move |bounds, shaped, window, cx| {
                        window.handle_input(
                            &focus_handle,
                            ElementInputHandler::new(bounds, paint_entity.clone()),
                            cx,
                        );
                        let line_height = px(18.0);
                        let origin = Point::new(
                            bounds.left(),
                            bounds.top() + (bounds.size.height - line_height) * 0.5,
                        );
                        if !is_placeholder && !selected_range.is_empty() && focused {
                            let x1 = shaped.x_for_index(selected_range.start);
                            let x2 = shaped.x_for_index(selected_range.end);
                            window.paint_quad(fill(
                                Bounds::from_corners(
                                    Point::new(origin.x + x1, origin.y),
                                    Point::new(origin.x + x2, origin.y + line_height),
                                ),
                                selection_color,
                            ));
                        }
                        let _ =
                            shaped.paint(origin, line_height, TextAlign::Left, None, window, cx);
                        if focused {
                            let cursor_x = if is_placeholder {
                                px(0.0)
                            } else {
                                shaped.x_for_index(cursor_offset)
                            };
                            window.paint_quad(fill(
                                Bounds::new(
                                    Point::new(origin.x + cursor_x, origin.y + px(1.0)),
                                    gpui::size(px(1.5), line_height - px(2.0)),
                                ),
                                cursor_color,
                            ));
                        }
                    },
                )
                .size_full(),
            )
    }
}
