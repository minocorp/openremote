use std::ffi::CString;

use windows::{
    Win32::Graphics::Direct3D::{
        Fxc::{D3DCOMPILE_ENABLE_STRICTNESS, D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile},
        ID3DBlob,
    },
    core::PCSTR,
};

use crate::error::WindowsError;

pub(crate) fn compile_shader(source: &str, entry: &str, target: &str) -> Result<Vec<u8>, WindowsError> {
    let entry = CString::new(entry).map_err(|_| WindowsError::Unavailable("a shader entry point"))?;
    let target = CString::new(target).map_err(|_| WindowsError::Unavailable("a shader target"))?;
    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    let compiled = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            PCSTR::null(),
            None,
            None,
            PCSTR(entry.as_ptr().cast()),
            PCSTR(target.as_ptr().cast()),
            D3DCOMPILE_OPTIMIZATION_LEVEL3 | D3DCOMPILE_ENABLE_STRICTNESS,
            0,
            &raw mut code,
            Some(&raw mut errors),
        )
    };
    if let Err(error) = compiled {
        if let Some(errors) = &errors {
            tracing::warn!(diagnostics = %String::from_utf8_lossy(&blob_bytes(errors)), "shader compilation failed");
        }
        return Err(WindowsError::Os {
            call: "D3DCompile",
            code: error.code().0,
        });
    }
    code.map(|blob| blob_bytes(&blob))
        .ok_or(WindowsError::Unavailable("compiled shader code"))
}

fn blob_bytes(blob: &ID3DBlob) -> Vec<u8> {
    let pointer = unsafe { blob.GetBufferPointer() }.cast::<u8>().cast_const();
    let length = unsafe { blob.GetBufferSize() };
    if pointer.is_null() || length == 0 {
        return Vec::new();
    }
    unsafe { std::slice::from_raw_parts(pointer, length) }.to_vec()
}
