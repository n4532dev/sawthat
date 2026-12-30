use std::sync::OnceLock;
use std::thread;

use crossbeam_channel::Sender;
use parking_lot::Mutex;
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    ToggleRecording,
    StartStopRecording,
    ToggleClipping,
    SaveClip,
    StartStopStream,
    ToggleChatOverlay,
}

struct Binding {
    modifiers: u8,
    key: u16,
    action: Action,
}

#[derive(Default)]
struct State {
    bindings: Vec<Binding>,
    held: Vec<u16>,
    listener: Option<Sender<Action>>,
    learning: Option<Sender<String>>,
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();

fn state() -> &'static Mutex<State> {
    STATE.get_or_init(Default::default)
}

const CTRL: u8 = 1;
const ALT: u8 = 2;
const SHIFT: u8 = 4;
const MODIFIERS: [(&str, u8, VIRTUAL_KEY); 3] = [("ctrl", CTRL, VK_CONTROL), ("alt", ALT, VK_MENU), ("shift", SHIFT, VK_SHIFT)];

const NAMED: &[(&str, VIRTUAL_KEY)] = &[
    ("mouse 3", VK_MBUTTON),
    ("mouse 4", VK_XBUTTON1),
    ("mouse 5", VK_XBUTTON2),
    ("space", VK_SPACE),
    ("enter", VK_RETURN),
    ("tab", VK_TAB),
    ("escape", VK_ESCAPE),
    ("backspace", VK_BACK),
    ("insert", VK_INSERT),
    ("delete", VK_DELETE),
    ("home", VK_HOME),
    ("end", VK_END),
    ("page up", VK_PRIOR),
    ("page down", VK_NEXT),
    ("up", VK_UP),
    ("down", VK_DOWN),
    ("left", VK_LEFT),
    ("right", VK_RIGHT),
    ("pause", VK_PAUSE),
    ("caps lock", VK_CAPITAL),
    ("scroll lock", VK_SCROLL),
    ("print screen", VK_SNAPSHOT),
    ("num *", VK_MULTIPLY),
    ("num plus", VK_ADD),
    ("num -", VK_SUBTRACT),
    ("num .", VK_DECIMAL),
    ("num /", VK_DIVIDE),
    (";", VK_OEM_1),
    ("=", VK_OEM_PLUS),
    (",", VK_OEM_COMMA),
    ("-", VK_OEM_MINUS),
    (".", VK_OEM_PERIOD),
    ("/", VK_OEM_2),
    ("`", VK_OEM_3),
    ("[", VK_OEM_4),
    ("\\", VK_OEM_5),
    ("]", VK_OEM_6),
    ("'", VK_OEM_7),
];

fn key_name(key: u16) -> Option<String> {
    if let Some((name, _)) = NAMED.iter().find(|(_, k)| k.0 == key) {
        return Some(name.to_string());
    }
    match key {
        0x30..=0x39 | 0x41..=0x5A => Some((key as u8 as char).to_ascii_lowercase().to_string()),
        0x60..=0x69 => Some(format!("num {}", key - 0x60)),
        0x70..=0x87 => Some(format!("f{}", key - 0x6F)),
        _ => None,
    }
}

fn parse(text: &str) -> Option<(u8, u16)> {
    let mut modifiers = 0;
    let mut rest = text;
    while let Some((name, flag, _)) = MODIFIERS.iter().find(|(name, ..)| rest.strip_prefix(name).is_some_and(|r| r.starts_with('+'))) {
        modifiers |= flag;
        rest = &rest[name.len() + 1..];
    }
    (1..=0xFE).find(|&key| key_name(key).as_deref() == Some(rest)).map(|key| (modifiers, key))
}

pub fn bind(keys: &[(&str, Action)]) {
    state().lock().bindings = keys.iter().filter_map(|(text, action)| parse(text).map(|(modifiers, key)| Binding { modifiers, key, action: *action })).collect();
}

pub fn learn(reply: Option<Sender<String>>) {
    state().lock().learning = reply;
}

fn pressed(key: u16) {
    let modifiers = MODIFIERS.iter().filter(|(_, _, vk)| unsafe { GetAsyncKeyState(vk.0 as i32) } < 0).fold(0, |m, (_, flag, _)| m | flag);
    let mut state = state().lock();
    if state.held.contains(&key) {
        return;
    }
    state.held.push(key);
    if MODIFIERS.iter().any(|(_, _, vk)| vk.0 == key) {
        return;
    }
    if state.learning.is_some() {
        if let Some(name) = key_name(key) {
            let prefix: String = MODIFIERS.iter().filter(|(_, flag, _)| modifiers & flag != 0).map(|(name, ..)| format!("{name}+")).collect();
            let _ = state.learning.take().unwrap().send(prefix + &name);
        }
        return;
    }
    let best = state.bindings.iter().filter(|b| b.key == key && b.modifiers & modifiers == b.modifiers).max_by_key(|b| b.modifiers.count_ones());
    if let (Some(binding), Some(listener)) = (best, &state.listener) {
        let _ = listener.send(binding.action);
    }
}

fn released(key: u16) {
    state().lock().held.retain(|k| *k != key);
}

pub fn start(listener: Sender<Action>) {
    state().lock().listener = Some(listener);
    thread::Builder::new()
        .name("hotkeys".into())
        .spawn(|| unsafe {
            let class = WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: GetModuleHandleW(None).unwrap().into(), lpszClassName: w!("sawthat hotkeys"), ..Default::default() };
            RegisterClassW(&class);
            let hwnd = CreateWindowExW(Default::default(), class.lpszClassName, None, Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(class.hInstance), None).unwrap();
            let device = |usage| RAWINPUTDEVICE { usUsagePage: 1, usUsage: usage, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd };
            if let Err(e) = RegisterRawInputDevices(&[device(2), device(6)], size_of::<RAWINPUTDEVICE>() as u32) {
                log::error!("hotkeys are unavailable: {e}");
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                DispatchMessageW(&msg);
            }
        })
        .unwrap();
}

unsafe extern "system" fn on_message(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_INPUT {
        let mut input = RAWINPUT::default();
        let mut size = size_of::<RAWINPUT>() as u32;
        let read = GetRawInputData(HRAWINPUT(l.0 as _), RID_INPUT, Some(&mut input as *mut _ as *mut _), &mut size, size_of::<RAWINPUTHEADER>() as u32);
        if read != u32::MAX && read > 0 {
            if input.header.dwType == RIM_TYPEKEYBOARD.0 {
                let key = input.data.keyboard;
                if key.Flags & RI_KEY_BREAK as u16 != 0 { released(key.VKey) } else { pressed(key.VKey) }
            } else if input.header.dwType == RIM_TYPEMOUSE.0 {
                let buttons = input.data.mouse.Anonymous.Anonymous.usButtonFlags as u32;
                let side = if input.data.mouse.Anonymous.Anonymous.usButtonData == 1 { VK_XBUTTON1 } else { VK_XBUTTON2 };
                for (down, up, key) in [(RI_MOUSE_MIDDLE_BUTTON_DOWN, RI_MOUSE_MIDDLE_BUTTON_UP, VK_MBUTTON), (RI_MOUSE_BUTTON_4_DOWN | RI_MOUSE_BUTTON_5_DOWN, RI_MOUSE_BUTTON_4_UP | RI_MOUSE_BUTTON_5_UP, side)] {
                    if buttons & down != 0 {
                        pressed(key.0);
                    }
                    if buttons & up != 0 {
                        released(key.0);
                    }
                }
            }
        }
    }
    DefWindowProcW(hwnd, msg, w, l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combinations_survive_a_round_trip() {
        for key in 1..=0xFEu16 {
            if let Some(name) = key_name(key) {
                assert_eq!(parse(&format!("ctrl+shift+{name}")), Some((CTRL | SHIFT, key)), "{name}");
            }
        }
        assert_eq!(parse("f8"), Some((0, 0x77)));
        assert_eq!(parse(""), None);
        assert_eq!(parse("ctrl+"), None);
    }
}
