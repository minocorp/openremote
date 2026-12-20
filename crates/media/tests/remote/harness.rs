use std::{
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};

use openremote_media::remote::{Endpoint, Link, Proxy, Servant, TransportError};

enum Delivery {
    Call(Vec<u8>, Sender<Vec<u8>>),
    Post(Vec<u8>),
    HangUp,
}

struct Wire(Sender<Delivery>);

impl Link for Wire {
    fn call(&self, message: Vec<u8>) -> Result<Vec<u8>, TransportError> {
        let (reply, answer) = mpsc::channel();
        self.0
            .send(Delivery::Call(message, reply))
            .map_err(|_| TransportError::Disconnected)?;
        answer.recv().map_err(|_| TransportError::Disconnected)
    }

    fn post(&self, message: Vec<u8>) {
        self.0.send(Delivery::Post(message)).ok();
    }
}

pub(crate) struct Pair {
    pub(crate) service: Endpoint,
    pub(crate) agent: Endpoint,
    service_inbox: Sender<Delivery>,
    agent_inbox: Sender<Delivery>,
}

impl Pair {
    pub(crate) fn connected() -> Self {
        let (service_inbox, service_deliveries) = mpsc::channel();
        let (agent_inbox, agent_deliveries) = mpsc::channel();
        let service = Endpoint::new(Wire(agent_inbox.clone()));
        let agent = Endpoint::new(Wire(service_inbox.clone()));
        serve_on_a_thread(service.clone(), service_deliveries);
        serve_on_a_thread(agent.clone(), agent_deliveries);
        Self {
            service,
            agent,
            service_inbox,
            agent_inbox,
        }
    }

    pub(crate) fn remote(&self, servant: Box<dyn Servant>) -> Proxy {
        self.service.import(self.agent.export(servant))
    }

    pub(crate) fn agent_hangs_up(&self) {
        self.agent_inbox.send(Delivery::HangUp).ok();
    }
}

impl Drop for Pair {
    fn drop(&mut self) {
        self.service_inbox.send(Delivery::HangUp).ok();
        self.agent_inbox.send(Delivery::HangUp).ok();
    }
}

fn serve_on_a_thread(endpoint: Endpoint, deliveries: Receiver<Delivery>) {
    thread::spawn(move || {
        for delivery in deliveries {
            match delivery {
                Delivery::Call(message, reply) => {
                    reply.send(endpoint.serve(&message)).ok();
                }
                Delivery::Post(message) => {
                    endpoint.serve(&message);
                }
                Delivery::HangUp => return,
            }
        }
    });
}

#[derive(Debug, Clone)]
pub(crate) struct Recorder(Sender<String>);

impl Recorder {
    pub(crate) fn record(&self, entry: impl Into<String>) {
        self.0.send(entry.into()).ok();
    }
}

#[derive(Debug)]
pub(crate) struct Recording(Receiver<String>);

impl Recording {
    pub(crate) fn take(&self, count: usize) -> Vec<String> {
        (0..count)
            .map_while(|_| self.0.recv_timeout(Duration::from_secs(10)).ok())
            .collect()
    }
}

pub(crate) fn recorder() -> (Recorder, Recording) {
    let (sender, receiver) = mpsc::channel();
    (Recorder(sender), Recording(receiver))
}
