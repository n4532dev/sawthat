use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::Duration;

use super::audio::{SourceKind, SourceSpec, TrackSpec};
use super::filters::Filters;
use super::session::{AudioSpec, Output, Session, VideoSpec};
use super::video::{target_size, Target};
use crate::devices;

struct Stderr;

impl log::Log for Stderr {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, record: &log::Record) {
        eprintln!("{} {}", record.level(), record.args());
    }
    fn flush(&self) {}
}

fn out_dir() -> PathBuf {
    let dir = std::env::var("SAWTHAT_TEST_DIR").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir().join("sawthat-test"));
    std::fs::create_dir_all(&dir).unwrap();
    super::av::init();
    if log::set_logger(&Stderr).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    dir
}

fn track(name: &str, kind: SourceKind, id: &str) -> TrackSpec {
    TrackSpec { name: name.into(), volume: 1.0, sources: vec![SourceSpec { kind, id: id.into(), name: name.into(), volume: 1.0, filters: Default::default() }] }
}

fn video(target: Target, width: u32, height: u32) -> VideoSpec {
    VideoSpec { target, width, height, fps: 60, codec: "h264".into(), use_gpu: true, bitrate: 20_000_000, cursor: true }
}

struct Player(Child);

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.0.kill();
    }
}

fn play(file: &str) -> (Player, isize, u32) {
    let child = Command::new("C:/ffmpeg/bin/ffplay.exe").args(["-v", "quiet", "-volume", "12", "-loop", "0", "-window_title", "sawthat sync test", file]).spawn().unwrap();
    let pid = child.id();
    let player = Player(child);
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(100));
        if let Some(w) = devices::open_windows().iter().find(|w| w.pid == pid && w.title == "sawthat sync test") {
            return (player, w.hwnd.0 as isize, pid);
        }
    }
    panic!("the player never opened");
}

#[test]
#[ignore]
fn records_a_window_with_app_audio_while_buffering_the_display() {
    let dir = out_dir();
    let mut filtered = track("by exe", SourceKind::App, "ffplay.exe");
    filtered.sources[0].filters = Filters { low_cut: true, gate: true, gate_level: -60.0, gain: 6.0, ..Default::default() };
    let (_player, hwnd, pid) = play(&std::env::var("SAWTHAT_SYNC_VIDEO").unwrap());
    std::thread::sleep(Duration::from_millis(800));

    let (w, h) = target_size(&Target::Window(hwnd)).unwrap();
    let record = Session::start(
        video(Target::Window(hwnd), w & !1, h & !1),
        AudioSpec {
            tracks: vec![track("game", SourceKind::Game, ""), filtered, track("nothing", SourceKind::App, "not-running.exe")],
            separate: true,
            game_pid: Some(pid),
        },
        Output::File { path: dir.join("window.mp4"), cache: dir.join("window") },
    )
    .unwrap();
    let buffer = Session::start(
        video(Target::Display(String::new()), 1280, 720),
        AudioSpec { tracks: vec![track("game", SourceKind::Game, ""), track("desktop", SourceKind::DefaultOutput, ""), track("mic", SourceKind::DefaultInput, "")], separate: true, game_pid: Some(pid) },
        Output::Buffer { seconds: 5.0, spill: Some(dir.join("spill")) },
    )
    .unwrap();

    std::thread::sleep(Duration::from_secs(9));
    let save = buffer.clip_saver();
    let clip = save(5.0, dir.join("clip.mp4"), dir.join("clip")).unwrap();
    println!("clip {:.2}s, dropped {}", clip.seconds, buffer.dropped());
    assert!((5.0..6.2).contains(&clip.seconds));
    std::thread::sleep(Duration::from_secs(1));

    println!("recording dropped {}", record.dropped());
    let length = record.seconds();
    let saved = record.stop().unwrap().unwrap();
    println!("recorded {:.2}s of {length:.2}s", saved.seconds);
    assert!((saved.seconds - length).abs() < 0.2);
    buffer.stop().unwrap();
    assert!(dir.join("spill").read_dir().unwrap().next().is_none());
}

#[test]
#[ignore]
fn every_encoder_and_codec_opens() {
    for (codec, gpu) in [("h264", true), ("hevc", true), ("av1", true), ("h264", false)] {
        let dir = out_dir();
        let name = format!("codec-{codec}-{gpu}");
        let mut spec = video(Target::Display(String::new()), 1920, 1080);
        spec.codec = codec.into();
        spec.use_gpu = gpu;
        let session = Session::start(
            spec,
            AudioSpec { tracks: vec![], separate: false, game_pid: None },
            Output::File { path: dir.join(format!("{name}.mp4")), cache: dir.join(&name) },
        )
        .unwrap();
        std::thread::sleep(Duration::from_secs(2));
        println!("{name}: dropped {}", session.dropped());
        session.stop().unwrap();
    }
}
