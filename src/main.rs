mod colors;
mod config;
mod control;
mod keys;
mod process;
mod repos;
mod session_picker;
mod terminal_element;
mod terminal_view;
mod workspace;

use async_channel::Receiver;
use gpui::{
    App, Application, Bounds, KeyBinding, TitlebarOptions, WindowBounds, WindowHandle,
    WindowOptions, actions, point, prelude::*, px, size,
};

use control::Request;
use session_picker::{ConfirmSelection, DismissPicker, KEY_CONTEXT, SelectNext, SelectPrevious};
use terminal_view::{Copy, Paste};

use workspace::{
    ClosePane, FocusDown, FocusLeft, FocusRight, FocusUp, NewTab, NextTab, OpenScrollback,
    PreviousTab, SplitDown, SplitRight, SwitchToLastSession, TRAFFIC_LIGHT_POSITION, TogglePopup,
    ToggleSessionPicker, Workspace,
};

actions!(pitty, [Quit]);

fn main() -> anyhow::Result<()> {
    let conf = config::Config::new()?;
    Application::new().run(|cx: &mut App| {
        cx.set_global(conf);
        cx.bind_keys([
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("ctrl-space v", SplitRight, None),
            KeyBinding::new("ctrl-space h", SplitDown, None),
            KeyBinding::new("ctrl-space w", NewTab, None),
            KeyBinding::new("ctrl-space f", ToggleSessionPicker, None),
            KeyBinding::new("ctrl-space s", SwitchToLastSession, None),
            KeyBinding::new("ctrl-space g", TogglePopup, None),
            KeyBinding::new("ctrl-space [", OpenScrollback, None),
            KeyBinding::new("cmd-k", NextTab, None),
            KeyBinding::new("cmd-j", PreviousTab, None),
            KeyBinding::new("cmd-w", ClosePane, None),
            KeyBinding::new("ctrl-h", FocusLeft, None),
            KeyBinding::new("ctrl-j", FocusDown, None),
            KeyBinding::new("ctrl-k", FocusUp, None),
            KeyBinding::new("ctrl-l", FocusRight, None),
            KeyBinding::new("cmd-c", Copy, Some(terminal_view::KEY_CONTEXT)),
            KeyBinding::new("cmd-v", Paste, Some(terminal_view::KEY_CONTEXT)),
            KeyBinding::new("up", SelectPrevious, Some(KEY_CONTEXT)),
            KeyBinding::new("ctrl-k", SelectPrevious, Some(KEY_CONTEXT)),
            KeyBinding::new("ctrl-p", SelectPrevious, Some(KEY_CONTEXT)),
            KeyBinding::new("down", SelectNext, Some(KEY_CONTEXT)),
            KeyBinding::new("ctrl-j", SelectNext, Some(KEY_CONTEXT)),
            KeyBinding::new("ctrl-n", SelectNext, Some(KEY_CONTEXT)),
            KeyBinding::new("enter", ConfirmSelection, Some(KEY_CONTEXT)),
            KeyBinding::new("escape", DismissPicker, Some(KEY_CONTEXT)),
        ]);
        if cfg!(not(target_os = "macos")) {
            cx.bind_keys([
                KeyBinding::new("ctrl-shift-c", Copy, Some(terminal_view::KEY_CONTEXT)),
                KeyBinding::new("ctrl-shift-v", Paste, Some(terminal_view::KEY_CONTEXT)),
            ]);
        }
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let socket = control::socket_path();
        let requests = match control::listen(&socket) {
            Ok(requests) => {
                cx.on_app_quit(move |_| {
                    let _ = std::fs::remove_file(&socket);
                    async {}
                })
                .detach();
                Some(requests)
            }
            Err(error) => {
                eprintln!("pitty: control socket unavailable: {error}");
                None
            }
        };

        let bounds = Bounds::centered(None, size(px(900.), px(600.)), cx);
        let window = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("pitty".into()),
                        appears_transparent: true,
                        traffic_light_position: Some(point(
                            px(TRAFFIC_LIGHT_POSITION.0),
                            px(TRAFFIC_LIGHT_POSITION.1),
                        )),
                    }),
                    ..Default::default()
                },
                |window, cx| {
                    cx.new(|cx| Workspace::new(window, cx).expect("failed to start terminal"))
                },
            )
            .expect("failed to open window");
        if let Some(requests) = requests {
            serve_requests(requests, window, cx);
        }
        cx.activate(true);
    });
    Ok(())
}

fn serve_requests(requests: Receiver<Request>, window: WindowHandle<Workspace>, cx: &mut App) {
    cx.spawn(async move |cx| {
        while let Ok(request) = requests.recv().await {
            let command = request.command.clone();
            let result = window
                .update(cx, |workspace, window, cx| {
                    workspace.run(command, window, cx)
                })
                .map_err(|_| "pitty has no open window".to_string())
                .and_then(|result| result);
            request.respond(result);
        }
    })
    .detach();
}
