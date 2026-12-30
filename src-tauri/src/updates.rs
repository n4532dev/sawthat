use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{anyhow, bail, Result};
use parking_lot::Mutex;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::commands::App;

const RELAUNCH_WITHOUT_ARGS: &str = "/R";

#[derive(Default)]
pub struct Updates {
    found: Mutex<Option<Update>>,
    postponed: Mutex<Option<String>>,
    installing: AtomicBool,
}

#[derive(Serialize)]
pub struct NewVersion {
    version: String,
    postponed: bool,
}

fn is_installed() -> bool {
    std::env::current_exe().is_ok_and(|exe| exe.with_file_name("uninstall.exe").exists())
}

pub async fn check(app: &AppHandle) -> Result<Option<NewVersion>> {
    if !is_installed() {
        bail!("only the installed version can update itself");
    }
    let found = app.updater_builder().installer_arg(RELAUNCH_WITHOUT_ARGS).build()?.check().await.map_err(|e| {
        log::warn!("update check failed: {e}");
        anyhow!("could not check for updates")
    })?;
    let updates = &app.state::<App>().updates;
    let new = found.as_ref().map(|update| NewVersion {
        version: update.version.clone(),
        postponed: updates.postponed.lock().as_ref() == Some(&update.version),
    });
    *updates.found.lock() = found.map(|update| update.restart_after_install(false));
    Ok(new)
}

pub fn postpone(app: &AppHandle) {
    let updates = &app.state::<App>().updates;
    let version = updates.found.lock().as_ref().map(|update| update.version.clone());
    *updates.postponed.lock() = version;
}

pub async fn install(app: &AppHandle) -> Result<()> {
    let state = app.state::<App>();
    let update = state.updates.found.lock().clone().ok_or_else(|| anyhow!("there is no update to install"))?;
    if state.is_exporting() {
        bail!("wait for the export to finish first");
    }
    if state.shared.status.lock().streaming {
        bail!("end the stream first");
    }
    if state.updates.installing.swap(true, Ordering::Relaxed) {
        bail!("the update is already being installed");
    }
    let result = download_and_run(app, update).await;
    state.updates.installing.store(false, Ordering::Relaxed);
    result
}

async fn download_and_run(app: &AppHandle, update: Update) -> Result<()> {
    let mut received = 0;
    let mut shown = 0;
    let report = |chunk: usize, total: Option<u64>| {
        received += chunk as u64;
        let percent = received * 100 / total.unwrap_or(u64::MAX).max(1);
        if percent > shown {
            shown = percent;
            let _ = app.emit("update", percent);
        }
    };
    let installer = update.download(report, || {}).await.map_err(|e| {
        log::error!("update download failed: {e}");
        anyhow!("the update could not be downloaded")
    })?;
    if app.state::<App>().is_exporting() {
        bail!("wait for the export to finish first");
    }
    if app.state::<App>().shared.status.lock().streaming {
        bail!("end the stream first");
    }

    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::stop_capture(&app);
        if let Err(e) = update.install(installer) {
            log::error!("update could not be installed: {e}");
            app.restart();
        }
    })
    .await?;
    Ok(())
}
