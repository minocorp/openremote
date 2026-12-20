#![allow(unsafe_code)]

use std::{
    ffi::{CStr, CString},
    os::raw::{c_char, c_int, c_uint, c_void},
    ptr,
};

use libloading::Library;

use crate::error::LinuxError;

const LIBCUDA: &str = "libcuda.so.1";
const MEMORY_HOST: c_uint = 1;
const MEMORY_DEVICE: c_uint = 2;
const MEMORY_ARRAY: c_uint = 3;
const EGL_FRAME_PITCH: c_uint = 1;
const REGISTER_FLAGS_NONE: c_uint = 0;
const PCI_BUS_ID_LENGTH: usize = 64;

type CuResult = c_int;
type CuDevice = c_int;
type CuContext = *mut c_void;
type CuArray = *mut c_void;
type CuResource = *mut c_void;

#[repr(C)]
struct Memcpy2d {
    src_x_in_bytes: usize,
    src_y: usize,
    src_memory_type: c_uint,
    src_host: *const c_void,
    src_device: u64,
    src_array: CuArray,
    src_pitch: usize,
    dst_x_in_bytes: usize,
    dst_y: usize,
    dst_memory_type: c_uint,
    dst_host: *mut c_void,
    dst_device: u64,
    dst_array: CuArray,
    dst_pitch: usize,
    width_in_bytes: usize,
    height: usize,
}

#[repr(C)]
union EglPlanes {
    arrays: [CuArray; 3],
    pitched: [*mut c_void; 3],
}

#[repr(C)]
struct EglFrame {
    planes: EglPlanes,
    width: c_uint,
    height: c_uint,
    depth: c_uint,
    pitch: c_uint,
    plane_count: c_uint,
    channels: c_uint,
    frame_type: c_uint,
    color_format: c_uint,
    array_format: c_uint,
}

struct Functions {
    init: unsafe extern "C" fn(c_uint) -> CuResult,
    device_by_pci: unsafe extern "C" fn(*mut CuDevice, *const c_char) -> CuResult,
    context_create: unsafe extern "C" fn(*mut CuContext, c_uint, CuDevice) -> CuResult,
    context_destroy: unsafe extern "C" fn(CuContext) -> CuResult,
    context_push: unsafe extern "C" fn(CuContext) -> CuResult,
    context_pop: unsafe extern "C" fn(*mut CuContext) -> CuResult,
    alloc_pitch: unsafe extern "C" fn(*mut u64, *mut usize, usize, usize, c_uint) -> CuResult,
    free: unsafe extern "C" fn(u64) -> CuResult,
    copy_2d: unsafe extern "C" fn(*const Memcpy2d) -> CuResult,
    egl_register: unsafe extern "C" fn(*mut CuResource, *mut c_void, c_uint) -> CuResult,
    egl_frame: unsafe extern "C" fn(*mut EglFrame, CuResource, c_uint, c_uint) -> CuResult,
    unregister: unsafe extern "C" fn(CuResource) -> CuResult,
    error_string: unsafe extern "C" fn(CuResult, *mut *const c_char) -> CuResult,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DeviceBuffer {
    pub(super) address: u64,
    pub(super) pitch: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Region {
    pub(super) x: usize,
    pub(super) y: usize,
    pub(super) width_bytes: usize,
    pub(super) height: usize,
}

pub(super) struct Cuda {
    functions: Functions,
    context: CuContext,
    _library: Library,
}

unsafe impl Send for Cuda {}

fn symbol<T: Copy>(library: &Library, name: &'static [u8]) -> Result<T, LinuxError> {
    let loaded = unsafe { library.get::<T>(name) }
        .map_err(|error| LinuxError::failed("loading the CUDA driver", error))?;
    Ok(*loaded)
}

fn load(library: &Library) -> Result<Functions, LinuxError> {
    Ok(Functions {
        init: symbol(library, b"cuInit\0")?,
        device_by_pci: symbol(library, b"cuDeviceGetByPCIBusId\0")?,
        context_create: symbol(library, b"cuCtxCreate_v2\0")?,
        context_destroy: symbol(library, b"cuCtxDestroy_v2\0")?,
        context_push: symbol(library, b"cuCtxPushCurrent_v2\0")?,
        context_pop: symbol(library, b"cuCtxPopCurrent_v2\0")?,
        alloc_pitch: symbol(library, b"cuMemAllocPitch_v2\0")?,
        free: symbol(library, b"cuMemFree_v2\0")?,
        copy_2d: symbol(library, b"cuMemcpy2D_v2\0")?,
        egl_register: symbol(library, b"cuGraphicsEGLRegisterImage\0")?,
        egl_frame: symbol(library, b"cuGraphicsResourceGetMappedEglFrame\0")?,
        unregister: symbol(library, b"cuGraphicsUnregisterResource\0")?,
        error_string: symbol(library, b"cuGetErrorString\0")?,
    })
}

impl Cuda {
    pub(super) fn open(pci_address: &str) -> Result<Self, LinuxError> {
        let library =
            unsafe { Library::new(LIBCUDA) }.map_err(|error| LinuxError::failed("loading libcuda", error))?;
        let functions = load(&library)?;
        let mut cuda = Self {
            functions,
            context: ptr::null_mut(),
            _library: library,
        };
        cuda.check("initialising CUDA", unsafe { (cuda.functions.init)(0) })?;
        let address = CString::new(pci_address)
            .map_err(|error| LinuxError::failed("reading the PCI address", error))?;
        debug_assert!(address.as_bytes().len() < PCI_BUS_ID_LENGTH);
        let mut device = 0;
        cuda.check("finding the CUDA device", unsafe {
            (cuda.functions.device_by_pci)(&raw mut device, address.as_ptr())
        })?;
        let mut context = ptr::null_mut();
        cuda.check("creating the CUDA context", unsafe {
            (cuda.functions.context_create)(&raw mut context, 0, device)
        })?;
        cuda.context = context;
        let mut popped = ptr::null_mut();
        cuda.check("releasing the CUDA context", unsafe {
            (cuda.functions.context_pop)(&raw mut popped)
        })?;
        Ok(cuda)
    }

    pub(super) fn context(&self) -> *mut c_void {
        self.context
    }

    fn check(&self, what: &'static str, status: CuResult) -> Result<(), LinuxError> {
        if status == 0 {
            return Ok(());
        }
        let mut text: *const c_char = ptr::null();
        let known = unsafe { (self.functions.error_string)(status, &raw mut text) } == 0 && !text.is_null();
        let reason = if known {
            unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned()
        } else {
            format!("error {status}")
        };
        Err(LinuxError::failed(what, reason))
    }

    fn current<R>(&self, work: impl FnOnce() -> Result<R, LinuxError>) -> Result<R, LinuxError> {
        self.check("selecting the CUDA context", unsafe {
            (self.functions.context_push)(self.context)
        })?;
        let result = work();
        let mut popped = ptr::null_mut();
        let released = self.check("releasing the CUDA context", unsafe {
            (self.functions.context_pop)(&raw mut popped)
        });
        let value = result?;
        released?;
        Ok(value)
    }

    pub(super) fn alloc(&self, width_bytes: usize, height: usize) -> Result<DeviceBuffer, LinuxError> {
        self.current(|| {
            let (mut address, mut pitch) = (0u64, 0usize);
            self.check("allocating GPU memory", unsafe {
                (self.functions.alloc_pitch)(&raw mut address, &raw mut pitch, width_bytes, height, 16)
            })?;
            Ok(DeviceBuffer { address, pitch })
        })
    }

    pub(super) fn release(&self, buffer: DeviceBuffer) {
        let _ = self.current(|| {
            self.check("freeing GPU memory", unsafe {
                (self.functions.free)(buffer.address)
            })
        });
    }

    pub(super) fn upload(
        &self,
        host: &[u8],
        host_pitch: usize,
        target: DeviceBuffer,
        width_bytes: usize,
        height: usize,
    ) -> Result<(), LinuxError> {
        let needed = host_pitch
            .saturating_mul(height.saturating_sub(1))
            .saturating_add(width_bytes);
        if host.len() < needed {
            return Err(LinuxError::failed(
                "uploading pixels",
                "the frame is shorter than its size says",
            ));
        }
        let copy = Memcpy2d {
            src_x_in_bytes: 0,
            src_y: 0,
            src_memory_type: MEMORY_HOST,
            src_host: host.as_ptr().cast(),
            src_device: 0,
            src_array: ptr::null_mut(),
            src_pitch: host_pitch,
            dst_x_in_bytes: 0,
            dst_y: 0,
            dst_memory_type: MEMORY_DEVICE,
            dst_host: ptr::null_mut(),
            dst_device: target.address,
            dst_array: ptr::null_mut(),
            dst_pitch: target.pitch,
            width_in_bytes: width_bytes,
            height,
        };
        self.current(|| {
            self.check("uploading pixels", unsafe {
                (self.functions.copy_2d)(&raw const copy)
            })
        })
    }

    pub(super) fn copy_image_to_device(
        &self,
        image: *mut c_void,
        region: Region,
        target: DeviceBuffer,
    ) -> Result<(), LinuxError> {
        self.copy_image(image, region, |copy| {
            copy.dst_memory_type = MEMORY_DEVICE;
            copy.dst_device = target.address;
            copy.dst_pitch = target.pitch;
        })
    }

    pub(super) fn copy_image_to_host(
        &self,
        image: *mut c_void,
        region: Region,
    ) -> Result<Vec<u8>, LinuxError> {
        let mut pixels = vec![0u8; region.width_bytes.saturating_mul(region.height)];
        let host = pixels.as_mut_ptr();
        self.copy_image(image, region, |copy| {
            copy.dst_memory_type = MEMORY_HOST;
            copy.dst_host = host.cast();
            copy.dst_pitch = region.width_bytes;
        })?;
        Ok(pixels)
    }

    fn copy_image(
        &self,
        image: *mut c_void,
        region: Region,
        set_target: impl FnOnce(&mut Memcpy2d),
    ) -> Result<(), LinuxError> {
        self.current(|| {
            let mut resource: CuResource = ptr::null_mut();
            self.check("registering the dmabuf with CUDA", unsafe {
                (self.functions.egl_register)(&raw mut resource, image, REGISTER_FLAGS_NONE)
            })?;
            let copied = self.copy_registered(resource, region, set_target);
            let unregistered = self.check("unregistering the dmabuf from CUDA", unsafe {
                (self.functions.unregister)(resource)
            });
            copied?;
            unregistered
        })
    }

    fn copy_registered(
        &self,
        resource: CuResource,
        region: Region,
        set_target: impl FnOnce(&mut Memcpy2d),
    ) -> Result<(), LinuxError> {
        let mut frame = EglFrame {
            planes: EglPlanes {
                arrays: [ptr::null_mut(); 3],
            },
            width: 0,
            height: 0,
            depth: 0,
            pitch: 0,
            plane_count: 0,
            channels: 0,
            frame_type: 0,
            color_format: 0,
            array_format: 0,
        };
        self.check("mapping the dmabuf in CUDA", unsafe {
            (self.functions.egl_frame)(&raw mut frame, resource, 0, 0)
        })?;
        let mut copy = Memcpy2d {
            src_x_in_bytes: region.x,
            src_y: region.y,
            src_memory_type: MEMORY_ARRAY,
            src_host: ptr::null(),
            src_device: 0,
            src_array: unsafe { frame.planes.arrays[0] },
            src_pitch: 0,
            dst_x_in_bytes: 0,
            dst_y: 0,
            dst_memory_type: MEMORY_HOST,
            dst_host: ptr::null_mut(),
            dst_device: 0,
            dst_array: ptr::null_mut(),
            dst_pitch: 0,
            width_in_bytes: region.width_bytes,
            height: region.height,
        };
        if frame.frame_type == EGL_FRAME_PITCH {
            copy.src_memory_type = MEMORY_DEVICE;
            copy.src_array = ptr::null_mut();
            copy.src_device = unsafe { frame.planes.pitched[0] } as u64;
            copy.src_pitch = frame.pitch as usize;
            copy.src_x_in_bytes = 0;
            copy.src_y = 0;
            copy.src_device += (region.y * copy.src_pitch + region.x) as u64;
        }
        set_target(&mut copy);
        self.check("copying the dmabuf", unsafe {
            (self.functions.copy_2d)(&raw const copy)
        })
    }
}

impl Drop for Cuda {
    fn drop(&mut self) {
        if !self.context.is_null() {
            unsafe { (self.functions.context_destroy)(self.context) };
        }
    }
}
