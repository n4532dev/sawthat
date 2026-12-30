use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::engine::audio::{SourceKind, SourceSpec, TrackSpec};
use crate::sounds::Sound;
use crate::uploads::Service;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AutoStart {
    Off,
    GameLaunch,
    GameDetected,
    SawthatLaunch,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Keep {
    Full,
    FirstHalf,
    SecondHalf,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Area {
    Game,
    Display,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Capture {
    pub area: Area,
    pub display: String,
    pub height: u32,
    pub fps: u32,
    pub codec: String,
    pub use_gpu: bool,
    pub bitrate: u32,
    pub cursor: bool,
}

impl Default for Capture {
    fn default() -> Self {
        Self { area: Area::Game, display: String::new(), height: 0, fps: 60, codec: "h264".into(), use_gpu: true, bitrate: 30, cursor: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Audio {
    pub separate: bool,
    pub tracks: Vec<TrackSpec>,
}

impl Default for Audio {
    fn default() -> Self {
        let source = |kind, id: &str, name: &str| SourceSpec { kind, id: id.into(), name: name.into(), volume: 1.0, filters: Default::default() };
        let track = |name: &str, source| TrackSpec { name: name.into(), volume: 1.0, sources: vec![source] };
        Self {
            separate: true,
            tracks: vec![
                track("game", source(SourceKind::Game, "", "")),
                track("chat", source(SourceKind::App, "discord.exe", "discord")),
                track("mic", source(SourceKind::DefaultInput, "", "")),
            ],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Recording {
    pub enabled: bool,
    pub auto_start: AutoStart,
    pub keep: Keep,
    pub capture: Capture,
    pub audio: Audio,
    pub toggle_key: String,
    pub start_key: String,
}

impl Default for Recording {
    fn default() -> Self {
        Self {
            enabled: false,
            auto_start: AutoStart::GameDetected,
            keep: Keep::Full,
            capture: Capture::default(),
            audio: Audio::default(),
            toggle_key: "ctrl+f9".into(),
            start_key: "f9".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Clipping {
    pub enabled: bool,
    pub auto_start: AutoStart,
    pub length: u32,
    pub on_disk: bool,
    pub capture: Capture,
    pub audio: Audio,
    pub toggle_key: String,
    pub save_key: String,
}

impl Default for Clipping {
    fn default() -> Self {
        Self {
            enabled: true,
            auto_start: AutoStart::GameDetected,
            length: 30,
            on_disk: false,
            capture: Capture::default(),
            audio: Audio::default(),
            toggle_key: "ctrl+f8".into(),
            save_key: "f8".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Platform {
    Twitch,
    Youtube,
    Kick,
    Tiktok,
    Facebook,
    Instagram,
    X,
    Rumble,
    Custom,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Channel {
    pub id: String,
    pub platform: Platform,
    pub name: String,
    pub server: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Streaming {
    pub channels: Vec<Channel>,
    pub tall: bool,
    pub capture: Capture,
    pub audio: Audio,
    pub start_key: String,
}

impl Default for Streaming {
    fn default() -> Self {
        Self {
            channels: Vec::new(),
            tall: false,
            capture: Capture { height: 1080, bitrate: 6, ..Default::default() },
            audio: Audio { separate: false, ..Default::default() },
            start_key: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Uploading {
    pub to: Option<Service>,
    pub clips: bool,
    pub recordings: bool,
    pub exports: bool,
    pub delete_after: bool,
    pub wait_for_game: bool,
}

impl Default for Uploading {
    fn default() -> Self {
        Self { to: None, clips: false, recordings: false, exports: false, delete_after: false, wait_for_game: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GameRule {
    pub name: String,
    pub record: bool,
    pub clip: bool,
    pub keep: Option<Keep>,
    pub added: bool,
    pub blacklisted: bool,
}

impl Default for GameRule {
    fn default() -> Self {
        Self { name: String::new(), record: true, clip: true, keep: None, added: false, blacklisted: false }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CustomSounds {
    pub saved: String,
    pub on: String,
    pub off: String,
}

impl CustomSounds {
    pub fn name(&self, sound: Sound) -> &str {
        match sound {
            Sound::Saved => &self.saved,
            Sound::On => &self.on,
            Sound::Off => &self.off,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct General {
    pub folder: PathBuf,
    pub start_with_windows: bool,
    pub start_hidden: bool,
    pub close_to_tray: bool,
    pub notifications: bool,
    pub sounds: bool,
    pub sound_volume: f32,
    pub custom_sounds: CustomSounds,
}

impl Default for General {
    fn default() -> Self {
        Self {
            folder: PathBuf::new(),
            start_with_windows: false,
            start_hidden: true,
            close_to_tray: true,
            notifications: true,
            sounds: true,
            sound_volume: 0.5,
            custom_sounds: CustomSounds::default(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub general: General,
    pub recording: Recording,
    pub clipping: Clipping,
    pub streaming: Streaming,
    pub uploading: Uploading,
    pub games: BTreeMap<String, GameRule>,
}

impl Settings {
    pub fn load(file: &Path, videos: &Path) -> Self {
        let mut settings: Self = match fs::read(file) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
                log::error!("settings could not be read, using defaults: {e}");
                let _ = fs::copy(file, file.with_extension("broken.json"));
                Self::default()
            }),
            Err(_) => Self::default(),
        };
        if settings.general.folder.as_os_str().is_empty() {
            settings.general.folder = videos.join("sawthat");
        }
        settings.tidy();
        settings
    }

    pub fn tidy(&mut self) {
        self.clipping.length = self.clipping.length.clamp(5, 1200);
        // clipping has no start key, so nothing could ever start it
        if self.clipping.auto_start == AutoStart::Off {
            self.clipping.auto_start = AutoStart::GameDetected;
        }
        self.general.sound_volume = self.general.sound_volume.clamp(0.0, 1.0);
        self.streaming.channels.truncate(10);
        self.streaming.audio.separate = false;
        let live = &mut self.streaming.capture;
        live.codec = "h264".into();
        live.height = if live.height == 0 { 1080 } else { live.height.clamp(360, 1440) };
        live.fps = live.fps.min(60);
        live.bitrate = live.bitrate.min(50);
        for (capture, audio) in [
            (&mut self.recording.capture, &mut self.recording.audio),
            (&mut self.clipping.capture, &mut self.clipping.audio),
            (&mut self.streaming.capture, &mut self.streaming.audio),
        ] {
            capture.fps = capture.fps.clamp(15, 240);
            capture.bitrate = capture.bitrate.clamp(2, 200);
            audio.tracks.truncate(8);
            for track in &mut audio.tracks {
                track.volume = track.volume.clamp(0.0, 2.0);
                for source in &mut track.sources {
                    source.volume = source.volume.clamp(0.0, 2.0);
                    source.filters.tidy();
                }
            }
        }
    }

    pub fn save(&self, file: &Path) -> Result<()> {
        write_atomic(file, &serde_json::to_vec_pretty(self)?)
    }
}

pub fn write_atomic(file: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    let temp = file.with_extension("tmp");
    fs::write(&temp, bytes)?;
    fs::rename(&temp, file)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipping_from_before_the_start_key_was_removed_still_starts() {
        let old = r#"{"recording":{"autoStart":"off"},"clipping":{"autoStart":"off","startKey":"alt+f8","saveKey":"num 8"}}"#;
        let mut settings: Settings = serde_json::from_str(old).unwrap();
        settings.tidy();
        assert_eq!(settings.clipping.auto_start, AutoStart::GameDetected);
        assert_eq!(settings.clipping.save_key, "num 8");
        assert_eq!(settings.recording.auto_start, AutoStart::Off);
    }
}
