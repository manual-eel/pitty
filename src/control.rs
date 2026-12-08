use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::Result;
use async_channel::{Receiver, Sender};

use crate::workspace::Direction;

pub const SOCKET_ENV: &str = "PITTY_SOCKET";

pub fn socket_path() -> PathBuf {
    std::env::temp_dir().join(format!("pitty-{}.sock", std::process::id()))
}

#[derive(Clone)]
pub enum Command {
    NewTab,
    NextTab,
    PreviousTab,
    SplitVertical,
    SplitHorizontal,
    ClosePane,
    Focus(Direction),
    NewSession(String),
    SwitchSession(String),
    ListSessions,
}

impl Command {
    fn parse(line: &str) -> Option<Self> {
        let line = line.trim();
        let (word, rest) = line
            .split_once(char::is_whitespace)
            .map(|(word, rest)| (word, rest.trim()))
            .unwrap_or((line, ""));
        let command = match (word, rest) {
            ("new-tab", "") => Command::NewTab,
            ("next-tab", "") => Command::NextTab,
            ("previous-tab", "") => Command::PreviousTab,
            ("split-vertical", "") => Command::SplitVertical,
            ("split-horizontal", "") => Command::SplitHorizontal,
            ("close-pane", "") => Command::ClosePane,
            ("list-sessions", "") => Command::ListSessions,
            ("focus", direction) => Command::Focus(match direction {
                "left" => Direction::Left,
                "right" => Direction::Right,
                "up" => Direction::Up,
                "down" => Direction::Down,
                _ => return None,
            }),
            ("new-session", name) if !name.is_empty() => Command::NewSession(name.into()),
            ("switch-session", name) if !name.is_empty() => Command::SwitchSession(name.into()),
            _ => return None,
        };
        Some(command)
    }
}

pub struct Request {
    pub command: Command,
    reply: Sender<Result<Vec<String>, String>>,
}

impl Request {
    pub fn respond(self, result: Result<Vec<String>, String>) {
        let _ = self.reply.send_blocking(result);
    }
}

pub fn listen(path: &Path) -> Result<Receiver<Request>> {
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    let (requests, receiver) = async_channel::unbounded();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = serve(stream, &requests);
        }
    });
    Ok(receiver)
}

fn serve(stream: UnixStream, requests: &Sender<Request>) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line)?;
    let line = line.trim();

    let result = match Command::parse(line) {
        None => Err(format!("unknown command `{line}`")),
        Some(command) => {
            let (reply, response) = async_channel::bounded(1);
            requests
                .send_blocking(Request { command, reply })
                .map_err(|_| "pitty is shutting down".to_string())
                .and_then(|()| {
                    response
                        .recv_blocking()
                        .unwrap_or_else(|_| Err("pitty dropped the request".into()))
                })
        }
    };

    let mut stream = stream;
    match result {
        Ok(lines) => {
            for line in lines {
                writeln!(stream, "{line}")?;
            }
            writeln!(stream, "ok")
        }
        Err(message) => writeln!(stream, "error: {message}"),
    }
}
