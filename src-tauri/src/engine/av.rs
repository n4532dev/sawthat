use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;
use std::ptr::{self, NonNull};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use anyhow::{anyhow, bail, Result};
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};

pub const AUDIO_FRAME: usize = 1024;

extern "C" {
    fn zy_quiet();
    fn zy_video_open(name: *const c_char, device: *mut c_void, width: c_int, height: c_int, fps: c_int, bitrate: i64, live: c_int) -> *mut c_void;
    fn zy_video_close(v: *mut c_void);
    fn zy_video_frame(v: *mut c_void, texture: *mut *mut c_void, index: *mut c_int) -> *mut c_void;
    fn zy_frame_free(frame: *mut c_void);
    fn zy_video_send(v: *mut c_void, frame: *mut c_void, pts: i64, key: c_int) -> c_int;
    fn zy_video_receive(v: *mut c_void) -> *mut c_void;
    fn zy_video_params(v: *mut c_void) -> *mut c_void;
    fn zy_audio_open(bitrate: i64) -> *mut c_void;
    fn zy_audio_close(a: *mut c_void);
    fn zy_audio_send(a: *mut c_void, stereo: *const f32, pts: i64) -> c_int;
    fn zy_audio_receive(a: *mut c_void) -> *mut c_void;
    fn zy_audio_params(a: *mut c_void) -> *mut c_void;
    fn zy_params_free(p: *mut c_void);
    fn zy_packet_free(pkt: *mut c_void);
    fn zy_packet_pts(pkt: *const c_void) -> i64;
    fn zy_packet_key(pkt: *const c_void) -> c_int;
    fn zy_packet_data(pkt: *const c_void, size: *mut c_int) -> *const u8;
    fn zy_mux_open(path: *const c_char, movflags: *const c_char, params: *const *const c_void, titles: *const *const c_char, count: c_int) -> *mut c_void;
    fn zy_live_open(server: *const c_char, app: *const c_char, key: *const c_char, params: *const *const c_void, count: c_int, stop: *const u8, error: *mut c_int) -> *mut c_void;
    fn zy_error_text(error: c_int, text: *mut c_char, size: c_int);
    fn zy_mux_write(m: *mut c_void, stream: c_int, data: *const u8, size: c_int, pts: i64, duration: i64, key: c_int) -> c_int;
    fn zy_mux_close(m: *mut c_void) -> c_int;
}

pub fn init() {
    unsafe { zy_quiet() }
}

fn error_text(error: c_int) -> String {
    const AVERROR_EXIT: c_int = -i32::from_le_bytes(*b"EXIT");
    if error == AVERROR_EXIT {
        return "the server did not answer".into();
    }
    let mut text = [0; 128];
    let text = unsafe {
        zy_error_text(error, text.as_mut_ptr(), text.len() as c_int);
        CStr::from_ptr(text.as_ptr()).to_string_lossy()
    };
    log::warn!("could not go live: {text} ({error})");
    "could not connect, check the server and the key".into()
}

pub struct Packet(NonNull<c_void>);

unsafe impl Send for Packet {}
unsafe impl Sync for Packet {}

impl Packet {
    pub fn pts(&self) -> i64 {
        unsafe { zy_packet_pts(self.0.as_ptr()) }
    }

    pub fn is_key(&self) -> bool {
        unsafe { zy_packet_key(self.0.as_ptr()) != 0 }
    }

    pub fn data(&self) -> &[u8] {
        let mut size = 0;
        unsafe {
            let data = zy_packet_data(self.0.as_ptr(), &mut size);
            if data.is_null() {
                return &[];
            }
            std::slice::from_raw_parts(data, size as usize)
        }
    }
}

impl Drop for Packet {
    fn drop(&mut self) {
        unsafe { zy_packet_free(self.0.as_ptr()) }
    }
}

pub struct Params(NonNull<c_void>);

unsafe impl Send for Params {}
unsafe impl Sync for Params {}

impl Drop for Params {
    fn drop(&mut self) {
        unsafe { zy_params_free(self.0.as_ptr()) }
    }
}

pub struct Frame(NonNull<c_void>);

unsafe impl Send for Frame {}

impl Drop for Frame {
    fn drop(&mut self) {
        unsafe { zy_frame_free(self.0.as_ptr()) }
    }
}

struct VideoHandle(NonNull<c_void>);

unsafe impl Send for VideoHandle {}
unsafe impl Sync for VideoHandle {}

impl Drop for VideoHandle {
    fn drop(&mut self) {
        unsafe { zy_video_close(self.0.as_ptr()) }
    }
}

#[derive(Clone)]
pub struct FramePool(Arc<VideoHandle>);

impl FramePool {
    pub fn get(&self) -> Option<(Frame, ID3D11Texture2D, u32)> {
        let mut texture = ptr::null_mut();
        let mut index = 0;
        unsafe {
            let frame = Frame(NonNull::new(zy_video_frame(self.0 .0.as_ptr(), &mut texture, &mut index))?);
            let texture = ID3D11Texture2D::from_raw_borrowed(&texture)?.clone();
            Some((frame, texture, index as u32))
        }
    }
}

pub struct VideoEncoder(Arc<VideoHandle>);

impl VideoEncoder {
    pub fn open(name: &str, device: &ID3D11Device, width: u32, height: u32, fps: u32, bitrate: i64, live: bool) -> Result<Self> {
        let cname = CString::new(name)?;
        let raw = unsafe { zy_video_open(cname.as_ptr(), device.as_raw(), width as c_int, height as c_int, fps as c_int, bitrate, live as c_int) };
        let handle = NonNull::new(raw).ok_or_else(|| anyhow!("could not open {name} at {width}x{height}"))?;
        Ok(Self(Arc::new(VideoHandle(handle))))
    }

    pub fn pool(&self) -> FramePool {
        FramePool(self.0.clone())
    }

    pub fn params(&self) -> Params {
        unsafe { Params(NonNull::new_unchecked(zy_video_params(self.0 .0.as_ptr()))) }
    }

    pub fn send(&mut self, frame: Option<&Frame>, pts: i64, key: bool) -> bool {
        let raw = frame.map_or(ptr::null_mut(), |f| f.0.as_ptr());
        unsafe { zy_video_send(self.0 .0.as_ptr(), raw, pts, key as c_int) >= 0 }
    }

    pub fn receive(&mut self) -> Option<Packet> {
        unsafe { NonNull::new(zy_video_receive(self.0 .0.as_ptr())).map(Packet) }
    }
}

pub struct AudioEncoder(NonNull<c_void>);

unsafe impl Send for AudioEncoder {}

impl AudioEncoder {
    pub fn open(bitrate: i64) -> Result<Self> {
        let raw = unsafe { zy_audio_open(bitrate) };
        NonNull::new(raw).map(Self).ok_or_else(|| anyhow!("could not open the aac encoder"))
    }

    pub fn params(&self) -> Params {
        unsafe { Params(NonNull::new_unchecked(zy_audio_params(self.0.as_ptr()))) }
    }

    pub fn send(&mut self, stereo: Option<&[f32]>, pts: i64) -> bool {
        let raw = stereo.map_or(ptr::null(), |s| {
            assert_eq!(s.len(), AUDIO_FRAME * 2);
            s.as_ptr()
        });
        unsafe { zy_audio_send(self.0.as_ptr(), raw, pts) >= 0 }
    }

    pub fn receive(&mut self) -> Option<Packet> {
        unsafe { NonNull::new(zy_audio_receive(self.0.as_ptr())).map(Packet) }
    }
}

impl Drop for AudioEncoder {
    fn drop(&mut self) {
        unsafe { zy_audio_close(self.0.as_ptr()) }
    }
}

pub struct Muxer {
    raw: Option<NonNull<c_void>>,
    _stop: Option<Arc<AtomicBool>>,
}

unsafe impl Send for Muxer {}

impl Muxer {
    pub fn crash_safe(path: &Path, streams: &[(&Params, &str)]) -> Result<Self> {
        Self::open(path, "+hybrid_fragmented+frag_keyframe+negative_cts_offsets", streams)
    }

    pub fn plain(path: &Path, streams: &[(&Params, &str)]) -> Result<Self> {
        Self::open(path, "+faststart", streams)
    }

    fn open(path: &Path, movflags: &str, streams: &[(&Params, &str)]) -> Result<Self> {
        let cpath = CString::new(path.to_string_lossy().as_bytes())?;
        let flags = CString::new(movflags)?;
        let titles = streams.iter().map(|(_, t)| CString::new(*t)).collect::<Result<Vec<_>, _>>()?;
        let title_ptrs: Vec<_> = titles.iter().map(|t| t.as_ptr()).collect();
        let params: Vec<_> = streams.iter().map(|(p, _)| p.0.as_ptr() as *const c_void).collect();
        let raw = unsafe { zy_mux_open(cpath.as_ptr(), flags.as_ptr(), params.as_ptr(), title_ptrs.as_ptr(), streams.len() as c_int) };
        match NonNull::new(raw) {
            Some(raw) => Ok(Self { raw: Some(raw), _stop: None }),
            None => bail!("could not write to {}", path.display()),
        }
    }

    pub fn live(server: &str, app: &str, key: &str, streams: &[&Params], stop: Arc<AtomicBool>) -> Result<Self> {
        let (server, app, key) = (CString::new(server)?, CString::new(app)?, CString::new(key)?);
        let params: Vec<_> = streams.iter().map(|p| p.0.as_ptr() as *const c_void).collect();
        let mut error = 0;
        let raw = unsafe { zy_live_open(server.as_ptr(), app.as_ptr(), key.as_ptr(), params.as_ptr(), params.len() as c_int, stop.as_ptr() as *const u8, &mut error) };
        match NonNull::new(raw) {
            Some(raw) => Ok(Self { raw: Some(raw), _stop: Some(stop) }),
            None => bail!("{}", error_text(error)),
        }
    }

    pub fn write(&mut self, stream: usize, data: &[u8], pts: i64, duration: i64, key: bool) -> bool {
        let Some(raw) = self.raw else { return false };
        unsafe { zy_mux_write(raw.as_ptr(), stream as c_int, data.as_ptr(), data.len() as c_int, pts, duration, key as c_int) >= 0 }
    }

    pub fn finish(mut self) -> bool {
        self.raw.take().is_some_and(|raw| unsafe { zy_mux_close(raw.as_ptr()) >= 0 })
    }
}

impl Drop for Muxer {
    fn drop(&mut self) {
        if let Some(raw) = self.raw.take() {
            unsafe { zy_mux_close(raw.as_ptr()) };
        }
    }
}
