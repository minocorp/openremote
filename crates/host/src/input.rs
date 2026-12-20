use std::collections::BTreeSet;

use openremote_media::{CallError, ClipboardData, HostInput, InputPolicy, PointerAt, RepeatPolicy};
use openremote_proto::StateMachine;
use openremote_proto::datagram::PointerMove;
use openremote_proto::wire::{InputEvent, input_event};

const MODIFIERS: u32 = 0x0007_00E0;
const CAPS_LOCK: u32 = 0x0007_0039;
const LANG1: u32 = 0x0007_0090;
const LANG2: u32 = 0x0007_0091;
const RESTORE_US: u64 = 1_000_000;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum InputSignal {
    Event(InputEvent),
    Pointer(PointerMove),
    Typed(Result<(), CallError>),
    Pasted(Result<Vec<ClipboardData>, CallError>),
    Detach,
    Tick,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum InputCommand {
    Inject(HostInput),
    TypeText(String),
    PasteText { text: String, save: bool },
    RestoreClipboard(Vec<ClipboardData>),
    ReleaseAll,
    SecureAttention,
    Applied(u32),
}

#[derive(Debug, Clone, Copy)]
struct Repeat {
    usage: u32,
    at_us: u64,
    interval_us: u64,
}

#[derive(Debug)]
enum Awaiting {
    Typing(String),
    Pasting { save: bool },
}

#[derive(Debug)]
struct Restore {
    at_us: u64,
    saved: Vec<ClipboardData>,
}

#[derive(Debug)]
pub(crate) struct InputMachine {
    control: bool,
    policy: InputPolicy,
    applied: u32,
    pressed: BTreeSet<u32>,
    repeat: Option<Repeat>,
    awaiting: Option<Awaiting>,
    restore: Option<Restore>,
}

impl InputMachine {
    pub(crate) fn new(control: bool, policy: InputPolicy, applied: u32) -> Self {
        Self {
            control,
            policy,
            applied,
            pressed: BTreeSet::new(),
            repeat: None,
            awaiting: None,
            restore: None,
        }
    }

    fn event(&mut self, now_us: u64, event: InputEvent, out: &mut Vec<InputCommand>) {
        let Some(kind) = event.event else {
            return;
        };
        match kind {
            input_event::Event::Key(key) => {
                self.reconcile(key.held_modifiers, key.usage, out);
                self.key(now_us, key.usage, key.down, out);
            }
            input_event::Event::Button(button) => {
                if let Ok(input) = HostInput::try_from(&button) {
                    at(input, out);
                }
            }
            input_event::Event::Scroll(scroll) => {
                if let Ok(input) = HostInput::try_from(&scroll) {
                    at(input, out);
                }
            }
            input_event::Event::Text(text) => {
                self.awaiting = Some(Awaiting::Typing(text.utf8.clone()));
                out.push(InputCommand::TypeText(text.utf8));
            }
            input_event::Event::ReleaseAll(_) => self.release(out),
            input_event::Event::SecureAttention(_) => out.push(InputCommand::SecureAttention),
        }
        self.applied(event.seq, out);
    }

    fn applied(&mut self, seq: u32, out: &mut Vec<InputCommand>) {
        self.applied = self.applied.max(seq);
        out.push(InputCommand::Applied(self.applied));
    }

    fn key(&mut self, now_us: u64, usage: u32, down: bool, out: &mut Vec<InputCommand>) {
        if down {
            self.pressed.insert(usage);
        } else {
            self.pressed.remove(&usage);
        }
        out.push(InputCommand::Inject(HostInput::Key { usage, down }));
        if let RepeatPolicy::HostGenerates {
            delay_ms,
            interval_ms,
        } = self.policy.repeat
            && down
            && repeats(usage)
        {
            self.repeat = Some(Repeat {
                usage,
                at_us: now_us + u64::from(delay_ms) * 1_000,
                interval_us: u64::from(interval_ms).max(1) * 1_000,
            });
        } else if !down && self.repeat.is_some_and(|repeat| repeat.usage == usage) {
            self.repeat = None;
        }
    }

    fn reconcile(&mut self, held: u32, own: u32, out: &mut Vec<InputCommand>) {
        for bit in 0..8 {
            let usage = MODIFIERS + bit;
            let viewer = held & (1 << bit) != 0;
            if usage != own && viewer != self.pressed.contains(&usage) {
                if viewer {
                    self.pressed.insert(usage);
                } else {
                    self.pressed.remove(&usage);
                }
                out.push(InputCommand::Inject(HostInput::Key { usage, down: viewer }));
            }
        }
    }

    fn pointer(&mut self, pointer: &PointerMove, out: &mut Vec<InputCommand>) {
        if pointer.seq < self.applied {
            return;
        }
        out.push(InputCommand::Inject(HostInput::PointerMove(PointerAt {
            display: u32::from(pointer.display),
            x: pointer.x,
            y: pointer.y,
        })));
        self.applied(pointer.seq, out);
    }

    fn typed(&mut self, result: &Result<(), CallError>, out: &mut Vec<InputCommand>) {
        let Some(Awaiting::Typing(text)) = self.awaiting.take() else {
            return;
        };
        if *result == Err(CallError::Unsupported) {
            let save = self.restore.is_none();
            self.awaiting = Some(Awaiting::Pasting { save });
            out.push(InputCommand::PasteText { text, save });
        }
    }

    fn pasted(
        &mut self,
        now_us: u64,
        result: Result<Vec<ClipboardData>, CallError>,
        out: &mut Vec<InputCommand>,
    ) {
        let Some(Awaiting::Pasting { save }) = self.awaiting.take() else {
            return;
        };
        let Ok(saved) = result else {
            return;
        };
        let shortcut = self.policy.paste_shortcut.clone();
        for &usage in &shortcut {
            out.push(InputCommand::Inject(HostInput::Key { usage, down: true }));
        }
        for &usage in shortcut.iter().rev() {
            out.push(InputCommand::Inject(HostInput::Key { usage, down: false }));
        }
        let at_us = now_us + RESTORE_US;
        match (self.restore.as_mut(), save) {
            (_, true) => self.restore = Some(Restore { at_us, saved }),
            (Some(restore), false) => restore.at_us = at_us,
            (None, false) => {}
        }
    }

    fn release(&mut self, out: &mut Vec<InputCommand>) {
        self.repeat = None;
        self.pressed.clear();
        out.push(InputCommand::ReleaseAll);
    }

    fn tick(&mut self, now_us: u64, out: &mut Vec<InputCommand>) {
        if let Some(repeat) = self.repeat.as_mut()
            && now_us >= repeat.at_us
        {
            repeat.at_us = now_us + repeat.interval_us;
            out.push(InputCommand::Inject(HostInput::Key {
                usage: repeat.usage,
                down: true,
            }));
        }
        if self
            .restore
            .as_ref()
            .is_some_and(|restore| now_us >= restore.at_us)
        {
            self.restore_now(out);
        }
    }

    fn restore_now(&mut self, out: &mut Vec<InputCommand>) {
        if let Some(restore) = self.restore.take() {
            out.push(InputCommand::RestoreClipboard(restore.saved));
        }
    }
}

fn at(input: HostInput, out: &mut Vec<InputCommand>) {
    if let HostInput::Button { at, .. } | HostInput::Scroll { at, .. } = input {
        out.push(InputCommand::Inject(HostInput::PointerMove(at)));
    }
    out.push(InputCommand::Inject(input));
}

const fn repeats(usage: u32) -> bool {
    !matches!(usage, MODIFIERS..=0x0007_00E7 | CAPS_LOCK | LANG1 | LANG2)
}

impl StateMachine for InputMachine {
    type Event = InputSignal;
    type Action = InputCommand;

    fn handle(&mut self, now_us: u64, signal: InputSignal, out: &mut Vec<InputCommand>) {
        match signal {
            InputSignal::Detach => {
                self.release(out);
                self.restore_now(out);
            }
            InputSignal::Tick => self.tick(now_us, out),
            _ if !self.control => {}
            InputSignal::Event(event) => self.event(now_us, event, out),
            InputSignal::Pointer(pointer) => self.pointer(&pointer, out),
            InputSignal::Typed(result) => self.typed(&result, out),
            InputSignal::Pasted(result) => self.pasted(now_us, result, out),
        }
    }

    fn next_deadline(&self) -> Option<u64> {
        let repeat = self.repeat.map(|repeat| repeat.at_us);
        let restore = self.restore.as_ref().map(|restore| restore.at_us);
        repeat.into_iter().chain(restore).min()
    }
}

#[cfg(test)]
mod tests {
    use openremote_media::{MouseButton, ScrollPhase, ScrollUnit};
    use openremote_proto::wire::{
        Button, ButtonKind, Key, PointerPosition, ReleaseAll, Scroll, SecureAttention, Text,
    };
    use openremote_testkit::{FakeClock, Harness};

    use super::*;

    const A: u32 = 0x0007_0004;
    const LEFT_CTRL: u32 = 0x0007_00E0;
    const LEFT_SHIFT: u32 = 0x0007_00E1;
    const LEFT_GUI: u32 = 0x0007_00E3;
    const V: u32 = 0x0007_0019;

    fn policy(repeat: RepeatPolicy) -> InputPolicy {
        InputPolicy {
            repeat,
            paste_shortcut: vec![LEFT_GUI, V],
        }
    }

    fn generated() -> RepeatPolicy {
        RepeatPolicy::HostGenerates {
            delay_ms: 500,
            interval_ms: 40,
        }
    }

    fn machine(control: bool, applied: u32) -> Harness<InputMachine> {
        Harness::new(
            InputMachine::new(control, policy(generated()), applied),
            FakeClock::starting_at(0),
            |_| InputSignal::Tick,
        )
    }

    fn event(seq: u32, event: input_event::Event) -> InputSignal {
        InputSignal::Event(InputEvent {
            seq,
            event: Some(event),
        })
    }

    fn key(seq: u32, usage: u32, down: bool, held_modifiers: u32) -> InputSignal {
        event(
            seq,
            input_event::Event::Key(Key {
                usage,
                down,
                held_modifiers,
            }),
        )
    }

    fn pointer(seq: u32) -> InputSignal {
        InputSignal::Pointer(PointerMove {
            display: 1,
            seq,
            x: 100,
            y: 200,
        })
    }

    fn inject(usage: u32, down: bool) -> InputCommand {
        InputCommand::Inject(HostInput::Key { usage, down })
    }

    fn at() -> PointerAt {
        PointerAt {
            display: 1,
            x: 300,
            y: 400,
        }
    }

    fn position() -> PointerPosition {
        PointerPosition {
            display: 1,
            x: 300,
            y: 400,
        }
    }

    fn text(seq: u32, utf8: &str) -> InputSignal {
        event(
            seq,
            input_event::Event::Text(Text {
                utf8: utf8.to_owned(),
            }),
        )
    }

    fn ticks(harness: &mut Harness<InputMachine>, by_ms: u64) -> Vec<InputCommand> {
        harness
            .advance(std::time::Duration::from_millis(by_ms))
            .into_iter()
            .map(|(_, command)| command)
            .collect()
    }

    #[test]
    fn a_view_session_discards_input_but_still_releases_on_detach() {
        let mut input = machine(false, 0);
        for signal in [
            key(1, A, true, 0),
            pointer(2),
            text(3, "hi"),
            event(4, input_event::Event::ReleaseAll(ReleaseAll {})),
        ] {
            assert_eq!(input.feed(signal), []);
        }
        assert_eq!(input.feed(InputSignal::Detach), [InputCommand::ReleaseAll]);
    }

    #[test]
    fn pointer_moves_older_than_the_newest_applied_input_are_dropped() {
        let mut input = machine(true, 0);
        assert_eq!(
            input.feed(key(5, A, true, 0)),
            [inject(A, true), InputCommand::Applied(5)]
        );
        assert_eq!(input.feed(pointer(4)), []);
        assert_eq!(
            input.feed(pointer(6)),
            [
                InputCommand::Inject(HostInput::PointerMove(PointerAt {
                    display: 1,
                    x: 100,
                    y: 200
                })),
                InputCommand::Applied(6)
            ]
        );
        assert_eq!(input.feed(pointer(5)), []);
    }

    #[test]
    fn a_resumed_connection_continues_the_sequence() {
        let mut input = machine(true, 41);
        assert_eq!(input.feed(pointer(40)), []);
        assert_eq!(input.feed(pointer(42)).last(), Some(&InputCommand::Applied(42)));
    }

    #[test]
    fn buttons_and_scrolls_move_the_pointer_before_they_apply() {
        let mut input = machine(true, 0);
        let button = event(
            1,
            input_event::Event::Button(Button {
                button: ButtonKind::Left.into(),
                down: true,
                at: Some(position()),
            }),
        );
        assert_eq!(
            input.feed(button),
            [
                InputCommand::Inject(HostInput::PointerMove(at())),
                InputCommand::Inject(HostInput::Button {
                    button: MouseButton::Left,
                    down: true,
                    at: at()
                }),
                InputCommand::Applied(1)
            ]
        );
        let scroll = event(
            2,
            input_event::Event::Scroll(Scroll {
                dx: 0,
                dy: 120,
                unit: openremote_proto::wire::ScrollUnit::Line.into(),
                phase: 0,
                at: Some(position()),
            }),
        );
        let out = input.feed(scroll);
        assert_eq!(out[0], InputCommand::Inject(HostInput::PointerMove(at())));
        assert!(matches!(
            out[1],
            InputCommand::Inject(HostInput::Scroll {
                dy: 120,
                unit: ScrollUnit::Line,
                phase: ScrollPhase::None,
                ..
            })
        ));
    }

    #[test]
    fn held_modifiers_reconcile_the_host_before_the_key_applies() {
        let mut input = machine(true, 0);
        let shift = 1 << 1;
        assert_eq!(
            input.feed(key(1, A, true, shift)),
            [
                inject(LEFT_SHIFT, true),
                inject(A, true),
                InputCommand::Applied(1)
            ]
        );
        assert_eq!(
            input.feed(key(2, A, false, 0)),
            [
                inject(LEFT_SHIFT, false),
                inject(A, false),
                InputCommand::Applied(2)
            ]
        );
        assert_eq!(
            input.feed(key(3, LEFT_CTRL, true, 1)),
            [inject(LEFT_CTRL, true), InputCommand::Applied(3)]
        );
        assert_eq!(
            input.feed(key(4, A, true, 1)),
            [inject(A, true), InputCommand::Applied(4)]
        );
    }

    #[test]
    fn the_host_repeats_held_keys_by_the_os_delay_and_interval() {
        let mut input = machine(true, 0);
        input.feed(key(1, A, true, 0));
        assert_eq!(ticks(&mut input, 499), []);
        assert_eq!(ticks(&mut input, 1), [inject(A, true)]);
        assert_eq!(ticks(&mut input, 40), [inject(A, true)]);
        input.feed(key(2, A, false, 0));
        assert_eq!(ticks(&mut input, 1_000), []);
    }

    #[test]
    fn modifiers_caps_lock_and_input_source_keys_never_repeat() {
        for usage in [LEFT_SHIFT, CAPS_LOCK, LANG1, LANG2] {
            let mut input = machine(true, 0);
            input.feed(key(1, usage, true, 0));
            assert_eq!(input.machine().next_deadline(), None, "{usage:#x}");
        }
    }

    #[test]
    fn a_host_os_that_repeats_by_itself_gets_no_repeats() {
        let mut input = Harness::new(
            InputMachine::new(true, policy(RepeatPolicy::OsGenerates), 0),
            FakeClock::starting_at(0),
            |_| InputSignal::Tick,
        );
        input.feed(key(1, A, true, 0));
        assert_eq!(input.machine().next_deadline(), None);
    }

    #[test]
    fn text_is_typed_and_falls_back_to_pasting_and_restores_the_clipboard_a_second_later() {
        let mut input = machine(true, 0);
        assert_eq!(
            input.feed(text(1, "한")),
            [InputCommand::TypeText("한".to_owned()), InputCommand::Applied(1)]
        );
        assert_eq!(
            input.feed(InputSignal::Typed(Err(CallError::Unsupported))),
            [InputCommand::PasteText {
                text: "한".to_owned(),
                save: true
            }]
        );
        let saved = vec![ClipboardData::Text("before".to_owned())];
        assert_eq!(
            input.feed(InputSignal::Pasted(Ok(saved.clone()))),
            [
                inject(LEFT_GUI, true),
                inject(V, true),
                inject(V, false),
                inject(LEFT_GUI, false)
            ]
        );
        assert_eq!(ticks(&mut input, 500), []);
        input.feed(text(2, "글"));
        let out = input.feed(InputSignal::Typed(Err(CallError::Unsupported)));
        assert_eq!(
            out,
            [InputCommand::PasteText {
                text: "글".to_owned(),
                save: false
            }]
        );
        input.feed(InputSignal::Pasted(Ok(Vec::new())));
        assert_eq!(ticks(&mut input, 999), []);
        assert_eq!(ticks(&mut input, 1), [InputCommand::RestoreClipboard(saved)]);
    }

    #[test]
    fn typed_text_that_succeeds_or_fails_otherwise_is_not_pasted() {
        for result in [Ok(()), Err(CallError::Failed("busy".to_owned()))] {
            let mut input = machine(true, 0);
            input.feed(text(1, "a"));
            assert_eq!(input.feed(InputSignal::Typed(result)), []);
        }
    }

    #[test]
    fn a_failed_clipboard_swap_drops_the_text() {
        let mut input = machine(true, 0);
        input.feed(text(1, "a"));
        input.feed(InputSignal::Typed(Err(CallError::Unsupported)));
        assert_eq!(input.feed(InputSignal::Pasted(Err(CallError::Unsupported))), []);
        assert_eq!(input.machine().next_deadline(), None);
    }

    #[test]
    fn release_all_and_secure_attention_pass_through() {
        let mut input = machine(true, 0);
        input.feed(key(1, A, true, 0));
        assert_eq!(
            input.feed(event(2, input_event::Event::ReleaseAll(ReleaseAll {}))),
            [InputCommand::ReleaseAll, InputCommand::Applied(2)]
        );
        assert_eq!(input.machine().next_deadline(), None);
        assert_eq!(
            input.feed(event(3, input_event::Event::SecureAttention(SecureAttention {}))),
            [InputCommand::SecureAttention, InputCommand::Applied(3)]
        );
    }

    #[test]
    fn detaching_releases_everything_and_restores_the_clipboard_at_once() {
        let mut input = machine(true, 0);
        input.feed(text(1, "a"));
        input.feed(InputSignal::Typed(Err(CallError::Unsupported)));
        let saved = vec![ClipboardData::Html("<b>x</b>".to_owned())];
        input.feed(InputSignal::Pasted(Ok(saved.clone())));
        assert_eq!(
            input.feed(InputSignal::Detach),
            [InputCommand::ReleaseAll, InputCommand::RestoreClipboard(saved)]
        );
    }
}
