//! Hands a decoded picture to the GPU where it lies: nothing is copied.

use std::ptr::{NonNull, null_mut};

use comet_video::Image;
use nsh_gpu::wgpu::{self, hal};
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_core_foundation::CFRetained;
use objc2_core_video::{
    CVMetalTextureCache, CVMetalTextureGetTexture, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane,
    CVPixelBufferGetHeightOfPlane, CVPixelBufferGetWidthOfPlane, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
    CVPixelBufferUnlockBaseAddress,
};
use objc2_metal::{MTLDevice, MTLPixelFormat, MTLTextureType};

pub struct Planes(CFRetained<CVMetalTextureCache>);

// SAFETY: the cache is used by one renderer, whichever thread that is on.
unsafe impl Send for Planes {}
unsafe impl Sync for Planes {}

/// Kept until the GPU is done with the texture.
struct Kept(#[expect(dead_code)] CFRetained<objc2_core_video::CVMetalTexture>, #[expect(dead_code)] Image);
// SAFETY: only dropped elsewhere, and the counts are atomic.
unsafe impl Send for Kept {}
unsafe impl Sync for Kept {}

impl Planes {
    /// `None` where the GPU is not reached through Metal.
    pub fn new(device: &wgpu::Device) -> Option<Self> {
        // SAFETY: the device is only borrowed; the cache keeps it.
        unsafe {
            let hal = device.as_hal::<hal::api::Metal>()?;
            let metal: &Retained<ProtocolObject<dyn MTLDevice>> = hal.raw_device();
            let mut made = null_mut();
            let status = CVMetalTextureCache::create(None, None, metal, None, NonNull::from(&mut made));
            if status != 0 {
                log::error!("planes: no texture cache: {status}");
            }
            Some(Self(CFRetained::from_raw(NonNull::new(made)?)))
        }
    }

    /// Brightness and color.
    pub fn of(&self, device: &wgpu::Device, image: &Image) -> Option<[wgpu::Texture; 2]> {
        let one = |plane, metal, format| self.plane(device, image, plane, metal, format);
        Some([
            one(0, MTLPixelFormat::R8Unorm, wgpu::TextureFormat::R8Unorm)?,
            one(1, MTLPixelFormat::RG8Unorm, wgpu::TextureFormat::Rg8Unorm)?,
        ])
    }

    fn plane(
        &self,
        device: &wgpu::Device,
        image: &Image,
        plane: usize,
        metal: MTLPixelFormat,
        format: wgpu::TextureFormat,
    ) -> Option<wgpu::Texture> {
        let (width, height) = (CVPixelBufferGetWidthOfPlane(&image.0, plane), CVPixelBufferGetHeightOfPlane(&image.0, plane));
        // SAFETY: the texture has the size and format it is said to have, and
        // what it lies in is kept until wgpu lets go of it.
        unsafe {
            let mut made = null_mut();
            let status = CVMetalTextureCache::create_texture_from_image(
                None,
                &self.0,
                &image.0,
                None,
                metal,
                width,
                height,
                plane,
                NonNull::from(&mut made),
            );
            let Some(made) = NonNull::new(made).filter(|_| status == 0) else {
                log::error!("planes: no texture: {status}");
                return None;
            };
            let made = CFRetained::from_raw(made);
            let raw = CVMetalTextureGetTexture(&made)?;
            let kept = Kept(made, image.clone());
            let size = wgpu::Extent3d { width: width as u32, height: height as u32, depth_or_array_layers: 1 };
            let texture = hal::metal::Device::texture_from_raw(
                raw,
                format,
                MTLTextureType::Type2D,
                1,
                1,
                hal::CopyExtent { width: size.width, height: size.height, depth: 1 },
                Some(Box::new(move || drop(kept))),
            );
            let look = wgpu::TextureDescriptor {
                label: Some("film"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            };
            Some(device.create_texture_from_hal::<hal::api::Metal>(texture, &look, wgpu::TextureUses::RESOURCE))
        }
    }
}

/// Reads some pixels: `ask` gets a function from a place, each side from 0
/// to 1, to its color.
pub fn sample<T>(image: &Image, ask: impl FnOnce(&dyn Fn(f32, f32) -> [u8; 3]) -> T) -> Option<T> {
    let image = &*image.0;
    // SAFETY: locked for reading while it is read, and inside its bounds.
    unsafe {
        if CVPixelBufferLockBaseAddress(image, CVPixelBufferLockFlags::ReadOnly) != 0 {
            return None;
        }
        let plane = |n| {
            let start = CVPixelBufferGetBaseAddressOfPlane(image, n).cast::<u8>().cast_const();
            let size = (CVPixelBufferGetWidthOfPlane(image, n), CVPixelBufferGetHeightOfPlane(image, n));
            (start, CVPixelBufferGetBytesPerRowOfPlane(image, n), size)
        };
        let (light, tint) = (plane(0), plane(1));
        let read = |(start, stride, (w, h)): (*const u8, usize, (usize, usize)), x: f32, y: f32, each: usize, part: usize| {
            let (x, y) = (((x * w as f32) as usize).min(w - 1), ((y * h as f32) as usize).min(h - 1));
            f32::from(*start.add(y * stride + x * each + part))
        };
        let color = |x: f32, y: f32| {
            let (l, b, r) = (read(light, x, y, 1, 0), read(tint, x, y, 2, 0) - 128.0, read(tint, x, y, 2, 1) - 128.0);
            [l + 1.5748 * r, l - 0.1873 * b - 0.4681 * r, l + 1.8556 * b].map(|c| c.clamp(0.0, 255.0) as u8)
        };
        let fine = !light.0.is_null() && !tint.0.is_null() && light.2.0 > 0 && tint.2.0 > 0;
        let out = fine.then(|| ask(&color));
        CVPixelBufferUnlockBaseAddress(image, CVPixelBufferLockFlags::ReadOnly);
        out
    }
}
