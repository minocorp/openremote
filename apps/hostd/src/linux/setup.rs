use openremote_host::SetupSteps;
use openremote_media::CallError;
use openremote_platform_linux::SetupRunner;
use openremote_proto::ipc::SetupStep;

pub(super) struct Setup(pub(super) Box<dyn SetupRunner>);

impl SetupSteps for Setup {
    fn run(&mut self, step: SetupStep) -> Result<(), CallError> {
        self.0.run(step)
    }
}
