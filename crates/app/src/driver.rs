use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::net::SocketAddr;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;

use bytes::Bytes;
use futures::StreamExt;
use openremote_auth::{BiometricKey, Fingerprint};
use openremote_media::{AudioOutputFactory, ClipboardData, Clock};
use openremote_proto::ipc::app_message;
use openremote_proto::{StateMachine, ui};
use openremote_store::{Document, Paths, StoreError, save, write_atomic};
use openremote_tailnet::LocalApi;
use openremote_viewer::{
    Command, Connector, HostRecord, IdentitySource, KnownHosts, Network, ProbeOutcome, Prober, SessionConfig,
    SessionDeps, SessionHandle, ViewerInfo, WatchHandle, WatchUpdate,
};
use parking_lot::{Mutex, RwLock};
use tokio::sync::{mpsc, oneshot};
use tokio::task::{JoinHandle, JoinSet};

use crate::app::{Action, App, Event};
use crate::diagnostics::{self, Report};
use crate::error::HostControlError;
use crate::host_control::{HostConnection, HostConnector, HostControl};
use crate::platform::{ClipboardFactory, WallClock};
use crate::publish::Publisher;
use crate::settings::ViewerSettings;
use crate::surroundings::Survey;

const LOG_CAPACITY: usize = 512;

pub(crate) type Sink = Arc<dyn Fn(ui::FromCore) + Send + Sync>;

type Job = Box<dyn FnOnce() -> Result<(), StoreError> + Send>;

type HostSlot = Arc<Mutex<Option<Arc<dyn HostControl>>>>;

#[derive(Default)]
pub(crate) struct Sessions(RwLock<BTreeMap<u64, Arc<SessionHandle>>>);

impl fmt::Debug for Sessions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_set().entries(self.0.read().keys()).finish()
    }
}

impl Sessions {
    pub(crate) fn get(&self, id: u64) -> Option<Arc<SessionHandle>> {
        self.0.read().get(&id).cloned()
    }

    fn insert(&self, id: u64, handle: SessionHandle) {
        self.0.write().insert(id, Arc::new(handle));
    }

    fn remove(&self, id: u64) {
        self.0.write().remove(&id);
    }

    fn drain(&self) -> Vec<Arc<SessionHandle>> {
        std::mem::take(&mut *self.0.write()).into_values().collect()
    }
}

pub(crate) struct Deps {
    pub(crate) viewer: Option<(Connector, Prober)>,
    pub(crate) network: Arc<dyn Network>,
    pub(crate) clock: Clock,
    pub(crate) wall_clock: WallClock,
    pub(crate) info: ViewerInfo,
    pub(crate) identity: IdentitySource,
    pub(crate) local_api: Option<LocalApi>,
    pub(crate) host: Option<Arc<dyn HostConnector>>,
    pub(crate) paths: Arc<dyn Paths>,
    pub(crate) clipboard: Option<Arc<dyn ClipboardFactory>>,
    pub(crate) audio: Option<Arc<dyn AudioOutputFactory>>,
    pub(crate) biometric: Option<Arc<dyn BiometricKey>>,
    pub(crate) survey: Option<Arc<Survey>>,
}

pub(crate) struct Driver {
    machine: App,
    publisher: Publisher,
    sink: Sink,
    inbox: mpsc::UnboundedReceiver<Event>,
    events: mpsc::UnboundedSender<Event>,
    deps: Deps,
    sessions: Arc<Sessions>,
    watches: BTreeMap<String, WatchHandle>,
    host: HostSlot,
    tasks: JoinSet<()>,
    store: mpsc::UnboundedSender<Job>,
    store_worker: JoinHandle<()>,
    log: VecDeque<(u64, &'static str)>,
}

impl Driver {
    pub(crate) fn new(
        machine: App,
        sink: Sink,
        channel: (mpsc::UnboundedSender<Event>, mpsc::UnboundedReceiver<Event>),
        deps: Deps,
        sessions: Arc<Sessions>,
    ) -> Self {
        let (events, inbox) = channel;
        let (store, jobs) = mpsc::unbounded_channel();
        let store_worker = tokio::spawn(store_jobs(jobs, events.clone()));
        Self {
            publisher: Publisher::new(machine.language()),
            machine,
            sink,
            inbox,
            events,
            deps,
            sessions,
            watches: BTreeMap::new(),
            host: Arc::new(Mutex::new(None)),
            tasks: JoinSet::new(),
            store,
            store_worker,
            log: VecDeque::with_capacity(LOG_CAPACITY),
        }
    }

    pub(crate) async fn run(mut self, mut shutdown: oneshot::Receiver<()>) {
        loop {
            let deadline = [self.machine.next_deadline(), self.publisher.next_deadline()]
                .into_iter()
                .flatten()
                .min();
            let event = tokio::select! {
                _ = &mut shutdown => break,
                event = self.inbox.recv() => match event {
                    Some(event) => event,
                    None => break,
                },
                () = sleep_until(&self.deps.clock, deadline) => Event::Timer,
                Some(_) = self.tasks.join_next(), if !self.tasks.is_empty() => continue,
            };
            self.feed(event);
        }
        self.stop().await;
    }

    fn feed(&mut self, event: Event) {
        let now_us = self.deps.clock.now_us();
        if self.log.len() == LOG_CAPACITY {
            self.log.pop_front();
        }
        self.log.push_back((now_us / 1_000, event.label()));
        let recovering = matches!(event, Event::Failed(_));
        let mut actions = Vec::new();
        let machine = &mut self.machine;
        let mut panicked =
            catch_unwind(AssertUnwindSafe(|| machine.handle(now_us, event, &mut actions))).is_err();
        if panicked {
            actions.clear();
        }
        for action in actions {
            panicked |= catch_unwind(AssertUnwindSafe(|| self.execute(action))).is_err();
        }
        panicked |= catch_unwind(AssertUnwindSafe(|| self.publish(now_us))).is_err();
        if panicked && !recovering {
            let _ = self.events.send(Event::Failed("core-panic".to_owned()));
        }
    }

    fn publish(&mut self, now_us: u64) {
        if let Some(state) = self.publisher.publish(now_us, self.deps.wall_clock.now_unix_us()) {
            self.send(ui::from_core::Message::State(state));
        }
    }

    fn send(&self, message: ui::from_core::Message) {
        (self.sink)(ui::FromCore {
            message: Some(message),
        });
    }

    fn execute(&mut self, action: Action) {
        match action {
            Action::Emit(state) => self.publisher.show(*state),
            Action::Survey => self.survey(),
            Action::Reword => self.publisher.reword(),
            Action::Notify(notice) => self.send(ui::from_core::Message::Notice(*notice)),
            Action::OpenUrl(url) => self.send(ui::from_core::Message::OpenUrl(url)),
            Action::Cursor(cursor) => self.send(ui::from_core::Message::Cursor(*cursor)),
            Action::RefreshTailnet => self.refresh_tailnet(),
            Action::WatchTailnet => self.watch_tailnet(),
            Action::Probe {
                node,
                address,
                pin,
                directory,
            } => self.probe(address, pin, directory, |outcome| Event::Probed { node, outcome }),
            Action::PairProbe {
                attempt,
                address,
                pin,
            } => {
                self.probe(address, pin, true, move |outcome| Event::PairProbed {
                    attempt,
                    outcome,
                });
            }
            Action::Resolve { attempt, name } => self.resolve(attempt, name),
            Action::Watch {
                node,
                watch,
                address,
                pin,
            } => self.watch(node, watch, address, pin),
            Action::StopWatch { node } => {
                self.watches.remove(&node);
            }
            Action::RequestDirectory { node } => {
                if let Some(watch) = self.watches.get(&node) {
                    watch.request_directory();
                }
            }
            Action::HomeShown => self.watches.values().for_each(WatchHandle::home_shown),
            Action::HomeHidden => self.watches.values().for_each(WatchHandle::home_hidden),
            Action::OpenSession { id, record, address } => self.open_session(id, *record, address),
            Action::Command { id, command } => self.command(id, command),
            Action::CloseSession { id } => self.sessions.remove(id),
            Action::ConnectHost => self.connect_host(),
            Action::HostRequest(request) => self.host_request(request),
            Action::WriteClipboard(text) => self.write_clipboard(text),
            Action::SaveSettings(settings) => self.save(ViewerSettings::path(&*self.deps.paths), *settings),
            Action::SaveHosts(hosts) => self.save(KnownHosts::path(&*self.deps.paths), *hosts),
            Action::SaveThumbnail { node, png } => self.save_thumbnail(node, png),
            Action::DeleteThumbnails(nodes) => self.delete_thumbnails(&nodes),
            Action::CopyDiagnostics(report) => self.copy_diagnostics(&report),
        }
    }

    fn survey(&self) {
        let Some(survey) = self.deps.survey.clone() else {
            return;
        };
        let events = self.events.clone();
        tokio::task::spawn_blocking(move || {
            let _ = events.send(Event::Surveyed(survey()));
        });
    }

    fn refresh_tailnet(&mut self) {
        let Some(api) = self.deps.local_api.clone() else {
            return;
        };
        let events = self.events.clone();
        self.tasks.spawn(async move {
            let result = api.status().await;
            let _ = events.send(Event::Tailnet(Box::new(result)));
        });
    }

    fn watch_tailnet(&mut self) {
        let Some(api) = self.deps.local_api.clone() else {
            return;
        };
        let events = self.events.clone();
        self.tasks.spawn(async move {
            if let Ok(mut bus) = api.watch().await {
                while let Some(Ok(_)) = bus.next().await {
                    let _ = events.send(Event::TailnetChanged);
                }
            }
            let _ = events.send(Event::TailnetWatchEnded);
        });
    }

    fn probe(
        &mut self,
        address: SocketAddr,
        pin: Option<Fingerprint>,
        directory: bool,
        report: impl FnOnce(ProbeOutcome) -> Event + Send + 'static,
    ) {
        let prober = self.deps.viewer.as_ref().map(|(_, prober)| prober.clone());
        let events = self.events.clone();
        self.tasks.spawn(async move {
            let outcome = match prober {
                Some(prober) => prober.probe(address, pin, directory).await,
                None => ProbeOutcome::Unreachable,
            };
            let _ = events.send(report(outcome));
        });
    }

    fn resolve(&mut self, attempt: u64, name: String) {
        let network = self.deps.network.clone();
        let events = self.events.clone();
        self.tasks.spawn(async move {
            let addresses = network.resolve(&name).await.unwrap_or_default();
            let _ = events.send(Event::Resolved { attempt, addresses });
        });
    }

    fn watch(&mut self, node: String, watch: u64, address: SocketAddr, pin: Option<Fingerprint>) {
        let Some((connector, _)) = &self.deps.viewer else {
            let _ = self.events.send(Event::Watch {
                node,
                watch,
                update: WatchUpdate::Closed,
            });
            return;
        };
        let (handle, mut updates) = WatchHandle::spawn(
            connector.clone(),
            address,
            pin,
            self.deps.info.clone(),
            self.deps.clock.clone(),
        );
        self.watches.insert(node.clone(), handle);
        let events = self.events.clone();
        self.tasks.spawn(async move {
            while let Some(update) = updates.recv().await {
                let _ = events.send(Event::Watch {
                    node: node.clone(),
                    watch,
                    update,
                });
            }
        });
    }

    fn open_session(&mut self, id: u64, record: HostRecord, address: SocketAddr) {
        let Some((connector, _)) = &self.deps.viewer else {
            let _ = self.events.send(Event::SessionStopped {
                id,
                reason: "viewer-unavailable",
            });
            return;
        };
        let config = SessionConfig {
            record,
            identity: self.deps.identity,
            viewer: self.deps.info.clone(),
        };
        let deps = SessionDeps {
            connector: connector.clone(),
            address,
            biometric: self.deps.biometric.clone(),
            clipboard: self.deps.clipboard.as_ref().map(|factory| factory.open()),
            audio: self.deps.audio.clone(),
            clock: self.deps.clock.clone(),
            paths: self.deps.paths.clone(),
        };
        let Ok((handle, mut updates)) = SessionHandle::spawn(config, deps) else {
            let _ = self.events.send(Event::SessionStopped {
                id,
                reason: "session-spawn",
            });
            return;
        };
        self.sessions.insert(id, handle);
        let events = self.events.clone();
        self.tasks.spawn(async move {
            while let Some(update) = updates.recv().await {
                let _ = events.send(Event::Session { id, update });
            }
            let _ = events.send(Event::SessionStopped {
                id,
                reason: "session-stopped",
            });
        });
    }

    fn command(&self, id: u64, command: Command) {
        if let Some(handle) = self.sessions.get(id) {
            let _ = handle.command(command);
        }
    }

    fn connect_host(&mut self) {
        let Some(connector) = self.deps.host.clone() else {
            return;
        };
        let slot = self.host.clone();
        let events = self.events.clone();
        self.tasks.spawn(async move {
            match connector.connect().await {
                Ok(HostConnection {
                    control,
                    mut statuses,
                }) => {
                    *slot.lock() = Some(control);
                    let _ = events.send(Event::HostConnected);
                    while let Some(status) = statuses.recv().await {
                        let _ = events.send(Event::HostStatus(Box::new(status)));
                    }
                    slot.lock().take();
                    let _ = events.send(Event::HostGone(None));
                }
                Err(error) => {
                    let _ = events.send(Event::HostGone(Some(error)));
                }
            }
        });
    }

    fn host_request(&mut self, request: app_message::Msg) {
        let control = self.host.lock().clone();
        let events = self.events.clone();
        self.tasks.spawn(async move {
            let reply = match control {
                Some(control) => control.request(request).await,
                None => Err(HostControlError::Stopped),
            };
            let _ = events.send(Event::HostReply(Box::new(reply)));
        });
    }

    fn write_clipboard(&self, text: String) {
        let Some(factory) = self.deps.clipboard.clone() else {
            return;
        };
        tokio::task::spawn_blocking(move || {
            let _ = factory.open().write(&[ClipboardData::Text(text)]);
        });
    }

    fn save<D: Document + Send + 'static>(&self, path: PathBuf, document: D) {
        let _ = self.store.send(Box::new(move || save(&path, &document)));
    }

    fn save_thumbnail(&self, node: String, png: Bytes) {
        let path = KnownHosts::thumbnail_path(&*self.deps.paths, &node);
        let events = self.events.clone();
        let _ = self.store.send(Box::new(move || {
            write_atomic(&path, &png)?;
            let _ = events.send(Event::ThumbnailSaved { node });
            Ok(())
        }));
    }

    fn delete_thumbnails(&self, nodes: &[String]) {
        let paths: Vec<PathBuf> = nodes
            .iter()
            .map(|node| KnownHosts::thumbnail_path(&*self.deps.paths, node))
            .collect();
        let _ = self.store.send(Box::new(move || {
            for path in paths {
                let _ = std::fs::remove_file(path);
            }
            Ok(())
        }));
    }

    fn copy_diagnostics(&self, report: &Report) {
        let stats: Vec<(u64, Vec<openremote_viewer::StatsSample>)> = report
            .sessions
            .iter()
            .filter_map(|&(id, _, _)| self.sessions.get(id).map(|handle| (id, handle.stats())))
            .collect();
        let events: Vec<(u64, &'static str)> = self.log.iter().copied().collect();
        let text = diagnostics::render(self.machine.language(), report, &stats, &events);
        self.write_clipboard(text);
    }

    async fn stop(self) {
        let Self {
            sessions,
            watches,
            mut tasks,
            store,
            store_worker,
            host,
            ..
        } = self;
        let handles = sessions.drain();
        for handle in &handles {
            let _ = handle.command(Command::Disconnect);
        }
        drop(watches);
        tasks.abort_all();
        while tasks.join_next().await.is_some() {}
        drop(store);
        let _ = store_worker.await;
        let control = host.lock().take();
        if let Some(control) = control {
            control.shutdown().await;
        }
        drop(handles);
    }
}

impl fmt::Debug for Driver {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Driver")
            .field("sessions", &self.sessions)
            .finish_non_exhaustive()
    }
}

async fn store_jobs(mut jobs: mpsc::UnboundedReceiver<Job>, events: mpsc::UnboundedSender<Event>) {
    while let Some(job) = jobs.recv().await {
        if let Ok(Err(_)) = tokio::task::spawn_blocking(job).await {
            let _ = events.send(Event::Failed("store-write".to_owned()));
        }
    }
}

async fn sleep_until(clock: &Clock, deadline_us: Option<u64>) {
    match deadline_us {
        Some(deadline_us) => tokio::time::sleep(clock.until(deadline_us)).await,
        None => std::future::pending().await,
    }
}
