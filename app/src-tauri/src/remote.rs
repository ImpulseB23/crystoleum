//! Lets programs on this PC, such as the Stream Deck plugin, control the app over a named pipe.
//!
//! Both sides send one JSON object per line. The app sends `{"state": ...}` on connecting and
//! whenever something changes; a request carries an `id` and is answered with
//! `{"id": ..., "error": null | "..."}`. Windows only lets the account running the app write to
//! the pipe, and it can't be reached over the network.

use std::io;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::windows::named_pipe::ServerOptions;
use tokio::sync::mpsc;

use crate::{Action, App, lock, perform, set_settings};

const PIPE: &str = r"\\.\pipe\crystoleum";

#[derive(Deserialize)]
struct Request {
    id: u64,
    #[serde(flatten)]
    command: Command,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(tag = "command", rename_all = "camelCase")]
enum Command {
    Perform { action: Action },
    SetReplay { on: bool },
    SetReplayLength { seconds: u32 },
}

#[derive(Serialize)]
#[serde(untagged)]
enum Message {
    State { state: State },
    Reply { id: u64, error: Option<String> },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct State {
    replay_enabled: bool,
    /// Instant replay is being kept right now. It can be enabled and still wait for a game.
    replaying: bool,
    replay_seconds: u32,
    recording: bool,
    recorded_seconds: f64,
    paused: bool,
    mic_muted: bool,
    desktop_muted: bool,
    stats_shown: bool,
}

pub fn serve(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        if let Err(e) = accept(app).await {
            log::warn!("remote control stopped: {e}");
        }
    });
}

async fn accept(app: AppHandle) -> io::Result<()> {
    let mut server = ServerOptions::new()
        .first_pipe_instance(true)
        .create(PIPE)?;
    loop {
        server.connect().await?;
        let client = server;
        // Made before the client is served, so the next one always finds the pipe.
        server = ServerOptions::new().create(PIPE)?;
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            // An error here is the client going away.
            let _ = talk(app, client).await;
        });
    }
}

async fn talk(app: AppHandle, pipe: impl AsyncRead + AsyncWrite) -> io::Result<()> {
    let (reader, mut writer) = tokio::io::split(pipe);
    let mut lines = BufReader::new(reader).lines();
    let mut changes = app.state::<App>().changes.subscribe();
    changes.mark_changed();
    let (replies, mut finished) = mpsc::unbounded_channel();
    loop {
        let message = tokio::select! {
            line = lines.next_line() => {
                let Some(line) = line? else { return Ok(()) };
                match serde_json::from_str::<Request>(&line) {
                    // Runs alongside: a snip only finishes once its area is picked.
                    Ok(Request { id, command }) => {
                        let (app, replies) = (app.clone(), replies.clone());
                        tauri::async_runtime::spawn_blocking(move || {
                            let error = run(app, command).err();
                            let _ = replies.send(Message::Reply { id, error });
                        });
                    }
                    Err(e) => log::warn!("remote request: {e}"),
                }
                continue;
            }
            Ok(()) = changes.changed() => {
                let app = app.clone();
                // Waits for the capture lock, which a restarting capture holds for a while.
                let state = tauri::async_runtime::spawn_blocking(move || state(&app))
                    .await
                    .map_err(io::Error::other)?;
                Message::State { state }
            }
            Some(reply) = finished.recv() => reply,
        };
        let mut line = serde_json::to_vec(&message)?;
        line.push(b'\n');
        writer.write_all(&line).await?;
    }
}

fn run(app: AppHandle, command: Command) -> Result<(), String> {
    let state = app.state::<App>();
    let mut settings = lock(&state.settings).clone();
    match command {
        Command::Perform { action } => return perform(&app, action),
        Command::SetReplay { on } => settings.replay_enabled = on,
        Command::SetReplayLength { seconds } => settings.replay_seconds = seconds,
    }
    set_settings(app.clone(), state, settings).map(|_| ())
}

fn state(app: &AppHandle) -> State {
    let app = app.state::<App>();
    let (replay_enabled, replay_seconds, stats_shown) = {
        let settings = lock(&app.settings);
        (
            settings.replay_enabled,
            settings.replay_seconds,
            settings.stats.enabled,
        )
    };
    let status = lock(&app.capture).status();
    State {
        replay_enabled,
        replaying: status.replaying,
        replay_seconds,
        recording: status.recording,
        recorded_seconds: status.recorded_seconds.unwrap_or_default(),
        paused: status.paused,
        mic_muted: status.mic_muted,
        desktop_muted: status.desktop_muted,
        stats_shown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(json: &str) -> Command {
        serde_json::from_str::<Request>(json).unwrap().command
    }

    #[test]
    fn reads_requests() {
        assert_eq!(
            command(r#"{"id":1,"command":"perform","action":"saveReplay"}"#),
            Command::Perform {
                action: Action::SaveReplay
            }
        );
        assert_eq!(
            command(r#"{"id":2,"command":"setReplay","on":false}"#),
            Command::SetReplay { on: false }
        );
        assert_eq!(
            command(r#"{"id":3,"command":"setReplayLength","seconds":90}"#),
            Command::SetReplayLength { seconds: 90 }
        );
        assert!(serde_json::from_str::<Request>(r#"{"id":4,"command":"quit"}"#).is_err());
    }
}
