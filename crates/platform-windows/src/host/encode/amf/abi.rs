use std::ffi::c_void;

use crate::error::WindowsError;

pub(crate) type AmfResult = i32;
type Slot = usize;

pub(crate) const OK: AmfResult = 0;
pub(crate) const REPEAT: AmfResult = 24;
#[cfg(windows)]
pub(crate) const SURFACE_BGRA: i32 = 3;
#[cfg(windows)]
pub(crate) const DX11_0: i32 = 110;
pub(crate) const HEADER_VERSION: u64 = full_version(1, 5, 3, 0);
#[cfg(windows)]
pub(crate) const IID_BUFFER: Guid = Guid {
    data1: 0xb04b_7248,
    data2: 0xb6f0,
    data3: 0x4321,
    data4: [0xb6, 0x91, 0xba, 0xa4, 0x74, 0x0f, 0x9f, 0xcb],
};

const VARIANT_BOOL: i32 = 1;
const VARIANT_INT64: i32 = 2;
const VARIANT_RATE: i32 = 7;

pub(crate) const fn full_version(major: u64, minor: u64, release: u64, build: u64) -> u64 {
    (major << 48) | (minor << 32) | (release << 16) | build
}

pub(crate) fn requested_version(runtime: u64) -> u64 {
    runtime.min(HEADER_VERSION)
}

pub(crate) fn check(result: AmfResult, call: &'static str) -> Result<(), WindowsError> {
    if result == OK {
        Ok(())
    } else {
        Err(WindowsError::Os { call, code: result })
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Variant {
    kind: i32,
    payload: [u64; 2],
}

impl Variant {
    pub(crate) fn boolean(value: bool) -> Self {
        Self::new(
            VARIANT_BOOL,
            u64::from_ne_bytes([u8::from(value), 0, 0, 0, 0, 0, 0, 0]),
        )
    }

    pub(crate) fn int(value: i64) -> Self {
        Self::new(VARIANT_INT64, value.cast_unsigned())
    }

    pub(crate) fn rate(numerator: u32, denominator: u32) -> Self {
        Self::new(
            VARIANT_RATE,
            pair(numerator.to_ne_bytes(), denominator.to_ne_bytes()),
        )
    }

    const fn new(kind: i32, first: u64) -> Self {
        Self {
            kind,
            payload: [first, 0],
        }
    }
}

fn pair(first: [u8; 4], second: [u8; 4]) -> u64 {
    let mut bytes = [0; 8];
    bytes[..4].copy_from_slice(&first);
    bytes[4..].copy_from_slice(&second);
    u64::from_ne_bytes(bytes)
}

#[repr(C)]
#[derive(Debug)]
pub(crate) struct Object<V> {
    pub(crate) vtbl: *const V,
}

pub(crate) type Interface = Object<InterfaceVtbl>;
pub(crate) type Data = Interface;
pub(crate) type Factory = Object<FactoryVtbl>;
pub(crate) type Context = Object<ContextVtbl>;
pub(crate) type Component = Object<ComponentVtbl>;
pub(crate) type Surface = Object<SurfaceVtbl>;
pub(crate) type Buffer = Object<BufferVtbl>;
pub(crate) type Caps = Object<CapsVtbl>;
pub(crate) type IoCaps = Object<IoCapsVtbl>;

#[cfg(windows)]
pub(crate) type QueryVersionFn = unsafe extern "C" fn(*mut u64) -> AmfResult;
#[cfg(windows)]
pub(crate) type InitFn = unsafe extern "C" fn(u64, *mut *mut Factory) -> AmfResult;

#[repr(C)]
#[derive(Debug)]
pub(crate) struct InterfaceVtbl {
    _acquire: Slot,
    pub(crate) release: unsafe extern "system" fn(*mut Interface) -> i32,
    pub(crate) query_interface:
        unsafe extern "system" fn(*mut Interface, *const Guid, *mut *mut c_void) -> AmfResult,
}

#[repr(C)]
#[derive(Debug)]
pub(crate) struct FactoryVtbl {
    pub(crate) create_context: unsafe extern "system" fn(*mut Factory, *mut *mut Context) -> AmfResult,
    pub(crate) create_component:
        unsafe extern "system" fn(*mut Factory, *mut Context, *const u16, *mut *mut Component) -> AmfResult,
}

#[repr(C)]
#[derive(Debug)]
pub(crate) struct ContextVtbl {
    _storage: [Slot; 13],
    pub(crate) terminate: unsafe extern "system" fn(*mut Context) -> AmfResult,
    _dx9: [Slot; 4],
    pub(crate) init_dx11: unsafe extern "system" fn(*mut Context, *mut c_void, i32) -> AmfResult,
    _between: [Slot; 30],
    pub(crate) create_surface_from_dx11_native:
        unsafe extern "system" fn(*mut Context, *mut c_void, *mut *mut Surface, *mut c_void) -> AmfResult,
}

#[repr(C)]
#[derive(Debug)]
pub(crate) struct ComponentVtbl {
    _interface: [Slot; 3],
    pub(crate) set_property: unsafe extern "system" fn(*mut Component, *const u16, Variant) -> AmfResult,
    _storage: [Slot; 13],
    pub(crate) init: unsafe extern "system" fn(*mut Component, i32, i32, i32) -> AmfResult,
    _reinit: Slot,
    pub(crate) terminate: unsafe extern "system" fn(*mut Component) -> AmfResult,
    _drain: Slot,
    pub(crate) flush: unsafe extern "system" fn(*mut Component) -> AmfResult,
    pub(crate) submit_input: unsafe extern "system" fn(*mut Component, *mut Data) -> AmfResult,
    pub(crate) query_output: unsafe extern "system" fn(*mut Component, *mut *mut Data) -> AmfResult,
    _context_and_allocator: [Slot; 2],
    pub(crate) get_caps: unsafe extern "system" fn(*mut Component, *mut *mut Caps) -> AmfResult,
}

#[repr(C)]
#[derive(Debug)]
pub(crate) struct SurfaceVtbl {
    _interface: [Slot; 3],
    pub(crate) set_property: unsafe extern "system" fn(*mut Surface, *const u16, Variant) -> AmfResult,
}

#[repr(C)]
#[derive(Debug)]
pub(crate) struct BufferVtbl {
    _data: [Slot; 24],
    pub(crate) get_size: unsafe extern "system" fn(*mut Buffer) -> usize,
    pub(crate) get_native: unsafe extern "system" fn(*mut Buffer) -> *mut c_void,
}

#[repr(C)]
#[derive(Debug)]
pub(crate) struct CapsVtbl {
    _storage: [Slot; 14],
    pub(crate) get_input_caps: unsafe extern "system" fn(*mut Caps, *mut *mut IoCaps) -> AmfResult,
}

#[repr(C)]
#[derive(Debug)]
pub(crate) struct IoCapsVtbl {
    _interface: [Slot; 3],
    pub(crate) get_width_range: unsafe extern "system" fn(*mut IoCaps, *mut i32, *mut i32),
    pub(crate) get_height_range: unsafe extern "system" fn(*mut IoCaps, *mut i32, *mut i32),
}

#[cfg(test)]
mod tests {
    use std::mem::{align_of, offset_of, size_of};

    use super::*;

    const SLOT: usize = size_of::<usize>();

    #[test]
    fn methods_sit_in_the_vtable_slots_of_the_amf_1_5_3_c_headers() {
        let cases = [
            ("AMFInterface::Release", offset_of!(InterfaceVtbl, release), 1),
            (
                "AMFInterface::QueryInterface",
                offset_of!(InterfaceVtbl, query_interface),
                2,
            ),
            (
                "AMFFactory::CreateContext",
                offset_of!(FactoryVtbl, create_context),
                0,
            ),
            (
                "AMFFactory::CreateComponent",
                offset_of!(FactoryVtbl, create_component),
                1,
            ),
            ("AMFContext::Terminate", offset_of!(ContextVtbl, terminate), 13),
            ("AMFContext::InitDX11", offset_of!(ContextVtbl, init_dx11), 18),
            (
                "AMFContext::CreateSurfaceFromDX11Native",
                offset_of!(ContextVtbl, create_surface_from_dx11_native),
                49,
            ),
            (
                "AMFComponent::SetProperty",
                offset_of!(ComponentVtbl, set_property),
                3,
            ),
            ("AMFComponent::Init", offset_of!(ComponentVtbl, init), 17),
            (
                "AMFComponent::Terminate",
                offset_of!(ComponentVtbl, terminate),
                19,
            ),
            ("AMFComponent::Flush", offset_of!(ComponentVtbl, flush), 21),
            (
                "AMFComponent::SubmitInput",
                offset_of!(ComponentVtbl, submit_input),
                22,
            ),
            (
                "AMFComponent::QueryOutput",
                offset_of!(ComponentVtbl, query_output),
                23,
            ),
            ("AMFComponent::GetCaps", offset_of!(ComponentVtbl, get_caps), 26),
            (
                "AMFSurface::SetProperty",
                offset_of!(SurfaceVtbl, set_property),
                3,
            ),
            ("AMFBuffer::GetSize", offset_of!(BufferVtbl, get_size), 24),
            ("AMFBuffer::GetNative", offset_of!(BufferVtbl, get_native), 25),
            ("AMFCaps::GetInputCaps", offset_of!(CapsVtbl, get_input_caps), 14),
            (
                "AMFIOCaps::GetWidthRange",
                offset_of!(IoCapsVtbl, get_width_range),
                3,
            ),
            (
                "AMFIOCaps::GetHeightRange",
                offset_of!(IoCapsVtbl, get_height_range),
                4,
            ),
        ];
        for (method, offset, slot) in cases {
            assert_eq!(offset, slot * SLOT, "{method}");
        }
    }

    #[test]
    fn every_vtable_ends_right_after_its_last_bound_method() {
        let cases = [
            ("AMFInterface", size_of::<InterfaceVtbl>(), 3),
            ("AMFFactory", size_of::<FactoryVtbl>(), 2),
            ("AMFContext", size_of::<ContextVtbl>(), 50),
            ("AMFComponent", size_of::<ComponentVtbl>(), 27),
            ("AMFSurface", size_of::<SurfaceVtbl>(), 4),
            ("AMFBuffer", size_of::<BufferVtbl>(), 26),
            ("AMFCaps", size_of::<CapsVtbl>(), 15),
            ("AMFIOCaps", size_of::<IoCapsVtbl>(), 5),
        ];
        for (interface, size, slots) in cases {
            assert_eq!(size, slots * SLOT, "{interface}");
        }
    }

    #[test]
    fn a_variant_is_a_tag_followed_by_a_sixteen_byte_union_like_amf_variant_struct() {
        assert_eq!(size_of::<Variant>(), 24);
        assert_eq!(align_of::<Variant>(), 8);
        assert_eq!(offset_of!(Variant, payload), 8);
    }

    #[test]
    fn a_guid_is_sixteen_bytes_like_amf_guid() {
        assert_eq!(size_of::<Guid>(), 16);
        assert_eq!(offset_of!(Guid, data4), 8);
    }

    #[test]
    fn variants_store_their_value_where_the_c_union_member_lives() {
        let cases = [
            (Variant::boolean(true), VARIANT_BOOL, vec![1, 0, 0, 0, 0, 0, 0, 0]),
            (Variant::int(-2), VARIANT_INT64, (-2_i64).to_ne_bytes().to_vec()),
            (
                Variant::rate(60, 1),
                VARIANT_RATE,
                [60_u32.to_ne_bytes(), 1_u32.to_ne_bytes()].concat(),
            ),
        ];
        for (variant, kind, bytes) in cases {
            assert_eq!(variant.kind, kind, "{variant:?}");
            assert_eq!(variant.payload[0].to_ne_bytes().to_vec(), bytes, "{variant:?}");
            assert_eq!(variant.payload[1], 0, "{variant:?}");
        }
    }

    #[test]
    fn the_full_version_packs_like_amf_make_full_version() {
        assert_eq!(full_version(1, 5, 3, 0), 0x0001_0005_0003_0000);
        assert_eq!(full_version(1, 4, 36, 7), 0x0001_0004_0024_0007);
    }

    #[test]
    fn the_requested_version_never_exceeds_the_headers_the_bindings_follow() {
        let cases = [
            (full_version(1, 4, 30, 0), full_version(1, 4, 30, 0)),
            (HEADER_VERSION, HEADER_VERSION),
            (full_version(1, 6, 0, 0), HEADER_VERSION),
        ];
        for (runtime, requested) in cases {
            assert_eq!(requested_version(runtime), requested, "{runtime:#x}");
        }
    }

    #[test]
    fn only_amf_ok_counts_as_success() {
        assert_eq!(check(OK, "AMFComponent::Init"), Ok(()));
        assert_eq!(
            check(REPEAT, "AMFComponent::Init"),
            Err(WindowsError::Os {
                call: "AMFComponent::Init",
                code: REPEAT,
            })
        );
    }
}
