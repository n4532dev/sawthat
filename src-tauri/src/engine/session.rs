use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use crossbeam_channel::{bounded, unbounded, Receiver, Sender};

use super::audio::{Mixer, SourceKind, TrackSpec, RATE};
use super::av::{AudioEncoder, VideoEncoder, AUDIO_FRAME};
use super::clock::{self, SECOND};
use super::layers::Layer;
use super::live::{self, Destination};
use super::sink::{self, Layout, Msg, SaveRequest, Saved};
use super::video::{self, FrameMsg, Gpu, Stream, StreamHandle, Target};

const MIX_DELAY: i64 = SECOND * 3 / 10;

#[derive(Clone)]
pub struct VideoSpec {
    pub target: Target,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub codec: String,
    pub use_gpu: bool,
    pub bitrate: i64,
    pub cursor: bool,
    pub fill: bool,
}

#[derive(Clone)]
pub struct AudioSpec {
    pub tracks: Vec<TrackSpec>,
    pub separate: bool,
    pub game_pid: Option<u32>,
    pub only_game: bool,
}

impl AudioSpec {
    fn mixer(&self, game: Option<u32>, start: i64) -> Mixer {
        let mut tracks = self.tracks.clone();
        if self.only_game && game.is_none() {
            // without a game this source means the whole desktop, which viewers must not hear
            tracks.iter_mut().for_each(|t| t.sources.retain(|s| s.kind != SourceKind::Game));
        }
        Mixer::new(&tracks, game, start)
    }
}

pub enum Output {
    File { path: PathBuf, cache: PathBuf },
    Buffer { seconds: f64, spill: Option<PathBuf> },
    Live(Vec<Arc<Destination>>),
}

enum Worker {
    File(JoinHandle<Result<Saved>>),
    Buffer(JoinHandle<Result<()>>),
    Live(JoinHandle<()>),
}

pub struct Session {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub tracks: Vec<String>,
    start: i64,
    stream: Option<StreamHandle>,
    video: Option<JoinHandle<()>>,
    audio: Option<JoinHandle<()>>,
    audio_end: Arc<AtomicI64>,
    broken: Arc<AtomicBool>,
    dropped: Arc<AtomicU64>,
    messages: Option<Sender<Msg>>,
    worker: Option<Worker>,
    game: Sender<Option<u32>>,
}

fn encoder_names(gpu: &Gpu, codec: &str, use_gpu: bool) -> Vec<String> {
    let suffix = match gpu.vendor {
        0x10DE => "nvenc",
        0x1002 => "amf",
        0x8086 => "qsv",
        _ => "mf",
    };
    let mut names = Vec::new();
    if use_gpu {
        names.push(format!("{codec}_{suffix}"));
        names.push(format!("h264_{suffix}"));
    }
    names.push("libx264".into());
    names
}

fn open_encoder(gpu: &Gpu, spec: &VideoSpec, live: bool) -> Result<(VideoEncoder, String)> {
    let mut error = anyhow!("no encoder");
    for name in encoder_names(gpu, &spec.codec, spec.use_gpu) {
        match VideoEncoder::open(&name, &gpu.device, spec.width, spec.height, spec.fps, spec.bitrate, live) {
            Ok(encoder) => return Ok((encoder, name)),
            Err(e) => {
                log::warn!("{e:#}");
                error = e;
            }
        }
    }
    Err(error)
}

impl Session {
    pub fn start(video: VideoSpec, audio: AudioSpec, output: Output) -> Result<Self> {
        if video.width < 64 || video.height < 64 {
            bail!("the capture area is too small");
        }
        let live = matches!(output, Output::Live(_));
        let gpu = video::gpu(&video.target)?;
        let (encoder, name) = open_encoder(&gpu, &video, live)?;

        let mut tracks = Vec::new();
        let mut encoders = Vec::new();
        let separate = audio.separate && audio.tracks.len() > 1 && !live;
        if live {
            // platforms want sound even when there is nothing to hear
            tracks.push("all".to_string());
        } else if separate {
            tracks.push("all".to_string());
            tracks.extend(audio.tracks.iter().map(|t| t.name.clone()));
        } else if !audio.tracks.is_empty() {
            tracks.push(if audio.tracks.len() == 1 { audio.tracks[0].name.clone() } else { "all".to_string() });
        }
        for _ in &tracks {
            encoders.push(AudioEncoder::open(192_000)?);
        }

        let layout = Layout {
            video: encoder.params(),
            audio: encoders.first().map(|e| e.params()),
            tracks: tracks.clone(),
            fps: video.fps,
        };
        let (messages, worker) = match output {
            Output::File { path, cache } => {
                let (tx, worker) = sink::spawn_file(layout, path, cache)?;
                (tx, Worker::File(worker))
            }
            Output::Buffer { seconds, spill } => {
                let (tx, worker) = sink::spawn_ring(layout, seconds, spill)?;
                (tx, Worker::Buffer(worker))
            }
            Output::Live(destinations) => {
                let (tx, worker) = live::spawn(layout, destinations)?;
                (tx, Worker::Live(worker))
            }
        };

        let start = clock::now() + SECOND / 20;
        let broken = Arc::new(AtomicBool::new(false));
        let dropped = Arc::new(AtomicU64::new(0));
        let (frames, incoming) = bounded::<FrameMsg>(12);
        let pool = encoder.pool();
        let video_thread = {
            let (messages, broken) = (messages.clone(), broken.clone());
            thread::Builder::new().name("video encoder".into()).spawn(move || encode_video(encoder, incoming, messages, broken))?
        };
        let audio_end = Arc::new(AtomicI64::new(i64::MAX));
        let (game, games) = unbounded();
        let audio_thread = if tracks.is_empty() {
            None
        } else {
            let (messages, end) = (messages.clone(), audio_end.clone());
            Some(thread::Builder::new().name("audio encoder".into()).spawn(move || encode_audio(audio, games, encoders, start, end, messages))?)
        };
        let stream = video::add(Stream {
            target: video.target,
            width: video.width,
            height: video.height,
            fps: video.fps,
            cursor: video.cursor,
            live,
            fill: video.fill,
            start,
            pool,
            frames,
            dropped: dropped.clone(),
        });
        log::info!("session started: {}x{} at {} fps with {name}, tracks {tracks:?}", video.width, video.height, video.fps);

        Ok(Self {
            width: video.width,
            height: video.height,
            fps: video.fps,
            tracks,
            start,
            stream: Some(stream),
            video: Some(video_thread),
            audio: audio_thread,
            audio_end,
            broken,
            dropped,
            messages: Some(messages),
            worker: Some(worker),
            game,
        })
    }

    pub fn retarget(&self, target: Target, game_pid: Option<u32>) {
        if let Some(stream) = &self.stream {
            stream.retarget(target);
        }
        let _ = self.game.send(game_pid);
    }

    pub fn decorate(&self, layers: Vec<Layer>) {
        if let Some(stream) = &self.stream {
            stream.decorate(layers);
        }
    }

    pub fn seconds(&self) -> f64 {
        (clock::now() - self.start).max(0) as f64 / SECOND as f64
    }

    pub fn is_broken(&self) -> bool {
        self.broken.load(Ordering::Relaxed)
    }

    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    pub fn clip_saver(&self) -> impl FnOnce(f64, PathBuf, PathBuf) -> Result<Saved> + Send + 'static {
        let end = self.seconds();
        let messages = self.messages.clone();
        move |length, path, cache| {
            thread::sleep(Duration::from_millis(500));
            let (reply, saved) = bounded(1);
            messages
                .ok_or_else(|| anyhow!("clipping has stopped"))?
                .send(Msg::Save(SaveRequest { end, length, path, cache, reply }))
                .map_err(|_| anyhow!("clipping has stopped"))?;
            saved.recv().map_err(|_| anyhow!("clipping has stopped"))?
        }
    }

    pub fn stop(mut self) -> Result<Option<Saved>> {
        self.shut_down()
    }

    fn shut_down(&mut self) -> Result<Option<Saved>> {
        self.audio_end.store(clock::now(), Ordering::Relaxed);
        drop(self.stream.take());
        if let Some(video) = self.video.take() {
            let _ = video.join();
        }
        if let Some(audio) = self.audio.take() {
            let _ = audio.join();
        }
        drop(self.messages.take());
        if self.dropped() > 0 {
            log::info!("session dropped {} frames", self.dropped());
        }
        match self.worker.take() {
            Some(Worker::File(worker)) => worker.join().map_err(|_| anyhow!("the file writer crashed"))?.map(Some),
            Some(Worker::Buffer(worker)) => worker.join().map_err(|_| anyhow!("the clip buffer crashed"))?.map(|_| None),
            Some(Worker::Live(worker)) => worker.join().map_err(|_| anyhow!("the stream crashed")).map(|_| None),
            None => Ok(None),
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.shut_down();
    }
}

fn encode_video(mut encoder: VideoEncoder, frames: Receiver<FrameMsg>, messages: Sender<Msg>, broken: Arc<AtomicBool>) {
    let mut failures = 0;
    let deliver = |encoder: &mut VideoEncoder| {
        while let Some(packet) = encoder.receive() {
            let _ = messages.send(Msg::Packet { stream: 0, packet, peak: 0 });
        }
    };
    for msg in frames {
        if encoder.send(Some(&msg.frame), msg.pts, msg.key) {
            failures = 0;
        } else {
            failures += 1;
            if failures == 30 {
                log::error!("the video encoder stopped accepting frames");
                broken.store(true, Ordering::Relaxed);
            }
        }
        deliver(&mut encoder);
    }
    encoder.send(None, 0, false);
    deliver(&mut encoder);
}

fn encode_audio(audio: AudioSpec, games: Receiver<Option<u32>>, mut encoders: Vec<AudioEncoder>, start: i64, end: Arc<AtomicI64>, messages: Sender<Msg>) {
    let separate = encoders.len() > 1;
    let mut game = audio.game_pid;
    let mut mixer = audio.mixer(game, start);
    let hears_game = audio.tracks.iter().flat_map(|t| &t.sources).any(|s| s.kind == SourceKind::Game);
    let mut mixed = vec![vec![0.0f32; AUDIO_FRAME * 2]; encoders.len()];
    let mut scratch = vec![0.0f32; AUDIO_FRAME * 2];
    let mut peaks = VecDeque::new();
    let mut position = 0i64;

    let deliver = |encoders: &mut [AudioEncoder], peaks: &VecDeque<(i64, Vec<u8>)>| {
        for (i, encoder) in encoders.iter_mut().enumerate() {
            while let Some(packet) = encoder.receive() {
                let peak = peaks.iter().find(|(pts, _)| *pts == packet.pts()).map_or(0, |(_, p)| p[i]);
                let _ = messages.send(Msg::Packet { stream: i + 1, packet, peak });
            }
        }
    };

    loop {
        let finish = end.load(Ordering::Relaxed);
        let ready = (clock::now() - MIX_DELAY).min(finish) - start;
        if (position + AUDIO_FRAME as i64) * SECOND / RATE > ready {
            if finish <= clock::now() - MIX_DELAY {
                break;
            }
            thread::sleep(Duration::from_millis(10));
            continue;
        }

        if let Some(next) = games.try_iter().last().filter(|next| hears_game && *next != game) {
            game = next;
            mixer = audio.mixer(game, start);
        }

        mixed[0].fill(0.0);
        for track in 0..audio.tracks.len() {
            mixer.mix_track(track, position, &mut scratch);
            for (all, one) in mixed[0].iter_mut().zip(&scratch) {
                *all += one;
            }
            if separate {
                mixed[track + 1].copy_from_slice(&scratch);
            }
        }
        let mut levels = Vec::with_capacity(encoders.len());
        for (samples, encoder) in mixed.iter_mut().zip(&mut encoders) {
            let mut peak = 0.0f32;
            for s in samples.iter_mut() {
                *s = soft_clip(*s);
                peak = peak.max(s.abs());
            }
            levels.push((peak * 255.0) as u8);
            encoder.send(Some(samples), position);
        }
        peaks.push_back((position, levels));
        if peaks.len() > 8 {
            peaks.pop_front();
        }
        deliver(&mut encoders, &peaks);
        position += AUDIO_FRAME as i64;
    }
    for encoder in &mut encoders {
        encoder.send(None, 0);
    }
    deliver(&mut encoders, &peaks);
}

fn soft_clip(sample: f32) -> f32 {
    const KNEE: f32 = 0.9;
    if sample.abs() <= KNEE {
        return sample;
    }
    let over = (sample.abs() - KNEE) / (1.0 - KNEE);
    (KNEE + (1.0 - KNEE) * over.tanh()).copysign(sample)
}
