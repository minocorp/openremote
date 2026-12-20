use std::{collections::BTreeMap, marker::PhantomData};

use bytes::Bytes;
use openremote_proto::StateMachine;

use crate::{
    envelope::{Envelope, Route},
    error::IpcError,
};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Incoming<I> {
    Request { request_id: u64, message: I },
    Notice(I),
}

impl<I> Incoming<I> {
    pub(crate) fn into_message(self) -> I {
        match self {
            Self::Request { message, .. } | Self::Notice(message) => message,
        }
    }
}

#[derive(Debug)]
pub(crate) enum Event<W, O, I> {
    Request { message: O, waiter: W },
    Received(I),
    Ended(IpcError),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Action<W, I> {
    Write(Bytes),
    Settle { waiter: W, outcome: Result<I, IpcError> },
    Deliver(Incoming<I>),
    Finish(IpcError),
}

#[derive(Debug)]
pub(crate) struct Correlator<W, O, I> {
    last_request_id: u64,
    waiting: BTreeMap<u64, W>,
    ended: Option<IpcError>,
    messages: PhantomData<fn(O) -> I>,
}

impl<W, O, I> Default for Correlator<W, O, I> {
    fn default() -> Self {
        Self {
            last_request_id: 0,
            waiting: BTreeMap::new(),
            ended: None,
            messages: PhantomData,
        }
    }
}

impl<W, O: Envelope, I: Envelope> StateMachine for Correlator<W, O, I> {
    type Event = Event<W, O, I>;
    type Action = Action<W, I>;

    fn handle(&mut self, _now_us: u64, event: Self::Event, out: &mut Vec<Self::Action>) {
        match event {
            Event::Request { message, waiter } => self.request(message, waiter, out),
            Event::Received(message) => self.receive(message, out),
            Event::Ended(reason) => self.end(reason, out),
        }
    }

    fn next_deadline(&self) -> Option<u64> {
        None
    }
}

impl<W, O: Envelope, I: Envelope> Correlator<W, O, I> {
    fn request(&mut self, message: O, waiter: W, out: &mut Vec<Action<W, I>>) {
        if let Some(reason) = &self.ended {
            return out.push(Action::Settle {
                waiter,
                outcome: Err(reason.clone()),
            });
        }
        let request_id = self.next_request_id();
        match message.routed(Route::Request(request_id)).to_frame() {
            Ok(frame) => {
                self.waiting.insert(request_id, waiter);
                out.push(Action::Write(frame));
            }
            Err(error) => out.push(Action::Settle {
                waiter,
                outcome: Err(error),
            }),
        }
    }

    fn next_request_id(&mut self) -> u64 {
        self.last_request_id = self.last_request_id.wrapping_add(1).max(1);
        self.last_request_id
    }

    fn receive(&mut self, message: I, out: &mut Vec<Action<W, I>>) {
        if self.ended.is_some() {
            return;
        }
        match message.route() {
            Route::Reply(request_id) => {
                if let Some(waiter) = self.waiting.remove(&request_id) {
                    out.push(Action::Settle {
                        waiter,
                        outcome: Ok(message),
                    });
                }
            }
            Route::Request(request_id) => {
                out.push(Action::Deliver(Incoming::Request { request_id, message }));
            }
            Route::Notice => out.push(Action::Deliver(Incoming::Notice(message))),
        }
    }

    fn end(&mut self, reason: IpcError, out: &mut Vec<Action<W, I>>) {
        if self.ended.is_some() {
            return;
        }
        let waiting = std::mem::take(&mut self.waiting);
        out.push(Action::Finish(reason.clone()));
        out.extend(waiting.into_values().map(|waiter| Action::Settle {
            waiter,
            outcome: Err(reason.clone()),
        }));
        self.ended = Some(reason);
    }
}

#[cfg(test)]
mod tests {
    use openremote_proto::frame::{Decoder, FrameError};

    use super::*;
    use crate::envelope::{PEER_FRAME_LIMIT, Packet};

    type Machine = Correlator<&'static str, Packet, Packet>;

    fn packet(text: &'static str) -> Packet {
        Packet::new(Bytes::from_static(text.as_bytes()))
    }

    fn handle(
        machine: &mut Machine,
        event: Event<&'static str, Packet, Packet>,
    ) -> Vec<Action<&'static str, Packet>> {
        let mut out = Vec::new();
        machine.handle(0, event, &mut out);
        out
    }

    fn request(machine: &mut Machine, waiter: &'static str) -> u64 {
        let actions = handle(
            machine,
            Event::Request {
                message: packet(waiter),
                waiter,
            },
        );
        let [Action::Write(frame)] = actions.as_slice() else {
            panic!("{actions:?}")
        };
        let mut decoder = Decoder::new();
        decoder.push(frame);
        let Route::Request(request_id) = Packet::from_body(decoder.body().unwrap().unwrap())
            .unwrap()
            .route()
        else {
            panic!("not a request")
        };
        request_id
    }

    fn reply(request_id: u64, text: &'static str) -> Packet {
        packet(text).routed(Route::Reply(request_id))
    }

    #[test]
    fn request_ids_start_at_one_and_increase() {
        let mut machine = Machine::default();
        assert_eq!(
            [
                request(&mut machine, "a"),
                request(&mut machine, "b"),
                request(&mut machine, "c")
            ],
            [1, 2, 3]
        );
    }

    #[test]
    fn request_ids_skip_zero_when_they_wrap() {
        let mut machine = Machine {
            last_request_id: u64::MAX,
            ..Machine::default()
        };
        assert_eq!(request(&mut machine, "a"), 1);
    }

    #[test]
    fn replies_settle_the_waiter_of_their_request_in_any_order() {
        let mut machine = Machine::default();
        let first = request(&mut machine, "first");
        let second = request(&mut machine, "second");
        assert_eq!(
            handle(&mut machine, Event::Received(reply(second, "two"))),
            [Action::Settle {
                waiter: "second",
                outcome: Ok(reply(second, "two"))
            }]
        );
        assert_eq!(
            handle(&mut machine, Event::Received(reply(first, "one"))),
            [Action::Settle {
                waiter: "first",
                outcome: Ok(reply(first, "one"))
            }]
        );
    }

    #[test]
    fn a_reply_to_no_pending_request_is_dropped() {
        let mut machine = Machine::default();
        let request_id = request(&mut machine, "only");
        assert_eq!(
            handle(&mut machine, Event::Received(reply(request_id + 1, "stray"))),
            []
        );
        assert_eq!(
            handle(&mut machine, Event::Received(reply(request_id, "once"))).len(),
            1
        );
        assert_eq!(
            handle(&mut machine, Event::Received(reply(request_id, "twice"))),
            []
        );
    }

    #[test]
    fn requests_and_notices_from_the_peer_are_delivered() {
        let mut machine = Machine::default();
        let call = packet("call").routed(Route::Request(4));
        let notice = packet("notice");
        assert_eq!(
            handle(&mut machine, Event::Received(call.clone())),
            [Action::Deliver(Incoming::Request {
                request_id: 4,
                message: call
            })]
        );
        assert_eq!(
            handle(&mut machine, Event::Received(notice.clone())),
            [Action::Deliver(Incoming::Notice(notice))]
        );
    }

    #[test]
    fn ending_finishes_first_and_then_fails_every_waiter_once() {
        let mut machine = Machine::default();
        request(&mut machine, "a");
        request(&mut machine, "b");
        assert_eq!(
            handle(&mut machine, Event::Ended(IpcError::Closed)),
            [
                Action::Finish(IpcError::Closed),
                Action::Settle {
                    waiter: "a",
                    outcome: Err(IpcError::Closed)
                },
                Action::Settle {
                    waiter: "b",
                    outcome: Err(IpcError::Closed)
                },
            ]
        );
        assert_eq!(handle(&mut machine, Event::Ended(IpcError::Malformed)), []);
    }

    #[test]
    fn after_the_end_requests_are_refused_with_the_reason_and_arrivals_ignored() {
        let mut machine = Machine::default();
        handle(&mut machine, Event::Ended(IpcError::Malformed));
        assert_eq!(
            handle(
                &mut machine,
                Event::Request {
                    message: packet("late"),
                    waiter: "late"
                }
            ),
            [Action::Settle {
                waiter: "late",
                outcome: Err(IpcError::Malformed)
            }]
        );
        assert_eq!(handle(&mut machine, Event::Received(packet("late notice"))), []);
    }

    #[test]
    fn an_oversize_request_is_refused_without_being_tracked() {
        let mut machine = Machine::default();
        let huge = Packet::new(Bytes::from(vec![0; PEER_FRAME_LIMIT]));
        assert_eq!(
            handle(
                &mut machine,
                Event::Request {
                    message: huge,
                    waiter: "huge"
                }
            ),
            [Action::Settle {
                waiter: "huge",
                outcome: Err(IpcError::Frame(FrameError::TooLarge(PEER_FRAME_LIMIT + 2)))
            }]
        );
        assert_eq!(
            handle(&mut machine, Event::Ended(IpcError::Closed)),
            [Action::Finish(IpcError::Closed)]
        );
    }

    #[test]
    fn the_correlator_never_asks_for_a_timer() {
        assert_eq!(Machine::default().next_deadline(), None);
    }
}
