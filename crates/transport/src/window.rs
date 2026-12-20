use std::collections::VecDeque;

#[derive(Debug)]
pub(crate) struct Window {
    span_us: u64,
    entries: VecDeque<(u64, u64)>,
    sum: u64,
}

impl Window {
    pub(crate) const fn new(span_us: u64) -> Self {
        Self {
            span_us,
            entries: VecDeque::new(),
            sum: 0,
        }
    }

    pub(crate) fn push(&mut self, at_us: u64, value: u64) {
        self.entries.push_back((at_us, value));
        self.sum += value;
    }

    pub(crate) fn expire(&mut self, now_us: u64) {
        while let Some(&(at_us, value)) = self.entries.front()
            && at_us + self.span_us <= now_us
        {
            self.entries.pop_front();
            self.sum -= value;
        }
    }

    pub(crate) const fn sum(&self) -> u64 {
        self.sum
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_entries_younger_than_its_span() {
        let mut window = Window::new(100);
        window.push(0, 5);
        window.push(50, 7);
        window.push(120, 1);
        window.expire(120);
        assert_eq!((window.sum(), window.len()), (8, 2));
        window.expire(150);
        assert_eq!((window.sum(), window.len()), (1, 1));
    }
}
