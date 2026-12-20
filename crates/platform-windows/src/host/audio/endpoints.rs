use windows::Win32::{
    Media::{
        Audio::{
            AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioClient, IMMDeviceEnumerator,
            IMMNotificationClient, MMDeviceEnumerator, WAVEFORMATEX, eConsole, eRender,
        },
        Multimedia::WAVE_FORMAT_IEEE_FLOAT,
    },
    System::Com::{CLSCTX_ALL, CoCreateInstance},
};

use super::{
    listener::DefaultOutputListener,
    pcm::{BYTES_PER_SAMPLE, CHANNELS, FRAME_BYTES, SAMPLE_RATE},
    stream::Waker,
};
use crate::{
    error::{OsContext, WindowsError},
    win::handle::OwnedHandle,
};

pub(crate) struct Endpoints {
    enumerator: IMMDeviceEnumerator,
    listener: IMMNotificationClient,
}

impl Endpoints {
    pub(crate) fn watch(waker: Waker) -> Result<Self, WindowsError> {
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.os("CoCreateInstance")?;
        let listener: IMMNotificationClient = DefaultOutputListener::new(waker).into();
        unsafe { enumerator.RegisterEndpointNotificationCallback(&listener) }
            .os("RegisterEndpointNotificationCallback")?;
        Ok(Self { enumerator, listener })
    }

    pub(crate) fn open_default(
        &self,
        flags: u32,
        buffer_hns: i64,
        ready: &OwnedHandle,
    ) -> Result<IAudioClient, WindowsError> {
        let device = unsafe { self.enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
            .os("GetDefaultAudioEndpoint")?;
        let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }.os("IMMDevice::Activate")?;
        let format = stereo_float()?;
        let flags = flags
            | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                flags,
                buffer_hns,
                0,
                &raw const format,
                None,
            )
        }
        .os("IAudioClient::Initialize")?;
        unsafe { client.SetEventHandle(ready.get()) }.os("IAudioClient::SetEventHandle")?;
        Ok(client)
    }
}

impl Drop for Endpoints {
    fn drop(&mut self) {
        unsafe {
            self.enumerator
                .UnregisterEndpointNotificationCallback(&self.listener)
        }
        .ok();
    }
}

fn stereo_float() -> Result<WAVEFORMATEX, WindowsError> {
    let tag = u16::try_from(WAVE_FORMAT_IEEE_FLOAT).map_err(|_| WindowsError::Unsupported("float audio"))?;
    Ok(WAVEFORMATEX {
        wFormatTag: tag,
        nChannels: CHANNELS,
        nSamplesPerSec: SAMPLE_RATE,
        nAvgBytesPerSec: SAMPLE_RATE * u32::from(FRAME_BYTES),
        nBlockAlign: FRAME_BYTES,
        wBitsPerSample: BYTES_PER_SAMPLE * 8,
        cbSize: 0,
    })
}
