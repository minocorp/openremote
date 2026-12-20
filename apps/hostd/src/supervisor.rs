use std::marker::PhantomData;

use openremote_proto::StateMachine;

const CONNECT_WAIT_US: u64 = 15_000_000;
const RELAUNCH_DELAY_US: u64 = 2_000_000;

#[derive(Debug)]
pub(crate) enum Event<A> {
    Console(Option<u32>),
    SignedInOrOut { session: u32 },
    Connected { launch: u64, agent: A },
    Exited { launch: u64 },
    Tick,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Action<A> {
    Launch { launch: u64, session: u32 },
    Stop { launch: u64 },
    Attach(A),
    Detach,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Connecting { deadline_us: u64 },
    Attached,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Agent {
    launch: u64,
    session: u32,
    phase: Phase,
}

#[derive(Debug)]
pub(crate) struct Supervisor<A> {
    console: Option<u32>,
    agent: Option<Agent>,
    relaunch_at_us: Option<u64>,
    launches: u64,
    agents: PhantomData<fn(A)>,
}

impl<A> Default for Supervisor<A> {
    fn default() -> Self {
        Self {
            console: None,
            agent: None,
            relaunch_at_us: None,
            launches: 0,
            agents: PhantomData,
        }
    }
}

impl<A> StateMachine for Supervisor<A> {
    type Event = Event<A>;
    type Action = Action<A>;

    fn handle(&mut self, now_us: u64, event: Event<A>, out: &mut Vec<Action<A>>) {
        match event {
            Event::Console(console) => self.relaunch_in(now_us, console, out),
            Event::SignedInOrOut { session } => self.signed_in_or_out(now_us, session, out),
            Event::Connected { launch, agent } => self.connected(launch, agent, out),
            Event::Exited { launch } => self.exited(now_us, launch, out),
            Event::Tick => self.tick(now_us, out),
        }
    }

    fn next_deadline(&self) -> Option<u64> {
        let connecting = self.agent.and_then(|agent| match agent.phase {
            Phase::Connecting { deadline_us } => Some(deadline_us),
            Phase::Attached => None,
        });
        connecting.into_iter().chain(self.relaunch_at_us).min()
    }
}

impl<A> Supervisor<A> {
    fn relaunch_in(&mut self, now_us: u64, console: Option<u32>, out: &mut Vec<Action<A>>) {
        self.console = console;
        self.relaunch_at_us = None;
        if let Some(agent) = self.agent.take() {
            stop(agent, out);
        }
        self.launch(now_us, out);
    }

    fn signed_in_or_out(&mut self, now_us: u64, session: u32, out: &mut Vec<Action<A>>) {
        if self.console == Some(session) {
            self.relaunch_in(now_us, Some(session), out);
        }
    }

    fn connected(&mut self, launch: u64, connected: A, out: &mut Vec<Action<A>>) {
        match self.agent.as_mut().filter(|agent| agent.launch == launch) {
            Some(agent) if agent.phase == Phase::Attached => {}
            Some(agent) => {
                agent.phase = Phase::Attached;
                out.push(Action::Attach(connected));
            }
            None => out.push(Action::Stop { launch }),
        }
    }

    fn exited(&mut self, now_us: u64, launch: u64, out: &mut Vec<Action<A>>) {
        match self.agent {
            Some(agent) if agent.launch == launch => {
                self.agent = None;
                stop(agent, out);
                self.relaunch_at_us = Some(now_us + RELAUNCH_DELAY_US);
            }
            _ => out.push(Action::Stop { launch }),
        }
    }

    fn tick(&mut self, now_us: u64, out: &mut Vec<Action<A>>) {
        if let Some(agent) = self.agent
            && matches!(agent.phase, Phase::Connecting { deadline_us } if deadline_us <= now_us)
        {
            self.agent = None;
            stop(agent, out);
            self.relaunch_at_us = Some(now_us + RELAUNCH_DELAY_US);
        }
        if self.relaunch_at_us.is_some_and(|at_us| at_us <= now_us) {
            self.relaunch_at_us = None;
            self.launch(now_us, out);
        }
    }

    fn launch(&mut self, now_us: u64, out: &mut Vec<Action<A>>) {
        let Some(session) = self.console else { return };
        if self.agent.is_some() || self.relaunch_at_us.is_some() {
            return;
        }
        self.launches += 1;
        let launch = self.launches;
        self.agent = Some(Agent {
            launch,
            session,
            phase: Phase::Connecting {
                deadline_us: now_us + CONNECT_WAIT_US,
            },
        });
        out.push(Action::Launch { launch, session });
    }
}

fn stop<A>(agent: Agent, out: &mut Vec<Action<A>>) {
    if agent.phase == Phase::Attached {
        out.push(Action::Detach);
    }
    out.push(Action::Stop { launch: agent.launch });
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use openremote_testkit::{FakeClock, Harness};

    use super::*;

    type Agents = Harness<Supervisor<&'static str>>;

    fn supervisor() -> Agents {
        Harness::new(Supervisor::default(), FakeClock::default(), |_| Event::Tick)
    }

    fn launch(launch: u64, session: u32) -> Action<&'static str> {
        Action::Launch { launch, session }
    }

    fn stop_launch(launch: u64) -> Action<&'static str> {
        Action::Stop { launch }
    }

    fn timed(actions: Vec<(u64, Action<&'static str>)>) -> Vec<Action<&'static str>> {
        actions.into_iter().map(|(_, action)| action).collect()
    }

    fn attached_in(session: u32) -> Agents {
        let mut agents = supervisor();
        assert_eq!(agents.feed(Event::Console(Some(session))), [launch(1, session)]);
        assert_eq!(
            agents.feed(Event::Connected {
                launch: 1,
                agent: "first"
            }),
            [Action::Attach("first")]
        );
        agents
    }

    #[test]
    fn an_agent_is_launched_in_the_console_session_and_attached_when_it_connects() {
        let agents = attached_in(1);
        assert_eq!(agents.machine().next_deadline(), None);
    }

    #[test]
    fn without_a_console_session_nothing_is_launched() {
        let mut agents = supervisor();
        assert_eq!(agents.feed(Event::Console(None)), []);
        assert_eq!(timed(agents.advance(Duration::from_secs(60))), []);
    }

    #[test]
    fn a_console_connect_relaunches_the_agent_even_in_the_same_session() {
        let mut agents = attached_in(1);
        assert_eq!(
            agents.feed(Event::Console(Some(1))),
            [Action::Detach, stop_launch(1), launch(2, 1)]
        );
    }

    #[test]
    fn signing_in_or_out_of_the_console_session_relaunches_the_agent() {
        let mut agents = attached_in(1);
        assert_eq!(
            agents.feed(Event::SignedInOrOut { session: 1 }),
            [Action::Detach, stop_launch(1), launch(2, 1)]
        );
    }

    #[test]
    fn signing_in_or_out_of_another_session_leaves_the_agent_alone() {
        let mut agents = attached_in(1);
        assert_eq!(agents.feed(Event::SignedInOrOut { session: 3 }), []);
        let mut idle = supervisor();
        assert_eq!(idle.feed(Event::SignedInOrOut { session: 1 }), []);
    }

    #[test]
    fn a_session_switch_moves_the_agent_to_the_new_console_session() {
        let mut agents = attached_in(1);
        assert_eq!(
            agents.feed(Event::Console(Some(2))),
            [Action::Detach, stop_launch(1), launch(2, 2)]
        );
        assert_eq!(
            agents.feed(Event::Connected {
                launch: 2,
                agent: "second"
            }),
            [Action::Attach("second")]
        );
    }

    #[test]
    fn losing_the_console_stops_the_agent_until_a_session_returns() {
        let mut agents = attached_in(1);
        assert_eq!(
            agents.feed(Event::Console(None)),
            [Action::Detach, stop_launch(1)]
        );
        assert_eq!(timed(agents.advance(Duration::from_secs(60))), []);
        assert_eq!(agents.feed(Event::Console(Some(3))), [launch(2, 3)]);
    }

    #[test]
    fn an_agent_that_exits_is_detached_and_relaunched_after_a_pause() {
        let mut agents = attached_in(1);
        assert_eq!(
            agents.feed(Event::Exited { launch: 1 }),
            [Action::Detach, stop_launch(1)]
        );
        assert_eq!(timed(agents.advance(Duration::from_millis(1_999))), []);
        assert_eq!(timed(agents.advance(Duration::from_millis(1))), [launch(2, 1)]);
    }

    #[test]
    fn an_agent_that_never_connects_is_stopped_and_tried_again() {
        let mut agents = supervisor();
        assert_eq!(agents.feed(Event::Console(Some(1))), [launch(1, 1)]);
        assert_eq!(timed(agents.advance(Duration::from_secs(15))), [stop_launch(1)]);
        assert_eq!(timed(agents.advance(Duration::from_secs(2))), [launch(2, 1)]);
    }

    #[test]
    fn an_agent_that_fails_before_connecting_is_tried_again_without_a_detach() {
        let mut agents = supervisor();
        agents.feed(Event::Console(Some(1)));
        assert_eq!(agents.feed(Event::Exited { launch: 1 }), [stop_launch(1)]);
        assert_eq!(timed(agents.advance(Duration::from_secs(2))), [launch(2, 1)]);
    }

    #[test]
    fn a_session_switch_during_the_pause_launches_at_once() {
        let mut agents = attached_in(1);
        agents.feed(Event::Exited { launch: 1 });
        assert_eq!(agents.feed(Event::Console(Some(2))), [launch(2, 2)]);
        assert_eq!(timed(agents.advance(Duration::from_secs(5))), []);
    }

    #[test]
    fn a_late_connection_from_a_replaced_launch_is_stopped_not_attached() {
        let mut agents = supervisor();
        agents.feed(Event::Console(Some(1)));
        assert_eq!(
            agents.feed(Event::Console(Some(2))),
            [stop_launch(1), launch(2, 2)]
        );
        assert_eq!(
            agents.feed(Event::Connected {
                launch: 1,
                agent: "stale"
            }),
            [stop_launch(1)]
        );
    }

    #[test]
    fn an_exit_from_a_replaced_launch_leaves_the_current_agent_alone() {
        let mut agents = attached_in(1);
        agents.feed(Event::Console(Some(2)));
        assert_eq!(agents.feed(Event::Exited { launch: 1 }), [stop_launch(1)]);
        assert_eq!(
            agents.feed(Event::Connected {
                launch: 2,
                agent: "second"
            }),
            [Action::Attach("second")]
        );
    }

    #[test]
    fn a_repeated_connection_from_the_attached_launch_changes_nothing() {
        let mut agents = attached_in(1);
        assert_eq!(
            agents.feed(Event::Connected {
                launch: 1,
                agent: "again"
            }),
            []
        );
    }
}
