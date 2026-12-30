use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use parking_lot::Mutex;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::chat::Chat;
use crate::devices;
use crate::engine::live::{Health, Phase};
use crate::engine::scene::Scene;
use crate::engine::session::{AudioSpec, Output, Session, VideoSpec};
use crate::engine::video::{target_size, Target};
use crate::games::{Detector, Game};
use crate::hotkeys::Action;
use crate::library::{self, Item, Kind, Library};
use crate::media;
use crate::overlay;
use crate::platforms::{self, youtube, Platforms, Ready};
use crate::settings::{Area, Audio, AutoStart, Capture, Element, ElementKind, Info, Keep, Picture, Place, Scenes, Settings, Streaming};
use crate::sounds::{self, Sound};
use crate::uploads::Uploads;
use crate::vault::Vault;

const DESKTOP: &str = "desktop";
const SHORTEST: f64 = 3.0;

pub enum Event {
    Action(Action),
    SettingsChanged,
    EndStream,
    Prepared { ticket: u64, ready: Vec<Ready>, failed: Vec<String> },
    Quit(Sender<()>),
}

#[derive(Clone, PartialEq, Serialize)]
pub struct Outlet {
    id: String,
    name: String,
    #[serde(flatten)]
    health: Health,
}

#[derive(Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub game: Option<String>,
    pub game_exe: Option<String>,
    pub recording: bool,
    pub recording_since: i64,
    pub recording_enabled: bool,
    pub clipping: bool,
    pub clipping_enabled: bool,
    pub clip_length: u32,
    pub streaming: bool,
    pub streaming_since: i64,
    pub outlets: Vec<Outlet>,
    pub saving: u32,
    pub error: Option<String>,
}

pub struct Shared {
    pub app: AppHandle,
    pub settings: Mutex<Settings>,
    pub settings_file: PathBuf,
    pub data_dir: PathBuf,
    pub library: Library,
    pub status: Mutex<Status>,
    pub writing: Mutex<Vec<PathBuf>>,
    pub game: Mutex<Option<Game>>,
    pub vault: Arc<Vault>,
    pub uploads: Uploads,
    pub platforms: Arc<Platforms>,
    pub chat: Arc<Chat>,
    pub chat_place: Mutex<Option<Place>>,
}

impl Shared {
    pub fn library_changed(&self) {
        let _ = self.app.emit("library", ());
    }

    pub fn sync_library(self: &Arc<Self>) {
        let shared = self.clone();
        thread::spawn(move || {
            let folder = shared.settings.lock().general.folder.clone();
            let busy = shared.writing.lock().clone();
            shared.library.sync(&folder, &busy, || shared.library_changed());
        });
    }

    pub fn notify(&self, title: &str, detail: &str, sound: Option<Sound>) {
        let general = self.settings.lock().general.clone();
        if general.notifications {
            overlay::show(title, detail);
        }
        if let (true, Some(sound)) = (general.sounds, sound) {
            sounds::play(sound, &general, &self.data_dir);
        }
    }
}

struct Active {
    session: Session,
    game: Option<Game>,
    capture: Capture,
    audio: Audio,
    length: u32,
    on_disk: bool,
    path: PathBuf,
    id: String,
    started: i64,
    source: (u32, u32),
}

/// One encode, shared by all channels that want the same picture.
struct Outgoing {
    session: Session,
    picture: Picture,
}

struct Broadcast {
    outgoing: Vec<Outgoing>,
    ready: Vec<Ready>,
    phases: Vec<Phase>,
    scene: Scene,
    scenes: Scenes,
    infos: Vec<Info>,
    capture: Capture,
    audio: Audio,
    target: Target,
    game: Option<Game>,
    started: i64,
}

impl Broadcast {
    fn arrange(&mut self, scenes: Scenes, shared: &Shared) {
        let streams: Vec<_> = self.outgoing.iter().map(|o| (scene_of(&scenes, &o.picture), o.picture.size())).collect();
        let layers = self.scene.arrange(&streams, &shared.chat, &shared.platforms.client);
        for (outgoing, layers) in self.outgoing.iter().zip(layers) {
            outgoing.session.decorate(layers);
        }
        self.scenes = scenes;
    }

    fn shows_chat(&self) -> bool {
        self.outgoing.iter().flat_map(|o| scene_of(&self.scenes, &o.picture)).any(|e| e.kind == ElementKind::Chat && !e.hidden)
    }

    fn youtube(&self) -> Vec<youtube::Broadcast> {
        self.ready.iter().filter_map(|r| r.broadcast.clone()).collect()
    }
}

fn scene_of<'a>(scenes: &'a Scenes, picture: &Picture) -> &'a [Element] {
    if picture.tall { &scenes.tall } else { &scenes.wide }
}

fn infos(streaming: &Streaming) -> Vec<Info> {
    streaming.channels.iter().filter(|c| c.enabled && c.login).map(|c| streaming.info(c).clone()).collect()
}

struct Feature {
    kind: Kind,
    active: Option<Active>,
    forced: Option<bool>,
    retry_at: Instant,
}

impl Feature {
    fn new(kind: Kind) -> Self {
        Self { kind, active: None, forced: None, retry_at: Instant::now() }
    }

    fn active_game(&self) -> Option<Option<&str>> {
        self.active.as_ref().map(|a| a.game.as_ref().map(|g| g.exe.as_str()))
    }
}

struct Controller {
    shared: Arc<Shared>,
    detector: Detector,
    game: Option<Game>,
    launched: bool,
    scanned: bool,
    stable_since: Instant,
    recording: Feature,
    clipping: Feature,
    broadcast: Option<Broadcast>,
    preparing: Option<u64>,
    tickets: u64,
    events: Sender<Event>,
    changed_at: Option<Instant>,
}

pub fn run(shared: Arc<Shared>, sender: Sender<Event>, events: Receiver<Event>) {
    let now = Instant::now();
    let mut c = Controller {
        shared,
        detector: Detector::new(),
        game: None,
        launched: false,
        scanned: false,
        stable_since: now,
        recording: Feature::new(Kind::Recording),
        clipping: Feature::new(Kind::Clip),
        broadcast: None,
        preparing: None,
        tickets: 0,
        events: sender,
        changed_at: None,
    };
    loop {
        match events.recv_timeout(Duration::from_millis(700)) {
            Ok(Event::Action(action)) => c.act(action),
            Ok(Event::SettingsChanged) => c.changed_at = Some(Instant::now()),
            Ok(Event::EndStream) => c.stop_stream(false),
            Ok(Event::Prepared { ticket, ready, failed }) => c.go_live(ticket, ready, failed),
            Ok(Event::Quit(done)) => {
                c.stop_stream(true);
                c.stop(Kind::Recording, true);
                c.stop(Kind::Clip, true);
                let _ = done.send(());
                return;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        c.follow_game();
        c.update();
        c.follow_stream();
        c.follow_chat();
        c.publish();
    }
}

impl Controller {
    fn act(&mut self, action: Action) {
        match action {
            Action::ToggleRecording => {
                let on = self.edit_settings(|s| {
                    s.recording.enabled = !s.recording.enabled;
                    s.recording.enabled
                });
                self.recording.forced = None;
                self.shared.notify(if on { "recording on" } else { "recording off" }, "", Some(if on { Sound::On } else { Sound::Off }));
            }
            Action::ToggleClipping => {
                let on = self.edit_settings(|s| {
                    s.clipping.enabled = !s.clipping.enabled;
                    s.clipping.enabled
                });
                self.shared.notify(if on { "clipping on" } else { "clipping off" }, "", Some(if on { Sound::On } else { Sound::Off }));
            }
            Action::StartStopRecording => self.start_or_stop_recording(),
            Action::SaveClip => self.save_clip(),
            Action::StartStopStream => self.start_or_stop_stream(),
            Action::ToggleChatOverlay => {
                let app = &self.shared.app;
                let open = app.get_webview_window("chat").is_some();
                self.edit_settings(|s| s.chat.overlay = !(open && s.chat.overlay));
                if open { crate::apply_chat_mode(app) } else { crate::open_chat(app) }
            }
        }
    }

    fn start_or_stop_stream(&mut self) {
        if self.broadcast.is_some() || self.preparing.is_some() {
            self.stop_stream(false);
            self.shared.notify("stream ended", "", Some(Sound::Off));
            return;
        }
        let streaming = self.shared.settings.lock().streaming.clone();
        if !streaming.channels.iter().any(|c| c.enabled) {
            self.report_stream_error("turn on a platform in settings first");
            return;
        }
        self.shared.status.lock().error = None;
        self.tickets += 1;
        let ticket = self.tickets;
        self.preparing = Some(ticket);
        let (shared, events, game) = (self.shared.clone(), self.events.clone(), self.game.as_ref().map(|g| g.name.clone()));
        thread::spawn(move || {
            let (ready, failed) = shared.platforms.prepare_all(&shared.vault, &streaming, game.as_deref());
            let _ = events.send(Event::Prepared { ticket, ready, failed });
        });
    }

    fn report_stream_error(&self, reason: &str) {
        log::error!("could not go live: {reason}");
        self.shared.notify("could not go live", reason, None);
        self.shared.status.lock().error = Some(format!("could not go live: {reason}"));
    }

    fn go_live(&mut self, ticket: u64, ready: Vec<Ready>, failed: Vec<String>) {
        if self.preparing != Some(ticket) {
            end_broadcasts(&self.shared, ready.into_iter().filter_map(|r| r.broadcast).collect());
            return;
        }
        self.preparing = None;
        if ready.is_empty() {
            self.report_stream_error(&failed.join(", "));
            return;
        }
        let settings = self.shared.settings.lock().clone();
        match self.open_broadcast(ready, &settings.streaming, chrono::Local::now().timestamp_millis()) {
            Ok(()) => {
                if !failed.is_empty() {
                    self.shared.notify("not live everywhere", &failed.join(", "), None);
                    self.shared.status.lock().error = Some(format!("not live on {}", failed.join(", ")));
                }
                if settings.chat.open_with_stream {
                    crate::open_chat(&self.shared.app);
                }
            }
            Err(e) => self.report_stream_error(&e.to_string()),
        }
    }

    fn open_broadcast(&mut self, ready: Vec<Ready>, streaming: &Streaming, started: i64) -> Result<()> {
        let capture = streaming.capture.clone();
        let game = self.game.as_ref();
        let (target, game_pid) = (live_target(&capture, game), game.map(|g| g.pid));
        let mut pictures: Vec<Picture> = Vec::new();
        for channel in &ready {
            if !pictures.contains(&channel.picture) {
                pictures.push(channel.picture.clone());
            }
        }
        let outgoing = pictures
            .into_iter()
            .map(|picture| {
                let (width, height) = picture.size();
                let video = VideoSpec {
                    target: target.clone(),
                    width,
                    height,
                    fps: picture.fps,
                    codec: capture.codec.clone(),
                    use_gpu: capture.use_gpu,
                    bitrate: picture.bitrate as i64 * 1_000_000,
                    cursor: capture.cursor,
                    fill: picture.tall,
                };
                let sound = AudioSpec { tracks: streaming.audio.tracks.clone(), separate: false, game_pid, only_game: capture.area == Area::Game };
                let destinations = ready.iter().filter(|r| r.picture == picture).map(|r| r.destination.clone()).collect();
                Ok(Outgoing { session: Session::start(video, sound, Output::Live(destinations))?, picture })
            })
            .collect::<Result<Vec<_>>>()?;
        let mut broadcast = Broadcast {
            outgoing,
            phases: vec![Phase::Connecting; ready.len()],
            ready,
            scene: Scene::default(),
            scenes: Scenes::default(),
            infos: infos(streaming),
            capture,
            audio: streaming.audio.clone(),
            target,
            game: self.game.clone(),
            started,
        };
        broadcast.arrange(streaming.scenes.clone(), &self.shared);
        self.broadcast = Some(broadcast);
        Ok(())
    }

    fn stop_stream(&mut self, quitting: bool) {
        self.preparing = None;
        let Some(broadcast) = self.broadcast.take() else { return };
        let shared = self.shared.clone();
        let worker = thread::spawn(move || {
            let running = broadcast.youtube();
            close_sessions(broadcast.outgoing);
            // youtube ends it by itself as well, so there is no need to wait for it when quitting
            if !quitting {
                end_broadcasts(&shared, running);
            }
        });
        if quitting {
            let _ = worker.join();
        }
    }

    /// Starts the encoders again without the platforms noticing more than a short gap.
    fn restart_broadcast(&mut self) {
        let Some(Broadcast { outgoing, ready, capture, audio, scenes, started, .. }) = self.broadcast.take() else { return };
        close_sessions(outgoing);
        let current = self.shared.settings.lock().streaming.clone();
        if let Err(e) = self.open_broadcast(ready, &Streaming { capture, audio, scenes, ..current }, started) {
            self.report_stream_error(&e.to_string());
        }
    }

    fn follow_stream(&mut self) {
        let Some(broadcast) = &mut self.broadcast else { return };
        if broadcast.outgoing.iter().any(|o| o.session.is_broken()) {
            self.restart_broadcast();
            return;
        }
        let streaming = self.shared.settings.lock().streaming.clone();
        if streaming.scenes != broadcast.scenes {
            broadcast.arrange(streaming.scenes.clone(), &self.shared);
        }

        let name = |game: &Option<Game>| game.as_ref().map(|g| g.name.clone());
        let (game, infos) = (name(&self.game), infos(&streaming));
        if infos != broadcast.infos {
            platforms::update_info(&self.shared, game, broadcast.youtube());
            broadcast.infos = infos;
        } else if game.is_some() && game != name(&broadcast.game) && infos.iter().any(|i| i.follow_game) {
            platforms::update_info(&self.shared, game, Vec::new());
        }

        let target = live_target(&broadcast.capture, self.game.as_ref());
        let pid = |game: &Option<Game>| game.as_ref().map(|g| g.pid);
        if target != broadcast.target || pid(&self.game) != pid(&broadcast.game) {
            for outgoing in &broadcast.outgoing {
                outgoing.session.retarget(target.clone(), pid(&self.game));
            }
            broadcast.target = target;
            broadcast.game = self.game.clone();
        }
        for (channel, before) in broadcast.ready.iter().zip(&mut broadcast.phases) {
            let (name, health) = (&channel.destination.name, channel.destination.health());
            if health.phase == *before {
                continue;
            }
            *before = health.phase;
            match health.phase {
                Phase::Live => self.shared.notify("live", name, Some(Sound::On)),
                Phase::Retrying => self.shared.notify(&format!("{name} is not live"), health.error.as_deref().unwrap_or_default(), None),
                Phase::Connecting => {}
            }
        }
    }

    fn follow_chat(&self) {
        let watched = self.shared.app.get_webview_window("chat").is_some() || self.broadcast.as_ref().is_some_and(Broadcast::shows_chat);
        let channels = if watched { self.shared.settings.lock().streaming.channels.clone() } else { Vec::new() };
        let running: Vec<_> = self.broadcast.iter().flat_map(Broadcast::youtube).filter(|b| !b.chat.is_empty()).map(|b| (b.channel, b.chat)).collect();
        self.shared.chat.follow(&channels, &running, &self.shared.vault, &self.shared.platforms);
    }

    fn start_or_stop_recording(&mut self) {
        let starting = self.recording.active.is_none();
        self.recording.forced = Some(starting);
        self.recording.retry_at = Instant::now();
        if starting {
            self.stable_since = Instant::now() - Duration::from_secs(60);
        }
    }

    fn edit_settings<T>(&self, change: impl FnOnce(&mut Settings) -> T) -> T {
        let mut settings = self.shared.settings.lock();
        let result = change(&mut settings);
        if let Err(e) = settings.save(&self.shared.settings_file) {
            log::error!("settings could not be saved: {e:#}");
        }
        let _ = self.shared.app.emit("settings", settings.clone());
        result
    }

    fn follow_game(&mut self) {
        let rules = self.shared.settings.lock().games.clone();
        let found = self.detector.detect(&rules);
        let same = matches!((&self.game, &found), (Some(a), Some(b)) if a.pid == b.pid) || (self.game.is_none() && found.is_none());
        if !same {
            self.launched = self.scanned;
            self.stable_since = Instant::now();
            self.recording.forced = self.recording.forced.filter(|on| *on);
            if let Some(game) = &found {
                log::info!("game found: {} ({})", game.name, game.exe);
                if !rules.contains_key(&game.key) {
                    self.edit_settings(|s| {
                        let mut rule = s.games.remove(&game.exe).unwrap_or_default();
                        rule.name = game.name.clone();
                        s.games.insert(game.key.clone(), rule);
                    });
                }
            }
        } else if self.game.as_ref().map(|g| (g.hwnd, g.size)) != found.as_ref().map(|g| (g.hwnd, g.size)) {
            self.stable_since = Instant::now();
        }
        self.scanned = true;
        self.game = found;
        *self.shared.game.lock() = self.game.clone();
    }

    fn wanted(&self, settings: &Settings, feature: &Feature) -> Option<Option<Game>> {
        let recording = feature.kind == Kind::Recording;
        let (enabled, auto) = if recording {
            (settings.recording.enabled, settings.recording.auto_start)
        } else {
            (settings.clipping.enabled, settings.clipping.auto_start)
        };
        match feature.forced {
            Some(false) => return None,
            Some(true) => {
                return match feature.active.as_ref().map(|a| a.game.clone()) {
                    Some(Some(game)) => (self.game.as_ref().is_some_and(|g| g.pid == game.pid)).then_some(Some(game)),
                    Some(None) => Some(None),
                    None => Some(self.game.clone()),
                };
            }
            None => {}
        }
        if !enabled {
            return None;
        }
        let game = self.game.clone();
        if let Some(rule) = game.as_ref().and_then(|g| settings.games.get(&g.key)) {
            if !(if recording { rule.record } else { rule.clip }) {
                return None;
            }
        }
        match auto {
            AutoStart::Off => None,
            AutoStart::GameLaunch => game.filter(|_| self.launched).map(Some),
            AutoStart::GameDetected => game.map(Some),
            AutoStart::SawthatLaunch => Some(game),
        }
    }

    fn update(&mut self) {
        let settings = self.shared.settings.lock().clone();
        let settled = self.changed_at.is_none_or(|at| at.elapsed() > Duration::from_millis(1500));
        if settled {
            self.changed_at = None;
        }
        for kind in [Kind::Recording, Kind::Clip] {
            let wanted = self.wanted(&settings, self.feature(kind));
            let feature = self.feature(kind);
            let running = feature.active_game();
            let matches = match (&wanted, running) {
                (None, None) => true,
                (Some(want), Some(have)) => want.as_ref().map(|g| g.exe.as_str()) == have,
                _ => false,
            };
            let restart = feature.active.as_ref().is_some_and(|a| {
                let reconfigured = kind == Kind::Clip
                    && settled
                    && (a.capture != settings.clipping.capture || a.audio != settings.clipping.audio || a.length != settings.clipping.length || a.on_disk != settings.clipping.on_disk);
                let grew = a.capture.height == 0
                    && a.capture.area == Area::Game
                    && self.game.as_ref().is_some_and(|g| {
                        a.game.as_ref().is_some_and(|b| b.pid == g.pid)
                            && g.size.0 as f32 > a.source.0 as f32 * 1.05
                            && self.stable_since.elapsed() > Duration::from_secs(2)
                    });
                let replaced = a.capture.area == Area::Game
                    && self.game.as_ref().is_some_and(|g| a.game.as_ref().is_some_and(|b| b.hwnd != g.hwnd && !devices::window_exists(b.hwnd)));
                a.session.is_broken() || reconfigured || grew || replaced
            });
            if matches && !restart {
                continue;
            }
            if running.is_some() {
                self.stop(kind, false);
                if wanted.is_none() {
                    let feature = self.feature_mut(kind);
                    feature.forced = feature.forced.filter(|on| !on);
                }
            }
            if let Some(game) = wanted {
                let ready = game.is_none() || self.stable_since.elapsed() > Duration::from_secs(3);
                if ready && Instant::now() >= self.feature(kind).retry_at {
                    self.start(kind, game, &settings);
                }
            }
        }
    }

    fn feature(&self, kind: Kind) -> &Feature {
        if kind == Kind::Recording { &self.recording } else { &self.clipping }
    }

    fn feature_mut(&mut self, kind: Kind) -> &mut Feature {
        if kind == Kind::Recording { &mut self.recording } else { &mut self.clipping }
    }

    fn start(&mut self, kind: Kind, game: Option<Game>, settings: &Settings) {
        let name = game.as_ref().map_or(DESKTOP, |g| g.name.as_str()).to_string();
        match self.try_start(kind, game, settings) {
            Ok(active) => {
                self.feature_mut(kind).active = Some(active);
                self.shared.status.lock().error = None;
                if kind == Kind::Recording {
                    self.shared.notify("recording", &name, Some(Sound::On));
                }
            }
            Err(e) => {
                log::error!("could not start {}: {e:#}", kind.folder());
                self.shared.status.lock().error = Some(format!("could not start {}: {e}", if kind == Kind::Clip { "clipping" } else { "recording" }));
                self.feature_mut(kind).retry_at = Instant::now() + Duration::from_secs(5);
            }
        }
    }

    fn try_start(&self, kind: Kind, game: Option<Game>, settings: &Settings) -> Result<Active> {
        let (capture, audio) = if kind == Kind::Recording {
            (settings.recording.capture.clone(), settings.recording.audio.clone())
        } else {
            (settings.clipping.capture.clone(), settings.clipping.audio.clone())
        };
        let target = match &game {
            Some(game) if capture.area == Area::Game => Target::Window(game.hwnd),
            _ => Target::Display(capture.display.clone()),
        };
        let source = target_size(&target)
            .or_else(|| target_size(&Target::Display(String::new())))
            .ok_or_else(|| anyhow!("there is nothing to capture"))?;
        let (width, height) = output_size(source, capture.height);
        let video = VideoSpec {
            target,
            width,
            height,
            fps: capture.fps,
            codec: capture.codec.clone(),
            use_gpu: capture.use_gpu,
            bitrate: capture.bitrate as i64 * 1_000_000,
            cursor: capture.cursor,
            fill: false,
        };
        let sound = AudioSpec { tracks: audio.tracks.clone(), separate: audio.separate, game_pid: game.as_ref().map(|g| g.pid), only_game: false };

        let id = library::new_id();
        let name = game.as_ref().map_or(DESKTOP, |g| g.name.as_str());
        let path = library::new_path(&settings.general.folder, kind, name, &stamped(name));
        let output = if kind == Kind::Recording {
            self.shared.writing.lock().push(path.clone());
            Output::File { path: path.clone(), cache: self.shared.library.cache_dir(&id) }
        } else {
            let spill = settings.clipping.on_disk.then(|| self.shared.data_dir.join("buffer").join(&id));
            Output::Buffer { seconds: settings.clipping.length as f64, spill }
        };
        let session = Session::start(video, sound, output).inspect_err(|_| self.shared.writing.lock().retain(|p| *p != path))?;
        Ok(Active {
            session,
            game,
            capture,
            audio,
            length: settings.clipping.length,
            on_disk: settings.clipping.on_disk,
            path,
            id,
            started: chrono::Local::now().timestamp_millis(),
            source,
        })
    }

    fn stop(&mut self, kind: Kind, wait: bool) {
        let Some(active) = self.feature_mut(kind).active.take() else { return };
        if kind == Kind::Clip {
            let spill = active.on_disk.then(|| self.shared.data_dir.join("buffer").join(&active.id));
            let worker = thread::spawn(move || {
                let _ = active.session.stop();
                if let Some(dir) = spill {
                    let _ = fs::remove_dir_all(dir);
                }
            });
            if wait {
                let _ = worker.join();
            }
            return;
        }
        let shared = self.shared.clone();
        shared.status.lock().saving += 1;
        let worker = thread::spawn(move || {
            let result = finish_recording(&shared, active);
            shared.status.lock().saving -= 1;
            match result {
                Ok(Some(item)) => {
                    shared.notify("recording saved", &format!("{} {}", item.game, clock_text(item.duration)), Some(Sound::Off));
                    shared.library_changed();
                    shared.uploads.add_automatic(&shared, &item, false);
                }
                Ok(None) => {}
                Err(e) => {
                    log::error!("recording was not saved: {e:#}");
                    shared.status.lock().error = Some(format!("recording was not saved: {e}"));
                    shared.notify("recording was not saved", &e.to_string(), None);
                }
            }
        });
        if wait {
            let _ = worker.join();
        }
    }

    fn save_clip(&mut self) {
        let settings = self.shared.settings.lock().clone();
        let Some(active) = &self.clipping.active else {
            let reason = if settings.clipping.enabled { "no game is open" } else { "clipping is off" };
            self.shared.notify("nothing to clip", reason, None);
            return;
        };
        let length = settings.clipping.length as f64;
        let ago = length.min(active.session.seconds());
        let game = active.game.as_ref().map_or(DESKTOP.to_string(), |g| g.name.clone());
        let mut item = Item {
            id: library::new_id(),
            kind: Kind::Clip,
            path: library::new_path(&settings.general.folder, Kind::Clip, &game, &stamped(&game)),
            title: game.clone(),
            game,
            created: chrono::Local::now().timestamp_millis() - (ago * 1000.0) as i64,
            duration: 0.0,
            width: active.session.width,
            height: active.session.height,
            fps: active.session.fps,
            size: 0,
            favorite: false,
            tracks: active.session.tracks.clone(),
            edit: None,
            uploads: Default::default(),
        };
        let save = active.session.clip_saver();
        let shared = self.shared.clone();
        shared.writing.lock().push(item.path.clone());
        shared.status.lock().saving += 1;
        thread::spawn(move || {
            let cache = shared.library.cache_dir(&item.id);
            let result = save(length, item.path.clone(), cache.clone()).and_then(|saved| {
                item.duration = saved.seconds;
                item.size = fs::metadata(&item.path)?.len();
                shared.notify("clip saved", &format!("{} {}", item.game, clock_text(item.duration)), Some(Sound::Saved));
                media::make_previews(&item.path, item.duration, &cache)
            });
            shared.writing.lock().retain(|p| *p != item.path);
            shared.status.lock().saving -= 1;
            if let Err(e) = &result {
                log::error!("clip: {e:#}");
            }
            if item.duration > 0.0 {
                shared.library.add(item.clone());
                shared.library_changed();
                shared.uploads.add_automatic(&shared, &item, false);
            } else if let Err(e) = result {
                shared.notify("clip was not saved", &e.to_string(), None);
            }
        });
    }

    fn publish(&self) {
        let settings = self.shared.settings.lock().clone();
        let mut status = self.shared.status.lock();
        let next = Status {
            game: self.game.as_ref().map(|g| g.name.clone()),
            game_exe: self.game.as_ref().map(|g| g.exe.clone()),
            recording: self.recording.active.is_some(),
            recording_since: self.recording.active.as_ref().map_or(0, |a| a.started),
            recording_enabled: settings.recording.enabled,
            clipping: self.clipping.active.is_some(),
            clipping_enabled: settings.clipping.enabled,
            clip_length: settings.clipping.length,
            streaming: self.broadcast.is_some() || self.preparing.is_some(),
            streaming_since: self.broadcast.as_ref().map_or(0, |b| b.started),
            outlets: self.broadcast.iter().flat_map(|b| &b.ready).map(|r| &r.destination).map(|d| Outlet { id: d.id.clone(), name: d.name.clone(), health: d.health() }).collect(),
            saving: status.saving,
            error: status.error.clone(),
        };
        *status = next.clone();
        drop(status);
        let _ = self.shared.app.emit("status", next);
    }
}

fn finish_recording(shared: &Shared, active: Active) -> Result<Option<Item>> {
    let Active { session, game, path, id, started, .. } = active;
    let cache = shared.library.cache_dir(&id);
    let (width, height, fps, tracks) = (session.width, session.height, session.fps, session.tracks.clone());
    let saved = session.stop();
    let done = || shared.writing.lock().retain(|p| *p != path);
    let seconds = match saved {
        Ok(Some(saved)) if saved.seconds >= SHORTEST => saved.seconds,
        result => {
            let _ = fs::remove_file(&path);
            let _ = fs::remove_dir_all(&cache);
            done();
            return result.map(|_| None);
        }
    };
    let keep = {
        let settings = shared.settings.lock();
        game.as_ref().and_then(|g| settings.games.get(&g.key)?.keep).unwrap_or(settings.recording.keep)
    };
    let duration = media::keep_half(&path, &cache, tracks.len(), seconds, keep).unwrap_or_else(|e| {
        log::error!("kept the full recording: {e:#}");
        seconds
    });
    if let Err(e) = media::make_previews(&path, duration, &cache) {
        log::warn!("no preview: {e:#}");
    }
    let name = game.map_or(DESKTOP.to_string(), |g| g.name);
    let offset = if keep == Keep::SecondHalf { ((seconds - duration) * 1000.0) as i64 } else { 0 };
    let item = Item {
        id,
        kind: Kind::Recording,
        size: fs::metadata(&path)?.len(),
        path: path.clone(),
        title: name.clone(),
        game: name,
        created: started + offset,
        duration,
        width,
        height,
        fps,
        favorite: false,
        tracks,
        edit: None,
        uploads: Default::default(),
    };
    shared.library.add(item.clone());
    done();
    Ok(Some(item))
}

fn close_sessions(outgoing: Vec<Outgoing>) {
    let closing: Vec<_> = outgoing.into_iter().map(|o| thread::spawn(move || o.session.stop())).collect();
    for session in closing {
        if let Ok(Err(e)) = session.join() {
            log::error!("the stream did not end cleanly: {e:#}");
        }
    }
}

fn end_broadcasts(shared: &Arc<Shared>, broadcasts: Vec<youtube::Broadcast>) {
    if broadcasts.is_empty() {
        return;
    }
    let shared = shared.clone();
    thread::spawn(move || {
        for broadcast in broadcasts {
            if let Err(e) = youtube::end(&shared.platforms.youtube, &broadcast) {
                log::info!("youtube ends the stream by itself: {e:#}");
            }
        }
    });
}

fn live_target(capture: &Capture, game: Option<&Game>) -> Target {
    match (capture.area, game) {
        (Area::Display, _) => Target::Display(capture.display.clone()),
        (Area::Game, Some(game)) => Target::Window(game.hwnd),
        (Area::Game, None) => Target::Nothing,
    }
}

fn output_size((w, h): (u32, u32), height: u32) -> (u32, u32) {
    let (w, h) = if height > 0 && height < h { ((w as f64 * height as f64 / h as f64).round() as u32, height) } else { (w, h) };
    ((w + 1) & !1, (h + 1) & !1)
}

fn stamped(name: &str) -> String {
    format!("{name} {}", chrono::Local::now().format("%Y-%m-%d %H-%M-%S"))
}

fn clock_text(seconds: f64) -> String {
    let s = seconds.round() as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}
