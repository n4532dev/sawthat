use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::Arc;
use std::time::Duration;

use super::audio::{SourceKind, SourceSpec, TrackSpec};
use super::filters::Filters;
use super::live::{Destination, Phase};
use super::scene::Scene;
use super::session::{AudioSpec, Output, Session, VideoSpec};
use super::video::{target_size, Target};
use crate::chat::tests::message;
use crate::chat::Chat;
use crate::devices;
use crate::settings::{Element, ElementKind, Shape};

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
    VideoSpec { target, width, height, fps: 60, codec: "h264".into(), use_gpu: true, bitrate: 20_000_000, cursor: true, fill: false }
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
            only_game: false,
        },
        Output::File { path: dir.join("window.mp4"), cache: dir.join("window") },
    )
    .unwrap();
    let buffer = Session::start(
        video(Target::Display(String::new()), 1280, 720),
        AudioSpec { tracks: vec![track("game", SourceKind::Game, ""), track("desktop", SourceKind::DefaultOutput, ""), track("mic", SourceKind::DefaultInput, "")], separate: true, game_pid: Some(pid), only_game: false },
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
            AudioSpec { tracks: vec![], separate: false, game_pid: None, only_game: false },
            Output::File { path: dir.join(format!("{name}.mp4")), cache: dir.join(&name) },
        )
        .unwrap();
        std::thread::sleep(Duration::from_secs(2));
        println!("{name}: dropped {}", session.dropped());
        session.stop().unwrap();
    }
}

fn listen(port: u16, out: &std::path::Path, seconds: &str) -> Player {
    let ffmpeg = concat!(env!("CARGO_MANIFEST_DIR"), "/vendor/ffmpeg/bin/ffmpeg.exe");
    let address = format!("rtmp://127.0.0.1:{port}/live/key?a=1");
    Player(Command::new(ffmpeg).args(["-v", "error", "-y", "-listen", "1", "-i", &address, "-t", seconds, "-c", "copy"]).arg(out).spawn().unwrap())
}

#[test]
#[ignore]
fn streams_to_two_places_and_reconnects() {
    let dir = out_dir();
    let place = |id: &str, port: u16| Arc::new(Destination::new(id, id, &format!("rtmp://127.0.0.1:{port}/live"), "key?a=1").unwrap());
    let (steady, shaky) = (place("steady", 19351), place("shaky", 19352));
    let mut first = listen(19351, &dir.join("steady.flv"), "60");
    std::thread::sleep(Duration::from_millis(700));

    let mut spec = video(Target::Nothing, 720, 1280);
    spec.bitrate = 6_000_000;
    spec.fill = true;
    let session = Session::start(
        spec,
        AudioSpec { tracks: vec![track("game", SourceKind::Game, "")], separate: true, game_pid: None, only_game: false },
        Output::Live(vec![steady.clone(), shaky.clone()]),
    )
    .unwrap();
    assert_eq!(session.tracks.len(), 1);
    std::thread::sleep(Duration::from_secs(5));
    assert_eq!(steady.health().phase, Phase::Live);
    assert_ne!(shaky.health().phase, Phase::Live);

    session.retarget(Target::Display(String::new()), None);
    let mut second = listen(19352, &dir.join("shaky.flv"), "60");
    std::thread::sleep(Duration::from_secs(20));
    println!("steady {:?}, shaky {:?}", steady.health(), shaky.health());
    assert_eq!(steady.health().phase, Phase::Live);
    assert_eq!(shaky.health().phase, Phase::Live);
    assert_eq!(session.dropped(), 0);

    session.stop().unwrap();
    first.0.wait().unwrap();
    second.0.wait().unwrap();
}

#[test]
#[ignore]
fn a_stream_outlives_its_game() {
    let dir = out_dir();
    let place = Arc::new(Destination::new("a", "a", "rtmp://127.0.0.1:19353/live", "key?a=1").unwrap());
    let mut listener = listen(19353, &dir.join("game.flv"), "60");
    let (player, hwnd, pid) = play(&std::env::var("SAWTHAT_SYNC_VIDEO").unwrap());
    let session = Session::start(
        video(Target::Nothing, 1280, 720),
        AudioSpec { tracks: vec![track("game", SourceKind::Game, "")], separate: false, game_pid: None, only_game: true },
        Output::Live(vec![place.clone()]),
    )
    .unwrap();
    std::thread::sleep(Duration::from_secs(2));
    session.retarget(Target::Window(hwnd), Some(pid));
    std::thread::sleep(Duration::from_secs(4));
    drop(player);
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(place.health().phase, Phase::Live);
    session.stop().unwrap();
    listener.0.wait().unwrap();
}

#[test]
#[ignore]
fn elements_are_drawn_on_wide_and_tall_streams() {
    let dir = out_dir();
    let client = crate::uploads::transfer::client();
    let chat = Chat::new(None);
    let camera = super::camera::list().unwrap().into_iter().next().map(|c| c.id).unwrap_or_default();
    let element = |kind, x, y, w, h, shape| Element {
        id: "a".into(),
        kind,
        x,
        y,
        w,
        h,
        hidden: false,
        opacity: 0.9,
        picture: concat!(env!("CARGO_MANIFEST_DIR"), "/icons/icon.png").into(),
        camera: camera.clone(),
        mirror: kind == ElementKind::Webcam,
        shape,
        text_size: 0.03,
        design: Default::default(),
    };
    let wide = [element(ElementKind::Webcam, 0.02, 0.6, 0.2, 0.36, Shape::Round), element(ElementKind::Image, 0.85, 0.05, 0.1125, 0.2, Shape::Square), element(ElementKind::Chat, 0.7, 0.3, 0.28, 0.65, Shape::Square)];
    let tall = [element(ElementKind::Webcam, 0.1, 0.05, 0.8, 0.25, Shape::Rounded), element(ElementKind::Chat, 0.05, 0.6, 0.9, 0.35, Shape::Square)];

    let sessions: Vec<_> = [("wide", 1920, 1080), ("tall", 1080, 1920)]
        .into_iter()
        .map(|(name, w, h)| {
            let spec = VideoSpec { fill: h > w, ..video(Target::Display(String::new()), w, h) };
            let sound = AudioSpec { tracks: vec![], separate: false, game_pid: None, only_game: false };
            Session::start(spec, sound, Output::File { path: dir.join(format!("elements-{name}.mp4")), cache: dir.join(name) }).unwrap()
        })
        .collect();
    let mut scene = Scene::default();
    let layers = scene.arrange(&[(&wide, (1920, 1080)), (&tall, (1080, 1920))], &chat, &client);
    assert_eq!(layers.iter().map(Vec::len).collect::<Vec<_>>(), [3, 2]);
    sessions.iter().zip(layers).for_each(|(session, layers)| session.decorate(layers));
    for i in 0..60 {
        let mut said = message(&i.to_string(), &format!("message number {i} \u{1f3ae} with enough words to go over the edge "));
        said.parts.push(crate::chat::Part { text: "KEKW".into(), image: Some("https://files.kick.com/emotes/37226/fullsize".into()) });
        chat.add(vec![said]);
        std::thread::sleep(Duration::from_millis(100));
    }
    for session in sessions {
        println!("dropped {}", session.dropped());
        assert_eq!(session.dropped(), 0);
        session.stop().unwrap();
    }
}
