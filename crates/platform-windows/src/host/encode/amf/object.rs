use std::{ffi::c_void, marker::PhantomData, ptr};

use openremote_media::Size;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device5, ID3D11Texture2D};
use windows_core::Interface as _;

use super::{
    abi::{
        self, BufferVtbl, CapsVtbl, ComponentVtbl, ContextVtbl, Factory, InterfaceVtbl, IoCapsVtbl, Object,
        SurfaceVtbl,
    },
    properties::Property,
};
use crate::{error::WindowsError, win::wide::wide};

pub(super) struct Owned<V> {
    raw: usize,
    marker: PhantomData<fn() -> V>,
}

pub(super) type Context = Owned<ContextVtbl>;
pub(super) type Component = Owned<ComponentVtbl>;
pub(super) type Surface = Owned<SurfaceVtbl>;
pub(super) type Data = Owned<InterfaceVtbl>;
type Buffer = Owned<BufferVtbl>;
pub(super) type Caps = Owned<CapsVtbl>;
type IoCaps = Owned<IoCapsVtbl>;

impl<V> Owned<V> {
    fn new(raw: *mut Object<V>, what: &'static str) -> Result<Self, WindowsError> {
        if raw.is_null() {
            return Err(WindowsError::Unavailable(what));
        }
        Ok(Self {
            raw: raw.expose_provenance(),
            marker: PhantomData,
        })
    }

    fn as_ptr(&self) -> *mut Object<V> {
        ptr::with_exposed_provenance_mut(self.raw)
    }

    fn vtbl(&self) -> &V {
        unsafe { &*(*self.as_ptr()).vtbl }
    }

    fn as_interface(&self) -> *mut abi::Interface {
        self.as_ptr().cast()
    }
}

impl<V> Drop for Owned<V> {
    fn drop(&mut self) {
        release(self.as_interface());
    }
}

fn release(object: *mut abi::Interface) {
    unsafe { ((*(*object).vtbl).release)(object) };
}

fn factory_vtbl(factory: *mut Factory) -> &'static abi::FactoryVtbl {
    unsafe { &*(*factory).vtbl }
}

impl Context {
    pub(super) fn create(factory: *mut Factory) -> Result<Self, WindowsError> {
        let mut context = ptr::null_mut();
        let result = unsafe { (factory_vtbl(factory).create_context)(factory, &raw mut context) };
        abi::check(result, "AMFFactory::CreateContext")?;
        Self::new(context, "an AMF context")
    }

    pub(super) fn init_dx11(&self, device: &ID3D11Device5) -> Result<(), WindowsError> {
        let result = unsafe { (self.vtbl().init_dx11)(self.as_ptr(), device.as_raw(), abi::DX11_0) };
        abi::check(result, "AMFContext::InitDX11")
    }

    pub(super) fn create_component(
        &self,
        factory: *mut Factory,
        id: &str,
    ) -> Result<Component, WindowsError> {
        let id = wide(id);
        let mut component = ptr::null_mut();
        let result = unsafe {
            (factory_vtbl(factory).create_component)(factory, self.as_ptr(), id.as_ptr(), &raw mut component)
        };
        abi::check(result, "AMFFactory::CreateComponent")?;
        Component::new(component, "an AMF encoder")
    }

    pub(super) fn wrap(&self, texture: &ID3D11Texture2D) -> Result<Surface, WindowsError> {
        let mut surface = ptr::null_mut();
        let result = unsafe {
            (self.vtbl().create_surface_from_dx11_native)(
                self.as_ptr(),
                texture.as_raw(),
                &raw mut surface,
                ptr::null_mut(),
            )
        };
        abi::check(result, "AMFContext::CreateSurfaceFromDX11Native")?;
        Surface::new(surface, "an AMF surface")
    }

    pub(super) fn terminate(&self) -> Result<(), WindowsError> {
        abi::check(
            unsafe { (self.vtbl().terminate)(self.as_ptr()) },
            "AMFContext::Terminate",
        )
    }
}

impl Component {
    pub(super) fn set(&self, property: &Property) -> Result<(), WindowsError> {
        let name = wide(property.name);
        let result = unsafe { (self.vtbl().set_property)(self.as_ptr(), name.as_ptr(), property.value) };
        abi::check(result, "AMFComponent::SetProperty")
    }

    pub(super) fn init(&self, format: i32, size: Size) -> Result<(), WindowsError> {
        let width = i32::try_from(size.w).map_err(|_| WindowsError::Unsupported("a frame this wide"))?;
        let height = i32::try_from(size.h).map_err(|_| WindowsError::Unsupported("a frame this tall"))?;
        let result = unsafe { (self.vtbl().init)(self.as_ptr(), format, width, height) };
        abi::check(result, "AMFComponent::Init")
    }

    pub(super) fn submit(&self, surface: &Surface) -> Result<(), WindowsError> {
        let result = unsafe { (self.vtbl().submit_input)(self.as_ptr(), surface.as_interface()) };
        abi::check(result, "AMFComponent::SubmitInput")
    }

    pub(super) fn query(&self) -> Result<Option<Data>, WindowsError> {
        let mut data = ptr::null_mut();
        let result = unsafe { (self.vtbl().query_output)(self.as_ptr(), &raw mut data) };
        if result == abi::REPEAT || (result == abi::OK && data.is_null()) {
            return Ok(None);
        }
        abi::check(result, "AMFComponent::QueryOutput")?;
        Data::new(data, "AMF output").map(Some)
    }

    pub(super) fn caps(&self) -> Result<Caps, WindowsError> {
        let mut caps = ptr::null_mut();
        abi::check(
            unsafe { (self.vtbl().get_caps)(self.as_ptr(), &raw mut caps) },
            "AMFComponent::GetCaps",
        )?;
        Caps::new(caps, "AMF encoder caps")
    }

    pub(super) fn flush(&self) -> Result<(), WindowsError> {
        abi::check(
            unsafe { (self.vtbl().flush)(self.as_ptr()) },
            "AMFComponent::Flush",
        )
    }

    pub(super) fn terminate(&self) -> Result<(), WindowsError> {
        abi::check(
            unsafe { (self.vtbl().terminate)(self.as_ptr()) },
            "AMFComponent::Terminate",
        )
    }
}

impl Surface {
    pub(super) fn set(&self, property: &Property) -> Result<(), WindowsError> {
        let name = wide(property.name);
        let result = unsafe { (self.vtbl().set_property)(self.as_ptr(), name.as_ptr(), property.value) };
        abi::check(result, "AMFSurface::SetProperty")
    }
}

impl Data {
    pub(super) fn bytes(&self) -> Result<Vec<u8>, WindowsError> {
        let buffer = self.buffer()?;
        let size = unsafe { (buffer.vtbl().get_size)(buffer.as_ptr()) };
        let native = unsafe { (buffer.vtbl().get_native)(buffer.as_ptr()) };
        if native.is_null() || size == 0 {
            return Err(WindowsError::Unavailable("AMF output bytes"));
        }
        Ok(copy(native, size))
    }

    fn buffer(&self) -> Result<Buffer, WindowsError> {
        let mut buffer: *mut c_void = ptr::null_mut();
        let result = unsafe {
            (self.vtbl().query_interface)(self.as_ptr(), ptr::from_ref(&abi::IID_BUFFER), &raw mut buffer)
        };
        abi::check(result, "AMFData::QueryInterface")?;
        Buffer::new(buffer.cast(), "an AMF buffer")
    }
}

fn copy(native: *mut c_void, size: usize) -> Vec<u8> {
    unsafe { std::slice::from_raw_parts(native.cast::<u8>(), size) }.to_vec()
}

impl Caps {
    pub(super) fn max_input(&self) -> Result<Size, WindowsError> {
        let input = self.input()?;
        let (mut min_width, mut max_width, mut min_height, mut max_height) = (0, 0, 0, 0);
        unsafe { (input.vtbl().get_width_range)(input.as_ptr(), &raw mut min_width, &raw mut max_width) };
        unsafe { (input.vtbl().get_height_range)(input.as_ptr(), &raw mut min_height, &raw mut max_height) };
        match (u32::try_from(max_width), u32::try_from(max_height)) {
            (Ok(width), Ok(height)) if width > 0 && height > 0 => Ok(Size::new(width, height)),
            _ => Err(WindowsError::Unavailable("the AMF encoder size range")),
        }
    }

    fn input(&self) -> Result<IoCaps, WindowsError> {
        let mut input = ptr::null_mut();
        abi::check(
            unsafe { (self.vtbl().get_input_caps)(self.as_ptr(), &raw mut input) },
            "AMFCaps::GetInputCaps",
        )?;
        IoCaps::new(input, "AMF input caps")
    }
}
