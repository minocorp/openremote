use std::sync::Arc;

use openremote_media::Size;

use super::{
    gpu::Gpu,
    gtk::{Handoff, Wake},
    render::{Renderer, Target},
    slots::Slots,
};
use crate::error::LinuxError;

const RING: usize = 3;

struct Ring {
    size: Size,
    targets: Vec<Arc<Target>>,
    slots: Slots,
}

pub(super) struct Output {
    gpu: Arc<Gpu>,
    handoff: Handoff,
    modifiers: Vec<u64>,
    ring: Option<Ring>,
    readback: Option<Target>,
    wake: Wake,
}

impl Output {
    pub(super) fn new(gpu: Arc<Gpu>, handoff: Handoff, modifiers: Vec<u64>, wake: Wake) -> Self {
        Self {
            gpu,
            handoff,
            modifiers,
            ring: None,
            readback: None,
            wake,
        }
    }

    pub(super) fn present(&mut self, renderer: &mut Renderer, size: Size) -> Result<Presented, LinuxError> {
        if self.modifiers.is_empty() {
            return self.present_through_memory(renderer, size);
        }
        match self.present_through_dmabuf(renderer, size) {
            Err(error @ LinuxError::Unavailable(_)) => {
                tracing::warn!(%error, "falling back to memory textures");
                self.modifiers.clear();
                self.ring = None;
                self.present_through_memory(renderer, size)
            }
            other => other,
        }
    }

    fn present_through_dmabuf(
        &mut self,
        renderer: &mut Renderer,
        size: Size,
    ) -> Result<Presented, LinuxError> {
        if self.ring.as_ref().is_none_or(|ring| ring.size != size) {
            self.ring = None;
            let targets = (0..RING)
                .map(|_| Target::exported(&self.gpu, size, &self.modifiers).map(Arc::new))
                .collect::<Result<Vec<_>, _>>()
                .inspect_err(|error| tracing::warn!(%error, "could not create the dmabuf ring"))
                .map_err(|_| LinuxError::Unavailable("a dmabuf ring"))?;
            self.ring = Some(Ring {
                size,
                targets,
                slots: Slots::new(RING),
            });
        }
        let Some(ring) = &mut self.ring else {
            return Ok(Presented::Waiting);
        };
        let Some(claim) = ring.slots.claim() else {
            return Ok(Presented::Waiting);
        };
        let target = Arc::clone(&ring.targets[claim.index()]);
        renderer.draw(&target)?;
        self.handoff.dmabuf(target, claim, Arc::clone(&self.wake));
        Ok(Presented::Shown)
    }

    fn present_through_memory(
        &mut self,
        renderer: &mut Renderer,
        size: Size,
    ) -> Result<Presented, LinuxError> {
        if self.readback.as_ref().is_none_or(|target| target.size() != size) {
            self.readback = Some(Target::offscreen(&self.gpu, size)?);
        }
        let Some(target) = &self.readback else {
            return Ok(Presented::Waiting);
        };
        renderer.draw(target)?;
        let rgba = renderer.read_back(target)?;
        self.handoff.memory(size, rgba);
        Ok(Presented::Shown)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Presented {
    Shown,
    Waiting,
}
