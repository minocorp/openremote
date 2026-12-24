use std::{
    ptr::{self, NonNull},
    sync::{Arc, Mutex, PoisonError},
};

use block2::RcBlock;
use objc2_core_foundation::{CFDictionary, CFRetained, CFString};
use objc2_core_media::{
    CMBlockBuffer, CMFormatDescription, CMSampleBuffer, CMTime,
    CMVideoFormatDescriptionCreateFromH264ParameterSets, CMVideoFormatDescriptionCreateFromHEVCParameterSets,
    kCMBlockBufferAssureMemoryNowFlag,
};
use objc2_core_video::{
    CVImageBuffer, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
    kCVPixelFormatType_422YpCbCr10BiPlanarVideoRange, kCVPixelFormatType_444YpCbCr8BiPlanarVideoRange,
};
use objc2_video_toolbox::{
    VTDecodeFrameFlags, VTDecodeInfoFlags, VTDecompressionSession, VTSessionSetProperty,
    kVTCouldNotFindVideoDecoderErr, kVTDecompressionPropertyKey_RealTime,
    kVTVideoDecoderSpecification_RequireHardwareAcceleratedVideoDecoder,
    kVTVideoDecoderUnsupportedDataFormatErr,
};
use openremote_media::{
    Chroma, Codec,
    bitstream::{NalKind, nal_units},
};

use crate::{
    annexb::{self, LENGTH_PREFIX_SIZE},
    cf,
    error::AppleError,
    pixels::{self, SendablePixelBuffer},
};

type Decoded = Arc<Mutex<Option<Result<SendablePixelBuffer, AppleError>>>>;

#[derive(Debug)]
pub(crate) struct Decoder {
    codec: Codec,
    pixel_format: u32,
    session: Option<Session>,
}

#[derive(Debug)]
struct Session {
    decompression: CFRetained<VTDecompressionSession>,
    format: CFRetained<CMFormatDescription>,
    parameter_sets: Vec<Vec<u8>>,
}

pub(crate) const fn output_pixel_format(chroma: Chroma, bit_depth: u8) -> u32 {
    match (chroma, bit_depth) {
        (Chroma::Yuv444, _) => kCVPixelFormatType_444YpCbCr8BiPlanarVideoRange,
        (Chroma::Yuv422, _) => kCVPixelFormatType_422YpCbCr10BiPlanarVideoRange,
        (Chroma::Yuv420, _) => kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
    }
}

impl Decoder {
    pub(crate) const fn new(codec: Codec, chroma: Chroma, bit_depth: u8) -> Self {
        Self {
            codec,
            pixel_format: output_pixel_format(chroma, bit_depth),
            session: None,
        }
    }

    pub(crate) fn reset(&mut self) {
        self.session = None;
    }

    pub(crate) fn decode(&mut self, annexb: &[u8]) -> Result<Option<SendablePixelBuffer>, AppleError> {
        let codec = self.codec;
        let nals: Vec<&[u8]> = nal_units(annexb).collect();
        let parameter_sets: Vec<Vec<u8>> = nals
            .iter()
            .filter(|nal| NalKind::of(codec, nal).is_parameter_set())
            .map(|nal| nal.to_vec())
            .collect();
        if !parameter_sets.is_empty()
            && self
                .session
                .as_ref()
                .is_none_or(|session| session.parameter_sets != parameter_sets)
        {
            self.session = Some(Session::new(codec, self.pixel_format, parameter_sets)?);
        }
        let session = self.session.as_ref().ok_or(AppleError::Bitstream)?;
        let payload = annexb::length_prefixed(
            nals.into_iter()
                .filter(|nal| NalKind::of(codec, nal) == NalKind::Payload),
        )
        .ok_or(AppleError::Bitstream)?;
        if payload.is_empty() {
            return Ok(None);
        }
        session.decode(&payload)
    }
}

impl Session {
    fn new(codec: Codec, pixel_format: u32, parameter_sets: Vec<Vec<u8>>) -> Result<Self, AppleError> {
        let format = format_description(codec, &parameter_sets)?;
        let specification = cf::dictionary(&[(key_require_hardware_decoder(), cf::boolean(false))]);
        let attributes = pixels::surface_attributes(pixel_format);
        let mut session: *mut VTDecompressionSession = ptr::null_mut();
        let status = create_decompression_session(
            &format,
            specification.as_opaque(),
            attributes.as_opaque(),
            &mut session,
        );
        decoder_check("VTDecompressionSessionCreate", status)?;
        let decompression =
            cf::take_created(session).ok_or(AppleError::Unavailable("decompression session"))?;
        AppleError::check("RealTime", set_real_time(&decompression))?;
        Ok(Self {
            decompression,
            format,
            parameter_sets,
        })
    }

    fn decode(&self, payload: &[u8]) -> Result<Option<SendablePixelBuffer>, AppleError> {
        let sample = sample_buffer(&self.format, payload)?;
        let decoded: Decoded = Arc::new(Mutex::new(None));
        let output = Arc::clone(&decoded);
        let handler = RcBlock::new(
            move |status: i32, _flags: VTDecodeInfoFlags, image: *mut CVImageBuffer, _: CMTime, _: CMTime| {
                let result = decoder_check("VTDecompressionOutputHandler", status)
                    .and_then(|()| retain_output(image).ok_or(AppleError::Bitstream));
                *output.lock().unwrap_or_else(PoisonError::into_inner) = Some(result);
            },
        );
        decoder_check(
            "VTDecompressionSessionDecodeFrame",
            decode_synchronously(&self.decompression, &sample, &handler),
        )?;
        AppleError::check(
            "VTDecompressionSessionWaitForAsynchronousFrames",
            wait_for_frames(&self.decompression),
        )?;
        let result = decoded.lock().unwrap_or_else(PoisonError::into_inner).take();
        result.transpose()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        wait_for_frames(&self.decompression);
        invalidate(&self.decompression);
    }
}

fn decoder_check(call: &'static str, status: i32) -> Result<(), AppleError> {
    if [
        kVTCouldNotFindVideoDecoderErr,
        kVTVideoDecoderUnsupportedDataFormatErr,
    ]
    .contains(&status)
    {
        Err(AppleError::Unavailable("a hardware decoder for this format"))
    } else {
        AppleError::check(call, status)
    }
}

fn format_description(
    codec: Codec,
    parameter_sets: &[Vec<u8>],
) -> Result<CFRetained<CMFormatDescription>, AppleError> {
    let pointers: Vec<NonNull<u8>> = parameter_sets
        .iter()
        .filter_map(|set| NonNull::new(set.as_ptr().cast_mut()))
        .collect();
    let sizes: Vec<usize> = parameter_sets.iter().map(Vec::len).collect();
    if pointers.len() != sizes.len() || pointers.is_empty() {
        return Err(AppleError::Bitstream);
    }
    let mut format: *const CMFormatDescription = ptr::null();
    let status = create_format_description(codec, &pointers, &sizes, &mut format);
    AppleError::check("CMVideoFormatDescriptionCreateFromParameterSets", status)?;
    cf::take_created(format.cast_mut()).ok_or(AppleError::Bitstream)
}

fn create_format_description(
    codec: Codec,
    pointers: &[NonNull<u8>],
    sizes: &[usize],
    out: &mut *const CMFormatDescription,
) -> i32 {
    let pointers_ptr = NonNull::from(pointers).cast::<NonNull<u8>>();
    let sizes_ptr = NonNull::from(sizes).cast::<usize>();
    unsafe {
        match codec {
            Codec::Hevc => CMVideoFormatDescriptionCreateFromHEVCParameterSets(
                None,
                pointers.len(),
                pointers_ptr,
                sizes_ptr,
                LENGTH_PREFIX_SIZE,
                None,
                NonNull::from(out),
            ),
            Codec::H264 => CMVideoFormatDescriptionCreateFromH264ParameterSets(
                None,
                pointers.len(),
                pointers_ptr,
                sizes_ptr,
                LENGTH_PREFIX_SIZE,
                NonNull::from(out),
            ),
        }
    }
}

fn create_decompression_session(
    format: &CMFormatDescription,
    specification: &CFDictionary,
    attributes: &CFDictionary,
    out: &mut *mut VTDecompressionSession,
) -> i32 {
    unsafe {
        VTDecompressionSession::create(
            None,
            format,
            Some(specification),
            Some(attributes),
            ptr::null(),
            NonNull::from(out),
        )
    }
}

fn set_real_time(session: &VTDecompressionSession) -> i32 {
    unsafe { VTSessionSetProperty(session, key_decoder_real_time(), Some(cf::boolean(true))) }
}

fn sample_buffer(
    format: &CMFormatDescription,
    payload: &[u8],
) -> Result<CFRetained<CMSampleBuffer>, AppleError> {
    let block = block_buffer_copy(payload)?;
    let sizes = [payload.len()];
    let mut sample: *mut CMSampleBuffer = ptr::null_mut();
    let status = create_sample(&block, format, &sizes, &mut sample);
    AppleError::check("CMSampleBufferCreateReady", status)?;
    cf::take_created(sample).ok_or(AppleError::Bitstream)
}

fn block_buffer_copy(payload: &[u8]) -> Result<CFRetained<CMBlockBuffer>, AppleError> {
    let mut block: *mut CMBlockBuffer = ptr::null_mut();
    let status = create_owned_block(payload.len(), &mut block);
    AppleError::check("CMBlockBufferCreateWithMemoryBlock", status)?;
    let block = cf::take_created(block).ok_or(AppleError::Bitstream)?;
    AppleError::check("CMBlockBufferReplaceDataBytes", copy_into_block(payload, &block))?;
    Ok(block)
}

fn create_owned_block(length: usize, out: &mut *mut CMBlockBuffer) -> i32 {
    unsafe {
        CMBlockBuffer::create_with_memory_block(
            None,
            ptr::null_mut(),
            length,
            None,
            ptr::null(),
            0,
            length,
            kCMBlockBufferAssureMemoryNowFlag,
            NonNull::from(out),
        )
    }
}

fn copy_into_block(payload: &[u8], block: &CMBlockBuffer) -> i32 {
    let source = NonNull::from(payload).cast();
    unsafe { CMBlockBuffer::replace_data_bytes(source, block, 0, payload.len()) }
}

fn create_sample(
    block: &CMBlockBuffer,
    format: &CMFormatDescription,
    sizes: &[usize; 1],
    out: &mut *mut CMSampleBuffer,
) -> i32 {
    unsafe {
        CMSampleBuffer::create_ready(
            None,
            Some(block),
            Some(format),
            1,
            0,
            ptr::null(),
            1,
            sizes.as_ptr(),
            NonNull::from(out),
        )
    }
}

fn decode_synchronously(
    session: &VTDecompressionSession,
    sample: &CMSampleBuffer,
    handler: &RcBlock<dyn Fn(i32, VTDecodeInfoFlags, *mut CVImageBuffer, CMTime, CMTime)>,
) -> i32 {
    unsafe {
        session.decode_frame_with_output_handler(
            sample,
            VTDecodeFrameFlags::empty(),
            ptr::null_mut(),
            RcBlock::as_ptr(handler),
        )
    }
}

fn retain_output(image: *mut CVImageBuffer) -> Option<SendablePixelBuffer> {
    let image = NonNull::new(image)?;
    Some(SendablePixelBuffer::new(unsafe { CFRetained::retain(image) }))
}

fn wait_for_frames(session: &VTDecompressionSession) -> i32 {
    unsafe { session.wait_for_asynchronous_frames() }
}

fn invalidate(session: &VTDecompressionSession) {
    unsafe { session.invalidate() };
}

fn key_require_hardware_decoder() -> &'static CFString {
    unsafe { kVTVideoDecoderSpecification_RequireHardwareAcceleratedVideoDecoder }
}

fn key_decoder_real_time() -> &'static CFString {
    unsafe { kVTDecompressionPropertyKey_RealTime }
}

#[cfg(test)]
mod tests {
    use openremote_media::CallError;

    use super::*;

    #[test]
    fn a_format_no_decoder_handles_is_unsupported_and_other_statuses_are_failures() {
        let call = "VTDecompressionSessionCreate";
        let cases = [
            (0, None),
            (kVTCouldNotFindVideoDecoderErr, Some(CallError::Unsupported)),
            (
                kVTVideoDecoderUnsupportedDataFormatErr,
                Some(CallError::Unsupported),
            ),
            (
                -12_909,
                Some(CallError::Failed(format!("{call} failed with status -12909"))),
            ),
        ];
        for (status, expected) in cases {
            assert_eq!(
                decoder_check(call, status).err().map(CallError::from),
                expected,
                "{status}"
            );
        }
    }
}
