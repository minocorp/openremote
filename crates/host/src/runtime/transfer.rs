use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use openremote_media::{Bytes, CallError, ClipboardData, ClipboardFormat, Clock};
use openremote_proto::wire::{ClipboardReply, ClipboardRequest, FileEntry, FileList, FileReply, FileRequest};
use openremote_proto::{Message, WireEnum};
use openremote_transport::{Channel, MessageReceiver, MessageSender, open_bi};
use quinn::Connection;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use super::{Inbound, Shared, blocking};
use crate::machine::{ConnId, HostSignal, Pull};
use crate::uploads::{FetchEnd, Fetched};

pub(super) const CLIPBOARD_WAIT: Duration = Duration::from_secs(10);
const MAX_CLIPBOARD: usize = 256 * 1024 * 1024;
const CHUNK: usize = 64 * 1024;

async fn ask(shared: &Shared, conn: ConnId, pull: Pull) -> bool {
    let (reply, answer) = oneshot::channel();
    if shared.inbound.send(Inbound::Pull { conn, pull, reply }).is_err() {
        return false;
    }
    answer.await.unwrap_or(false)
}

pub(super) async fn serve_clipboard(
    shared: Arc<Shared>,
    conn: ConnId,
    mut sender: MessageSender,
    mut receiver: MessageReceiver,
) {
    let Ok(Some(request)) = receiver.next::<ClipboardRequest>().await else {
        return;
    };
    let mut payload = None;
    if let Ok(format) = ClipboardFormat::from_wire(request.format)
        && ask(
            &shared,
            conn,
            Pull::Clipboard {
                offer_id: request.offer_id,
                format,
            },
        )
        .await
    {
        let reader = shared.clone();
        let data = blocking::spawn(&shared.clock, move || reader.clipboard.lock().read(format)).await;
        if let Some(Ok(data)) = data {
            payload = Some(encode(&shared, request.offer_id, data).await);
        }
    }
    let reply = ClipboardReply {
        ok: payload.is_some(),
        size: payload
            .as_ref()
            .map_or(0, |bytes| u64::try_from(bytes.len()).unwrap_or(u64::MAX)),
    };
    if sender.send(&reply).await.is_ok()
        && let Some(bytes) = payload
    {
        let _ = sender.send_raw(bytes).await;
    }
    let _ = sender.finish();
}

async fn encode(shared: &Shared, offer_id: u64, data: ClipboardData) -> Bytes {
    match data {
        ClipboardData::Text(text) | ClipboardData::Html(text) => Bytes::from(text.into_bytes()),
        ClipboardData::Png(png) => png,
        ClipboardData::Files(paths) => {
            let (entries, served) = blocking::spawn(&shared.clock, move || served_files(paths))
                .await
                .unwrap_or_default();
            *shared.host_files.lock() = Some((offer_id, served));
            Bytes::from(
                FileList {
                    transfer_id: offer_id,
                    entries,
                }
                .encode_to_vec(),
            )
        }
    }
}

fn served_files(paths: Vec<PathBuf>) -> (Vec<FileEntry>, Vec<PathBuf>) {
    let mut entries = Vec::new();
    let mut served = Vec::new();
    for path in paths {
        let Ok(metadata) = std::fs::metadata(&path) else {
            continue;
        };
        let Some(name) = path.file_name().map(|name| name.to_string_lossy().into_owned()) else {
            continue;
        };
        if metadata.is_file() {
            entries.push(FileEntry {
                path: name,
                size: metadata.len(),
                directory: false,
            });
            served.push(path);
        }
    }
    (entries, served)
}

pub(super) async fn serve_file(
    shared: Arc<Shared>,
    conn: ConnId,
    mut sender: MessageSender,
    mut receiver: MessageReceiver,
) {
    let Ok(Some(request)) = receiver.next::<FileRequest>().await else {
        return;
    };
    let allowed = ask(
        &shared,
        conn,
        Pull::File {
            transfer_id: request.transfer_id,
        },
    )
    .await;
    let path = allowed
        .then(|| {
            shared
                .host_files
                .lock()
                .as_ref()
                .and_then(|(transfer_id, paths)| {
                    (*transfer_id == request.transfer_id)
                        .then(|| {
                            usize::try_from(request.index)
                                .ok()
                                .and_then(|index| paths.get(index).cloned())
                        })
                        .flatten()
                })
        })
        .flatten();
    let offset = request.offset;
    let opened = match path {
        Some(path) => blocking::spawn(&shared.clock, move || open_at(&path, offset))
            .await
            .flatten(),
        None => None,
    };
    let Some((mut file, remaining)) = opened else {
        let _ = sender
            .send(&FileReply {
                ok: false,
                remaining: 0,
            })
            .await;
        let _ = sender.finish();
        return;
    };
    if sender.send(&FileReply { ok: true, remaining }).await.is_err() {
        return;
    }
    while let Some((still_open, Ok(chunk))) = blocking::spawn(&shared.clock, move || read_chunk(file)).await {
        file = still_open;
        if chunk.is_empty() || sender.send_raw(chunk).await.is_err() {
            break;
        }
    }
    let _ = sender.finish();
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

pub(super) async fn fetch_viewer_clipboard(
    connection: &Connection,
    offer_id: u64,
    format: ClipboardFormat,
) -> Result<ClipboardData, CallError> {
    let (mut sender, mut receiver) = open_bi(connection, Channel::Clipboard)
        .await
        .map_err(|_| CallError::Disconnected)?;
    let request = ClipboardRequest {
        offer_id,
        format: format.to_wire(),
    };
    sender.send(&request).await.map_err(|_| CallError::Disconnected)?;
    let _ = sender.finish();
    let reply = receiver
        .next::<ClipboardReply>()
        .await
        .map_err(|_| CallError::Disconnected)?
        .ok_or(CallError::Disconnected)?;
    if !reply.ok {
        return Err(CallError::NotFound);
    }
    let size = usize::try_from(reply.size).unwrap_or(usize::MAX);
    if size > MAX_CLIPBOARD {
        return Err(CallError::Failed("clipboard content is too large".to_owned()));
    }
    let (head, mut stream) = receiver.into_raw();
    let rest = stream
        .read_to_end(size.saturating_sub(head.len()))
        .await
        .map_err(|_| CallError::Disconnected)?;
    let bytes = [head.as_ref(), rest.as_slice()].concat();
    match format {
        ClipboardFormat::Text => String::from_utf8(bytes)
            .map(ClipboardData::Text)
            .map_err(|_| CallError::NotFound),
        ClipboardFormat::Html => String::from_utf8(bytes)
            .map(ClipboardData::Html)
            .map_err(|_| CallError::NotFound),
        ClipboardFormat::Png => Ok(ClipboardData::Png(Bytes::from(bytes))),
        ClipboardFormat::Files => Err(CallError::Unsupported),
    }
}

pub(super) async fn measure_downloads(shared: Arc<Shared>, transfer_id: u64, folder: PathBuf) {
    let paths = shared.paths.clone();
    let free_bytes = blocking::spawn(&shared.clock, move || paths.free_bytes(&folder))
        .await
        .flatten();
    shared.signal(HostSignal::DownloadsMeasured {
        transfer_id,
        free_bytes,
    });
}

pub(super) async fn list_downloads(shared: Arc<Shared>, transfer_id: u64, folder: PathBuf) {
    let names = blocking::spawn(&shared.clock, move || folder_names(&folder))
        .await
        .unwrap_or_default();
    shared.signal(HostSignal::DownloadsListed { transfer_id, names });
}

fn folder_names(folder: &Path) -> Vec<String> {
    std::fs::read_dir(folder).map_or_default(|entries| {
        entries
            .map_while(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect()
    })
}

pub(super) async fn fetch(
    shared: Arc<Shared>,
    connection: Option<Connection>,
    conn: ConnId,
    request: FileRequest,
    path: PathBuf,
) {
    let mut written = 0;
    let end = match &connection {
        Some(connection) => receive(&shared.clock, connection, &request, path, &mut written)
            .await
            .unwrap_or_else(|| FetchEnd::Broken {
                link_closed: connection.close_reason().is_some(),
            }),
        None => FetchEnd::Broken { link_closed: true },
    };
    shared.signal(HostSignal::Fetched(Fetched {
        conn,
        transfer_id: request.transfer_id,
        index: request.index,
        received: request.offset + written,
        end,
    }));
}

async fn receive(
    clock: &Clock,
    connection: &Connection,
    request: &FileRequest,
    path: PathBuf,
    written: &mut u64,
) -> Option<FetchEnd> {
    let (mut sender, mut receiver) = open_bi(connection, Channel::File).await.ok()?;
    sender.send(request).await.ok()?;
    let _ = sender.finish();
    let reply = receiver.next::<FileReply>().await.ok()??;
    if !reply.ok {
        return Some(FetchEnd::Refused);
    }
    let offset = request.offset;
    let mut file = blocking::spawn(clock, move || resume_at(&path, offset))
        .await?
        .ok()?;
    let (head, mut stream) = receiver.into_raw();
    let mut chunk = Some(head);
    while let Some(bytes) = chunk {
        *written += bytes.len() as u64;
        let writing = blocking::spawn(clock, move || write_chunk(file, &bytes));
        chunk = stream
            .read_chunk(CHUNK, true)
            .await
            .ok()?
            .map(|chunk| chunk.bytes);
        file = writing.await?.ok()?;
    }
    (*written == reply.remaining).then_some(FetchEnd::Complete)
}

fn resume_at(path: &Path, offset: u64) -> io::Result<File> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(path)?;
    file.set_len(offset)?;
    file.seek(SeekFrom::Start(offset))?;
    Ok(file)
}

pub(super) async fn discard(shared: Arc<Shared>, fetching: Option<JoinHandle<()>>, path: PathBuf) {
    if let Some(fetching) = fetching {
        fetching.abort();
        let _ = fetching.await;
    }
    let _ = blocking::spawn(&shared.clock, move || std::fs::remove_file(path)).await;
}
