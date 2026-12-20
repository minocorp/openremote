use openremote_media::remote::TransportError;
use openremote_remote::remote;
use serde::{Deserialize, Serialize};

use crate::harness::{Pair, Recorder, Recording, recorder};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum Fault {
    Refused,
    Unreachable,
}

impl From<TransportError> for Fault {
    fn from(_: TransportError) -> Self {
        Self::Unreachable
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Zone {
    floor: u8,
    name: String,
}

#[remote]
trait Thermostat: Send {
    fn reading(&self) -> i32;
    fn set_target(&mut self, celsius: i32) -> Result<i32, Fault>;
    fn label(&mut self, name: &str, tags: &[String], zone: &Zone);
    fn watch(&mut self, listener: Box<dyn Listener>);
    fn unwatch(&mut self);
    fn consult(&mut self, oracle: Box<dyn Oracle>) -> Result<(), Fault>;
    fn ask(&mut self, question: &str) -> Result<String, Fault>;
}

#[remote]
trait Listener: Send + Sync {
    fn changed(&self, celsius: i32);
}

#[remote]
trait Oracle: Send + Sync {
    fn answer(&self, question: String) -> Result<String, Fault>;
}

struct FakeThermostat {
    celsius: i32,
    log: Recorder,
    listener: Option<Box<dyn Listener>>,
    oracle: Option<Box<dyn Oracle>>,
}

impl Thermostat for FakeThermostat {
    fn reading(&self) -> i32 {
        self.celsius
    }

    fn set_target(&mut self, celsius: i32) -> Result<i32, Fault> {
        if celsius > 30 {
            return Err(Fault::Refused);
        }
        self.celsius = celsius;
        if let Some(listener) = &self.listener {
            listener.changed(celsius);
        }
        Ok(celsius)
    }

    fn label(&mut self, name: &str, tags: &[String], zone: &Zone) {
        self.log.record(format!("{name} {tags:?} {zone:?}"));
    }

    fn watch(&mut self, listener: Box<dyn Listener>) {
        self.listener = Some(listener);
    }

    fn unwatch(&mut self) {
        self.listener = None;
    }

    fn consult(&mut self, oracle: Box<dyn Oracle>) -> Result<(), Fault> {
        self.oracle = Some(oracle);
        Ok(())
    }

    fn ask(&mut self, question: &str) -> Result<String, Fault> {
        self.oracle
            .as_ref()
            .ok_or(Fault::Refused)?
            .answer(question.to_owned())
    }
}

struct RecordingListener(Recorder);

impl Listener for RecordingListener {
    fn changed(&self, celsius: i32) {
        self.0.record(format!("changed {celsius}"));
    }
}

impl Drop for RecordingListener {
    fn drop(&mut self) {
        self.0.record("dropped");
    }
}

struct DeepThought;

impl Oracle for DeepThought {
    fn answer(&self, question: String) -> Result<String, Fault> {
        if question.is_empty() {
            Err(Fault::Refused)
        } else {
            Ok(format!("{question}? 42"))
        }
    }
}

struct Rig {
    pair: Pair,
    thermostat: thermostat_remote::Client,
    agent_log: Recording,
}

fn rig() -> Rig {
    let pair = Pair::connected();
    let (log, agent_log) = recorder();
    let fake = FakeThermostat {
        celsius: 19,
        log,
        listener: None,
        oracle: None,
    };
    let thermostat = thermostat_remote::Client::new(pair.remote(thermostat_remote::servant(Box::new(fake))));
    Rig {
        pair,
        thermostat,
        agent_log,
    }
}

#[test]
fn a_value_method_returns_what_the_agent_returned() {
    let rig = rig();
    assert_eq!(rig.thermostat.reading(), 19);
}

#[test]
fn a_fallible_method_carries_both_success_and_the_agents_own_error() {
    let mut rig = rig();
    assert_eq!(rig.thermostat.set_target(21), Ok(21));
    assert_eq!(rig.thermostat.set_target(99), Err(Fault::Refused));
    assert_eq!(rig.thermostat.reading(), 21);
}

#[test]
fn borrowed_arguments_arrive_as_owned_copies() {
    let mut rig = rig();
    let zone = Zone {
        floor: 2,
        name: "Hall".to_owned(),
    };
    rig.thermostat
        .label("upstairs", &["warm".to_owned(), "quiet".to_owned()], &zone);
    assert_eq!(
        rig.agent_log.take(1),
        [r#"upstairs ["warm", "quiet"] Zone { floor: 2, name: "Hall" }"#]
    );
}

#[test]
fn one_way_calls_are_applied_in_the_order_they_were_made() {
    let mut rig = rig();
    let zone = Zone {
        floor: 0,
        name: String::new(),
    };
    for name in ["first", "second", "third"] {
        rig.thermostat.label(name, &[], &zone);
    }
    let names: Vec<String> = rig
        .agent_log
        .take(3)
        .iter()
        .map(|entry| entry.split(' ').next().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(names, ["first", "second", "third"]);
}

#[test]
fn a_sink_handed_to_the_agent_calls_back_into_the_service() {
    let mut rig = rig();
    let (heard, listener_log) = recorder();
    rig.thermostat.watch(Box::new(RecordingListener(heard)));
    assert_eq!(rig.thermostat.set_target(22), Ok(22));
    assert_eq!(rig.thermostat.set_target(23), Ok(23));
    assert_eq!(listener_log.take(2), ["changed 22", "changed 23"]);
}

#[test]
fn a_sink_the_agent_drops_is_released_on_the_service() {
    let mut rig = rig();
    let (heard, listener_log) = recorder();
    rig.thermostat.watch(Box::new(RecordingListener(heard)));
    rig.thermostat.unwatch();
    assert_eq!(listener_log.take(1), ["dropped"]);
}

#[test]
fn a_reverse_call_returns_its_value_to_the_agent() {
    let mut rig = rig();
    assert_eq!(rig.thermostat.consult(Box::new(DeepThought)), Ok(()));
    assert_eq!(rig.thermostat.ask("why"), Ok("why? 42".to_owned()));
}

#[test]
fn a_reverse_call_error_reaches_the_original_caller() {
    let mut rig = rig();
    assert_eq!(rig.thermostat.consult(Box::new(DeepThought)), Ok(()));
    assert_eq!(rig.thermostat.ask(""), Err(Fault::Refused));
}

#[test]
fn calls_after_the_agent_hangs_up_are_disconnected() {
    let mut rig = rig();
    rig.pair.agent_hangs_up();
    assert_eq!(rig.thermostat.set_target(20), Err(Fault::Unreachable));
    assert_eq!(
        rig.thermostat.consult(Box::new(DeepThought)),
        Err(Fault::Unreachable)
    );
    assert_eq!(rig.thermostat.reading(), i32::default());
    rig.thermostat.unwatch();
}

#[test]
fn a_proxy_to_a_released_object_is_disconnected() {
    let rig = rig();
    let handle = rig
        .pair
        .agent
        .export(thermostat_remote::servant(Box::new(FakeThermostat {
            celsius: 5,
            log: recorder().0,
            listener: None,
            oracle: None,
        })));
    let first = thermostat_remote::Client::new(rig.pair.service.import(handle));
    let mut second = thermostat_remote::Client::new(rig.pair.service.import(handle));
    assert_eq!(first.reading(), 5);
    drop(first);
    assert_eq!(second.set_target(6), Err(Fault::Unreachable));
    assert_eq!(rig.thermostat.reading(), 19);
}
