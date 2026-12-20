use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::SyncSender;

use bytes::Bytes;
use openremote_media::{ClipboardData, ClipboardFormat, Clock};
use openremote_proto::{WireEnum, wire};
use openremote_store::Paths;
use openremote_transport::{Channel, MessageSender, open_bi};
use quinn::Connection;
use tokio::sync::mpsc::UnboundedSender;

use super::blocking;
use super::clipboard::ClipboardThread;
use super::link::{HostRequest, Internal};
use crate::session::SessionEvent;
use crate::transfer::{ClipSource, LocalFile, TransferAction, TransferEvent, encode_clipboard};

const MAX_CLIPBOARD: usize = 256 * 1024 * 1024;
const CHUNK: usize = 64 * 1024;

pub(crate) struct TransferIo {
    clipboard: Option<ClipboardThread>,
    internal: UnboundedSender<Internal>,
    paths: Arc<dyn Paths>,
    streams: HashMap<u64, MessageSender>,
    pastes: HashMap<u64, SyncSender<Option<ClipboardData>>>,
    next_id: u64,
    clock: Clock,
}

impl std::fmt::Debug for TransferIo {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TransferIo")
            .field("streams", &self.streams.len())
            .field("next_id", &self.next_id)
            .finish_non_exhaustive()
    }
}

impl TransferIo {
    pub(crate) fn new(
        clipboard: Option<ClipboardThread>,
        internal: UnboundedSender<Internal>,
        paths: Arc<dyn Paths>,
        clock: Clock,
    ) -> Self {
        Self {
            clipboard,
            internal,
            paths,
            streams: HashMap::new(),
            pastes: HashMap::new(),
            next_id: 0,
            clock,
        }
    }

    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    pub(crate) fn requested(&mut self, sender: MessageSender, request: HostRequest) -> TransferEvent {
        let stream = self.id();
        self.streams.insert(stream, sender);
        match request {
            HostRequest::Clipboard(request) => TransferEvent::ClipboardRequested { stream, request },
            HostRequest::File(request) => TransferEvent::FileRequested { stream, request },
        }
    }

    pub(crate) fn paste_wanted(
        &mut self,
        format: ClipboardFormat,
        reply: SyncSender<Option<ClipboardData>>,
    ) -> TransferEvent {
        let paste = self.id();
        self.pastes.insert(paste, reply);
        TransferEvent::PasteNeeded { paste, format }
    }

    fn report(&self, task: impl Future<Output = TransferEvent> + Send + 'static) {
        let internal = self.internal.clone();
        tokio::spawn(async move {
            let event = task.await;
            let _ = internal.send(Internal::event(SessionEvent::Transfer(event)));
        });
    }

    pub(crate) fn execute(&mut self, connection: Option<Connection>, action: TransferAction) {
        match action {
            TransferAction::Watch(on) => {
                if let Some(clipboard) = &self.clipboard {
                    clipboard.watch(on, self.internal.clone());
                }
            }
            TransferAction::Promise(formats) => {
                if let Some(clipboard) = &self.clipboard {
                    clipboard.promise(formats, self.internal.clone());
                }
            }
            TransferAction::ServeClipboard { stream, source } => {
                if let Some(sender) = self.streams.remove(&stream) {
                    tokio::spawn(serve_clipboard(sender, source, self.clipboard.clone()));
                }
            }
            TransferAction::Pull {
                paste,
                offer_id,
                format,
            } => self.report(async move {
                let data = pull(connection, offer_id, format).await;
                TransferEvent::Pulled { paste, data }
            }),
            TransferAction::Deliver { paste, data } => self.deliver(paste, data),
            TransferAction::PullFileList { offer_id } => self.report(async move {
                let data = pull(connection, offer_id, ClipboardFormat::Files).await;
                TransferEvent::FileListPulled { offer_id, data }
            }),
            TransferAction::ScanFiles(paths) => {
                let clock = self.clock.clone();
                self.report(async move {
                    let files = blocking::spawn(&clock, move || scan(&paths)).await;
                    TransferEvent::Scanned(files.unwrap_or_default())
                });
            }
            TransferAction::ServeFile {
                stream,
                transfer_id,
                path,
                offset,
            } => {
                if let Some(sender) = self.streams.remove(&stream) {
                    let clock = self.clock.clone();
                    self.report(async move {
                        let bytes = serve_file(&clock, sender, path, offset).await;
                        TransferEvent::Served { transfer_id, bytes }
                    });
                }
            }
            TransferAction::RefuseFile { stream } => {
                if let Some(sender) = self.streams.remove(&stream) {
                    tokio::spawn(refuse_file(sender));
                }
            }
            TransferAction::ListFolder(folder) => self.list_folder(folder),
            TransferAction::MakeDir(path) => {
                let clock = self.clock.clone();
                tokio::spawn(async move {
                    let _ = blocking::spawn(&clock, move || std::fs::create_dir_all(path)).await;
                });
            }
            TransferAction::Fetch {
                transfer_id,
                index,
                offset,
                dest,
            } => {
                let clock = self.clock.clone();
                self.report(async move {
                    let request = wire::FileRequest {
                        transfer_id,
                        index,
                        offset,
                    };
                    let (received, complete) = fetch(&clock, connection, request, dest).await;
                    TransferEvent::Fetched {
                        transfer_id,
                        index,
                        received,
                        complete,
                    }
                });
            }
            TransferAction::Control(_) | TransferAction::IncomingFiles(_) | TransferAction::Progress(_) => {}
        }
    }

    fn deliver(&mut self, paste: u64, data: Option<ClipboardData>) {
        if let Some(reply) = self.pastes.remove(&paste) {
            let taken = self.clock.next_hand_back();
            if reply.send(data).is_ok() {
                taken.wait();
            }
        }
    }

    fn list_folder(&self, folder: PathBuf) {
        let paths = self.paths.clone();
        let clock = self.clock.clone();
        self.report(async move {
            let (names, free_bytes) =
                blocking::spawn(&clock, move || (folder_names(&folder), paths.free_bytes(&folder)))
                    .await
                    .unwrap_or_default();
            TransferEvent::FolderListed { names, free_bytes }
        });
    }
}

async fn serve_clipboard(mut sender: MessageSender, source: ClipSource, clipboard: Option<ClipboardThread>) {
    let data = match (source, clipboard) {
        (ClipSource::Backend(format), Some(clipboard)) => clipboard.read(format).await,
        (ClipSource::Stash(data), _) => Some(data),
        (ClipSource::Backend(_) | ClipSource::Refuse, _) => None,
    };
    let payload = data.and_then(encode_clipboard);
    let reply = wire::ClipboardReply {
        ok: payload.is_some(),
        size: payload.as_ref().map_or(0, |bytes| bytes.len() as u64),
    };
    if sender.send(&reply).await.is_ok()
        && let Some(bytes) = payload
    {
        let _ = sender.send_raw(bytes).await;
    }
    let _ = sender.finish();
}

async fn pull(connection: Option<Connection>, offer_id: u64, format: ClipboardFormat) -> Option<Bytes> {
    let (mut sender, mut receiver) = open_bi(&connection?, Channel::Clipboard).await.ok()?;
    let request = wire::ClipboardRequest {
        offer_id,
        format: format.to_wire(),
    };
    sender.send(&request).await.ok()?;
    let _ = sender.finish();
    let reply = receiver.next::<wire::ClipboardReply>().await.ok().flatten()?;
    let size = usize::try_from(reply.size)
        .ok()
        .filter(|&size| reply.ok && size <= MAX_CLIPBOARD)?;
    let (head, mut stream) = receiver.into_raw();
    let mut data = head.to_vec();
    while data.len() < size {
        let chunk = stream.read_chunk(CHUNK, true).await.ok()??;
        data.extend_from_slice(&chunk.bytes);
    }
    data.truncate(size);
    Some(Bytes::from(data))
}

fn scan(paths: &[PathBuf]) -> Vec<LocalFile> {
    let mut files = Vec::new();
    for path in paths {
        if let Some(name) = path.file_name() {
            walk(path, name.to_string_lossy().into_owned(), &mut files);
        }
    }
    files
}

fn walk(path: &Path, name: String, files: &mut Vec<LocalFile>) {
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return;
    };
    if metadata.is_file() {
        files.push(LocalFile {
            path: path.to_path_buf(),
            name,
            size: metadata.len(),
            directory: false,
        });
    } else if metadata.is_dir() {
        files.push(LocalFile {
            path: path.to_path_buf(),
            name: name.clone(),
            size: 0,
            directory: true,
        });
        let mut children: Vec<PathBuf> = std::fs::read_dir(path).map_or_default(|entries| {
            entries
                .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                .collect()
        });
        children.sort();
        for child in children {
            if let Some(child_name) = child.file_name() {
                walk(&child, format!("{name}/{}", child_name.to_string_lossy()), files);
            }
        }
    }
}

async fn serve_file(clock: &Clock, mut sender: MessageSender, path: PathBuf, offset: u64) -> u64 {
    let Some((mut file, remaining)) = blocking::spawn(clock, move || open_at(&path, offset))
        .await
        .flatten()
    else {
        refuse_file(sender).await;
        return 0;
    };
    if sender
        .send(&wire::FileReply { ok: true, remaining })
        .await
        .is_err()
    {
        return 0;
    }
    let mut sent = 0;
    while let Some((still_open, Ok(chunk))) = blocking::spawn(clock, move || read_chunk(file)).await {
        file = still_open;
        let read = chunk.len() as u64;
        if chunk.is_empty() || sender.send_raw(chunk).await.is_err() {
            break;
        }
        sent += read;
    }
    let _ = sender.finish();
    sent
}

fn open_at(path: &Path, offset: u64) -> Option<(File, u64)> {
    let mut file = File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(offset)).ok()?;
    Some((file, length.saturating_sub(offset)))
}

fn read_chunk(mut file: File) -> (File, io::Result<Bytes>) {
    let mut buffer = vec![0; CHUNK];
    let chunk = file.read(&mut buffer).map(|read| {
        buffer.truncate(read);
        Bytes::from(buffer)
    });
    (file, chunk)
}

fn write_chunk(mut file: File, bytes: &[u8]) -> io::Result<File> {
    file.write_all(bytes)?;
    Ok(file)
}

async fn refuse_file(mut sender: MessageSender) {
    let _ = sender
        .send(&wire::FileReply {
            ok: false,
            remaining: 0,
        })
        .await;
    let _ = sender.finish();
}

fn folder_names(folder: &Path) -> Vec<String> {
    std::fs::read_dir(folder).map_or_default(|entries| {
        entries
            .map_while(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect()
    })
}

async fn fetch(
    clock: &Clock,
    connection: Option<Connection>,
    request: wire::FileRequest,
    dest: PathBuf,
) -> (u64, bool) {
    let offset = request.offset;
    let Some((written, remaining)) = receive_file(clock, connection, request, dest).await else {
        return (offset, false);
    };
    (offset + written, remaining == Some(written))
}

async fn receive_file(
    clock: &Clock,
    connection: Option<Connection>,
    request: wire::FileRequest,
    dest: PathBuf,
) -> Option<(u64, Option<u64>)> {
    let (mut sender, mut receiver) = open_bi(&connection?, Channel::File).await.ok()?;
    sender.send(&request).await.ok()?;
    let _ = sender.finish();
    let reply = receiver
        .next::<wire::FileReply>()
        .await
        .ok()
        .flatten()
        .filter(|reply| reply.ok)?;
    let offset = request.offset;
    let mut file = blocking::spawn(clock, move || resume_at(&dest, offset))
        .await?
        .ok()?;
    let (head, mut stream) = receiver.into_raw();
    let mut written = 0;
    let mut chunk = Some(head);
    while let Some(bytes) = chunk {
        written += bytes.len() as u64;
        let writing = blocking::spawn(clock, move || write_chunk(file, &bytes));
        chunk = match stream.read_chunk(CHUNK, true).await {
            Ok(next) => next.map(|next| next.bytes),
            Err(_) => return Some((written, None)),
        };
        file = match writing.await {
            Some(Ok(file)) => file,
            _ => return Some((written, None)),
        };
    }
    Some((written, Some(reply.remaining)))
}

fn resume_at(dest: &Path, offset: u64) -> io::Result<File> {
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(dest)?;
    file.set_len(offset)?;
    file.seek(SeekFrom::Start(offset))?;
    Ok(file)
}
