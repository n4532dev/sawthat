use std::f32::consts::TAU;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use parking_lot::Mutex;
use serde::Deserialize;
use windows::core::PCWSTR;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FLAGS, SND_MEMORY, SND_NODEFAULT};

use crate::media;
use crate::settings::General;

const RATE: u32 = 48_000;

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Sound {
    Saved,
    On,
    Off,
}

impl Sound {
    fn file(self, data_dir: &Path) -> PathBuf {
        let name = match self {
            Sound::Saved => "saved.pcm",
            Sound::On => "on.pcm",
            Sound::Off => "off.pcm",
        };
        data_dir.join("sounds").join(name)
    }

    fn built_in(self) -> Vec<i16> {
        match self {
            Sound::Saved => chime(&[660.0, 990.0]),
            Sound::On => chime(&[523.0, 784.0]),
            Sound::Off => chime(&[784.0, 523.0]),
        }
    }
}

pub fn import(sound: Sound, from: &Path, data_dir: &Path) -> Result<()> {
    let file = sound.file(data_dir);
    fs::create_dir_all(file.parent().unwrap())?;
    let temp = file.with_extension("tmp");
    let decoded = media::decode_sound(from, &temp);
    if decoded.is_err() || fs::metadata(&temp)?.len() == 0 {
        log::warn!("sound was not imported: {decoded:?}");
        let _ = fs::remove_file(&temp);
        bail!("there is no sound in that file");
    }
    fs::rename(&temp, &file)?;
    Ok(())
}

pub fn play(sound: Sound, general: &General, data_dir: &Path) {
    static PLAYING: Mutex<Vec<u8>> = Mutex::new(Vec::new());
    let samples = if general.custom_sounds.name(sound).is_empty() { None } else { read(&sound.file(data_dir)) };
    let next = wave(&samples.unwrap_or_else(|| sound.built_in()), general.sound_volume);
    let mut playing = PLAYING.lock();
    unsafe {
        let _ = PlaySoundW(PCWSTR::null(), None, SND_FLAGS(0));
        *playing = next;
        let _ = PlaySoundW(PCWSTR(playing.as_ptr() as *const u16), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}

fn read(file: &Path) -> Option<Vec<i16>> {
    let bytes = fs::read(file).inspect_err(|e| log::warn!("custom sound could not be read: {e}")).ok()?;
    Some(bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect())
}

fn chime(notes: &[f32]) -> Vec<i16> {
    const NOTE: usize = 3400;
    (0..notes.len() * NOTE + NOTE * 2)
        .flat_map(|i| {
            let mix: f32 = notes
                .iter()
                .enumerate()
                .filter(|(n, _)| i >= n * NOTE)
                .map(|(n, hz)| {
                    let t = (i - n * NOTE) as f32 / RATE as f32;
                    (t * hz * TAU).sin() * (-t * 38.0).exp() * (t * 900.0).min(1.0)
                })
                .sum();
            [(mix * 10_400.0) as i16; 2]
        })
        .collect()
}

fn wave(samples: &[i16], volume: f32) -> Vec<u8> {
    let bytes = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    for v in [16u32, 0x0002_0001, RATE, RATE * 4, 0x0010_0004] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&bytes.to_le_bytes());
    samples.iter().for_each(|s| out.extend_from_slice(&((*s as f32 * volume) as i16).to_le_bytes()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_scales_the_samples() {
        let samples = |volume| wave(&[1000, -1000], volume)[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect::<Vec<_>>();
        assert_eq!(samples(1.0), [1000, -1000]);
        assert_eq!(samples(0.5), [500, -500]);
        assert_eq!(samples(0.0), [0, 0]);
    }

    #[test]
    #[ignore]
    fn imports_sounds_and_refuses_other_files() {
        let dir = std::env::temp_dir().join(format!("sawthat-sounds-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let source = dir.join("long.wav");
        fs::write(&source, wave(&vec![8000; RATE as usize * 2 * 12], 1.0)).unwrap();
        import(Sound::On, &source, &dir).unwrap();
        let samples = read(&Sound::On.file(&dir)).unwrap();
        assert_eq!(samples.len(), RATE as usize * 2 * 10);
        assert!(samples[1000] == 8000 && samples.last().unwrap().abs() < 50);

        let text = dir.join("not a sound.mp3");
        fs::write(&text, "hello").unwrap();
        assert!(import(Sound::On, &text, &dir).is_err());
        assert_eq!(read(&Sound::On.file(&dir)).unwrap().len(), samples.len());
        fs::remove_dir_all(&dir).unwrap();
    }
}
