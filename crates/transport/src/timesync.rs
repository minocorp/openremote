use std::collections::VecDeque;

use openremote_proto::StateMachine;
use openremote_proto::datagram::{TimeReply, TimeRequest};

const REQUEST_INTERVAL_US: u64 = 1_000_000;
const SAMPLES: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeSyncEvent {
    Tick,
    Reply(TimeReply),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeSyncAction {
    Send(TimeRequest),
}

#[derive(Debug, Default)]
pub struct TimeSync {
    next_request_us: u64,
    samples: VecDeque<Sample>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Sample {
    rtt_us: u64,
    offset_us: i64,
}

impl TimeSync {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn offset_us(&self) -> Option<i64> {
        self.best().map(|sample| sample.offset_us)
    }

    pub fn rtt_us(&self) -> Option<u64> {
        self.best().map(|sample| sample.rtt_us)
    }

    pub fn host_to_local(&self, host_us: u64) -> Option<u64> {
        u64::try_from(i128::from(host_us) - i128::from(self.offset_us()?)).ok()
    }

    fn best(&self) -> Option<Sample> {
        self.samples.iter().min_by_key(|sample| sample.rtt_us).copied()
    }
}

impl StateMachine for TimeSync {
    type Event = TimeSyncEvent;
    type Action = TimeSyncAction;

    fn handle(&mut self, now_us: u64, event: TimeSyncEvent, out: &mut Vec<TimeSyncAction>) {
        if let TimeSyncEvent::Reply(reply) = event
            && let Some(sample) = sample(reply, now_us)
        {
            if self.samples.len() == SAMPLES {
                self.samples.pop_front();
            }
            self.samples.push_back(sample);
        }
        if now_us >= self.next_request_us {
            self.next_request_us = now_us + REQUEST_INTERVAL_US;
            out.push(TimeSyncAction::Send(TimeRequest { t1: now_us }));
        }
    }

    fn next_deadline(&self) -> Option<u64> {
        Some(self.next_request_us)
    }
}

pub fn time_reply(request: TimeRequest, received_us: u64) -> TimeReply {
    TimeReply {
        t1: request.t1,
        t2: received_us,
        t3: received_us,
    }
}

fn sample(reply: TimeReply, t4: u64) -> Option<Sample> {
    let [t1, t2, t3, t4] = [reply.t1, reply.t2, reply.t3, t4].map(i128::from);
    let rtt = (t4 - t1) - (t3 - t2);
    if t4 < t1 || t3 < t2 || rtt < 0 {
        return None;
    }
    Some(Sample {
        rtt_us: u64::try_from(rtt).ok()?,
        offset_us: i64::try_from(i128::midpoint(t2 - t1, t3 - t4)).ok()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn requests(sync: &mut TimeSync, now: u64, event: TimeSyncEvent) -> Vec<TimeSyncAction> {
        let mut out = Vec::new();
        sync.handle(now, event, &mut out);
        out
    }

    fn reply(t1: u64, rtt: u64, offset: i64) -> TimeReply {
        let t2 = u64::try_from(i128::from(t1 + rtt / 2) + i128::from(offset)).unwrap();
        TimeReply { t1, t2, t3: t2 + 100 }
    }

    #[test]
    fn a_request_goes_out_at_once_and_then_every_second() {
        let mut sync = TimeSync::new();
        assert_eq!(sync.next_deadline(), Some(0));
        assert_eq!(
            requests(&mut sync, 5, TimeSyncEvent::Tick),
            vec![TimeSyncAction::Send(TimeRequest { t1: 5 })]
        );
        assert_eq!(requests(&mut sync, 999_999, TimeSyncEvent::Tick), vec![]);
        assert_eq!(sync.next_deadline(), Some(1_000_005));
        assert_eq!(
            requests(&mut sync, 1_000_005, TimeSyncEvent::Tick),
            vec![TimeSyncAction::Send(TimeRequest { t1: 1_000_005 })]
        );
    }

    #[test]
    fn offset_and_rtt_follow_the_ntp_formulas() {
        let mut sync = TimeSync::new();
        requests(&mut sync, 0, TimeSyncEvent::Tick);
        let reply = TimeReply {
            t1: 1_000,
            t2: 50_400,
            t3: 50_500,
        };
        requests(&mut sync, 1_700, TimeSyncEvent::Reply(reply));
        assert_eq!(sync.rtt_us(), Some(600));
        assert_eq!(sync.offset_us(), Some(49_100));
        assert_eq!(sync.host_to_local(60_000), Some(10_900));
    }

    #[test]
    fn the_lowest_rtt_of_the_last_ten_samples_wins() {
        let mut sync = TimeSync::new();
        let mut t1 = 0;
        let mut feed = |sync: &mut TimeSync, rtt: u64, offset: i64| {
            t1 += 1_000_000;
            let reply = reply(t1, rtt, offset);
            requests(sync, t1 + rtt + 100, TimeSyncEvent::Reply(reply));
        };
        feed(&mut sync, 500, 7_000);
        for _ in 0..9 {
            feed(&mut sync, 2_000, 9_000);
        }
        assert_eq!(sync.offset_us(), Some(7_000));
        feed(&mut sync, 3_000, 4_000);
        assert_eq!(sync.offset_us(), Some(9_000));
        assert_eq!(sync.rtt_us(), Some(2_000));
    }

    #[test]
    fn impossible_replies_are_ignored() {
        let mut sync = TimeSync::new();
        requests(
            &mut sync,
            100,
            TimeSyncEvent::Reply(TimeReply {
                t1: 200,
                t2: 0,
                t3: 0,
            }),
        );
        requests(
            &mut sync,
            100,
            TimeSyncEvent::Reply(TimeReply {
                t1: 0,
                t2: 50,
                t3: 40,
            }),
        );
        requests(
            &mut sync,
            100,
            TimeSyncEvent::Reply(TimeReply {
                t1: 0,
                t2: 0,
                t3: 500,
            }),
        );
        assert_eq!(sync.offset_us(), None);
        assert_eq!(sync.host_to_local(1), None);
    }

    #[test]
    fn the_host_answers_with_the_request_time_and_its_receive_time() {
        assert_eq!(
            time_reply(TimeRequest { t1: 3 }, 90),
            TimeReply {
                t1: 3,
                t2: 90,
                t3: 90
            }
        );
    }
}
