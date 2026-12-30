use std::sync::Arc;

use anyhow::Result;
use parking_lot::Mutex;
use windows::core::Interface;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGISurface};
use windows_numerics::Matrix3x2;

use super::video::Gpu;

/// Premultiplied bgra, top row first.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Holds the newest picture of something that can change while it is shown.
#[derive(Default)]
pub struct Canvas(Mutex<Option<Arc<Picture>>>);

impl Canvas {
    pub fn show(&self, picture: Picture) {
        *self.0.lock() = Some(Arc::new(picture));
    }

    pub fn clear(&self) {
        *self.0.lock() = None;
    }

    pub fn picture(&self) -> Option<Arc<Picture>> {
        self.0.lock().clone()
    }
}

/// A picture on top of the game. The place is a part of the frame, from 0 to 1.
#[derive(Clone)]
pub struct Layer {
    pub canvas: Arc<Canvas>,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub opacity: f32,
    pub mirror: bool,
    /// How round the corners are, from 0 to 1.
    pub round: f32,
}

pub struct Painter {
    context: ID2D1DeviceContext,
    width: f32,
    height: f32,
    bitmaps: Vec<(Arc<Picture>, ID2D1Bitmap1)>,
}

const fn pixels(alpha: D2D1_ALPHA_MODE) -> D2D1_PIXEL_FORMAT {
    D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: alpha }
}

impl Painter {
    pub fn new(gpu: &Gpu, target: &ID3D11Texture2D, width: u32, height: u32) -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let device = factory.CreateDevice(&gpu.device.cast::<IDXGIDevice>()?)?;
            let context = device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let options = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: pixels(D2D1_ALPHA_MODE_IGNORE),
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let surface = context.CreateBitmapFromDxgiSurface(&target.cast::<IDXGISurface>()?, Some(&options))?;
            context.SetTarget(&surface);
            Ok(Self { context, width: width as f32, height: height as f32, bitmaps: Vec::new() })
        }
    }

    pub fn draw(&mut self, layers: &[Layer]) -> Result<()> {
        let pictures: Vec<_> = layers.iter().filter_map(|layer| Some((layer, layer.canvas.picture()?))).collect();
        let mut before = std::mem::take(&mut self.bitmaps);
        for (_, picture) in &pictures {
            if self.bitmaps.iter().any(|(known, _)| Arc::ptr_eq(known, picture)) {
                continue;
            }
            let bitmap = match before.iter().position(|(known, _)| Arc::ptr_eq(known, picture)) {
                Some(place) => before.swap_remove(place).1,
                None => self.upload(picture)?,
            };
            self.bitmaps.push((picture.clone(), bitmap));
        }
        unsafe {
            self.context.BeginDraw();
            let painted = pictures.iter().try_for_each(|(layer, picture)| self.paint(layer, picture));
            self.context.EndDraw(None, None)?;
            painted
        }
    }

    fn upload(&self, picture: &Picture) -> Result<ID2D1Bitmap1> {
        let size = D2D_SIZE_U { width: picture.width, height: picture.height };
        let options = D2D1_BITMAP_PROPERTIES1 { pixelFormat: pixels(D2D1_ALPHA_MODE_PREMULTIPLIED), dpiX: 96.0, dpiY: 96.0, ..Default::default() };
        Ok(unsafe { self.context.CreateBitmap(size, Some(picture.pixels.as_ptr() as _), picture.width * 4, &options)? })
    }

    unsafe fn paint(&self, layer: &Layer, picture: &Arc<Picture>) -> Result<()> {
        let Some((_, bitmap)) = self.bitmaps.iter().find(|(known, _)| Arc::ptr_eq(known, picture)) else { return Ok(()) };
        let (left, top, w, h) = (layer.x * self.width, layer.y * self.height, layer.w * self.width, layer.h * self.height);
        if w < 1.0 || h < 1.0 {
            return Ok(());
        }
        // fills the whole place and loses what sticks out, so a webcam is never squashed
        let scale = (w / picture.width as f32).max(h / picture.height as f32);
        let (spare_x, spare_y) = ((w - picture.width as f32 * scale) / 2.0, (h - picture.height as f32 * scale) / 2.0);
        let place = if layer.mirror {
            Matrix3x2 { M11: -scale, M12: 0.0, M21: 0.0, M22: scale, M31: left + w - spare_x, M32: top + spare_y }
        } else {
            Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: left + spare_x, M32: top + spare_y }
        };
        let brush = self.context.CreateBitmapBrush(
            bitmap,
            Some(&D2D1_BITMAP_BRUSH_PROPERTIES1 {
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: if scale == 1.0 { D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR } else { D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC },
            }),
            Some(&D2D1_BRUSH_PROPERTIES { opacity: layer.opacity, transform: place }),
        )?;
        let radius = layer.round * w.min(h) / 2.0;
        let rect = D2D_RECT_F { left, top, right: left + w, bottom: top + h };
        self.context.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius }, &brush);
        Ok(())
    }
}
