// Adapted from GPUI 0.3 examples/input.rs, Copyright Zed Industries. See LICENSE-GPUI.

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, GlobalElementId, KeyBinding, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ShapedLine,
    SharedString, Style, TextRun, UTF16Selection, UnderlineStyle, Window, actions, div, fill,
    point, prelude::*, px, relative, size,
};

use unicode_segmentation::*;

actions!(
    text_input,
    [
        SelectAll,
        Undo,
        Redo,
        ShowCharacterPalette,
        Paste,
        Cut,
        Copy,
        Quit,
    ]
);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Start,
    End,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Move,
    Select,
    Erase,
}
#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(no_json)]
struct Edit(Motion, Mode);

fn destination(text: &str, pos: usize, motion: Motion) -> usize {
    use Motion::*;
    match motion {
        Start => 0,
        End => text.len(),
        Left => text[..pos]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i),
        Right => text[pos..]
            .graphemes(true)
            .next()
            .map_or(text.len(), |g| pos + g.len()),
        WordLeft => text[..pos]
            .split_word_bound_indices()
            .rev()
            .find(|(_, word)| is_word(word))
            .map_or(0, |(i, _)| i),
        WordRight => text[pos..]
            .split_word_bound_indices()
            .find(|(_, word)| is_word(word))
            .map_or(text.len(), |(i, word)| pos + i + word.len()),
    }
}
fn is_word(segment: &str) -> bool {
    segment
        .chars()
        .any(|c| c.is_alphanumeric() || c == '_' || c >= '\u{1f000}')
}

#[derive(Clone)]
struct Snapshot {
    text: SharedString,
    selection: Range<usize>,
    reversed: bool,
}
#[derive(Default)]
struct History {
    undo: std::collections::VecDeque<Snapshot>,
    redo: Vec<Snapshot>,
}
impl History {
    fn record(&mut self, state: Snapshot) {
        self.redo.clear();
        if self.undo.len() == 100 {
            self.undo.pop_front();
        }
        self.undo.push_back(state);
    }
    fn step(&mut self, current: Snapshot, redo: bool) -> Option<Snapshot> {
        if redo {
            let next = self.redo.pop()?;
            self.undo.push_back(current);
            Some(next)
        } else {
            let prev = self.undo.pop_back()?;
            self.redo.push(current);
            Some(prev)
        }
    }
}

pub struct TextInput {
    focus_handle: FocusHandle,
    pub content: SharedString,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    is_selecting: bool,
    history: History,
    scroll_x: Pixels,
}

impl TextInput {
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            text: self.content.clone(),
            selection: self.selected_range.clone(),
            reversed: self.selection_reversed,
        }
    }
    fn restore(&mut self, redo: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(state) = self.history.step(self.snapshot(), redo) {
            self.content = state.text;
            self.selected_range = state.selection;
            self.selection_reversed = state.reversed;
            self.marked_range = None;
            window.notify_text_input_changed(&self.focus_handle);
            cx.notify();
        }
    }
    fn edit(&mut self, action: &Edit, window: &mut Window, cx: &mut Context<Self>) {
        let cursor = self.cursor_offset();
        let to = destination(&self.content, cursor, action.0);
        match action.1 {
            Mode::Move => {
                let pos = match action.0 {
                    Motion::Left if !self.selected_range.is_empty() => self.selected_range.start,
                    Motion::Right if !self.selected_range.is_empty() => self.selected_range.end,
                    _ => to,
                };
                self.move_to(pos, window, cx);
            }
            Mode::Select => self.select_to(to, window, cx),
            Mode::Erase => {
                let range = if self.selected_range.is_empty() {
                    cursor.min(to)..cursor.max(to)
                } else {
                    self.selected_range.clone()
                };
                if !range.is_empty() {
                    self.replace_text_in_range(Some(self.range_to_utf16(&range)), "", window, cx);
                }
            }
        }
    }
    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
        self.select_to(self.content.len(), window, cx)
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.is_selecting = true;
        window.request_virtual_keyboard();

        let offset = self.index_for_mouse_position(event.position);
        if event.click_count >= 3 {
            self.select_all(&SelectAll, window, cx);
        } else if event.click_count == 2 {
            if let Some((start, word)) = self
                .content
                .split_word_bound_indices()
                .find(|(i, w)| offset < *i + w.len() || *i + w.len() == self.content.len())
            {
                let end = start + word.len();
                self.move_to(start, window, cx);
                self.select_to(end, window, cx);
            }
        } else if event.modifiers.shift {
            self.select_to(offset, window, cx);
        } else {
            self.move_to(offset, window, cx)
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse_position(event.position), window, cx);
        }
    }

    fn show_character_palette(
        &mut self,
        _: &ShowCharacterPalette,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        window.show_character_palette();
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_text_in_range(None, &text.replace("\n", " "), window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }
    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
            self.replace_text_in_range(None, "", window, cx)
        }
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify()
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }

        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return 0;
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        line.closest_index_for_x(position.x - bounds.left() + self.scroll_x)
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        if self.selection_reversed {
            self.selected_range.start = offset
        } else {
            self.selected_range.end = offset
        };
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify()
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;

        for ch in self.content.chars() {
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

        for ch in self.content.chars() {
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

    pub fn prefill(&mut self, text: String, window: &Window, cx: &mut Context<Self>) {
        self.reset(window, cx);
        self.content = text.into();
        self.move_to(self.content.len(), window, cx);
        window.notify_text_input_changed(&self.focus_handle);
    }
    pub fn reset(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.history = History::default();
        self.scroll_x = px(0.);
        self.content = "".into();
        self.selected_range = 0..0;
        self.selection_reversed = false;
        self.marked_range = None;
        self.last_layout = None;
        self.last_bounds = None;
        self.is_selecting = false;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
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
        Some(self.content[range].to_string())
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
        Some(self.content.encode_utf16().count())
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
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());

        if self.marked_range.is_none() && &self.content[range.clone()] != new_text {
            self.history.record(self.snapshot());
        }
        self.content =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        self.selected_range = range.start + new_text.len()..range.start + new_text.len();
        self.selection_reversed = false;
        self.marked_range.take();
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
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());

        if self.marked_range.is_none() && &self.content[range.clone()] != new_text {
            self.history.record(self.snapshot());
        }
        self.content =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        if !new_text.is_empty() {
            self.marked_range = Some(range.start..range.start + new_text.len());
        } else {
            self.marked_range = None;
        }
        let insertion_start_utf16 = self.offset_to_utf16(range.start);
        let inserted_length_utf16 = new_text.encode_utf16().count();
        self.selected_range = new_selected_range_utf16
            .map(|selected| {
                self.range_from_utf16(
                    &(insertion_start_utf16 + selected.start.min(inserted_length_utf16)
                        ..insertion_start_utf16 + selected.end.min(inserted_length_utf16)),
                )
            })
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());
        self.selection_reversed = false;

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
        if last_layout.text != self.content {
            return None;
        }
        let range = self.range_from_utf16(&range_utf16);
        Some(Bounds::from_corners(
            point(
                bounds.left() - self.scroll_x + last_layout.x_for_index(range.start),
                bounds.top(),
            ),
            point(
                bounds.left() - self.scroll_x + last_layout.x_for_index(range.end),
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
        point: gpui::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let line_point = self.last_bounds?.localize(&point)?;
        let last_layout = self.last_layout.as_ref()?;

        if last_layout.text != self.content {
            return None;
        }
        let utf8_index = last_layout.closest_index_for_x(line_point.x + self.scroll_x);
        Some(self.offset_to_utf16(utf8_index))
    }
}

struct TextElement {
    input: Entity<TextInput>,
}

struct PrepaintState {
    line: Option<ShapedLine>,
    scroll_x: Pixels,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let content = input.content.clone();
        let selected_range = input.selected_range.clone();
        let cursor = input.cursor_offset();
        let style = window.text_style();

        let (display_text, text_color) = if content.is_empty() {
            (input.placeholder.clone(), style.color.opacity(0.62))
        } else {
            (content, style.color)
        };

        let run = TextRun {
            len: display_text.len(),
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = if let Some(marked_range) = input.marked_range.as_ref() {
            vec![
                TextRun {
                    len: marked_range.start,
                    ..run.clone()
                },
                TextRun {
                    len: marked_range.end - marked_range.start,
                    underline: Some(UnderlineStyle {
                        color: Some(run.color),
                        thickness: px(1.0),
                        wavy: false,
                    }),
                    ..run.clone()
                },
                TextRun {
                    len: display_text.len() - marked_range.end,
                    ..run
                },
            ]
            .into_iter()
            .filter(|run| run.len > 0)
            .collect()
        } else {
            vec![run]
        };

        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(display_text, font_size, &runs, None);

        let cursor_pos = line.x_for_index(cursor);
        let width = (bounds.size.width - px(2.)).max(px(0.));
        let scroll_x = input
            .scroll_x
            .min(cursor_pos)
            .min(line.width - width)
            .max(cursor_pos - width)
            .max(px(0.));
        let left = bounds.left() - scroll_x;
        let (selection, cursor) = if selected_range.is_empty() {
            (
                None,
                Some(fill(
                    Bounds::new(
                        point(left + cursor_pos, bounds.top()),
                        size(px(2.), bounds.bottom() - bounds.top()),
                    ),
                    style.color,
                )),
            )
        } else {
            (
                Some(fill(
                    Bounds::from_corners(
                        point(left + line.x_for_index(selected_range.start), bounds.top()),
                        point(left + line.x_for_index(selected_range.end), bounds.bottom()),
                    ),
                    style.color.opacity(0.23),
                )),
                None,
            )
        };
        PrepaintState {
            line: Some(line),
            scroll_x,
            cursor,
            selection,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        if let Some(selection) = prepaint.selection.take() {
            window.paint_quad(selection)
        }
        let line = prepaint.line.take().unwrap();
        line.paint(
            point(bounds.left() - prepaint.scroll_x, bounds.top()),
            window.line_height(),
            gpui::TextAlign::Left,
            None,
            window,
            cx,
        )
        .unwrap();

        if focus_handle.is_focused(window)
            && let Some(cursor) = prepaint.cursor.take()
        {
            window.paint_quad(cursor);
        }

        self.input.update(cx, |input, _cx| {
            input.scroll_x = prepaint.scroll_x;
            input.last_layout = Some(line);
            input.last_bounds = Some(bounds);
        });
    }
}

impl Render for TextInput {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .key_context("TextInput")
            .id("query")
            .role(gpui::Role::TextInput)
            .aria_label(self.placeholder.clone())
            .track_focus(&self.focus_handle(cx))
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::edit))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(|this, _: &Undo, w, cx| this.restore(false, w, cx)))
            .on_action(cx.listener(|this, _: &Redo, w, cx| this.restore(true, w, cx)))
            .on_action(cx.listener(Self::show_character_palette))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .line_height(px(30.))
            .text_size(px(22.))
            .child(
                div()
                    .h(px(30. + 4. * 2.))
                    .w_full()
                    .p(px(4.))
                    .child(TextElement { input: cx.entity() }),
            )
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

pub fn bind(cx: &mut App) {
    use Motion::*;
    let field = Some("TextInput");
    for (key, extend, motion) in [
        ("left", "shift-left", Left),
        ("right", "shift-right", Right),
        ("ctrl-b", "shift-ctrl-b", Left),
        ("ctrl-f", "shift-ctrl-f", Right),
        ("alt-left", "shift-alt-left", WordLeft),
        ("alt-right", "shift-alt-right", WordRight),
        ("cmd-left", "shift-cmd-left", Start),
        ("cmd-right", "shift-cmd-right", End),
        ("cmd-up", "shift-cmd-up", Start),
        ("cmd-down", "shift-cmd-down", End),
        ("home", "shift-home", Start),
        ("end", "shift-end", End),
        ("ctrl-a", "shift-ctrl-a", Start),
        ("ctrl-e", "shift-ctrl-e", End),
    ] {
        cx.bind_keys([
            KeyBinding::new(key, Edit(motion, Mode::Move), field),
            KeyBinding::new(extend, Edit(motion, Mode::Select), field),
        ]);
    }
    for (key, motion) in [
        ("backspace", Left),
        ("delete", Right),
        ("ctrl-h", Left),
        ("ctrl-d", Right),
        ("alt-backspace", WordLeft),
        ("alt-delete", WordRight),
        ("ctrl-w", WordLeft),
        ("cmd-backspace", Start),
        ("cmd-delete", End),
        ("ctrl-u", Start),
        ("ctrl-k", End),
    ] {
        cx.bind_keys([KeyBinding::new(key, Edit(motion, Mode::Erase), field)]);
    }
    cx.bind_keys([
        KeyBinding::new("cmd-a", SelectAll, field),
        KeyBinding::new("cmd-v", Paste, field),
        KeyBinding::new("cmd-c", Copy, field),
        KeyBinding::new("cmd-x", Cut, field),
        KeyBinding::new("cmd-z", Undo, field),
        KeyBinding::new("cmd-shift-z", Redo, field),
        KeyBinding::new("ctrl-cmd-space", ShowCharacterPalette, field),
    ]);
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
}
pub fn create(cx: &mut App, placeholder: &'static str) -> Entity<TextInput> {
    cx.new(|cx| TextInput {
        focus_handle: cx.focus_handle(),
        content: "".into(),
        placeholder: placeholder.into(),
        selected_range: 0..0,
        selection_reversed: false,
        marked_range: None,
        last_layout: None,
        last_bounds: None,
        is_selecting: false,
        history: History::default(),
        scroll_x: px(0.),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Motion::*;

    #[test]
    fn word_boundaries_and_deletion() {
        let query = "open café / foo-bar   ";
        let at = destination(query, query.len(), WordLeft);
        assert_eq!(&query[..at], "open café / foo-");
        assert_eq!(&query[..destination(query, at, WordLeft)], "open café / ");
        assert_eq!(destination(query, 4, WordRight), "open café".len());
        assert_eq!(destination("ChatGPT", 7, WordLeft), 0);
        assert_eq!(destination("   ", 3, WordLeft), 0);
        assert_eq!(destination("hello", 0, WordLeft), 0);
        assert_eq!(destination("hello", 5, WordRight), 5);
    }

    #[test]
    fn grapheme_and_line_motion() {
        let query = "e\u{301}👨‍👩‍👧‍👧";
        assert_eq!(destination(query, query.len(), Left), 3);
        assert_eq!(destination(query, 3, Right), query.len());
        assert_eq!(destination(query, 3, Start), 0);
        assert_eq!(destination(query, 3, End), query.len());
        assert_eq!(destination(query, query.len(), WordLeft), 3);
    }

    #[test]
    fn undo_redo_preserves_selection_and_drops_stale_redo() {
        let before = Snapshot {
            text: "ab".into(),
            selection: 0..2,
            reversed: true,
        };
        let after = Snapshot {
            text: "".into(),
            selection: 0..0,
            reversed: false,
        };
        let mut h = History::default();
        h.record(before.clone());
        let original = h.step(after.clone(), false).unwrap();
        assert!(original.reversed);
        assert_eq!(original.selection, 0..2);
        assert_eq!(h.step(original, true).unwrap().text, "");
        h.step(after.clone(), false);
        h.record(before);
        assert!(h.step(after, true).is_none());
    }
}
