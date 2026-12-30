use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{bail, Result};
use reqwest::blocking::Client;
use windows::core::Interface;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};

use super::camera::Camera;
use super::chat_view::ChatView;
use super::layers::{Canvas, Layer, Picture};
use crate::chat::Chat;
use crate::settings::{Element, ElementKind, Shape};

const LARGEST: u32 = 8192;

pub fn imaging() -> Result<IWICImagingFactory> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        Ok(CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?)
    }
}

pub fn decode(bytes: &[u8]) -> Result<Picture> {
    let factory = imaging()?;
    unsafe {
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let decoder = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let converter = factory.CreateFormatConverter()?;
        converter.Initialize(&decoder.GetFrame(0)?, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        copy_pixels(&converter.cast()?)
    }
}

pub fn copy_pixels(source: &IWICBitmapSource) -> Result<Picture> {
    let (mut width, mut height) = (0, 0);
    unsafe { source.GetSize(&mut width, &mut height)? };
    if width == 0 || height == 0 || width > LARGEST || height > LARGEST {
        bail!("the picture has a size that cannot be used");
    }
    let mut pixels = vec![0; (width * height * 4) as usize];
    unsafe { source.CopyPixels(std::ptr::null(), width * 4, &mut pixels)? };
    Ok(Picture { width, height, pixels })
}

/// Everything that is drawn on the streams. What two streams have in common is only made once.
#[derive(Default)]
pub struct Scene {
    images: HashMap<PathBuf, Arc<Canvas>>,
    cameras: HashMap<String, Camera>,
    chats: HashMap<(u32, u32, u32), ChatView>,
}

impl Scene {
    /// Takes the elements and the frame size of every stream and gives back what to draw on each.
    pub fn arrange(&mut self, streams: &[(&[Element], (u32, u32))], chat: &Arc<Chat>, client: &Client) -> Vec<Vec<Layer>> {
        let mut next = Scene::default();
        let layers = streams
            .iter()
            .map(|(elements, size)| elements.iter().filter(|e| !e.hidden).filter_map(|e| Some(layer(e, self.take(&mut next, e, *size, chat, client)?))).collect())
            .collect();
        *self = next;
        layers
    }

    fn take(&mut self, next: &mut Scene, element: &Element, (width, height): (u32, u32), chat: &Arc<Chat>, client: &Client) -> Option<Arc<Canvas>> {
        match element.kind {
            ElementKind::Text | ElementKind::Image => {
                let path = &element.picture;
                if !next.images.contains_key(path) {
                    let canvas = self.images.remove(path).or_else(|| load(path))?;
                    next.images.insert(path.clone(), canvas);
                }
                next.images.get(path).cloned()
            }
            ElementKind::Webcam => {
                if element.camera.is_empty() {
                    return None;
                }
                let camera = next.cameras.entry(element.camera.clone()).or_insert_with(|| self.cameras.remove(&element.camera).unwrap_or_else(|| Camera::start(&element.camera)));
                Some(camera.canvas.clone())
            }
            ElementKind::Chat => {
                let part = |share: f32, whole: u32| (share * whole as f32).round().clamp(16.0, 4096.0) as u32;
                let key = (part(element.w, width), part(element.h, height), part(element.text_size, height));
                let view = next.chats.entry(key).or_insert_with(|| self.chats.remove(&key).unwrap_or_else(|| ChatView::start(key.0, key.1, key.2 as f32, chat.clone(), client.clone())));
                Some(view.canvas.clone())
            }
        }
    }
}

fn load(path: &Path) -> Option<Arc<Canvas>> {
    let picture = std::fs::read(path).map_err(Into::into).and_then(|bytes| decode(&bytes));
    match picture {
        Ok(picture) => {
            let canvas = Canvas::default();
            canvas.show(picture);
            Some(Arc::new(canvas))
        }
        Err(e) => {
            log::warn!("an element of the stream could not be loaded: {e:#}");
            None
        }
    }
}

fn layer(element: &Element, canvas: Arc<Canvas>) -> Layer {
    let Element { x, y, w, h, opacity, mirror, .. } = *element;
    let round = match element.shape {
        Shape::Square => 0.0,
        Shape::Rounded => 0.16,
        Shape::Round => 1.0,
    };
    Layer { canvas, x, y, w, h, opacity, mirror, round }
}
