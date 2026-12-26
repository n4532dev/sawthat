use std::collections::VecDeque;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use crossbeam_channel::{bounded, Sender};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use windows::core::{implement, Interface, HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, BLOB, CLSCTX_ALL, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW, OpenProcess, WaitForSingleObject,
    PROCESS_SYNCHRONIZE,
};
use windows::Win32::System::Variant::VT_BLOB;

use super::clock::{self, SECOND};
use super::filters::{Block, Chain, Filters, BLOCK};
use crate::devices;

pub const RATE: i64 = 48_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceKind {
    Game,
    DefaultOutput,
    DefaultInput,
    Output,
    Input,
    App,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceSpec {
    pub kind: SourceKind,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub volume: f32,
    #[serde(default)]
    pub filters: Filters,
}

impl SourceSpec {
    pub fn is_microphone(&self) -> bool {
        matches!(self.kind, SourceKind::DefaultInput | SourceKind::Input)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackSpec {
    pub name: String,
    pub volume: f32,
    pub sources: Vec<SourceSpec>,
}

struct Timeline {
    start: i64,
    base: i64,
    samples: VecDeque<[f32; 2]>,
    drift: f64,
    correcting: bool,
    phase: f64,
    history: [[f32; 2]; 3],
}

impl Timeline {
    const RESYNC: i64 = RATE / 20;

    fn new(start: i64) -> Self {
        Self { start, base: 0, samples: VecDeque::new(), drift: 0.0, correcting: false, phase: 0.0, history: [[0.0; 2]; 3] }
    }

    fn end(&self) -> i64 {
        self.base + self.samples.len() as i64
    }

    fn write(&mut self, mut input: &[[f32; 2]], captured_at: i64) {
        let position = (captured_at - self.start) * RATE / SECOND;
        let offset = position - self.end();
        if offset.abs() > Self::RESYNC || self.samples.is_empty() {
            if offset > 0 {
                let silence = offset.min(RATE * 5) as usize;
                self.samples.extend(std::iter::repeat_n([0.0; 2], silence));
            } else {
                input = &input[(-offset as usize).min(input.len())..];
            }
            self.drift = 0.0;
            self.correcting = false;
            self.samples.extend(input);
            return;
        }

        self.drift += (offset as f64 - self.drift) * 0.02;
        if self.correcting && self.drift.abs() < 24.0 {
            self.correcting = false;
            self.samples.extend(&self.history[1..]);
        } else if !self.correcting && self.drift.abs() > 240.0 {
            self.correcting = true;
            self.phase = 2.0;
        }
        if self.correcting {
            self.resample(input, 1.0 - (self.drift / 480.0).clamp(-1.0, 1.0) * 0.001);
        } else {
            self.samples.extend(input);
            if let [.., a, b, c] = input {
                self.history = [*a, *b, *c];
            }
        }
    }

    fn resample(&mut self, input: &[[f32; 2]], step: f64) {
        for &next in input {
            let [a, b, c] = self.history;
            while self.phase < 1.0 {
                let t = self.phase as f32;
                let mut out = [0.0; 2];
                for ch in 0..2 {
                    let (p0, p1, p2, p3) = (a[ch], b[ch], c[ch], next[ch]);
                    out[ch] = p1 + 0.5 * t * (p2 - p0 + t * (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3 + t * (3.0 * (p1 - p2) + p3 - p0)));
                }
                self.samples.push_back(out);
                self.phase += step;
            }
            self.phase -= 1.0;
            self.history = [b, c, next];
        }
    }

    fn mix_into(&mut self, from: i64, out: &mut [f32], gain: f32) {
        let frames = out.len() as i64 / 2;
        if self.base < from {
            let stale = ((from - self.base) as usize).min(self.samples.len());
            self.samples.drain(..stale);
            self.base = from;
        }
        let skip = (self.base - from).clamp(0, frames);
        let count = ((frames - skip) as usize).min(self.samples.len());
        for (sample, frame) in self.samples.drain(..count).zip(out[skip as usize * 2..].chunks_exact_mut(2)) {
            frame[0] += sample[0] * gain;
            frame[1] += sample[1] * gain;
        }
        self.base = self.base.max(from + frames);
    }
}

struct Source {
    timeline: Mutex<Timeline>,
    offset: i64,
    peak: AtomicU32,
    stop: AtomicBool,
}

impl Source {
    fn accept(&self, samples: &[[f32; 2]], captured_at: i64) {
        let peak = samples.iter().flatten().fold(0.0f32, |m, s| m.max(s.abs()));
        self.peak.fetch_max(peak.to_bits(), Ordering::Relaxed);
        self.timeline.lock().write(samples, captured_at + self.offset);
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

struct Filtered {
    chain: Chain,
    speakers: Option<Arc<Source>>,
    ready: VecDeque<[f32; 2]>,
    next: i64,
    peak: f32,
}

impl Filtered {
    fn mix_into(&mut self, source: &Source, from: i64, out: &mut [f32], gain: f32) {
        let latency = self.chain.latency() as i64;
        let start = self.next - latency - self.ready.len() as i64;
        if start > from || start + (RATE / 10) < from {
            self.ready.clear();
            self.next = from;
        }
        let end = from + out.len() as i64 / 2;
        while self.next - latency < end {
            let mut block = read_block(source, self.next);
            let heard = self.speakers.as_ref().map(|s| read_block(s, self.next));
            self.chain.process(&mut block, heard.as_ref());
            self.next += BLOCK as i64;
            self.ready.extend(block);
        }
        let stale = (from - (self.next - latency - self.ready.len() as i64)).max(0) as usize;
        self.ready.drain(..stale.min(self.ready.len()));
        for (sample, frame) in self.ready.drain(..out.len() / 2).zip(out.chunks_exact_mut(2)) {
            self.peak = self.peak.max(sample[0].abs()).max(sample[1].abs());
            frame[0] += sample[0] * gain;
            frame[1] += sample[1] * gain;
        }
    }
}

fn read_block(source: &Source, from: i64) -> Block {
    let mut block = [[0.0; 2]; BLOCK];
    source.timeline.lock().mix_into(from, block.as_flattened_mut(), 1.0);
    block
}

struct Input {
    volume: f32,
    source: Arc<Source>,
    filtered: Option<Mutex<Filtered>>,
}

impl Input {
    fn new(spec: &SourceSpec, game_pid: Option<u32>, start: i64) -> Self {
        let mut filters = spec.filters.clone();
        filters.echo &= spec.is_microphone();
        let filtered = filters.change_sound().then(|| {
            let speakers = filters.echo.then(|| {
                let kind = if filters.echo_device.is_empty() { SourceKind::DefaultOutput } else { SourceKind::Output };
                let spec = SourceSpec { kind, id: filters.echo_device.clone(), name: "echo reference".into(), volume: 1.0, filters: Filters { offset: filters.offset, ..Default::default() } };
                spawn_source(spec, None, start)
            });
            Mutex::new(Filtered { chain: Chain::new(&filters), speakers, ready: VecDeque::new(), next: 0, peak: 0.0 })
        });
        Self { volume: spec.volume, source: spawn_source(spec.clone(), game_pid, start), filtered }
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        self.source.stop.store(true, Ordering::Relaxed);
        if let Some(speakers) = self.filtered.as_ref().and_then(|f| f.lock().speakers.take()) {
            speakers.stop.store(true, Ordering::Relaxed);
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Level {
    pub output: f32,
    pub gate: f32,
}

pub struct Mixer {
    tracks: Vec<(f32, Vec<Input>)>,
}

impl Mixer {
    pub fn new(tracks: &[TrackSpec], game_pid: Option<u32>, start: i64) -> Self {
        let tracks = tracks.iter().map(|track| (track.volume, track.sources.iter().map(|spec| Input::new(spec, game_pid, start)).collect())).collect();
        Self { tracks }
    }

    pub fn mix_track(&self, track: usize, from: i64, out: &mut [f32]) {
        let (volume, inputs) = &self.tracks[track];
        out.fill(0.0);
        for input in inputs {
            let gain = input.volume * volume;
            match &input.filtered {
                Some(filtered) => filtered.lock().mix_into(&input.source, from, out, gain),
                None => input.source.timeline.lock().mix_into(from, out, gain),
            }
        }
    }

    pub fn take_levels(&self) -> Vec<Vec<Level>> {
        self.tracks
            .iter()
            .map(|(volume, inputs)| {
                inputs
                    .iter()
                    .map(|i| {
                        let (peak, gate) = match &i.filtered {
                            Some(filtered) => {
                                let mut filtered = filtered.lock();
                                (std::mem::take(&mut filtered.peak), filtered.chain.take_gate_level())
                            }
                            None => (f32::from_bits(i.source.peak.swap(0, Ordering::Relaxed)), 0.0),
                        };
                        Level { output: peak * i.volume * volume, gate }
                    })
                    .collect()
            })
            .collect()
    }
}

fn spawn_source(spec: SourceSpec, game_pid: Option<u32>, start: i64) -> Arc<Source> {
    let offset = spec.filters.offset as i64 * SECOND / 1000;
    let source = Arc::new(Source { timeline: Mutex::new(Timeline::new(start)), offset, peak: AtomicU32::new(0), stop: AtomicBool::new(false) });
    let shared = source.clone();
    thread::Builder::new()
        .name("audio source".into())
        .spawn(move || {
            let _priority = AudioThread::enter();
            run_source(&spec, game_pid, &shared);
        })
        .unwrap();
    source
}

fn run_source(spec: &SourceSpec, game_pid: Option<u32>, source: &Arc<Source>) {
    let mut last_error = String::new();
    while !source.stopped() {
        let result = match (&spec.kind, game_pid) {
            (SourceKind::Game, Some(pid)) => follow_process(pid, source),
            (SourceKind::App, _) => match devices::root_process(&spec.id) {
                Some(pid) => follow_process(pid, source),
                None => Err(anyhow!("{} is not running", spec.id)),
            },
            (SourceKind::Game | SourceKind::DefaultOutput, _) => run_default(eRender, source),
            (SourceKind::DefaultInput, _) => run_default(eCapture, source),
            (SourceKind::Output, _) => Capture::device(&spec.id, eRender).and_then(|c| c.run(source, || false)),
            (SourceKind::Input, _) => Capture::device(&spec.id, eCapture).and_then(|c| c.run(source, || false)),
        };
        match result {
            Ok(()) => last_error.clear(),
            Err(e) => {
                let message = e.to_string();
                if message != last_error {
                    log::info!("audio source {:?} {}: {message}", spec.kind, spec.name);
                    last_error = message;
                }
            }
        }
        for _ in 0..10 {
            if source.stopped() {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

fn run_default(flow: EDataFlow, source: &Source) -> Result<()> {
    let id = devices::default_endpoint(flow)?;
    Capture::device(&id, flow)?.run(source, || devices::default_endpoint(flow).is_ok_and(|current| current != id))
}

static TAPS: Mutex<Vec<(u32, Vec<Arc<Source>>)>> = Mutex::new(Vec::new());

fn follow_process(pid: u32, source: &Arc<Source>) -> Result<()> {
    let process = Handle(unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid)? });
    {
        let mut taps = TAPS.lock();
        match taps.iter_mut().find(|(tapped, _)| *tapped == pid) {
            Some((_, listeners)) => listeners.push(source.clone()),
            None => {
                taps.push((pid, vec![source.clone()]));
                thread::Builder::new().name("app audio".into()).spawn(move || run_tap(pid))?;
            }
        }
    }
    while !source.stopped() && unsafe { WaitForSingleObject(process.0, 100) } != WAIT_OBJECT_0 {}
    if let Some((_, listeners)) = TAPS.lock().iter_mut().find(|(tapped, _)| *tapped == pid) {
        listeners.retain(|s| !Arc::ptr_eq(s, source));
    }
    Ok(())
}

fn run_tap(pid: u32) {
    let _priority = AudioThread::enter();
    let mut capture = None;
    let mut reported = false;
    loop {
        {
            let mut taps = TAPS.lock();
            if taps.iter().any(|(tapped, listeners)| *tapped == pid && listeners.is_empty()) {
                taps.retain(|(tapped, _)| *tapped != pid);
                return;
            }
        }
        if capture.is_none() {
            match activate_process_loopback(pid).and_then(|client| Capture::start(client, AUDCLNT_STREAMFLAGS_LOOPBACK)) {
                Ok(started) => capture = Some(started),
                Err(e) => {
                    if !reported {
                        log::warn!("app audio for process {pid}: {e:#}");
                        reported = true;
                    }
                    thread::sleep(Duration::from_millis(500));
                    continue;
                }
            }
        }
        let current = capture.as_ref().unwrap();
        unsafe { WaitForSingleObject(current.ready.0, 100) };
        let delivered = current.drain(|samples, at| {
            for (_, listeners) in TAPS.lock().iter().filter(|(tapped, _)| *tapped == pid) {
                listeners.iter().for_each(|s| s.accept(samples, at));
            }
        });
        if delivered.is_err() {
            capture = None;
        }
    }
}

struct AudioThread(Option<HANDLE>);

impl AudioThread {
    fn enter() -> Self {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            Self(AvSetMmThreadCharacteristicsW(windows::core::w!("Audio"), &mut 0).ok())
        }
    }
}

impl Drop for AudioThread {
    fn drop(&mut self) {
        unsafe {
            if let Some(priority) = self.0 {
                let _ = AvRevertMmThreadCharacteristics(priority);
            }
            CoUninitialize();
        }
    }
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

struct Capture {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    ready: Handle,
}

impl Capture {
    fn device(id: &str, flow: EDataFlow) -> Result<Self> {
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = devices.GetDevice(&HSTRING::from(id))?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            Self::start(client, if flow == eRender { AUDCLNT_STREAMFLAGS_LOOPBACK } else { 0 })
        }
    }

    fn start(client: IAudioClient, flags: u32) -> Result<Self> {
        let format = WAVEFORMATEXTENSIBLE {
            Format: WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
                nChannels: 2,
                nSamplesPerSec: RATE as u32,
                nAvgBytesPerSec: RATE as u32 * 8,
                nBlockAlign: 8,
                wBitsPerSample: 32,
                cbSize: 22,
            },
            Samples: WAVEFORMATEXTENSIBLE_0 { wValidBitsPerSample: 32 },
            dwChannelMask: 3,
            SubFormat: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
        };
        let flags = flags | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        unsafe {
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, SECOND / 5, 0, &format.Format, None)?;
            let ready = Handle(CreateEventW(None, false, false, None)?);
            client.SetEventHandle(ready.0)?;
            let capture = client.GetService()?;
            client.Start()?;
            Ok(Self { client, capture, ready })
        }
    }

    fn run(&self, source: &Source, moved: impl Fn() -> bool) -> Result<()> {
        let mut checked = clock::now();
        while !source.stopped() {
            unsafe { WaitForSingleObject(self.ready.0, 100) };
            self.drain(|samples, at| source.accept(samples, at))?;
            if clock::now() - checked > SECOND {
                checked = clock::now();
                if moved() {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    fn drain(&self, mut deliver: impl FnMut(&[[f32; 2]], i64)) -> Result<()> {
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let mut data = std::ptr::null_mut();
                let (mut frames, mut flags, mut stamp) = (0, 0, 0u64);
                self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut stamp))?;
                let now = clock::now();
                let length = frames as i64 * SECOND / RATE;
                let mut captured_at = stamp as i64;
                if flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0 || (now - captured_at).abs() > SECOND / 2 {
                    captured_at = now - length;
                }
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 == 0 && !data.is_null() {
                    let samples = std::slice::from_raw_parts(data as *const [f32; 2], frames as usize);
                    deliver(samples, captured_at);
                }
                self.capture.ReleaseBuffer(frames)?;
            }
        }
        Ok(())
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = unsafe { self.client.Stop() };
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Activated(Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(&self, _: windows::core::Ref<'_, IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

fn activate_process_loopback(pid: u32) -> Result<IAudioClient> {
    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    let blob = BLOB { cbSize: size_of_val(&params) as u32, pBlobData: &mut params as *mut _ as *mut u8 };
    let variant = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 { vt: VT_BLOB, Anonymous: PROPVARIANT_0_0_0 { blob }, ..Default::default() }),
        },
    });
    let (tx, rx) = bounded(1);
    let handler: IActivateAudioInterfaceCompletionHandler = Activated(tx).into();
    unsafe {
        let device: PCWSTR = VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK;
        let operation = ActivateAudioInterfaceAsync(device, &IAudioClient::IID, Some(&*variant), &handler)?;
        if rx.recv_timeout(Duration::from_secs(3)).is_err() {
            bail!("app audio capture timed out");
        }
        let mut status = windows::core::HRESULT(0);
        let mut client = None;
        operation.GetActivateResult(&mut status, &mut client)?;
        status.ok()?;
        let client = client.ok_or_else(|| anyhow!("app audio capture returned nothing"))?;
        Ok(client.cast()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(from: i64, frames: i64) -> Vec<[f32; 2]> {
        (from..from + frames).map(|i| [(i as f64 * 0.05).sin() as f32; 2]).collect()
    }

    #[test]
    fn filtered_samples_keep_their_place() {
        let source = Source { timeline: Mutex::new(Timeline::new(0)), offset: 0, peak: AtomicU32::new(0), stop: AtomicBool::new(false) };
        let filters = Filters { gate: true, gate_level: -80.0, ..Default::default() };
        let mut filtered = Filtered { chain: Chain::new(&filters), speakers: None, ready: VecDeque::new(), next: 0, peak: 0.0 };
        let input: Vec<_> = tone(0, RATE).iter().map(|s| s.map(|v| v * 0.5)).collect();
        input.chunks(480).enumerate().for_each(|(i, part)| source.accept(part, i as i64 * SECOND / 100));
        let mut out = vec![0.0; 2 * 1024];
        for frame in 0..40 {
            out.fill(0.0);
            filtered.mix_into(&source, frame * 1024, &mut out, 1.0);
            for (i, s) in out.chunks_exact(2).enumerate().filter(|_| frame > 1) {
                assert!((s[0] - input[frame as usize * 1024 + i][0]).abs() < 0.001, "frame {frame} sample {i}");
            }
        }
    }

    #[test]
    fn silence_fills_gaps_and_keeps_position() {
        let mut t = Timeline::new(0);
        t.write(&[[0.5; 2]; 480], 0);
        t.write(&[[0.25; 2]; 480], SECOND / 2);
        let mut out = vec![0.0; 2 * RATE as usize];
        t.mix_into(0, &mut out, 1.0);
        assert_eq!(out[0], 0.5);
        assert_eq!(out[2 * 480], 0.0);
        assert_eq!(out[2 * 24_000], 0.25);
        assert_eq!(out[2 * 24_480], 0.0);
    }

    #[test]
    fn late_samples_are_dropped() {
        let mut t = Timeline::new(0);
        let mut out = vec![0.0; 2 * 4800];
        t.mix_into(0, &mut out, 1.0);
        t.write(&[[1.0; 2]; 4800], 0);
        assert_eq!(t.samples.len(), 0);
        t.write(&[[1.0; 2]; 480], SECOND / 10);
        t.mix_into(4800, &mut out, 1.0);
        assert_eq!(out[0], 1.0);
    }

    #[test]
    fn slow_device_clock_stays_aligned_without_jumps() {
        let mut t = Timeline::new(0);
        let (mut worst, mut read, mut last) = (0i64, 0, 0.0f32);
        let mut out = vec![0.0; 2 * 480];
        for packet in 0..60_000i64 {
            let at = packet * 480 * SECOND / RATE * 1_000_200 / 1_000_000;
            t.write(&tone(packet * 480, 480), at);
            worst = worst.max((at * RATE / SECOND + 480 - t.end()).abs());
            if packet > 20 {
                t.mix_into(read, &mut out, 1.0);
                read += 480;
                for s in out.chunks_exact(2) {
                    assert!((s[0] - last).abs() < 0.11, "jump at packet {packet}");
                    last = s[0];
                }
            }
        }
        assert!(worst < 480, "drifted {worst} samples");
    }

    fn play(device: String, samples: Vec<[f32; 2]>, stop: Arc<AtomicBool>) -> thread::JoinHandle<()> {
        thread::spawn(move || unsafe {
            let _priority = AudioThread::enter();
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
            let client: IAudioClient = devices.GetDevice(&HSTRING::from(device)).unwrap().Activate(CLSCTX_ALL, None).unwrap();
            let format = WAVEFORMATEX { wFormatTag: 3, nChannels: 2, nSamplesPerSec: RATE as u32, nAvgBytesPerSec: RATE as u32 * 8, nBlockAlign: 8, wBitsPerSample: 32, cbSize: 0 };
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, SECOND / 5, 0, &format, None).unwrap();
            let render: IAudioRenderClient = client.GetService().unwrap();
            let size = client.GetBufferSize().unwrap();
            client.Start().unwrap();
            let mut samples = samples.into_iter().cycle();
            while !stop.load(Ordering::Relaxed) {
                let free = size - client.GetCurrentPadding().unwrap();
                let out = std::slice::from_raw_parts_mut(render.GetBuffer(free).unwrap() as *mut [f32; 2], free as usize);
                out.iter_mut().for_each(|s| *s = samples.next().unwrap());
                render.ReleaseBuffer(free, 0).unwrap();
                thread::sleep(Duration::from_millis(20));
            }
        })
    }

    #[test]
    #[ignore]
    fn removes_a_real_device_from_a_real_capture() {
        let _com = AudioThread::enter();
        let outputs = devices::audio_devices().unwrap().outputs;
        let id = |name: &str| outputs.iter().find(|d| d.name.contains(&std::env::var(name).unwrap())).unwrap().id.clone();
        let raw = std::fs::read(std::env::var("SAWTHAT_SPEECH").unwrap()).unwrap();
        let speech: Vec<[f32; 2]> = raw.chunks_exact(8).map(|b| [f32::from_le_bytes(b[..4].try_into().unwrap()) * 0.1; 2]).collect();
        let mut seed = 1u32;
        let game: Vec<[f32; 2]> = (0..RATE * 7)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                [((seed >> 8) as f32 / 8_388_608.0 - 1.0) * 0.02; 2]
            })
            .collect();

        let stop = Arc::new(AtomicBool::new(false));
        let talking = Arc::new(AtomicBool::new(false));
        let speakers = play(id("SAWTHAT_SPEAKERS"), game, stop.clone());
        let start = clock::now();
        let me = SourceSpec { kind: SourceKind::Game, id: String::new(), name: String::new(), volume: 1.0, filters: Filters::default() };
        let filters = Filters { echo: true, ..Default::default() };
        let reference = SourceSpec { kind: SourceKind::Output, id: id("SAWTHAT_SPEAKERS"), ..me.clone() };
        let filtered = Filtered { chain: Chain::new(&filters), speakers: Some(spawn_source(reference, None, start)), ready: VecDeque::new(), next: 0, peak: 0.0 };
        let input = |filtered| Input { volume: 1.0, source: spawn_source(me.clone(), Some(std::process::id()), start), filtered };
        let mixer = Mixer { tracks: vec![(1.0, vec![input(None)]), (1.0, vec![input(Some(Mutex::new(filtered)))])] };

        let mut recorded = [Vec::new(), Vec::new()];
        let mut block = vec![0.0; 1920];
        let mut voice = None;
        while (recorded[0].len() as i64) < RATE * 2 * 16 {
            let position = recorded[0].len() as i64 / 2;
            if position > RATE * 8 && voice.is_none() {
                voice = Some(play(id("SAWTHAT_VOICE"), speech.clone(), talking.clone()));
            }
            if (clock::now() - start - SECOND * 3 / 10) * RATE / SECOND < position + 960 {
                thread::sleep(Duration::from_millis(5));
                continue;
            }
            for (track, out) in recorded.iter_mut().enumerate() {
                mixer.mix_track(track, position, &mut block);
                out.extend(&block);
            }
        }
        stop.store(true, Ordering::Relaxed);
        talking.store(true, Ordering::Relaxed);
        speakers.join().unwrap();
        voice.unwrap().join().unwrap();

        let level = |s: &[f32]| 10.0 * (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).max(1e-12).log10();
        let part = |track: usize, from: i64, to: i64| level(&recorded[track][(from * RATE * 2) as usize..(to * RATE * 2) as usize]);
        println!("game alone {:.1} -> {:.1} db, with a voice {:.1} -> {:.1} db", part(0, 4, 8), part(1, 4, 8), part(0, 10, 16), part(1, 10, 16));
        assert!(part(0, 4, 8) > -60.0 && part(1, 4, 8) < part(0, 4, 8) - 20.0 && part(1, 10, 16) > part(1, 4, 8) + 10.0);
    }
}
