use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use windows::core::{Interface, HSTRING};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Programs, IShellLinkW, SHGetKnownFolderPath, ShellLink, KF_FLAG_DEFAULT};

use crate::devices::take_string;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Place {
    Programs,
    Desktop,
}

#[derive(Serialize)]
pub struct Shortcuts {
    programs: bool,
    desktop: bool,
}

fn location(app: &AppHandle, place: Place) -> Result<PathBuf> {
    let folder = match place {
        Place::Programs => FOLDERID_Programs,
        Place::Desktop => FOLDERID_Desktop,
    };
    let folder = unsafe { take_string(SHGetKnownFolderPath(&folder, KF_FLAG_DEFAULT, None)?) };
    Ok(Path::new(&folder).join(format!("{}.lnk", app.package_info().name)))
}

pub fn existing(app: &AppHandle) -> Shortcuts {
    let exists = |place| location(app, place).is_ok_and(|file| file.exists());
    Shortcuts { programs: exists(Place::Programs), desktop: exists(Place::Desktop) }
}

pub fn set(app: &AppHandle, place: Place, on: bool) -> Result<()> {
    let file = location(app, place)?;
    if on {
        create(&file, &std::env::current_exe()?, &app.config().identifier)?;
    } else if file.exists() {
        fs::remove_file(file)?;
    }
    Ok(())
}

fn create(file: &Path, exe: &Path, app_id: &str) -> Result<()> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(exe))?;
        link.SetWorkingDirectory(&HSTRING::from(exe.parent().unwrap_or(exe)))?;
        let properties: IPropertyStore = link.cast()?;
        properties.SetValue(&PKEY_AppUserModel_ID, &PROPVARIANT::from(app_id))?;
        properties.Commit()?;
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(file), true)?;
    }
    Ok(())
}
