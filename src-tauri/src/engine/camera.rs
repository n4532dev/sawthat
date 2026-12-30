use std::io::{BufReader, ErrorKind, Read};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use parking_lot::Mutex;

use super::layers::{Canvas, Picture};
use crate::devices::Endpoint;
use crate::media::ffmpeg;

const LARGEST: usize = 64 << 20;

/// Every webcam on this computer, virtual ones too.
pub fn list() -> Result<Vec<Endpoint>> {
    let output = ffmpeg().args(["-f", "dshow", "-list_devices", "true", "-i", "dummy"]).output()?;
    Ok(parse_list(&String::from_utf8_lossy(&output.stderr)))
}

fn parse_list(text: &str) -> Vec<Endpoint> {
    let quoted = |line: &str| Some(line.split_once('"')?.1.rsplit_once('"')?.0.to_string());
    let lines: Vec<_> = text.lines().collect();
    lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.trim_end().ends_with("(video)"))
        .filter_map(|(i, line)| {
            let name = quoted(line)?;
            let id = lines.get(i + 1).filter(|l| l.contains("Alternative name")).and_then(|l| quoted(l)).unwrap_or_else(|| name.clone());
            Some(Endpoint { id, name })
        })
        .collect()
}

#[derive(Debug, PartialEq)]
struct Mode {
    codec: Option<String>,
    width: u32,
    height: u32,
    fps: f64,
}

fn parse_modes(text: &str) -> Vec<Mode> {
    text.lines()
        .filter_map(|line| {
            let (kind, sizes) = line.split_once(" min s=")?;
            let (slowest, fastest) = sizes.split_once(" max s=")?;
            let part = |text: &str| {
                let (size, fps) = text.split_once(" fps=")?;
                let (w, h) = size.split_once('x')?;
                Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?, fps.split_whitespace().next()?.parse::<f64>().ok()?))
            };
            let ((_, _, low), (width, height, high)) = (part(slowest)?, part(fastest)?);
            let codec = kind.rsplit_once("vcodec=").map(|(_, codec)| codec.trim().to_string());
            Some(Mode { codec, width, height, fps: 30f64.clamp(low.min(high), high) })
        })
        .collect()
}

/// Smooth first, then the smallest one that is sharp enough.
fn best_mode(modes: Vec<Mode>) -> Option<Mode> {
    modes.into_iter().min_by_key(|m| {
        let sharp = m.height >= 720;
        let area = (m.width * m.height) as i64;
        (m.fps < 24.0, !sharp, if sharp { area } else { -area })
    })
}

fn open(id: &str, extra: &[&str]) -> Result<Child> {
    let input = format!("video={id}");
    let options = ffmpeg().args(["-f", "dshow", "-list_options", "true", "-i", &input]).output()?;
    let mut command = ffmpeg();
    command.args(["-v", "error", "-f", "dshow", "-rtbufsize", "64M"]);
    if let Some(mode) = best_mode(parse_modes(&String::from_utf8_lossy(&options.stderr))) {
        if let Some(codec) = &mode.codec {
            command.args(["-vcodec", codec]);
        }
        command.args(["-video_size", &format!("{}x{}", mode.width, mode.height), "-framerate", &mode.fps.to_string()]);
    }
    command.args(["-i", &input, "-an", "-vf", "fps=30,scale='min(1280,iw)':-2,vflip,format=bgra"]).args(extra);
    command.args(["-c:v", "bmp", "-f", "image2pipe", "pipe:1"]).stdout(Stdio::piped()).stderr(Stdio::null());
    command.spawn().context("ffmpeg could not start")
}

// ffmpeg writes bitmaps from the bottom up, and flips the picture first to make up for it
fn read_picture(from: &mut impl Read) -> Result<Picture> {
    let mut head = [0; 26];
    from.read_exact(&mut head)?;
    let number = |at: usize| u32::from_le_bytes(head[at..at + 4].try_into().unwrap());
    let (size, start, width, height) = (number(2) as usize, number(10) as usize, number(18), number(22));
    if &head[..2] != b"BM" || size > LARGEST || start < head.len() || size != start + (width * height * 4) as usize {
        bail!("the camera sent something unknown");
    }
    from.read_exact(&mut vec![0; start - head.len()])?;
    let mut pixels = vec![0; size - start];
    from.read_exact(&mut pixels)?;
    // most cameras leave the alpha empty
    pixels.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    Ok(Picture { width, height, pixels })
}

pub fn snapshot(id: &str) -> Result<Picture> {
    let mut child = open(id, &["-frames:v", "1"])?;
    let (done, output) = (Arc::new(AtomicBool::new(false)), child.stdout.take().unwrap());
    let child = Arc::new(Mutex::new(child));
    {
        let (done, child, asked) = (done.clone(), child.clone(), Instant::now());
        thread::spawn(move || {
            while !done.load(Ordering::Relaxed) && asked.elapsed() < Duration::from_secs(10) {
                thread::sleep(Duration::from_millis(100));
            }
            let _ = child.lock().kill();
        });
    }
    let picture = read_picture(&mut BufReader::new(output)).map_err(|_| anyhow::anyhow!("the camera did not send a picture, another app may be using it"));
    done.store(true, Ordering::Relaxed);
    let _ = child.lock().wait();
    picture
}

pub struct Camera {
    pub canvas: Arc<Canvas>,
    child: Arc<Mutex<Option<Child>>>,
    stop: Arc<AtomicBool>,
}

impl Camera {
    pub fn start(id: &str) -> Self {
        let camera = Self { canvas: Arc::default(), child: Arc::default(), stop: Arc::default() };
        let (canvas, child, stop, id) = (camera.canvas.clone(), camera.child.clone(), camera.stop.clone(), id.to_string());
        let _ = thread::Builder::new().name("webcam".into()).spawn(move || {
            let mut complained = false;
            while !stop.load(Ordering::Relaxed) {
                if let Err(e) = watch(&id, &canvas, &child, &stop) {
                    if !complained && !stop.load(Ordering::Relaxed) {
                        log::warn!("the webcam stopped: {e:#}");
                        complained = true;
                    }
                }
                canvas.clear();
                for _ in 0..30 {
                    if !stop.load(Ordering::Relaxed) {
                        thread::sleep(Duration::from_millis(100));
                    }
                }
            }
        });
        camera
    }
}

fn watch(id: &str, canvas: &Canvas, slot: &Mutex<Option<Child>>, stop: &AtomicBool) -> Result<()> {
    let mut child = open(id, &[])?;
    let mut output = BufReader::with_capacity(1 << 20, child.stdout.take().unwrap());
    *slot.lock() = Some(child);
    let result = loop {
        if stop.load(Ordering::Relaxed) {
            break Ok(());
        }
        match read_picture(&mut output) {
            Ok(picture) => canvas.show(picture),
            Err(e) if e.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == ErrorKind::UnexpectedEof) => break Err(e.context("it sends nothing, another app may be using it")),
            Err(e) => break Err(e),
        }
    };
    if let Some(mut child) = slot.lock().take() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

impl Drop for Camera {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(child) = self.child.lock().as_mut() {
            let _ = child.kill();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cameras_are_told_apart_from_microphones() {
        let text = "[in#0 @ 1] \"HD Webcam \"Pro\"\" (video)\n[in#0 @ 1]   Alternative name \"@device_pnp_\\\\?\\usb#vid\"\n[in#0 @ 1] \"Mic\" (audio)\n[in#0 @ 1]   Alternative name \"@device_cm\"\n";
        let found = parse_list(text);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].id.as_str(), found[0].name.as_str()), ("@device_pnp_\\\\?\\usb#vid", "HD Webcam \"Pro\""));
    }

    #[test]
    fn the_smoothest_sharp_mode_wins() {
        let text = "[in#0]   pixel_format=yuyv422  min s=640x480 fps=5 max s=640x480 fps=30\n[in#0]   pixel_format=yuyv422  min s=1280x720 fps=5 max s=1280x720 fps=10\n[in#0]   vcodec=mjpeg  min s=1920x1080 fps=5 max s=1920x1080 fps=30\n[in#0]   vcodec=mjpeg  min s=1280x720 fps=5 max s=1280x720 fps=60 (tv, bt470bg)\n";
        assert_eq!(best_mode(parse_modes(text)), Some(Mode { codec: Some("mjpeg".into()), width: 1280, height: 720, fps: 30.0 }));
        let only = "[in#0]   pixel_format=nv12  min s=1920x1080 fps=60.0002 max s=1920x1080 fps=60.0002\n";
        assert_eq!(best_mode(parse_modes(only)).unwrap().fps, 60.0002);
        assert_eq!(best_mode(parse_modes("nothing")), None);
    }

    #[test]
    fn a_picture_that_is_cut_off_is_refused() {
        let mut file = b"BM".to_vec();
        file.extend((54u32 + 16).to_le_bytes());
        file.extend([0; 4]);
        file.extend(54u32.to_le_bytes());
        file.extend(40u32.to_le_bytes());
        file.extend(2u32.to_le_bytes());
        file.extend(2u32.to_le_bytes());
        file.resize(54, 0);
        file.extend([9; 16]);
        let picture = read_picture(&mut file.as_slice()).unwrap();
        assert_eq!((picture.width, picture.height, &picture.pixels[..4]), (2, 2, &[9, 9, 9, 255][..]));
        assert!(read_picture(&mut &file[..60]).is_err());
    }
}
