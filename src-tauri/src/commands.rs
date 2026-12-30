use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use base64::prelude::{Engine, BASE64_STANDARD};
use crossbeam_channel::{bounded, Sender};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_autostart::ManagerExt;

use crate::chat;
use crate::controller::{Event, Shared, Status};
use crate::devices::{self, AudioDevices, Display, Endpoint};
use crate::engine::audio::{Mixer, SourceSpec, TrackSpec, RATE};
use crate::engine::camera;
use crate::engine::clock::{self, SECOND};
use crate::engine::scene;
use crate::engine::sink::{peaks_path, stem_path};
use crate::fonts::{self, Font};
use crate::games;
use crate::hotkeys::{self, Action};
use crate::installed::{self, Installed};
use crate::library::{self, Item};
use crate::media::{self, Export, ExportState, Job};
use crate::platforms;
use crate::settings::{write_atomic, Audio, Category, General, Platform, Settings};
use crate::shortcuts::{self, Place, Shortcuts};
use crate::sounds::{self, Sound};
use crate::updates::{self, NewVersion, Updates};
use crate::uploads::{Account, Job as UploadJob, Service};
use crate::vault;

type Reply<T> = Result<T, String>;

const LISTEN_DELAY: i64 = SECOND / 5;

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub struct App {
    pub shared: Arc<Shared>,
    pub events: Sender<Event>,
    pub updates: Updates,
    exports: Mutex<HashMap<String, Job>>,
    levels: Mutex<Option<Arc<AtomicBool>>>,
}

impl App {
    pub fn new(shared: Arc<Shared>, events: Sender<Event>) -> Self {
        Self { shared, events, updates: Updates::default(), exports: Mutex::default(), levels: Mutex::default() }
    }

    pub fn is_exporting(&self) -> bool {
        !self.exports.lock().is_empty()
    }

    pub fn stop_levels(&self) {
        if let Some(stop) = self.levels.lock().take() {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

#[tauri::command]
pub fn get_status(app: State<App>) -> Status {
    app.shared.status.lock().clone()
}

#[tauri::command]
pub fn get_settings(app: State<App>) -> Settings {
    app.shared.settings.lock().clone()
}

#[tauri::command]
pub fn set_settings(handle: AppHandle, app: State<App>, mut settings: Settings) -> Reply<()> {
    settings.tidy();
    let moved = {
        let mut current = app.shared.settings.lock();
        // the chat window can move while the settings are open, and nothing else changes its place
        settings.chat.place = current.chat.place;
        if current.general.start_with_windows != settings.general.start_with_windows {
            let autostart = handle.autolaunch();
            if settings.general.start_with_windows { autostart.enable() } else { autostart.disable() }.map_err(text)?;
        }
        let moved = current.general.folder != settings.general.folder;
        *current = settings;
        current.save(&app.shared.settings_file).map_err(text)?;
        crate::bind_hotkeys(&current);
        let kept: Vec<_> = current.streaming.channels.iter().flat_map(|c| [vault::stream_key(&c.id), vault::chat_address(&c.id)]).collect();
        app.shared.vault.retain(|name| !(name.starts_with("stream:") || name.starts_with("chat:")) || kept.iter().any(|k| k == name)).map_err(text)?;
        moved
    };
    app.shared.uploads.wake();
    let _ = handle.emit_to("chat", "settings", app.shared.settings.lock().clone());
    if moved {
        crate::allow_folders(&handle, &app.shared);
        app.shared.sync_library();
    }
    let _ = app.events.send(Event::SettingsChanged);
    Ok(())
}

#[derive(Serialize)]
pub struct Entry {
    #[serde(flatten)]
    item: Item,
    thumb: PathBuf,
    strip: PathBuf,
}

#[tauri::command]
pub fn get_library(app: State<App>) -> Vec<Entry> {
    let library = &app.shared.library;
    library
        .all()
        .into_iter()
        .map(|item| {
            let cache = library.cache_dir(&item.id);
            Entry { thumb: media::thumb(&cache), strip: cache.join("strip.jpg"), item }
        })
        .collect()
}

#[derive(Deserialize)]
pub struct Change {
    title: Option<String>,
    favorite: Option<bool>,
    edit: Option<serde_json::Value>,
}

#[tauri::command]
pub fn update_item(app: State<App>, id: String, change: Change) -> Reply<()> {
    let renamed = change.title.is_some() || change.favorite.is_some();
    app.shared
        .library
        .update(&id, |item| {
            if let Some(title) = change.title.map(|t| t.trim().chars().take(120).collect::<String>()).filter(|t| !t.is_empty()) {
                item.title = title;
            }
            if let Some(favorite) = change.favorite {
                item.favorite = favorite;
            }
            if let Some(edit) = change.edit {
                item.edit = Some(edit).filter(|e| e.is_object());
            }
        })
        .map_err(text)?;
    if renamed {
        app.shared.library_changed();
    }
    Ok(())
}

#[tauri::command(async)]
pub fn delete_items(app: State<App>, ids: Vec<String>) -> Reply<()> {
    let result = app.shared.library.remove(&ids).map_err(text);
    app.shared.library_changed();
    result
}

#[derive(Serialize)]
pub struct EditorTrack {
    name: String,
    audio: Option<PathBuf>,
    peaks: PathBuf,
}

#[tauri::command(async)]
pub fn open_editor(app: State<App>, id: String) -> Reply<Vec<EditorTrack>> {
    let library = &app.shared.library;
    let item = library.get(&id).map_err(text)?;
    let cache = library.cache_dir(&id);
    app.shared.uploads.set_editing(Some(id));
    media::ensure_tracks(&item, &cache).map_err(text)?;
    let only = item.tracks.len() == 1;
    Ok(item
        .tracks
        .iter()
        .enumerate()
        .skip(if only { 0 } else { 1 })
        .map(|(i, name)| EditorTrack { name: name.clone(), audio: (!only).then(|| stem_path(&cache, i)), peaks: peaks_path(&cache, i) })
        .collect())
}

#[tauri::command]
pub fn close_editor(app: State<App>) {
    app.shared.uploads.set_editing(None);
}

#[tauri::command(async)]
pub fn import_image(app: State<App>, id: String, path: PathBuf) -> Reply<PathBuf> {
    let library = &app.shared.library;
    library.get(&id).map_err(text)?;
    media::import_image(&path, &library.cache_dir(&id)).map_err(text)
}

#[tauri::command]
pub fn export_video(handle: AppHandle, app: State<App>, export: Export) -> Reply<String> {
    let shared = app.shared.clone();
    let source = shared.library.get(&export.id).map_err(text)?;
    let id = library::new_id();
    let job = Job::default();
    app.exports.lock().insert(id.clone(), job.clone());
    let folder = shared.settings.lock().general.folder.clone();
    let title = if export.title.trim().is_empty() { source.title.clone() } else { export.title.trim().to_string() };
    let path = library::export_path(&folder, source.kind, &source.game, &title);
    shared.writing.lock().push(path.clone());

    let job_id = id.clone();
    let work = std::env::temp_dir().join(format!("sawthat-{id}"));
    thread::spawn(move || {
        let mut state = ExportState { job: id.clone(), title: title.clone(), progress: 0.0, done: false, error: None, item: None };
        let result = media::export(&source, &export, &path, &work, &job, |progress| {
            state.progress = progress;
            let _ = handle.emit("export", state.clone());
        })
        .and_then(|tracks| {
            let info = media::probe(&path)?;
            let cache = shared.library.cache_dir(&id);
            if let Err(e) = media::make_previews(&path, info.duration, &cache) {
                log::warn!("no preview: {e:#}");
            }
            let item = Item {
                id: id.clone(),
                kind: source.kind,
                size: fs::metadata(&path)?.len(),
                path: path.clone(),
                title,
                game: source.game.clone(),
                created: chrono::Local::now().timestamp_millis(),
                duration: info.duration,
                width: info.width,
                height: info.height,
                fps: info.fps,
                favorite: false,
                tracks,
                edit: None,
                uploads: Default::default(),
            };
            shared.library.add(item.clone());
            shared.uploads.add_automatic(&shared, &item, true);
            Ok(())
        });
        let _ = fs::remove_dir_all(&work);
        shared.writing.lock().retain(|p| *p != path);
        handle.state::<App>().exports.lock().remove(&id);
        state.done = true;
        match result {
            Ok(()) => {
                state.progress = 1.0;
                state.item = Some(id);
                shared.library_changed();
            }
            Err(e) => state.error = Some(text(e)),
        }
        let _ = handle.emit("export", state);
    });
    Ok(job_id)
}

#[tauri::command]
pub fn cancel_export(app: State<App>, job: String) {
    if let Some(job) = app.exports.lock().get(&job) {
        media::cancel(job);
    }
}

fn explorer(args: &[&std::ffi::OsStr]) -> Reply<()> {
    Command::new("explorer.exe").args(args).spawn().map(drop).map_err(text)
}

pub fn open_url(url: &str) -> anyhow::Result<()> {
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    anyhow::ensure!(url.starts_with("https://"), "only web pages can be opened");
    let opened = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(url), None, None, SW_SHOWNORMAL) };
    anyhow::ensure!(opened.0 as usize > 32, "the browser could not be opened");
    Ok(())
}

#[tauri::command]
pub fn reveal_item(app: State<App>, id: String) -> Reply<()> {
    let item = app.shared.library.get(&id).map_err(text)?;
    explorer(&["/select,".as_ref(), item.path.as_os_str()])
}

#[tauri::command]
pub fn open_folder(app: State<App>) -> Reply<()> {
    let folder = app.shared.settings.lock().general.folder.clone();
    fs::create_dir_all(&folder).map_err(text)?;
    explorer(&[folder.as_os_str()])
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Link {
    Github,
    Website,
    Privacy,
    YoutubeTerms,
}

#[tauri::command]
pub fn open_link(link: Link) -> Reply<()> {
    let url = match link {
        Link::Github => "https://github.com/n4532dev",
        Link::Website => "https://noahdev.top",
        Link::Privacy => "https://noahdev.top/privacy",
        Link::YoutubeTerms => "https://www.youtube.com/t/terms",
    };
    explorer(&[url.as_ref()])
}

#[tauri::command]
pub fn copy_items(app: State<App>, ids: Vec<String>) -> Reply<()> {
    let paths = ids.iter().filter_map(|id| app.shared.library.get(id).ok()).map(|i| i.path).collect::<Vec<_>>();
    copy_files(&paths).map_err(text)
}

fn copy_files(paths: &[PathBuf]) -> anyhow::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::{HANDLE, POINT};
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::CF_HDROP;
    use windows::Win32::UI::Shell::DROPFILES;

    let mut names: Vec<u16> = Vec::new();
    for path in paths {
        names.extend(path.as_os_str().encode_wide().chain([0]));
    }
    names.push(0);
    let header = DROPFILES { pFiles: size_of::<DROPFILES>() as u32, pt: POINT::default(), fNC: false.into(), fWide: true.into() };
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, size_of::<DROPFILES>() + names.len() * 2)?;
        let start = GlobalLock(memory) as *mut u8;
        (start as *mut DROPFILES).write_unaligned(header);
        std::ptr::copy_nonoverlapping(names.as_ptr() as *const u8, start.add(size_of::<DROPFILES>()), names.len() * 2);
        let _ = GlobalUnlock(memory);
        OpenClipboard(None)?;
        let set = EmptyClipboard().and_then(|_| SetClipboardData(CF_HDROP.0 as u32, Some(HANDLE(memory.0))));
        let _ = CloseClipboard();
        set?;
    }
    Ok(())
}

#[tauri::command(async)]
pub fn list_devices() -> Reply<AudioDevices> {
    with_com(|| devices::audio_devices().map_err(text))
}

fn with_com<T>(work: impl FnOnce() -> T) -> T {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
    unsafe {
        let entered = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let result = work();
        if entered {
            CoUninitialize();
        }
        result
    }
}

#[tauri::command(async)]
pub fn list_fonts() -> Reply<Vec<Font>> {
    fonts::installed().map_err(text)
}

#[tauri::command(async)]
pub fn list_displays() -> Vec<Display> {
    devices::displays()
}

#[tauri::command(async)]
pub fn list_games() -> Vec<Installed> {
    installed::scan()
}

#[tauri::command(async)]
pub fn list_open_apps(app: State<App>) -> Vec<Endpoint> {
    let rules = app.shared.settings.lock().games.clone();
    let mut apps: Vec<Endpoint> = Vec::new();
    for window in devices::open_windows() {
        if window.title.is_empty() || window.size.0 < 300 || window.size.1 < 200 {
            continue;
        }
        let Some(path) = devices::process_path(window.pid) else { continue };
        let exe = devices::exe_name(&path);
        let path = path.to_lowercase();
        let system = Path::new(&path).starts_with("c:\\windows");
        if system || exe == "sawthat.exe" || apps.iter().any(|a| a.id == exe) || games::is_blacklisted(&rules, &path, &exe) {
            continue;
        }
        apps.push(Endpoint { name: window.title, id: exe });
    }
    apps
}

#[tauri::command(async)]
pub fn get_shortcuts(handle: AppHandle) -> Shortcuts {
    shortcuts::existing(&handle)
}

#[tauri::command(async)]
pub fn set_shortcut(handle: AppHandle, place: Place, on: bool) -> Reply<()> {
    with_com(|| shortcuts::set(&handle, place, on).map_err(text))
}

#[tauri::command]
pub async fn check_update(handle: AppHandle) -> Reply<Option<NewVersion>> {
    updates::check(&handle).await.map_err(text)
}

#[tauri::command]
pub fn postpone_update(handle: AppHandle) {
    updates::postpone(&handle);
}

#[tauri::command]
pub async fn install_update(handle: AppHandle) -> Reply<()> {
    updates::install(&handle).await.map_err(text)
}

#[tauri::command]
pub fn start_levels(handle: AppHandle, app: State<App>, audio: Audio) {
    app.stop_levels();
    let stop = Arc::new(AtomicBool::new(false));
    *app.levels.lock() = Some(stop.clone());
    let game = app.shared.game.lock().as_ref().map(|g| g.pid);
    thread::spawn(move || {
        let start = clock::now();
        let mixer = Mixer::new(&audio.tracks, game, start);
        let mut discard = vec![0.0; RATE as usize / 50];
        let mut position = 0;
        while !stop.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(50));
            let ready = (clock::now() - start - LISTEN_DELAY) * RATE / SECOND;
            while position < ready {
                for track in 0..audio.tracks.len() {
                    mixer.mix_track(track, position, &mut discard);
                }
                position += discard.len() as i64 / 2;
            }
            let _ = handle.emit("levels", mixer.take_levels());
        }
    });
}

#[tauri::command(async)]
pub fn record_sample(app: State<App>, source: SourceSpec) -> Response {
    const SETTLE: usize = RATE as usize * 2;
    const LENGTH: usize = RATE as usize * 10;
    let game = app.shared.game.lock().as_ref().map(|g| g.pid);
    let track = TrackSpec { name: String::new(), volume: 1.0, sources: vec![source] };
    let start = clock::now();
    let mixer = Mixer::new(&[track], game, start);
    let mut block = vec![0.0; RATE as usize / 50];
    let mut samples: Vec<f32> = Vec::with_capacity(SETTLE + LENGTH);
    while samples.len() < SETTLE + LENGTH {
        let position = samples.len() as i64 / 2;
        if (clock::now() - start - LISTEN_DELAY) * RATE / SECOND < position {
            thread::sleep(Duration::from_millis(10));
            continue;
        }
        mixer.mix_track(0, position, &mut block);
        samples.extend(&block);
    }
    Response::new(samples[SETTLE..].iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>())
}

#[tauri::command]
pub fn stop_levels(app: State<App>) {
    app.stop_levels();
}

#[tauri::command(async)]
pub fn learn_hotkey() -> Option<String> {
    let (tx, rx) = bounded(1);
    hotkeys::learn(Some(tx));
    rx.recv_timeout(Duration::from_secs(20)).ok()
}

#[tauri::command(async)]
pub fn import_sound(app: State<App>, sound: Sound, path: PathBuf) -> Reply<()> {
    sounds::import(sound, &path, &app.shared.data_dir).map_err(text)
}

#[tauri::command(async)]
pub fn play_sound(app: State<App>, sound: Sound, general: General) {
    sounds::play(sound, &general, &app.shared.data_dir);
}

#[tauri::command]
pub fn toggle_recording(app: State<App>) {
    let _ = app.events.send(Event::Action(Action::StartStopRecording));
}

#[tauri::command]
pub fn toggle_stream(app: State<App>) {
    let _ = app.events.send(Event::Action(Action::StartStopStream));
}

#[tauri::command]
pub fn list_stream_keys(app: State<App>) -> Vec<String> {
    let channels = app.shared.settings.lock().streaming.channels.clone();
    channels.into_iter().map(|c| c.id).filter(|id| app.shared.vault.has(&vault::stream_key(id))).collect()
}

#[tauri::command]
pub fn set_stream_key(app: State<App>, id: String, key: String) -> Reply<()> {
    let name = vault::stream_key(&id);
    let key = key.trim();
    if key.is_empty() { app.shared.vault.remove(&name) } else { app.shared.vault.set(&name, key) }.map_err(text)
}

#[tauri::command]
pub fn open_stream_page(platform: Platform) -> Reply<()> {
    let url = match platform {
        Platform::Twitch => "https://dashboard.twitch.tv/settings/stream",
        Platform::Youtube => "https://www.youtube.com/live_dashboard",
        Platform::Kick => "https://dashboard.kick.com/channel/stream",
        Platform::Tiktok => "https://livecenter.tiktok.com/producer",
        Platform::Facebook => "https://www.facebook.com/live/producer",
        Platform::Instagram => "https://www.instagram.com",
        Platform::X => "https://studio.x.com",
        Platform::Rumble => "https://studio.rumble.com",
        Platform::Custom => return Err("a custom server has no page".into()),
    };
    open_url(url).map_err(text)
}

#[tauri::command]
pub fn list_logins(app: State<App>) -> Vec<platforms::State> {
    app.shared.platforms.states()
}

#[tauri::command]
pub async fn connect_platform(handle: AppHandle, platform: Platform) -> Reply<()> {
    let shared = handle.state::<App>().shared.clone();
    tauri::async_runtime::spawn_blocking(move || shared.platforms.connect(platform))
        .await
        .map_err(text)?
        .inspect_err(|e| log::warn!("{platform:?} was not connected: {e:#}"))
        .map_err(text)
}

#[tauri::command]
pub fn cancel_platform(app: State<App>) {
    app.shared.platforms.cancel_connect();
}

#[tauri::command]
pub async fn disconnect_platform(handle: AppHandle, platform: Platform) -> Reply<()> {
    let shared = handle.state::<App>().shared.clone();
    tauri::async_runtime::spawn_blocking(move || shared.platforms.disconnect(platform)).await.map_err(text)?.map_err(text)
}

#[tauri::command]
pub async fn find_categories(handle: AppHandle, search: String) -> Reply<Vec<Category>> {
    let shared = handle.state::<App>().shared.clone();
    tauri::async_runtime::spawn_blocking(move || platforms::twitch::categories(&shared.platforms.twitch, search.trim())).await.map_err(text)?.map_err(text)
}

#[tauri::command]
pub fn set_chat_address(app: State<App>, id: String, address: String) -> Reply<()> {
    let (name, address) = (vault::chat_address(&id), address.trim());
    if address.is_empty() {
        return app.shared.vault.remove(&name).map_err(text);
    }
    chat::check_address(address).and_then(|_| app.shared.vault.set(&name, address)).map_err(text)
}

#[tauri::command]
pub fn list_chat_addresses(app: State<App>) -> Vec<String> {
    let channels = app.shared.settings.lock().streaming.channels.clone();
    channels.into_iter().map(|c| c.id).filter(|id| app.shared.vault.has(&vault::chat_address(id))).collect()
}

#[tauri::command(async)]
pub fn list_cameras() -> Reply<Vec<Endpoint>> {
    camera::list().map_err(text)
}

/// One picture of a webcam as raw rgba, with its width and height in front.
#[tauri::command(async)]
pub fn camera_picture(id: String) -> Reply<Response> {
    let mut picture = camera::snapshot(&id).map_err(text)?;
    picture.pixels.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
    let mut bytes = [picture.width.to_le_bytes(), picture.height.to_le_bytes()].concat();
    bytes.append(&mut picture.pixels);
    Ok(Response::new(bytes))
}

/// Keeps the finished picture of a text or an image, so nothing has to be drawn while streaming.
#[tauri::command(async)]
pub fn save_element(app: State<App>, picture: String) -> Reply<PathBuf> {
    let bytes = BASE64_STANDARD.decode(picture).map_err(text)?;
    scene::decode(&bytes).map_err(text)?;
    let path = app.shared.data_dir.join("scene").join(format!("{}.png", library::new_id()));
    write_atomic(&path, &bytes).map_err(text)?;
    Ok(path)
}

#[tauri::command(async)]
pub fn import_element(app: State<App>, path: PathBuf) -> Reply<PathBuf> {
    media::import_image(&path, &app.shared.data_dir.join("scene")).map_err(text)
}

/// Removes the pictures of elements that are not on any stream anymore.
pub fn tidy_scene(data_dir: &Path, settings: &Settings) {
    let dir = data_dir.join("scene");
    let scenes = &settings.streaming.scenes;
    let used: Vec<_> = scenes.all().flat_map(|e| [Some(e.picture.clone()), e.design["path"].as_str().map(PathBuf::from)]).flatten().collect();
    for folder in [dir.join("images"), dir] {
        for file in fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path()).filter(|f| f.is_file()) {
            if !used.contains(&file) {
                let _ = fs::remove_file(file);
            }
        }
    }
}

#[derive(Serialize)]
pub struct ChatState {
    messages: Vec<chat::Message>,
    sources: Vec<chat::Source>,
}

#[tauri::command]
pub fn get_chat(app: State<App>) -> ChatState {
    let chat = &app.shared.chat;
    ChatState { messages: chat.latest(usize::MAX).iter().map(|m| chat::Message::clone(m)).collect(), sources: chat.sources() }
}

#[tauri::command]
pub async fn send_chat(handle: AppHandle, message: String, channel: Option<String>) -> Reply<()> {
    let shared = handle.state::<App>().shared.clone();
    tauri::async_runtime::spawn_blocking(move || shared.chat.send(&message, channel.as_deref(), &shared.platforms)).await.map_err(text)?.map_err(text)
}

#[tauri::command(async)]
pub fn show_chat(handle: AppHandle, app: State<App>, overlay: bool) -> Reply<()> {
    {
        let mut settings = app.shared.settings.lock();
        settings.chat.overlay = overlay;
        settings.save(&app.shared.settings_file).map_err(text)?;
        let _ = handle.emit("settings", settings.clone());
    }
    crate::open_chat(&handle);
    crate::apply_chat_mode(&handle);
    Ok(())
}

#[tauri::command]
pub fn get_uploads(app: State<App>) -> Vec<UploadJob> {
    app.shared.uploads.jobs()
}

#[tauri::command]
pub fn list_accounts(app: State<App>) -> Vec<Account> {
    app.shared.uploads.accounts(&app.shared.vault)
}

#[tauri::command]
pub async fn connect_account(handle: AppHandle, service: Service, details: serde_json::Value) -> Reply<()> {
    let shared = handle.state::<App>().shared.clone();
    // the http client is a blocking one, which is not allowed on the threads that run commands
    tauri::async_runtime::spawn_blocking(move || shared.uploads.connect(service, details, &shared.vault))
        .await
        .map_err(text)?
        .inspect_err(|e| log::warn!("{} was not connected: {e:#}", service.label()))
        .map_err(text)
}

#[tauri::command]
pub fn cancel_connect(app: State<App>) {
    app.shared.uploads.cancel_connect();
}

#[tauri::command]
pub async fn disconnect_account(handle: AppHandle, service: Service) -> Reply<()> {
    let shared = handle.state::<App>().shared.clone();
    tauri::async_runtime::spawn_blocking(move || shared.uploads.disconnect(&shared, service)).await.map_err(text)?.map_err(text)
}

#[tauri::command]
pub fn upload_items(app: State<App>, ids: Vec<String>, service: Service, delete: bool) {
    let items: Vec<_> = ids.iter().filter_map(|id| app.shared.library.get(id).ok()).collect();
    app.shared.uploads.add(&app.shared, &items, service, false, delete);
}

#[tauri::command]
pub fn retry_upload(app: State<App>, job: String) {
    app.shared.uploads.retry(&app.shared, &job);
}

#[tauri::command]
pub fn cancel_upload(app: State<App>, job: String) {
    app.shared.uploads.cancel(&app.shared, &job);
}

#[tauri::command]
pub fn open_upload(app: State<App>, id: String, service: Service) -> Reply<()> {
    let item = app.shared.library.get(&id).map_err(text)?;
    let url = item.uploads.get(&service).ok_or("this video was not uploaded there")?;
    open_url(url).map_err(text)
}

#[tauri::command]
pub fn save_clip(app: State<App>) {
    let _ = app.events.send(Event::Action(Action::SaveClip));
}

#[tauri::command(async)]
pub fn open_main(handle: AppHandle) {
    crate::open_window(&handle);
}

#[tauri::command(async)]
pub fn close_main(handle: AppHandle, app: State<App>, end_stream: bool) {
    if end_stream {
        let _ = app.events.send(Event::EndStream);
    }
    if let Some(window) = handle.get_webview_window("main") {
        let _ = window.destroy();
    }
}

#[tauri::command(async)]
pub fn quit_app(handle: AppHandle) {
    crate::quit(&handle);
}
