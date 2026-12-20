use std::collections::HashMap;
use std::fmt::Write as _;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use openremote_auth::certificate_fingerprint;
use openremote_proto::StateMachine;
use openremote_proto::ipc::{FailedReason, HostStatus};
use openremote_store::save;
use openremote_tailnet::{LocalApi, LocalApiConnector};
use openremote_transport::{Network, biometric_exporter, endpoint, peer_certificate};
use quinn::{Connection, Endpoint, ServerConfig};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::{JoinHandle, JoinSet};

use super::backends::BackendOp;
use super::conn::{Outgoing, accept_loop, spawn_connection};
use super::session::Attached;
use super::transfer::{discard, fetch, list_downloads, measure_downloads};
use super::{Inbound, PORT, Shared, blocking, publish, sleep_until, tailnet};
use crate::control::Reply;
use crate::machine::{ClipboardOp, ConnId, HostCommand, HostMachine, HostSignal, Save};
use crate::uploads::UploadOp;

pub(super) const CONFIG_FILE: &str = "host.toml";
pub(super) const APPROVED_FILE: &str = "approved-devices.json";
const DRAIN: Duration = Duration::from_secs(2);

struct Link {
    connection: Connection,
    outbox: mpsc::UnboundedSender<Outgoing>,
}

pub(super) struct Executor {
    shared: Arc<Shared>,
    api: Arc<LocalApi>,
    network: Arc<dyn Network>,
    server: ServerConfig,
    endpoints: Vec<(Endpoint, JoinHandle<()>)>,
    links: HashMap<ConnId, Link>,
    next_conn: u64,
    attached: Option<Attached>,
    replies: HashMap<u64, oneshot::Sender<Reply>>,
    pulls: HashMap<u64, oneshot::Sender<bool>>,
    next_ticket: u64,
    status: watch::Sender<HostStatus>,
    host_dir: PathBuf,
    app_version: String,
    tasks: JoinSet<()>,
    fetching: Option<JoinHandle<()>>,
}

impl Executor {
    pub(super) fn new(
        shared: Arc<Shared>,
        connector: Arc<dyn LocalApiConnector>,
        network: Arc<dyn Network>,
        server: ServerConfig,
        status: watch::Sender<HostStatus>,
        host_dir: PathBuf,
        app_version: String,
    ) -> Self {
        Self {
            shared,
            api: Arc::new(LocalApi::new(connector)),
            network,
            server,
            endpoints: Vec::new(),
            links: HashMap::new(),
            next_conn: 1,
            attached: None,
            replies: HashMap::new(),
            pulls: HashMap::new(),
            next_ticket: 1,
            status,
            host_dir,
            app_version,
            tasks: JoinSet::new(),
            fetching: None,
        }
    }

    fn ticket(&mut self) -> u64 {
        let ticket = self.next_ticket;
        self.next_ticket += 1;
        ticket
    }

    fn inbound(&mut self, inbound: Inbound) -> Option<HostSignal> {
        Some(match inbound {
            Inbound::Signal(signal) => signal,
            Inbound::Connected(connection) => {
                let conn = ConnId(self.next_conn);
                self.next_conn += 1;
                let remote = connection.remote_address();
                let device = peer_certificate(&connection).and_then(|der| certificate_fingerprint(&der).ok());
                let (Some(device), Ok(exporter)) = (device, biometric_exporter(&connection)) else {
                    connection.close(0_u32.into(), b"");
                    return None;
                };
                let outbox = spawn_connection(conn, connection.clone(), self.shared.clone());
                self.links.insert(conn, Link { connection, outbox });
                HostSignal::Accepted {
                    conn,
                    remote,
                    device,
                    exporter,
                }
            }
            Inbound::Closed(conn) => {
                self.links.remove(&conn);
                HostSignal::Closed(conn)
            }
            Inbound::Request { request, reply } => {
                let ticket = self.ticket();
                self.replies.insert(ticket, reply);
                let unix_s = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |elapsed| elapsed.as_secs());
                HostSignal::Control {
                    ticket,
                    request,
                    unix_s,
                }
            }
            Inbound::Pull { conn, pull, reply } => {
                let ticket = self.ticket();
                self.pulls.insert(ticket, reply);
                HostSignal::Pull { conn, ticket, pull }
            }
        })
    }

    fn execute(&mut self, command: HostCommand) -> bool {
        let shared = self.shared.clone();
        match command {
            HostCommand::Bind(addresses) => self.bind(&addresses),
            HostCommand::WatchTailnet => {
                self.tasks.spawn(tailnet::watch(self.api.clone(), shared));
            }
            HostCommand::WhoIs { conn, address } => {
                self.tasks
                    .spawn(tailnet::whois(self.api.clone(), shared, conn, address));
            }
            HostCommand::FetchDirectory(conn) => {
                self.tasks
                    .spawn(tailnet::fetch_directory(self.api.clone(), shared, conn));
            }
            HostCommand::Send { conn, message } => self.outgoing(conn, Outgoing::Message(Box::new(message))),
            HostCommand::Close(conn) => self.outgoing(conn, Outgoing::Close),
            HostCommand::Attach(attachment) => {
                if let Some(link) = self.links.get(&attachment.conn) {
                    let attached = Attached::new(&shared, attachment, &link.connection);
                    if let Some(old) = self.attached.replace(attached) {
                        old.detach(&shared);
                    }
                }
            }
            HostCommand::Detach => {
                if let Some(attached) = self.attached.take() {
                    attached.detach(&shared);
                }
            }
            HostCommand::Media(signal) => {
                if let Some(attached) = self.attached.as_ref() {
                    let _ = attached.media.send(signal);
                }
            }
            HostCommand::Event(event) => {
                if let Some(attached) = self.attached.as_ref() {
                    let _ = attached.events.send(event);
                }
            }
            HostCommand::Stream(op) => shared.backend(BackendOp::Stream(op)),
            HostCommand::System(op) => shared.backend(BackendOp::System(op)),
            HostCommand::Display(op) => shared.backend(BackendOp::Display(op)),
            HostCommand::Audio(on) => shared.backend(BackendOp::Audio(on)),
            HostCommand::Clipboard(op) => self.clipboard(op),
            HostCommand::Upload(op) => self.upload(op),
            HostCommand::Serve { ticket, allowed } => {
                if let Some(reply) = self.pulls.remove(&ticket) {
                    let _ = reply.send(allowed);
                }
            }
            HostCommand::Save(document) => self.save(&document),
            HostCommand::Reply { ticket, reply } => self.reply(ticket, reply),
            HostCommand::RunSetup { ticket, step } => {
                let (done, result) = oneshot::channel();
                shared.backend(BackendOp::Setup(step, done));
                if let Some(reply) = self.replies.remove(&ticket) {
                    self.tasks.spawn(async move {
                        let answer = match result.await {
                            Ok(Ok(())) => Reply::Done,
                            Ok(Err(error)) => failed(error.to_string()),
                            Err(_) => failed("the backend thread stopped".to_owned()),
                        };
                        let _ = reply.send(answer);
                    });
                }
            }
            HostCommand::Diagnostics { ticket } => {
                let text = self.diagnostics();
                self.reply(ticket, Reply::Diagnostics(text));
            }
            HostCommand::Status(status) => publish(&self.status, status),
            HostCommand::Exit => return false,
        }
        true
    }

    fn upload(&mut self, op: UploadOp) {
        let shared = self.shared.clone();
        match op {
            UploadOp::Measure { transfer_id, folder } => {
                self.tasks.spawn(measure_downloads(shared, transfer_id, folder));
            }
            UploadOp::List { transfer_id, folder } => {
                self.tasks.spawn(list_downloads(shared, transfer_id, folder));
            }
            UploadOp::MakeDir(path) => {
                self.tasks.spawn(async move {
                    let _ = blocking::spawn(&shared.clock, move || std::fs::create_dir_all(path)).await;
                });
            }
            UploadOp::Fetch { conn, request, path } => {
                let connection = self.links.get(&conn).map(|link| link.connection.clone());
                self.fetching = Some(tokio::spawn(fetch(shared, connection, conn, request, path)));
            }
            UploadOp::Discard(path) => {
                self.tasks.spawn(discard(shared, self.fetching.take(), path));
            }
        }
    }

    fn outgoing(&self, conn: ConnId, outgoing: Outgoing) {
        if let Some(link) = self.links.get(&conn) {
            let _ = link.outbox.send(outgoing);
        }
    }

    fn reply(&mut self, ticket: u64, reply: Reply) {
        if let Some(sender) = self.replies.remove(&ticket) {
            let _ = sender.send(reply);
        }
    }

    fn bind(&mut self, addresses: &[IpAddr]) {
        for (endpoint, task) in self.endpoints.drain(..) {
            task.abort();
            endpoint.close(0_u32.into(), b"");
        }
        for &address in addresses {
            let Ok(endpoint) = endpoint(
                &*self.network,
                SocketAddr::new(address, PORT),
                Some(self.server.clone()),
            ) else {
                continue;
            };
            let task = accept_loop(endpoint.clone(), self.shared.clone(), self.app_version.clone());
            self.endpoints.push((endpoint, task));
        }
    }

    fn clipboard(&self, op: ClipboardOp) {
        match op {
            ClipboardOp::Watch => self.shared.backend(BackendOp::WatchClipboard(true)),
            ClipboardOp::Unwatch => self.shared.backend(BackendOp::WatchClipboard(false)),
            ClipboardOp::Promise {
                conn,
                offer_id,
                formats,
            } => {
                if let Some(link) = self.links.get(&conn) {
                    self.shared.backend(BackendOp::Promise {
                        connection: link.connection.clone(),
                        offer_id,
                        formats,
                    });
                }
            }
        }
    }

    fn save(&self, document: &Save) {
        let _ = match document {
            Save::Config(config) => save(&self.host_dir.join(CONFIG_FILE), config),
            Save::Approved(approved) => save(&self.host_dir.join(APPROVED_FILE), approved),
        };
    }

    fn diagnostics(&self) -> String {
        let mut text = String::new();
        let _ = writeln!(text, "openremote host {}", self.app_version);
        let _ = writeln!(
            text,
            "connections {} endpoints {}",
            self.links.len(),
            self.endpoints.len()
        );
        text.push_str(&self.shared.rings.text());
        text
    }
}

fn failed(detail: String) -> Reply {
    Reply::Failed {
        reason: FailedReason::Internal,
        detail,
    }
}

pub(super) async fn drive(
    mut machine: HostMachine,
    mut executor: Executor,
    mut inbox: mpsc::UnboundedReceiver<Inbound>,
    journal: bool,
    backend_thread: std::thread::JoinHandle<()>,
) {
    let clock = executor.shared.clock.clone();
    let mut out = Vec::new();
    let mut next = Some(Inbound::Signal(HostSignal::Started { journal }));
    'running: loop {
        let inbound = if let Some(inbound) = next.take() {
            inbound
        } else {
            let deadline = machine.next_deadline();
            tokio::select! {
                inbound = inbox.recv() => match inbound {
                    Some(inbound) => inbound,
                    None => break,
                },
                () = sleep_until(&clock, deadline) => Inbound::Signal(HostSignal::Tick),
            }
        };
        let Some(signal) = executor.inbound(inbound) else {
            continue;
        };
        let now_us = clock.now_us();
        executor.shared.rings.host.lock().push(now_us, &signal);
        machine.handle(now_us, signal, &mut out);
        for command in out.drain(..) {
            if !executor.execute(command) {
                break 'running;
            }
        }
    }
    let _ = tokio::time::timeout(DRAIN, async {
        while !executor.links.is_empty() {
            let Some(inbound) = inbox.recv().await else {
                break;
            };
            if let Inbound::Closed(conn) = inbound {
                executor.links.remove(&conn);
            }
        }
    })
    .await;
    if let Some(attached) = executor.attached.take() {
        attached.detach(&executor.shared);
    }
    for (endpoint, task) in executor.endpoints.drain(..) {
        task.abort();
        endpoint.close(0_u32.into(), b"");
    }
    executor.tasks.abort_all();
    if let Some(fetching) = executor.fetching.take() {
        fetching.abort();
    }
    executor.shared.backend(BackendOp::Stop);
    drop(executor);
    let _ = blocking::spawn(&clock, move || backend_thread.join()).await;
}
