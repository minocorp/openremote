use std::collections::HashMap;
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::SyncSender;

use bytes::Bytes;
use openremote_media::{ClipboardData, ClipboardFormat};
use openremote_proto::{WireEnum, wire};
use openremote_store::Paths;
use openremote_transport::{Channel, MessageSender, open_bi};
use quinn::Connection;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::mpsc::UnboundedSender;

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
    ) -> Self {
        Self {
            clipboard,
            internal,
            paths,
            streams: HashMap::new(),
            pastes: HashMap::new(),
            next_id: 0,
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
            TransferAction::Deliver { paste, data } => {
                if let Some(reply) = self.pastes.remove(&paste) {
                    let _ = reply.send(data);
                }
            }
            TransferAction::PullFileList { offer_id } => self.report(async move {
                let data = pull(connection, offer_id, ClipboardFormat::Files).await;
                TransferEvent::FileListPulled { offer_id, data }
            }),
            TransferAction::ScanFiles(paths) => self.report(async move {
                let files = tokio::task::spawn_blocking(move || scan(&paths)).await;
                TransferEvent::Scanned(files.unwrap_or_default())
            }),
            TransferAction::ServeFile {
                stream,
                transfer_id,
                path,
                offset,
            } => {
                if let Some(sender) = self.streams.remove(&stream) {
                    self.report(async move {
                        let bytes = serve_file(sender, &path, offset).await;
                        TransferEvent::Served { transfer_id, bytes }
                    });
                }
            }
            TransferAction::RefuseFile { stream } => {
                if let Some(sender) = self.streams.remove(&stream) {
                    tokio::spawn(refuse_file(sender));
                }
            }
            TransferAction::ListFolder(folder) => {
                let paths = self.paths.clone();
                self.report(async move {
                    let names = list_folder(&folder).await;
                    let free_bytes = tokio::task::spawn_blocking(move || paths.free_bytes(&folder))
                        .await
                        .ok()
                        .flatten();
                    TransferEvent::FolderListed { names, free_bytes }
                });
            }
            TransferAction::MakeDir(path) => {
                tokio::spawn(async move {
                    let _ = tokio::fs::create_dir_all(path).await;
                });
            }
            TransferAction::Fetch {
                transfer_id,
                index,
                offset,
                dest,
            } => self.report(async move {
                let request = wire::FileRequest {
                    transfer_id,
                    index,
                    offset,
                };
                let (received, complete) = fetch(connection, request, &dest).await;
                TransferEvent::Fetched {
                    transfer_id,
                    index,
                    received,
                    complete,
                }
            }),
            TransferAction::Control(_) | TransferAction::IncomingFiles(_) | TransferAction::Progress(_) => {}
        }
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

async fn serve_file(mut sender: MessageSender, path: &Path, offset: u64) -> u64 {
    let Some((mut file, remaining)) = open_at(path, offset).await else {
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
    let mut buffer = vec![0; CHUNK];
    while let Ok(read) = file.read(&mut buffer).await {
        if read == 0
            || sender
                .send_raw(Bytes::copy_from_slice(&buffer[..read]))
                .await
                .is_err()
        {
            break;
        }
        sent += read as u64;
    }
    let _ = sender.finish();
    sent
}

async fn open_at(path: &Path, offset: u64) -> Option<(tokio::fs::File, u64)> {
    let mut file = tokio::fs::File::open(path).await.ok()?;
    let length = file.metadata().await.ok()?.len();
    file.seek(SeekFrom::Start(offset)).await.ok()?;
    Some((file, length.saturating_sub(offset)))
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

async fn list_folder(folder: &Path) -> Vec<String> {
    let mut names = Vec::new();
    if let Ok(mut entries) = tokio::fs::read_dir(folder).await {
        while let Ok(Some(entry)) = entries.next_entry().await {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    names
}

async fn fetch(connection: Option<Connection>, request: wire::FileRequest, dest: &Path) -> (u64, bool) {
    let offset = request.offset;
    let Some((written, remaining)) = receive_file(connection, request, dest).await else {
        return (offset, false);
    };
    (offset + written, remaining == Some(written))
}

async fn receive_file(
    connection: Option<Connection>,
    request: wire::FileRequest,
    dest: &Path,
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
    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(dest)
        .await
        .ok()?;
    file.set_len(request.offset).await.ok()?;
    file.seek(SeekFrom::Start(request.offset)).await.ok()?;
    let (head, mut stream) = receiver.into_raw();
    let mut written = 0;
    let mut chunk = Some(head);
    while let Some(bytes) = chunk {
        if file.write_all(&bytes).await.is_err() {
            return Some((written, None));
        }
        written += bytes.len() as u64;
        chunk = match stream.read_chunk(CHUNK, true).await {
            Ok(next) => next.map(|next| next.bytes),
            Err(_) => return Some((written, None)),
        };
    }
    let _ = file.flush().await;
    Some((written, Some(reply.remaining)))
}
