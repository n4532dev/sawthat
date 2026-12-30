use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use anyhow::{anyhow, bail, Result};
use crossbeam_channel::{unbounded, Receiver, Sender};

use super::audio::RATE;
use super::av::{Muxer, Packet, Params, AUDIO_FRAME};

pub struct Layout {
    pub video: Params,
    pub audio: Option<Params>,
    pub tracks: Vec<String>,
    pub fps: u32,
}

impl Layout {
    fn params(&self) -> Vec<(&Params, &str)> {
        let mut streams = vec![(&self.video, "")];
        if let Some(audio) = &self.audio {
            streams.extend(self.tracks.iter().map(|t| (audio, t.as_str())));
        }
        streams
    }

    pub fn rate(&self, stream: usize) -> i64 {
        if stream == 0 { self.fps as i64 } else { RATE }
    }

    pub fn duration(&self, stream: usize) -> i64 {
        if stream == 0 { 1 } else { AUDIO_FRAME as i64 }
    }
}

pub struct Saved {
    pub seconds: f64,
}

pub struct SaveRequest {
    pub end: f64,
    pub length: f64,
    pub path: PathBuf,
    pub cache: PathBuf,
    pub reply: Sender<Result<Saved>>,
}

pub enum Msg {
    Packet { stream: usize, packet: Packet, peak: u8 },
    Save(SaveRequest),
}

pub fn stem_path(cache: &Path, track: usize) -> PathBuf {
    cache.join(format!("track{track}.m4a"))
}

pub fn peaks_path(cache: &Path, track: usize) -> PathBuf {
    cache.join(format!("track{track}.peaks"))
}

struct Writer {
    layout: Arc<Layout>,
    cache: PathBuf,
    main: Muxer,
    stems: Vec<Muxer>,
    peaks: Vec<Vec<u8>>,
    frames: i64,
    failed: bool,
}

impl Writer {
    fn open(layout: Arc<Layout>, path: &Path, cache: &Path, crash_safe: bool) -> Result<Self> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::create_dir_all(cache)?;
        let main = if crash_safe { Muxer::crash_safe(path, &layout.params())? } else { Muxer::plain(path, &layout.params())? };
        let mut stems = Vec::new();
        if let (Some(audio), true) = (&layout.audio, layout.tracks.len() > 1) {
            for (i, name) in layout.tracks.iter().enumerate().skip(1) {
                stems.push(Muxer::plain(&stem_path(cache, i), &[(audio, name)])?);
            }
        }
        let peaks = vec![Vec::new(); layout.tracks.len()];
        Ok(Self { layout, cache: cache.to_path_buf(), main, stems, peaks, frames: 0, failed: false })
    }

    fn write(&mut self, stream: usize, data: &[u8], pts: i64, key: bool, peak: u8) {
        let duration = self.layout.duration(stream);
        let written = self.main.write(stream, data, pts, duration, key);
        if !written && !self.failed {
            self.failed = true;
            log::error!("could not write to the video file, the disk may be full");
        }
        if stream == 0 {
            self.frames = self.frames.max(pts + 1);
            return;
        }
        if let Some(stem) = stream.checked_sub(2).and_then(|i| self.stems.get_mut(i)) {
            stem.write(0, data, pts, duration, key);
        }
        let slot = (pts / AUDIO_FRAME as i64) as usize;
        let peaks = &mut self.peaks[stream - 1];
        if peaks.len() <= slot {
            peaks.resize(slot + 1, 0);
        }
        peaks[slot] = peak;
    }

    fn finish(self) -> Result<f64> {
        let done = self.main.finish();
        for stem in self.stems {
            stem.finish();
        }
        for (i, peaks) in self.peaks.iter().enumerate() {
            fs::write(peaks_path(&self.cache, i), peaks)?;
        }
        if self.frames == 0 {
            bail!("nothing was captured");
        }
        if !done {
            bail!("could not finish the video file");
        }
        Ok(self.frames as f64 / self.layout.fps as f64)
    }
}

pub fn spawn_file(layout: Layout, path: PathBuf, cache: PathBuf) -> Result<(Sender<Msg>, JoinHandle<Result<Saved>>)> {
    let mut writer = Writer::open(Arc::new(layout), &path, &cache, true)?;
    let (tx, rx) = unbounded();
    let worker = thread::Builder::new().name("file writer".into()).spawn(move || {
        for msg in rx {
            if let Msg::Packet { stream, packet, peak } = msg {
                if packet.pts() >= 0 {
                    writer.write(stream, packet.data(), packet.pts(), packet.is_key(), peak);
                }
            }
        }
        writer.finish().map(|seconds| Saved { seconds })
    })?;
    Ok((tx, worker))
}

struct Entry {
    stream: usize,
    pts: i64,
    key: bool,
    peak: u8,
    offset: usize,
    size: usize,
}

enum Bytes {
    Memory(Vec<u8>),
    Disk(PathBuf),
}

struct Group {
    start: i64,
    entries: Vec<Entry>,
    bytes: Bytes,
}

impl Drop for Group {
    fn drop(&mut self) {
        if let Bytes::Disk(path) = &self.bytes {
            let _ = fs::remove_file(path);
        }
    }
}

struct Ring {
    layout: Arc<Layout>,
    seconds: f64,
    spill: Option<PathBuf>,
    groups: VecDeque<Group>,
    written: u64,
}

impl Ring {
    fn push(&mut self, stream: usize, packet: &Packet, peak: u8) {
        if stream == 0 && packet.is_key() {
            self.spill_last();
            self.groups.push_back(Group { start: packet.pts(), entries: Vec::new(), bytes: Bytes::Memory(Vec::new()) });
            let keep_from = packet.pts() - ((self.seconds + 2.0) * self.layout.fps as f64) as i64;
            while self.groups.get(1).is_some_and(|g| g.start <= keep_from) {
                self.groups.pop_front();
            }
        }
        let Some(group) = self.groups.back_mut() else { return };
        let Bytes::Memory(bytes) = &mut group.bytes else { return };
        let data = packet.data();
        group.entries.push(Entry { stream, pts: packet.pts(), key: packet.is_key(), peak, offset: bytes.len(), size: data.len() });
        bytes.extend_from_slice(data);
    }

    fn spill_last(&mut self) {
        let (Some(dir), Some(group)) = (&self.spill, self.groups.back_mut()) else { return };
        let Bytes::Memory(bytes) = &group.bytes else { return };
        let path = dir.join(format!("{}.part", self.written));
        self.written += 1;
        match fs::write(&path, bytes) {
            Ok(()) => group.bytes = Bytes::Disk(path),
            Err(e) => log::warn!("could not write the clip buffer to disk: {e}"),
        }
    }

    fn save(&self, request: &SaveRequest) -> Result<Saved> {
        let fps = self.layout.fps as f64;
        let wanted = ((request.end - request.length) * fps).round() as i64;
        let first = self.groups.iter().rposition(|g| g.start <= wanted).unwrap_or(0);
        let start = self.groups.get(first).ok_or_else(|| anyhow!("nothing has been buffered yet"))?.start;
        let mut writer = Writer::open(self.layout.clone(), &request.path, &request.cache, false)?;

        for group in self.groups.iter().skip(first) {
            let loaded;
            let bytes = match &group.bytes {
                Bytes::Memory(bytes) => bytes,
                Bytes::Disk(path) => {
                    loaded = fs::read(path)?;
                    &loaded
                }
            };
            for entry in &group.entries {
                let rate = self.layout.rate(entry.stream);
                let pts = entry.pts - start * rate / self.layout.fps as i64;
                if pts >= 0 && entry.pts as f64 / (rate as f64) < request.end {
                    writer.write(entry.stream, &bytes[entry.offset..entry.offset + entry.size], pts, entry.key, entry.peak);
                }
            }
        }
        Ok(Saved { seconds: writer.finish()? })
    }
}

pub fn spawn_ring(layout: Layout, seconds: f64, spill: Option<PathBuf>) -> Result<(Sender<Msg>, JoinHandle<Result<()>>)> {
    if let Some(dir) = &spill {
        let _ = fs::remove_dir_all(dir);
        fs::create_dir_all(dir)?;
    }
    let mut ring = Ring { layout: Arc::new(layout), seconds, spill, groups: VecDeque::new(), written: 0 };
    let (tx, rx): (_, Receiver<Msg>) = unbounded();
    let worker = thread::Builder::new().name("clip buffer".into()).spawn(move || {
        for msg in rx {
            match msg {
                Msg::Packet { stream, packet, peak } => ring.push(stream, &packet, peak),
                Msg::Save(request) => {
                    let saved = ring.save(&request);
                    let _ = request.reply.send(saved);
                }
            }
        }
        Ok(())
    })?;
    Ok((tx, worker))
}
