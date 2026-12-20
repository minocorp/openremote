use std::collections::VecDeque;

use openremote_proto::datagram::{ARRIVAL_UNIT_US, Feedback, MAX_ARRIVAL_DELTA};

use crate::serial::tseq_ahead;

const MAX_ARRIVALS_PER_DATAGRAM: usize = 512;
const MAX_PENDING: usize = 16_384;
const HISTORY_US: u64 = 2_000_000;
const MAX_HISTORY: usize = 65_536;

#[derive(Debug, Default)]
pub(crate) struct FeedbackBuilder {
    next_tseq: Option<u32>,
    pending: VecDeque<Option<u64>>,
}

impl FeedbackBuilder {
    pub(crate) fn record(&mut self, tseq: u32, arrival_us: u64) {
        let next = *self.next_tseq.get_or_insert(tseq);
        let Some(index) = tseq_ahead(next, tseq).and_then(|offset| usize::try_from(offset).ok()) else {
            return;
        };
        let index = if index >= MAX_PENDING {
            self.next_tseq = Some(tseq);
            self.pending.clear();
            0
        } else {
            index
        };
        if self.pending.len() <= index {
            self.pending.resize(index + 1, None);
        }
        self.pending[index].get_or_insert(arrival_us);
    }

    pub(crate) fn drain(&mut self, highest_decodable_frame: u32, acked_ltr_frame: u32) -> Vec<Feedback> {
        let Some(mut base_tseq) = self.next_tseq else {
            return Vec::new();
        };
        let mut entries = self.pending.drain(..).peekable();
        let mut reports = Vec::new();
        while entries.peek().is_some() {
            let mut chunk = Chunk::default();
            while chunk.arrivals.len() < MAX_ARRIVALS_PER_DATAGRAM
                && let Some(&entry) = entries.peek()
                && chunk.push(entry)
            {
                entries.next();
            }
            let covered = u32::try_from(chunk.arrivals.len()).unwrap_or(u32::MAX);
            reports.push(Feedback {
                base_tseq,
                base_arrival_us: chunk.base_arrival_us.unwrap_or(0),
                arrivals: chunk.arrivals,
                highest_decodable_frame,
                acked_ltr_frame,
            });
            base_tseq = base_tseq.wrapping_add(covered);
        }
        self.next_tseq = Some(base_tseq);
        reports
    }
}

#[derive(Debug, Default)]
struct Chunk {
    base_arrival_us: Option<u64>,
    cursor_us: u64,
    arrivals: Vec<Option<u16>>,
}

impl Chunk {
    fn push(&mut self, entry: Option<u64>) -> bool {
        let Some(arrival_us) = entry else {
            self.arrivals.push(None);
            return true;
        };
        if self.base_arrival_us.is_none() {
            self.base_arrival_us = Some(arrival_us);
            self.cursor_us = arrival_us;
        }
        let units = arrival_us.saturating_sub(self.cursor_us) / ARRIVAL_UNIT_US;
        let Some(delta) = u16::try_from(units)
            .ok()
            .filter(|&delta| delta <= MAX_ARRIVAL_DELTA)
        else {
            return false;
        };
        self.cursor_us += units * ARRIVAL_UNIT_US;
        self.arrivals.push(Some(delta));
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PacketResult {
    pub(crate) send_us: u64,
    pub(crate) bytes: u32,
    pub(crate) arrival_us: Option<u64>,
}

#[derive(Debug, Clone, Copy)]
struct Sent {
    send_us: u64,
    bytes: u32,
}

#[derive(Debug, Default)]
pub(crate) struct SendHistory {
    first_tseq: u32,
    records: VecDeque<Option<Sent>>,
}

impl SendHistory {
    pub(crate) fn record(&mut self, tseq: u32, send_us: u64, bytes: u32) {
        if self.records.is_empty() {
            self.first_tseq = tseq;
        }
        let Some(index) = self.index_of(tseq) else {
            return;
        };
        let index = if index >= MAX_HISTORY {
            self.records.clear();
            self.first_tseq = tseq;
            0
        } else {
            index
        };
        if self.records.len() <= index {
            self.records.resize(index + 1, None);
        }
        self.records[index] = Some(Sent { send_us, bytes });
        self.prune(send_us);
    }

    pub(crate) fn resolve(&mut self, feedback: &Feedback) -> Vec<PacketResult> {
        let mut cursor_us = feedback.base_arrival_us;
        let mut tseq = feedback.base_tseq;
        let mut results = Vec::new();
        for arrival in &feedback.arrivals {
            let arrival_us = arrival.map(|delta| {
                cursor_us += u64::from(delta) * ARRIVAL_UNIT_US;
                cursor_us
            });
            if let Some(sent) = self.take(tseq) {
                results.push(PacketResult {
                    send_us: sent.send_us,
                    bytes: sent.bytes,
                    arrival_us,
                });
            }
            tseq = tseq.wrapping_add(1);
        }
        results
    }

    fn index_of(&self, tseq: u32) -> Option<usize> {
        tseq_ahead(self.first_tseq, tseq).and_then(|offset| usize::try_from(offset).ok())
    }

    fn take(&mut self, tseq: u32) -> Option<Sent> {
        let index = self.index_of(tseq)?;
        self.records.get_mut(index)?.take()
    }

    fn prune(&mut self, now_us: u64) {
        while let Some(front) = self.records.front()
            && front.is_none_or(|sent| sent.send_us + HISTORY_US < now_us)
        {
            self.records.pop_front();
            self.first_tseq = self.first_tseq.wrapping_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn built(arrivals: &[(u32, u64)]) -> Vec<Feedback> {
        let mut builder = FeedbackBuilder::default();
        for &(tseq, arrival_us) in arrivals {
            builder.record(tseq, arrival_us);
        }
        builder.drain(7, 5)
    }

    #[test]
    fn deltas_count_64_microsecond_units_from_the_previous_received_packet() {
        let reports = built(&[(10, 1_000), (11, 1_640), (13, 2_000)]);
        assert_eq!(
            reports,
            vec![Feedback {
                base_tseq: 10,
                base_arrival_us: 1_000,
                arrivals: vec![Some(0), Some(10), None, Some(5)],
                highest_decodable_frame: 7,
                acked_ltr_frame: 5,
            }]
        );
    }

    #[test]
    fn quantisation_error_does_not_accumulate() {
        let reports = built(&[(0, 0), (1, 100), (2, 200), (3, 300)]);
        assert_eq!(reports[0].arrivals, vec![Some(0), Some(1), Some(2), Some(1)]);
    }

    #[test]
    fn a_packet_that_arrived_before_its_predecessor_gets_a_zero_delta() {
        let reports = built(&[(0, 5_000), (1, 4_000), (2, 5_128)]);
        assert_eq!(reports[0].arrivals, vec![Some(0), Some(0), Some(2)]);
    }

    #[test]
    fn long_reports_are_split_into_datagrams_of_512_arrivals() {
        let arrivals: Vec<(u32, u64)> = (0..1100).map(|tseq| (tseq, u64::from(tseq) * 64)).collect();
        let reports = built(&arrivals);
        let sizes: Vec<(u32, usize)> = reports
            .iter()
            .map(|report| (report.base_tseq, report.arrivals.len()))
            .collect();
        assert_eq!(sizes, vec![(0, 512), (512, 512), (1024, 76)]);
        assert_eq!(reports[1].base_arrival_us, 512 * 64);
    }

    #[test]
    fn a_gap_too_long_for_one_delta_starts_a_new_datagram() {
        let far = u64::from(MAX_ARRIVAL_DELTA) * ARRIVAL_UNIT_US + ARRIVAL_UNIT_US;
        let reports = built(&[(0, 0), (1, far)]);
        assert_eq!(reports.len(), 2);
        assert_eq!((reports[1].base_tseq, reports[1].base_arrival_us), (1, far));
        assert_eq!(reports[1].arrivals, vec![Some(0)]);
    }

    #[test]
    fn reported_or_older_packets_are_not_reported_again() {
        let mut builder = FeedbackBuilder::default();
        builder.record(5, 100);
        builder.record(7, 300);
        assert_eq!(builder.drain(0, 0)[0].arrivals.len(), 3);
        builder.record(6, 400);
        builder.record(4, 400);
        assert_eq!(builder.drain(0, 0), Vec::new());
        builder.record(8, 500);
        assert_eq!(builder.drain(0, 0)[0].base_tseq, 8);
    }

    #[test]
    fn duplicates_keep_the_first_arrival() {
        let reports = built(&[(1, 100), (2, 228), (2, 900)]);
        assert_eq!(reports[0].arrivals, vec![Some(0), Some(2)]);
    }

    #[test]
    fn transmission_sequence_wraps() {
        let reports = built(&[(u32::MAX, 0), (0, 64), (1, 128)]);
        assert_eq!(reports[0].base_tseq, u32::MAX);
        assert_eq!(reports[0].arrivals.len(), 3);
    }

    #[test]
    fn history_turns_feedback_into_send_and_arrival_pairs() {
        let mut history = SendHistory::default();
        for tseq in 100..104 {
            history.record(tseq, u64::from(tseq) * 10, 1_000 + tseq);
        }
        let feedback = Feedback {
            base_tseq: 101,
            base_arrival_us: 50_000,
            arrivals: vec![Some(0), None, Some(3)],
            highest_decodable_frame: 0,
            acked_ltr_frame: 0,
        };
        assert_eq!(
            history.resolve(&feedback),
            vec![
                PacketResult {
                    send_us: 1_010,
                    bytes: 1_101,
                    arrival_us: Some(50_000)
                },
                PacketResult {
                    send_us: 1_020,
                    bytes: 1_102,
                    arrival_us: None
                },
                PacketResult {
                    send_us: 1_030,
                    bytes: 1_103,
                    arrival_us: Some(50_192)
                },
            ]
        );
        assert_eq!(history.resolve(&feedback), Vec::new());
    }

    #[test]
    fn history_forgets_packets_older_than_two_seconds() {
        let mut history = SendHistory::default();
        history.record(1, 0, 10);
        history.record(2, 2_500_000, 10);
        let feedback = Feedback {
            base_tseq: 1,
            base_arrival_us: 0,
            arrivals: vec![Some(0), Some(0)],
            highest_decodable_frame: 0,
            acked_ltr_frame: 0,
        };
        assert_eq!(history.resolve(&feedback).len(), 1);
    }

    #[test]
    fn builder_and_history_agree_within_one_unit() {
        let arrivals: Vec<(u32, u64)> = vec![(0, 10_000), (1, 10_100), (3, 13_333), (4, 13_400)];
        let mut history = SendHistory::default();
        for tseq in 0..5 {
            history.record(tseq, u64::from(tseq), 1);
        }
        let results: Vec<PacketResult> = built(&arrivals)
            .iter()
            .flat_map(|report| history.resolve(report))
            .collect();
        assert_eq!(results.len(), 5);
        assert_eq!(results[2].arrival_us, None);
        for (result, (_, truth)) in results
            .iter()
            .filter(|result| result.arrival_us.is_some())
            .zip(&arrivals)
        {
            let decoded = result.arrival_us.unwrap();
            assert!(
                decoded <= *truth && truth - decoded < ARRIVAL_UNIT_US,
                "{decoded} vs {truth}"
            );
        }
    }
}
