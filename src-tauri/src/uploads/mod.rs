mod dropbox;
mod google;
mod s3;
#[cfg(test)]
pub mod tests;
pub mod transfer;
mod webdav;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use crossbeam_channel::{unbounded, Receiver, Sender};
use parking_lot::Mutex;
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use tauri::Emitter;

use crate::controller::Shared;
use crate::library::{self, Item, Kind};
use crate::oauth::{self, Login};
use crate::settings::write_atomic;
use crate::vault::Vault;
use transfer::{is_temporary, Progress, Upload, Uploaded};

const RETRY: Duration = Duration::from_secs(300);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Service {
    Google,
    Dropbox,
    Webdav,
    S3,
}

impl Service {
    const ALL: [Service; 4] = [Service::Google, Service::Dropbox, Service::Webdav, Service::S3];

    pub fn label(self) -> &'static str {
        match self {
            Service::Google => "google drive",
            Service::Dropbox => "dropbox",
            Service::Webdav => "webdav",
            Service::S3 => "s3",
        }
    }

    fn vault_name(self) -> &'static str {
        match self {
            Service::Google => "google",
            Service::Dropbox => "dropbox",
            Service::Webdav => "webdav",
            Service::S3 => "s3",
        }
    }

    fn login(self) -> Option<Login> {
        match self {
            Service::Google => Some(Login::Drive),
            Service::Dropbox => Some(Login::Dropbox),
            Service::Webdav | Service::S3 => None,
        }
    }
}

#[derive(Serialize)]
pub struct Account {
    service: Service,
    connected: bool,
    available: bool,
    detail: String,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    #[default]
    Waiting,
    Uploading,
    Failed,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    id: String,
    item: String,
    title: String,
    service: Service,
    automatic: bool,
    delete: bool,
    #[serde(skip_deserializing)]
    state: State,
    #[serde(skip_deserializing)]
    progress: f64,
    #[serde(skip_deserializing)]
    error: Option<String>,
    #[serde(skip)]
    retry_at: Option<Instant>,
}

pub struct Uploads {
    file: PathBuf,
    jobs: Mutex<Vec<Job>>,
    running: Mutex<Option<(String, Arc<Progress>)>>,
    editing: Mutex<Option<String>>,
    connecting: Mutex<Option<Arc<AtomicBool>>>,
    client: OnceLock<Client>,
    wake: Sender<()>,
    woken: Receiver<()>,
}

/// Tries "name.mp4", then "name (2).mp4" and so on, until one is not taken.
fn free_name<T>(name: &str, mut take: impl FnMut(&str) -> Result<Option<T>>) -> Result<T> {
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, "mp4"));
    for n in 1..100 {
        let next = if n == 1 { name.to_string() } else { format!("{stem} ({n}).{extension}") };
        if let Some(taken) = take(&next)? {
            return Ok(taken);
        }
    }
    bail!("there are too many files with this name")
}

fn remote_name(item: &Item) -> String {
    let stem = item.path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = item.path.extension().unwrap_or_default().to_string_lossy();
    if item.title == item.game || item.title.eq_ignore_ascii_case(&stem) {
        return format!("{stem}.{extension}");
    }
    format!("{}.{extension}", library::safe_name(&item.title))
}

impl Uploads {
    pub fn load(file: PathBuf) -> Self {
        let jobs = fs::read(&file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        let (wake, woken) = unbounded();
        Self { file, jobs: Mutex::new(jobs), running: Mutex::default(), editing: Mutex::default(), connecting: Mutex::default(), client: OnceLock::new(), wake, woken }
    }

    fn client(&self) -> &Client {
        self.client.get_or_init(transfer::client)
    }

    pub fn jobs(&self) -> Vec<Job> {
        self.jobs.lock().clone()
    }

    pub fn is_uploading(&self) -> bool {
        self.running.lock().is_some()
    }

    pub fn set_editing(&self, item: Option<String>) {
        *self.editing.lock() = item;
    }

    pub fn wake(&self) {
        let _ = self.wake.send(());
    }

    pub fn accounts(&self, vault: &Vault) -> Vec<Account> {
        Service::ALL
            .into_iter()
            .map(|service| {
                let saved = vault.get(service.vault_name());
                let detail = match (service, &saved) {
                    (Service::Webdav, Some(saved)) => serde_json::from_str::<webdav::Account>(saved).map(|a| a.label()).unwrap_or_default(),
                    (Service::S3, Some(saved)) => serde_json::from_str::<s3::Account>(saved).map(|a| a.label()).unwrap_or_default(),
                    _ => String::new(),
                };
                Account { service, connected: saved.is_some(), available: service.login().is_none_or(|login| login.client_id().is_ok()), detail }
            })
            .collect()
    }

    pub fn connect(&self, service: Service, details: serde_json::Value, vault: &Vault) -> Result<()> {
        match service {
            Service::Webdav => {
                let account: webdav::Account = serde_json::from_value(details)?;
                account.test(self.client())?;
                vault.set(service.vault_name(), &serde_json::to_string(&account)?)
            }
            Service::S3 => {
                let account: s3::Account = serde_json::from_value(details)?;
                account.test(self.client())?;
                vault.set(service.vault_name(), &serde_json::to_string(&account)?)
            }
            Service::Google | Service::Dropbox => {
                self.cancel_connect();
                let cancel = Arc::new(AtomicBool::new(false));
                *self.connecting.lock() = Some(cancel.clone());
                oauth::sign_in(service.login().unwrap(), vault, self.client(), &cancel)
            }
        }
    }

    pub fn cancel_connect(&self) {
        if let Some(cancel) = self.connecting.lock().take() {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn add_automatic(&self, shared: &Shared, item: &Item, exported: bool) {
        let settings = shared.settings.lock().uploading.clone();
        let wanted = match item.kind {
            _ if exported => settings.exports,
            Kind::Clip => settings.clips,
            Kind::Recording => settings.recordings,
        };
        if let Some(service) = settings.to.filter(|service| wanted && shared.vault.has(service.vault_name())) {
            self.add(shared, std::slice::from_ref(item), service, true, settings.delete_after);
        }
    }

    pub fn add(&self, shared: &Shared, items: &[Item], service: Service, automatic: bool, delete: bool) {
        {
            let mut jobs = self.jobs.lock();
            for item in items {
                if jobs.iter().any(|j| j.item == item.id && j.service == service && j.state != State::Failed) {
                    continue;
                }
                jobs.retain(|j| j.item != item.id || j.service != service);
                jobs.push(Job {
                    id: library::new_id(),
                    item: item.id.clone(),
                    title: item.title.clone(),
                    service,
                    automatic,
                    delete,
                    state: State::Waiting,
                    progress: 0.0,
                    error: None,
                    retry_at: None,
                });
            }
        }
        self.changed(shared);
        self.wake();
    }

    pub fn retry(&self, shared: &Shared, id: &str) {
        if let Some(job) = self.jobs.lock().iter_mut().find(|j| j.id == id && j.state != State::Uploading) {
            job.state = State::Waiting;
            job.error = None;
            job.retry_at = None;
            job.automatic = false;
        }
        self.changed(shared);
        self.wake();
    }

    pub fn cancel(&self, shared: &Shared, id: &str) {
        self.jobs.lock().retain(|j| j.id != id);
        if let Some((_, progress)) = self.running.lock().as_ref().filter(|(running, _)| running == id) {
            progress.stop.store(true, Ordering::Relaxed);
        }
        self.changed(shared);
    }

    pub fn disconnect(&self, shared: &Shared, service: Service) -> Result<()> {
        let doomed: Vec<_> = self.jobs.lock().iter().filter(|j| j.service == service).map(|j| j.id.clone()).collect();
        doomed.iter().for_each(|id| self.cancel(shared, id));
        // google would sign out youtube too, so its access stays until youtube is gone as well
        if service == Service::Google && !shared.vault.has(Login::Youtube.vault_name()) {
            if let Err(e) = oauth::revoke(oauth::GOOGLE_REVOKE, Login::Drive, &shared.vault, self.client()) {
                log::warn!("google did not remove the access: {e:#}");
            }
        }
        shared.vault.remove(service.vault_name())
    }

    fn changed(&self, shared: &Shared) {
        let jobs = self.jobs.lock();
        let saved = serde_json::to_vec(&*jobs).map_err(Into::into).and_then(|bytes| write_atomic(&self.file, &bytes));
        if let Err(e) = saved {
            log::error!("the upload list could not be saved: {e:#}");
        }
        let _ = shared.app.emit("uploads", &*jobs);
    }

    fn next(&self, shared: &Shared) -> Option<Job> {
        let busy = {
            let live = shared.status.lock().streaming;
            live || shared.settings.lock().uploading.wait_for_game && shared.game.lock().is_some()
        };
        let mut jobs = self.jobs.lock();
        let job = jobs.iter_mut().find(|j| j.state == State::Waiting && !(j.automatic && busy) && j.retry_at.is_none_or(|at| at <= Instant::now()))?;
        job.state = State::Uploading;
        job.progress = 0.0;
        job.error = None;
        Some(job.clone())
    }

    fn work(&self, shared: &Arc<Shared>, job: &Job) -> Result<()> {
        let item = shared.library.get(&job.item)?;
        let size = fs::metadata(&item.path)?.len();
        let progress = Arc::new(Progress::default());
        *self.running.lock() = Some((job.id.clone(), progress.clone()));
        if !self.jobs.lock().iter().any(|j| j.id == job.id) {
            bail!("cancelled");
        }
        let upload = Upload { path: item.path.clone(), size, folders: vec![item.kind.folder().into(), library::safe_name(&item.game)], name: remote_name(&item), progress: progress.clone() };

        let uploaded = thread::scope(|scope| {
            let sending = scope.spawn(|| send(job.service, &upload, &shared.vault, self.client()));
            let mut shown = 0.0;
            while !sending.is_finished() {
                thread::sleep(Duration::from_millis(250));
                let done = (progress.sent.load(Ordering::Relaxed) as f64 / size.max(1) as f64).min(1.0);
                if done != shown {
                    shown = done;
                    let mut jobs = self.jobs.lock();
                    if let Some(job) = jobs.iter_mut().find(|j| j.id == job.id) {
                        job.progress = done;
                    }
                    let _ = shared.app.emit("uploads", &*jobs);
                }
            }
            sending.join().unwrap_or_else(|_| Err(anyhow!("the upload crashed")))
        })?;
        if uploaded.size.is_some_and(|remote| remote != size) {
            bail!("the uploaded file is not complete");
        }

        shared.library.update(&item.id, |item| drop(item.uploads.insert(job.service, uploaded.url.clone())))?;
        let mut detail = format!("{} to {}", item.title, job.service.label());
        if job.delete {
            let editing = self.editing.lock().as_deref() == Some(item.id.as_str());
            if editing || uploaded.size.is_none() {
                log::info!("{} stays on this pc, {}", item.title, if editing { "it is open in the editor" } else { "the server did not confirm its size" });
                detail += ", kept on this pc";
            } else if let Err(e) = shared.library.remove(std::slice::from_ref(&item.id)) {
                log::warn!("{e:#}");
                detail += ", kept on this pc";
            }
        }
        shared.library_changed();
        shared.notify("uploaded", &detail, None);
        Ok(())
    }

    fn finish(&self, shared: &Shared, job: &Job, result: Result<()>) {
        *self.running.lock() = None;
        {
            let mut jobs = self.jobs.lock();
            let place = jobs.iter().position(|j| j.id == job.id);
            match (place, result) {
                (Some(place), Ok(())) => drop(jobs.remove(place)),
                (Some(place), Err(e)) => {
                    log::error!("upload of {} to {} failed: {e:#}", job.title, job.service.label());
                    let job = &mut jobs[place];
                    if is_temporary(&e) {
                        job.state = State::Waiting;
                        job.retry_at = Some(Instant::now() + RETRY);
                        job.error = Some("no connection, trying again soon".into());
                    } else {
                        job.state = State::Failed;
                        job.error = Some(e.to_string());
                    }
                }
                (None, _) => {}
            }
        }
        self.changed(shared);
    }
}

fn send(service: Service, file: &Upload, vault: &Vault, client: &Client) -> Result<Uploaded> {
    let saved = || vault.get(service.vault_name()).ok_or_else(|| anyhow!("{} is not connected", service.label()));
    match service {
        Service::Google => google::upload(oauth::Session::new(Login::Drive, vault, client), file),
        Service::Dropbox => dropbox::upload(oauth::Session::new(Login::Dropbox, vault, client), file),
        Service::Webdav => webdav::upload(&serde_json::from_str(&saved()?)?, client, file),
        Service::S3 => s3::upload(&serde_json::from_str(&saved()?)?, client, file),
    }
}

pub fn run(shared: Arc<Shared>) {
    let uploads = &shared.uploads;
    loop {
        if let Some(job) = uploads.next(&shared) {
            let result = uploads.work(&shared, &job);
            uploads.finish(&shared, &job, result);
            continue;
        }
        let idle = !uploads.jobs.lock().iter().any(|j| j.state == State::Waiting);
        let _ = if idle { uploads.woken.recv().map_err(drop) } else { uploads.woken.recv_timeout(Duration::from_secs(5)).map_err(drop) };
        while uploads.woken.try_recv().is_ok() {}
    }
}
