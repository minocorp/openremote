use std::time::Duration;

use windows::Win32::{
    Foundation::WAIT_OBJECT_0,
    Graphics::Direct3D12::ID3D12Fence,
    System::Threading::{CreateEventW, WaitForSingleObject},
};

use crate::{
    error::{OsContext, WindowsError},
    win::handle::OwnedHandle,
};

pub(crate) fn wait_for_fence(fence: &ID3D12Fence, value: u64, timeout: Duration) -> Result<(), WindowsError> {
    if unsafe { fence.GetCompletedValue() } >= value {
        return Ok(());
    }
    let event = OwnedHandle::new(unsafe { CreateEventW(None, false, false, None) }.os("CreateEventW")?);
    unsafe { fence.SetEventOnCompletion(value, event.get()) }.os("ID3D12Fence::SetEventOnCompletion")?;
    let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
    if unsafe { WaitForSingleObject(event.get(), millis) } == WAIT_OBJECT_0 {
        Ok(())
    } else {
        Err(WindowsError::TimedOut("the GPU"))
    }
}
