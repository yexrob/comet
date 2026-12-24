//! The phone's half.

use std::{
    ptr::{NonNull, null, null_mut},
    sync::Arc,
};

use block2::RcBlock;
use bytes::Bytes;
use objc2_core_foundation::{CFDictionary, CFRetained, CFString, CFType, Type};
use objc2_core_media::{
    CMBlockBuffer, CMFormatDescription, CMSampleBuffer, CMTime, CMVideoFormatDescriptionCreateFromHEVCParameterSets,
    kCMBlockBufferAssureMemoryNowFlag,
};
use objc2_core_video::{
    CVImageBuffer, kCVPixelBufferIOSurfacePropertiesKey, kCVPixelBufferMetalCompatibilityKey, kCVPixelBufferPixelFormatTypeKey,
    kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
};
use objc2_video_toolbox::{
    VTDecodeFrameFlags, VTDecodeInfoFlags, VTDecompressionSession, VTSessionSetProperty, kVTDecompressionPropertyKey_RealTime,
};

use crate::{Image, Result, Trouble, check, number, table, unpack, yes};

type Out = Arc<dyn Fn(u32, Option<Image>) + Send + Sync>;

pub struct Decoder {
    session: Option<(CFRetained<VTDecompressionSession>, CFRetained<CMFormatDescription>)>,
    sets: Vec<Bytes>,
    out: Out,
}

// SAFETY: a decompression session may be used from any thread, one at a time.
unsafe impl Send for Decoder {}

impl Decoder {
    /// `out` gets each picture's number with the picture, or nothing when it
    /// could not be decoded, on a thread of the decoder's.
    pub fn new(out: impl Fn(u32, Option<Image>) + Send + Sync + 'static) -> Self {
        Self { session: None, sets: Vec::new(), out: Arc::new(out) }
    }

    pub fn decode(&mut self, data: &Bytes, id: u32) -> Result<()> {
        let (sets, body) = unpack(data).ok_or(Trouble("reading a picture", 0))?;
        if !sets.is_empty() && (sets != self.sets || self.session.is_none()) {
            self.start(&sets)?;
            self.sets = sets;
        }
        let Some((session, format)) = &self.session else { return Err(Trouble("decoding without a start", 0)) };
        // SAFETY: the block owns its memory, which is filled before use; the
        // session keeps the sample and the handler for as long as it needs.
        unsafe {
            let mut block = null_mut();
            let status = CMBlockBuffer::create_with_memory_block(
                None,
                null_mut(),
                body.len(),
                None,
                null(),
                0,
                body.len(),
                kCMBlockBufferAssureMemoryNowFlag,
                NonNull::from(&mut block),
            );
            check("making room for a picture", status)?;
            let block = CFRetained::from_raw(NonNull::new(block).ok_or(Trouble("making room for a picture", 0))?);
            let from = NonNull::new(body.as_ptr().cast_mut().cast()).expect("not null");
            check("filling a picture", CMBlockBuffer::replace_data_bytes(from, &block, 0, body.len()))?;
            let mut sample = null_mut();
            let size = body.len();
            let status = CMSampleBuffer::create_ready(None, Some(&block), Some(format), 1, 0, null(), 1, &size, NonNull::from(&mut sample));
            check("wrapping a picture", status)?;
            let sample = CFRetained::from_raw(NonNull::new(sample).ok_or(Trouble("wrapping a picture", 0))?);
            let out = self.out.clone();
            let handler =
                RcBlock::new(move |status: i32, _: VTDecodeInfoFlags, image: *mut CVImageBuffer, _: CMTime, _: CMTime| {
                    let image = NonNull::new(image).filter(|_| status == 0).map(|i| Image(CFRetained::retain(i)));
                    if image.is_none() {
                        log::info!("video: decoding failed with {status}");
                    }
                    out(id, image);
                });
            let how = VTDecodeFrameFlags::Frame_EnableAsynchronousDecompression | VTDecodeFrameFlags::Frame_1xRealTimePlayback;
            check("decoding", session.decode_frame_with_output_handler(&sample, how, null_mut(), RcBlock::as_ptr(&handler)))
        }
    }

    /// After the app was away the chip has forgotten: a key picture is
    /// needed.
    pub fn reset(&mut self) {
        if let Some((session, _)) = self.session.take() {
            // SAFETY: it is not used after this.
            unsafe { session.invalidate() };
        }
        self.sets.clear();
    }

    fn start(&mut self, sets: &[Bytes]) -> Result<()> {
        self.reset();
        let starts: Vec<NonNull<u8>> = sets.iter().map(|s| NonNull::from(s.first().unwrap_or(&0))).collect();
        let sizes: Vec<usize> = sets.iter().map(Bytes::len).collect();
        // SAFETY: the sets live through the call, which copies them; what
        // comes back is ours.
        unsafe {
            let mut format = null();
            let status = CMVideoFormatDescriptionCreateFromHEVCParameterSets(
                None,
                sets.len(),
                NonNull::from(&starts[0]),
                NonNull::from(&sizes[0]),
                4,
                None,
                NonNull::from(&mut format),
            );
            check("reading how pictures are encoded", status)?;
            let format = CFRetained::from_raw(NonNull::new(format.cast_mut()).ok_or(Trouble("reading how pictures are encoded", 0))?);
            let empty = CFDictionary::<CFString, CFType>::from_slices(&[], &[]);
            let look = table(&[
                (kCVPixelBufferPixelFormatTypeKey, number(i64::from(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange))),
                (kCVPixelBufferIOSurfacePropertiesKey, empty.as_opaque().retain().into()),
                (kCVPixelBufferMetalCompatibilityKey, yes(true)),
            ]);
            let mut made = null_mut();
            let status = VTDecompressionSession::create(None, &format, None, Some(&look), null(), NonNull::from(&mut made));
            check("making a decoder", status)?;
            let session = CFRetained::from_raw(NonNull::new(made).ok_or(Trouble("making a decoder", 0))?);
            VTSessionSetProperty(&session, kVTDecompressionPropertyKey_RealTime, Some(&yes(true)));
            self.session = Some((session, format));
        }
        Ok(())
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        self.reset();
    }
}
