use std::time::Duration;

use openremote_media::{Size, StreamParams};
use windows::Win32::{
    Graphics::{
        Direct3D12::{
            D3D12_RESOURCE_BARRIER, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_VIDEO_DECODE_READ,
            D3D12_RESOURCE_STATE_VIDEO_DECODE_WRITE, D3D12_RESOURCE_STATES, ID3D12CommandAllocator,
            ID3D12CommandQueue, ID3D12Device, ID3D12Fence, ID3D12Resource,
        },
        Dxgi::Common::{DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709, DXGI_FORMAT, DXGI_RATIONAL},
    },
    Media::MediaFoundation::{
        D3D12_VIDEO_DECODE_COMPRESSED_BITSTREAM, D3D12_VIDEO_DECODE_CONVERSION_ARGUMENTS,
        D3D12_VIDEO_DECODE_INPUT_STREAM_ARGUMENTS, D3D12_VIDEO_DECODE_OUTPUT_STREAM_ARGUMENTS,
        D3D12_VIDEO_DECODE_REFERENCE_FRAMES, D3D12_VIDEO_DECODER_DESC, ID3D12VideoDecodeCommandList,
        ID3D12VideoDecoder, ID3D12VideoDevice,
    },
};

use super::{
    arguments::{FrameArguments, frame_arguments},
    caps,
    d3d12::{self, borrowed},
    job::{Geometry, Job},
    profile::Profile,
    session::{Session, Setup, Target},
    stream::Stream,
};
use crate::{
    error::{OsContext, WindowsError},
    gpu::wait_for_fence,
};

const IN_FLIGHT: usize = 3;
const GPU_WAIT: Duration = Duration::from_secs(2);
const UPLOAD_GRANULE: u64 = 1 << 20;

#[derive(Debug, Clone)]
pub(crate) struct DecodedPicture {
    pub(crate) texture: ID3D12Resource,
    pub(crate) format: DXGI_FORMAT,
    pub(crate) size: Size,
    pub(crate) fence: ID3D12Fence,
    pub(crate) fence_value: u64,
}

#[derive(Debug)]
struct Submission {
    allocator: ID3D12CommandAllocator,
    upload: Option<(ID3D12Resource, u64)>,
    value: u64,
}

impl Submission {
    fn new(device: &ID3D12Device) -> Result<Self, WindowsError> {
        Ok(Self {
            allocator: d3d12::allocator(device)?,
            upload: None,
            value: 0,
        })
    }

    fn upload(&mut self, device: &ID3D12Device, bytes: &[u8]) -> Result<ID3D12Resource, WindowsError> {
        let needed = u64::try_from(bytes.len()).map_err(|_| WindowsError::Bitstream)?;
        let buffer = match self.upload.take() {
            Some((buffer, capacity)) if capacity >= needed => (buffer, capacity),
            _ => {
                let capacity = needed.max(1).next_multiple_of(UPLOAD_GRANULE);
                (d3d12::upload_buffer(device, capacity)?, capacity)
            }
        };
        d3d12::fill(&buffer.0, bytes)?;
        let resource = buffer.0.clone();
        self.upload = Some(buffer);
        Ok(resource)
    }
}

#[derive(Debug)]
pub(crate) struct VideoDecoder {
    device: ID3D12Device,
    video: ID3D12VideoDevice,
    profile: Profile,
    rate: DXGI_RATIONAL,
    decoder: ID3D12VideoDecoder,
    queue: ID3D12CommandQueue,
    list: ID3D12VideoDecodeCommandList,
    fence: ID3D12Fence,
    value: u64,
    submissions: Vec<Submission>,
    next: usize,
    stream: Stream,
    session: Option<Session>,
}

impl VideoDecoder {
    pub(crate) fn new(device: &ID3D12Device, params: &StreamParams) -> Result<Self, WindowsError> {
        let profile = Profile::for_stream(params.codec, params.chroma, params.bit_depth).ok_or(
            WindowsError::Unsupported("hardware decoding of this video format"),
        )?;
        let video = caps::video_device(device)?;
        let rate = DXGI_RATIONAL {
            Numerator: params.fps.max(1),
            Denominator: 1,
        };
        caps::support(
            &video,
            profile,
            profile.texture_size(params.pixel_size, false),
            rate,
        )?
        .ok_or(WindowsError::Unsupported(
            "hardware decoding of this video format",
        ))?;
        let decoder = create_decoder(&video, profile)?;
        let first = Submission::new(device)?;
        let list = d3d12::command_list(device, &first.allocator)?;
        let mut submissions = vec![first];
        for _ in 1..IN_FLIGHT {
            submissions.push(Submission::new(device)?);
        }
        Ok(Self {
            device: device.clone(),
            video,
            profile,
            rate,
            decoder,
            queue: d3d12::queue(device)?,
            list,
            fence: d3d12::fence(device)?,
            value: 0,
            submissions,
            next: 0,
            stream: Stream::new(profile),
            session: None,
        })
    }

    pub(crate) fn decode(&mut self, annexb: &[u8]) -> Result<Option<DecodedPicture>, WindowsError> {
        let Some(job) = self.stream.decode(annexb)? else {
            return Ok(None);
        };
        self.prepare(job.geometry)?;
        let session = self
            .session
            .as_mut()
            .ok_or(WindowsError::Unavailable("video decode resources"))?;
        let target = session.target(job.target)?;
        if let Some((fence, value)) = session.take_guard(target.guard) {
            unsafe { self.queue.Wait(&fence, value) }.os("ID3D12CommandQueue::Wait")?;
        }
        let index = self.next;
        self.next = (index + 1) % self.submissions.len();
        let submission = self
            .submissions
            .get_mut(index)
            .ok_or(WindowsError::Unavailable("a video decode command allocator"))?;
        wait_for_fence(&self.fence, submission.value, GPU_WAIT)?;
        let upload = submission.upload(&self.device, job.bitstream.bytes())?;
        let recording = Recording {
            list: &self.list,
            allocator: &submission.allocator,
            decoder: &self.decoder,
            session,
            target: &target,
            job: &job,
            upload: &upload,
        };
        recording.record()?;
        self.value += 1;
        d3d12::submit(&self.queue, &self.list, &self.fence, self.value)?;
        submission.value = self.value;
        session.hand_out(target.guard);
        Ok(Some(DecodedPicture {
            texture: target.output,
            format: caps::output_format(self.profile),
            size: job.geometry.visible,
            fence: self.fence.clone(),
            fence_value: self.value,
        }))
    }

    #[allow(clippy::unnecessary_wraps)]
    pub(crate) fn wait_for(&mut self, fence: &ID3D12Fence, value: u64) -> Result<(), WindowsError> {
        if let Some(session) = self.session.as_mut() {
            session.release(fence, value);
        }
        Ok(())
    }

    fn prepare(&mut self, geometry: Geometry) -> Result<(), WindowsError> {
        if self
            .session
            .as_ref()
            .is_some_and(|session| session.geometry() == geometry)
        {
            return Ok(());
        }
        wait_for_fence(&self.fence, self.value, GPU_WAIT)?;
        self.session = None;
        let setup = Setup {
            device: &self.device,
            video: &self.video,
            profile: self.profile,
            rate: self.rate,
        };
        self.session = Some(Session::new(setup, geometry)?);
        Ok(())
    }
}

impl Drop for VideoDecoder {
    fn drop(&mut self) {
        if let Err(error) = wait_for_fence(&self.fence, self.value, GPU_WAIT) {
            tracing::warn!(%error, "the video decoder went away while the GPU was still decoding");
        }
    }
}

fn create_decoder(video: &ID3D12VideoDevice, profile: Profile) -> Result<ID3D12VideoDecoder, WindowsError> {
    let desc = D3D12_VIDEO_DECODER_DESC {
        NodeMask: 0,
        Configuration: caps::configuration(profile),
    };
    unsafe { video.CreateVideoDecoder(&raw const desc) }.os("ID3D12VideoDevice::CreateVideoDecoder")
}

struct Recording<'a> {
    list: &'a ID3D12VideoDecodeCommandList,
    allocator: &'a ID3D12CommandAllocator,
    decoder: &'a ID3D12VideoDecoder,
    session: &'a Session,
    target: &'a Target,
    job: &'a Job,
    upload: &'a ID3D12Resource,
}

impl Recording<'_> {
    fn record(&self) -> Result<(), WindowsError> {
        let references = self.session.references(&self.job.references)?;
        let frames = frame_arguments(&self.job.arguments, self.job.bitstream.slices())?;
        unsafe { self.allocator.Reset() }.os("ID3D12CommandAllocator::Reset")?;
        unsafe { self.list.Reset(self.allocator) }.os("ID3D12VideoDecodeCommandList::Reset")?;
        self.barriers(&references, Direction::Into);
        self.decode_frame(&frames)?;
        self.barriers(&references, Direction::Back);
        unsafe { self.list.Close() }.os("ID3D12VideoDecodeCommandList::Close")
    }

    fn barriers(&self, references: &[ID3D12Resource], direction: Direction) {
        let written = [Some(&self.target.output), self.target.reference.as_ref()];
        let barriers: Vec<D3D12_RESOURCE_BARRIER> = written
            .into_iter()
            .flatten()
            .map(|texture| direction.transition(texture, D3D12_RESOURCE_STATE_VIDEO_DECODE_WRITE))
            .chain(
                references
                    .iter()
                    .map(|texture| direction.transition(texture, D3D12_RESOURCE_STATE_VIDEO_DECODE_READ)),
            )
            .collect();
        unsafe { self.list.ResourceBarrier(&barriers) };
    }

    fn decode_frame(&self, frames: &FrameArguments) -> Result<(), WindowsError> {
        let mut textures: Vec<Option<ID3D12Resource>> =
            self.session.slots().iter().cloned().map(Some).collect();
        let mut subresources = vec![0_u32; textures.len()];
        let input = D3D12_VIDEO_DECODE_INPUT_STREAM_ARGUMENTS {
            NumFrameArguments: frames.count,
            FrameArguments: frames.list,
            ReferenceFrames: D3D12_VIDEO_DECODE_REFERENCE_FRAMES {
                NumTexture2Ds: u32::try_from(textures.len()).map_err(|_| WindowsError::Bitstream)?,
                ppTexture2Ds: textures.as_mut_ptr(),
                pSubresources: subresources.as_mut_ptr(),
                ppHeaps: std::ptr::null_mut(),
            },
            CompressedBitstream: D3D12_VIDEO_DECODE_COMPRESSED_BITSTREAM {
                pBuffer: borrowed(self.upload),
                Offset: 0,
                Size: u64::try_from(self.job.bitstream.bytes().len()).map_err(|_| WindowsError::Bitstream)?,
            },
            pHeap: borrowed(self.session.heap()),
        };
        let output = D3D12_VIDEO_DECODE_OUTPUT_STREAM_ARGUMENTS {
            pOutputTexture2D: borrowed(&self.target.output),
            OutputSubresource: 0,
            ConversionArguments: conversion(self.target.reference.as_ref()),
        };
        unsafe {
            self.list
                .DecodeFrame(self.decoder, &raw const output, &raw const input);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Direction {
    Into,
    Back,
}

impl Direction {
    fn transition(self, texture: &ID3D12Resource, busy: D3D12_RESOURCE_STATES) -> D3D12_RESOURCE_BARRIER {
        match self {
            Self::Into => d3d12::transition(texture, D3D12_RESOURCE_STATE_COMMON, busy),
            Self::Back => d3d12::transition(texture, busy, D3D12_RESOURCE_STATE_COMMON),
        }
    }
}

fn conversion(reference: Option<&ID3D12Resource>) -> D3D12_VIDEO_DECODE_CONVERSION_ARGUMENTS {
    reference.map_or_else(D3D12_VIDEO_DECODE_CONVERSION_ARGUMENTS::default, |reference| {
        D3D12_VIDEO_DECODE_CONVERSION_ARGUMENTS {
            Enable: true.into(),
            pReferenceTexture2D: borrowed(reference),
            ReferenceSubresource: 0,
            OutputColorSpace: DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
            DecodeColorSpace: DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
        }
    })
}
