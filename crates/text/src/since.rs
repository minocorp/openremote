use crate::words::Words;

const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

#[derive(Debug)]
pub(crate) struct Clock {
    now: i64,
    next: Option<i64>,
}

impl Clock {
    pub(crate) fn new(now: i64) -> Self {
        Self { now, next: None }
    }

    pub(crate) fn next(&self) -> Option<i64> {
        self.next
    }

    pub(crate) fn since(&mut self, words: Words, seen: i64) -> String {
        let elapsed = self.now.saturating_sub(seen);
        let (unit, one, many) = match elapsed {
            i64::MIN..MINUTE => {
                self.wake(seen.saturating_add(MINUTE));
                return words.get("time.just_now");
            }
            MINUTE..HOUR => (MINUTE, "time.minute", "time.minutes"),
            HOUR..DAY => (HOUR, "time.hour", "time.hours"),
            _ => (DAY, "time.day", "time.days"),
        };
        let count = elapsed / unit;
        self.wake(seen.saturating_add(count.saturating_add(1).saturating_mul(unit)));
        if count == 1 {
            words.get(one)
        } else {
            words.fill(many, &[("count", &count.to_string())])
        }
    }

    fn wake(&mut self, at: i64) {
        self.next = Some(self.next.map_or(at, |next| next.min(at)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Language;

    const SEEN: i64 = 1_797_600_000;

    fn since(language: Language, elapsed: i64) -> (String, Option<i64>) {
        let mut clock = Clock::new(SEEN + elapsed);
        let text = clock.since(Words(language), SEEN);
        (text, clock.next().map(|at| at - SEEN))
    }

    #[test]
    fn the_time_since_reads_in_the_largest_whole_unit_and_says_when_it_next_changes() {
        let cases = [
            (0, "just now", "방금", 60),
            (59, "just now", "방금", 60),
            (60, "a minute ago", "1분 전", 120),
            (119, "a minute ago", "1분 전", 120),
            (120, "2 minutes ago", "2분 전", 180),
            (3_599, "59 minutes ago", "59분 전", 3_600),
            (3_600, "an hour ago", "1시간 전", 7_200),
            (12_000, "3 hours ago", "3시간 전", 14_400),
            (86_399, "23 hours ago", "23시간 전", 86_400),
            (86_400, "a day ago", "하루 전", 172_800),
            (432_000, "5 days ago", "5일 전", 518_400),
        ];
        for (elapsed, english, korean, next) in cases {
            assert_eq!(
                since(Language::En, elapsed),
                (english.to_owned(), Some(next)),
                "{elapsed}"
            );
            assert_eq!(since(Language::Ko, elapsed).0, korean, "{elapsed}");
        }
    }

    #[test]
    fn a_time_in_the_future_reads_as_just_now() {
        assert_eq!(since(Language::En, -30), ("just now".to_owned(), Some(60)));
    }

    #[test]
    fn the_earliest_change_among_several_times_wins() {
        let mut clock = Clock::new(SEEN + 12_000);
        clock.since(Words(Language::En), SEEN);
        clock.since(Words(Language::En), SEEN + 11_990);
        assert_eq!(clock.next(), Some(SEEN + 12_050));
    }
}
