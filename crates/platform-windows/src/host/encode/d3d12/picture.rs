use std::ptr;

use openremote_media::Size;
use windows::Win32::{
    Graphics::{
        Direct3D12::{
            D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE, D3D12_RESOURCE_FLAG_NONE,
            D3D12_RESOURCE_FLAG_VIDEO_ENCODE_REFERENCE_ONLY, D3D12_RESOURCE_STATES, ID3D12Device,
            ID3D12Resource,
        },
        Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_NV12},
    },
    Media::MediaFoundation::{
        D3D12_VIDEO_ENCODE_REFERENCE_FRAMES, D3D12_VIDEO_ENCODER_FRAME_TYPE_H264_IDR_FRAME,
        D3D12_VIDEO_ENCODER_FRAME_TYPE_H264_P_FRAME, D3D12_VIDEO_ENCODER_FRAME_TYPE_HEVC_IDR_FRAME,
        D3D12_VIDEO_ENCODER_FRAME_TYPE_HEVC_P_FRAME, D3D12_VIDEO_ENCODER_PICTURE_CONTROL_CODEC_DATA,
        D3D12_VIDEO_ENCODER_PICTURE_CONTROL_CODEC_DATA_0,
        D3D12_VIDEO_ENCODER_PICTURE_CONTROL_CODEC_DATA_H264,
        D3D12_VIDEO_ENCODER_PICTURE_CONTROL_CODEC_DATA_HEVC,
        D3D12_VIDEO_ENCODER_PICTURE_CONTROL_CODEC_DATA_HEVC1, D3D12_VIDEO_ENCODER_PICTURE_CONTROL_DESC,
        D3D12_VIDEO_ENCODER_PICTURE_CONTROL_FLAG_USED_AS_REFERENCE_PICTURE,
        D3D12_VIDEO_ENCODER_REFERENCE_PICTURE_DESCRIPTOR_H264,
        D3D12_VIDEO_ENCODER_REFERENCE_PICTURE_DESCRIPTOR_HEVC,
    },
};

use super::{
    profile::Profile,
    references::{Step, h264_frame_num, h264_picture_order},
    resources::{Usage, WHOLE, texture},
    settings::data_size,
};
use crate::error::WindowsError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Layout {
    pub(crate) array: bool,
    pub(crate) reference_only: bool,
}

#[derive(Debug)]
pub(crate) struct Pictures {
    textures: Vec<ID3D12Resource>,
    array: bool,
    planes: u32,
    count: u32,
}

impl Pictures {
    pub(crate) fn new(
        device: &ID3D12Device,
        size: Size,
        format: DXGI_FORMAT,
        count: usize,
        layout: Layout,
    ) -> Result<Self, WindowsError> {
        let flags = if layout.reference_only {
            D3D12_RESOURCE_FLAG_VIDEO_ENCODE_REFERENCE_ONLY | D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE
        } else {
            D3D12_RESOURCE_FLAG_NONE
        };
        let layers =
            u16::try_from(count).map_err(|_| WindowsError::Unsupported("this many reference pictures"))?;
        let textures = if layout.array {
            vec![texture(device, size, format, layers, flags)?]
        } else {
            (0..count)
                .map(|_| texture(device, size, format, 1, flags))
                .collect::<Result<Vec<_>, _>>()?
        };
        Ok(Self {
            textures,
            array: layout.array,
            planes: if format == DXGI_FORMAT_NV12 { 2 } else { 1 },
            count: u32::from(layers),
        })
    }

    pub(crate) fn get(&self, index: usize) -> Option<(&ID3D12Resource, u32)> {
        if self.array {
            Some((self.textures.first()?, u32::try_from(index).ok()?))
        } else {
            Some((self.textures.get(index)?, 0))
        }
    }

    pub(crate) fn usages(&self, index: usize, state: D3D12_RESOURCE_STATES) -> Vec<Usage<'_>> {
        match self.get(index) {
            Some((resource, slice)) if self.array => (0..self.planes)
                .map(|plane| Usage {
                    resource,
                    subresource: slice + plane * self.count,
                    state,
                })
                .collect(),
            Some((resource, _)) => vec![Usage {
                resource,
                subresource: WHOLE,
                state,
            }],
            None => Vec::new(),
        }
    }
}

pub(crate) fn control<R>(
    profile: Profile,
    step: &Step,
    idr: u16,
    pictures: &Pictures,
    encode: impl FnOnce(&D3D12_VIDEO_ENCODER_PICTURE_CONTROL_DESC) -> R,
) -> R {
    let (mut textures, mut subresources): (Vec<Option<ID3D12Resource>>, Vec<u32>) = step
        .pictures
        .iter()
        .filter_map(|picture| pictures.get(picture.buffer))
        .map(|(resource, subresource)| (Some(resource.clone()), subresource))
        .unzip();
    let mut list0: Vec<u32> = step
        .reference
        .and_then(|index| u32::try_from(index).ok())
        .into_iter()
        .collect();
    let references = D3D12_VIDEO_ENCODE_REFERENCE_FRAMES {
        NumTexture2Ds: length(&textures),
        ppTexture2Ds: pointer(&mut textures),
        pSubresources: pointer(&mut subresources),
    };
    match profile {
        Profile::H264High => {
            let mut descriptors = h264_descriptors(step);
            let mut data = D3D12_VIDEO_ENCODER_PICTURE_CONTROL_CODEC_DATA_H264 {
                FrameType: if step.keyframe {
                    D3D12_VIDEO_ENCODER_FRAME_TYPE_H264_IDR_FRAME
                } else {
                    D3D12_VIDEO_ENCODER_FRAME_TYPE_H264_P_FRAME
                },
                idr_pic_id: u32::from(idr),
                PictureOrderCountNumber: h264_picture_order(step.order),
                FrameDecodingOrderNumber: h264_frame_num(step.order),
                List0ReferenceFramesCount: length(&list0),
                pList0ReferenceFrames: pointer(&mut list0),
                ReferenceFramesReconPictureDescriptorsCount: length(&descriptors),
                pReferenceFramesReconPictureDescriptors: pointer(&mut descriptors),
                ..Default::default()
            };
            let codec = D3D12_VIDEO_ENCODER_PICTURE_CONTROL_CODEC_DATA {
                DataSize: data_size::<D3D12_VIDEO_ENCODER_PICTURE_CONTROL_CODEC_DATA_H264>(),
                Anonymous: D3D12_VIDEO_ENCODER_PICTURE_CONTROL_CODEC_DATA_0 {
                    pH264PicData: &raw mut data,
                },
            };
            encode(&describe(codec, references))
        }
        Profile::HevcMain | Profile::HevcMain444 => {
            let mut descriptors = hevc_descriptors(step);
            let mut data = D3D12_VIDEO_ENCODER_PICTURE_CONTROL_CODEC_DATA_HEVC1 {
                FrameType: if step.keyframe {
                    D3D12_VIDEO_ENCODER_FRAME_TYPE_HEVC_IDR_FRAME
                } else {
                    D3D12_VIDEO_ENCODER_FRAME_TYPE_HEVC_P_FRAME
                },
                PictureOrderCountNumber: step.order,
                List0ReferenceFramesCount: length(&list0),
                pList0ReferenceFrames: pointer(&mut list0),
                ReferenceFramesReconPictureDescriptorsCount: length(&descriptors),
                pReferenceFramesReconPictureDescriptors: pointer(&mut descriptors),
                ..Default::default()
            };
            let size = if matches!(profile, Profile::HevcMain444) {
                data_size::<D3D12_VIDEO_ENCODER_PICTURE_CONTROL_CODEC_DATA_HEVC1>()
            } else {
                data_size::<D3D12_VIDEO_ENCODER_PICTURE_CONTROL_CODEC_DATA_HEVC>()
            };
            let codec = D3D12_VIDEO_ENCODER_PICTURE_CONTROL_CODEC_DATA {
                DataSize: size,
                Anonymous: D3D12_VIDEO_ENCODER_PICTURE_CONTROL_CODEC_DATA_0 {
                    pHEVCPicData1: &raw mut data,
                },
            };
            encode(&describe(codec, references))
        }
    }
}

fn describe(
    codec: D3D12_VIDEO_ENCODER_PICTURE_CONTROL_CODEC_DATA,
    references: D3D12_VIDEO_ENCODE_REFERENCE_FRAMES,
) -> D3D12_VIDEO_ENCODER_PICTURE_CONTROL_DESC {
    D3D12_VIDEO_ENCODER_PICTURE_CONTROL_DESC {
        IntraRefreshFrameIndex: 0,
        Flags: D3D12_VIDEO_ENCODER_PICTURE_CONTROL_FLAG_USED_AS_REFERENCE_PICTURE,
        PictureControlCodecData: codec,
        ReferenceFrames: references,
    }
}

fn hevc_descriptors(step: &Step) -> Vec<D3D12_VIDEO_ENCODER_REFERENCE_PICTURE_DESCRIPTOR_HEVC> {
    step.pictures
        .iter()
        .enumerate()
        .map(
            |(index, picture)| D3D12_VIDEO_ENCODER_REFERENCE_PICTURE_DESCRIPTOR_HEVC {
                ReconstructedPictureResourceIndex: u32::try_from(index).unwrap_or(u32::MAX),
                IsRefUsedByCurrentPic: (step.reference == Some(index)).into(),
                IsLongTermReference: picture.long_term.is_some().into(),
                PictureOrderCountNumber: picture.order,
                TemporalLayerIndex: 0,
            },
        )
        .collect()
}

fn h264_descriptors(step: &Step) -> Vec<D3D12_VIDEO_ENCODER_REFERENCE_PICTURE_DESCRIPTOR_H264> {
    step.pictures
        .iter()
        .enumerate()
        .map(
            |(index, picture)| D3D12_VIDEO_ENCODER_REFERENCE_PICTURE_DESCRIPTOR_H264 {
                ReconstructedPictureResourceIndex: u32::try_from(index).unwrap_or(u32::MAX),
                PictureOrderCountNumber: h264_picture_order(picture.order),
                FrameDecodingOrderNumber: h264_frame_num(picture.order),
                ..Default::default()
            },
        )
        .collect()
}

fn length<T>(items: &[T]) -> u32 {
    u32::try_from(items.len()).unwrap_or(u32::MAX)
}

fn pointer<T>(items: &mut [T]) -> *mut T {
    if items.is_empty() {
        ptr::null_mut()
    } else {
        items.as_mut_ptr()
    }
}
