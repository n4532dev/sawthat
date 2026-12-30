use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use crossbeam_channel::{bounded, unbounded, Receiver, Sender, TryRecvError};
use windows::core::{factory, Interface};
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{HANDLE, HWND, POINT, RECT};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::{ClientToScreen, DeleteObject, MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Threading::{
    CreateWaitableTimerExW, SetThreadPriority, SetWaitableTimer, WaitForSingleObject, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, GetCurrentThread,
    THREAD_PRIORITY_HIGHEST, TIMER_ALL_ACCESS,
};
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::av::{Frame, FramePool};
use super::clock::{self, SECOND};
use super::layers::{Layer, Painter};
use super::mirror::Mirror;
use crate::devices;

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Display(String),
    Window(isize),
    Nothing,
}

#[derive(Clone)]
pub struct Gpu {
    pub device: ID3D11Device,
    pub vendor: u32,
    pub(super) context: ID3D11DeviceContext,
    luid: (u32, i32),
}

impl Gpu {
    fn create(target: &Target) -> Result<Self> {
        let wanted = match target {
            Target::Display(name) => Some(name.clone()),
            Target::Window(hwnd) => unsafe { devices::monitor_name(MonitorFromWindow(HWND(*hwnd as _), MONITOR_DEFAULTTONEAREST)) }.map(|(n, _)| n),
            Target::Nothing => None,
        };
        let outputs = devices::outputs()?;
        let (adapter, _, _) = outputs
            .iter()
            .find(|(_, _, d)| Some(&d.id) == wanted.as_ref())
            .or_else(|| outputs.iter().find(|(_, _, d)| d.primary))
            .or(outputs.first())
            .ok_or_else(|| anyhow!("no display is connected"))?;
        let desc = unsafe { adapter.GetDesc1()? };
        let (mut device, mut context) = (None, None);
        unsafe {
            D3D11CreateDevice(
                adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        let (device, context) = (device.unwrap(), context.unwrap());
        unsafe {
            let _ = device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            let _ = device.cast::<IDXGIDevice>()?.SetGPUThreadPriority(7);
        }
        Ok(Self { device, context, vendor: desc.VendorId, luid: (desc.AdapterLuid.LowPart, desc.AdapterLuid.HighPart) })
    }

    pub(super) fn texture(&self, width: u32, height: u32) -> Result<ID3D11Texture2D> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: D3D11_RESOURCE_MISC_GDI_COMPATIBLE.0 as u32,
        };
        let mut texture = None;
        unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut texture))? };
        Ok(texture.unwrap())
    }
}

pub struct FrameMsg {
    pub frame: Frame,
    pub pts: i64,
    pub key: bool,
}

pub struct Stream {
    pub target: Target,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub cursor: bool,
    pub live: bool,
    pub fill: bool,
    pub start: i64,
    pub pool: FramePool,
    pub frames: Sender<FrameMsg>,
    pub dropped: Arc<AtomicU64>,
}

enum Command {
    Gpu(Target, Sender<Result<Gpu>>),
    Add(u64, Stream),
    Retarget(u64, Target),
    Decorate(u64, Vec<Layer>),
    Remove(u64, Sender<()>),
}

fn commands() -> &'static Sender<Command> {
    static ENGINE: OnceLock<Sender<Command>> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let (tx, rx) = unbounded();
        thread::Builder::new().name("capture".into()).spawn(move || run(rx)).unwrap();
        tx
    })
}

pub fn gpu(target: &Target) -> Result<Gpu> {
    let (tx, rx) = bounded(1);
    commands().send(Command::Gpu(target.clone(), tx))?;
    rx.recv()?
}

pub struct StreamHandle(u64);

pub fn add(stream: Stream) -> StreamHandle {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let _ = commands().send(Command::Add(id, stream));
    StreamHandle(id)
}

impl StreamHandle {
    pub fn retarget(&self, target: Target) {
        let _ = commands().send(Command::Retarget(self.0, target));
    }

    pub fn decorate(&self, layers: Vec<Layer>) {
        let _ = commands().send(Command::Decorate(self.0, layers));
    }
}

impl Drop for StreamHandle {
    fn drop(&mut self) {
        let (tx, rx) = bounded(1);
        if commands().send(Command::Remove(self.0, tx)).is_ok() {
            let _ = rx.recv_timeout(Duration::from_secs(2));
        }
    }
}

pub fn target_size(target: &Target) -> Option<(u32, u32)> {
    match target {
        Target::Display(name) => devices::displays().into_iter().find(|d| d.id == *name || name.is_empty()).map(|d| (d.width, d.height)),
        Target::Window(hwnd) => {
            let mut rect = RECT::default();
            unsafe { GetClientRect(HWND(*hwnd as _), &mut rect).ok()? };
            (rect.right > 0 && rect.bottom > 0).then_some((rect.right as u32, rect.bottom as u32))
        }
        Target::Nothing => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum SourceKey {
    Duplication(String),
    Monitor(String),
    Window(isize),
}

struct Active {
    stream: Stream,
    key: Option<SourceKey>,
    resolved: i64,
    foreground: isize,
    last_pts: i64,
    sent_pts: i64,
    scaler: Option<Scaler>,
    layers: Vec<Layer>,
    stage: Option<Stage>,
}

/// The finished picture with its layers, on its way to the encoder.
struct Stage {
    texture: ID3D11Texture2D,
    painter: Painter,
    scaler: Scaler,
}

impl Stage {
    fn new(gpu: &Gpu, stream: &Stream) -> Result<Self> {
        let texture = gpu.texture(stream.width, stream.height)?;
        let painter = Painter::new(gpu, &texture, stream.width, stream.height)?;
        Ok(Self { texture, painter, scaler: Scaler::new(gpu, stream.width, stream.height, stream.fill, true)? })
    }

    fn compose(&mut self, gpu: &Gpu, image: Option<(&ID3D11Texture2D, u32, u32)>, layers: &[Layer]) -> Result<()> {
        self.scaler.convert(gpu, image, &self.texture, 0)?;
        self.painter.draw(layers)
    }
}

fn run(rx: Receiver<Command>) {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    }
    let timer = unsafe { CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0) }.unwrap_or_default();
    let mut gpu: Option<Gpu> = None;
    let mut streams: HashMap<u64, Active> = HashMap::new();
    let mut sources: HashMap<SourceKey, Source> = HashMap::new();
    let mut idle_since = clock::now();

    loop {
        let command = if streams.is_empty() {
            sources.clear();
            if gpu.is_some() && clock::now() - idle_since > 5 * SECOND {
                gpu = None;
            }
            let wait = if gpu.is_some() { Duration::from_secs(1) } else { Duration::from_secs(3600) };
            match rx.recv_timeout(wait) {
                Ok(command) => Some(command),
                Err(e) if e.is_timeout() => None,
                Err(_) => return,
            }
        } else {
            match rx.try_recv() {
                Ok(command) => Some(command),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => return,
            }
        };

        match command {
            Some(Command::Gpu(target, reply)) => {
                idle_since = clock::now();
                let lost = gpu.as_ref().is_some_and(|g| unsafe { g.device.GetDeviceRemovedReason() }.is_err());
                if gpu.is_none() || streams.is_empty() || lost {
                    sources.clear();
                    let created = Gpu::create(&target);
                    gpu = created.as_ref().ok().cloned();
                    let _ = reply.send(created);
                } else {
                    let _ = reply.send(gpu.clone().ok_or_else(|| anyhow!("no gpu")));
                }
                continue;
            }
            Some(Command::Add(id, stream)) => {
                streams.insert(id, Active { stream, key: None, resolved: 0, foreground: 0, last_pts: -1, sent_pts: -1, scaler: None, layers: Vec::new(), stage: None });
                continue;
            }
            Some(Command::Retarget(id, target)) => {
                if let Some(active) = streams.get_mut(&id) {
                    active.stream.target = target;
                    active.key = None;
                    active.resolved = 0;
                }
                continue;
            }
            Some(Command::Decorate(id, layers)) => {
                if let Some(active) = streams.get_mut(&id) {
                    active.layers = layers;
                }
                continue;
            }
            Some(Command::Remove(id, reply)) => {
                streams.remove(&id);
                idle_since = clock::now();
                let _ = reply.send(());
                continue;
            }
            None => {}
        }

        let Some(gpu) = &gpu else { continue };
        let Some(due) = streams.values().map(|a| a.stream.start + (a.last_pts + 1) * SECOND / a.stream.fps as i64).min() else { continue };
        sleep_until(timer, due);
        tick(gpu, &mut streams, &mut sources);
    }
}

fn sleep_until(timer: HANDLE, due: i64) {
    let wait = (due - clock::now()).min(SECOND / 20);
    if wait <= 0 {
        return;
    }
    unsafe {
        if SetWaitableTimer(timer, &-wait, 0, None, None, false).is_ok() {
            WaitForSingleObject(timer, 100);
        } else {
            thread::sleep(Duration::from_micros(wait as u64 / 10));
        }
    }
}

fn tick(gpu: &Gpu, streams: &mut HashMap<u64, Active>, sources: &mut HashMap<SourceKey, Source>) {
    let now = clock::now();
    let foreground = unsafe { GetForegroundWindow() }.0 as isize;
    for source in sources.values_mut() {
        source.polled = false;
    }

    for active in streams.values_mut() {
        let pts = (now - active.stream.start) * active.stream.fps as i64 / SECOND;
        if now < active.stream.start || pts <= active.last_pts {
            continue;
        }
        if let Target::Window(raw) = active.stream.target {
            let hwnd = HWND(raw as _);
            if !devices::window_exists(raw) {
                if active.stream.live {
                    active.stream.target = Target::Nothing;
                    active.key = None;
                } else {
                    active.last_pts = pts;
                    continue;
                }
            } else if unsafe { IsIconic(hwnd) }.as_bool() {
                active.key = Some(SourceKey::Window(raw));
                active.resolved = 0;
            }
        }
        if now - active.resolved > SECOND / 10 || foreground != active.foreground {
            active.resolved = now;
            active.foreground = foreground;
            if let Some(key) = resolve(gpu, &active.stream.target, sources) {
                active.key = Some(key);
            }
        }
        active.last_pts = pts;

        let source = active.key.as_ref().map(|key| {
            let source = sources.entry(key.clone()).or_insert_with(|| Source::new(key.clone()));
            source.used = now;
            source.poll(gpu, now);
            source
        });
        if let Err(e) = submit(gpu, active, source, pts) {
            if active.stream.dropped.fetch_add(1, Ordering::Relaxed) == 0 {
                log::warn!("dropped a frame: {e:#}");
            }
        }
    }
    sources.retain(|_, s| now - s.used < 2 * SECOND);
}

fn submit(gpu: &Gpu, active: &mut Active, source: Option<&mut Source>, pts: i64) -> Result<()> {
    let stream = &active.stream;
    if stream.frames.is_full() {
        bail!("the encoder is behind");
    }
    let fps = stream.fps as i64;
    let image = source.and_then(|s| s.image(gpu, stream.cursor));
    let first = active.sent_pts < 0;
    if image.is_none() && !stream.live && pts - active.sent_pts < if first { fps * 2 } else { fps / 2 } {
        return Ok(());
    }
    let pts = if first { 0 } else { pts };
    let (frame, texture, index) = stream.pool.get().context("no free gpu frame")?;
    if active.scaler.is_none() {
        active.scaler = Some(Scaler::new(gpu, stream.width, stream.height, stream.fill, false)?);
    }
    let scaler = active.scaler.as_mut().unwrap();
    let image = image.as_ref().map(|(t, w, h)| (t, *w, *h));
    if active.layers.is_empty() {
        scaler.convert(gpu, image, &texture, index)?;
    } else {
        if active.stage.is_none() {
            active.stage = Some(Stage::new(gpu, stream)?);
        }
        let stage = active.stage.as_mut().unwrap();
        if let Err(e) = stage.compose(gpu, image, &active.layers) {
            active.stage = None;
            return Err(e);
        }
        scaler.convert(gpu, Some((&stage.texture, stream.width, stream.height)), &texture, index)?;
    }
    let group = if stream.live { fps * 2 } else { fps };
    let key = first || pts / group != active.sent_pts / group;
    stream.frames.try_send(FrameMsg { frame, pts, key }).map_err(|_| anyhow!("the encoder is behind"))?;
    active.sent_pts = pts;
    Ok(())
}

fn resolve(gpu: &Gpu, target: &Target, sources: &HashMap<SourceKey, Source>) -> Option<SourceKey> {
    let duplicates = |name: &String| {
        let failing = sources.get(&SourceKey::Duplication(name.clone())).is_some_and(|s| s.failures > 5);
        !failing && can_duplicate(gpu, name)
    };
    let monitor = |name: String| if duplicates(&name) { SourceKey::Duplication(name) } else { SourceKey::Monitor(name) };
    match target {
        Target::Display(name) if name.is_empty() => Some(monitor(devices::displays().first()?.id.clone())),
        Target::Display(name) => Some(monitor(name.clone())),
        Target::Window(raw) => unsafe {
            let hwnd = HWND(*raw as _);
            if IsIconic(hwnd).as_bool() {
                return None;
            }
            let (origin, size) = client_area(hwnd)?;
            let (name, screen) = devices::monitor_name(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST))?;
            let covers = origin.x <= screen.left && origin.y <= screen.top && origin.x + size.0 >= screen.right && origin.y + size.1 >= screen.bottom;
            if covers && is_unobstructed(hwnd, screen) && duplicates(&name) {
                return Some(SourceKey::Duplication(name));
            }
            Some(SourceKey::Window(*raw))
        },
        Target::Nothing => None,
    }
}

fn client_area(hwnd: HWND) -> Option<(POINT, (i32, i32))> {
    let mut client = RECT::default();
    let mut origin = POINT::default();
    unsafe {
        GetClientRect(hwnd, &mut client).ok()?;
        let _ = ClientToScreen(hwnd, &mut origin);
    }
    Some((origin, (client.right, client.bottom)))
}

fn can_duplicate(gpu: &Gpu, name: &str) -> bool {
    find_output(gpu, name).is_some_and(|output| unsafe {
        output.GetDesc().is_ok_and(|d| d.Rotation == DXGI_MODE_ROTATION_IDENTITY || d.Rotation == DXGI_MODE_ROTATION_UNSPECIFIED)
    })
}

fn find_output(gpu: &Gpu, name: &str) -> Option<IDXGIOutput1> {
    unsafe {
        let adapter = gpu.device.cast::<IDXGIDevice>().ok()?.GetAdapter().ok()?;
        debug_assert_eq!(adapter.GetDesc().ok().map(|d| (d.AdapterLuid.LowPart, d.AdapterLuid.HighPart)), Some(gpu.luid));
        (0..)
            .map_while(|i| adapter.EnumOutputs(i).ok())
            .find(|o| o.GetDesc().is_ok_and(|d| devices::wide_to_string(&d.DeviceName) == name))
            .and_then(|o| o.cast().ok())
    }
}

unsafe fn is_unobstructed(hwnd: HWND, screen: RECT) -> bool {
    let (w, h) = (screen.right - screen.left, screen.bottom - screen.top);
    [(2, 2), (4, 4), (4, 1), (1, 4), (1, 1)].iter().all(|&(x, y)| {
        let point = POINT { x: screen.left + w * x / 5 + w / 10, y: screen.top + h * y / 5 + h / 10 };
        let above = GetAncestor(WindowFromPoint(point), GA_ROOT);
        above == hwnd || GetAncestor(hwnd, GA_ROOT) == above
    })
}

enum Backend {
    Duplication(IDXGIOutputDuplication),
    Capture { pool: Direct3D11CaptureFramePool, session: GraphicsCaptureSession, device: IDirect3DDevice, size: (i32, i32), mirror: Option<Mirror> },
}

impl Drop for Backend {
    fn drop(&mut self) {
        if let Backend::Capture { pool, session, .. } = self {
            let _ = session.Close();
            let _ = pool.Close();
        }
    }
}

struct Source {
    key: SourceKey,
    backend: Option<Backend>,
    failures: u32,
    retry_at: i64,
    used: i64,
    polled: bool,
    fresh: bool,
    screen: Option<(ID3D11Texture2D, u32, u32)>,
    composed: Option<(ID3D11Texture2D, u32, u32)>,
    origin: POINT,
    cursor: Option<(HCURSOR, POINT)>,
}

impl Source {
    fn new(key: SourceKey) -> Self {
        Self {
            key,
            backend: None,
            failures: 0,
            retry_at: 0,
            used: 0,
            polled: false,
            fresh: false,
            screen: None,
            composed: None,
            origin: POINT::default(),
            cursor: None,
        }
    }

    fn poll(&mut self, gpu: &Gpu, now: i64) {
        if self.polled {
            return;
        }
        self.polled = true;
        if self.backend.is_none() {
            if now < self.retry_at {
                return;
            }
            match self.open(gpu) {
                Ok(backend) => {
                    self.backend = Some(backend);
                    self.fresh = true;
                }
                Err(e) => {
                    if self.failures == 0 {
                        log::warn!("capture of {:?} is unavailable: {e:#}", self.key);
                    }
                    self.failures += 1;
                    self.retry_at = now + SECOND / 4;
                    return;
                }
            }
        }
        match self.grab(gpu) {
            Ok(true) => self.failures = 0,
            Ok(false) => {}
            Err(e) => {
                log::info!("capture of {:?} restarts: {e:#}", self.key);
                self.backend = None;
            }
        }
    }

    fn open(&mut self, gpu: &Gpu) -> Result<Backend> {
        unsafe {
            match &self.key {
                SourceKey::Duplication(name) => {
                    let output = find_output(gpu, name).ok_or_else(|| anyhow!("display is gone"))?;
                    let rect = output.GetDesc()?.DesktopCoordinates;
                    self.origin = POINT { x: rect.left, y: rect.top };
                    Ok(Backend::Duplication(output.DuplicateOutput(&gpu.device)?))
                }
                SourceKey::Monitor(name) => {
                    let outputs = devices::outputs()?;
                    let (_, output, _) = outputs.iter().find(|(_, _, d)| d.id == *name).ok_or_else(|| anyhow!("display is gone"))?;
                    let monitor = output.GetDesc()?.Monitor;
                    start_capture(gpu, factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForMonitor(monitor)?, None)
                }
                SourceKey::Window(hwnd) => {
                    let game = HWND(*hwnd as _);
                    let (_, size) = client_area(game).filter(|(_, size)| size.0 > 0 && size.1 > 0).context("the window has no size")?;
                    let mirror = Mirror::new(game, size)?;
                    let item = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForWindow(mirror.hwnd)?;
                    mirror.conceal();
                    start_capture(gpu, item, Some(mirror))
                }
            }
        }
    }

    fn grab(&mut self, gpu: &Gpu) -> Result<bool> {
        match self.backend.as_mut().unwrap() {
            Backend::Duplication(duplication) => unsafe {
                let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
                let mut resource = None;
                match duplication.AcquireNextFrame(0, &mut info, &mut resource) {
                    Ok(()) => {}
                    Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(false),
                    Err(e) => return Err(e.into()),
                }
                let copied = if self.fresh || info.LastPresentTime != 0 {
                    let texture: ID3D11Texture2D = resource.unwrap().cast()?;
                    copy_to(gpu, &mut self.screen, &texture, None)
                } else {
                    Ok(())
                };
                let _ = duplication.ReleaseFrame();
                copied?;
            },
            Backend::Capture { pool, device, size, mirror, .. } => {
                if let (Some(mirror), SourceKey::Window(hwnd)) = (mirror.as_mut(), &self.key) {
                    if let Some((origin, size)) = client_area(HWND(*hwnd as _)) {
                        self.origin = origin;
                        mirror.resize(size)?;
                    }
                }
                let mut latest = None;
                while let Ok(frame) = pool.TryGetNextFrame() {
                    latest = Some(frame);
                }
                let Some(frame) = latest else { return Ok(false) };
                let content = match mirror {
                    Some(mirror) => SizeInt32 { Width: mirror.size.0, Height: mirror.size.1 },
                    None => frame.ContentSize()?,
                };
                let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
                let texture: ID3D11Texture2D = unsafe { access.GetInterface()? };
                let visible = (content.Width.min(size.0).max(1) as u32, content.Height.min(size.1).max(1) as u32);
                copy_to(gpu, &mut self.screen, &texture, Some(visible))?;
                let _ = frame.Close();
                if (content.Width, content.Height) != *size && content.Width > 0 && content.Height > 0 {
                    *size = (content.Width, content.Height);
                    pool.Recreate(&*device, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, content)?;
                }
            }
        }
        self.fresh = false;
        Ok(true)
    }

    fn image(&mut self, gpu: &Gpu, cursor: bool) -> Option<(ID3D11Texture2D, u32, u32)> {
        let screen = self.screen.clone()?;
        if !cursor || matches!(self.key, SourceKey::Monitor(_)) {
            return Some(screen);
        }
        Some(self.draw_cursor(gpu, &screen).ok().flatten().unwrap_or(screen))
    }

    fn draw_cursor(&mut self, gpu: &Gpu, screen: &(ID3D11Texture2D, u32, u32)) -> Result<Option<(ID3D11Texture2D, u32, u32)>> {
        unsafe {
            let mut info = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
            GetCursorInfo(&mut info)?;
            if info.flags != CURSOR_SHOWING || info.hCursor.is_invalid() {
                return Ok(None);
            }
            if let SourceKey::Window(game) = self.key {
                if GetAncestor(WindowFromPoint(info.ptScreenPos), GA_ROOT).0 as isize != game {
                    return Ok(None);
                }
            }
            let hotspot = match self.cursor {
                Some((known, hotspot)) if known == info.hCursor => hotspot,
                _ => {
                    let mut icon = ICONINFO::default();
                    GetIconInfo(info.hCursor.into(), &mut icon)?;
                    let _ = DeleteObject(icon.hbmColor.into());
                    let _ = DeleteObject(icon.hbmMask.into());
                    let hotspot = POINT { x: icon.xHotspot as i32, y: icon.yHotspot as i32 };
                    self.cursor = Some((info.hCursor, hotspot));
                    hotspot
                }
            };
            let x = info.ptScreenPos.x - self.origin.x - hotspot.x;
            let y = info.ptScreenPos.y - self.origin.y - hotspot.y;
            if x < -256 || y < -256 || x > screen.1 as i32 || y > screen.2 as i32 {
                return Ok(None);
            }
            copy_to(gpu, &mut self.composed, &screen.0, None)?;
            let composed = self.composed.clone().unwrap();
            let surface: IDXGISurface1 = composed.0.cast()?;
            let dc = surface.GetDC(false)?;
            let _ = DrawIconEx(dc, x, y, info.hCursor.into(), 0, 0, 0, None, DI_NORMAL);
            surface.ReleaseDC(None)?;
            Ok(Some(composed))
        }
    }
}

fn copy_to(gpu: &Gpu, slot: &mut Option<(ID3D11Texture2D, u32, u32)>, from: &ID3D11Texture2D, visible: Option<(u32, u32)>) -> Result<()> {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { from.GetDesc(&mut desc) };
    let (width, height) = visible.map_or((desc.Width, desc.Height), |(w, h)| (w.min(desc.Width), h.min(desc.Height)));
    if slot.as_ref().is_none_or(|(_, w, h)| (*w, *h) != (width, height)) {
        *slot = Some((gpu.texture(width, height)?, width, height));
    }
    let area = D3D11_BOX { left: 0, top: 0, front: 0, right: width, bottom: height, back: 1 };
    unsafe { gpu.context.CopySubresourceRegion(&slot.as_ref().unwrap().0, 0, 0, 0, 0, from, 0, Some(&area)) };
    Ok(())
}

fn start_capture(gpu: &Gpu, item: GraphicsCaptureItem, mirror: Option<Mirror>) -> Result<Backend> {
    let device: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&gpu.device.cast::<IDXGIDevice>()?)? }.cast()?;
    let size = match &mirror {
        Some(mirror) => SizeInt32 { Width: mirror.size.0, Height: mirror.size.1 },
        None => item.Size()?,
    };
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size)?;
    let session = pool.CreateCaptureSession(&item)?;
    let _ = session.SetIsBorderRequired(false);
    session.StartCapture()?;
    Ok(Backend::Capture { pool, session, device, size: (size.Width, size.Height), mirror })
}

struct Scaler {
    video: ID3D11VideoDevice,
    context: ID3D11VideoContext1,
    width: u32,
    height: u32,
    fill: bool,
    rgb: bool,
    processor: Option<(u32, u32, ID3D11VideoProcessorEnumerator, ID3D11VideoProcessor)>,
    blank: Option<ID3D11Texture2D>,
}

impl Scaler {
    fn new(gpu: &Gpu, width: u32, height: u32, fill: bool, rgb: bool) -> Result<Self> {
        Ok(Self { video: gpu.device.cast()?, context: gpu.context.cast()?, width, height, fill, rgb, processor: None, blank: None })
    }

    fn convert(&mut self, gpu: &Gpu, image: Option<(&ID3D11Texture2D, u32, u32)>, output: &ID3D11Texture2D, slice: u32) -> Result<()> {
        let blank;
        let (input, width, height) = match image {
            Some(image) => image,
            None => {
                if self.blank.is_none() {
                    self.blank = Some(gpu.texture(64, 64)?);
                }
                blank = self.blank.clone().unwrap();
                (&blank, 64, 64)
            }
        };
        if self.processor.as_ref().is_none_or(|(w, h, ..)| (*w, *h) != (width, height)) {
            self.rebuild(width, height)?;
        }
        let (_, _, enumerator, processor) = self.processor.as_ref().unwrap();

        let whole = RECT { left: 0, top: 0, right: width as i32, bottom: height as i32 };
        let source = if self.fill { middle(whole, self.width, self.height) } else { whole };
        let target = fit(source, self.width, self.height);

        unsafe {
            let input_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                FourCC: 0,
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: 0 } },
            };
            let mut input_view = None;
            self.video.CreateVideoProcessorInputView(input, enumerator, &input_desc, Some(&mut input_view))?;

            let mut texture = D3D11_TEXTURE2D_DESC::default();
            output.GetDesc(&mut texture);
            let output_desc = if texture.ArraySize > 1 {
                D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                    ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2DARRAY,
                    Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                        Texture2DArray: D3D11_TEX2D_ARRAY_VPOV { MipSlice: 0, FirstArraySlice: slice, ArraySize: 1 },
                    },
                }
            } else {
                D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                    ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 } },
                }
            };
            let mut output_view = None;
            self.video.CreateVideoProcessorOutputView(output, enumerator, &output_desc, Some(&mut output_view))?;

            self.context.VideoProcessorSetStreamSourceRect(processor, 0, true, Some(&source));
            self.context.VideoProcessorSetStreamDestRect(processor, 0, true, Some(&target));
            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM { Enable: true.into(), pInputSurface: ManuallyDrop::new(input_view), ..Default::default() };
            let done = self.context.VideoProcessorBlt(processor, output_view.as_ref().unwrap(), 0, std::slice::from_ref(&stream));
            ManuallyDrop::drop(&mut stream.pInputSurface);
            done?;
        }
        Ok(())
    }

    fn rebuild(&mut self, width: u32, height: u32) -> Result<()> {
        let rate = DXGI_RATIONAL { Numerator: 60, Denominator: 1 };
        let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: width,
            InputHeight: height,
            OutputFrameRate: rate,
            OutputWidth: self.width,
            OutputHeight: self.height,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };
        unsafe {
            let enumerator = self.video.CreateVideoProcessorEnumerator(&desc)?;
            let processor = self.video.CreateVideoProcessor(&enumerator, 0)?;
            self.context.VideoProcessorSetStreamColorSpace1(&processor, 0, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            let colors = if self.rgb { DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709 } else { DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709 };
            self.context.VideoProcessorSetOutputColorSpace1(&processor, colors);
            self.context.VideoProcessorSetStreamFrameFormat(&processor, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            self.context.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            let black = D3D11_VIDEO_COLOR { Anonymous: D3D11_VIDEO_COLOR_0 { RGBA: D3D11_VIDEO_COLOR_RGBA { R: 0.0, G: 0.0, B: 0.0, A: 1.0 } } };
            self.context.VideoProcessorSetOutputBackgroundColor(&processor, false, &black);
            self.processor = Some((width, height, enumerator, processor));
        }
        Ok(())
    }
}

fn fit(source: RECT, width: u32, height: u32) -> RECT {
    let (sw, sh) = ((source.right - source.left) as f64, (source.bottom - source.top) as f64);
    let scale = (width as f64 / sw).min(height as f64 / sh);
    let snap = |v: f64, limit: u32| if (limit as f64 - v).abs() < 4.0 { limit as i32 } else { (v / 2.0).round() as i32 * 2 };
    let (w, h) = (snap(sw * scale, width), snap(sh * scale, height));
    let (left, top) = ((width as i32 - w) / 2, (height as i32 - h) / 2);
    RECT { left, top, right: left + w, bottom: top + h }
}

fn middle(source: RECT, width: u32, height: u32) -> RECT {
    let (sw, sh) = (source.right, source.bottom);
    let w = (sh as i64 * width as i64 / height as i64).min(sw as i64) as i32 & !1;
    let h = (sw as i64 * height as i64 / width as i64).min(sh as i64) as i32 & !1;
    let (left, top) = ((sw - w) / 2, (sh - h) / 2);
    RECT { left, top, right: left + w, bottom: top + h }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_letterboxes_and_fills() {
        let full = |w, h| RECT { left: 0, top: 0, right: w, bottom: h };
        assert_eq!(fit(full(2560, 1440), 1920, 1080), full(1920, 1080));
        assert_eq!(fit(full(1280, 1024), 1920, 1080), RECT { left: 285, top: 0, right: 1635, bottom: 1080 });
        assert_eq!(fit(full(1366, 768), 1280, 720), full(1280, 720));
    }

    #[test]
    fn a_tall_picture_is_cut_from_the_middle() {
        let full = |w, h| RECT { left: 0, top: 0, right: w, bottom: h };
        assert_eq!(middle(full(1920, 1080), 1080, 1920), RECT { left: 657, top: 0, right: 1263, bottom: 1080 });
        assert_eq!(middle(full(1080, 1920), 1920, 1080), RECT { left: 0, top: 657, right: 1080, bottom: 1263 });
        assert_eq!(middle(full(1920, 1080), 1280, 720), full(1920, 1080));
    }
}
