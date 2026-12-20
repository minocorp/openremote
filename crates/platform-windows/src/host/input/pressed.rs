use openremote_media::MouseButton;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Held {
    Key(u32),
    Button(MouseButton),
}

#[derive(Debug, Default)]
pub(crate) struct Pressed {
    held: Vec<Held>,
}

impl Pressed {
    pub(crate) fn update(&mut self, held: Held, down: bool) {
        self.held.retain(|candidate| *candidate != held);
        if down {
            self.held.push(held);
        }
    }

    pub(crate) fn release_all(&mut self) -> Vec<Held> {
        let mut released = std::mem::take(&mut self.held);
        released.reverse();
        released
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHIFT: Held = Held::Key(0x0007_00e1);
    const A: Held = Held::Key(0x0007_0004);
    const LEFT: Held = Held::Button(MouseButton::Left);

    #[test]
    fn everything_still_held_is_released_last_pressed_first() {
        let mut pressed = Pressed::default();
        pressed.update(SHIFT, true);
        pressed.update(LEFT, true);
        pressed.update(A, true);
        assert_eq!(pressed.release_all(), [A, LEFT, SHIFT]);
        assert_eq!(pressed.release_all(), []);
    }

    #[test]
    fn repeated_presses_are_held_once_and_a_release_forgets_them() {
        let mut pressed = Pressed::default();
        for _ in 0..3 {
            pressed.update(A, true);
        }
        pressed.update(SHIFT, true);
        pressed.update(SHIFT, false);
        pressed.update(LEFT, false);
        assert_eq!(pressed.release_all(), [A]);
    }
}
