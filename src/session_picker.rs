use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, KeyDownEvent, MouseButton, MouseDownEvent,
    SharedString, Subscription, Window, actions, div, prelude::*, px, relative, rgb,
};

use crate::{colors::ui, repos::RepoIndex};

actions!(
    session_picker,
    [SelectPrevious, SelectNext, ConfirmSelection, DismissPicker]
);

pub const KEY_CONTEXT: &str = "SessionPicker";

const SIZE_FRACTION: f32 = 0.4;

pub enum PickerEvent {
    Confirm(SharedString),
    Dismiss,
}

enum Row {
    Existing(SharedString),
    Folder(SharedString),
    Create(SharedString),
}

impl Row {
    fn name(&self) -> &SharedString {
        match self {
            Row::Existing(name) | Row::Folder(name) | Row::Create(name) => name,
        }
    }
}

pub struct SessionPicker {
    names: Vec<SharedString>,
    active: usize,
    repos: RepoIndex,
    query: String,
    rows: Vec<Row>,
    selected: usize,
    focus_handle: FocusHandle,
    _blur: Subscription,
}

impl SessionPicker {
    pub fn new(
        names: Vec<SharedString>,
        active: usize,
        repos: RepoIndex,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let blur = cx.on_blur(&focus_handle, window, |_, _, cx| {
            cx.emit(PickerEvent::Dismiss)
        });
        let mut picker = Self {
            names,
            active,
            repos,
            query: String::new(),
            rows: Vec::new(),
            selected: active,
            focus_handle,
            _blur: blur,
        };
        picker.rows = picker.compute_rows();
        picker
    }

    fn compute_rows(&self) -> Vec<Row> {
        let query = self.query.trim();
        let mut rows: Vec<Row> = if query.is_empty() {
            self.names.iter().cloned().map(Row::Existing).collect()
        } else {
            let mut matches: Vec<_> = self
                .names
                .iter()
                .filter_map(|name| Some((match_score(name, query)?, name)))
                .collect();
            matches.sort_by_key(|(score, _)| *score);
            matches
                .into_iter()
                .map(|(_, name)| Row::Existing(name.clone()))
                .collect()
        };
        rows.extend(
            self.repos
                .search(query)
                .into_iter()
                .filter(|folder| !self.names.contains(folder))
                .map(Row::Folder),
        );
        let exact = self.names.iter().any(|name| name.as_ref() == query)
            || rows.iter().any(|row| row.name().as_ref() == query);
        if !query.is_empty() && !exact {
            rows.push(Row::Create(SharedString::from(query.to_string())));
        }
        rows
    }

    fn set_query(&mut self, query: String, cx: &mut Context<Self>) {
        self.query = query;
        self.rows = self.compute_rows();
        self.selected = 0;
        cx.notify();
    }

    fn move_selection(&mut self, step: isize, cx: &mut Context<Self>) {
        let count = self.rows.len() as isize;
        if count == 0 {
            return;
        }
        self.selected = (self.selected as isize + step).rem_euclid(count) as usize;
        cx.notify();
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        if let Some(row) = self.rows.get(self.selected) {
            cx.emit(PickerEvent::Confirm(row.name().clone()));
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        if modifiers.control || modifiers.platform || modifiers.function {
            return;
        }
        if keystroke.key == "backspace" {
            let mut query = self.query.clone();
            query.pop();
            self.set_query(query, cx);
            cx.stop_propagation();
            return;
        }
        if let Some(text) = &keystroke.key_char
            && !text.chars().any(char::is_control)
        {
            let query = self.query.clone() + text;
            self.set_query(query, cx);
            cx.stop_propagation();
        }
    }

    fn render_row(&self, index: usize, row: &Row) -> impl IntoElement {
        let (label, color, detail) = match row {
            Row::Existing(name) if self.query.is_empty() && index == self.active => {
                (format!("{name} *"), ui::TEXT, None)
            }
            Row::Existing(name) => (name.to_string(), ui::TEXT, None),
            Row::Folder(name) => (
                name.to_string(),
                ui::TEXT,
                Some(self.repos.display_path(name)),
            ),
            Row::Create(name) => (format!("+ new session \"{name}\""), ui::DIM_TEXT, None),
        };
        div()
            .px_3()
            .py_1()
            .flex()
            .flex_row()
            .gap_3()
            .whitespace_nowrap()
            .when(index == self.selected, |row| {
                row.bg(rgb(ui::SELECTED_BACKGROUND))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_color(rgb(color))
                    .child(label),
            )
            .children(detail.map(|detail| {
                div()
                    .flex_none()
                    .text_color(rgb(ui::DIM_TEXT))
                    .child(detail)
            }))
    }
}

fn render_separator() -> impl IntoElement {
    div().my_1().mx_3().h(px(1.)).bg(rgb(ui::BORDER))
}

fn match_score(name: &str, query: &str) -> Option<(usize, usize)> {
    let name: Vec<char> = name.to_lowercase().chars().collect();
    let query = query.to_lowercase();
    let mut query = query.chars().peekable();
    let mut start = None;
    let mut end = 0;
    for (index, character) in name.iter().enumerate() {
        if query.peek() == Some(character) {
            query.next();
            start.get_or_insert(index);
            end = index;
        }
    }
    if query.peek().is_some() {
        return None;
    }
    let start = start.unwrap_or(0);
    Some((start, end - start))
}

impl EventEmitter<PickerEvent> for SessionPicker {}

impl Focusable for SessionPicker {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SessionPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let query = if self.query.is_empty() {
            div()
                .text_color(rgb(ui::DIM_TEXT))
                .child("switch or create session")
        } else {
            div().text_color(rgb(ui::TEXT)).child(self.query.clone())
        };

        div()
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .items_center()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _: &MouseDownEvent, _, cx| cx.emit(PickerEvent::Dismiss)),
            )
            .child(
                div()
                    .track_focus(&self.focus_handle)
                    .key_context(KEY_CONTEXT)
                    .on_key_down(
                        cx.listener(|this, event: &KeyDownEvent, _, cx| this.key_down(event, cx)),
                    )
                    .on_action(
                        cx.listener(|this, _: &SelectPrevious, _, cx| this.move_selection(-1, cx)),
                    )
                    .on_action(
                        cx.listener(|this, _: &SelectNext, _, cx| this.move_selection(1, cx)),
                    )
                    .on_action(cx.listener(|this, _: &ConfirmSelection, _, cx| this.confirm(cx)))
                    .on_action(
                        cx.listener(|_, _: &DismissPicker, _, cx| cx.emit(PickerEvent::Dismiss)),
                    )
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .w(relative(SIZE_FRACTION))
                    .h(relative(SIZE_FRACTION))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .bg(rgb(ui::PANEL_BACKGROUND))
                    .border_1()
                    .border_color(rgb(ui::BORDER))
                    .rounded_md()
                    .shadow_lg()
                    .text_size(px(13.))
                    .py_1()
                    .child(
                        div()
                            .px_3()
                            .py_2()
                            .border_b_1()
                            .border_color(rgb(ui::BORDER))
                            .child(query),
                    )
                    .child(div().flex_1().min_h_0().overflow_hidden().children(
                        self.rows.iter().enumerate().flat_map(|(index, row)| {
                            let starts_folders = matches!(row, Row::Folder(_))
                                && index > 0
                                && matches!(self.rows[index - 1], Row::Existing(_));
                            starts_folders
                                .then(|| render_separator().into_any_element())
                                .into_iter()
                                .chain([self.render_row(index, row).into_any_element()])
                        }),
                    )),
            )
    }
}
