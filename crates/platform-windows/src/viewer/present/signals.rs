use windows::Win32::{
    Foundation::{HANDLE, WAIT_OBJECT_0},
    Graphics::Direct3D12::ID3D12Fence,
    System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects},
};

use crate::{
    error::{OsContext, WindowsError},
    win::handle::OwnedHandle,
};

pub(crate) fn event() -> Result<OwnedHandle, WindowsError> {
    let handle = unsafe { CreateEventW(None, false, false, None) }.os("CreateEventW")?;
    Ok(OwnedHandle::new(handle))
}

pub(crate) fn raise(event: &OwnedHandle) {
    if let Err(error) = unsafe { SetEvent(event.get()) } {
        tracing::warn!(%error, "could not wake the present thread");
    }
}

pub(crate) fn wait_any(handles: &[HANDLE]) -> Option<usize> {
    let signalled = unsafe { WaitForMultipleObjects(handles, false, INFINITE) };
    let index = usize::try_from(signalled.0.checked_sub(WAIT_OBJECT_0.0)?).ok()?;
    (index < handles.len()).then_some(index)
}

pub(crate) fn raise_on_completion(
    fence: &ID3D12Fence,
    value: u64,
    event: &OwnedHandle,
) -> Result<(), WindowsError> {
    unsafe { fence.SetEventOnCompletion(value, event.get()) }.os("ID3D12Fence::SetEventOnCompletion")
}

pub(crate) fn reached(fence: &ID3D12Fence, value: u64) -> bool {
    let completed = unsafe { fence.GetCompletedValue() };
    completed >= value
}
