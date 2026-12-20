#[derive(Debug)]
pub(crate) struct Latest<T>(Option<T>);

impl<T> Default for Latest<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: PartialEq + Clone> Latest<T> {
    pub(crate) fn fresh(&mut self, value: T) -> Option<T> {
        if self.0.as_ref() == Some(&value) {
            return None;
        }
        self.0 = Some(value.clone());
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_value_and_every_change_are_fresh_but_repeats_are_not() {
        let mut latest = Latest::default();
        assert_eq!(latest.fresh(1), Some(1));
        assert_eq!(latest.fresh(1), None);
        assert_eq!(latest.fresh(2), Some(2));
        assert_eq!(latest.fresh(1), Some(1));
    }
}
