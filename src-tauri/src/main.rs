#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod controller;
mod devices;
mod engine;
mod fonts;
mod games;
mod hotkeys;
mod installed;
mod library;
mod media;
mod overlay;
mod settings;
mod shortcuts;
mod sounds;
mod updates;
mod uploads;
mod vault;

use std::fs;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::unbounded;
use parking_lot::Mutex;
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, PhysicalPosition, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use commands::App;
use controller::{Event, Shared, Status};
use hotkeys::Action;
use library::Library;
use settings::Settings;
use uploads::Uploads;
use vault::Vault;

pub fn open_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }
    let built = WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
        .title("sawthat")
        .inner_size(1280.0, 820.0)
        .min_inner_size(960.0, 620.0)
        .center()
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .disable_drag_drop_handler()
        .build();
    if let Err(e) = built {
        log::error!("the window could not open: {e}");
    }
}

fn open_tray_menu(app: &AppHandle, at: PhysicalPosition<f64>) {
    const SIZE: (f64, f64) = (180.0, 161.0);
    if let Some(open) = app.get_webview_window("tray") {
        let _ = open.destroy();
        return;
    }
    let scale = app.monitor_from_point(at.x, at.y).ok().flatten().map_or(1.0, |m| m.scale_factor());
    let (x, y) = (at.x / scale - SIZE.0, at.y / scale - SIZE.1 - 8.0);
    let built = WebviewWindowBuilder::new(app, "tray", WebviewUrl::App("index.html#tray".into()))
        .inner_size(SIZE.0, SIZE.1)
        .position(x.max(0.0), y.max(0.0))
        .decorations(false)
        .resizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .focused(true)
        .transparent(true)
        .shadow(false)
        .build();
    if let Err(e) = built {
        log::error!("the tray menu could not open: {e}");
    }
}

pub fn stop_capture(app: &AppHandle) {
    let state = app.state::<App>();
    let (done, finished) = unbounded();
    if state.events.send(Event::Quit(done)).is_ok() {
        let _ = finished.recv();
    }
    let stopped = Instant::now();
    while state.shared.status.lock().saving > 0 && stopped.elapsed() < Duration::from_secs(10) {
        thread::sleep(Duration::from_millis(50));
    }
}

pub fn quit(app: &AppHandle) {
    stop_capture(app);
    app.exit(0);
}

pub fn allow_folders(app: &AppHandle, shared: &Shared) {
    let scope = app.asset_protocol_scope();
    let _ = scope.allow_directory(&shared.settings.lock().general.folder, true);
    let _ = scope.allow_directory(shared.data_dir.join("cache"), true);
}

pub fn bind_hotkeys(settings: &Settings) {
    hotkeys::bind(&[
        (&settings.recording.toggle_key, Action::ToggleRecording),
        (&settings.recording.start_key, Action::StartStopRecording),
        (&settings.clipping.toggle_key, Action::ToggleClipping),
        (&settings.clipping.save_key, Action::SaveClip),
        (&settings.streaming.start_key, Action::StartStopStream),
    ]);
}

fn setup(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    engine::av::init();
    let data_dir = match std::env::var_os("SAWTHAT_DATA").filter(|_| cfg!(debug_assertions)) {
        Some(dir) => dir.into(),
        None => app.path().app_local_data_dir()?,
    };
    fs::create_dir_all(data_dir.join("cache"))?;
    let _ = fs::remove_dir_all(data_dir.join("buffer"));
    let settings_file = data_dir.join("settings.json");
    let settings = Settings::load(&settings_file, &app.path().video_dir()?);
    bind_hotkeys(&settings);

    let shared = Arc::new(Shared {
        app: app.clone(),
        library: Library::load(data_dir.join("library.json"), data_dir.join("cache")),
        settings: Mutex::new(settings),
        settings_file,
        vault: Vault::open(data_dir.join("accounts.dat")),
        uploads: Uploads::load(data_dir.join("uploads.json")),
        data_dir,
        status: Mutex::new(Status::default()),
        writing: Mutex::new(Vec::new()),
        game: Mutex::new(None),
    });
    allow_folders(app, &shared);

    let (events, incoming) = unbounded();
    let (actions, pressed) = unbounded();
    hotkeys::start(actions);
    overlay::start();
    {
        let events = events.clone();
        thread::spawn(move || pressed.iter().for_each(|action| drop(events.send(Event::Action(action)))));
    }
    {
        let shared = shared.clone();
        thread::Builder::new().name("controller".into()).spawn(move || controller::run(shared, incoming))?;
    }
    {
        let shared = shared.clone();
        thread::Builder::new().name("uploads".into()).spawn(move || uploads::run(shared))?;
    }
    shared.sync_library();
    app.manage(App::new(shared, events));

    TrayIconBuilder::with_id("tray")
        .icon(app.default_window_icon().unwrap().clone())
        .tooltip("sawthat")
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button, button_state: MouseButtonState::Up, position, .. } = event {
                match button {
                    MouseButton::Left => open_window(tray.app_handle()),
                    MouseButton::Right => open_tray_menu(tray.app_handle(), position),
                    MouseButton::Middle => {}
                }
            }
        })
        .build(app)?;

    let hidden = std::env::args().any(|a| a == "--hidden") && app.state::<App>().shared.settings.lock().general.start_hidden;
    if !hidden {
        open_window(app);
    }
    Ok(())
}

fn main() {
    let log = tauri_plugin_log::Builder::new()
        .level(log::LevelFilter::Info)
        .max_file_size(2_000_000)
        .rotation_strategy(tauri_plugin_log::RotationStrategy::KeepOne)
        .build();
    let mut builder = tauri::Builder::default();
    if !cfg!(debug_assertions) {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| open_window(app)));
    }
    builder
        .plugin(log)
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--hidden"])))
        .setup(|app| setup(app.handle()))
        .invoke_handler(tauri::generate_handler![
            commands::get_status,
            commands::get_settings,
            commands::set_settings,
            commands::get_library,
            commands::update_item,
            commands::delete_items,
            commands::open_editor,
            commands::close_editor,
            commands::import_image,
            commands::export_video,
            commands::cancel_export,
            commands::reveal_item,
            commands::copy_items,
            commands::open_folder,
            commands::open_link,
            commands::list_devices,
            commands::list_displays,
            commands::list_open_apps,
            commands::start_levels,
            commands::stop_levels,
            commands::record_sample,
            commands::learn_hotkey,
            commands::import_sound,
            commands::play_sound,
            commands::list_fonts,
            commands::list_games,
            commands::get_shortcuts,
            commands::set_shortcut,
            commands::check_update,
            commands::postpone_update,
            commands::install_update,
            commands::toggle_recording,
            commands::save_clip,
            commands::toggle_stream,
            commands::list_stream_keys,
            commands::set_stream_key,
            commands::open_stream_page,
            commands::get_uploads,
            commands::list_accounts,
            commands::connect_account,
            commands::cancel_connect,
            commands::disconnect_account,
            commands::upload_items,
            commands::retry_upload,
            commands::cancel_upload,
            commands::open_upload,
            commands::open_main,
            commands::quit_app,
        ])
        .on_window_event(|window, event| {
            if let (WindowEvent::Focused(false), "tray") = (event, window.label()) {
                let _ = window.destroy();
            }
            if let (WindowEvent::Destroyed, "main") = (event, window.label()) {
                let app = window.app_handle();
                let state = app.state::<App>();
                state.stop_levels();
                state.shared.uploads.set_editing(None);
                hotkeys::learn(None);
                if !state.shared.settings.lock().general.close_to_tray {
                    let app = app.clone();
                    thread::spawn(move || quit(&app));
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("sawthat could not start")
        .run(|_, event| {
            if let RunEvent::ExitRequested { code: None, api, .. } = event {
                api.prevent_exit();
            }
        });
}
