use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use parking_lot::Mutex;
use reqwest::blocking::Client;
use windows::core::{implement, w, Interface, Ref, BOOL, HSTRING};
use windows::Win32::Foundation::E_NOTIMPL;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::*;
use windows_numerics::Vector2;

use super::layers::{Canvas, Picture};
use super::scene::{copy_pixels, decode, imaging};
use crate::chat::{Chat, Message};

const MOST_EMOTES: usize = 300;
const NAMES: [u32; 8] = [0x90bce0, 0xe0a890, 0xa5d6a7, 0xce9fe0, 0xe0d590, 0x90e0d5, 0xe090b4, 0xb4b8f0];

type Emotes = Arc<Mutex<HashMap<String, Option<Arc<Picture>>>>>;

/// Paints the newest chat messages so they can be laid over the stream.
pub struct ChatView {
    pub canvas: Arc<Canvas>,
    stop: Arc<AtomicBool>,
}

impl ChatView {
    pub fn start(width: u32, height: u32, text_size: f32, chat: Arc<Chat>, client: Client) -> Self {
        let view = Self { canvas: Arc::default(), stop: Arc::default() };
        let (canvas, stop) = (view.canvas.clone(), view.stop.clone());
        let _ = thread::Builder::new().name("chat view".into()).spawn(move || {
            let result = Brush::new(width, height, text_size).and_then(|brush| repaint(&brush, &canvas, &stop, &chat, &client));
            if let Err(e) = result {
                log::error!("the chat is not shown on the stream: {e:#}");
            }
        });
        view
    }
}

impl Drop for ChatView {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn repaint(brush: &Brush, canvas: &Canvas, stop: &AtomicBool, chat: &Chat, client: &Client) -> Result<()> {
    let emotes = Emotes::default();
    let mut painted = None;
    while !stop.load(Ordering::Relaxed) {
        let state = (chat.version(), emotes.lock().values().flatten().count());
        if painted != Some(state) {
            let messages = chat.latest(60);
            fetch_emotes(&messages, &emotes, client);
            canvas.show(brush.paint(&messages, &emotes)?);
            painted = Some(state);
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn fetch_emotes(messages: &[Arc<Message>], emotes: &Emotes, client: &Client) {
    let mut known = emotes.lock();
    if known.len() > MOST_EMOTES {
        known.retain(|url, _| messages.iter().flat_map(|m| &m.parts).any(|p| p.image.as_ref() == Some(url)));
    }
    let mut missing = Vec::new();
    for url in messages.iter().flat_map(|m| &m.parts).filter_map(|p| p.image.as_ref()) {
        if !known.contains_key(url) {
            known.insert(url.clone(), None);
            missing.push(url.clone());
        }
    }
    drop(known);
    if missing.is_empty() {
        return;
    }
    let (emotes, client) = (emotes.clone(), client.clone());
    thread::spawn(move || {
        for url in missing {
            let picture = client.get(&url).send().and_then(|r| r.error_for_status()).and_then(|r| r.bytes()).map_err(Into::into).and_then(|bytes| decode(&bytes));
            match picture {
                Ok(picture) => drop(emotes.lock().insert(url, Some(Arc::new(picture)))),
                Err(e) => log::info!("an emote could not be loaded: {e:#}"),
            }
        }
    });
}

/// Keeps room for an emote in the text. The picture itself is drawn afterwards.
#[implement(IDWriteInlineObject)]
struct Gap {
    size: f32,
}

impl IDWriteInlineObject_Impl for Gap_Impl {
    fn Draw(&self, _: *const c_void, _: Ref<IDWriteTextRenderer>, _: f32, _: f32, _: BOOL, _: BOOL, _: Ref<windows::core::IUnknown>) -> windows::core::Result<()> {
        Ok(())
    }

    fn GetMetrics(&self) -> windows::core::Result<DWRITE_INLINE_OBJECT_METRICS> {
        Ok(DWRITE_INLINE_OBJECT_METRICS { width: self.size, height: self.size, baseline: self.size * 0.78, supportsSideways: false.into() })
    }

    fn GetOverhangMetrics(&self) -> windows::core::Result<DWRITE_OVERHANG_METRICS> {
        Err(E_NOTIMPL.into())
    }

    fn GetBreakConditions(&self, before: *mut DWRITE_BREAK_CONDITION, after: *mut DWRITE_BREAK_CONDITION) -> windows::core::Result<()> {
        unsafe {
            *before = DWRITE_BREAK_CONDITION_CAN_BREAK;
            *after = DWRITE_BREAK_CONDITION_CAN_BREAK;
        }
        Ok(())
    }
}

struct Brush {
    imaging: IWICImagingFactory,
    drawing: ID2D1Factory,
    writing: IDWriteFactory,
    font: IDWriteTextFormat,
    width: u32,
    height: u32,
    size: f32,
}

struct Line {
    layout: IDWriteTextLayout,
    name: DWRITE_TEXT_RANGE,
    color: u32,
    emotes: Vec<(u32, Arc<Picture>)>,
    height: f32,
}

fn color(rgb: u32, alpha: f32) -> D2D1_COLOR_F {
    let part = |shift: u32| (rgb >> shift & 0xff) as f32 / 255.0;
    D2D1_COLOR_F { r: part(16), g: part(8), b: part(0), a: alpha }
}

fn name_color(message: &Message) -> u32 {
    let own = message.color.as_deref().and_then(|c| u32::from_str_radix(c.trim_start_matches('#'), 16).ok());
    let rgb = own.unwrap_or_else(|| NAMES[message.name.bytes().fold(0usize, |sum, b| sum.wrapping_mul(31).wrapping_add(b as usize)) % NAMES.len()]);
    // dark names cannot be read on a game
    let part = |shift: u32| rgb >> shift & 0xff;
    let light = (part(16) * 3 + part(8) * 6 + part(0)) / 10;
    if light >= 110 {
        return rgb;
    }
    let lift = |shift: u32| (part(shift) + (255 - part(shift)) * (130 - light) / 200) << shift;
    lift(16) | lift(8) | lift(0)
}

fn geist(factory: &IDWriteFactory) -> Result<IDWriteFontCollection> {
    unsafe {
        let factory: IDWriteFactory5 = factory.cast()?;
        let loader = factory.CreateInMemoryFontFileLoader()?;
        factory.RegisterFontFileLoader(&loader)?;
        let bytes = include_bytes!("../../assets/geist.ttf");
        let file = loader.CreateInMemoryFontFileReference(&factory, bytes.as_ptr() as _, bytes.len() as u32, None)?;
        let builder = factory.CreateFontSetBuilder()?;
        builder.AddFontFile(&file)?;
        Ok(factory.CreateFontCollectionFromFontSet(&builder.CreateFontSet()?)?.cast()?)
    }
}

impl Brush {
    fn new(width: u32, height: u32, size: f32) -> Result<Self> {
        let imaging = imaging()?;
        unsafe {
            let writing: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)?;
            let fonts = geist(&writing).inspect_err(|e| log::warn!("the chat uses another font: {e:#}")).ok();
            let family = if fonts.is_some() { w!("Sawthat Geist") } else { w!("Segoe UI") };
            let font = writing.CreateTextFormat(family, fonts.as_ref(), DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us"))?;
            Ok(Self { imaging, drawing: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?, writing, font, width, height, size })
        }
    }

    fn line(&self, message: &Message, emotes: &HashMap<String, Option<Arc<Picture>>>) -> Result<Line> {
        let mut text = message.name.clone();
        let name = DWRITE_TEXT_RANGE { startPosition: 0, length: text.encode_utf16().count() as u32 };
        if let Some(paid) = &message.paid {
            text += &format!(" ({paid})");
        }
        text += "  ";
        let mut found = Vec::new();
        for part in &message.parts {
            match part.image.as_ref().and_then(|url| emotes.get(url)?.clone()) {
                Some(picture) => {
                    found.push((text.encode_utf16().count() as u32, picture));
                    text.push('\u{fffc}');
                }
                None => text += &part.text,
            }
        }
        unsafe {
            let wide: Vec<u16> = HSTRING::from(text).to_vec();
            let layout = self.writing.CreateTextLayout(&wide, &self.font, self.width as f32 - self.size * 0.3, 10_000.0)?;
            layout.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)?;
            layout.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, name)?;
            for (at, _) in &found {
                let gap: IDWriteInlineObject = Gap { size: self.size * 1.4 }.into();
                layout.SetInlineObject(&gap, DWRITE_TEXT_RANGE { startPosition: *at, length: 1 })?;
            }
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            Ok(Line { layout, name, color: name_color(message), emotes: found, height: metrics.height })
        }
    }

    fn paint(&self, messages: &[Arc<Message>], emotes: &Emotes) -> Result<Picture> {
        let emotes = emotes.lock().clone();
        unsafe {
            let bitmap = self.imaging.CreateBitmap(self.width, self.height, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
            let options = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            let target = self.drawing.CreateWicBitmapRenderTarget(&bitmap, &options)?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            target.BeginDraw();
            target.Clear(Some(&color(0, 0.0)));
            let white = target.CreateSolidColorBrush(&color(0xffffff, 1.0), None)?;
            let shadow = target.CreateSolidColorBrush(&color(0, 0.75), None)?;
            let offset = (self.size / 16.0).max(1.0);
            let mut bottom = self.height as f32 - offset;
            for message in messages.iter().rev() {
                let line = self.line(message, &emotes)?;
                let top = bottom - line.height;
                target.DrawTextLayout(Vector2 { X: offset, Y: top + offset }, &line.layout, &shadow, D2D1_DRAW_TEXT_OPTIONS_NONE);
                let name = target.CreateSolidColorBrush(&color(line.color, 1.0), None)?;
                line.layout.SetDrawingEffect(&name, line.name)?;
                target.DrawTextLayout(Vector2 { X: 0.0, Y: top }, &line.layout, &white, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
                for (at, picture) in &line.emotes {
                    self.draw_emote(&target, &line.layout, *at, picture, top)?;
                }
                bottom = top - self.size * 0.35;
                if bottom < 0.0 {
                    break;
                }
            }
            target.EndDraw(None, None)?;
            copy_pixels(&bitmap.cast()?).context("the chat could not be painted")
        }
    }

    unsafe fn draw_emote(&self, target: &ID2D1RenderTarget, layout: &IDWriteTextLayout, at: u32, picture: &Picture, top: f32) -> Result<()> {
        let (mut x, mut y, mut spot) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default());
        layout.HitTestTextPosition(at, false, &mut x, &mut y, &mut spot)?;
        let format = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };
        let size = D2D_SIZE_U { width: picture.width, height: picture.height };
        let bitmap = target.CreateBitmap(size, Some(picture.pixels.as_ptr() as _), picture.width * 4, &D2D1_BITMAP_PROPERTIES { pixelFormat: format, dpiX: 96.0, dpiY: 96.0 })?;
        let scale = (spot.width / picture.width as f32).min(self.size * 1.4 / picture.height as f32);
        let (w, h) = (picture.width as f32 * scale, picture.height as f32 * scale);
        let (left, middle) = (spot.left + (spot.width - w) / 2.0, top + spot.top + spot.height / 2.0);
        let place = D2D_RECT_F { left, top: middle - h / 2.0, right: left + w, bottom: middle + h / 2.0 };
        target.DrawBitmap(&bitmap, Some(&place), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::tests::message;
    use crate::chat::Part;

    #[test]
    fn messages_are_painted_from_the_bottom_up() {
        let brush = Brush::new(400, 200, 20.0).unwrap();
        let emotes = Emotes::default();
        let red = Picture { width: 2, height: 2, pixels: [0, 0, 255, 255].repeat(4) };
        emotes.lock().insert("red".into(), Some(Arc::new(red)));
        let mut said = message("1", "a message that is long enough to need a second line here");
        said.parts.push(Part { text: "red".into(), image: Some("red".into()) });
        let picture = brush.paint(&[Arc::new(said)], &emotes).unwrap();
        assert_eq!((picture.width, picture.height), (400, 200));
        let filled = |rows: std::ops::Range<usize>| picture.pixels[rows.start * 1600..rows.end * 1600].chunks_exact(4).filter(|p| p[3] > 0).count();
        assert_eq!(filled(0..100), 0);
        assert!(filled(150..200) > 500);
        assert!(picture.pixels.chunks_exact(4).filter(|p| *p == [0, 0, 255, 255]).count() > 300);
    }

    #[test]
    fn dark_names_are_lifted() {
        let mut dark = message("1", "hi");
        dark.color = Some("#0000FF".into());
        assert_ne!(name_color(&dark), 0x0000ff);
        dark.color = Some("#FFA600".into());
        assert_eq!(name_color(&dark), 0xffa600);
        dark.color = None;
        assert!(NAMES.contains(&name_color(&dark)));
    }
}
