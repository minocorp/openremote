use std::{
    sync::{Mutex, mpsc},
    time::Duration,
};

use windows::{
    Foundation::TypedEventHandler,
    Graphics::{
        Capture::{
            Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
        },
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
    },
    Win32::{
        Graphics::{Direct3D11::ID3D11Texture2D, Dxgi::IDXGIDevice, Gdi::HMONITOR},
        System::WinRT::{
            Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
            Graphics::Capture::IGraphicsCaptureItemInterop,
        },
    },
};
use windows_core::{IInspectable, Interface};

use crate::{
    error::{OsContext, WindowsError},
    gpu::Gpu,
};

const BUFFERS: i32 = 2;

#[derive(Debug)]
pub(super) struct GraphicsCapture {
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    arrived: mpsc::Receiver<()>,
}

pub(super) struct GraphicsFrame {
    frame: Direct3D11CaptureFrame,
    pub(super) texture: ID3D11Texture2D,
    pub(super) system_ticks: i64,
}

impl Drop for GraphicsFrame {
    fn drop(&mut self) {
        self.frame.Close().ok();
    }
}

impl GraphicsCapture {
    pub(super) fn open(gpu: &Gpu, monitor: HMONITOR) -> Result<Self, WindowsError> {
        let interop = windows_core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
            .os("IGraphicsCaptureItemInterop")?;
        let item: GraphicsCaptureItem = unsafe { interop.CreateForMonitor(monitor) }
            .os("IGraphicsCaptureItemInterop::CreateForMonitor")?;
        let dxgi: IDXGIDevice = gpu.device.cast().os("IDXGIDevice")?;
        let inspectable: IInspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }
            .os("CreateDirect3D11DeviceFromDXGIDevice")?;
        let device: IDirect3DDevice = inspectable.cast().os("IDirect3DDevice")?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &device,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            BUFFERS,
            item.Size().os("GraphicsCaptureItem::Size")?,
        )
        .os("Direct3D11CaptureFramePool::CreateFreeThreaded")?;
        let (signal, arrived) = mpsc::channel();
        let signal = Mutex::new(signal);
        pool.FrameArrived(&TypedEventHandler::new(move |_, _| {
            if let Ok(signal) = signal.lock() {
                signal.send(()).ok();
            }
            Ok(())
        }))
        .os("Direct3D11CaptureFramePool::FrameArrived")?;
        let session = pool
            .CreateCaptureSession(&item)
            .os("Direct3D11CaptureFramePool::CreateCaptureSession")?;
        session.SetIsCursorCaptureEnabled(false).ok();
        session.SetIsBorderRequired(false).ok();
        session
            .StartCapture()
            .os("GraphicsCaptureSession::StartCapture")?;
        Ok(Self {
            pool,
            session,
            arrived,
        })
    }

    pub(super) fn acquire(&mut self, timeout: Duration) -> Result<Option<GraphicsFrame>, WindowsError> {
        loop {
            if let Ok(frame) = self.pool.TryGetNextFrame() {
                return frame_texture(frame).map(Some);
            }
            if self.arrived.recv_timeout(timeout).is_err() {
                return Ok(None);
            }
        }
    }
}

impl Drop for GraphicsCapture {
    fn drop(&mut self) {
        self.session.Close().ok();
        self.pool.Close().ok();
    }
}

fn frame_texture(frame: Direct3D11CaptureFrame) -> Result<GraphicsFrame, WindowsError> {
    let access: IDirect3DDxgiInterfaceAccess = frame
        .Surface()
        .os("Direct3D11CaptureFrame::Surface")?
        .cast()
        .os("IDirect3DDxgiInterfaceAccess")?;
    let texture = unsafe { access.GetInterface::<ID3D11Texture2D>() }
        .os("IDirect3DDxgiInterfaceAccess::GetInterface")?;
    let system_ticks = frame.SystemRelativeTime().map_or(0, |time| time.duration);
    Ok(GraphicsFrame {
        frame,
        texture,
        system_ticks,
    })
}
