use std::{
    thread,
    time::{Duration, Instant},
};

use openremote_media::{Chroma, Codec, Size};
use windows::Win32::Graphics::Direct3D11::ID3D11DeviceContext4;

use super::{
    abi,
    object::{Component, Context},
    properties::{self, Names, Property},
    runtime,
};
use crate::{
    error::{OsContext, WindowsError},
    gpu::Gpu,
    host::encode::{CapturedFrame, EncodeLimits, EncoderConfig, VideoEncoder, ltr::FramePlan},
};

const POLL_INTERVAL: Duration = Duration::from_micros(250);
const OUTPUT_TIMEOUT: Duration = Duration::from_secs(1);

pub(crate) fn limits(gpu: &Gpu, codec: Codec, chroma: Chroma, bit_depth: u8) -> Option<EncodeLimits> {
    if !properties::supports(chroma, bit_depth) {
        return None;
    }
    probe(gpu, properties::names(codec))
        .inspect_err(|error| tracing::debug!(?error, ?codec, "AMF cannot encode"))
        .ok()
}

pub(crate) fn open(gpu: &Gpu, config: &EncoderConfig) -> Result<Box<dyn VideoEncoder>, WindowsError> {
    if !properties::supports(config.chroma, config.bit_depth) {
        return Err(WindowsError::Unsupported("AMF encoding other than 8-bit 4:2:0"));
    }
    let names = properties::names(config.codec);
    let session = Session::open(gpu, names)?;
    session.configure(names, config)?;
    Ok(Box::new(AmfEncoder {
        session,
        names,
        gpu: gpu.context.clone(),
        size: config.size,
        bitrate: config.bitrate,
        fps: config.fps,
    }))
}

fn probe(gpu: &Gpu, names: &Names) -> Result<EncodeLimits, WindowsError> {
    let session = Session::open(gpu, names)?;
    let max = session.component.caps()?.max_input()?;
    let ltr = properties::long_term(names)
        .iter()
        .all(|property| session.component.set(property).is_ok());
    Ok(EncodeLimits { max, ltr })
}

struct Session {
    component: Component,
    context: Context,
}

impl Session {
    fn open(gpu: &Gpu, names: &Names) -> Result<Self, WindowsError> {
        let factory = runtime::factory()?;
        let context = Context::create(factory)?;
        context.init_dx11(&gpu.device)?;
        let component = context.create_component(factory, names.component)?;
        Ok(Self { component, context })
    }

    fn configure(&self, names: &Names, config: &EncoderConfig) -> Result<(), WindowsError> {
        for property in properties::session(names, config.ltr) {
            self.component.set(&property)?;
        }
        for property in properties::rate(names, config.bitrate, config.fps) {
            self.component.set(&property)?;
        }
        let optional = [
            properties::tuning(names),
            properties::color(names, config.color).to_vec(),
        ]
        .concat();
        for property in optional {
            self.try_set(&property);
        }
        self.component.init(abi::SURFACE_BGRA, config.size)
    }

    fn try_set(&self, property: &Property) {
        if let Err(error) = self.component.set(property) {
            tracing::debug!(name = property.name, ?error, "AMF ignored an optional property");
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Err(error) = self.component.terminate() {
            tracing::debug!(?error, "AMF encoder did not terminate cleanly");
        }
        if let Err(error) = self.context.terminate() {
            tracing::debug!(?error, "AMF context did not terminate cleanly");
        }
    }
}

struct AmfEncoder {
    session: Session,
    names: &'static Names,
    gpu: ID3D11DeviceContext4,
    size: Size,
    bitrate: u32,
    fps: u32,
}

impl AmfEncoder {
    fn receive(&self) -> Result<Vec<u8>, WindowsError> {
        let deadline = Instant::now() + OUTPUT_TIMEOUT;
        loop {
            if let Some(data) = self.session.component.query()? {
                return data.bytes();
            }
            if Instant::now() >= deadline {
                if let Err(error) = self.session.component.flush() {
                    tracing::debug!(?error, "AMF encoder did not flush");
                }
                return Err(WindowsError::TimedOut("the AMF encoder"));
            }
            thread::sleep(POLL_INTERVAL);
        }
    }

    fn apply_rate(&self) {
        for property in properties::rate(self.names, self.bitrate, self.fps) {
            if let Err(error) = self.session.component.set(&property) {
                tracing::warn!(name = property.name, ?error, "AMF rejected a rate change");
            }
        }
    }
}

impl VideoEncoder for AmfEncoder {
    fn encode(&mut self, frame: &CapturedFrame, plan: FramePlan) -> Result<Vec<u8>, WindowsError> {
        if frame.texture.size != self.size {
            return Err(WindowsError::Unsupported(
                "a frame size other than the AMF session size",
            ));
        }
        wait_for_capture(&self.gpu, frame)?;
        let surface = self.session.context.wrap(&frame.texture.texture)?;
        for property in properties::frame(self.names, plan) {
            surface.set(&property)?;
        }
        self.session.component.submit(&surface)?;
        self.receive()
    }

    fn set_bitrate(&mut self, bps: u32) {
        self.bitrate = bps;
        self.apply_rate();
    }

    fn set_fps(&mut self, fps: u32) {
        self.fps = fps;
        self.apply_rate();
    }
}

fn wait_for_capture(context: &ID3D11DeviceContext4, frame: &CapturedFrame) -> Result<(), WindowsError> {
    unsafe { context.Wait(&frame.fence.fence, frame.fence_value) }.os("ID3D11DeviceContext4::Wait")
}
