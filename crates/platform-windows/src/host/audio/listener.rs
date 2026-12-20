#![expect(
    clippy::inline_always,
    reason = "windows_core::implement generates inline(always) conversions"
)]

use windows::{
    Win32::{
        Foundation::PROPERTYKEY,
        Media::Audio::{
            DEVICE_STATE, EDataFlow, ERole, IMMNotificationClient, IMMNotificationClient_Impl, eConsole,
            eRender,
        },
    },
    core::PCWSTR,
};
use windows_core::implement;

use super::stream::{Signal, Waker};

#[implement(IMMNotificationClient)]
pub(crate) struct DefaultOutputListener {
    waker: Waker,
}

impl DefaultOutputListener {
    pub(crate) fn new(waker: Waker) -> Self {
        Self { waker }
    }
}

impl IMMNotificationClient_Impl for DefaultOutputListener_Impl {
    fn OnDeviceStateChanged(&self, _device: &PCWSTR, _state: DEVICE_STATE) -> windows_core::Result<()> {
        Ok(())
    }

    fn OnDeviceAdded(&self, _device: &PCWSTR) -> windows_core::Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _device: &PCWSTR) -> windows_core::Result<()> {
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        _device: &PCWSTR,
    ) -> windows_core::Result<()> {
        if flow == eRender && role == eConsole {
            self.waker.send(Signal::DefaultChanged);
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _device: &PCWSTR, _key: &PROPERTYKEY) -> windows_core::Result<()> {
        Ok(())
    }
}
