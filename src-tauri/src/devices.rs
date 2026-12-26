use std::collections::HashMap;

use anyhow::Result;
use serde::Serialize;
use windows::core::{Interface, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplaySettingsW, DEVMODEW, ENUM_CURRENT_SETTINGS, HMONITOR};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Serialize)]
pub struct Endpoint {
    pub id: String,
    pub name: String,
}

#[derive(Serialize)]
pub struct AudioDevices {
    pub outputs: Vec<Endpoint>,
    pub inputs: Vec<Endpoint>,
    pub apps: Vec<Endpoint>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Display {
    pub id: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub refresh: u32,
    pub primary: bool,
}

pub struct OpenWindow {
    pub hwnd: HWND,
    pub pid: u32,
    pub title: String,
    pub size: (i32, i32),
}

pub fn wide_to_string(wide: &[u16]) -> String {
    let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..end])
}

pub unsafe fn take_string(raw: PWSTR) -> String {
    let text = raw.to_string().unwrap_or_default();
    CoTaskMemFree(Some(raw.0 as *const _));
    text
}

fn enumerator() -> Result<IMMDeviceEnumerator> {
    Ok(unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? })
}

pub fn default_endpoint(flow: EDataFlow) -> Result<String> {
    unsafe {
        let device = enumerator()?.GetDefaultAudioEndpoint(flow, eConsole)?;
        Ok(take_string(device.GetId()?))
    }
}

fn endpoints(flow: EDataFlow) -> Result<Vec<Endpoint>> {
    unsafe {
        let list = enumerator()?.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
        let mut found = Vec::new();
        for i in 0..list.GetCount()? {
            let device = list.Item(i)?;
            let name = device.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_Device_FriendlyName)?.to_string();
            found.push(Endpoint { id: take_string(device.GetId()?), name });
        }
        Ok(found)
    }
}

fn audio_apps() -> Result<Vec<Endpoint>> {
    let mut apps: Vec<Endpoint> = Vec::new();
    unsafe {
        let list = enumerator()?.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for i in 0..list.GetCount()? {
            let manager: IAudioSessionManager2 = match list.Item(i)?.Activate(CLSCTX_ALL, None) {
                Ok(manager) => manager,
                Err(_) => continue,
            };
            let sessions = manager.GetSessionEnumerator()?;
            for s in 0..sessions.GetCount()? {
                let Ok(session) = sessions.GetSession(s).and_then(|s| s.cast::<IAudioSessionControl2>()) else { continue };
                let Some(path) = session.GetProcessId().ok().and_then(process_path) else { continue };
                let exe = exe_name(&path);
                if exe != "sawthat.exe" && !apps.iter().any(|a| a.id == exe) {
                    apps.push(Endpoint { name: exe.trim_end_matches(".exe").to_string(), id: exe });
                }
            }
        }
    }
    apps.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(apps)
}

pub fn audio_devices() -> Result<AudioDevices> {
    Ok(AudioDevices { outputs: endpoints(eRender)?, inputs: endpoints(eCapture)?, apps: audio_apps()? })
}

pub fn exe_name(path: &str) -> String {
    path.rsplit('\\').next().unwrap_or(path).to_lowercase()
}

pub fn product_name(path: &str) -> Option<String> {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
    let file = HSTRING::from(path);
    unsafe {
        let size = GetFileVersionInfoSizeW(&file, None);
        let mut info = vec![0u8; size as usize];
        GetFileVersionInfoW(&file, None, size, info.as_mut_ptr() as *mut _).ok()?;
        let mut value = std::ptr::null_mut();
        let mut length = 0;
        if !VerQueryValueW(info.as_ptr() as *const _, w!("\\VarFileInfo\\Translation"), &mut value, &mut length).as_bool() || length < 4 {
            return None;
        }
        let [language, codepage] = *(value as *const [u16; 2]);
        let query = HSTRING::from(format!("\\StringFileInfo\\{language:04x}{codepage:04x}\\ProductName"));
        if !VerQueryValueW(info.as_ptr() as *const _, PCWSTR(query.as_ptr()), &mut value, &mut length).as_bool() || length == 0 {
            return None;
        }
        Some(wide_to_string(std::slice::from_raw_parts(value as *const u16, length as usize)))
    }
}

pub fn process_path(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = [0u16; 1024];
        let mut length = buffer.len() as u32;
        let found = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut length);
        let _ = CloseHandle(process);
        found.ok()?;
        Some(String::from_utf16_lossy(&buffer[..length as usize]))
    }
}

pub fn root_process(exe: &str) -> Option<u32> {
    let mut parents = HashMap::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            if wide_to_string(&entry.szExeFile).eq_ignore_ascii_case(exe) {
                parents.insert(entry.th32ProcessID, entry.th32ParentProcessID);
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    parents.iter().filter(|(_, parent)| !parents.contains_key(parent)).map(|(&pid, _)| pid).min()
}

pub fn outputs() -> Result<Vec<(IDXGIAdapter1, IDXGIOutput, Display)>> {
    let mut found = Vec::new();
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        for a in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(a) else { break };
            for o in 0.. {
                let Ok(output) = adapter.EnumOutputs(o) else { break };
                let desc = output.GetDesc()?;
                let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
                let _ = EnumDisplaySettingsW(windows::core::PCWSTR(desc.DeviceName.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode);
                let r = desc.DesktopCoordinates;
                let id = wide_to_string(&desc.DeviceName);
                let display = Display {
                    name: format!("display {}", id.trim_start_matches(|c: char| !c.is_ascii_digit())),
                    id,
                    width: (r.right - r.left) as u32,
                    height: (r.bottom - r.top) as u32,
                    refresh: mode.dmDisplayFrequency,
                    primary: r.left == 0 && r.top == 0,
                };
                found.push((adapter.clone(), output, display));
            }
        }
    }
    Ok(found)
}

pub fn window_exists(hwnd: isize) -> bool {
    unsafe { IsWindow(Some(HWND(hwnd as _))) }.as_bool()
}

pub fn displays() -> Vec<Display> {
    let mut list: Vec<_> = outputs().unwrap_or_default().into_iter().map(|(_, _, d)| d).collect();
    list.sort_by_key(|d| !d.primary);
    list
}

pub fn monitor_name(monitor: HMONITOR) -> Option<(String, RECT)> {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFOEXW};
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    unsafe { GetMonitorInfoW(monitor, &mut info as *mut _ as *mut _) }.as_bool().then(|| (wide_to_string(&info.szDevice), info.monitorInfo.rcMonitor))
}

pub fn window_title(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    let length = unsafe { GetWindowTextW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length as usize])
}

pub fn open_windows() -> Vec<OpenWindow> {
    unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> windows::core::BOOL {
        let list = &mut *(list.0 as *mut Vec<OpenWindow>);
        let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if !IsWindowVisible(hwnd).as_bool() || style & WS_EX_TOOLWINDOW.0 != 0 {
            return true.into();
        }
        let mut rect = RECT::default();
        let _ = GetClientRect(hwnd, &mut rect);
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        list.push(OpenWindow { hwnd, pid, title: window_title(hwnd), size: (rect.right, rect.bottom) });
        true.into()
    }
    let mut list = Vec::new();
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&mut list as *mut _ as isize)) };
    list
}
