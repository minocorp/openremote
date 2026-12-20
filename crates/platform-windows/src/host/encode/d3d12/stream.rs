use std::collections::HashMap;

use openremote_media::{Chroma, Codec, ColorSpace, Size};
use windows::{
    Win32::{
        Graphics::Direct3D12::{
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COMMON,
            D3D12_RESOURCE_STATE_VIDEO_ENCODE_READ, D3D12_RESOURCE_STATE_VIDEO_ENCODE_WRITE, ID3D12Device,
            ID3D12Fence, ID3D12Resource,
        },
        Media::MediaFoundation::{
            D3D12_VIDEO_ENCODER_COMPRESSED_BITSTREAM, D3D12_VIDEO_ENCODER_ENCODE_OPERATION_METADATA_BUFFER,
            D3D12_VIDEO_ENCODER_ENCODEFRAME_INPUT_ARGUMENTS,
            D3D12_VIDEO_ENCODER_ENCODEFRAME_OUTPUT_ARGUMENTS,
            D3D12_VIDEO_ENCODER_FRAME_SUBREGION_LAYOUT_MODE_FULL_FRAME,
            D3D12_VIDEO_ENCODER_FRAME_SUBREGION_METADATA, D3D12_VIDEO_ENCODER_OUTPUT_METADATA,
            D3D12_VIDEO_ENCODER_RECONSTRUCTED_PICTURE, D3D12_VIDEO_ENCODER_RESOLVE_METADATA_INPUT_ARGUMENTS,
            D3D12_VIDEO_ENCODER_RESOLVE_METADATA_OUTPUT_ARGUMENTS, D3D12_VIDEO_ENCODER_SEQUENCE_CONTROL_DESC,
            D3D12_VIDEO_ENCODER_SEQUENCE_CONTROL_FLAG_NONE,
            D3D12_VIDEO_ENCODER_SEQUENCE_CONTROL_FLAG_RATE_CONTROL_CHANGE, ID3D12VideoDevice3,
        },
    },
    core::Interface,
};

use super::{
    caps::{self, Capabilities, Requirements},
    convert::Converter,
    geometry::{aligned, bitstream_capacity, fits, picture_size, target_size},
    output::{self, METADATA_SIZE, SUBREGION_SIZE, metadata_size},
    picture::{Pictures, control},
    profile::Profile,
    queues::Queues,
    rate::RateControl,
    references::{Dpb, Step},
    resources::{Memory, Usage, borrowed, buffer, enter, leave, read, texture, transition},
    session::{Geometry, Session},
    settings::resolution,
};
use crate::{
    error::WindowsError,
    gpu::{Gpu, d3d12_device},
    host::encode::{CapturedFrame, EncodeLimits, EncoderConfig, VideoEncoder, ltr::FramePlan},
};

const RESOLVED_SIZE: usize = metadata_size(1);
const CACHE_LIMIT: usize = 8;

const _: () = assert!(size_of::<D3D12_VIDEO_ENCODER_OUTPUT_METADATA>() == METADATA_SIZE);
const _: () = assert!(size_of::<D3D12_VIDEO_ENCODER_FRAME_SUBREGION_METADATA>() == SUBREGION_SIZE);

pub(crate) fn limits(gpu: &Gpu, codec: Codec, chroma: Chroma, bit_depth: u8) -> Option<EncodeLimits> {
    let profile = Profile::for_format(codec, chroma, bit_depth)?;
    let (device, video) = devices(gpu)
        .inspect_err(|error| tracing::debug!(%error, "D3D12 video encode is unavailable"))
        .ok()?;
    let capabilities = caps::probe(&device, &video, profile, true)
        .inspect_err(|error| tracing::debug!(%error, ?profile, "D3D12 video encode cannot use this profile"))
        .ok()?;
    Some(EncodeLimits {
        max: capabilities.max,
        ltr: capabilities.long_term,
    })
}

pub(crate) fn open(gpu: &Gpu, config: &EncoderConfig) -> Result<Box<dyn VideoEncoder>, WindowsError> {
    Ok(Box::new(D3d12Encoder::new(gpu, config)?))
}

fn devices(gpu: &Gpu) -> Result<(ID3D12Device, ID3D12VideoDevice3), WindowsError> {
    let device = d3d12_device(&gpu.adapter)?;
    let video = device
        .cast::<ID3D12VideoDevice3>()
        .map_err(|_| WindowsError::Unsupported("D3D12 video encode"))?;
    Ok((device, video))
}

#[derive(Debug)]
struct Outputs {
    bitstream: ID3D12Resource,
    capacity: u64,
    metadata: ID3D12Resource,
    resolved: ID3D12Resource,
}

impl Outputs {
    fn new(
        device: &ID3D12Device,
        target: Size,
        chroma: Chroma,
        requirements: Requirements,
    ) -> Result<Self, WindowsError> {
        let capacity = bitstream_capacity(target, chroma, requirements.bitstream_alignment);
        let metadata = aligned(
            u64::from(requirements.metadata_size.max(1)),
            requirements.metadata_alignment,
        );
        Ok(Self {
            bitstream: buffer(device, capacity, Memory::Readback)?,
            capacity,
            metadata: buffer(device, metadata, Memory::Gpu)?,
            resolved: buffer(device, RESOLVED_SIZE as u64, Memory::Readback)?,
        })
    }
}

#[derive(Debug)]
struct D3d12Encoder {
    device: ID3D12Device,
    video: ID3D12VideoDevice3,
    capabilities: Capabilities,
    geometry: Geometry,
    color: ColorSpace,
    session: Session,
    rate: RateControl,
    queues: Queues,
    converter: Converter,
    input: ID3D12Resource,
    pictures: Pictures,
    outputs: Outputs,
    dpb: Dpb,
    idr: u16,
    sources: HashMap<u64, ID3D12Resource>,
    fences: HashMap<u64, ID3D12Fence>,
}

impl D3d12Encoder {
    fn new(gpu: &Gpu, config: &EncoderConfig) -> Result<Self, WindowsError> {
        let profile = Profile::for_format(config.codec, config.chroma, config.bit_depth).ok_or(
            WindowsError::Unsupported("this codec, chroma and bit depth with D3D12 video encode"),
        )?;
        let (device, video) = devices(gpu)?;
        let capabilities = caps::probe(&device, &video, profile, config.ltr)?;
        let picture = picture_size(config.size, profile.chroma());
        let target = target_size(picture, capabilities.multiple);
        if !(fits(target, capabilities.max) && fits(capabilities.min, target)) {
            return Err(WindowsError::Unsupported(
                "this resolution with D3D12 video encode",
            ));
        }
        let geometry = Geometry { picture, target };
        let rate = RateControl::new(config.bitrate, config.fps);
        let session = Session::open(&video, &capabilities, geometry, config.color, rate.targets())?;
        let requirements = caps::requirements(&video, &session.settings, target)
            .ok_or(WindowsError::Unsupported("encoder buffers for this resolution"))?;
        let format = session.settings.format();
        let input = texture(
            &device,
            target,
            format,
            1,
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        )?;
        Ok(Self {
            converter: Converter::new(&device, &input, target, profile.chroma())?,
            pictures: Pictures::new(
                &device,
                target,
                format,
                Dpb::buffers(capabilities.long_term),
                session.picture_layout(),
            )?,
            outputs: Outputs::new(&device, target, profile.chroma(), requirements)?,
            queues: Queues::new(&device)?,
            dpb: Dpb::new(capabilities.long_term),
            device,
            video,
            capabilities,
            geometry,
            color: config.color,
            session,
            rate,
            input,
            idr: 0,
            sources: HashMap::new(),
            fences: HashMap::new(),
        })
    }

    fn apply_rate(&mut self) -> Result<bool, WindowsError> {
        if !self.rate.pending() {
            return Ok(false);
        }
        let targets = self.rate.targets();
        if self.session.reconfigurable() {
            self.session.rate = self.session.rate.retarget(targets);
            return Ok(true);
        }
        self.session = Session::open(
            &self.video,
            &self.capabilities,
            self.geometry,
            self.color,
            targets,
        )?;
        self.dpb.clear();
        self.rate.applied();
        Ok(false)
    }

    fn encode_step(
        &mut self,
        frame: &CapturedFrame,
        step: &Step,
        change: bool,
    ) -> Result<Vec<u8>, WindowsError> {
        let source = cached(&mut self.sources, frame.texture.id, || {
            frame.texture.open_in(&self.device)
        })?;
        let fence = cached(&mut self.fences, frame.fence.id, || {
            frame.fence.open_in(&self.device)
        })?;
        let recorded = self.queues.begin().and_then(|()| {
            self.converter.record(
                &self.device,
                &self.queues.compute,
                &source,
                frame.texture.format,
                &self.input,
            );
            self.record_encode(step, change)
        });
        let closed = self.queues.close();
        recorded.and(closed)?;
        self.queues.submit(&fence, frame.fence_value)?;
        self.collect(step)
    }

    fn record_encode(&self, step: &Step, change: bool) -> Result<(), WindowsError> {
        let (reconstructed, subresource) = self
            .pictures
            .get(step.buffer)
            .ok_or(WindowsError::Unavailable("a reconstructed picture buffer"))?;
        let mut usages = vec![
            Usage::whole(&self.input, D3D12_RESOURCE_STATE_VIDEO_ENCODE_READ),
            Usage::whole(&self.outputs.bitstream, D3D12_RESOURCE_STATE_VIDEO_ENCODE_WRITE),
        ];
        usages.extend(
            self.pictures
                .usages(step.buffer, D3D12_RESOURCE_STATE_VIDEO_ENCODE_WRITE),
        );
        for picture in &step.pictures {
            usages.extend(
                self.pictures
                    .usages(picture.buffer, D3D12_RESOURCE_STATE_VIDEO_ENCODE_READ),
            );
        }
        let metadata = Usage::whole(&self.outputs.metadata, D3D12_RESOURCE_STATE_VIDEO_ENCODE_WRITE);
        let resolved = Usage::whole(&self.outputs.resolved, D3D12_RESOURCE_STATE_VIDEO_ENCODE_WRITE);
        let mut opening = enter(&usages);
        opening.push(transition(
            &metadata,
            D3D12_RESOURCE_STATE_COMMON,
            D3D12_RESOURCE_STATE_VIDEO_ENCODE_WRITE,
        ));
        let middle = [
            transition(
                &metadata,
                D3D12_RESOURCE_STATE_VIDEO_ENCODE_WRITE,
                D3D12_RESOURCE_STATE_VIDEO_ENCODE_READ,
            ),
            transition(
                &resolved,
                D3D12_RESOURCE_STATE_COMMON,
                D3D12_RESOURCE_STATE_VIDEO_ENCODE_WRITE,
            ),
        ];
        let mut closing = leave(&usages);
        closing.push(transition(
            &metadata,
            D3D12_RESOURCE_STATE_VIDEO_ENCODE_READ,
            D3D12_RESOURCE_STATE_COMMON,
        ));
        closing.push(transition(
            &resolved,
            D3D12_RESOURCE_STATE_VIDEO_ENCODE_WRITE,
            D3D12_RESOURCE_STATE_COMMON,
        ));
        unsafe { self.queues.encode.ResourceBarrier(&opening) };
        self.encode_frame(step, change, reconstructed, subresource);
        unsafe { self.queues.encode.ResourceBarrier(&middle) };
        self.resolve_metadata();
        unsafe { self.queues.encode.ResourceBarrier(&closing) };
        Ok(())
    }

    fn encode_frame(&self, step: &Step, change: bool, reconstructed: &ID3D12Resource, subresource: u32) {
        let session = &self.session;
        let sequence = D3D12_VIDEO_ENCODER_SEQUENCE_CONTROL_DESC {
            Flags: if change {
                D3D12_VIDEO_ENCODER_SEQUENCE_CONTROL_FLAG_RATE_CONTROL_CHANGE
            } else {
                D3D12_VIDEO_ENCODER_SEQUENCE_CONTROL_FLAG_NONE
            },
            RateControl: session.rate.desc(),
            PictureTargetResolution: resolution(self.geometry.target),
            SelectedLayoutMode: D3D12_VIDEO_ENCODER_FRAME_SUBREGION_LAYOUT_MODE_FULL_FRAME,
            CodecGopSequence: session.settings.gop(),
            ..Default::default()
        };
        let headers = if step.keyframe { session.headers.len() } else { 0 };
        let output = D3D12_VIDEO_ENCODER_ENCODEFRAME_OUTPUT_ARGUMENTS {
            Bitstream: D3D12_VIDEO_ENCODER_COMPRESSED_BITSTREAM {
                pBuffer: borrowed(&self.outputs.bitstream),
                FrameStartOffset: 0,
            },
            ReconstructedPicture: D3D12_VIDEO_ENCODER_RECONSTRUCTED_PICTURE {
                pReconstructedPicture: borrowed(reconstructed),
                ReconstructedPictureSubresource: subresource,
            },
            EncoderOutputMetadata: D3D12_VIDEO_ENCODER_ENCODE_OPERATION_METADATA_BUFFER {
                pBuffer: borrowed(&self.outputs.metadata),
                Offset: 0,
            },
        };
        control(
            session.settings.profile,
            step,
            self.idr,
            &self.pictures,
            |picture| {
                let input = D3D12_VIDEO_ENCODER_ENCODEFRAME_INPUT_ARGUMENTS {
                    SequenceControlDesc: sequence,
                    PictureControlDesc: *picture,
                    pInputFrame: borrowed(&self.input),
                    InputFrameSubresource: 0,
                    CurrentFrameBitstreamMetadataSize: u32::try_from(headers).unwrap_or(0),
                };
                unsafe {
                    self.queues.encode.EncodeFrame(
                        &session.encoder,
                        &session.heap,
                        &raw const input,
                        &raw const output,
                    );
                };
            },
        );
    }

    fn resolve_metadata(&self) {
        let settings = &self.session.settings;
        let input = D3D12_VIDEO_ENCODER_RESOLVE_METADATA_INPUT_ARGUMENTS {
            EncoderCodec: settings.codec(),
            EncoderProfile: settings.profile_desc(),
            EncoderInputFormat: settings.format(),
            EncodedPictureEffectiveResolution: resolution(self.geometry.target),
            HWLayoutMetadata: D3D12_VIDEO_ENCODER_ENCODE_OPERATION_METADATA_BUFFER {
                pBuffer: borrowed(&self.outputs.metadata),
                Offset: 0,
            },
        };
        let output = D3D12_VIDEO_ENCODER_RESOLVE_METADATA_OUTPUT_ARGUMENTS {
            ResolvedLayoutMetadata: D3D12_VIDEO_ENCODER_ENCODE_OPERATION_METADATA_BUFFER {
                pBuffer: borrowed(&self.outputs.resolved),
                Offset: 0,
            },
        };
        unsafe {
            self.queues
                .encode
                .ResolveEncoderOutputMetadata(&raw const input, &raw const output);
        };
    }

    fn collect(&self, step: &Step) -> Result<Vec<u8>, WindowsError> {
        let resolved = read(&self.outputs.resolved, RESOLVED_SIZE)?;
        let metadata = output::metadata(&resolved).ok_or(WindowsError::Bitstream)?;
        if metadata.error != 0 {
            return Err(WindowsError::Os {
                call: "ID3D12VideoEncodeCommandList2::EncodeFrame",
                code: i32::try_from(metadata.error).unwrap_or(i32::MAX),
            });
        }
        let length = usize::try_from(metadata.written.min(self.outputs.capacity))
            .map_err(|_| WindowsError::Bitstream)?;
        let bitstream = read(&self.outputs.bitstream, length)?;
        let headers: &[u8] = if step.keyframe { &self.session.headers } else { &[] };
        output::assemble(headers, &bitstream, &metadata.subregions).ok_or(WindowsError::Bitstream)
    }
}

impl VideoEncoder for D3d12Encoder {
    fn encode(&mut self, frame: &CapturedFrame, plan: FramePlan) -> Result<Vec<u8>, WindowsError> {
        self.queues.settle()?;
        let change = self.apply_rate()?;
        let step = self.dpb.step(plan);
        match self.encode_step(frame, &step, change) {
            Ok(bitstream) => {
                self.dpb.finish(&step);
                if change {
                    self.rate.applied();
                }
                if step.keyframe {
                    self.idr = self.idr.wrapping_add(1);
                }
                Ok(bitstream)
            }
            Err(error) => {
                self.dpb.clear();
                Err(error)
            }
        }
    }

    fn set_bitrate(&mut self, bps: u32) {
        self.rate.set_bitrate(bps);
    }

    fn set_fps(&mut self, fps: u32) {
        self.rate.set_fps(fps);
    }
}

fn cached<T: Clone>(
    cache: &mut HashMap<u64, T>,
    id: u64,
    open: impl FnOnce() -> Result<T, WindowsError>,
) -> Result<T, WindowsError> {
    if let Some(value) = cache.get(&id) {
        return Ok(value.clone());
    }
    let value = open()?;
    if cache.len() >= CACHE_LIMIT {
        cache.clear();
    }
    cache.insert(id, value.clone());
    Ok(value)
}
