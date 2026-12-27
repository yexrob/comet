//! Small pictures: of windows to choose from, and of applications.

use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::{AllocAnyThread, rc::Retained, runtime::AnyObject};
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSCompositingOperation, NSDeviceRGBColorSpace, NSGraphicsContext, NSImageCompressionFactor,
    NSWorkspace,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGImage, CGMainDisplayID, kCGColorSpaceSRGB};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSNumber, NSString};
use objc2_screen_capture_kit::{SCContentFilter, SCScreenshotManager, SCShareableContent, SCStreamConfiguration};
use tokio::sync::Mutex;

use super::eyes::{Any, content, once, pixels};

/// So long what was listed is good for: a list takes longer than a picture.
const FRESH: Duration = Duration::from_secs(10);

type Listed = Any<Retained<SCShareableContent>>;

/// A window, or the main display, in at most so many pixels: JPEG. Nothing
/// when there is no such window.
pub async fn thumb(window: Option<u32>, most: (u32, u32)) -> Vec<u8> {
    static LAST: Mutex<Option<(Instant, Listed)>> = Mutex::const_new(None);
    let most = (most.0.clamp(16, 1600), most.1.clamp(16, 1600));
    let taken = {
        let mut last = LAST.lock().await;
        let mut filter = last.as_ref().filter(|(at, _)| at.elapsed() < FRESH).and_then(|(_, listed)| filter(listed, window));
        // One that is on another desktop is only in the longer list.
        for on_screen in [true, false] {
            if filter.is_none()
                && let Some(listed) = content(on_screen).await
            {
                filter = self::filter(&listed, window);
                *last = Some((Instant::now(), listed));
            }
        }
        filter.and_then(|(filter, size)| take(filter, size, most))
    };
    let Some(taken) = taken else { return Vec::new() };
    match taken.await {
        Ok(Some(image)) => tokio::task::spawn_blocking(move || jpeg(&image)).await.unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// What to take, and its size in pixels.
fn filter(listed: &Listed, window: Option<u32>) -> Option<(Any<Retained<SCContentFilter>>, (f64, f64))> {
    // SAFETY: plain calls on objects that are alive.
    unsafe {
        let filter = SCContentFilter::alloc();
        let Some(id) = window else {
            let displays = listed.0.displays().to_vec();
            let main = displays.iter().find(|display| display.displayID() == CGMainDisplayID()).or(displays.first())?;
            let size = pixels(main.displayID());
            let filter = SCContentFilter::initWithDisplay_excludingWindows(filter, main, &NSArray::new());
            return Some((Any(filter), (size.0.into(), size.1.into())));
        };
        let windows = listed.0.windows().to_vec();
        let window = windows.iter().find(|window| window.windowID() == id)?;
        let filter = SCContentFilter::initWithDesktopIndependentWindow(filter, window);
        let (size, scale) = (filter.contentRect().size, f64::from(filter.pointPixelScale()));
        Some((Any(filter), (size.width * scale, size.height * scale)))
    }
}

fn take(
    filter: Any<Retained<SCContentFilter>>,
    size: (f64, f64),
    most: (u32, u32),
) -> Option<tokio::sync::oneshot::Receiver<Option<Any<Retained<CGImage>>>>> {
    if size.0 < 1.0 || size.1 < 1.0 {
        return None;
    }
    let scale = (f64::from(most.0) / size.0).min(f64::from(most.1) / size.1).min(1.0);
    let fit = |n: f64| ((n * scale).round() as usize).max(2);
    let (send, taken) = once();
    let got = RcBlock::new(move |image: *mut CGImage, error: *mut NSError| {
        // SAFETY: a valid object or null, says the system.
        unsafe {
            if let Some(error) = error.as_ref() {
                log::info!("small: {error}");
            }
            send(Retained::retain(image).map(Any));
        }
    });
    // SAFETY: plain calls; the block takes what the method gives.
    unsafe {
        let config = SCStreamConfiguration::new();
        config.setWidth(fit(size.0));
        config.setHeight(fit(size.1));
        config.setScalesToFit(true);
        config.setShowsCursor(false);
        config.setIgnoreShadowsSingleWindow(true);
        config.setColorSpaceName(kCGColorSpaceSRGB);
        SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(&filter.0, &config, Some(&got));
    }
    Some(taken)
}

fn jpeg(image: &Any<Retained<CGImage>>) -> Vec<u8> {
    let rep = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &image.0);
    let quality = NSNumber::new_f64(0.6);
    let quality: &AnyObject = &quality;
    // SAFETY: the one property has a number, as it wants.
    let data = unsafe {
        let how = NSDictionary::from_slices(&[NSImageCompressionFactor], &[quality]);
        rep.representationUsingType_properties(NSBitmapImageFileType::JPEG, &how)
    };
    data.map(|data| data.to_vec()).unwrap_or_default()
}

/// The picture of an application, so many pixels wide and high: PNG.
pub fn icon(app: &str, side: u32) -> Vec<u8> {
    let side = side.clamp(16, 512) as isize;
    objc2::rc::autoreleasepool(|_| {
        let image = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(app));
        // SAFETY: it makes its own room for four times eight bits a pixel.
        let rep = unsafe {
            NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(), std::ptr::null_mut(), side, side, 8, 4, true, false, NSDeviceRGBColorSpace, 0, 0,
            )
        }?;
        let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
        // The current one is each thread's own.
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&context));
        let all = CGRect::new(CGPoint::ZERO, CGSize::new(side as f64, side as f64));
        image.drawInRect_fromRect_operation_fraction(all, CGRect::ZERO, NSCompositingOperation::Copy, 1.0);
        context.flushGraphics();
        NSGraphicsContext::restoreGraphicsState_class();
        // SAFETY: no properties.
        let data = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }?;
        Some(data.to_vec())
    })
    .unwrap_or_default()
}
