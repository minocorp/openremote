#![allow(unsafe_code)]

use std::{ffi::CStr, os::raw::c_void, ptr, slice};

use openremote_media::Size;

use super::{format, sys};
use crate::{encode::convert::index, error::LinuxError};

const LIBNVENC: &str = "libnvidia-encode.so.1";
const SEQUENCE_BUFFER_BYTES: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Handle(*mut c_void);

unsafe impl Send for Handle {}

pub(super) struct StoredConfig(pub(super) Box<sys::NV_ENC_CONFIG>);

unsafe impl Send for StoredConfig {}

pub(super) struct Session {
    api: sys::NvencApi,
    functions: sys::NV_ENCODE_API_FUNCTION_LIST,
    encoder: Handle,
}

unsafe impl Send for Session {}

pub(super) fn h264_of(config: &sys::NV_ENC_CONFIG) -> sys::NV_ENC_CONFIG_H264 {
    unsafe { config.encodeCodecConfig.h264Config }
}

pub(super) fn hevc_of(config: &sys::NV_ENC_CONFIG) -> sys::NV_ENC_CONFIG_HEVC {
    unsafe { config.encodeCodecConfig.hevcConfig }
}

fn function<T: Copy>(entry: Option<T>) -> Result<T, LinuxError> {
    entry.ok_or(LinuxError::Unavailable("this NVENC driver function"))
}

impl Session {
    pub(super) fn open(cuda_context: *mut c_void) -> Result<Self, LinuxError> {
        let api = unsafe { sys::NvencApi::new(LIBNVENC) }
            .map_err(|error| LinuxError::failed("loading libnvidia-encode", error))?;
        let mut supported = 0;
        let status = unsafe { api.NvEncodeAPIGetMaxSupportedVersion(&raw mut supported) };
        if status != 0 || !format::driver_supports_header(supported) {
            return Err(LinuxError::Unavailable("this NVIDIA driver version"));
        }
        let mut functions = sys::NV_ENCODE_API_FUNCTION_LIST {
            version: format::FUNCTION_LIST_VERSION,
            ..Default::default()
        };
        let status = unsafe { api.NvEncodeAPICreateInstance(&raw mut functions) };
        if status != 0 {
            return Err(LinuxError::failed("loading NVENC", format!("status {status}")));
        }
        let mut params = sys::NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS {
            version: format::OPEN_SESSION_VERSION,
            deviceType: sys::_NV_ENC_DEVICE_TYPE_NV_ENC_DEVICE_TYPE_CUDA,
            device: cuda_context,
            apiVersion: format::API_VERSION,
            ..Default::default()
        };
        let open = function(functions.nvEncOpenEncodeSessionEx)?;
        let mut encoder = ptr::null_mut();
        let status = unsafe { open(&raw mut params, &raw mut encoder) };
        let session = Self {
            api,
            functions,
            encoder: Handle(encoder),
        };
        if encoder.is_null() {
            return Err(LinuxError::failed(
                "opening an NVENC session",
                format!("status {status}"),
            ));
        }
        session.check("opening an NVENC session", status)?;
        Ok(session)
    }

    fn check(&self, what: &'static str, status: sys::NVENCSTATUS) -> Result<(), LinuxError> {
        if status == 0 {
            return Ok(());
        }
        let detail = self
            .functions
            .nvEncGetLastErrorString
            .map(|last| unsafe { last(self.encoder.0) })
            .filter(|text| !text.is_null())
            .map_or_else(String::new, |text| {
                unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned()
            });
        Err(LinuxError::failed(what, format!("status {status} {detail}")))
    }

    pub(super) fn preset_config(
        &self,
        codec: sys::GUID,
        preset: sys::GUID,
    ) -> Result<sys::NV_ENC_CONFIG, LinuxError> {
        let mut preset_config = sys::NV_ENC_PRESET_CONFIG {
            version: format::PRESET_CONFIG_VERSION,
            presetCfg: sys::NV_ENC_CONFIG {
                version: format::CONFIG_VERSION,
                ..Default::default()
            },
            ..Default::default()
        };
        let get = function(self.functions.nvEncGetEncodePresetConfigEx)?;
        let status = unsafe {
            get(
                self.encoder.0,
                codec,
                preset,
                sys::NV_ENC_TUNING_INFO_NV_ENC_TUNING_INFO_ULTRA_LOW_LATENCY,
                &raw mut preset_config,
            )
        };
        self.check("reading the NVENC preset", status)?;
        Ok(preset_config.presetCfg)
    }

    pub(super) fn initialize(
        &self,
        mut params: sys::NV_ENC_INITIALIZE_PARAMS,
        config: &mut sys::NV_ENC_CONFIG,
    ) -> Result<(), LinuxError> {
        params.encodeConfig = config;
        let initialize = function(self.functions.nvEncInitializeEncoder)?;
        let status = unsafe { initialize(self.encoder.0, &raw mut params) };
        self.check("initialising the NVENC encoder", status)
    }

    pub(super) fn reconfigure(
        &self,
        mut params: sys::NV_ENC_INITIALIZE_PARAMS,
        config: &mut sys::NV_ENC_CONFIG,
    ) -> Result<(), LinuxError> {
        params.encodeConfig = config;
        let mut reconfigure = sys::NV_ENC_RECONFIGURE_PARAMS {
            version: format::RECONFIGURE_VERSION,
            reInitEncodeParams: params,
            ..Default::default()
        };
        let apply = function(self.functions.nvEncReconfigureEncoder)?;
        let status = unsafe { apply(self.encoder.0, &raw mut reconfigure) };
        self.check("changing the NVENC rates", status)
    }

    pub(super) fn sequence_params(&self) -> Result<Vec<u8>, LinuxError> {
        let mut buffer = vec![0u8; SEQUENCE_BUFFER_BYTES];
        let mut written = 0u32;
        let mut payload = sys::NV_ENC_SEQUENCE_PARAM_PAYLOAD {
            version: format::SEQUENCE_PARAMS_VERSION,
            inBufferSize: u32::try_from(buffer.len()).unwrap_or(u32::MAX),
            spsppsBuffer: buffer.as_mut_ptr().cast(),
            outSPSPPSPayloadSize: &raw mut written,
            ..Default::default()
        };
        let get = function(self.functions.nvEncGetSequenceParams)?;
        let status = unsafe { get(self.encoder.0, &raw mut payload) };
        self.check("reading the sequence parameters", status)?;
        buffer.truncate(index(written).min(SEQUENCE_BUFFER_BYTES));
        Ok(buffer)
    }

    pub(super) fn create_bitstream(&self) -> Result<Handle, LinuxError> {
        let mut params = sys::NV_ENC_CREATE_BITSTREAM_BUFFER {
            version: format::CREATE_BITSTREAM_VERSION,
            ..Default::default()
        };
        let create = function(self.functions.nvEncCreateBitstreamBuffer)?;
        let status = unsafe { create(self.encoder.0, &raw mut params) };
        self.check("creating the output buffer", status)?;
        Ok(Handle(params.bitstreamBuffer))
    }

    pub(super) fn destroy_bitstream(&self, buffer: Handle) {
        if let Some(destroy) = self.functions.nvEncDestroyBitstreamBuffer {
            unsafe { destroy(self.encoder.0, buffer.0) };
        }
    }

    pub(super) fn register(
        &self,
        address: u64,
        size: Size,
        pitch: usize,
        buffer_format: sys::NV_ENC_BUFFER_FORMAT,
    ) -> Result<Handle, LinuxError> {
        let mut params = sys::NV_ENC_REGISTER_RESOURCE {
            version: format::REGISTER_RESOURCE_VERSION,
            resourceType: sys::_NV_ENC_INPUT_RESOURCE_TYPE_NV_ENC_INPUT_RESOURCE_TYPE_CUDADEVICEPTR,
            width: size.w,
            height: size.h,
            pitch: u32::try_from(pitch).unwrap_or(u32::MAX),
            resourceToRegister: usize::try_from(address).unwrap_or(0) as *mut c_void,
            bufferFormat: buffer_format,
            bufferUsage: sys::_NV_ENC_BUFFER_USAGE_NV_ENC_INPUT_IMAGE,
            ..Default::default()
        };
        let register = function(self.functions.nvEncRegisterResource)?;
        let status = unsafe { register(self.encoder.0, &raw mut params) };
        self.check("registering the input buffer", status)?;
        Ok(Handle(params.registeredResource))
    }

    pub(super) fn unregister(&self, resource: Handle) {
        if let Some(unregister) = self.functions.nvEncUnregisterResource {
            unsafe { unregister(self.encoder.0, resource.0) };
        }
    }

    pub(super) fn map(&self, resource: Handle) -> Result<Handle, LinuxError> {
        let mut params = sys::NV_ENC_MAP_INPUT_RESOURCE {
            version: format::MAP_INPUT_VERSION,
            registeredResource: resource.0,
            ..Default::default()
        };
        let map = function(self.functions.nvEncMapInputResource)?;
        let status = unsafe { map(self.encoder.0, &raw mut params) };
        self.check("mapping the input buffer", status)?;
        Ok(Handle(params.mappedResource))
    }

    pub(super) fn unmap(&self, mapped: Handle) {
        if let Some(unmap) = self.functions.nvEncUnmapInputResource {
            unsafe { unmap(self.encoder.0, mapped.0) };
        }
    }

    pub(super) fn encode(&self, picture: &Picture) -> Result<(), LinuxError> {
        let mut params = sys::NV_ENC_PIC_PARAMS {
            version: format::PIC_PARAMS_VERSION,
            inputWidth: picture.size.w,
            inputHeight: picture.size.h,
            inputPitch: u32::try_from(picture.pitch).unwrap_or(u32::MAX),
            encodePicFlags: picture.flags,
            frameIdx: picture.index,
            inputTimeStamp: u64::from(picture.index),
            inputBuffer: picture.input.0,
            outputBitstream: picture.output.0,
            bufferFmt: picture.buffer_format,
            pictureStruct: sys::_NV_ENC_PIC_STRUCT_NV_ENC_PIC_STRUCT_FRAME,
            ..Default::default()
        };
        let encode = function(self.functions.nvEncEncodePicture)?;
        let status = unsafe { encode(self.encoder.0, &raw mut params) };
        self.check("encoding a frame", status)
    }

    pub(super) fn read_bitstream(&self, output: Handle) -> Result<(Vec<u8>, u32), LinuxError> {
        let mut lock = sys::NV_ENC_LOCK_BITSTREAM {
            version: format::LOCK_BITSTREAM_VERSION,
            outputBitstream: output.0,
            ..Default::default()
        };
        let lock_bitstream = function(self.functions.nvEncLockBitstream)?;
        let unlock_bitstream = function(self.functions.nvEncUnlockBitstream)?;
        let status = unsafe { lock_bitstream(self.encoder.0, &raw mut lock) };
        self.check("reading the encoded frame", status)?;
        let bytes = if lock.bitstreamBufferPtr.is_null() {
            Vec::new()
        } else {
            unsafe {
                slice::from_raw_parts(
                    lock.bitstreamBufferPtr.cast::<u8>().cast_const(),
                    index(lock.bitstreamSizeInBytes),
                )
            }
            .to_vec()
        };
        let status = unsafe { unlock_bitstream(self.encoder.0, output.0) };
        self.check("releasing the encoded frame", status)?;
        Ok((bytes, lock.pictureType))
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Picture {
    pub(super) size: Size,
    pub(super) pitch: usize,
    pub(super) flags: u32,
    pub(super) index: u32,
    pub(super) input: Handle,
    pub(super) output: Handle,
    pub(super) buffer_format: sys::NV_ENC_BUFFER_FORMAT,
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(destroy) = self.functions.nvEncDestroyEncoder {
            unsafe { destroy(self.encoder.0) };
        }
        let _ = &self.api;
    }
}
