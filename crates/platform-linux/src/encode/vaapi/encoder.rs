use openremote_media::{Codec, Rect, Size, bitstream::SpsFormat};

use super::{
    api::{Conversion, Va},
    format::{self, Upload, YuvFormat},
    gop::{Gop, Slot},
    params, sys,
};
use crate::{
    encode::{
        Encoded, EncoderConfig, VideoEncoder,
        choice::RenderNode,
        convert::{ensure_inside, index, rgba_region},
        rate::RateControl,
        stream::with_parameter_sets,
    },
    error::LinuxError,
    frame::{ABGR8888, Dmabuf, Memory, Pixels},
    headers::{Coding, HevcTools, parameter_sets},
};

const CODED_BYTES_PER_PIXEL: u32 = 3;

#[derive(Debug, Default)]
struct Scope {
    buffers: Vec<u32>,
    surfaces: Vec<u32>,
}

struct Headers {
    all: Vec<u8>,
    sequence: Vec<u8>,
    picture: Vec<u8>,
}

struct Handles {
    encode_config: u32,
    encode_context: u32,
    vpp_config: u32,
    vpp_context: u32,
    input: u32,
    recon: [u32; 2],
    current: usize,
    coded: u32,
}

struct UploadSurface {
    size: Size,
    fourcc: u32,
    surface: u32,
    upload: Upload,
}

pub(super) struct VaapiEncoder {
    config: EncoderConfig,
    coding: Coding,
    tools: HevcTools,
    headers: Headers,
    handles: Handles,
    gop: Gop,
    rate: RateControl,
    rate_dirty: bool,
    upload: Option<UploadSurface>,
    format: SpsFormat,
    va: Va,
}

fn whole(size: Size) -> Rect {
    Rect::new(0, 0, size.w, size.h)
}

impl VaapiEncoder {
    pub(super) fn open(config: EncoderConfig, node: &RenderNode) -> Result<Self, LinuxError> {
        let va = Va::open(&node.path)?;
        let yuv = format::yuv_format(config.chroma).ok_or(LinuxError::Unavailable("this chroma format"))?;
        let profile =
            format::profile(config.codec, config.chroma).ok_or(LinuxError::Unavailable("this profile"))?;
        let entrypoint = format::pick_entrypoint(&va.entrypoints(profile)?)
            .ok_or(LinuxError::Unavailable("a VA-API encoder"))?;
        let attribute = |kind| va.attribute(profile, entrypoint, kind);
        let rate_mode = format::pick_rate_control(
            attribute(sys::VAConfigAttribType_VAConfigAttribRateControl)?.unwrap_or(0),
        )
        .ok_or(LinuxError::Unavailable("bitrate control"))?;
        let packed = attribute(sys::VAConfigAttribType_VAConfigAttribEncPackedHeaders)?.unwrap_or(0);
        let surfaces = attribute(sys::VAConfigAttribType_VAConfigAttribRTFormat)?.unwrap_or(0);
        if !format::supports_headers(packed) || !format::supports_surface(surfaces, yuv) {
            return Err(LinuxError::Unavailable("this encoder configuration"));
        }
        let tools = match config.codec {
            Codec::Hevc => format::hevc_tools(
                attribute(sys::VAConfigAttribType_VAConfigAttribEncHEVCFeatures)?,
                attribute(sys::VAConfigAttribType_VAConfigAttribEncHEVCBlockSizes)?,
            ),
            Codec::H264 => HevcTools::default(),
        };
        let coding = Coding {
            codec: config.codec,
            chroma: config.chroma,
            size: config.size,
            fps: config.fps,
            color: config.color,
        };
        let handles = Self::create_handles(&va, profile, entrypoint, rate_mode, yuv, coding)?;
        let stream = parameter_sets(coding, tools);
        let (sequence, picture) = format::split_parameter_sets(&stream);
        let mut encoder = Self {
            config,
            coding,
            tools,
            headers: Headers {
                sequence: sequence.to_vec(),
                picture: picture.to_vec(),
                all: stream,
            },
            handles,
            gop: Gop::default(),
            rate: RateControl::new(config.bitrate, config.fps),
            rate_dirty: true,
            upload: None,
            format: config.wanted_format(),
            va,
        };
        let mut scope = Scope::default();
        let first = encoder.submit(&mut scope, true);
        encoder.release(scope);
        let first = first?;
        encoder.format = SpsFormat::find_in_annexb(config.codec, &first.data).ok_or_else(|| {
            LinuxError::failed("opening the encoder", "the first frame has no parameter sets")
        })?;
        Ok(encoder)
    }

    fn create_handles(
        va: &Va,
        profile: sys::VAProfile,
        entrypoint: sys::VAEntrypoint,
        rate_mode: u32,
        yuv: YuvFormat,
        coding: Coding,
    ) -> Result<Handles, LinuxError> {
        let coded = coding.coded_size();
        let encode_config = va.create_config(
            profile,
            entrypoint,
            &[
                (sys::VAConfigAttribType_VAConfigAttribRTFormat, yuv.rt_format),
                (sys::VAConfigAttribType_VAConfigAttribRateControl, rate_mode),
                (
                    sys::VAConfigAttribType_VAConfigAttribEncPackedHeaders,
                    sys::VA_ENC_PACKED_HEADER_SEQUENCE | sys::VA_ENC_PACKED_HEADER_PICTURE,
                ),
            ],
        )?;
        let mut surfaces = [0; 3];
        for surface in &mut surfaces {
            *surface = va.create_surface(yuv.rt_format, coded, Some(yuv.fourcc))?;
        }
        let encode_context = va.create_context(encode_config, coded, &mut surfaces)?;
        let vpp_config = va.create_config(
            sys::VAProfile_VAProfileNone,
            sys::VAEntrypoint_VAEntrypointVideoProc,
            &[],
        )?;
        let vpp_context = va.create_context(vpp_config, coded, &mut [])?;
        let capacity = coded
            .w
            .saturating_mul(coded.h)
            .saturating_mul(CODED_BYTES_PER_PIXEL);
        let coded_buffer = va.create_coded_buffer(encode_context, capacity)?;
        Ok(Handles {
            encode_config,
            encode_context,
            vpp_config,
            vpp_context,
            input: surfaces[0],
            recon: [surfaces[1], surfaces[2]],
            current: 0,
            coded: coded_buffer,
        })
    }

    fn release(&self, scope: Scope) {
        for buffer in scope.buffers {
            self.va.destroy_buffer(buffer);
        }
        for surface in scope.surfaces {
            self.va.destroy_surface(surface);
        }
    }

    fn track_buffer<T: Copy>(
        &self,
        scope: &mut Scope,
        kind: sys::VABufferType,
        value: &T,
    ) -> Result<u32, LinuxError> {
        let id = self.va.create_buffer(self.handles.encode_context, kind, value)?;
        scope.buffers.push(id);
        Ok(id)
    }

    fn track_misc<T: Copy>(
        &self,
        scope: &mut Scope,
        kind: sys::VAEncMiscParameterType,
        payload: T,
    ) -> Result<u32, LinuxError> {
        let id = self.va.create_misc(self.handles.encode_context, kind, payload)?;
        scope.buffers.push(id);
        Ok(id)
    }

    fn packed_header(
        &self,
        scope: &mut Scope,
        kind: sys::VAEncPackedHeaderType,
        bytes: &[u8],
    ) -> Result<[u32; 2], LinuxError> {
        let parameters = self.track_buffer(
            scope,
            sys::VABufferType_VAEncPackedHeaderParameterBufferType,
            &params::packed_header(kind, bytes),
        )?;
        let data = self.va.create_bytes(
            self.handles.encode_context,
            sys::VABufferType_VAEncPackedHeaderDataBufferType,
            bytes,
        )?;
        scope.buffers.push(data);
        Ok([parameters, data])
    }

    fn sequence_buffer(&self, scope: &mut Scope) -> Result<u32, LinuxError> {
        let kind = sys::VABufferType_VAEncSequenceParameterBufferType;
        match self.config.codec {
            Codec::H264 => self.track_buffer(scope, kind, &params::h264_sequence(self.coding, self.rate)),
            Codec::Hevc => self.track_buffer(
                scope,
                kind,
                &params::hevc_sequence(self.coding, self.tools, self.rate),
            ),
        }
    }

    fn picture_buffer(
        &self,
        scope: &mut Scope,
        slot: Slot,
        reference: Option<u32>,
    ) -> Result<u32, LinuxError> {
        let kind = sys::VABufferType_VAEncPictureParameterBufferType;
        let recon = self.handles.recon[self.handles.current];
        let coded = self.handles.coded;
        match self.config.codec {
            Codec::H264 => {
                self.track_buffer(scope, kind, &params::h264_picture(slot, recon, reference, coded))
            }
            Codec::Hevc => self.track_buffer(
                scope,
                kind,
                &params::hevc_picture(slot, self.tools, recon, reference, coded),
            ),
        }
    }

    fn slice_buffer(&self, scope: &mut Scope, slot: Slot, reference: Option<u32>) -> Result<u32, LinuxError> {
        let kind = sys::VABufferType_VAEncSliceParameterBufferType;
        match self.config.codec {
            Codec::H264 => self.track_buffer(scope, kind, &params::h264_slice(slot, self.coding, reference)),
            Codec::Hevc => self.track_buffer(
                scope,
                kind,
                &params::hevc_slice(slot, self.coding, self.tools, reference),
            ),
        }
    }

    fn rate_buffers(&self, scope: &mut Scope) -> Result<[u32; 3], LinuxError> {
        Ok([
            self.track_misc(
                scope,
                sys::VAEncMiscParameterType_VAEncMiscParameterTypeRateControl,
                params::rate_control(self.rate),
            )?,
            self.track_misc(
                scope,
                sys::VAEncMiscParameterType_VAEncMiscParameterTypeHRD,
                params::hrd(self.rate),
            )?,
            self.track_misc(
                scope,
                sys::VAEncMiscParameterType_VAEncMiscParameterTypeFrameRate,
                params::frame_rate(self.coding.fps),
            )?,
        ])
    }

    fn picture_buffers(
        &self,
        scope: &mut Scope,
        slot: Slot,
        reference: Option<u32>,
    ) -> Result<Vec<u32>, LinuxError> {
        let mut ids = Vec::new();
        if slot.idr {
            ids.push(self.sequence_buffer(scope)?);
            ids.extend(self.packed_header(
                scope,
                sys::VAEncPackedHeaderType_VAEncPackedHeaderSequence,
                &self.headers.sequence,
            )?);
        }
        if slot.idr || self.rate_dirty {
            ids.extend(self.rate_buffers(scope)?);
        }
        ids.push(self.picture_buffer(scope, slot, reference)?);
        if slot.idr {
            ids.extend(self.packed_header(
                scope,
                sys::VAEncPackedHeaderType_VAEncPackedHeaderPicture,
                &self.headers.picture,
            )?);
        }
        ids.push(self.slice_buffer(scope, slot, reference)?);
        Ok(ids)
    }

    fn submit(&mut self, scope: &mut Scope, keyframe: bool) -> Result<Encoded, LinuxError> {
        let result = self.render_frame(scope, keyframe);
        if result.is_err() {
            self.gop.require_idr();
        }
        result
    }

    fn render_frame(&mut self, scope: &mut Scope, keyframe: bool) -> Result<Encoded, LinuxError> {
        let slot = self.gop.next(keyframe);
        let current = self.handles.current;
        let reference = (!slot.idr).then(|| self.handles.recon[1 - current]);
        let mut buffers = self.picture_buffers(scope, slot, reference)?;
        self.va
            .render(self.handles.encode_context, self.handles.input, &mut buffers)?;
        self.va.sync(self.handles.input)?;
        let data = self.va.read_coded(self.handles.coded)?;
        self.handles.current = 1 - current;
        self.rate_dirty = false;
        let data = if slot.idr {
            with_parameter_sets(self.config.codec, &self.headers.all, data)
        } else {
            data
        };
        Ok(Encoded {
            data,
            keyframe: slot.idr,
        })
    }

    fn uploaded(&mut self, memory: &Memory) -> Result<u32, LinuxError> {
        if let Some(current) = &self.upload
            && current.size == memory.size
            && current.fourcc == memory.fourcc
        {
            let (surface, upload) = (current.surface, current.upload);
            self.va.put_memory(surface, memory, upload)?;
            return Ok(surface);
        }
        if let Some(old) = self.upload.take() {
            self.va.destroy_surface(old.surface);
        }
        let upload = format::choose_upload(memory.fourcc, &self.va.image_fourccs()?)
            .ok_or(LinuxError::Unavailable("this pixel format"))?;
        let surface = self
            .va
            .create_surface(sys::VA_RT_FORMAT_RGB32, memory.size, Some(upload.va_fourcc))?;
        self.upload = Some(UploadSurface {
            size: memory.size,
            fourcc: memory.fourcc,
            surface,
            upload,
        });
        self.va.put_memory(surface, memory, upload)?;
        Ok(surface)
    }

    fn imported(&self, scope: &mut Scope, dmabuf: &Dmabuf) -> Result<u32, LinuxError> {
        let fourcc =
            format::import_fourcc(dmabuf.fourcc).ok_or(LinuxError::Unavailable("this pixel format"))?;
        let surface = self.va.import_dmabuf(dmabuf, fourcc)?;
        scope.surfaces.push(surface);
        Ok(surface)
    }

    fn source(&mut self, scope: &mut Scope, pixels: &Pixels) -> Result<u32, LinuxError> {
        match pixels {
            Pixels::Dmabuf(dmabuf) => self.imported(scope, dmabuf),
            Pixels::Memory(memory) => self.uploaded(memory),
        }
    }

    fn convert_and_encode(
        &mut self,
        scope: &mut Scope,
        pixels: &Pixels,
        keyframe: bool,
    ) -> Result<Encoded, LinuxError> {
        let source = self.source(scope, pixels)?;
        self.va.convert(
            self.handles.vpp_context,
            (source, whole(pixels.size())),
            (self.handles.input, whole(self.config.size)),
            Conversion::RgbToLimitedYuv,
        )?;
        self.va.sync(self.handles.input)?;
        self.submit(scope, keyframe)
    }

    fn read_dmabuf(&self, scope: &mut Scope, dmabuf: &Dmabuf, rect: Rect) -> Result<Vec<u8>, LinuxError> {
        ensure_inside(rect, dmabuf.size)?;
        let source = self.imported(scope, dmabuf)?;
        let size = Size::new(rect.w, rect.h);
        let target = self
            .va
            .create_surface(sys::VA_RT_FORMAT_RGB32, size, Some(sys::VA_FOURCC_RGBA))?;
        scope.surfaces.push(target);
        self.va.convert(
            self.handles.vpp_context,
            (source, rect),
            (target, whole(size)),
            Conversion::RgbToRgb,
        )?;
        self.va.sync(target)?;
        let (data, pitch) = self.va.download(target, sys::VA_FOURCC_RGBA, size)?;
        rgba_region(ABGR8888, pitch, &data, whole(size))
    }
}

impl VideoEncoder for VaapiEncoder {
    fn format(&self) -> SpsFormat {
        self.format
    }

    fn encode(&mut self, pixels: &Pixels, keyframe: bool) -> Result<Encoded, LinuxError> {
        let mut scope = Scope::default();
        let result = self.convert_and_encode(&mut scope, pixels, keyframe);
        self.release(scope);
        result
    }

    fn set_bitrate(&mut self, bps: u32) -> Result<(), LinuxError> {
        self.rate = RateControl::new(bps, self.coding.fps);
        self.rate_dirty = true;
        Ok(())
    }

    fn set_fps(&mut self, fps: u32) -> Result<(), LinuxError> {
        self.coding.fps = fps.max(1);
        self.rate = RateControl::new(self.rate.bitrate, self.coding.fps);
        self.rate_dirty = true;
        Ok(())
    }

    fn read_rgba(&mut self, pixels: &Pixels, rect: Rect) -> Result<Vec<u8>, LinuxError> {
        match pixels {
            Pixels::Memory(memory) => {
                ensure_inside(rect, memory.size)?;
                rgba_region(memory.fourcc, index(memory.stride), &memory.data, rect)
            }
            Pixels::Dmabuf(dmabuf) => {
                let mut scope = Scope::default();
                let result = self.read_dmabuf(&mut scope, dmabuf, rect);
                self.release(scope);
                result
            }
        }
    }
}

impl Drop for VaapiEncoder {
    fn drop(&mut self) {
        self.va.destroy_context(self.handles.encode_context);
        self.va.destroy_context(self.handles.vpp_context);
        self.va.destroy_buffer(self.handles.coded);
        for surface in [self.handles.input, self.handles.recon[0], self.handles.recon[1]] {
            self.va.destroy_surface(surface);
        }
        if let Some(upload) = self.upload.take() {
            self.va.destroy_surface(upload.surface);
        }
        self.va.destroy_config(self.handles.encode_config);
        self.va.destroy_config(self.handles.vpp_config);
    }
}

#[cfg(test)]
mod tests {
    use openremote_media::{Chroma, ColorSpace};

    use super::*;
    use crate::encode::{choice, probe};

    fn first_vaapi_node() -> RenderNode {
        choice::backends(&choice::system_nodes())
            .into_iter()
            .find_map(|backend| match backend {
                choice::Backend::Vaapi(node) => Some(node),
                choice::Backend::Nvenc(_) => None,
            })
            .unwrap()
    }

    fn config(codec: Codec, chroma: Chroma) -> EncoderConfig {
        EncoderConfig {
            codec,
            chroma,
            bit_depth: 8,
            size: Size::new(1280, 720),
            fps: 60,
            bitrate: 8_000_000,
            color: ColorSpace::Srgb,
        }
    }

    fn run(config: EncoderConfig) {
        let mut encoder = VaapiEncoder::open(config, &first_vaapi_node()).unwrap();
        assert_eq!(encoder.format(), config.wanted_format());
        let frame = Pixels::Memory(probe::pattern(config.size));
        let first = encoder.encode(&frame, true).unwrap();
        assert!(first.keyframe);
        assert_eq!(
            SpsFormat::find_in_annexb(config.codec, &first.data),
            Some(config.wanted_format())
        );
        let second = encoder.encode(&frame, false).unwrap();
        assert!(!second.keyframe);
        assert_ne!(second.data.len(), 0);
        encoder.set_bitrate(4_000_000).unwrap();
        encoder.set_fps(30).unwrap();
        assert_ne!(encoder.encode(&frame, false).unwrap().data.len(), 0);
        let again = encoder.encode(&frame, true).unwrap();
        assert!(again.keyframe);
        assert_eq!(
            encoder.read_rgba(&frame, Rect::new(0, 0, 8, 8)).unwrap().len(),
            8 * 8 * 4
        );
    }

    #[test]
    #[ignore = "needs a VA-API capable GPU"]
    fn hevc_four_two_zero_keyframes_and_delta_frames_come_out_of_the_gpu() {
        run(config(Codec::Hevc, Chroma::Yuv420));
    }

    #[test]
    #[ignore = "needs a VA-API capable GPU"]
    fn h264_four_two_zero_keyframes_and_delta_frames_come_out_of_the_gpu() {
        run(config(Codec::H264, Chroma::Yuv420));
    }

    #[test]
    #[ignore = "needs a VA-API capable GPU with a 4:4:4 HEVC encoder"]
    fn hevc_four_four_four_keeps_its_chroma_in_the_stream() {
        run(config(Codec::Hevc, Chroma::Yuv444));
    }
}
