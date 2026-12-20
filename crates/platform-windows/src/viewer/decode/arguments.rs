use std::ffi::c_void;

use windows::Win32::Media::MediaFoundation::{
    D3D12_VIDEO_DECODE_ARGUMENT_TYPE, D3D12_VIDEO_DECODE_ARGUMENT_TYPE_INVERSE_QUANTIZATION_MATRIX,
    D3D12_VIDEO_DECODE_ARGUMENT_TYPE_PICTURE_PARAMETERS, D3D12_VIDEO_DECODE_ARGUMENT_TYPE_SLICE_CONTROL,
    D3D12_VIDEO_DECODE_FRAME_ARGUMENT,
};

use super::{dxva::SliceShort, job::Arguments};
use crate::error::WindowsError;

const MAX_ARGUMENTS: usize = 10;

#[derive(Debug, Clone, Copy)]
pub(crate) struct FrameArguments {
    pub(crate) count: u32,
    pub(crate) list: [D3D12_VIDEO_DECODE_FRAME_ARGUMENT; MAX_ARGUMENTS],
}

pub(crate) fn frame_arguments(
    arguments: &Arguments,
    slices: &[SliceShort],
) -> Result<FrameArguments, WindowsError> {
    let mut list = vec![];
    match arguments {
        Arguments::Hevc { picture, matrix } => {
            list.push(argument(
                D3D12_VIDEO_DECODE_ARGUMENT_TYPE_PICTURE_PARAMETERS,
                picture,
            )?);
            if let Some(matrix) = matrix {
                list.push(argument(
                    D3D12_VIDEO_DECODE_ARGUMENT_TYPE_INVERSE_QUANTIZATION_MATRIX,
                    matrix,
                )?);
            }
        }
        Arguments::HevcRangeExtension { picture, matrix } => {
            list.push(argument(
                D3D12_VIDEO_DECODE_ARGUMENT_TYPE_PICTURE_PARAMETERS,
                picture,
            )?);
            if let Some(matrix) = matrix {
                list.push(argument(
                    D3D12_VIDEO_DECODE_ARGUMENT_TYPE_INVERSE_QUANTIZATION_MATRIX,
                    matrix,
                )?);
            }
        }
        Arguments::H264 { picture, matrix } => {
            list.push(argument(
                D3D12_VIDEO_DECODE_ARGUMENT_TYPE_PICTURE_PARAMETERS,
                picture,
            )?);
            list.push(argument(
                D3D12_VIDEO_DECODE_ARGUMENT_TYPE_INVERSE_QUANTIZATION_MATRIX,
                matrix,
            )?);
        }
    }
    list.push(argument(D3D12_VIDEO_DECODE_ARGUMENT_TYPE_SLICE_CONTROL, slices)?);
    let mut arguments = FrameArguments {
        count: u32::try_from(list.len()).map_err(|_| WindowsError::Bitstream)?,
        list: [D3D12_VIDEO_DECODE_FRAME_ARGUMENT::default(); MAX_ARGUMENTS],
    };
    for (slot, entry) in arguments.list.iter_mut().zip(list) {
        *slot = entry;
    }
    Ok(arguments)
}

fn argument<T: ?Sized>(
    kind: D3D12_VIDEO_DECODE_ARGUMENT_TYPE,
    value: &T,
) -> Result<D3D12_VIDEO_DECODE_FRAME_ARGUMENT, WindowsError> {
    Ok(D3D12_VIDEO_DECODE_FRAME_ARGUMENT {
        Type: kind,
        Size: u32::try_from(size_of_val(value)).map_err(|_| WindowsError::Bitstream)?,
        pData: std::ptr::from_ref(value).cast::<c_void>().cast_mut(),
    })
}
