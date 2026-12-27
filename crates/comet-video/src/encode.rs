//! The computer's half.

use std::{
    ptr::{NonNull, null, null_mut},
    sync::Arc,
};

use block2::RcBlock;
use objc2_core_foundation::{CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, Type};
use objc2_core_media::{
    CMSampleBuffer, CMTime, CMVideoFormatDescriptionGetHEVCParameterSetAtIndex, kCMSampleAttachmentKey_NotSync, kCMTimeInvalid,
    kCMVideoCodecType_HEVC,
};
use objc2_video_toolbox::{
    VTCompressionSession, VTEncodeInfoFlags, VTSessionSetProperty, kVTCompressionPropertyKey_AllowFrameReordering,
    kVTCompressionPropertyKey_AverageBitRate, kVTCompressionPropertyKey_EnableLTR, kVTCompressionPropertyKey_ExpectedFrameRate,
    kVTCompressionPropertyKey_MaxAllowedFrameQP, kVTCompressionPropertyKey_MaxKeyFrameInterval, kVTCompressionPropertyKey_RealTime,
    kVTEncodeFrameOptionKey_AcknowledgedLTRTokens, kVTEncodeFrameOptionKey_ForceKeyFrame, kVTEncodeFrameOptionKey_ForceLTRRefresh,
    kVTSampleAttachmentKey_RequireLTRAcknowledgementToken, kVTVideoEncoderSpecification_EnableLowLatencyRateControl,
};

use crate::{Encoded, Image, Result, Trouble, check, number, pack, table, yes};

/// What the next picture may build on.
/// The later ones ask for more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Need {
    /// The one before it.
    Next,
    /// Only what the phone said it has.
    Fresh,
    /// Nothing.
    Key,
}

pub struct Encoder {
    session: CFRetained<VTCompressionSession>,
    out: Arc<dyn Fn(Option<Encoded>) + Send + Sync>,
    /// Tokens the encoder was not told of yet.
    has: Vec<i64>,
    /// The phone has one that others can build on.
    based: bool,
    started: bool,
    count: i64,
    fps: u32,
}

// SAFETY: a compression session may be used from any thread, one at a time.
unsafe impl Send for Encoder {}

impl Encoder {
    /// Pictures of another size are made to fit.
    ///
    /// `out` is called once for each picture that [`encode`](Self::encode)
    /// took, in order, on a thread of the encoder's: with nothing when the
    /// encoder left it out, as it does when there are too few bits.
    pub fn new(width: u32, height: u32, fps: u32, out: impl Fn(Option<Encoded>) + Send + Sync + 'static) -> Result<Self> {
        let mut made: *mut VTCompressionSession = null_mut();
        // SAFETY: all that is passed lives through the call, and the session
        // that comes back is ours.
        let session = unsafe {
            let how = table(&[(kVTVideoEncoderSpecification_EnableLowLatencyRateControl, yes(true))]);
            let status = VTCompressionSession::create(
                None,
                width as i32,
                height as i32,
                kCMVideoCodecType_HEVC,
                Some(&how),
                None,
                None,
                None,
                null_mut(),
                NonNull::from(&mut made),
            );
            check("making an encoder", status)?;
            CFRetained::from_raw(NonNull::new(made).ok_or(Trouble("making an encoder", 0))?)
        };
        let encoder =
            Self { session, out: Arc::new(out), has: Vec::new(), based: false, started: false, count: 0, fps: fps.max(1) };
        // SAFETY: the keys are the system's own.
        unsafe {
            encoder.set(kVTCompressionPropertyKey_RealTime, &yes(true))?;
            encoder.set(kVTCompressionPropertyKey_AllowFrameReordering, &yes(false))?;
            encoder.set(kVTCompressionPropertyKey_EnableLTR, &yes(true))?;
            // Nobody needs one that was not asked for.
            encoder.set(kVTCompressionPropertyKey_MaxKeyFrameInterval, &number(i64::from(i32::MAX)))?;
            encoder.set(kVTCompressionPropertyKey_ExpectedFrameRate, &number(i64::from(fps)))?;
            // Text that turned to mud is worse than a picture less.
            let _ = encoder.set(kVTCompressionPropertyKey_MaxAllowedFrameQP, &number(42));
            encoder.session.prepare_to_encode_frames();
        }
        Ok(encoder)
    }

    fn set(&self, key: &CFString, value: &CFType) -> Result<()> {
        // SAFETY: a session is a `VTSession`, and the value has the key's type.
        check("setting up the encoder", unsafe { VTSessionSetProperty(&self.session, key, Some(value)) })
    }

    pub fn set_rate(&self, bits: u32) {
        // SAFETY: as above.
        let set = unsafe { self.set(kVTCompressionPropertyKey_AverageBitRate, &number(i64::from(bits))) };
        if let Err(trouble) = set {
            log::warn!("video: {trouble}");
        }
    }

    /// The phone has the picture this token came with.
    pub fn has(&mut self, token: i64) {
        self.has.push(token);
        self.based = true;
    }

    /// `at` comes out with the picture.
    pub fn encode(&mut self, image: &Image, need: Need, at: u32) -> Result<()> {
        let key = !self.started || need == Need::Key || (need == Need::Fresh && !self.based);
        let fresh = need == Need::Fresh && !key;
        self.started = true;
        let mut how: Vec<(&CFString, CFRetained<CFType>)> = Vec::new();
        // SAFETY: the keys are the system's own.
        unsafe {
            if key {
                how.push((kVTEncodeFrameOptionKey_ForceKeyFrame, yes(true)));
            }
            if fresh {
                how.push((kVTEncodeFrameOptionKey_ForceLTRRefresh, yes(true)));
            }
            if !self.has.is_empty() {
                let tokens: Vec<CFRetained<CFNumber>> = self.has.drain(..).map(CFNumber::new_i64).collect();
                let tokens = CFArray::from_retained_objects(&tokens);
                how.push((kVTEncodeFrameOptionKey_AcknowledgedLTRTokens, tokens.as_opaque().retain().into()));
            }
        }
        if key {
            // Those from before a start are gone.
            self.based = false;
        }
        let how = (!how.is_empty()).then(|| table(&how));
        let out = self.out.clone();
        let handler = RcBlock::new(move |status: i32, _: VTEncodeInfoFlags, sample: *mut CMSampleBuffer| {
            // SAFETY: the sample is there for as long as this runs.
            let Some(sample) = (unsafe { sample.as_ref() }) else {
                if status != 0 {
                    log::warn!("video: encoding failed with {status}");
                }
                return out(None);
            };
            let encoded = read(sample, fresh, at);
            if encoded.is_none() {
                log::warn!("video: an encoded picture cannot be read");
            }
            out(encoded);
        });
        self.count += 1;
        // SAFETY: the block and the image are kept by the session.
        unsafe {
            let when = CMTime::new(self.count, self.fps as i32);
            let status = self.session.encode_frame_with_output_handler(
                &image.0,
                when,
                kCMTimeInvalid,
                how.as_deref(),
                null_mut(),
                RcBlock::as_ptr(&handler),
            );
            check("encoding", status)
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: it is not used after this.
        unsafe { self.session.invalidate() };
    }
}

fn read(sample: &CMSampleBuffer, fresh: bool, at: u32) -> Option<Encoded> {
    // SAFETY: the sample was just made by the encoder; pointers into it are
    // used while it lives.
    unsafe {
        let block = sample.data_buffer()?;
        let mut body = vec![0_u8; block.data_length()];
        if block.copy_data_bytes(0, body.len(), NonNull::new(body.as_mut_ptr().cast())?) != 0 {
            return None;
        }
        let (mut key, mut token) = (true, None);
        if let Some(all) = sample.sample_attachments_array(false).filter(|all| all.count() > 0) {
            let first = all.value_at_index(0).cast::<CFDictionary<CFString, CFType>>().as_ref()?;
            key = !first
                .get(kCMSampleAttachmentKey_NotSync)
                .and_then(|v| v.downcast::<CFBoolean>().ok())
                .is_some_and(|v| v.as_bool());
            token = first
                .get(kVTSampleAttachmentKey_RequireLTRAcknowledgementToken)
                .and_then(|v| v.downcast::<CFNumber>().ok())
                .and_then(|v| v.as_i64());
        }
        let mut sets: Vec<&[u8]> = Vec::new();
        if key {
            let format = sample.format_description()?;
            let mut count = 1;
            let mut index = 0;
            while index < count {
                let (mut start, mut size) = (null(), 0);
                let status = CMVideoFormatDescriptionGetHEVCParameterSetAtIndex(
                    &format,
                    index,
                    &mut start,
                    &mut size,
                    &mut count,
                    null_mut(),
                );
                if status != 0 || start.is_null() {
                    return None;
                }
                sets.push(std::slice::from_raw_parts(start, size));
                index += 1;
            }
            return Some(Encoded { data: pack(&sets, &body), key, fresh: false, token, at });
        }
        Some(Encoded { data: pack(&[], &body), key, fresh, token, at })
    }
}
