use std::collections::VecDeque;
use std::sync::Mutex;

use arbitrary::{Arbitrary, Unstructured};
use openremote_media::remote::{Endpoint, Link, TransportError};
use openremote_media::{
    audio_backend_remote, clipboard_backend_remote, display_backend_remote, input_backend_remote,
    stream_backend_remote, system_backend_remote,
};
use openremote_testkit::{FakeAudio, FakeClipboard, FakeDisplays, FakeInput, FakeStream, FakeSystem};

#[derive(Debug, Arbitrary)]
struct Exchange {
    requests: Vec<Vec<u8>>,
    replies: Vec<Vec<u8>>,
}

#[derive(Debug)]
struct ScriptedPeer {
    replies: Mutex<VecDeque<Vec<u8>>>,
}

impl Link for ScriptedPeer {
    fn call(&self, _: Vec<u8>) -> Result<Vec<u8>, TransportError> {
        self.replies
            .lock()
            .unwrap()
            .pop_front()
            .ok_or(TransportError::Disconnected)
    }

    fn post(&self, _: Vec<u8>) {}
}

fn export_fakes(endpoint: &Endpoint) {
    endpoint.export(stream_backend_remote::servant(Box::new(FakeStream::default())));
    endpoint.export(input_backend_remote::servant(Box::new(FakeInput::default())));
    endpoint.export(display_backend_remote::servant(Box::new(FakeDisplays::default())));
    endpoint.export(audio_backend_remote::servant(Box::new(FakeAudio::default())));
    endpoint.export(clipboard_backend_remote::servant(Box::new(
        FakeClipboard::default(),
    )));
    endpoint.export(system_backend_remote::servant(Box::new(FakeSystem::default())));
}

pub(crate) fn run(data: &[u8]) {
    let Ok(exchange) = Exchange::arbitrary_take_rest(Unstructured::new(data)) else {
        return;
    };
    let endpoint = Endpoint::new(ScriptedPeer {
        replies: Mutex::new(exchange.replies.into()),
    });
    export_fakes(&endpoint);
    for request in &exchange.requests {
        endpoint.serve(request);
    }
}
