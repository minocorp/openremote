use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use openremote_media::{Bytes, CallError, ClipboardData, ClipboardFormat};
use openremote_proto::wire::{ClipboardReply, ClipboardRequest, FileEntry, FileList, FileReply, FileRequest};
use openremote_proto::{Message, WireEnum};
use openremote_transport::{Channel, MessageReceiver, MessageSender, open_bi};
use quinn::Connection;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use super::{Inbound, Shared};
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
        let data = tokio::task::spawn_blocking(move || reader.clipboard.lock().read(format)).await;
        if let Ok(Ok(data)) = data {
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
            let mut entries = Vec::new();
            let mut served = Vec::new();
            for path in paths {
                let Ok(metadata) = tokio::fs::metadata(&path).await else {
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
    let opened = match path {
        Some(path) => open_at(&path, request.offset).await,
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
    }
    let _ = sender.finish();
}

async fn open_at(path: &Path, offset: u64) -> Option<(tokio::fs::File, u64)> {
    let mut file = tokio::fs::File::open(path).await.ok()?;
    let length = file.metadata().await.ok()?.len();
    file.seek(std::io::SeekFrom::Start(offset)).await.ok()?;
    Some((file, length.saturating_sub(offset)))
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
    let free_bytes = tokio::task::spawn_blocking(move || paths.free_bytes(&folder))
        .await
        .ok()
        .flatten();
    shared.signal(HostSignal::DownloadsMeasured {
        transfer_id,
        free_bytes,
    });
}

pub(super) async fn list_downloads(shared: Arc<Shared>, transfer_id: u64, folder: PathBuf) {
    let mut names = Vec::new();
    if let Ok(mut entries) = tokio::fs::read_dir(&folder).await {
        while let Ok(Some(entry)) = entries.next_entry().await {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    shared.signal(HostSignal::DownloadsListed { transfer_id, names });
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
        Some(connection) => receive(connection, &request, &path, &mut written)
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
    connection: &Connection,
    request: &FileRequest,
    path: &Path,
    written: &mut u64,
) -> Option<FetchEnd> {
    let (mut sender, mut receiver) = open_bi(connection, Channel::File).await.ok()?;
    sender.send(request).await.ok()?;
    let _ = sender.finish();
    let reply = receiver.next::<FileReply>().await.ok()??;
    if !reply.ok {
        return Some(FetchEnd::Refused);
    }
    let mut file = resume_at(path, request.offset).await.ok()?;
    let (head, mut stream) = receiver.into_raw();
    let mut chunk = Some(head);
    while let Some(bytes) = chunk {
        file.write_all(&bytes).await.ok()?;
        *written += bytes.len() as u64;
        chunk = stream
            .read_chunk(CHUNK, true)
            .await
            .ok()?
            .map(|chunk| chunk.bytes);
    }
    file.flush().await.ok()?;
    (*written == reply.remaining).then_some(FetchEnd::Complete)
}

async fn resume_at(path: &Path, offset: u64) -> std::io::Result<tokio::fs::File> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(path)
        .await?;
    file.set_len(offset).await?;
    file.seek(std::io::SeekFrom::Start(offset)).await?;
    Ok(file)
}

pub(super) async fn discard(fetching: Option<JoinHandle<()>>, path: PathBuf) {
    if let Some(fetching) = fetching {
        fetching.abort();
        let _ = fetching.await;
    }
    let _ = tokio::fs::remove_file(path).await;
}
