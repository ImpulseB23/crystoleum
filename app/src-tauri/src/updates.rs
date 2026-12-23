//! Keeps the app up to date. It runs here and not in the window, because the app spends most of
//! its life in the tray with no window at all.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::toast::Tone;
use crate::{App, lock};

/// An update found this soon after the app starts is installed straight away, before anything
/// worth keeping is in the replay buffer. One found later waits for a restart.
const LAUNCH_WINDOW: Duration = Duration::from_secs(4);
const CHECK_EVERY: Duration = Duration::from_secs(30 * 60);

#[derive(Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Step {
    #[default]
    Idle,
    Checking,
    None,
    Downloading,
    /// Downloaded and waiting for a restart.
    Ready,
    Installing,
    Error,
}

#[derive(Clone, Default, Serialize)]
pub struct Status {
    status: Step,
    version: String,
    progress: f32,
    error: String,
    /// Going in now, at launch, with the window showing how far along it is.
    launch: bool,
}

#[derive(Default)]
pub struct Updates {
    status: Mutex<Status>,
    /// A downloaded update and its installer, as checked against the signature, until it's
    /// installed.
    ready: Mutex<Option<(Update, Vec<u8>)>>,
    /// Held by the one check that may run at a time.
    checking: tokio::sync::Mutex<()>,
}

fn set(app: &AppHandle, change: impl FnOnce(&mut Status)) {
    let updates = app.state::<Updates>();
    let status = {
        let mut status = lock(&updates.status);
        change(&mut status);
        status.clone()
    };
    let _ = app.emit("updates", status);
}

/// Runs the installer, which closes the app and starts the new version with the same arguments.
fn install(app: &AppHandle, update: &Update, installer: &[u8]) {
    if let Err(error) = update.install(installer) {
        log::warn!("update install failed: {error}");
        set(app, |status| {
            status.status = Step::Error;
            status.error = error.to_string();
            status.launch = false;
        });
    }
}

fn recording(app: &AppHandle) -> bool {
    lock(&app.state::<App>().capture).is_recording()
}

async fn check(app: AppHandle, manual: bool, started: Option<Instant>) {
    let updates = app.state::<Updates>();
    let Ok(_one) = updates.checking.try_lock() else {
        return;
    };
    if lock(&updates.ready).is_some() {
        return;
    }
    if manual {
        set(&app, |status| status.status = Step::Checking);
    }
    let fail = |error: tauri_plugin_updater::Error| {
        log::warn!("update check failed: {error}");
        // A check nobody asked for fails quietly: there's another in half an hour.
        set(&app, |status| {
            status.launch = false;
            if manual {
                status.status = Step::Error;
                status.error = error.to_string();
            } else if status.status != Step::None {
                status.status = Step::Idle;
            }
        });
    };

    // The installer ends the process outright, so the recorder is stopped first.
    let stopping = app.clone();
    let updater = match app
        .updater_builder()
        .on_before_exit(move || lock(&stopping.state::<App>().capture).stop())
        .build()
    {
        Ok(updater) => updater,
        Err(error) => return fail(error),
    };
    let update = match updater.check().await {
        Ok(Some(update)) => update,
        Ok(None) => return set(&app, |status| status.status = Step::None),
        Err(error) => return fail(error),
    };
    let at_launch =
        started.is_some_and(|started| started.elapsed() <= LAUNCH_WINDOW) && !recording(&app);

    set(&app, |status| {
        status.status = Step::Downloading;
        status.version = update.version.clone();
        status.progress = 0.0;
        status.error.clear();
        status.launch = at_launch;
    });
    if at_launch {
        crate::show_window(&app);
    }
    let mut received = 0u64;
    let mut shown = 0u32;
    let progress = app.clone();
    let installer = update
        .download(
            move |chunk, total| {
                received += chunk as u64;
                let percent = total.map_or(0, |total| (received * 100 / total.max(1)) as u32);
                if percent != shown {
                    shown = percent;
                    set(&progress, |status| status.progress = percent as f32 / 100.0);
                }
            },
            || {},
        )
        .await;
    let installer = match installer {
        Ok(installer) => installer,
        Err(error) => return fail(error),
    };

    if at_launch && !recording(&app) {
        log::info!("installing update {} at launch", update.version);
        set(&app, |status| status.status = Step::Installing);
        return install(&app, &update, &installer);
    }
    set(&app, |status| {
        status.status = Step::Ready;
        status.launch = false;
    });
    crate::toast(&app, "Update ready", &update.version, Tone::Info);
    *lock(&updates.ready) = Some((update, installer));
}

/// Checks now, and every half hour for as long as the app runs.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        check(app.clone(), false, Some(Instant::now())).await;
        loop {
            tokio::time::sleep(CHECK_EVERY).await;
            check(app.clone(), false, None).await;
        }
    });
}

#[tauri::command]
pub fn update_status(updates: State<'_, Updates>) -> Status {
    lock(&updates.status).clone()
}

#[tauri::command]
pub fn check_for_update(app: AppHandle) {
    tauri::async_runtime::spawn(check(app, true, None));
}

/// Installs the downloaded update. The app closes and comes back as the new version.
#[tauri::command(async)]
pub fn install_update(app: AppHandle, updates: State<'_, Updates>) -> Result<(), String> {
    if recording(&app) {
        return Err("Stop the recording first".into());
    }
    let Some((update, installer)) = lock(&updates.ready).take() else {
        return Ok(());
    };
    install(&app, &update, &installer);
    Ok(())
}
