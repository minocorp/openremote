use openremote_media::{CallError, Presenter, PresenterFactory, PresenterSink, Surface};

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
