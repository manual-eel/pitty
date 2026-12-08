use std::{
    collections::HashMap,
    os::fd::{AsRawFd, RawFd},
    path::PathBuf,
    sync::Arc,
};

use alacritty_terminal::{
    event::{Event as TermEvent, EventListener, WindowSize},
    event_loop::{EventLoop, EventLoopSender, Msg},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
    sync::FairMutex,
    term::{Config, Term, TermMode, cell::Flags},
    tty,
    vte::ansi::{Color, CursorShape, NamedColor, Rgb},
};
use anyhow::Result;
use async_channel::{Receiver, Sender};
use gpui::{
    App, Bounds, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, Focusable, Font,
    FontStyle, FontWeight, Hsla, KeyDownEvent, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, ScrollDelta, ScrollWheelEvent, SharedString,
    Subscription, Task, TextRun, TouchPhase, Window, actions, div, point, prelude::*, px, rgb,
};

use crate::{
    colors, config, control, keys,
    terminal_element::{PADDING, TerminalElement},
};

actions!(terminal, [Copy, Paste]);

pub const KEY_CONTEXT: &str = "Terminal";

const SCROLLBACK_LINES: usize = 10_000;
const SCROLL_MULTIPLIER: f32 = 3.0;

#[derive(Clone)]
struct Listener(Sender<TermEvent>);

impl EventListener for Listener {
    fn send_event(&self, event: TermEvent) {
        let _ = self.0.try_send(event);
    }
}

#[derive(Clone, Copy, PartialEq)]
struct GridSize {
    columns: usize,
    lines: usize,
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.lines
    }

    fn screen_lines(&self) -> usize {
        self.lines
    }

    fn columns(&self) -> usize {
        self.columns
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct CellMetrics {
    pub width: Pixels,
    pub height: Pixels,
}

pub enum TerminalEvent {
    Exited,
    TitleChanged,
}

pub struct TerminalView {
    term: Arc<FairMutex<Term<Listener>>>,
    pty: EventLoopSender,
    pty_fd: RawFd,
    window_size: WindowSize,
    metrics: CellMetrics,
    title: SharedString,
    bounds: Bounds<Pixels>,
    scroll_remainder: f32,
    selecting: bool,
    mouse_button: Option<u8>,
    mouse_cell: Option<(usize, usize)>,
    reported_focus: bool,
    focus_handle: FocusHandle,
    _events: Task<()>,
    _focus_subscriptions: [Subscription; 3],
}

impl TerminalView {
    pub fn spawn(
        directory: Option<PathBuf>,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Entity<Self>> {
        Self::spawn_with_args(directory, vec!["--login".into()], window, cx)
    }

    pub fn spawn_command(
        directory: Option<PathBuf>,
        command: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Entity<Self>> {
        Self::spawn_with_args(
            directory,
            vec!["--login".into(), "-c".into(), command.into()],
            window,
            cx,
        )
    }

    fn spawn_with_args(
        directory: Option<PathBuf>,
        args: Vec<String>,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Entity<Self>> {
        let window_size = WindowSize {
            num_lines: 24,
            num_cols: 80,
            cell_width: 8,
            cell_height: 18,
        };
        let grid = GridSize {
            columns: window_size.num_cols as usize,
            lines: window_size.num_lines as usize,
        };

        let (sender, events) = async_channel::unbounded();
        let listener = Listener(sender);
        let config = Config {
            scrolling_history: SCROLLBACK_LINES,
            ..Default::default()
        };
        let term = Arc::new(FairMutex::new(Term::new(config, &grid, listener.clone())));

        let pty_options = tty::Options {
            shell: Some(tty::Shell::new(cx.global::<config::Config>().shell(), args)),
            working_directory: directory.or_else(std::env::home_dir),
            env: HashMap::from([
                ("TERM".into(), "xterm-256color".into()),
                ("COLORTERM".into(), "truecolor".into()),
                ("TERM_PROGRAM".into(), "pitty".into()),
                (
                    control::SOCKET_ENV.into(),
                    control::socket_path().to_string_lossy().into_owned(),
                ),
            ]),
            ..Default::default()
        };
        let pty = tty::new(&pty_options, window_size, 0)?;
        let pty_fd = pty.file().as_raw_fd();
        let exit_listener = listener.clone();
        let event_loop = EventLoop::new(term.clone(), listener, pty, false, false)?;
        let pty = event_loop.channel();
        let io_thread = event_loop.spawn();
        std::thread::spawn(move || {
            let _ = io_thread.join();
            exit_listener.send_event(TermEvent::Exit);
        });

        Ok(cx.new(|cx| Self::new(term, pty, pty_fd, window_size, events, window, cx)))
    }

    fn new(
        term: Arc<FairMutex<Term<Listener>>>,
        pty: EventLoopSender,
        pty_fd: RawFd,
        window_size: WindowSize,
        events: Receiver<TermEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let focus_subscriptions = [
            cx.on_focus(&focus_handle, window, |this, window, _| {
                this.report_focus(window)
            }),
            cx.on_blur(&focus_handle, window, |this, window, _| {
                this.report_focus(window)
            }),
            cx.observe_window_activation(window, |this, window, _| this.report_focus(window)),
        ];
        let events = cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let exited = matches!(event, TermEvent::Exit | TermEvent::ChildExit(_));
                if exited
                    || this
                        .update(cx, |view, cx| view.handle_event(event, cx))
                        .is_err()
                {
                    break;
                }
            }
            let _ = this.update(cx, |_, cx| cx.emit(TerminalEvent::Exited));
        });

        Self {
            term,
            pty,
            pty_fd,
            window_size,
            metrics: CellMetrics {
                width: px(window_size.cell_width as f32),
                height: px(window_size.cell_height as f32),
            },
            title: "pitty".into(),
            bounds: Bounds::default(),
            scroll_remainder: 0.,
            selecting: false,
            mouse_button: None,
            mouse_cell: None,
            reported_focus: false,
            focus_handle,
            _events: events,
            _focus_subscriptions: focus_subscriptions,
        }
    }

    fn handle_event(&mut self, event: TermEvent, cx: &mut Context<Self>) {
        match event {
            TermEvent::Wakeup => cx.notify(),
            TermEvent::Title(title) => self.set_title(title.into(), cx),
            TermEvent::ResetTitle => self.set_title("pitty".into(), cx),
            TermEvent::PtyWrite(text) => self.write(text.into_bytes()),
            TermEvent::ClipboardStore(_, text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            TermEvent::ClipboardLoad(_, format) => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default();
                self.write(format(&text).into_bytes());
            }
            TermEvent::ColorRequest(index, format) => {
                let color = self.term.lock().colors()[index]
                    .unwrap_or_else(|| colors::default_color(index));
                self.write(format(color).into_bytes());
            }
            TermEvent::TextAreaSizeRequest(format) => {
                self.write(format(self.window_size).into_bytes());
            }
            _ => {}
        }
    }

    fn set_title(&mut self, title: SharedString, cx: &mut Context<Self>) {
        self.title = title;
        cx.emit(TerminalEvent::TitleChanged);
        cx.notify();
    }

    pub fn foreground_process_name(&self) -> Option<String> {
        let group = unsafe { libc::tcgetpgrp(self.pty_fd) };
        if group <= 0 {
            return None;
        }
        let mut name = [0u8; 256];
        let len = unsafe { libc::proc_name(group, name.as_mut_ptr().cast(), name.len() as u32) };
        (len > 0).then(|| String::from_utf8_lossy(&name[..len as usize]).into_owned())
    }

    pub fn working_directory(&self) -> Option<PathBuf> {
        let group = unsafe { libc::tcgetpgrp(self.pty_fd) };
        if group <= 0 {
            return None;
        }
        let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
        let written = unsafe {
            libc::proc_pidinfo(
                group,
                libc::PROC_PIDVNODEPATHINFO,
                0,
                (&mut info as *mut libc::proc_vnodepathinfo).cast(),
                size,
            )
        };
        if written != size {
            return None;
        }
        let path = unsafe { std::ffi::CStr::from_ptr(info.pvi_cdir.vip_path.as_ptr().cast()) };
        let path = PathBuf::from(path.to_str().ok()?);
        path.is_dir().then_some(path)
    }

    pub fn title(&self) -> SharedString {
        self.title.clone()
    }

    pub fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }

    pub fn set_bounds(&mut self, bounds: Bounds<Pixels>) {
        self.bounds = bounds;
    }

    fn write(&self, bytes: Vec<u8>) {
        let _ = self.pty.send(Msg::Input(bytes.into()));
    }

    fn send_input(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        let mut term = self.term.lock();
        term.selection = None;
        term.scroll_display(Scroll::Bottom);
        drop(term);
        self.write(bytes);
        cx.notify();
    }

    fn mode(&self) -> TermMode {
        *self.term.lock().mode()
    }

    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.platform {
            return;
        }
        if let Some(bytes) = keys::encode(&event.keystroke, self.mode()) {
            self.send_input(bytes, cx);
            cx.stop_propagation();
        }
    }

    fn scroll(&mut self, event: &ScrollWheelEvent, cx: &mut Context<Self>) {
        if matches!(event.touch_phase, TouchPhase::Started) {
            self.scroll_remainder = 0.;
        }
        self.scroll_remainder += match event.delta {
            ScrollDelta::Pixels(delta) => delta.y / self.metrics.height,
            ScrollDelta::Lines(delta) => delta.y * SCROLL_MULTIPLIER,
        };
        let whole = self.scroll_remainder.trunc();
        self.scroll_remainder -= whole;
        let lines = whole as i32;
        if lines == 0 {
            return;
        }

        let mode = self.mode();
        let count = lines.unsigned_abs() as usize;
        if mode.intersects(TermMode::MOUSE_MODE) {
            let button = if lines > 0 {
                keys::WHEEL_UP
            } else {
                keys::WHEEL_DOWN
            };
            let cell = self.cell_at(event.position);
            for _ in 0..count {
                self.report_mouse(button, true, &event.modifiers, cell);
            }
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL)
            && !event.modifiers.shift
        {
            self.write(keys::arrow(lines > 0, mode).repeat(count));
        } else {
            self.term.lock().scroll_display(Scroll::Delta(lines));
            cx.notify();
        }
    }

    fn content_offset(&self, position: gpui::Point<Pixels>) -> gpui::Point<Pixels> {
        position - self.bounds.origin - point(px(PADDING), px(PADDING))
    }

    fn cell_at(&self, position: gpui::Point<Pixels>) -> (usize, usize) {
        let offset = self.content_offset(position);
        let column = (offset.x / self.metrics.width).max(0.) as usize;
        let line = (offset.y / self.metrics.height).max(0.) as usize;
        (
            column.min(usize::from(self.window_size.num_cols).saturating_sub(1)),
            line.min(usize::from(self.window_size.num_lines).saturating_sub(1)),
        )
    }

    fn grid_point(&self, position: gpui::Point<Pixels>) -> (Point, Side) {
        let (column, line) = self.cell_at(position);
        let x = self.content_offset(position).x / self.metrics.width;
        let side = if x - column as f32 >= 0.5 {
            Side::Right
        } else {
            Side::Left
        };
        let display_offset = self.term.lock().grid().display_offset() as i32;
        (
            Point::new(Line(line as i32 - display_offset), Column(column)),
            side,
        )
    }

    fn report_focus(&mut self, window: &Window) {
        let focused = window.is_window_active() && self.focus_handle.is_focused(window);
        if focused == self.reported_focus {
            return;
        }
        self.reported_focus = focused;
        if self.mode().contains(TermMode::FOCUS_IN_OUT) {
            self.write(if focused { b"\x1b[I" } else { b"\x1b[O" }.to_vec());
        }
    }

    fn report_mouse(&self, button: u8, pressed: bool, modifiers: &Modifiers, cell: (usize, usize)) {
        let report = keys::mouse_report(button, pressed, modifiers, cell.0, cell.1, self.mode());
        self.write(report);
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle);
        let button = match event.button {
            MouseButton::Left => 0,
            MouseButton::Middle => 1,
            MouseButton::Right => 2,
            MouseButton::Navigate(_) => return,
        };
        if self.mode().intersects(TermMode::MOUSE_MODE) && !event.modifiers.shift {
            let cell = self.cell_at(event.position);
            self.report_mouse(button, true, &event.modifiers, cell);
            self.mouse_button = Some(button);
            self.mouse_cell = Some(cell);
            return;
        }
        match event.button {
            MouseButton::Left => self.start_selection(event, cx),
            MouseButton::Middle => self.paste_primary(cx),
            _ => {}
        }
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if let Some(button) = self.mouse_button.take() {
            if self.mode().intersects(TermMode::MOUSE_MODE) {
                let cell = self.cell_at(event.position);
                self.report_mouse(button, false, &event.modifiers, cell);
            }
            return;
        }
        if event.button == MouseButton::Left {
            self.finish_selection(cx);
        }
    }

    fn start_selection(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let (location, side) = self.grid_point(event.position);
        let kind = match event.click_count {
            2 => SelectionType::Semantic,
            3.. => SelectionType::Lines,
            _ => SelectionType::Simple,
        };
        self.term.lock().selection = Some(Selection::new(kind, location, side));
        self.selecting = true;
        cx.notify();
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let mode = self.mode();
        if self.mouse_button.is_some() || (mode.contains(TermMode::MOUSE_MOTION) && !self.selecting)
        {
            let cell = self.cell_at(event.position);
            if self.mouse_cell == Some(cell) {
                return;
            }
            self.mouse_cell = Some(cell);
            match self.mouse_button {
                Some(button) if mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) => {
                    self.report_mouse(button + keys::MOTION, true, &event.modifiers, cell);
                }
                None if event.pressed_button.is_none() => {
                    self.report_mouse(keys::NO_BUTTON + keys::MOTION, true, &event.modifiers, cell);
                }
                _ => {}
            }
            return;
        }
        if !self.selecting || event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let (location, side) = self.grid_point(event.position);
        if let Some(selection) = self.term.lock().selection.as_mut() {
            selection.update(location, side);
        }
        cx.notify();
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.term.lock().selection_to_string() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn finish_selection(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.selecting) {
            return;
        }
        self.copy_to_primary(cx);
    }

    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    fn copy_to_primary(&self, cx: &mut Context<Self>) {
        if let Some(text) = self.term.lock().selection_to_string() {
            cx.write_to_primary(ClipboardItem::new_string(text));
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    fn copy_to_primary(&self, _: &mut Context<Self>) {}

    fn paste_clipboard(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.paste(&text, cx);
        }
    }

    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    fn paste_primary(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_primary().and_then(|item| item.text()) {
            self.paste(&text, cx);
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    fn paste_primary(&mut self, _: &mut Context<Self>) {}

    fn paste(&mut self, text: &str, cx: &mut Context<Self>) {
        let bytes = if self.mode().contains(TermMode::BRACKETED_PASTE) {
            format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', ""))
        } else {
            text.replace("\r\n", "\r").replace('\n', "\r")
        };
        self.send_input(bytes.into_bytes(), cx);
    }

    pub fn scrollback(&self) -> Scrollback {
        let term = self.term.lock();
        let grid = term.grid();
        let start = Point::new(term.topmost_line(), Column(0));
        let end = Point::new(term.bottommost_line(), term.last_column());
        let mut text = term.bounds_to_string(start, end);
        text.truncate(text.trim_end().len());
        text.push('\n');

        let bottom_visible = term.screen_lines() as i32 - 1 - grid.display_offset() as i32;
        let line_breaks = (term.topmost_line().0..bottom_visible)
            .filter(|&line| {
                !grid[Line(line)][term.last_column()]
                    .flags
                    .contains(Flags::WRAPLINE)
            })
            .count();
        Scrollback {
            line: (line_breaks + 1).min(text.lines().count()),
            text,
        }
    }

    pub fn resize(&mut self, columns: u16, lines: u16, metrics: CellMetrics) {
        self.metrics = metrics;
        if (columns, lines) == (self.window_size.num_cols, self.window_size.num_lines) {
            return;
        }
        self.window_size = WindowSize {
            num_cols: columns,
            num_lines: lines,
            cell_width: f32::from(metrics.width) as u16,
            cell_height: f32::from(metrics.height) as u16,
        };
        self.term.lock().resize(GridSize {
            columns: columns as usize,
            lines: lines as usize,
        });
        let _ = self.pty.send(Msg::Resize(self.window_size));
    }

    pub fn frame(&self, base_font: &Font) -> Frame {
        let term = self.term.lock();
        let content = term.renderable_content();
        let screen_lines = term.screen_lines();
        let display_offset = content.display_offset as i32;
        let selection = content.selection;

        let mut rows: Vec<RowBuilder> = (0..screen_lines).map(|_| RowBuilder::default()).collect();
        for indexed in content.display_iter {
            let line = indexed.point.line.0 + display_offset;
            let Some(row) = usize::try_from(line)
                .ok()
                .and_then(|line| rows.get_mut(line))
            else {
                continue;
            };
            let RowBuilder {
                text,
                runs,
                backgrounds,
            } = row;
            let cell = indexed.cell;
            let column = indexed.point.column.0;

            let start = text.len();
            if cell.flags.intersects(
                Flags::HIDDEN | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER,
            ) {
                text.push(' ');
            } else {
                text.push(cell.c);
                if let Some(zerowidth) = cell.zerowidth() {
                    text.extend(zerowidth);
                }
            }

            let mut fg_color = cell.fg;
            if cell.flags.contains(Flags::BOLD)
                && let Color::Named(name) = fg_color
                && (name as usize) < 8
            {
                fg_color = Color::Named(name.to_bright());
            }
            let mut fg = colors::resolve(fg_color, content.colors);
            let mut bg = (cell.bg != Color::Named(NamedColor::Background))
                .then(|| colors::resolve(cell.bg, content.colors));
            if cell.flags.contains(Flags::INVERSE) {
                let background =
                    colors::resolve(Color::Named(NamedColor::Background), content.colors);
                (fg, bg) = (bg.unwrap_or(background), Some(fg));
            }
            if selection.is_some_and(|range| range.contains(indexed.point)) {
                bg = Some(colors::SELECTION);
            }

            let mut run_font = base_font.clone();
            if cell.flags.contains(Flags::BOLD) {
                run_font.weight = FontWeight::BOLD;
            }
            if cell.flags.contains(Flags::ITALIC) {
                run_font.style = FontStyle::Italic;
            }
            let run = TextRun {
                len: text.len() - start,
                font: run_font,
                color: hsla(fg),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            match runs.last_mut() {
                Some(last) if last.font == run.font && last.color == run.color => {
                    last.len += run.len;
                }
                _ => runs.push(run),
            }

            if let Some(bg) = bg.map(hsla) {
                match backgrounds.last_mut() {
                    Some(last) if last.color == bg && last.column + last.width == column => {
                        last.width += 1;
                    }
                    _ => backgrounds.push(BackgroundSpan {
                        column,
                        width: 1,
                        color: bg,
                    }),
                }
            }
        }

        let cursor_line = content.cursor.point.line.0 + display_offset;
        let cursor = (content.cursor.shape != CursorShape::Hidden
            && (0..screen_lines as i32).contains(&cursor_line))
        .then_some(FrameCursor {
            column: content.cursor.point.column.0,
            line: cursor_line as usize,
            shape: content.cursor.shape,
        });

        let named = |name: NamedColor| colors::resolve(Color::Named(name), content.colors);
        Frame {
            rows: rows
                .into_iter()
                .map(|row| FrameRow {
                    text: row.text.into(),
                    runs: row.runs,
                    backgrounds: row.backgrounds,
                })
                .collect(),
            cursor,
            background: hsla(named(NamedColor::Background)),
            cursor_color: hsla(named(NamedColor::Cursor)),
        }
    }
}

pub struct Scrollback {
    pub text: String,
    pub line: usize,
}

pub struct Frame {
    pub rows: Vec<FrameRow>,
    pub cursor: Option<FrameCursor>,
    pub background: Hsla,
    pub cursor_color: Hsla,
}

pub struct FrameCursor {
    pub column: usize,
    pub line: usize,
    pub shape: CursorShape,
}

pub struct FrameRow {
    pub text: SharedString,
    pub runs: Vec<TextRun>,
    pub backgrounds: Vec<BackgroundSpan>,
}

pub struct BackgroundSpan {
    pub column: usize,
    pub width: usize,
    pub color: Hsla,
}

#[derive(Default)]
struct RowBuilder {
    text: String,
    runs: Vec<TextRun>,
    backgrounds: Vec<BackgroundSpan>,
}

impl Drop for TerminalView {
    fn drop(&mut self) {
        let _ = self.pty.send(Msg::Shutdown);
    }
}

impl EventEmitter<TerminalEvent> for TerminalView {}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        let view = div()
            .track_focus(&self.focus_handle)
            .key_context(KEY_CONTEXT)
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &Paste, _, cx| this.paste_clipboard(cx)))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| this.key_down(event, cx)))
            .on_scroll_wheel(
                cx.listener(|this, event: &ScrollWheelEvent, _, cx| this.scroll(event, cx)),
            )
            .on_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                this.mouse_down(event, window, cx)
            }))
            .on_mouse_move(
                cx.listener(|this, event: &MouseMoveEvent, _, cx| this.mouse_move(event, cx)),
            )
            .size_full();
        let view = [MouseButton::Left, MouseButton::Middle, MouseButton::Right]
            .into_iter()
            .fold(view, |view, button| {
                view.on_mouse_up(
                    button,
                    cx.listener(|this, event: &MouseUpEvent, _, cx| this.mouse_up(event, cx)),
                )
                .on_mouse_up_out(
                    button,
                    cx.listener(|this, event: &MouseUpEvent, _, cx| this.mouse_up(event, cx)),
                )
            });
        view.child(TerminalElement::new(cx.entity(), focused))
    }
}

fn hsla(color: Rgb) -> Hsla {
    rgb(((color.r as u32) << 16) | ((color.g as u32) << 8) | color.b as u32).into()
}
