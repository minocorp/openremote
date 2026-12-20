use std::{cell::Cell, ffi::c_int, ptr, ptr::NonNull};

use block2::RcBlock;
use objc2_core_foundation::{CFArray, CFBoolean, CFDictionary, CFRetained, CFString, CFType};
use objc2_core_media::{
    CMBlockBuffer, CMFormatDescription, CMSampleBuffer, CMTime, CMTimeFlags,
    CMVideoFormatDescriptionGetH264ParameterSetAtIndex, CMVideoFormatDescriptionGetHEVCParameterSetAtIndex,
    kCMSampleAttachmentKey_NotSync, kCMVideoCodecType_H264, kCMVideoCodecType_HEVC,
};
use objc2_core_video::{
    CVPixelBuffer, kCVImageBufferColorPrimaries_ITU_R_709_2, kCVImageBufferColorPrimaries_P3_D65,
    kCVImageBufferTransferFunction_sRGB, kCVImageBufferYCbCrMatrix_ITU_R_709_2,
};
use objc2_video_toolbox::{
    VTCompressionSession, VTEncodeInfoFlags, VTSessionSetProperty,
    kVTCompressionPropertyKey_AllowFrameReordering, kVTCompressionPropertyKey_AverageBitRate,
    kVTCompressionPropertyKey_ColorPrimaries, kVTCompressionPropertyKey_DataRateLimits,
    kVTCompressionPropertyKey_ExpectedFrameRate, kVTCompressionPropertyKey_ProfileLevel,
    kVTCompressionPropertyKey_RealTime, kVTCompressionPropertyKey_TransferFunction,
    kVTCompressionPropertyKey_YCbCrMatrix, kVTEncodeFrameOptionKey_ForceKeyFrame,
    kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder,
};
use openremote_media::{
    Chroma, Codec, ColorSpace, Size,
    bitstream::{SpsFormat, push_nal},
};

use crate::{annexb, cf, error::AppleError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EncoderConfig {
    pub(crate) codec: Codec,
    pub(crate) chroma: Chroma,
    pub(crate) bit_depth: u8,
    pub(crate) size: Size,
    pub(crate) fps: u32,
    pub(crate) bitrate: u32,
    pub(crate) color: ColorSpace,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EncodedSample {
    pub(crate) annexb: Vec<u8>,
    pub(crate) keyframe: bool,
    pub(crate) format: Option<SpsFormat>,
}

pub(crate) type EncodeResult = Result<Option<EncodedSample>, AppleError>;

#[derive(Debug)]
pub(crate) struct Encoder {
    session: CFRetained<VTCompressionSession>,
    codec: Codec,
}

pub(crate) fn profile_level(codec: Codec, chroma: Chroma, bit_depth: u8) -> Option<&'static str> {
    match (codec, chroma, bit_depth) {
        (Codec::Hevc, Chroma::Yuv444, 8) => Some("HEVC_Main444_AutoLevel"),
        (Codec::Hevc, Chroma::Yuv422, 10) => Some("HEVC_Main42210_AutoLevel"),
        (Codec::Hevc, Chroma::Yuv420, 8) => Some("HEVC_Main_AutoLevel"),
        (Codec::H264, Chroma::Yuv420, 8) => Some("H264_High_AutoLevel"),
        _ => None,
    }
}

pub(crate) fn data_rate_limit(bitrate: u32) -> (i64, f64) {
    (i64::from(bitrate / 8), 1.0)
}

impl Encoder {
    pub(crate) fn new(config: &EncoderConfig) -> Result<Self, AppleError> {
        let profile = profile_level(config.codec, config.chroma, config.bit_depth)
            .ok_or(AppleError::Unavailable("encoder profile"))?;
        let encoder = Self {
            session: create_session(config)?,
            codec: config.codec,
        };
        encoder.set("RealTime", key_real_time(), cf::boolean(true))?;
        encoder.set(
            "AllowFrameReordering",
            key_allow_frame_reordering(),
            cf::boolean(false),
        )?;
        encoder.set(
            "ProfileLevel",
            key_profile_level(),
            &CFString::from_static_str(profile),
        )?;
        encoder.set_color(config.color)?;
        encoder.set_bitrate(config.bitrate)?;
        encoder.set_fps(config.fps)?;
        encoder.prepare()?;
        Ok(encoder)
    }

    pub(crate) fn set_bitrate(&self, bitrate: u32) -> Result<(), AppleError> {
        self.set(
            "AverageBitRate",
            key_average_bit_rate(),
            &cf::int(i64::from(bitrate)),
        )?;
        let (bytes, seconds) = data_rate_limit(bitrate);
        let limits: [CFRetained<CFType>; 2] = [cf::int(bytes).into(), cf::float(seconds).into()];
        self.set(
            "DataRateLimits",
            key_data_rate_limits(),
            &CFArray::from_retained_objects(&limits),
        )
    }

    pub(crate) fn set_fps(&self, fps: u32) -> Result<(), AppleError> {
        self.set(
            "ExpectedFrameRate",
            key_expected_frame_rate(),
            &cf::int(i64::from(fps)),
        )
    }

    pub(crate) fn encode(
        &self,
        image: &CVPixelBuffer,
        timestamp_us: u64,
        keyframe: bool,
        done: impl FnOnce(EncodeResult) + 'static,
    ) -> Result<(), AppleError> {
        let codec = self.codec;
        let done = Cell::new(Some(done));
        let handler = RcBlock::new(
            move |status: i32, _flags: VTEncodeInfoFlags, sample: *mut CMSampleBuffer| {
                if let Some(done) = done.take() {
                    done(output(codec, status, sample));
                }
            },
        );
        let options = keyframe.then(force_keyframe_options);
        encode_with_handler(&self.session, image, timestamp_us, options.as_deref(), &handler)
    }

    pub(crate) fn flush(&self) -> Result<(), AppleError> {
        AppleError::check(
            "VTCompressionSessionCompleteFrames",
            complete_all_frames(&self.session),
        )
    }

    fn set_color(&self, color: ColorSpace) -> Result<(), AppleError> {
        let (primaries, transfer, matrix) = color_tags(color);
        self.set("ColorPrimaries", key_color_primaries(), primaries)?;
        self.set("TransferFunction", key_transfer_function(), transfer)?;
        self.set("YCbCrMatrix", key_ycbcr_matrix(), matrix)
    }

    fn set(&self, name: &'static str, key: &CFString, value: &CFType) -> Result<(), AppleError> {
        AppleError::check(name, set_session_property(&self.session, key, value))
    }

    fn prepare(&self) -> Result<(), AppleError> {
        AppleError::check(
            "VTCompressionSessionPrepareToEncodeFrames",
            prepare_session(&self.session),
        )
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        complete_all_frames(&self.session);
        invalidate_session(&self.session);
    }
}

fn output(codec: Codec, status: i32, sample: *mut CMSampleBuffer) -> EncodeResult {
    AppleError::check("VTCompressionOutputHandler", status)?;
    let Some(sample) = sample_from_handler(sample) else {
        return Ok(None);
    };
    to_annexb(codec, sample).map(Some)
}

fn to_annexb(codec: Codec, sample: &CMSampleBuffer) -> Result<EncodedSample, AppleError> {
    let keyframe = is_sync_sample(sample);
    let mut annexb = Vec::new();
    if keyframe {
        let description = sample_format(sample).ok_or(AppleError::Bitstream)?;
        for set in parameter_sets(codec, &description)? {
            push_nal(&mut annexb, &set);
        }
    }
    let format = keyframe
        .then(|| SpsFormat::find_in_annexb(codec, &annexb))
        .flatten();
    let data = sample_bytes(sample).ok_or(AppleError::Bitstream)?;
    annexb::length_prefixed_to_annexb(&data, &mut annexb).ok_or(AppleError::Bitstream)?;
    Ok(EncodedSample {
        annexb,
        keyframe,
        format,
    })
}

fn parameter_sets(codec: Codec, description: &CMFormatDescription) -> Result<Vec<Vec<u8>>, AppleError> {
    let count = parameter_set_count(codec, description)?;
    (0..count)
        .map(|index| parameter_set(codec, description, index))
        .collect()
}

fn color_tags(color: ColorSpace) -> (&'static CFType, &'static CFType, &'static CFType) {
    let primaries = match color {
        ColorSpace::Srgb => primaries_bt709(),
        ColorSpace::DisplayP3 => primaries_p3_d65(),
    };
    (primaries, transfer_srgb(), matrix_bt709())
}

fn force_keyframe_options() -> cf::Dictionary {
    cf::dictionary(&[(key_force_keyframe(), cf::boolean(true))])
}

const fn codec_type(codec: Codec) -> u32 {
    match codec {
        Codec::Hevc => kCMVideoCodecType_HEVC,
        Codec::H264 => kCMVideoCodecType_H264,
    }
}

fn create_session(config: &EncoderConfig) -> Result<CFRetained<VTCompressionSession>, AppleError> {
    let width = i32::try_from(config.size.w).map_err(|_| AppleError::Unavailable("encoder size"))?;
    let height = i32::try_from(config.size.h).map_err(|_| AppleError::Unavailable("encoder size"))?;
    let specification = cf::dictionary(&[(key_require_hardware_encoder(), cf::boolean(true))]);
    let mut session: *mut VTCompressionSession = ptr::null_mut();
    let status = create_compression_session(
        width,
        height,
        codec_type(config.codec),
        specification.as_opaque(),
        &mut session,
    );
    AppleError::check("VTCompressionSessionCreate", status)?;
    cf::take_created(session).ok_or(AppleError::Unavailable("compression session"))
}

fn create_compression_session(
    width: i32,
    height: i32,
    codec: u32,
    specification: &CFDictionary,
    out: &mut *mut VTCompressionSession,
) -> i32 {
    unsafe {
        VTCompressionSession::create(
            None,
            width,
            height,
            codec,
            Some(specification),
            None,
            None,
            None,
            ptr::null_mut(),
            NonNull::from(out),
        )
    }
}

fn encode_with_handler(
    session: &VTCompressionSession,
    image: &CVPixelBuffer,
    timestamp_us: u64,
    options: Option<&CFDictionary<CFString, CFType>>,
    handler: &RcBlock<dyn Fn(i32, VTEncodeInfoFlags, *mut CMSampleBuffer)>,
) -> Result<(), AppleError> {
    let timestamp = microseconds(timestamp_us);
    let duration = CMTime {
        value: 0,
        timescale: 0,
        flags: CMTimeFlags::empty(),
        epoch: 0,
    };
    let status = unsafe {
        session.encode_frame_with_output_handler(
            image,
            timestamp,
            duration,
            options.map(CFDictionary::as_opaque),
            ptr::null_mut(),
            RcBlock::as_ptr(handler),
        )
    };
    AppleError::check("VTCompressionSessionEncodeFrame", status)
}

fn microseconds(value: u64) -> CMTime {
    CMTime {
        value: i64::try_from(value).unwrap_or(i64::MAX),
        timescale: 1_000_000,
        flags: CMTimeFlags::Valid,
        epoch: 0,
    }
}

fn set_session_property(session: &VTCompressionSession, key: &CFString, value: &CFType) -> i32 {
    unsafe { VTSessionSetProperty(session, key, Some(value)) }
}

fn prepare_session(session: &VTCompressionSession) -> i32 {
    unsafe { session.prepare_to_encode_frames() }
}

fn complete_all_frames(session: &VTCompressionSession) -> i32 {
    let invalid = CMTime {
        value: 0,
        timescale: 0,
        flags: CMTimeFlags::empty(),
        epoch: 0,
    };
    unsafe { session.complete_frames(invalid) }
}

fn invalidate_session(session: &VTCompressionSession) {
    unsafe { session.invalidate() };
}

fn sample_from_handler<'a>(sample: *mut CMSampleBuffer) -> Option<&'a CMSampleBuffer> {
    unsafe { sample.as_ref() }
}

fn sample_format(sample: &CMSampleBuffer) -> Option<CFRetained<CMFormatDescription>> {
    unsafe { sample.format_description() }
}

fn sample_bytes(sample: &CMSampleBuffer) -> Option<Vec<u8>> {
    let block = unsafe { sample.data_buffer() }?;
    block_bytes(&block)
}

pub(crate) fn block_bytes(block: &CMBlockBuffer) -> Option<Vec<u8>> {
    let length = unsafe { block.data_length() };
    let mut bytes = vec![0u8; length];
    let destination = NonNull::new(bytes.as_mut_ptr())?.cast();
    let status = unsafe { block.copy_data_bytes(0, length, destination) };
    (status == 0).then_some(bytes)
}

fn is_sync_sample(sample: &CMSampleBuffer) -> bool {
    let Some(attachments) = (unsafe { sample.sample_attachments_array(false) }) else {
        return true;
    };
    let attachments: &CFArray<CFDictionary<CFString, CFType>> = unsafe { attachments.cast_unchecked() };
    let not_sync = attachments
        .get(0)
        .and_then(|first| first.get(unsafe { kCMSampleAttachmentKey_NotSync }))
        .and_then(|value| value.downcast_ref::<CFBoolean>().map(CFBoolean::as_bool));
    !not_sync.unwrap_or(false)
}

fn parameter_set_count(codec: Codec, description: &CMFormatDescription) -> Result<usize, AppleError> {
    let mut count = 0usize;
    let status = parameter_set_at(
        codec,
        description,
        0,
        ptr::null_mut(),
        ptr::null_mut(),
        &raw mut count,
    );
    AppleError::check("CMVideoFormatDescriptionGetParameterSetAtIndex", status)?;
    Ok(count)
}

fn parameter_set(
    codec: Codec,
    description: &CMFormatDescription,
    index: usize,
) -> Result<Vec<u8>, AppleError> {
    let mut pointer: *const u8 = ptr::null();
    let mut size = 0usize;
    let status = parameter_set_at(
        codec,
        description,
        index,
        &raw mut pointer,
        &raw mut size,
        ptr::null_mut(),
    );
    AppleError::check("CMVideoFormatDescriptionGetParameterSetAtIndex", status)?;
    copy_owned_by_description(pointer, size).ok_or(AppleError::Bitstream)
}

fn parameter_set_at(
    codec: Codec,
    description: &CMFormatDescription,
    index: usize,
    pointer: *mut *const u8,
    size: *mut usize,
    count: *mut usize,
) -> i32 {
    let header_length: *mut c_int = ptr::null_mut();
    unsafe {
        match codec {
            Codec::Hevc => CMVideoFormatDescriptionGetHEVCParameterSetAtIndex(
                description,
                index,
                pointer,
                size,
                count,
                header_length,
            ),
            Codec::H264 => CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
                description,
                index,
                pointer,
                size,
                count,
                header_length,
            ),
        }
    }
}

fn copy_owned_by_description(pointer: *const u8, size: usize) -> Option<Vec<u8>> {
    (!pointer.is_null()).then(|| unsafe { std::slice::from_raw_parts(pointer, size) }.to_vec())
}

fn key_real_time() -> &'static CFString {
    unsafe { kVTCompressionPropertyKey_RealTime }
}

fn key_allow_frame_reordering() -> &'static CFString {
    unsafe { kVTCompressionPropertyKey_AllowFrameReordering }
}

fn key_profile_level() -> &'static CFString {
    unsafe { kVTCompressionPropertyKey_ProfileLevel }
}

fn key_average_bit_rate() -> &'static CFString {
    unsafe { kVTCompressionPropertyKey_AverageBitRate }
}

fn key_data_rate_limits() -> &'static CFString {
    unsafe { kVTCompressionPropertyKey_DataRateLimits }
}

fn key_expected_frame_rate() -> &'static CFString {
    unsafe { kVTCompressionPropertyKey_ExpectedFrameRate }
}

fn key_color_primaries() -> &'static CFString {
    unsafe { kVTCompressionPropertyKey_ColorPrimaries }
}

fn key_transfer_function() -> &'static CFString {
    unsafe { kVTCompressionPropertyKey_TransferFunction }
}

fn key_ycbcr_matrix() -> &'static CFString {
    unsafe { kVTCompressionPropertyKey_YCbCrMatrix }
}

fn key_force_keyframe() -> &'static CFString {
    unsafe { kVTEncodeFrameOptionKey_ForceKeyFrame }
}

fn key_require_hardware_encoder() -> &'static CFString {
    unsafe { kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder }
}

fn primaries_bt709() -> &'static CFType {
    unsafe { kCVImageBufferColorPrimaries_ITU_R_709_2 }
}

fn primaries_p3_d65() -> &'static CFType {
    unsafe { kCVImageBufferColorPrimaries_P3_D65 }
}

fn transfer_srgb() -> &'static CFType {
    unsafe { kCVImageBufferTransferFunction_sRGB }
}

fn matrix_bt709() -> &'static CFType {
    unsafe { kCVImageBufferYCbCrMatrix_ITU_R_709_2 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_ladder_entry_has_a_profile() {
        let cases = [
            (Codec::Hevc, Chroma::Yuv444, 8, Some("HEVC_Main444_AutoLevel")),
            (Codec::Hevc, Chroma::Yuv422, 10, Some("HEVC_Main42210_AutoLevel")),
            (Codec::Hevc, Chroma::Yuv420, 8, Some("HEVC_Main_AutoLevel")),
            (Codec::H264, Chroma::Yuv420, 8, Some("H264_High_AutoLevel")),
            (Codec::H264, Chroma::Yuv444, 8, None),
            (Codec::Hevc, Chroma::Yuv420, 10, None),
        ];
        for (codec, chroma, depth, expected) in cases {
            assert_eq!(profile_level(codec, chroma, depth), expected);
        }
    }

    #[test]
    fn the_rate_cap_is_the_average_over_one_second() {
        assert_eq!(data_rate_limit(10_000_000), (1_250_000, 1.0));
    }
}
