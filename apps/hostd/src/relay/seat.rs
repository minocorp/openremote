use openremote_media::CallError;

pub(crate) struct Seat<B: ?Sized>(Option<Box<B>>);

impl<B: ?Sized> Default for Seat<B> {
    fn default() -> Self {
        Self(None)
    }
}

impl<B: ?Sized> Seat<B> {
    pub(crate) fn seat(&mut self, agent: Box<B>) -> &mut B {
        self.0.insert(agent)
    }

    pub(crate) fn vacate(&mut self) {
        self.0 = None;
    }

    pub(crate) fn call<T>(
        &mut self,
        call: impl FnOnce(&mut B) -> Result<T, CallError>,
    ) -> Result<T, CallError> {
        self.0.as_deref_mut().map_or(Err(CallError::Disconnected), call)
    }

    pub(crate) fn tell(&mut self, tell: impl FnOnce(&mut B)) {
        if let Some(agent) = self.0.as_deref_mut() {
            tell(agent);
        }
    }

    pub(crate) fn ask<T: Default>(&self, ask: impl FnOnce(&B) -> T) -> T {
        self.0.as_deref().map_or_default(ask)
    }
}
