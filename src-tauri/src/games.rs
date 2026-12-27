use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::time::{Duration, Instant};

use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use crate::devices::{self, OpenWindow};
use crate::installed::{self, Installed};
use crate::settings::GameRule;

#[derive(Clone, Debug, PartialEq)]
pub struct Game {
    pub key: String,
    pub exe: String,
    pub name: String,
    pub pid: u32,
    pub hwnd: isize,
    pub size: (i32, i32),
}

const KNOWN: &[(&str, &str)] = &[
    ("cs2.exe", "counter-strike 2"),
    ("valorant-win64-shipping.exe", "valorant"),
    ("league of legends.exe", "league of legends"),
    ("fortniteclient-win64-shipping.exe", "fortnite"),
    ("robloxplayerbeta.exe", "roblox"),
    ("gta5.exe", "gta v"),
    ("gta5_enhanced.exe", "gta v"),
    ("rdr2.exe", "red dead redemption 2"),
    ("ragemp_v.exe", "rage mp"),
    ("minecraft.windows.exe", "minecraft"),
    ("overwatch.exe", "overwatch 2"),
    ("wow.exe", "world of warcraft"),
    ("diablo iv.exe", "diablo iv"),
    ("cod.exe", "call of duty"),
    ("r5apex.exe", "apex legends"),
    ("r5apex_dx12.exe", "apex legends"),
    ("rocketleague.exe", "rocket league"),
    ("escapefromtarkov.exe", "escape from tarkov"),
    ("genshinimpact.exe", "genshin impact"),
    ("starrail.exe", "honkai: star rail"),
    ("zenlesszonezero.exe", "zenless zone zero"),
    ("osu!.exe", "osu!"),
    ("rainbowsix.exe", "rainbow six siege"),
    ("destiny2.exe", "destiny 2"),
    ("dota2.exe", "dota 2"),
    ("tslgame.exe", "pubg"),
    ("marvel-win64-shipping.exe", "marvel rivals"),
    ("bf6.exe", "battlefield 6"),
    ("fivem.exe", "fivem"),
    ("redm.exe", "redm"),
    ("crossfire.exe", "crossfire"),
    ("escapefromtarkovarena.exe", "escape from tarkov: arena"),
];

const IGNORED: &[&str] = &[
    "steam.exe", "steamwebhelper.exe", "wallpaper32.exe", "wallpaper64.exe", "ui32.exe", "vrserver.exe", "vrmonitor.exe", "vrcompositor.exe",
    "epicgameslauncher.exe", "riotclientservices.exe", "riotclientux.exe", "leagueclientux.exe", "leagueclient.exe", "ealauncher.exe",
    "unitycrashhandler64.exe", "unitycrashhandler32.exe", "crashreportclient.exe", "crashpad_handler.exe", "easyanticheat.exe",
    "easyanticheat_eos_setup.exe", "beservice.exe", "obs64.exe", "obs32.exe", "soundpad.exe", "blender.exe", "aseprite.exe", "launcher.exe",
    "sharex.exe", "rpcs3-updater.exe", "touchgfx.exe", "fpsmonitor.exe", "borderless.exe", "losslessscaling.exe",
];

struct Program {
    path: String,
    exe: String,
    seen: Instant,
    game: Option<(String, String)>,
    settled: bool,
}

pub struct Detector {
    installed: Vec<Installed>,
    programs: HashMap<u32, Program>,
    current: Option<Game>,
}

impl Detector {
    pub fn new() -> Self {
        let installed = installed::scan();
        log::info!("found {} installed games", installed.len());
        Self { installed, programs: HashMap::new(), current: None }
    }

    pub fn detect(&mut self, rules: &BTreeMap<String, GameRule>) -> Option<Game> {
        let windows = devices::open_windows();
        self.programs.retain(|pid, _| windows.iter().any(|w| w.pid == *pid));
        self.look_again();
        let programs = &self.programs;
        self.current.take_if(|g| programs.get(&g.pid).is_some_and(|p| is_blacklisted(rules, &p.path, &p.exe)));
        let mut found: Vec<Game> = windows.iter().filter_map(|w| self.identify(w, rules)).collect();
        found.sort_by_key(|g| -(g.size.0 as i64 * g.size.1 as i64));

        let mut focused = 0;
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut focused)) };
        let followed = self.current.as_ref().map(|g| g.pid);
        let next = found
            .iter()
            .find(|g| g.pid == focused)
            .or_else(|| found.iter().find(|g| Some(g.pid) == followed))
            .or(found.first())
            .cloned();
        if next.is_none() {
            if let Some(current) = &self.current {
                if windows.iter().any(|w| w.hwnd.0 as isize == current.hwnd && w.pid == current.pid) {
                    return self.current.clone();
                }
            }
        }
        self.current = next;
        self.current.clone()
    }

    fn look_again(&mut self) {
        let unsure = |p: &Program| !p.settled && p.game.is_none() && p.seen.elapsed() > Duration::from_secs(10);
        if !self.programs.values().any(unsure) {
            return;
        }
        self.installed = installed::scan();
        for program in self.programs.values_mut().filter(|p| unsure(p)) {
            program.game = classify(&program.path, &program.exe, &self.installed);
            program.settled = true;
        }
    }

    fn identify(&mut self, window: &OpenWindow, rules: &BTreeMap<String, GameRule>) -> Option<Game> {
        if window.size.0 < 480 || window.size.1 < 270 {
            return None;
        }
        if !self.programs.contains_key(&window.pid) {
            let path = devices::process_path(window.pid)?.to_lowercase();
            let exe = devices::exe_name(&path);
            let game = classify(&path, &exe, &self.installed);
            self.programs.insert(window.pid, Program { path, exe, seen: Instant::now(), game, settled: false });
        }
        let program = &self.programs[&window.pid];
        if is_blacklisted(rules, &program.path, &program.exe) {
            return None;
        }
        let exe = program.exe.clone();
        let (key, name) = if rules.get(&exe).is_some_and(|r| r.added) {
            (exe.clone(), exe.trim_end_matches(".exe").to_string())
        } else if exe == "javaw.exe" {
            is_minecraft(&window.title).then(|| (exe.clone(), "minecraft".into()))?
        } else {
            program.game.clone()?
        };
        let name = rules.get(&key).map(|r| r.name.clone()).filter(|n| !n.is_empty()).unwrap_or(name);
        Some(Game { key, exe, name, pid: window.pid, hwnd: window.hwnd.0 as isize, size: window.size })
    }
}

pub fn is_ignored(exe: &str) -> bool {
    IGNORED.contains(&exe)
}

pub fn known_name(exe: &str) -> Option<&'static str> {
    KNOWN.iter().find(|(known, _)| *known == exe).map(|(_, name)| *name)
}

pub fn is_blacklisted(rules: &BTreeMap<String, GameRule>, path: &str, exe: &str) -> bool {
    let launcher = cfx_name(exe).map(|name| format!("{name}.exe"));
    let exe = launcher.as_deref().unwrap_or(exe);
    rules.iter().any(|(key, rule)| rule.blacklisted && installed::owns(key, path, exe))
}

fn cfx_name(exe: &str) -> Option<&'static str> {
    ["fivem", "redm"].into_iter().find(|name| exe.starts_with(name) && exe.contains("gtaprocess"))
}

fn is_minecraft(title: &str) -> bool {
    let title = title.to_lowercase();
    title.starts_with("minecraft") || title.contains("lunar client") || title.contains("badlion")
}

fn classify(path: &str, exe: &str, installed: &[Installed]) -> Option<(String, String)> {
    if is_ignored(exe) || path.starts_with("c:\\windows\\") {
        return None;
    }
    if let Some(name) = cfx_name(exe) {
        return Some((format!("{name}.exe"), name.into()));
    }
    if let Some(game) = installed.iter().find(|g| g.owns(path, exe)) {
        return Some((game.key.clone(), game.name.clone()));
    }
    let known = known_name(exe).is_some() || exe.ends_with("-win64-shipping.exe") || Path::new(path).parent().is_some_and(installed::looks_like_game);
    known.then(|| (exe.to_string(), installed::program_name(path)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_games_and_leaves_other_programs_alone() {
        let game = |key: &str, name: &str| Installed { key: key.into(), name: name.into(), launcher: "" };
        let installed = [game("e:\\steamapps\\common\\csgo", "counter-strike 2"), game("e:\\steamapps\\common\\wallpaper", "wallpaper")];
        let name = |path: &str| classify(path, &devices::exe_name(path), &installed);
        assert_eq!(name("e:\\steamapps\\common\\csgo\\game\\x.exe"), Some(("e:\\steamapps\\common\\csgo".into(), "counter-strike 2".into())));
        assert_eq!(name("e:\\steamapps\\common\\wallpaper\\wallpaper64.exe"), None);
        assert_eq!(name("c:\\x\\fivem.app\\fivem_b3095_gtaprocess.exe"), Some(("fivem.exe".into(), "fivem".into())));
        assert_eq!(name("d:\\x\\overwatch.exe"), Some(("overwatch.exe".into(), "overwatch 2".into())));
        assert_eq!(name("d:\\x\\mygame-win64-shipping.exe"), Some(("mygame-win64-shipping.exe".into(), "mygame".into())));
        assert_eq!(name("c:\\windows\\notepad.exe"), None);
        assert_eq!(name("c:\\apps\\editor.exe"), None);
        assert!(is_minecraft("Minecraft 1.21"));
        assert!(!is_minecraft("some ide"));
    }

    #[test]
    fn blacklisted_games_stay_out_until_restored() {
        let rule = |blacklisted| GameRule { blacklisted, ..GameRule::default() };
        let mut rules = BTreeMap::from([
            ("e:\\steamapps\\common\\rust".to_string(), rule(true)),
            ("fivem.exe".to_string(), rule(true)),
            ("overwatch.exe".to_string(), rule(false)),
        ]);
        let blocked = |rules: &_, path: &str| is_blacklisted(rules, path, &devices::exe_name(path));
        assert!(blocked(&rules, "e:\\steamapps\\common\\rust\\rustclient.exe"));
        assert!(!blocked(&rules, "e:\\steamapps\\common\\rust staging\\rustclient.exe"));
        assert!(blocked(&rules, "c:\\x\\fivem.app\\fivem_b3095_gtaprocess.exe"));
        assert!(!blocked(&rules, "d:\\x\\overwatch.exe"));
        rules.get_mut("fivem.exe").unwrap().blacklisted = false;
        assert!(!blocked(&rules, "c:\\x\\fivem.app\\fivem_b3095_gtaprocess.exe"));
    }
}
