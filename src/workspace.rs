use std::{
    cell::Cell, collections::HashMap, fs::OpenOptions, io::Write, os::unix::fs::OpenOptionsExt,
    path::PathBuf, rc::Rc,
};

use anyhow::Result;
use gpui::{
    AnyElement, App, Axis, Bounds, Context, Entity, EntityId, Focusable, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, SharedString, Subscription,
    Window, actions, canvas, div, prelude::*, px, relative, rgb,
};

use crate::{
    colors::ui,
    config::Config,
    control::Command,
    repos::RepoIndex,
    session_picker::{PickerEvent, SessionPicker},
    terminal_view::{TerminalEvent, TerminalView},
};

actions!(
    pitty,
    [
        SplitVertically,
        SplitHorizontally,
        ClosePane,
        FocusLeft,
        FocusRight,
        FocusUp,
        FocusDown,
        NewTab,
        NextTab,
        PreviousTab,
        ToggleSessionPicker,
        SwitchToLastSession,
        TogglePopup,
        OpenScrollback
    ]
);

const DIVIDER_HIT_SIZE: f32 = 6.0;
const MIN_PANE_SIZE: f32 = 60.0;
const TAB_BAR_HEIGHT: f32 = 36.0;
const TRAFFIC_LIGHT_SIZE: f32 = 14.0;
const TRAFFIC_LIGHT_CLUSTER_WIDTH: f32 = 54.0;
const TRAFFIC_LIGHT_PADDING: f32 = 24.0;
pub const TRAFFIC_LIGHT_POSITION: (f32, f32) = (
    TRAFFIC_LIGHT_PADDING,
    (TAB_BAR_HEIGHT - TRAFFIC_LIGHT_SIZE) / 2.0,
);
const TAB_BAR_LEADING_INSET: f32 = if cfg!(target_os = "macos") {
    TRAFFIC_LIGHT_PADDING * 2.0 + TRAFFIC_LIGHT_CLUSTER_WIDTH
} else {
    12.0
};
const DEFAULT_SESSION: &str = "main";
const POPUP_SIZE_FRACTION: f32 = 0.85;

struct Popup {
    view: Entity<TerminalView>,
    _subscription: Subscription,
    _scrollback: Option<ScrollbackFile>,
}

struct ScrollbackFile(PathBuf);

impl ScrollbackFile {
    fn write(pane: EntityId, text: &str) -> Result<Self> {
        let path = std::env::temp_dir().join(format!(
            "pitty-scrollback-{}-{}.txt",
            std::process::id(),
            pane.as_u64()
        ));
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&path)?
            .write_all(text.as_bytes())?;
        Ok(Self(path))
    }
}

impl Drop for ScrollbackFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

enum PaneNode {
    Leaf(Entity<TerminalView>),
    Split(Split),
}

struct Split {
    axis: Axis,
    children: Vec<PaneNode>,
    ratios: Vec<f32>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl Split {
    fn new(axis: Axis, children: Vec<PaneNode>) -> Self {
        let ratio = 1.0 / children.len() as f32;
        Self {
            axis,
            ratios: vec![ratio; children.len()],
            children,
            bounds: Rc::default(),
        }
    }
}

impl PaneNode {
    fn find_path(&self, id: EntityId) -> Option<Vec<usize>> {
        match self {
            PaneNode::Leaf(pane) => (pane.entity_id() == id).then(Vec::new),
            PaneNode::Split(split) => {
                split
                    .children
                    .iter()
                    .enumerate()
                    .find_map(|(index, child)| {
                        let mut path = child.find_path(id)?;
                        path.insert(0, index);
                        Some(path)
                    })
            }
        }
    }

    fn get_mut(&mut self, path: &[usize]) -> Option<&mut PaneNode> {
        match (path.split_first(), self) {
            (None, node) => Some(node),
            (Some((&index, rest)), PaneNode::Split(split)) => {
                split.children.get_mut(index)?.get_mut(rest)
            }
            (Some(_), PaneNode::Leaf(_)) => None,
        }
    }

    fn split_mut(&mut self, path: &[usize]) -> Option<&mut Split> {
        match self.get_mut(path)? {
            PaneNode::Split(split) => Some(split),
            PaneNode::Leaf(_) => None,
        }
    }

    fn collect_leaves(&self, leaves: &mut Vec<Entity<TerminalView>>) {
        match self {
            PaneNode::Leaf(pane) => leaves.push(pane.clone()),
            PaneNode::Split(split) => {
                for child in &split.children {
                    child.collect_leaves(leaves);
                }
            }
        }
    }

    fn collapse(&mut self, path: &[usize]) {
        let Some(node) = self.get_mut(path) else {
            return;
        };
        let PaneNode::Split(split) = node else {
            return;
        };
        let Some(only_child) = split.children.pop() else {
            return;
        };
        *node = only_child;

        let Some((&index, parent_path)) = path.split_last() else {
            return;
        };
        let Some(parent) = self.split_mut(parent_path) else {
            return;
        };
        let parent_axis = parent.axis;
        let PaneNode::Split(child) = &mut parent.children[index] else {
            return;
        };
        if child.axis != parent_axis {
            return;
        }
        let PaneNode::Split(child) = parent.children.remove(index) else {
            return;
        };
        let share = parent.ratios.remove(index);
        for (offset, (grandchild, ratio)) in
            child.children.into_iter().zip(child.ratios).enumerate()
        {
            parent.children.insert(index + offset, grandchild);
            parent.ratios.insert(index + offset, ratio * share);
        }
    }

    fn take(&mut self) -> PaneNode {
        std::mem::replace(
            self,
            PaneNode::Split(Split::new(Axis::Horizontal, Vec::new())),
        )
    }
}

struct Drag {
    split_path: Vec<usize>,
    index: usize,
    start: Point<Pixels>,
    start_ratios: (f32, f32),
}

#[derive(Clone, Copy)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

struct Tab {
    root: PaneNode,
    last_focused: Entity<TerminalView>,
}

impl Tab {
    fn new(pane: Entity<TerminalView>) -> Self {
        Self {
            root: PaneNode::Leaf(pane.clone()),
            last_focused: pane,
        }
    }

    fn leaves(&self) -> Vec<Entity<TerminalView>> {
        let mut leaves = Vec::new();
        self.root.collect_leaves(&mut leaves);
        leaves
    }
}

struct Session {
    name: SharedString,
    directory: Option<PathBuf>,
    tabs: Vec<Tab>,
    active: usize,
}

impl Session {
    fn new(name: SharedString, directory: Option<PathBuf>, pane: Entity<TerminalView>) -> Self {
        Self {
            name,
            directory,
            tabs: vec![Tab::new(pane)],
            active: 0,
        }
    }
}

pub struct Workspace {
    sessions: Vec<Session>,
    active_session: usize,
    previous_session: Option<usize>,
    drag: Option<Drag>,
    subscriptions: HashMap<EntityId, Subscription>,
    picker: Option<(Entity<SessionPicker>, Subscription)>,
    popup: Option<Popup>,
    repos: RepoIndex,
}

impl Workspace {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Result<Self> {
        let pane = TerminalView::spawn(None, window, cx)?;
        let subscription = Self::subscribe(&pane, window, cx);
        window.focus(&pane.focus_handle(cx));
        Ok(Self {
            sessions: vec![Session::new(DEFAULT_SESSION.into(), None, pane.clone())],
            active_session: 0,
            previous_session: None,
            drag: None,
            subscriptions: HashMap::from([(pane.entity_id(), subscription)]),
            picker: None,
            popup: None,
            repos: RepoIndex::start(cx.global::<Config>().sessions_dir()),
        })
    }

    fn subscribe(
        pane: &Entity<TerminalView>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe_in(pane, window, |this, pane, event, window, cx| match event {
            TerminalEvent::Exited => this.close(pane.entity_id(), window, cx),
            TerminalEvent::TitleChanged => cx.notify(),
        })
    }

    pub fn run(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Vec<String>, String> {
        let switches_session = matches!(
            command,
            Command::NewSession(_) | Command::SwitchSession(_) | Command::ListSessions
        );
        if self.popup.is_some() && !switches_session {
            return Ok(Vec::new());
        }
        match command {
            Command::NewSession(name) => return self.new_session(name.into(), window, cx),
            Command::SwitchSession(name) => return self.switch_or_create(name.into(), window, cx),
            Command::ListSessions => return Ok(self.session_list()),
            Command::NewTab => self.new_tab(window, cx),
            Command::NextTab => self.cycle_tab(1, window, cx),
            Command::PreviousTab => self.cycle_tab(-1, window, cx),
            Command::SplitVertical => self.split(Axis::Horizontal, window, cx),
            Command::SplitHorizontal => self.split(Axis::Vertical, window, cx),
            Command::ClosePane => {
                let pane = self.focused_pane(window, cx);
                self.close(pane.entity_id(), window, cx);
            }
            Command::Focus(direction) => self.move_focus(direction, window, cx),
        }
        Ok(Vec::new())
    }

    fn session(&self) -> &Session {
        &self.sessions[self.active_session]
    }

    fn session_mut(&mut self) -> &mut Session {
        &mut self.sessions[self.active_session]
    }

    fn tab(&self) -> &Tab {
        let session = self.session();
        &session.tabs[session.active]
    }

    fn tab_mut(&mut self) -> &mut Tab {
        let session = self.session_mut();
        &mut session.tabs[session.active]
    }

    fn leaves(&self) -> Vec<Entity<TerminalView>> {
        self.tab().leaves()
    }

    fn spawn_pane(
        &mut self,
        directory: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<TerminalView>> {
        let pane = TerminalView::spawn(directory, window, cx).ok()?;
        let subscription = Self::subscribe(&pane, window, cx);
        self.subscriptions.insert(pane.entity_id(), subscription);
        Some(pane)
    }

    fn focused_pane(&self, window: &Window, cx: &App) -> Entity<TerminalView> {
        self.leaves()
            .into_iter()
            .find(|pane| pane.focus_handle(cx).contains_focused(window, cx))
            .unwrap_or_else(|| self.tab().last_focused.clone())
    }

    fn current_directory(&self, window: &Window, cx: &App) -> Option<PathBuf> {
        self.focused_pane(window, cx)
            .read(cx)
            .working_directory()
            .or_else(|| self.session().directory.clone())
    }

    fn focus(&mut self, pane: &Entity<TerminalView>, window: &mut Window, cx: &mut Context<Self>) {
        self.tab_mut().last_focused = pane.clone();
        window.focus(&pane.focus_handle(cx));
        cx.notify();
    }

    fn split(&mut self, axis: Axis, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.focused_pane(window, cx);
        let Some(path) = self.tab().root.find_path(target.entity_id()) else {
            return;
        };
        let directory = self.current_directory(window, cx);
        let Some(pane) = self.spawn_pane(directory, window, cx) else {
            return;
        };
        let root = &mut self.tab_mut().root;

        if let Some((&index, parent_path)) = path.split_last()
            && let Some(parent) = root.split_mut(parent_path)
            && parent.axis == axis
        {
            let half = parent.ratios[index] / 2.0;
            parent.ratios[index] = half;
            parent.ratios.insert(index + 1, half);
            parent
                .children
                .insert(index + 1, PaneNode::Leaf(pane.clone()));
        } else if let Some(node) = root.get_mut(&path) {
            let existing = node.take();
            *node = PaneNode::Split(Split::new(
                axis,
                vec![existing, PaneNode::Leaf(pane.clone())],
            ));
        }

        self.focus(&pane, window, cx);
    }

    fn close(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let Some((session_index, tab_index, path)) =
            self.sessions
                .iter()
                .enumerate()
                .find_map(|(session_index, session)| {
                    session
                        .tabs
                        .iter()
                        .enumerate()
                        .find_map(|(tab_index, tab)| {
                            Some((session_index, tab_index, tab.root.find_path(id)?))
                        })
                })
        else {
            return;
        };
        self.subscriptions.remove(&id);

        let Some((&index, parent_path)) = path.split_last() else {
            self.close_tab(session_index, tab_index, window, cx);
            return;
        };

        let is_active_tab = session_index == self.active_session
            && tab_index == self.sessions[session_index].active;
        let was_focused = self.sessions[session_index].tabs[tab_index]
            .last_focused
            .entity_id()
            == id
            || (is_active_tab && self.focused_pane(window, cx).entity_id() == id);
        let tab = &mut self.sessions[session_index].tabs[tab_index];
        let position = tab.leaves().iter().position(|pane| pane.entity_id() == id);

        let Some(parent) = tab.root.split_mut(parent_path) else {
            return;
        };
        parent.children.remove(index);
        let freed = parent.ratios.remove(index);
        parent.ratios[index.saturating_sub(1)] += freed;
        if parent.children.len() == 1 {
            tab.root.collapse(parent_path);
        }

        let next = position.and_then(|position| {
            let remaining = tab.leaves();
            remaining
                .get(position.saturating_sub(1))
                .or(remaining.first())
                .cloned()
        });
        if was_focused && let Some(next) = next {
            if is_active_tab {
                self.focus(&next, window, cx);
            } else {
                self.sessions[session_index].tabs[tab_index].last_focused = next;
            }
        }
        cx.notify();
    }

    fn close_tab(
        &mut self,
        session_index: usize,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let session = &mut self.sessions[session_index];
        if session.tabs.len() == 1 {
            self.close_session(session_index, window, cx);
            return;
        }
        session.tabs.remove(index);
        if session.active > index || session.active >= session.tabs.len() {
            session.active -= 1;
        }
        if session_index == self.active_session {
            self.drag = None;
            let pane = self.tab().last_focused.clone();
            self.focus(&pane, window, cx);
        } else {
            cx.notify();
        }
    }

    fn close_session(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.sessions.len() == 1 {
            cx.quit();
            return;
        }
        let was_active = index == self.active_session;
        self.sessions.remove(index);
        if self.active_session > index || self.active_session >= self.sessions.len() {
            self.active_session -= 1;
        }
        self.previous_session = match self.previous_session {
            Some(previous) if previous == index => None,
            Some(previous) if previous > index => Some(previous - 1),
            previous => previous,
        }
        .filter(|&previous| previous != self.active_session);
        if was_active {
            self.activate_session(self.active_session, window, cx);
        } else {
            cx.notify();
        }
    }

    fn new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let directory = self.current_directory(window, cx);
        let Some(pane) = self.spawn_pane(directory, window, cx) else {
            return;
        };
        let session = self.session_mut();
        session.tabs.push(Tab::new(pane));
        let index = session.tabs.len() - 1;
        self.activate_tab(index, window, cx);
    }

    fn activate_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.session().tabs.len() {
            return;
        }
        self.session_mut().active = index;
        self.drag = None;
        let pane = self.tab().last_focused.clone();
        self.focus(&pane, window, cx);
    }

    fn cycle_tab(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.session();
        let count = session.tabs.len() as isize;
        let index = (session.active as isize + step).rem_euclid(count) as usize;
        self.activate_tab(index, window, cx);
    }

    fn new_session(
        &mut self,
        name: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Vec<String>, String> {
        let name: SharedString = name.trim().to_string().into();
        if name.is_empty() {
            return Err("session name is empty".into());
        }
        if self.sessions.iter().any(|session| session.name == name) {
            return Err(format!("session `{name}` already exists"));
        }
        let directory = self
            .repos
            .directory_for(&name)
            .or_else(|| self.current_directory(window, cx));
        let pane = self
            .spawn_pane(directory.clone(), window, cx)
            .ok_or_else(|| "could not start a shell".to_string())?;
        self.sessions.push(Session::new(name, directory, pane));
        self.activate_session(self.sessions.len() - 1, window, cx);
        Ok(Vec::new())
    }

    fn switch_or_create(
        &mut self,
        name: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Vec<String>, String> {
        let trimmed = name.trim();
        match self
            .sessions
            .iter()
            .position(|session| session.name.as_ref() == trimmed)
        {
            Some(index) => {
                self.activate_session(index, window, cx);
                Ok(Vec::new())
            }
            None => self.new_session(name, window, cx),
        }
    }

    fn activate_session(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.sessions.len() {
            return;
        }
        if index != self.active_session {
            self.previous_session = Some(self.active_session);
        }
        self.popup = None;
        self.active_session = index;
        self.drag = None;
        let pane = self.tab().last_focused.clone();
        self.focus(&pane, window, cx);
    }

    fn switch_to_last_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(previous) = self.previous_session {
            self.activate_session(previous, window, cx);
        }
    }

    fn session_list(&self) -> Vec<String> {
        self.sessions
            .iter()
            .enumerate()
            .map(|(index, session)| {
                let marker = if index == self.active_session {
                    '*'
                } else {
                    ' '
                };
                format!("{marker} {}", session.name)
            })
            .collect()
    }

    fn toggle_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker.take().is_some() {
            self.restore_focus(window, cx);
            return;
        }
        let names = self
            .sessions
            .iter()
            .map(|session| session.name.clone())
            .collect();
        let active = self.active_session;
        let repos = self.repos.clone();
        let picker = cx.new(|cx| SessionPicker::new(names, active, repos, window, cx));
        let subscription = cx.subscribe_in(&picker, window, |this, _, event, window, cx| {
            this.picker = None;
            match event {
                PickerEvent::Confirm(name) => {
                    if this.switch_or_create(name.clone(), window, cx).is_err() {
                        this.restore_focus(window, cx);
                    }
                }
                PickerEvent::Dismiss => this.restore_focus(window, cx),
            }
        });
        window.focus(&picker.focus_handle(cx));
        self.picker = Some((picker, subscription));
        cx.notify();
    }

    fn toggle_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup.is_some() {
            self.close_popup(window, cx);
        } else {
            let command = cx.global::<Config>().popup_command.clone();
            self.open_popup(&command, None, window, cx);
        }
    }

    fn close_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup.take().is_some() {
            self.restore_focus(window, cx);
        }
    }

    fn open_scrollback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker.is_some() {
            return;
        }
        let pane = self.focused_pane(window, cx);
        let scrollback = pane.read(cx).scrollback();
        let Ok(file) = ScrollbackFile::write(pane.entity_id(), &scrollback.text) else {
            return;
        };
        let command = format!(
            "nvim -M -n -i NONE +{} -c 'lua require(\"pitty\").scrollback()' '{}'",
            scrollback.line,
            file.0.display()
        );
        self.open_popup(&command, Some(file), window, cx);
    }

    fn open_popup(
        &mut self,
        command: &str,
        scrollback: Option<ScrollbackFile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.picker = None;
        let directory = self.current_directory(window, cx);
        let Ok(view) = TerminalView::spawn_command(directory, command, window, cx) else {
            self.restore_focus(window, cx);
            return;
        };
        let subscription =
            cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
                TerminalEvent::Exited => this.close_popup(window, cx),
                TerminalEvent::TitleChanged => cx.notify(),
            });
        window.focus(&view.focus_handle(cx));
        self.popup = Some(Popup {
            view,
            _subscription: subscription,
            _scrollback: scrollback,
        });
        cx.notify();
    }

    fn render_popup(&self, popup: &Entity<TerminalView>) -> impl IntoElement {
        div()
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .items_center()
            .occlude()
            .child(
                div()
                    .w(relative(POPUP_SIZE_FRACTION))
                    .h(relative(POPUP_SIZE_FRACTION))
                    .overflow_hidden()
                    .border_1()
                    .border_color(rgb(ui::BORDER))
                    .rounded_md()
                    .shadow_lg()
                    .child(popup.clone()),
            )
    }

    fn restore_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pane_focused = self
            .leaves()
            .iter()
            .any(|pane| pane.focus_handle(cx).contains_focused(window, cx));
        if pane_focused {
            cx.notify();
        } else {
            let pane = self.tab().last_focused.clone();
            self.focus(&pane, window, cx);
        }
    }

    fn focus_from_key(
        &mut self,
        direction: Direction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.picker.is_some() {
            return;
        }
        if self.popup.is_some() {
            cx.propagate();
            return;
        }
        let pane = self.focused_pane(window, cx);
        if pane.read(cx).foreground_process_name().as_deref() == Some("nvim") {
            cx.propagate();
            return;
        }
        self.move_focus(direction, window, cx);
    }

    fn move_focus(&mut self, direction: Direction, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.focused_pane(window, cx);
        let from = current.read(cx).bounds();
        let center = from.center();

        let target = self
            .leaves()
            .into_iter()
            .filter(|pane| pane.entity_id() != current.entity_id())
            .filter_map(|pane| {
                let to = pane.read(cx).bounds();
                let (gap, overlaps, offset) = match direction {
                    Direction::Left => (
                        from.left() - to.right(),
                        to.top() < from.bottom() && to.bottom() > from.top(),
                        (to.center().y - center.y).abs(),
                    ),
                    Direction::Right => (
                        to.left() - from.right(),
                        to.top() < from.bottom() && to.bottom() > from.top(),
                        (to.center().y - center.y).abs(),
                    ),
                    Direction::Up => (
                        from.top() - to.bottom(),
                        to.left() < from.right() && to.right() > from.left(),
                        (to.center().x - center.x).abs(),
                    ),
                    Direction::Down => (
                        to.top() - from.bottom(),
                        to.left() < from.right() && to.right() > from.left(),
                        (to.center().x - center.x).abs(),
                    ),
                };
                (overlaps && gap >= px(-DIVIDER_HIT_SIZE)).then_some((gap, offset, pane))
            })
            .min_by(|a, b| {
                a.0.partial_cmp(&b.0)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            })
            .map(|(_, _, pane)| pane);

        if let Some(target) = target {
            self.focus(&target, window, cx);
        }
    }

    fn start_drag(&mut self, split_path: Vec<usize>, index: usize, start: Point<Pixels>) {
        let Some(split) = self.tab_mut().root.split_mut(&split_path) else {
            return;
        };
        let start_ratios = (split.ratios[index], split.ratios[index + 1]);
        self.drag = Some(Drag {
            split_path,
            index,
            start,
            start_ratios,
        });
    }

    fn drag_to(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = &self.drag else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            return;
        }
        let session = &mut self.sessions[self.active_session];
        let Some(split) = session.tabs[session.active]
            .root
            .split_mut(&drag.split_path)
        else {
            self.drag = None;
            return;
        };
        let bounds = split.bounds.get();
        let (moved, total) = match split.axis {
            Axis::Horizontal => (event.position.x - drag.start.x, bounds.size.width),
            Axis::Vertical => (event.position.y - drag.start.y, bounds.size.height),
        };
        if total <= px(0.) {
            return;
        }

        let (first, second) = drag.start_ratios;
        let pair = first + second;
        let min = (MIN_PANE_SIZE / f32::from(total)).min(pair / 2.0);
        let first = (first + moved / total).clamp(min, pair - min);
        split.ratios[drag.index] = first;
        split.ratios[drag.index + 1] = pair - first;
        cx.notify();
    }

    fn render_node(&self, node: &PaneNode, path: Vec<usize>, cx: &mut Context<Self>) -> AnyElement {
        let split = match node {
            PaneNode::Leaf(pane) => {
                return div().size_full().child(pane.clone()).into_any_element();
            }
            PaneNode::Split(split) => split,
        };

        let bounds = split.bounds.clone();
        let mut container = div().size_full().flex().relative().child(
            canvas(move |measured, _, _| bounds.set(measured), |_, _, _, _| {})
                .absolute()
                .size_full(),
        );
        container = match split.axis {
            Axis::Horizontal => container.flex_row(),
            Axis::Vertical => container.flex_col(),
        };

        for (index, (child, ratio)) in split.children.iter().zip(&split.ratios).enumerate() {
            if index > 0 {
                container =
                    container.child(self.render_divider(split.axis, path.clone(), index - 1, cx));
            }
            let mut child_path = path.clone();
            child_path.push(index);
            let mut cell = div()
                .flex_basis(relative(0.))
                .flex_shrink()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .child(self.render_node(child, child_path, cx));
            cell.style().flex_grow = Some(*ratio);
            container = container.child(cell);
        }
        container.into_any_element()
    }

    fn render_divider(
        &self,
        axis: Axis,
        split_path: Vec<usize>,
        index: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let offset = px(-(DIVIDER_HIT_SIZE - 1.0) / 2.0);
        let handle = div().absolute().on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                this.start_drag(split_path.clone(), index, event.position);
                cx.stop_propagation();
            }),
        );
        let handle = match axis {
            Axis::Horizontal => handle
                .top_0()
                .bottom_0()
                .left(offset)
                .w(px(DIVIDER_HIT_SIZE))
                .cursor_col_resize(),
            Axis::Vertical => handle
                .left_0()
                .right_0()
                .top(offset)
                .h(px(DIVIDER_HIT_SIZE))
                .cursor_row_resize(),
        };

        let divider = div().flex_none().relative().bg(rgb(ui::BORDER));
        match axis {
            Axis::Horizontal => divider.w(px(1.)).h_full(),
            Axis::Vertical => divider.h(px(1.)).w_full(),
        }
        .child(handle)
    }

    fn unless_popup<A: gpui::Action>(
        cx: &mut Context<Self>,
        handler: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl Fn(&A, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _: &A, window, cx| {
            if this.popup.is_none() {
                handler(this, window, cx);
            }
        })
    }

    fn render_tab_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_row()
            .flex_none()
            .h(px(TAB_BAR_HEIGHT))
            .pl(px(TAB_BAR_LEADING_INSET))
            .bg(rgb(ui::TAB_BAR_BACKGROUND))
            .on_mouse_down(MouseButton::Left, |event: &MouseDownEvent, window, _| {
                if event.click_count == 2 {
                    titlebar_double_click(window);
                } else {
                    window.start_window_move();
                }
            })
            .border_b_1()
            .border_color(rgb(ui::BORDER))
            .text_size(px(12.))
            .text_color(rgb(ui::DIM_TEXT))
            .child(
                div()
                    .flex_none()
                    .h_full()
                    .pr_3()
                    .flex()
                    .items_center()
                    .text_color(rgb(ui::FAINT_TEXT))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.toggle_picker(window, cx);
                        }),
                    )
                    .child(self.session().name.clone()),
            )
            .children(self.session().tabs.iter().enumerate().map(|(index, tab)| {
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .px_3()
                    .flex()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .border_l_1()
                    .border_color(rgb(ui::BORDER))
                    .when(index == self.session().active, |tab| {
                        tab.bg(rgb(ui::ACTIVE_TAB_BACKGROUND))
                            .text_color(rgb(ui::TEXT))
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            if event.click_count == 2 {
                                titlebar_double_click(window);
                                return;
                            }
                            this.activate_tab(index, window, cx);
                            window.start_window_move();
                        }),
                    )
                    .child(tab.last_focused.read(cx).title())
            }))
            .when(cfg!(not(target_os = "macos")), |bar| {
                bar.child(render_window_controls())
            })
    }
}

fn titlebar_double_click(window: &Window) {
    if cfg!(target_os = "macos") {
        window.titlebar_double_click();
    } else {
        window.zoom_window();
    }
}

fn render_window_controls() -> impl IntoElement {
    div()
        .flex_none()
        .h_full()
        .flex()
        .border_l_1()
        .border_color(rgb(ui::BORDER))
        .text_size(px(16.))
        .child(render_window_button("−", |window| {
            window.minimize_window()
        }))
        .child(render_window_button("□", |window| window.zoom_window()))
        .child(render_window_button("×", |window| window.remove_window()))
}

fn render_window_button(label: &'static str, action: fn(&mut Window)) -> impl IntoElement {
    div()
        .h_full()
        .px_3()
        .flex()
        .items_center()
        .cursor_pointer()
        .hover(|button| button.text_color(rgb(ui::TEXT)))
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            action(window);
        })
        .child(label)
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focused_pane(window, cx);
        window.set_window_title(&format!(
            "{} — {}",
            self.session().name,
            focused.read(cx).title()
        ));
        self.tab_mut().last_focused = focused;

        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .on_action(Self::unless_popup::<ToggleSessionPicker>(
                cx,
                Self::toggle_picker,
            ))
            .on_action(Self::unless_popup::<SwitchToLastSession>(
                cx,
                Self::switch_to_last_session,
            ))
            .on_action(Self::unless_popup::<SplitVertically>(
                cx,
                |this, window, cx| this.split(Axis::Horizontal, window, cx),
            ))
            .on_action(Self::unless_popup::<SplitHorizontally>(
                cx,
                |this, window, cx| this.split(Axis::Vertical, window, cx),
            ))
            .on_action(
                cx.listener(|this, _: &TogglePopup, window, cx| this.toggle_popup(window, cx)),
            )
            .on_action(Self::unless_popup::<OpenScrollback>(
                cx,
                Self::open_scrollback,
            ))
            .on_action(cx.listener(|this, _: &ClosePane, window, cx| {
                if this.popup.is_some() {
                    this.close_popup(window, cx);
                    return;
                }
                let pane = this.focused_pane(window, cx);
                this.close(pane.entity_id(), window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusLeft, window, cx| {
                this.focus_from_key(Direction::Left, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusRight, window, cx| {
                this.focus_from_key(Direction::Right, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusUp, window, cx| {
                this.focus_from_key(Direction::Up, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusDown, window, cx| {
                this.focus_from_key(Direction::Down, window, cx)
            }))
            .on_action(Self::unless_popup::<NewTab>(cx, Self::new_tab))
            .on_action(Self::unless_popup::<NextTab>(cx, |this, window, cx| {
                this.cycle_tab(1, window, cx)
            }))
            .on_action(Self::unless_popup::<PreviousTab>(cx, |this, window, cx| {
                this.cycle_tab(-1, window, cx)
            }))
            .on_mouse_move(
                cx.listener(|this, event: &MouseMoveEvent, _, cx| this.drag_to(event, cx)),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _| this.drag = None),
            )
            .child(self.render_tab_bar(cx))
            .child(div().flex_1().min_h_0().child(self.render_node(
                &self.tab().root,
                Vec::new(),
                cx,
            )))
            .children(self.picker.as_ref().map(|(picker, _)| picker.clone()))
            .children(
                self.popup
                    .as_ref()
                    .map(|popup| self.render_popup(&popup.view)),
            )
    }
}
