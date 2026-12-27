use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use windows_registry::{Key, CURRENT_USER, LOCAL_MACHINE};

use crate::devices;
use crate::games::{is_ignored, known_name};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Installed {
    pub key: String,
    pub name: String,
    pub launcher: &'static str,
}

impl Installed {
    pub fn owns(&self, path: &str, exe: &str) -> bool {
        owns(&self.key, path, exe)
    }
}

pub fn owns(key: &str, path: &str, exe: &str) -> bool {
    key == exe || path.strip_prefix(key).is_some_and(|rest| rest.starts_with('\\'))
}

pub fn scan() -> Vec<Installed> {
    let mut found = Vec::new();
    for (launcher, games) in [
        ("steam", steam()),
        ("epic", epic()),
        ("riot", riot()),
        ("gog", registry_games("SOFTWARE\\WOW6432Node\\GOG.com\\Games", "path", Some("gameName"))),
        ("ubisoft", registry_games("SOFTWARE\\WOW6432Node\\Ubisoft\\Launcher\\Installs", "InstallDir", None)),
        ("ea", registry_games("SOFTWARE\\WOW6432Node\\EA Games", "Install Dir", Some("DisplayName"))),
        ("ea", registry_games("SOFTWARE\\EA Games", "Install Dir", Some("DisplayName"))),
        ("rockstar", registry_games("SOFTWARE\\WOW6432Node\\Rockstar Games", "InstallFolder", None)),
        ("battle.net", battle_net()),
        ("xbox", xbox()),
        ("", games_folders()),
    ] {
        for (dir, name) in games {
            add(&mut found, &dir, &name, launcher);
        }
    }
    for path in windows_games() {
        let exe = devices::exe_name(&path);
        if is_ignored(&exe) || found.iter().any(|g: &Installed| g.owns(&path, &exe)) {
            continue;
        }
        let name = if exe == "javaw.exe" { "minecraft".into() } else { program_name(&path) };
        found.push(Installed { key: exe, name, launcher: "" });
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

fn add(found: &mut Vec<Installed>, dir: &Path, name: &str, launcher: &'static str) {
    let key = dir.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let name = clean(name);
    if key.len() > 3 && !name.is_empty() && !is_tool(&name) && dir.is_dir() && !found.iter().any(|g| g.key == key) {
        found.push(Installed { key, name, launcher });
    }
}

fn clean(name: &str) -> String {
    name.replace(['™', '®', '©'], "").trim().to_lowercase()
}

fn is_tool(name: &str) -> bool {
    const WORDS: &[&str] = &[
        "redistributable", "steamworks", "steam linux runtime", "proton ", "dedicated server", " sdk", "soundtrack", "wallpaper engine", "steamvr",
        "authoring tools", "mod tools", "test server tools", "social club", "ubisoft connect", "launcher", "blender", "aseprite", "soundpad", "lossless scaling",
        "borderless gaming", "fps monitor", "obs studio", "crosshair",
    ];
    WORDS.iter().any(|w| name.contains(w))
}

fn vdf_values<'a>(text: &'a str, key: &'a str) -> impl Iterator<Item = String> + 'a {
    text.lines().filter_map(move |line| {
        let mut parts = line.trim().splitn(2, ['\t', ' ']);
        let name = parts.next()?.trim_matches('"');
        let value = parts.next()?.trim().trim_matches('"');
        name.eq_ignore_ascii_case(key).then(|| value.replace("\\\\", "\\"))
    })
}

fn vdf_value(text: &str, key: &str) -> Option<String> {
    vdf_values(text, key).next()
}

fn children(dir: impl AsRef<Path>) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path())
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn drives() -> impl Iterator<Item = PathBuf> {
    ('A'..='Z').map(|d| PathBuf::from(format!("{d}:\\"))).filter(|d| d.is_dir())
}

fn text(key: &Key, name: &str) -> Option<String> {
    key.get_string(name).ok().filter(|v| !v.is_empty())
}

fn subkeys(root: &Key, path: &str) -> Vec<(String, Key)> {
    let Ok(parent) = root.open(path) else { return Vec::new() };
    let Ok(names) = parent.keys() else { return Vec::new() };
    names.filter_map(|name| parent.open(&name).ok().map(|key| (name, key))).collect()
}

fn registry_games(path: &str, dir: &str, name: Option<&str>) -> Vec<(PathBuf, String)> {
    subkeys(LOCAL_MACHINE, path)
        .into_iter()
        .filter_map(|(id, key)| {
            let dir = PathBuf::from(text(&key, dir)?);
            let label = match name {
                Some(value) => text(&key, value).unwrap_or(id),
                None if id.chars().all(|c| c.is_ascii_digit()) => file_name(&dir),
                None => id,
            };
            Some((dir, label))
        })
        .collect()
}

fn steam() -> Vec<(PathBuf, String)> {
    let Some(root) = CURRENT_USER.open("Software\\Valve\\Steam").ok().and_then(|k| text(&k, "SteamPath")).map(PathBuf::from) else { return Vec::new() };
    let libraries = fs::read_to_string(root.join("steamapps/libraryfolders.vdf")).unwrap_or_default();
    let mut folders: Vec<PathBuf> = vdf_values(&libraries, "path").map(PathBuf::from).collect();
    folders.push(root);
    let mut games = Vec::new();
    for folder in folders {
        for file in children(folder.join("steamapps")).filter(|p| p.extension().is_some_and(|e| e == "acf")) {
            let manifest = fs::read_to_string(file).unwrap_or_default();
            let (name, dir) = (vdf_value(&manifest, "name"), vdf_value(&manifest, "installdir"));
            if let (Some(name), Some(dir)) = (name, dir) {
                games.push((folder.join("steamapps\\common").join(dir), name));
            }
        }
    }
    games
}

fn json(file: impl AsRef<Path>) -> Option<serde_json::Value> {
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}

fn epic() -> Vec<(PathBuf, String)> {
    children("C:\\ProgramData\\Epic\\EpicGamesLauncher\\Data\\Manifests")
        .filter_map(json)
        .filter_map(|v| Some((PathBuf::from(v["InstallLocation"].as_str()?), v["DisplayName"].as_str()?.to_string())))
        .collect()
}

fn riot() -> Vec<(PathBuf, String)> {
    let Some(installs) = json("C:\\ProgramData\\Riot Games\\RiotClientInstalls.json") else { return Vec::new() };
    let clients = installs["associated_client"].as_object().cloned().unwrap_or_default();
    clients
        .keys()
        .map(|dir| {
            let dir = PathBuf::from(dir);
            let named = if file_name(&dir).eq_ignore_ascii_case("live") { dir.parent().unwrap_or(&dir) } else { &dir };
            let name = file_name(named);
            (dir, name)
        })
        .collect()
}

fn battle_net() -> Vec<(PathBuf, String)> {
    subkeys(LOCAL_MACHINE, "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall")
        .into_iter()
        .filter(|(_, key)| text(key, "Publisher").is_some_and(|p| p.contains("Blizzard") || p.contains("Activision")))
        .filter_map(|(_, key)| Some((PathBuf::from(text(&key, "InstallLocation")?), text(&key, "DisplayName")?)))
        .filter(|(_, name)| name != "Battle.net")
        .collect()
}

fn xbox() -> Vec<(PathBuf, String)> {
    drives()
        .flat_map(|drive| {
            let marker = fs::read(drive.join(".GamingRoot")).unwrap_or_default();
            let wide: Vec<u16> = marker.get(8..).unwrap_or_default().chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
            let folder = devices::wide_to_string(&wide);
            children(drive.join(if folder.is_empty() { "XboxGames" } else { &folder }))
        })
        .filter(|dir| dir.join("Content").is_dir())
        .map(|dir| {
            let name = file_name(&dir);
            (dir, name)
        })
        .collect()
}

fn games_folders() -> Vec<(PathBuf, String)> {
    drives()
        .flat_map(|drive| children(drive.join("Games")))
        .filter(|dir| dir.is_dir() && (looks_like_game(dir) || children(dir).any(|d| d.is_dir() && looks_like_game(&d))))
        .map(|dir| {
            let name = file_name(&dir);
            (dir, name)
        })
        .collect()
}

fn windows_games() -> Vec<String> {
    let mut seen = HashSet::new();
    subkeys(CURRENT_USER, "System\\GameConfigStore\\Children")
        .into_iter()
        .filter(|(_, key)| text(key, "TitleId").is_some())
        .filter_map(|(_, key)| text(&key, "MatchedExeFullPath"))
        .filter(|path| Path::new(path).is_file())
        .map(|path| path.to_lowercase())
        .filter(|path| seen.insert(devices::exe_name(path)))
        .collect()
}

pub fn looks_like_game(dir: &Path) -> bool {
    const FILES: &[&str] = &[
        "unityplayer.dll", "gameassembly.dll", "steam_api64.dll", "steam_api.dll", "steam_appid.txt", "eossdk-win64-shipping.dll", "galaxy64.dll",
        "data.win", "microsoftgame.config",
    ];
    children(dir).any(|path| {
        let name = file_name(&path).to_lowercase();
        FILES.contains(&name.as_str()) || name.ends_with("-win64-shipping.exe") || (name.starts_with("rgss") && name.ends_with(".dll")) || (name.ends_with(".pck") && path.with_extension("exe").is_file())
    })
}

pub fn program_name(path: &str) -> String {
    let exe = devices::exe_name(path);
    if let Some(name) = known_name(&exe) {
        return name.into();
    }
    let product = devices::product_name(path).map(|n| clean(&n)).filter(|n| {
        !n.is_empty() && !["unreal", "unity", "bootstrap", "electron", "nwjs"].iter().any(|engine| n.starts_with(engine))
    });
    product.unwrap_or_else(|| exe.trim_end_matches(".exe").trim_end_matches("-win64-shipping").replace('_', " "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_valve_manifests() {
        let text = "\"AppState\"\n{\n\t\"name\"\t\t\"Counter-Strike 2\"\n\t\"path\"\t\t\"D:\\\\SteamLibrary\"\n}";
        assert_eq!(vdf_value(text, "name").as_deref(), Some("Counter-Strike 2"));
        assert_eq!(vdf_value(text, "path").as_deref(), Some("D:\\SteamLibrary"));
    }

    #[test]
    fn a_game_owns_its_folder_and_nothing_next_to_it() {
        let game = Installed { key: "d:\\games\\rust".into(), name: "rust".into(), launcher: "" };
        assert!(game.owns("d:\\games\\rust\\bin\\rustclient.exe", "rustclient.exe"));
        assert!(!game.owns("d:\\games\\rust staging\\rustclient.exe", "rustclient.exe"));
        let by_exe = Installed { key: "wow.exe".into(), name: "world of warcraft".into(), launcher: "" };
        assert!(by_exe.owns("d:\\anywhere\\wow.exe", "wow.exe"));
    }

    #[test]
    #[ignore]
    fn lists_this_computer() {
        let started = std::time::Instant::now();
        let games = scan();
        for g in &games {
            println!("{:11} {:45} {}", g.launcher, g.name, g.key);
        }
        println!("{} games in {:?}", games.len(), started.elapsed());
    }
}
