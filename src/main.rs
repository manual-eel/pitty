mod colors;
mod config;
mod control;
mod keybindings;
mod keys;
mod process;
mod repos;
mod session_picker;
mod terminal_element;
mod terminal_view;
mod workspace;

use async_channel::Receiver;
use gpui::{
    App, Application, Bounds, TitlebarOptions, WindowBounds, WindowHandle, WindowOptions, actions,
    point, prelude::*, px, size,
};

use control::Request;
use workspace::{TRAFFIC_LIGHT_POSITION, Workspace};

actions!(pitty, [Quit]);

fn main() -> anyhow::Result<()> {
    let conf = config::Config::new()?;
    let key_bindings = keybindings::load(&conf.keys)?;
    Application::new().run(|cx: &mut App| {
        cx.set_global(conf);
        cx.bind_keys(key_bindings);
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
