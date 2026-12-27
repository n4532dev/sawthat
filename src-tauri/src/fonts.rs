use std::collections::BTreeMap;

use anyhow::Result;
use serde::Serialize;
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteFont, IDWriteFontCollection, IDWriteLocalizedStrings, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_SIMULATIONS_NONE, DWRITE_FONT_STYLE_NORMAL, DWRITE_INFORMATIONAL_STRING_WIN32_FAMILY_NAMES,
};
use windows_core::{w, BOOL};

#[derive(Debug, Serialize)]
pub struct Font {
    pub name: String,
    pub family: String,
    pub weight: i32,
    pub stretch: i32,
    pub italic: bool,
}

/// Every text font on this computer under the name windows shows for it, with its boldest upright face.
pub fn installed() -> Result<Vec<Font>> {
    let mut fonts: BTreeMap<String, Font> = BTreeMap::new();
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let mut collection: Option<IDWriteFontCollection> = None;
        factory.GetSystemFontCollection(&mut collection, true)?;
        let Some(collection) = collection else { return Ok(Vec::new()) };
        for i in 0..collection.GetFontFamilyCount() {
            let Ok(family) = collection.GetFontFamily(i) else { continue };
            let Ok(family_name) = family.GetFamilyNames().and_then(|names| english(&names)) else { continue };
            for face in (0..family.GetFontCount()).filter_map(|n| family.GetFont(n).ok()) {
                if face.IsSymbolFont().as_bool() || face.GetSimulations() != DWRITE_FONT_SIMULATIONS_NONE {
                    continue;
                }
                let font = Font {
                    name: windows_name(&face).unwrap_or_else(|| family_name.clone()),
                    family: family_name.clone(),
                    weight: face.GetWeight().0,
                    stretch: face.GetStretch().0,
                    italic: face.GetStyle() != DWRITE_FONT_STYLE_NORMAL,
                };
                let key = font.name.to_lowercase();
                if fonts.get(&key).is_none_or(|known| (!font.italic, font.weight) > (!known.italic, known.weight)) {
                    fonts.insert(key, font);
                }
            }
        }
    }
    Ok(fonts.into_values().collect())
}

unsafe fn windows_name(face: &IDWriteFont) -> Option<String> {
    let mut names = None;
    let mut exists = BOOL::default();
    face.GetInformationalStrings(DWRITE_INFORMATIONAL_STRING_WIN32_FAMILY_NAMES, &mut names, &mut exists).ok()?;
    english(&names?).ok()
}

unsafe fn english(names: &IDWriteLocalizedStrings) -> windows_core::Result<String> {
    let (mut index, mut exists) = (0, BOOL::default());
    names.FindLocaleName(w!("en-us"), &mut index, &mut exists)?;
    let index = if exists.as_bool() { index } else { 0 };
    let mut name = vec![0; names.GetStringLength(index)? as usize + 1];
    names.GetString(index, &mut name)?;
    name.pop();
    Ok(String::from_utf16_lossy(&name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_text_fonts_with_their_own_weight() {
        let fonts = installed().unwrap();
        let weight = |name: &str| fonts.iter().find(|f| f.name == name).map(|f| f.weight);
        assert_eq!((weight("Arial"), weight("Arial Black"), weight("Impact"), weight("Webdings")), (Some(700), Some(900), Some(400), None));
        println!("{}", serde_json::to_string(&fonts).unwrap());
    }
}
