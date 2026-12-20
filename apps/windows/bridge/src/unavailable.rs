use openremote_media::{
    CallError, ClipboardBackend, ClipboardData, ClipboardFormat, ClipboardProvider, ClipboardSink, Presenter,
    PresenterFactory, PresenterSink, Surface,
};

#[derive(Debug, Clone, Copy)]
pub(crate) struct NoPresenter;

impl PresenterFactory for NoPresenter {
    fn create(
        &self,
        _surface: Surface,
        _sink: Box<dyn PresenterSink>,
    ) -> Result<Box<dyn Presenter>, CallError> {
        Err(CallError::Unsupported)
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct NoClipboard;

impl ClipboardBackend for NoClipboard {
    fn watch(&mut self, _sink: Box<dyn ClipboardSink>) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }

    fn unwatch(&mut self) {}

    fn read(&mut self, _format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        Err(CallError::Unsupported)
    }

    fn promise(
        &mut self,
        _formats: &[ClipboardFormat],
        _provider: Box<dyn ClipboardProvider>,
    ) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }

    fn write(&mut self, _items: &[ClipboardData]) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }
}
