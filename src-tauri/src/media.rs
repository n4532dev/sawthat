use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;

use anyhow::{anyhow, bail, Context, Result};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};

use crate::devices;
use crate::engine::av::AUDIO_FRAME;
use crate::engine::sink::{peaks_path, stem_path};
use crate::library::Item;
use crate::settings::Keep;

pub const STRIP_FRAMES: usize = 24;

fn ffmpeg() -> Command {
    let exe = std::env::current_exe().unwrap_or_default();
    let mut dir = exe.parent().unwrap_or(Path::new("")).to_path_buf();
    if dir.ends_with("deps") {
        dir.pop();
    }
    let mut command = Command::new(dir.join("ffmpeg.exe"));
    command.args(["-hide_banner", "-nostdin", "-y"]).stdin(Stdio::null());
    command.creation_flags(CREATE_NO_WINDOW.0 | BELOW_NORMAL_PRIORITY_CLASS.0);
    command
}

fn run(command: &mut Command) -> Result<()> {
    let output = command.stdout(Stdio::null()).stderr(Stdio::piped()).output().context("ffmpeg could not start")?;
    if output.status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&output.stderr);
    bail!("ffmpeg failed: {}", text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("no output"))
}

#[derive(Debug, PartialEq)]
pub struct Info {
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub tracks: Vec<String>,
}

pub fn probe(path: &Path) -> Result<Info> {
    let output = ffmpeg().arg("-i").arg(path).stderr(Stdio::piped()).stdout(Stdio::null()).output()?;
    parse_info(&String::from_utf8_lossy(&output.stderr)).ok_or_else(|| anyhow!("not a readable video"))
}

fn parse_info(text: &str) -> Option<Info> {
    let mut info = Info { duration: 0.0, width: 0, height: 0, fps: 60, tracks: Vec::new() };
    let mut in_audio = false;
    for line in text.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("Duration: ") {
            let mut parts = rest.split(',').next()?.split(':').map(|p| p.parse::<f64>().ok());
            info.duration = parts.next()?? * 3600.0 + parts.next()?? * 60.0 + parts.next()??;
        } else if line.starts_with("Stream #") {
            in_audio = line.contains(": Audio:");
            if in_audio {
                info.tracks.push(format!("track {}", info.tracks.len() + 1));
            } else if line.contains(": Video:") && info.width == 0 {
                for part in line.split(", ") {
                    let size = part.split(' ').next().unwrap_or("");
                    if let Some((w, h)) = size.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))) {
                        (info.width, info.height) = (w, h);
                    }
                    if let Some(fps) = part.strip_suffix(" fps").and_then(|f| f.parse::<f64>().ok()) {
                        info.fps = fps.round() as u32;
                    }
                }
            }
        } else if let (true, Some(name)) = (in_audio, line.strip_prefix("handler_name").and_then(|l| l.split_once(": "))) {
            if name.1 != "SoundHandler" {
                *info.tracks.last_mut()? = name.1.to_string();
            }
        }
    }
    (info.duration > 0.0 && info.width > 0).then_some(info)
}

fn keyframe_at(command: &mut Command, path: &Path, at: f64) {
    command.args(["-threads", "1", "-skip_frame", "nokey", "-an", "-noaccurate_seek", "-ss", &format!("{at:.3}")]).arg("-i").arg(path);
}

pub fn make_previews(path: &Path, duration: f64, cache: &Path) -> Result<()> {
    fs::create_dir_all(cache)?;
    let mut command = ffmpeg();
    command.args(["-v", "error"]);
    keyframe_at(&mut command, path, duration / 3.0);
    command.args(["-vf", "scale=640:-2:out_range=full,format=yuvj420p", "-frames:v", "1", "-q:v", "3", "-update", "1"]).arg(cache.join("thumb.jpg"));
    run(&mut command)?;

    let mut command = ffmpeg();
    command.args(["-v", "error"]);
    let mut filter = String::new();
    let mut frames = String::new();
    for i in 0..STRIP_FRAMES {
        keyframe_at(&mut command, path, duration * (i as f64 + 0.5) / STRIP_FRAMES as f64);
        filter += &format!("[{i}:v]trim=end_frame=1,setpts=0,scale=160:90:force_original_aspect_ratio=increase:out_range=full,crop=160:90,setsar=1,format=yuvj420p[f{i}];");
        frames += &format!("[f{i}]");
    }
    filter += &format!("{frames}hstack=inputs={STRIP_FRAMES}[strip]");
    command.args(["-filter_complex", &filter, "-map", "[strip]", "-frames:v", "1", "-q:v", "4", "-update", "1"]).arg(cache.join("strip.jpg"));
    run(&mut command)?;
    if !cache.join("strip.jpg").exists() {
        bail!("no filmstrip was written");
    }
    Ok(())
}

pub fn ensure_tracks(item: &Item, cache: &Path) -> Result<()> {
    fs::create_dir_all(cache)?;
    let stems = 1..item.tracks.len();
    if stems.clone().any(|i| !stem_path(cache, i).exists()) {
        let mut command = ffmpeg();
        command.args(["-v", "error"]).arg("-i").arg(&item.path);
        for i in stems {
            command.args(["-map", &format!("0:a:{i}"), "-c", "copy"]).arg(stem_path(cache, i));
        }
        run(&mut command)?;
    }
    for i in 0..item.tracks.len() {
        if !peaks_path(cache, i).exists() {
            fs::write(peaks_path(cache, i), read_peaks(&item.path, i)?)?;
        }
    }
    Ok(())
}

pub fn decode_sound(from: &Path, to: &Path) -> Result<()> {
    let mut command = ffmpeg();
    command.args(["-v", "error"]).arg("-i").arg(from);
    command.args(["-map", "0:a:0", "-t", "10", "-af", "afade=t=out:st=9.7:d=0.3", "-ac", "2", "-ar", "48000", "-f", "s16le"]).arg(to);
    run(&mut command)
}

fn read_peaks(path: &Path, track: usize) -> Result<Vec<u8>> {
    let mut command = ffmpeg();
    command.args(["-v", "error"]).arg("-i").arg(path).args(["-map", &format!("0:a:{track}"), "-ac", "1", "-ar", "48000", "-f", "s16le", "-"]);
    let mut child = command.stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let mut reader = BufReader::with_capacity(1 << 16, child.stdout.take().unwrap());
    let mut chunk = vec![0u8; AUDIO_FRAME * 2];
    let mut peaks = Vec::new();
    while reader.read_exact(&mut chunk).is_ok() {
        let peak = chunk.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs()).max().unwrap_or(0);
        peaks.push((peak >> 7).min(255) as u8);
    }
    child.wait()?;
    Ok(peaks)
}

pub fn keep_half(path: &Path, cache: &Path, tracks: usize, duration: f64, keep: Keep) -> Result<f64> {
    let middle = (duration / 2.0).floor();
    if keep == Keep::Full || middle < 1.0 {
        return Ok(duration);
    }
    let at = format!("{middle}");
    let trim = |file: &Path| -> Result<()> {
        let temp = file.with_extension(format!("half.{}", file.extension().unwrap_or_default().to_string_lossy()));
        let mut command = ffmpeg();
        command.args(["-v", "error"]);
        if keep == Keep::SecondHalf {
            command.args(["-ss", &at]);
        } else {
            command.args(["-t", &at]);
        }
        command.arg("-i").arg(file).args(["-map", "0", "-c", "copy", "-map_metadata", "0"]).arg(&temp);
        run(&mut command)?;
        fs::rename(&temp, file)?;
        Ok(())
    };
    trim(path)?;
    let slot = (middle * 48_000.0 / AUDIO_FRAME as f64) as usize;
    for i in 0..tracks {
        if i > 0 {
            trim(&stem_path(cache, i))?;
        }
        let peaks = fs::read(peaks_path(cache, i)).unwrap_or_default();
        let (first, second) = peaks.split_at(slot.min(peaks.len()));
        fs::write(peaks_path(cache, i), if keep == Keep::SecondHalf { second } else { first })?;
    }
    Ok(if keep == Keep::SecondHalf { duration - middle } else { middle })
}

#[derive(Clone, Debug, Deserialize)]
pub struct Crop {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Export {
    pub id: String,
    pub title: String,
    pub segments: Vec<(f64, f64)>,
    pub crop: Option<Crop>,
    pub volumes: Vec<f64>,
    pub height: u32,
    pub separate: bool,
    pub max_size: f64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportState {
    pub job: String,
    pub title: String,
    pub progress: f64,
    pub done: bool,
    pub error: Option<String>,
    pub item: Option<String>,
}

#[derive(Default)]
pub struct Running {
    child: Option<Child>,
    cancelled: bool,
}

pub type Job = Arc<Mutex<Running>>;

pub fn cancel(job: &Job) {
    let mut job = job.lock();
    job.cancelled = true;
    if let Some(child) = &mut job.child {
        let _ = child.kill();
    }
}

fn output_size(item: &Item, export: &Export) -> (u32, u32, String) {
    let even = |v: f64| ((v / 2.0).round() as u32 * 2).max(2);
    let (iw, ih) = (item.width as f64, item.height as f64);
    let crop = export.crop.clone().unwrap_or(Crop { x: 0.0, y: 0.0, w: 1.0, h: 1.0 });
    let w = even(crop.w.clamp(0.02, 1.0) * iw).min(item.width & !1);
    let h = even(crop.h.clamp(0.02, 1.0) * ih).min(item.height & !1);
    let x = ((crop.x * iw) as u32).min(item.width - w);
    let y = ((crop.y * ih) as u32).min(item.height - h);
    let (out_w, out_h) = if export.height > 0 && export.height < h { (even(w as f64 * export.height as f64 / h as f64), export.height & !1) } else { (w, h) };
    (out_w, out_h, format!("crop={w}:{h}:{x}:{y}"))
}

fn export_filter(item: &Item, export: &Export) -> (String, Vec<String>) {
    let (w, h, crop) = output_size(item, export);
    let stems: Vec<usize> = if item.tracks.len() > 1 { (1..item.tracks.len()).collect() } else { (0..item.tracks.len()).collect() };
    let mut graph = String::new();
    let mut joined = String::new();
    for i in 0..export.segments.len() {
        graph += &format!("[{i}:v]{crop},scale={w}:{h}:flags=lanczos,setsar=1,setpts=PTS-STARTPTS[v{i}];");
        joined += &format!("[v{i}]");
        for (k, stream) in stems.iter().enumerate() {
            let volume = export.volumes.get(k).copied().unwrap_or(1.0).clamp(0.0, 4.0);
            graph += &format!("[{i}:a:{stream}]aresample=async=1:first_pts=0,volume={volume:.3}[a{i}_{k}];");
            joined += &format!("[a{i}_{k}]");
        }
    }
    let outs: String = (0..stems.len()).map(|k| format!("[t{k}]")).collect();
    graph += &format!("{joined}concat=n={}:v=1:a={}[v]{outs}", export.segments.len(), stems.len());
    match stems.len() {
        0 => (graph, vec![]),
        1 => (graph + ";[t0]alimiter=limit=0.97:level=0[mix]", vec!["[mix]".into()]),
        n if export.separate => {
            for k in 0..n {
                graph += &format!(";[t{k}]asplit[m{k}][s{k}]");
            }
            let inputs: String = (0..n).map(|k| format!("[m{k}]")).collect();
            graph += &format!(";{inputs}amix=inputs={n}:normalize=0,alimiter=limit=0.97:level=0[mix]");
            (graph, std::iter::once("[mix]".into()).chain((0..n).map(|k| format!("[s{k}]"))).collect())
        }
        n => (graph + &format!(";{outs}amix=inputs={n}:normalize=0,alimiter=limit=0.97:level=0[mix]"), vec!["[mix]".into()]),
    }
}

fn video_args(encoder: &str, bitrate: Option<u64>) -> Vec<String> {
    let mut args: Vec<&str> = vec!["-c:v", encoder];
    match encoder {
        "h264_nvenc" => args.extend(["-preset", "p5", "-tune", "hq", "-rc", "vbr", "-spatial-aq", "1"]),
        "h264_amf" => args.extend(["-usage", "transcoding", "-quality", "quality"]),
        "h264_qsv" => args.extend(["-preset", "medium"]),
        _ => args.extend(["-preset", "fast"]),
    }
    let mut args: Vec<String> = args.into_iter().map(String::from).collect();
    match (bitrate, encoder) {
        (Some(rate), _) => {
            let k = |v: u64| format!("{}k", v / 1000);
            args.extend(["-b:v".into(), k(rate), "-maxrate".into(), k(rate * 5 / 4), "-bufsize".into(), k(rate)]);
            if encoder == "h264_nvenc" {
                args.extend(["-multipass".into(), "fullres".into()]);
            }
        }
        (None, "h264_nvenc") => args.extend(["-cq", "19", "-b:v", "0"].map(String::from)),
        (None, "h264_amf") => args.extend(["-rc", "cqp", "-qp_i", "19", "-qp_p", "21"].map(String::from)),
        (None, "h264_qsv") => args.extend(["-global_quality", "20"].map(String::from)),
        (None, _) => args.extend(["-crf", "18"].map(String::from)),
    }
    args
}

fn export_encoders() -> Vec<&'static str> {
    let vendor = devices::outputs().ok().and_then(|o| o.first().and_then(|(a, ..)| unsafe { a.GetDesc1() }.ok())).map_or(0, |d| d.VendorId);
    match vendor {
        0x10DE => vec!["h264_nvenc", "libx264"],
        0x1002 => vec!["h264_amf", "libx264"],
        0x8086 => vec!["h264_qsv", "libx264"],
        _ => vec!["libx264"],
    }
}

pub fn export(item: &Item, export: &Export, out: &Path, job: &Job, mut progress: impl FnMut(f64)) -> Result<Vec<String>> {
    if export.segments.is_empty() {
        bail!("there is nothing left to export");
    }
    let total: f64 = export.segments.iter().map(|(a, b)| b - a).sum();
    let (filter, audio) = export_filter(item, export);
    let audio_rate = 192_000.0 * audio.len() as f64;
    let limit = (export.max_size > 0.0).then_some(export.max_size * 1e6);
    let mut bitrate = limit.map(|bytes| (bytes * 8.0 * 0.94 / total - audio_rate).max(80_000.0));
    let mut names = Vec::new();
    if !audio.is_empty() {
        names.push(if item.tracks.len() == 1 { item.tracks[0].clone() } else { "all".into() });
        names.extend(item.tracks.iter().skip(1).take(audio.len() - 1).cloned());
    }
    fs::create_dir_all(out.parent().unwrap())?;

    let mut error = anyhow!("no encoder is available");
    for encoder in export_encoders() {
        for attempt in 0..4 {
            let mut command = export_command(item, export, &filter, &audio, &names);
            command.args(video_args(encoder, bitrate.map(|b| b as u64)));
            command.args(["-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"]).arg(out);
            if let Err(e) = run_job(&mut command, job, |seconds| progress((seconds / total).clamp(0.0, 1.0))) {
                let _ = fs::remove_file(out);
                if job.lock().cancelled {
                    bail!("cancelled");
                }
                log::warn!("export with {encoder}: {e:#}");
                error = e;
                break;
            }
            let size = fs::metadata(out)?.len() as f64;
            match (limit, bitrate) {
                (Some(limit), Some(rate)) if size > limit && attempt < 3 => bitrate = Some((rate * limit / size * 0.93).max(40_000.0)),
                (Some(limit), _) if size > limit => {
                    let _ = fs::remove_file(out);
                    bail!("this is too long to fit in {} mb", export.max_size);
                }
                _ => return Ok(names),
            }
        }
    }
    Err(error)
}

fn export_command(item: &Item, export: &Export, filter: &str, audio: &[String], names: &[String]) -> Command {
    let mut command = ffmpeg();
    command.args(["-v", "error", "-progress", "pipe:1", "-nostats"]);
    for (start, end) in &export.segments {
        command.args(["-ss", &format!("{start:.4}"), "-t", &format!("{:.4}", end - start)]).arg("-i").arg(&item.path);
    }
    command.args(["-filter_complex", filter, "-map", "[v]"]);
    for (i, (label, name)) in audio.iter().zip(names).enumerate() {
        command.args(["-map", label, &format!("-metadata:s:a:{i}"), &format!("handler_name={name}")]);
    }
    let fps = item.fps.to_string();
    command.args(["-pix_fmt", "yuv420p", "-r", &fps, "-g", &fps]);
    command.args(["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv"]);
    command
}

fn run_job(command: &mut Command, job: &Job, mut progress: impl FnMut(f64)) -> Result<()> {
    let mut child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().context("ffmpeg could not start")?;
    let stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let errors = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    {
        let mut job = job.lock();
        if job.cancelled {
            let _ = child.kill();
        }
        job.child = Some(child);
    }
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        if let Some(us) = line.strip_prefix("out_time_us=").and_then(|v| v.parse::<f64>().ok()) {
            progress(us / 1e6);
        }
    }
    let status = job.lock().child.take().unwrap().wait()?;
    let errors = errors.join().unwrap_or_default();
    if !status.success() {
        bail!("{}", errors.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("ffmpeg stopped"));
    }
    Ok(())
}

pub fn thumb(cache: &Path) -> PathBuf {
    cache.join("thumb.jpg")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Kind;

    #[test]
    #[ignore]
    fn previews_halves_and_exports_a_real_video() {
        let source = PathBuf::from(std::env::var("SAWTHAT_TEST_VIDEO").unwrap());
        let dir = std::env::temp_dir().join(format!("sawthat-media-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let info = probe(&source).unwrap();
        assert_eq!(info.tracks, ["all", "game", "mic"]);
        make_previews(&source, info.duration, &dir).unwrap();

        let mut item = item(&["all", "game", "mic"]);
        item.path = dir.join("copy.mp4");
        fs::copy(&source, &item.path).unwrap();
        ensure_tracks(&item, &dir).unwrap();
        let peaks = fs::read(peaks_path(&dir, 1)).unwrap().len() as f64 * 1024.0 / 48_000.0;
        assert!((peaks - info.duration).abs() < 0.2);

        let mut asked = request(Some(Crop { x: 0.25, y: 0.0, w: 0.31640625, h: 1.0 }), 720, true);
        asked.max_size = 2.0;
        let mut last = 0.0;
        let names = export(&item, &asked, &dir.join("out.mp4"), &Job::default(), |p| last = p).unwrap();
        let out = probe(&dir.join("out.mp4")).unwrap();
        assert_eq!((out.height, out.tracks.clone(), names), (720, item.tracks.clone(), item.tracks.clone()));
        assert!((out.duration - 3.0).abs() < 0.1, "{}", out.duration);
        assert!(fs::metadata(dir.join("out.mp4")).unwrap().len() < 2_000_000);
        assert!(last > 0.9);

        for (keep, expected) in [(Keep::SecondHalf, info.duration - (info.duration / 2.0).floor()), (Keep::FirstHalf, 6.0)] {
            let before = probe(&item.path).unwrap().duration;
            let kept = keep_half(&item.path, &dir, 3, before, keep).unwrap();
            let real = probe(&item.path).unwrap().duration;
            assert!((kept - expected).abs() < 0.1 && (real - kept).abs() < 0.15, "{keep:?}: {kept} {real} {expected}");
            assert!((probe_length(&stem_path(&dir, 1)) - kept).abs() < 0.15);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    fn probe_length(path: &Path) -> f64 {
        read_peaks(path, 0).unwrap().len() as f64 * 1024.0 / 48_000.0
    }

    fn item(tracks: &[&str]) -> Item {
        Item {
            id: "a".into(),
            kind: Kind::Clip,
            path: "a.mp4".into(),
            title: "a".into(),
            game: "g".into(),
            created: 0,
            duration: 10.0,
            width: 1920,
            height: 1080,
            fps: 60,
            size: 0,
            favorite: false,
            tracks: tracks.iter().map(|t| t.to_string()).collect(),
            edit: None,
        }
    }

    fn request(crop: Option<Crop>, height: u32, separate: bool) -> Export {
        Export { id: "a".into(), title: "a".into(), segments: vec![(0.0, 2.0), (4.0, 5.0)], crop, volumes: vec![0.5, 1.0], height, separate, max_size: 0.0 }
    }

    #[test]
    fn crop_stays_inside_the_picture_and_even() {
        let vertical = Crop { x: 0.9, y: 0.0, w: 0.31640625, h: 1.0 };
        let (w, h, crop) = output_size(&item(&[]), &request(Some(vertical), 0, false));
        assert_eq!((w, h, crop.as_str()), (608, 1080, "crop=608:1080:1312:0"));
        assert_eq!(output_size(&item(&[]), &request(None, 720, false)).0, 1280);
        assert_eq!(output_size(&item(&[]), &request(None, 2160, false)).1, 1080);
    }

    #[test]
    fn separate_export_keeps_a_combined_track_first() {
        let (graph, maps) = export_filter(&item(&["all", "game", "mic"]), &request(None, 0, true));
        assert_eq!(maps, ["[mix]", "[s0]", "[s1]"]);
        assert!(graph.contains("[1:a:2]") && !graph.contains("a:0]") && graph.contains("concat=n=2:v=1:a=2"));
        assert_eq!(export_filter(&item(&["mic"]), &request(None, 0, true)).1, ["[mix]"]);
        assert!(export_filter(&item(&[]), &request(None, 0, true)).1.is_empty());
    }

    #[test]
    fn reads_ffmpeg_stream_info() {
        let text = "  Duration: 01:02:03.50, start: 0.0\n  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(tv, bt709, progressive), 2560x1440 [SAR 1:1 DAR 16:9], 8216 kb/s, 59.94 fps, 60 tbr\n    Metadata:\n      handler_name    : VideoHandler\n  Stream #0:1[0x2](und): Audio: aac (LC), 48000 Hz, stereo\n    Metadata:\n      handler_name    : game\n  Stream #0:2: Audio: aac\n";
        let info = parse_info(text).unwrap();
        assert_eq!(info, Info { duration: 3723.5, width: 2560, height: 1440, fps: 60, tracks: vec!["game".into(), "track 2".into()] });
    }
}
