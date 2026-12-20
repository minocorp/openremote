pub trait StateMachine {
    type Event;
    type Action;

    fn handle(&mut self, now_us: u64, event: Self::Event, out: &mut Vec<Self::Action>);

    fn next_deadline(&self) -> Option<u64>;
}
