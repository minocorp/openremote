use openremote_media::{Rect, bitstream::SpsFormat};

use super::{
    api::{Handle, Picture, Session, StoredConfig},
    config::{apply_rate, initialize_params, tune},
    cuda::{Cuda, DeviceBuffer, Region},
    egl::Importer,
    format::{self, input_format},
    sys,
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
    frame::{Dmabuf, Memory, Pixels},
};

const BYTES_PER_PIXEL: usize = 4;

#[derive(Debug, Clone, Copy)]
struct Input {
    buffer: DeviceBuffer,
    registered: Handle,
    format: sys::NV_ENC_BUFFER_FORMAT,
}

pub(super) struct NvencEncoder {
    config: EncoderConfig,
    fps: u32,
    rate: RateControl,
    codec_config: StoredConfig,
    headers: Vec<u8>,
    format: SpsFormat,
    frame_index: u32,
    need_idr: bool,
    input: Option<Input>,
    output: Handle,
    importer: Option<Importer>,
    card: Option<std::path::PathBuf>,
    session: Session,
    cuda: Cuda,
}

impl NvencEncoder {
    pub(super) fn open(config: EncoderConfig, node: &RenderNode) -> Result<Self, LinuxError> {
        let cuda = Cuda::open(&node.pci_address)?;
        let session = Session::open(cuda.context())?;
        let rate = RateControl::new(config.bitrate, config.fps);
        let preset = session.preset_config(format::codec_guid(config.codec), format::PRESET_P4)?;
        let mut codec_config = StoredConfig(Box::new(tune(preset, config, rate)));
        session.initialize(initialize_params(config, config.fps), &mut codec_config.0)?;
        let output = session.create_bitstream()?;
        let headers = session.sequence_params()?;
        let format = SpsFormat::find_in_annexb(config.codec, &headers).ok_or_else(|| {
            LinuxError::failed("opening the encoder", "the sequence parameters carry no SPS")
        })?;
        Ok(Self {
            config,
            fps: config.fps,
            rate,
            codec_config,
            headers,
            format,
            frame_index: 0,
            need_idr: true,
            input: None,
            output,
            importer: None,
            card: node.card.clone(),
            session,
            cuda,
        })
    }

    fn input_for(&mut self, buffer_format: sys::NV_ENC_BUFFER_FORMAT) -> Result<Input, LinuxError> {
        let size = self.config.size;
        let width_bytes = index(size.w) * BYTES_PER_PIXEL;
        let buffer = match self.input.take() {
            Some(current) if current.format == buffer_format => {
                self.input = Some(current);
                return Ok(current);
            }
            Some(current) => {
                self.session.unregister(current.registered);
                current.buffer
            }
            None => self.cuda.alloc(width_bytes, index(size.h))?,
        };
        let registered = self
            .session
            .register(buffer.address, size, buffer.pitch, buffer_format);
        let registered = match registered {
            Ok(registered) => registered,
            Err(error) => {
                self.cuda.release(buffer);
                return Err(error);
            }
        };
        let input = Input {
            buffer,
            registered,
            format: buffer_format,
        };
        self.input = Some(input);
        Ok(input)
    }

    fn with_importer<R>(
        &mut self,
        work: impl FnOnce(&mut Importer, &Cuda) -> Result<R, LinuxError>,
    ) -> Result<R, LinuxError> {
        let mut importer = match self.importer.take() {
            Some(importer) => importer,
            None => Importer::open(self.card.as_deref())?,
        };
        let result = work(&mut importer, &self.cuda);
        self.importer = Some(importer);
        result
    }

    fn copy_in(&mut self, pixels: &Pixels, target: DeviceBuffer) -> Result<(), LinuxError> {
        let size = self.config.size;
        let region = Region {
            x: 0,
            y: 0,
            width_bytes: index(size.w) * BYTES_PER_PIXEL,
            height: index(size.h),
        };
        if pixels.size() != size {
            return self.with_importer(|importer, cuda| {
                importer.with_scaled(pixels, size, |image| {
                    cuda.copy_image_to_device(image, region, target)
                })
            });
        }
        match pixels {
            Pixels::Memory(memory) => self.cuda.upload(
                &memory.data,
                index(memory.stride),
                target,
                region.width_bytes,
                region.height,
            ),
            Pixels::Dmabuf(dmabuf) => self.with_importer(|importer, cuda| {
                importer.with_image(dmabuf, |image| cuda.copy_image_to_device(image, region, target))
            }),
        }
    }

    fn encode_mapped(&mut self, input: Input, mapped: Handle, keyframe: bool) -> Result<Encoded, LinuxError> {
        let forced = keyframe || self.need_idr;
        let flags = if forced {
            format::FORCE_IDR | format::OUTPUT_PARAMETER_SETS
        } else {
            0
        };
        self.session.encode(&Picture {
            size: self.config.size,
            pitch: input.buffer.pitch,
            flags,
            index: self.frame_index,
            input: mapped,
            output: self.output,
            buffer_format: input.format,
        })?;
        let (data, picture_type) = self.session.read_bitstream(self.output)?;
        self.frame_index = self.frame_index.wrapping_add(1);
        self.need_idr = false;
        let idr = picture_type == sys::_NV_ENC_PIC_TYPE_NV_ENC_PIC_TYPE_IDR;
        let data = if idr {
            with_parameter_sets(self.config.codec, &self.headers, data)
        } else {
            data
        };
        Ok(Encoded { data, keyframe: idr })
    }

    fn reconfigure(&mut self) -> Result<(), LinuxError> {
        apply_rate(&mut self.codec_config.0, self.rate);
        self.session
            .reconfigure(initialize_params(self.config, self.fps), &mut self.codec_config.0)
    }

    fn read_dmabuf(&mut self, dmabuf: &Dmabuf, rect: Rect) -> Result<Vec<u8>, LinuxError> {
        ensure_inside(rect, dmabuf.size)?;
        let region = Region {
            x: index(rect.x) * BYTES_PER_PIXEL,
            y: index(rect.y),
            width_bytes: index(rect.w) * BYTES_PER_PIXEL,
            height: index(rect.h),
        };
        let packed = self.with_importer(|importer, cuda| {
            importer.with_image(dmabuf, |image| cuda.copy_image_to_host(image, region))
        })?;
        rgba_region(
            dmabuf.fourcc,
            region.width_bytes,
            &packed,
            Rect::new(0, 0, rect.w, rect.h),
        )
    }
}

fn read_memory(memory: &Memory, rect: Rect) -> Result<Vec<u8>, LinuxError> {
    ensure_inside(rect, memory.size)?;
    rgba_region(memory.fourcc, index(memory.stride), &memory.data, rect)
}

impl VideoEncoder for NvencEncoder {
    fn format(&self) -> SpsFormat {
        self.format
    }

    fn encode(&mut self, pixels: &Pixels, keyframe: bool) -> Result<Encoded, LinuxError> {
        let scaled = pixels.size() != self.config.size;
        let format = input_format(pixels, scaled).ok_or(LinuxError::Unavailable("this pixel format"))?;
        let input = self.input_for(format)?;
        let copied = self.copy_in(pixels, input.buffer);
        let result = copied.and_then(|()| {
            let mapped = self.session.map(input.registered)?;
            let encoded = self.encode_mapped(input, mapped, keyframe);
            self.session.unmap(mapped);
            encoded
        });
        if result.is_err() {
            self.need_idr = true;
        }
        result
    }

    fn set_bitrate(&mut self, bps: u32) -> Result<(), LinuxError> {
        self.rate = RateControl::new(bps, self.fps);
        self.reconfigure()
    }

    fn set_fps(&mut self, fps: u32) -> Result<(), LinuxError> {
        self.fps = fps.max(1);
        self.rate = RateControl::new(self.rate.bitrate, self.fps);
        self.reconfigure()
    }

    fn read_rgba(&mut self, pixels: &Pixels, rect: Rect) -> Result<Vec<u8>, LinuxError> {
        match pixels {
            Pixels::Memory(memory) => read_memory(memory, rect),
            Pixels::Dmabuf(dmabuf) => self.read_dmabuf(dmabuf, rect),
        }
    }
}

impl Drop for NvencEncoder {
    fn drop(&mut self) {
        if let Some(input) = self.input.take() {
            self.session.unregister(input.registered);
            self.cuda.release(input.buffer);
        }
        self.session.destroy_bitstream(self.output);
    }
}

#[cfg(test)]
mod tests {
    use openremote_media::{Chroma, Codec, ColorSpace, Size};

    use super::*;
    use crate::encode::probe;

    fn node() -> RenderNode {
        crate::encode::choice::backends(&crate::encode::choice::system_nodes())
            .into_iter()
            .find_map(|backend| match backend {
                crate::encode::choice::Backend::Nvenc(node) => Some(node),
                crate::encode::choice::Backend::Vaapi(_) => None,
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
        let mut encoder = NvencEncoder::open(config, &node()).unwrap();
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
        assert!(encoder.encode(&frame, true).unwrap().keyframe);
        assert_eq!(
            encoder.read_rgba(&frame, Rect::new(0, 0, 8, 8)).unwrap().len(),
            8 * 8 * 4
        );
    }

    #[test]
    #[ignore = "needs an NVIDIA GPU with NVENC"]
    fn hevc_four_two_zero_keyframes_and_delta_frames_come_out_of_the_gpu() {
        run(config(Codec::Hevc, Chroma::Yuv420));
    }

    #[test]
    #[ignore = "needs an NVIDIA GPU with NVENC"]
    fn h264_four_two_zero_keyframes_and_delta_frames_come_out_of_the_gpu() {
        run(config(Codec::H264, Chroma::Yuv420));
    }

    #[test]
    #[ignore = "needs an NVIDIA GPU with NVENC"]
    fn hevc_four_four_four_keeps_its_chroma_in_the_stream() {
        run(config(Codec::Hevc, Chroma::Yuv444));
    }

    #[test]
    #[ignore = "needs an NVIDIA GPU with NVENC"]
    fn frames_of_another_size_are_scaled_on_the_gpu_to_the_stream_size() {
        let config = config(Codec::Hevc, Chroma::Yuv420);
        let mut encoder = NvencEncoder::open(config, &node()).unwrap();
        for size in [Size::new(1920, 1080), Size::new(640, 360)] {
            let other = Pixels::Memory(probe::pattern(size));
            let first = encoder.encode(&other, true).unwrap();
            assert!(first.keyframe, "{size:?}");
            assert!(!encoder.encode(&other, false).unwrap().keyframe, "{size:?}");
        }
        let same = Pixels::Memory(probe::pattern(config.size));
        assert!(!encoder.encode(&same, false).unwrap().keyframe);
    }
}
