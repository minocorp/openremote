use std::{collections::HashMap, io, path::PathBuf, time::Duration};

use openremote_ipc::IpcTransport;
use openremote_platform_windows::{
    AgentClients, AgentPipe, connect_agent, launch_agent, monotonic_us, send_secure_attention,
};
use openremote_proto::StateMachine;
use tokio::{sync::mpsc, task::AbortHandle};

use crate::{
    arrival::connected_agent,
    error::HostdError,
    relay::{Backends, Relay},
    supervisor::{Action, Event, Supervisor},
};

pub(super) type AgentEvent = Event<AgentClients>;

struct Agents {
    relay: Relay,
    program: PathBuf,
    reports: mpsc::UnboundedSender<AgentEvent>,
    running: HashMap<u64, AbortHandle>,
}

pub(super) async fn supervise(
    relay: Relay,
    program: PathBuf,
    mut sessions: mpsc::UnboundedReceiver<AgentEvent>,
) {
    let (reports, mut reported) = mpsc::unbounded_channel();
    let mut agents = Agents {
        relay,
        program,
        reports,
        running: HashMap::new(),
    };
    let mut machine = Supervisor::default();
    loop {
        let event = tokio::select! {
            Some(event) = sessions.recv() => event,
            Some(event) = reported.recv() => event,
            () = until(machine.next_deadline()) => Event::Tick,
            else => return,
        };
        let mut actions = Vec::new();
        machine.handle(monotonic_us(), event, &mut actions);
        for action in actions {
            agents.perform(action).await;
        }
    }
}

impl Agents {
    async fn perform(&mut self, action: Action<AgentClients>) {
        match action {
            Action::Launch { launch, session } => {
                let task = run_agent(launch, session, self.program.clone(), self.reports.clone());
                self.running.insert(launch, tokio::spawn(task).abort_handle());
            }
            Action::Stop { launch } => {
                if let Some(task) = self.running.remove(&launch) {
                    task.abort();
                }
            }
            Action::Attach(clients) => {
                let relay = self.relay.clone();
                tokio::task::spawn_blocking(move || relay.attach(backends(clients)))
                    .await
                    .ok();
            }
            Action::Detach => {
                let relay = self.relay.clone();
                tokio::task::spawn_blocking(move || relay.detach()).await.ok();
            }
        }
    }
}

async fn until(deadline_us: Option<u64>) {
    match deadline_us {
        Some(deadline_us) => {
            tokio::time::sleep(Duration::from_micros(deadline_us.saturating_sub(monotonic_us()))).await;
        }
        None => std::future::pending().await,
    }
}

async fn run_agent(launch: u64, session: u32, program: PathBuf, reports: mpsc::UnboundedSender<AgentEvent>) {
    if let Err(error) = attend(launch, session, &program, &reports).await {
        tracing::warn!(%error, session, "the agent left");
    }
    reports.send(Event::Exited { launch }).ok();
}

async fn attend(
    launch: u64,
    session: u32,
    program: &std::path::Path,
    reports: &mpsc::UnboundedSender<AgentEvent>,
) -> Result<(), HostdError> {
    let mut listener = AgentPipe { session_id: session }.listen().await?;
    let process = launch_agent(program, session).map_err(HostdError::platform)?;
    let exited = async { process.exited().await.map_err(io::Error::other) };
    let stream = connected_agent(&mut listener, exited).await?;
    let (clients, link) = connect_agent(stream, send_secure_attention).await?;
    reports
        .send(Event::Connected {
            launch,
            agent: clients,
        })
        .ok();
    link.await.unwrap_or(Ok(()))?;
    Ok(())
}

fn backends(clients: AgentClients) -> Backends {
    Backends {
        stream: Box::new(clients.stream),
        input: Box::new(clients.input),
        displays: Box::new(clients.display),
        audio: Box::new(clients.audio),
        clipboard: Box::new(clients.clipboard),
        system: Box::new(clients.system),
    }
}
