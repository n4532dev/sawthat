use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use anyhow::{anyhow, Result};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::media;
use crate::settings::write_atomic;
use crate::uploads::Service;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Recording,
    Clip,
}

impl Kind {
    pub fn folder(self) -> &'static str {
        match self {
            Kind::Recording => "recordings",
            Kind::Clip => "clips",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub kind: Kind,
    pub path: PathBuf,
    pub title: String,
    pub game: String,
    pub created: i64,
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub size: u64,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub tracks: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub uploads: BTreeMap<Service, String>,
}

pub struct Library {
    items: Mutex<Vec<Item>>,
    file: PathBuf,
    cache: PathBuf,
}

pub fn new_id() -> String {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    format!("{:x}{:02x}", chrono::Local::now().timestamp_millis(), COUNT.fetch_add(1, Ordering::Relaxed) & 0xFF)
}

pub fn safe_name(name: &str) -> String {
    let cleaned: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).collect();
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let cleaned: String = cleaned.trim_matches(['.', ' ']).chars().take(80).collect();
    if cleaned.is_empty() { "untitled".into() } else { cleaned }
}

pub fn new_path(folder: &Path, kind: Kind, game: &str, name: &str) -> PathBuf {
    free_path(&game_folder(folder, kind, game), name)
}

pub fn export_path(folder: &Path, kind: Kind, game: &str, name: &str) -> PathBuf {
    free_path(&game_folder(folder, kind, game).join("exported"), name)
}

fn game_folder(folder: &Path, kind: Kind, game: &str) -> PathBuf {
    folder.join(kind.folder()).join(safe_name(game))
}

fn free_path(dir: &Path, name: &str) -> PathBuf {
    let name = safe_name(name);
    let mut path = dir.join(format!("{name}.mp4"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{name} ({n}).mp4"));
        n += 1;
    }
    path
}

impl Library {
    pub fn load(file: PathBuf, cache: PathBuf) -> Self {
        let items = match fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
                log::error!("library could not be read, rebuilding it from the folder: {e}");
                let _ = fs::copy(&file, file.with_extension("broken.json"));
                Vec::new()
            }),
            Err(_) => Vec::new(),
        };
        Self { items: Mutex::new(items), file, cache }
    }

    pub fn cache_dir(&self, id: &str) -> PathBuf {
        self.cache.join(id)
    }

    pub fn all(&self) -> Vec<Item> {
        self.items.lock().clone()
    }

    pub fn get(&self, id: &str) -> Result<Item> {
        self.items.lock().iter().find(|i| i.id == id).cloned().ok_or_else(|| anyhow!("that video is no longer in the library"))
    }

    fn store(&self, items: &[Item]) {
        let saved = serde_json::to_vec(items).map_err(Into::into).and_then(|bytes| write_atomic(&self.file, &bytes));
        if let Err(e) = saved {
            log::error!("library could not be saved: {e:#}");
        }
    }

    pub fn add(&self, item: Item) {
        let mut items = self.items.lock();
        items.push(item);
        self.store(&items);
    }

    pub fn update(&self, id: &str, change: impl FnOnce(&mut Item)) -> Result<()> {
        let mut items = self.items.lock();
        change(items.iter_mut().find(|i| i.id == id).ok_or_else(|| anyhow!("that video is no longer in the library"))?);
        self.store(&items);
        Ok(())
    }

    pub fn remove(&self, ids: &[String]) -> Result<()> {
        let doomed: Vec<Item> = self.items.lock().iter().filter(|i| ids.contains(&i.id)).cloned().collect();
        let mut failed = None;
        for item in doomed {
            if item.path.exists() {
                if let Err(e) = trash::delete(&item.path) {
                    log::error!("could not delete {}: {e}", item.path.display());
                    failed = Some(anyhow!("could not delete {}", item.title));
                    continue;
                }
            }
            let _ = fs::remove_dir_all(self.cache_dir(&item.id));
            self.items.lock().retain(|i| i.id != item.id);
        }
        self.store(&self.items.lock());
        failed.map_or(Ok(()), Err)
    }

    pub fn sync(&self, folder: &Path, busy: &[PathBuf], changed: impl Fn()) {
        if !folder.exists() {
            return;
        }
        let before = self.items.lock().len();
        let drive_missing = |path: &Path| path.ancestors().last().is_some_and(|root| !root.exists());
        self.items.lock().retain(|i| i.path.exists() || drive_missing(&i.path));
        if self.items.lock().len() != before {
            self.store(&self.items.lock());
            changed();
        }

        for kind in [Kind::Recording, Kind::Clip] {
            for path in videos_in(&folder.join(kind.folder())) {
                if busy.contains(&path) || self.items.lock().iter().any(|i| i.path == path) {
                    continue;
                }
                match self.import(&path, kind, folder) {
                    Ok(item) => {
                        self.add(item);
                        changed();
                    }
                    Err(e) => log::warn!("skipped {}: {e:#}", path.display()),
                }
            }
        }
    }

    fn import(&self, path: &Path, kind: Kind, folder: &Path) -> Result<Item> {
        let info = media::probe(path)?;
        let meta = fs::metadata(path)?;
        let modified = meta.modified()?.duration_since(UNIX_EPOCH)?.as_millis() as i64;
        let game = path
            .strip_prefix(folder.join(kind.folder()))
            .ok()
            .filter(|p| p.components().count() > 1)
            .and_then(|p| p.components().next())
            .map_or("other".into(), |c| c.as_os_str().to_string_lossy().to_lowercase());
        let item = Item {
            id: new_id(),
            kind,
            path: path.to_path_buf(),
            title: path.file_stem().unwrap_or_default().to_string_lossy().to_lowercase(),
            game,
            created: modified - (info.duration * 1000.0) as i64,
            duration: info.duration,
            width: info.width,
            height: info.height,
            fps: info.fps,
            size: meta.len(),
            favorite: false,
            tracks: info.tracks,
            edit: None,
            uploads: BTreeMap::new(),
        };
        if let Err(e) = media::make_previews(&item.path, item.duration, &self.cache_dir(&item.id)) {
            log::warn!("no preview for {}: {e:#}", path.display());
        }
        Ok(item)
    }
}

fn videos_in(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(videos_in(&path));
        } else if path.extension().is_some_and(|e| ["mp4", "mkv", "mov", "webm"].contains(&e.to_string_lossy().to_lowercase().as_str())) {
            found.push(path);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_safe_for_windows() {
        assert_eq!(safe_name("honkai: star rail"), "honkai star rail");
        assert_eq!(safe_name("..\\..\\evil?"), "evil");
        assert_eq!(safe_name("  . "), "untitled");
    }

    #[test]
    fn exports_go_next_to_the_videos_of_their_game() {
        let folder = Path::new("v:\\sawthat");
        assert_eq!(export_path(folder, Kind::Recording, "rust", "raid"), folder.join("recordings\\rust\\exported\\raid.mp4"));
        assert_eq!(export_path(folder, Kind::Clip, "rust", "raid"), folder.join("clips\\rust\\exported\\raid.mp4"));
    }
}
