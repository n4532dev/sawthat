use std::thread;

use anyhow::Result;
use crossbeam_channel::bounded;
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

const OFF_SCREEN: i32 = -25_000;

pub struct Mirror {
    pub hwnd: HWND,
    thumbnail: isize,
    pub size: (i32, i32),
}

unsafe impl Send for Mirror {}

impl Mirror {
    pub fn new(source: HWND, size: (i32, i32)) -> Result<Self> {
        let source = source.0 as isize;
        let (tx, rx) = bounded(1);
        thread::Builder::new().name("mirror".into()).spawn(move || unsafe {
            let created = create(HWND(source as _), size);
            let running = created.is_ok();
            let _ = tx.send(created);
            let mut msg = MSG::default();
            while running && GetMessageW(&mut msg, None, 0, 0).as_bool() {
                DispatchMessageW(&msg);
            }
        })?;
        rx.recv()?
    }

    pub fn conceal(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0 as isize);
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
    }

    pub fn resize(&mut self, size: (i32, i32)) -> Result<()> {
        if size == self.size || size.0 <= 0 || size.1 <= 0 {
            return Ok(());
        }
        unsafe { SetWindowPos(self.hwnd, None, 0, 0, size.0, size.1, SWP_NOACTIVATE | SWP_NOZORDER)? };
        self.size = size;
        fill(self.thumbnail, size)
    }
}

impl Drop for Mirror {
    fn drop(&mut self) {
        unsafe {
            let _ = DwmUnregisterThumbnail(self.thumbnail);
            let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe fn create(source: HWND, size: (i32, i32)) -> Result<Mirror> {
    let class = WNDCLASSW {
        lpfnWndProc: Some(on_message),
        hInstance: GetModuleHandleW(None)?.into(),
        lpszClassName: w!("sawthat mirror"),
        ..Default::default()
    };
    RegisterClassW(&class);
    let style = WS_EX_APPWINDOW | WS_EX_NOACTIVATE;
    let hwnd = CreateWindowExW(style, class.lpszClassName, None, WS_POPUP, OFF_SCREEN, OFF_SCREEN, size.0, size.1, None, None, Some(class.hInstance), None)?;
    let shown = DwmRegisterThumbnail(hwnd, source).map_err(anyhow::Error::from).and_then(|thumbnail| {
        fill(thumbnail, size)?;
        Ok(thumbnail)
    });
    match shown {
        Ok(thumbnail) => {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            Ok(Mirror { hwnd, thumbnail, size })
        }
        Err(e) => {
            let _ = DestroyWindow(hwnd);
            Err(e)
        }
    }
}

fn fill(thumbnail: isize, size: (i32, i32)) -> Result<()> {
    let properties = DWM_THUMBNAIL_PROPERTIES {
        dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
        rcDestination: RECT { left: 0, top: 0, right: size.0, bottom: size.1 },
        opacity: 255,
        fVisible: true.into(),
        fSourceClientAreaOnly: true.into(),
        ..Default::default()
    };
    Ok(unsafe { DwmUpdateThumbnailProperties(thumbnail, &properties)? })
}

unsafe extern "system" fn on_message(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_WINDOWPOSCHANGING => {
            let position = &mut *(l.0 as *mut WINDOWPOS);
            position.x = OFF_SCREEN;
            position.y = OFF_SCREEN;
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}
