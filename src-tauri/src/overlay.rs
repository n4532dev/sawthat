use std::cell::RefCell;
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmEnableBlurBehindWindow, DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::*;

const SHOW: u32 = WM_APP + 1;
const ENTER: Duration = Duration::from_millis(400);
const STAY: Duration = Duration::from_millis(2600);
const LEAVE: Duration = Duration::from_millis(200);

const SURFACE: u32 = 0x111111;
const LINE: u32 = 0x333333;
const TEXT: u32 = 0xededed;
const MID: u32 = 0x929292;
const ACCENT: u32 = 0x90bce0;

static WINDOW: OnceLock<isize> = OnceLock::new();
static MESSAGE: Mutex<(String, String)> = Mutex::new((String::new(), String::new()));

thread_local! {
    static FONTS: RefCell<Option<(u32, HFONT, HFONT)>> = const { RefCell::new(None) };
    static TOAST: RefCell<Option<Toast>> = const { RefCell::new(None) };
}

struct Picture {
    dc: HDC,
    bitmap: HBITMAP,
    size: SIZE,
}

impl Drop for Picture {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

struct Toast {
    picture: Picture,
    at: POINT,
    drop: f32,
    since: Instant,
}

pub fn start() {
    thread::Builder::new()
        .name("overlay".into())
        .spawn(|| unsafe {
            load_fonts();
            let class = WNDCLASSW {
                lpfnWndProc: Some(on_message),
                hInstance: GetModuleHandleW(None).unwrap().into(),
                lpszClassName: w!("sawthat overlay"),
                ..Default::default()
            };
            RegisterClassW(&class);
            let style = WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_LAYERED;
            let hwnd = CreateWindowExW(style, class.lpszClassName, None, WS_POPUP, 0, 0, 10, 10, None, None, Some(class.hInstance), None).unwrap();
            let region = CreateRectRgn(0, 0, -1, -1);
            let blur = DWM_BLURBEHIND { dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION, fEnable: true.into(), hRgnBlur: region, ..Default::default() };
            let _ = DwmEnableBlurBehindWindow(hwnd, &blur);
            let _ = DeleteObject(region.into());
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA);
            if let Err(e) = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) {
                log::warn!("notifications can show up in recordings: {e}");
            }
            let _ = WINDOW.set(hwnd.0 as isize);
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                DispatchMessageW(&msg);
            }
        })
        .unwrap();
}

pub fn show(title: &str, detail: &str) {
    *MESSAGE.lock() = (title.to_lowercase(), detail.to_lowercase());
    if let Some(hwnd) = WINDOW.get() {
        let _ = unsafe { PostMessageW(Some(HWND(*hwnd as _)), SHOW, WPARAM(0), LPARAM(0)) };
    }
}

unsafe fn load_fonts() {
    for font in [&include_bytes!("../assets/geist.ttf")[..], include_bytes!("../assets/geist-mono.ttf")] {
        let mut count = 0;
        if AddFontMemResourceEx(font.as_ptr() as *const _, font.len() as u32, None, &mut count).is_invalid() {
            log::warn!("a notification font could not be loaded");
        }
    }
}

fn fonts(dpi: u32) -> (HFONT, HFONT) {
    FONTS.with_borrow_mut(|cached| {
        if cached.is_none_or(|(d, ..)| d != dpi) {
            let make = |size: i32, face: PCWSTR| unsafe {
                CreateFontW(-(size * dpi as i32 / 96), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_TT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, face)
            };
            *cached = Some((dpi, make(14, w!("Sawthat Geist")), make(12, w!("Sawthat Geist Mono"))));
        }
        let (_, title, detail) = cached.unwrap();
        (title, detail)
    })
}

unsafe fn measure(dc: HDC, font: HFONT, text: &str) -> i32 {
    SelectObject(dc, font.into());
    let mut rect = RECT::default();
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    if !wide.is_empty() {
        DrawTextW(dc, &mut wide, &mut rect, DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);
    }
    rect.right
}

fn mix(from: u32, to: u32, amount: f32) -> u32 {
    [0, 8, 16].iter().fold(0, |color, shift| {
        let (a, b) = ((from >> shift & 0xff) as f32, (to >> shift & 0xff) as f32);
        color | ((a + (b - a) * amount).round() as u32) << shift
    })
}

fn logo(x: f32, y: f32, size: f32) -> f32 {
    let unit = size / 1024.0;
    let arch = |middle: f32, radius: f32| {
        let (dx, dy) = (x - 512.0 * unit, (y - middle * unit).min(0.0));
        (radius * unit - dx.hypot(dy) + 0.5).clamp(0.0, 1.0)
    };
    arch(512.0, 512.0) * (1.0 - arch(528.0, 352.0)) * (size - y + 0.5).clamp(0.0, 1.0)
}

unsafe fn draw(title: &str, detail: &str, dpi: u32) -> Picture {
    let px = |v: i32| v * dpi as i32 / 96;
    let (title_font, detail_font) = fonts(dpi);
    let dc = CreateCompatibleDC(None);
    let (left, right) = (px(46), px(20));
    let text_width = measure(dc, title_font, title).max(measure(dc, detail_font, detail));
    let width = (left + text_width + right).clamp(px(140), px(420));
    let height = if detail.is_empty() { px(42) } else { px(60) };

    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: width, biHeight: -height, biPlanes: 1, biBitCount: 32, ..Default::default() },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
    SelectObject(dc, bitmap.into());
    let pixels = std::slice::from_raw_parts_mut(bits as *mut u32, (width * height) as usize);
    pixels.fill(SURFACE);

    SetBkMode(dc, TRANSPARENT);
    let line = |text: &str, font: HFONT, color: u32, top: i32, bottom: i32| {
        SelectObject(dc, font.into());
        SetTextColor(dc, COLORREF(color));
        let mut rect = RECT { left, top, right: width - right, bottom };
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        if !wide.is_empty() {
            DrawTextW(dc, &mut wide, &mut rect, DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX);
        }
    };
    if detail.is_empty() {
        line(title, title_font, TEXT, 0, height);
    } else {
        line(title, title_font, TEXT, px(10), px(31));
        line(detail, detail_font, MID, px(31), px(49));
    }
    let _ = GdiFlush();

    let (w, h, radius, border, mark) = (width as f32, height as f32, px(10) as f32, px(1).max(1) as f32, px(16) as f32);
    for (i, pixel) in pixels.iter_mut().enumerate() {
        let (x, y) = ((i as i32 % width) as f32 + 0.5, (i as i32 / width) as f32 + 0.5);
        let (dx, dy) = ((x - w / 2.0).abs() - w / 2.0 + radius, (y - h / 2.0).abs() - h / 2.0 + radius);
        let inside = radius - dx.max(0.0).hypot(dy.max(0.0)) - dx.max(dy).min(0.0);
        let color = mix(*pixel & 0xffffff, ACCENT, logo(x - px(16) as f32, y - (h - mark) / 2.0, mark));
        let color = mix(color, LINE, (border - inside + 0.5).clamp(0.0, 1.0));
        let cover = (inside + 0.5).clamp(0.0, 1.0);
        *pixel = mix(0, color, cover) | ((cover * 255.0).round() as u32) << 24;
    }
    Picture { dc, bitmap, size: SIZE { cx: width, cy: height } }
}

unsafe fn present(hwnd: HWND) {
    let monitor = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = GetMonitorInfoW(monitor, &mut info);
    let (mut dpi, mut dpi_y) = (96, 96);
    let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
    let px = |v: i32| v * dpi as i32 / 96;
    let mut animated = BOOL(1);
    let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut animated as *mut _ as *mut _), Default::default());

    let (title, detail) = MESSAGE.lock().clone();
    let picture = draw(&title, &detail, dpi);
    let size = picture.size;
    let at = POINT { x: info.rcMonitor.right - picture.size.cx - px(20), y: info.rcMonitor.top + px(20) };
    TOAST.with_borrow_mut(|toast| {
        let since = if toast.is_some() { Instant::now() - ENTER } else { Instant::now() };
        *toast = Some(Toast { picture, at, drop: if animated.as_bool() { px(14) as f32 } else { 0.0 }, since });
    });
    step(hwnd);
    let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, size.cx, size.cy, SWP_NOACTIVATE | SWP_NOMOVE | SWP_SHOWWINDOW);
    let _ = InvalidateRect(Some(hwnd), None, false);
}

unsafe fn step(hwnd: HWND) {
    TOAST.with_borrow_mut(|slot| {
        let Some(toast) = slot else { return };
        let age = toast.since.elapsed();
        if age >= STAY + LEAVE {
            let _ = KillTimer(Some(hwnd), 1);
            let _ = ShowWindow(hwnd, SW_HIDE);
            *slot = None;
            return;
        }
        let entered = 1.0 - (1.0 - age.div_duration_f32(ENTER).min(1.0)).powi(5);
        let left = age.saturating_sub(STAY).div_duration_f32(LEAVE);
        let top = toast.at.y - (toast.drop * (1.0 - entered)).round() as i32;
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), (entered * (1.0 - left) * 255.0) as u8, LWA_ALPHA);
        let _ = SetWindowPos(hwnd, None, toast.at.x, top, 0, 0, SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER);
        let resting = age >= ENTER && age < STAY;
        SetTimer(Some(hwnd), 1, if resting { (STAY - age).as_millis() as u32 } else { USER_TIMER_MINIMUM }, None);
    });
}

unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut ps);
    TOAST.with_borrow(|toast| {
        if let Some(Toast { picture, .. }) = toast {
            let _ = BitBlt(dc, 0, 0, picture.size.cx, picture.size.cy, Some(picture.dc), 0, 0, SRCCOPY);
        }
    });
    let _ = EndPaint(hwnd, &ps);
}

unsafe extern "system" fn on_message(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        SHOW => present(hwnd),
        WM_PAINT => paint(hwnd),
        WM_TIMER => step(hwnd),
        _ => return DefWindowProcW(hwnd, msg, w, l),
    }
    LRESULT(0)
}
