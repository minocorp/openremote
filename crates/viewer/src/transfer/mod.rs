mod names;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use bytes::Bytes;
use openremote_media::{ClipboardData, ClipboardFormat};
use openremote_proto::{Message, StateMachine, WireEnum, known, to_wire, wire};

use self::names::{safe_relative, unique_name};

const PULL_LIMIT_US: u64 = 10_000_000;
const FETCH_ATTEMPTS: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferProgress {
    pub id: u64,
    pub incoming: bool,
    pub name: String,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub refusal: Option<wire::FileRefusal>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LocalFile {
    pub(crate) path: PathBuf,
    pub(crate) name: String,
    pub(crate) size: u64,
    pub(crate) directory: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Abilities {
    pub(crate) control: bool,
    pub(crate) rich: bool,
    pub(crate) files: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TransferEvent {
    Enable(Abilities),
    Disable,
    LocalCopied(Vec<ClipboardFormat>),
    Pasted(Vec<ClipboardData>),
    HostOffer(wire::ClipboardOffer),
    ClipboardRequested {
        stream: u64,
        request: wire::ClipboardRequest,
    },
    PasteNeeded {
        paste: u64,
        format: ClipboardFormat,
    },
    Pulled {
        paste: u64,
        data: Option<Bytes>,
    },
    FileListPulled {
        offer_id: u64,
        data: Option<Bytes>,
    },
    SendFiles(Vec<PathBuf>),
    Scanned(Vec<LocalFile>),
    OfferAnswered(wire::FileOfferAnswer),
    FileRequested {
        stream: u64,
        request: wire::FileRequest,
    },
    Served {
        transfer_id: u64,
        bytes: u64,
    },
    ReceiveFiles(PathBuf),
    FolderListed {
        names: Vec<String>,
        free_bytes: Option<u64>,
    },
    Fetched {
        transfer_id: u64,
        index: u32,
        received: u64,
        complete: bool,
    },
    Tick,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ClipSource {
    Backend(ClipboardFormat),
    Stash(ClipboardData),
    Refuse,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TransferAction {
    Control(wire::client_message::Msg),
    Watch(bool),
    Promise(Vec<ClipboardFormat>),
    ServeClipboard {
        stream: u64,
        source: ClipSource,
    },
    Pull {
        paste: u64,
        offer_id: u64,
        format: ClipboardFormat,
    },
    Deliver {
        paste: u64,
        data: Option<ClipboardData>,
    },
    PullFileList {
        offer_id: u64,
    },
    ScanFiles(Vec<PathBuf>),
    ServeFile {
        stream: u64,
        transfer_id: u64,
        path: PathBuf,
        offset: u64,
    },
    RefuseFile {
        stream: u64,
    },
    ListFolder(PathBuf),
    MakeDir(PathBuf),
    Fetch {
        transfer_id: u64,
        index: u32,
        offset: u64,
        dest: PathBuf,
    },
    IncomingFiles(Vec<wire::FileEntry>),
    Progress(TransferProgress),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LocalOffer {
    id: u64,
    formats: Vec<ClipboardFormat>,
    stash: Vec<ClipboardData>,
}

#[derive(Debug)]
struct Outgoing {
    files: Vec<LocalFile>,
    done: u64,
}

#[derive(Debug)]
struct Incoming {
    list: wire::FileList,
    folder: Option<PathBuf>,
    plan: Vec<Option<PathBuf>>,
    index: usize,
    attempts: u32,
    parked: Option<u64>,
    done: u64,
    finished: u64,
}

#[derive(Debug, Default)]
pub(crate) struct Transfers {
    abilities: Option<Abilities>,
    next_offer: u64,
    next_transfer: u64,
    local: Option<LocalOffer>,
    host: Option<(u64, Vec<ClipboardFormat>)>,
    pulls: BTreeMap<u64, (u64, ClipboardFormat)>,
    outgoing: BTreeMap<u64, Outgoing>,
    incoming: Option<Incoming>,
}

impl Transfers {
    fn usable(&self, formats: &[ClipboardFormat]) -> Vec<ClipboardFormat> {
        let rich = self.abilities.is_some_and(|abilities| abilities.rich);
        formats
            .iter()
            .copied()
            .filter(|&format| format == ClipboardFormat::Text || (rich && format != ClipboardFormat::Files))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    fn enable(&mut self, abilities: Abilities, out: &mut Vec<TransferAction>) {
        let watching = self.abilities.is_some_and(|current| current.control);
        self.abilities = Some(abilities);
        if abilities.control != watching {
            out.push(TransferAction::Watch(abilities.control));
        }
        if let Some(incoming) = self.incoming.as_mut()
            && let Some(offset) = incoming.parked.take()
        {
            incoming.fetch(offset, out);
        }
    }

    fn disable(&mut self, out: &mut Vec<TransferAction>) {
        if self.abilities.take().is_some_and(|abilities| abilities.control) {
            out.push(TransferAction::Watch(false));
        }
        for (paste, _) in std::mem::take(&mut self.pulls) {
            out.push(TransferAction::Deliver { paste, data: None });
        }
        if let Some(incoming) = self.incoming.as_mut() {
            incoming.attempts = 0;
        }
    }

    fn offer(
        &mut self,
        formats: &[ClipboardFormat],
        stash: Vec<ClipboardData>,
        out: &mut Vec<TransferAction>,
    ) {
        if !self.abilities.is_some_and(|abilities| abilities.control) {
            return;
        }
        let formats = self.usable(formats);
        if formats.is_empty() {
            return;
        }
        self.next_offer += 1;
        out.push(TransferAction::Control(
            wire::client_message::Msg::ClipboardOffer(wire::ClipboardOffer {
                offer_id: self.next_offer,
                formats: to_wire(&formats),
            }),
        ));
        self.local = Some(LocalOffer {
            id: self.next_offer,
            formats,
            stash,
        });
    }

    fn host_offer(&mut self, offer: &wire::ClipboardOffer, out: &mut Vec<TransferAction>) {
        let Some(abilities) = self.abilities.filter(|abilities| abilities.control) else {
            return;
        };
        let formats: Vec<ClipboardFormat> = known(&offer.formats);
        if abilities.files && formats.contains(&ClipboardFormat::Files) {
            out.push(TransferAction::PullFileList {
                offer_id: offer.offer_id,
            });
        }
        let promised = self.usable(&formats);
        if !promised.is_empty() {
            out.push(TransferAction::Promise(promised.clone()));
            self.host = Some((offer.offer_id, promised));
        }
    }

    fn clipboard_requested(
        &self,
        stream: u64,
        request: &wire::ClipboardRequest,
        out: &mut Vec<TransferAction>,
    ) {
        let format = ClipboardFormat::from_wire(request.format).ok();
        let offered = self
            .local
            .as_ref()
            .filter(|offer| offer.id == request.offer_id)
            .zip(format)
            .filter(|(offer, format)| offer.formats.contains(format));
        let source = match offered {
            Some((offer, format)) => offer
                .stash
                .iter()
                .find(|item| item.format() == format)
                .cloned()
                .map_or(ClipSource::Backend(format), ClipSource::Stash),
            None => ClipSource::Refuse,
        };
        out.push(TransferAction::ServeClipboard { stream, source });
    }

    fn paste_needed(
        &mut self,
        now_us: u64,
        paste: u64,
        format: ClipboardFormat,
        out: &mut Vec<TransferAction>,
    ) {
        match self
            .host
            .as_ref()
            .filter(|(_, formats)| formats.contains(&format))
        {
            Some(&(offer_id, _)) => {
                self.pulls.insert(paste, (now_us + PULL_LIMIT_US, format));
                out.push(TransferAction::Pull {
                    paste,
                    offer_id,
                    format,
                });
            }
            None => out.push(TransferAction::Deliver { paste, data: None }),
        }
    }

    fn pulled(&mut self, paste: u64, data: Option<Bytes>, out: &mut Vec<TransferAction>) {
        if let Some((_, format)) = self.pulls.remove(&paste) {
            let data = data.and_then(|bytes| decode_clipboard(format, bytes));
            out.push(TransferAction::Deliver { paste, data });
        }
    }

    fn file_list(&mut self, data: Option<Bytes>, out: &mut Vec<TransferAction>) {
        let Some(list) = data.and_then(|bytes| wire::FileList::decode(bytes).ok()) else {
            return;
        };
        out.push(TransferAction::IncomingFiles(list.entries.clone()));
        self.incoming = Some(Incoming {
            list,
            folder: None,
            plan: Vec::new(),
            index: 0,
            attempts: 0,
            parked: None,
            done: 0,
            finished: 0,
        });
    }

    fn scanned(&mut self, files: Vec<LocalFile>, out: &mut Vec<TransferAction>) {
        if files.is_empty() || !self.abilities.is_some_and(|abilities| abilities.control) {
            return;
        }
        self.next_transfer += 1;
        let transfer_id = self.next_transfer;
        let entries = files
            .iter()
            .map(|file| wire::FileEntry {
                path: file.name.clone(),
                size: file.size,
                directory: file.directory,
            })
            .collect();
        out.push(TransferAction::Control(wire::client_message::Msg::FileOffer(
            wire::FileOffer {
                files: Some(wire::FileList { transfer_id, entries }),
            },
        )));
        let outgoing = Outgoing { files, done: 0 };
        out.push(TransferAction::Progress(outgoing.progress(transfer_id, None)));
        self.outgoing.insert(transfer_id, outgoing);
    }

    fn answered(&mut self, answer: &wire::FileOfferAnswer, out: &mut Vec<TransferAction>) {
        if answer.accepted {
            return;
        }
        if let Some(outgoing) = self.outgoing.remove(&answer.transfer_id) {
            let refusal =
                wire::FileRefusal::try_from(answer.refusal).unwrap_or(wire::FileRefusal::Unavailable);
            out.push(TransferAction::Progress(
                outgoing.progress(answer.transfer_id, Some(refusal)),
            ));
        }
    }

    fn file_requested(&self, stream: u64, request: &wire::FileRequest, out: &mut Vec<TransferAction>) {
        let file = self
            .outgoing
            .get(&request.transfer_id)
            .and_then(|outgoing| outgoing.files.get(usize::try_from(request.index).ok()?))
            .filter(|file| !file.directory && request.offset <= file.size);
        out.push(match file {
            Some(file) => TransferAction::ServeFile {
                stream,
                transfer_id: request.transfer_id,
                path: file.path.clone(),
                offset: request.offset,
            },
            None => TransferAction::RefuseFile { stream },
        });
    }

    fn served(&mut self, transfer_id: u64, bytes: u64, out: &mut Vec<TransferAction>) {
        if let Some(outgoing) = self.outgoing.get_mut(&transfer_id) {
            outgoing.done += bytes;
            out.push(TransferAction::Progress(outgoing.progress(transfer_id, None)));
        }
    }

    fn receive(&mut self, folder: PathBuf, out: &mut Vec<TransferAction>) {
        if let Some(incoming) = self
            .incoming
            .as_mut()
            .filter(|incoming| incoming.folder.is_none())
        {
            incoming.folder = Some(folder.clone());
            out.push(TransferAction::ListFolder(folder));
        }
    }

    fn folder_listed(&mut self, names: &[String], free_bytes: Option<u64>, out: &mut Vec<TransferAction>) {
        let Some(incoming) = self.incoming.as_mut().filter(|incoming| incoming.plan.is_empty()) else {
            return;
        };
        if free_bytes.is_some_and(|free| incoming.bytes_to_write() > free) {
            incoming.folder = None;
            out.push(TransferAction::Progress(
                incoming.progress(Some(wire::FileRefusal::NoSpace)),
            ));
            return;
        }
        incoming.plan(names);
        incoming.advance(out);
    }

    fn fetched(
        &mut self,
        transfer_id: u64,
        index: u32,
        received: u64,
        complete: bool,
        out: &mut Vec<TransferAction>,
    ) {
        let linked = self.abilities.is_some();
        let Some(incoming) = self.incoming.as_mut() else {
            return;
        };
        if incoming.list.transfer_id != transfer_id || usize::try_from(index).ok() != Some(incoming.index) {
            return;
        }
        incoming.done = incoming.finished + received;
        if complete || incoming.attempts >= FETCH_ATTEMPTS {
            incoming.finished = incoming.done;
            incoming.index += 1;
            incoming.attempts = 0;
            incoming.advance(out);
        } else if linked {
            incoming.attempts += 1;
            incoming.fetch(received, out);
        } else {
            incoming.parked = Some(received);
        }
        out.push(TransferAction::Progress(incoming.progress(None)));
        if incoming.index >= incoming.list.entries.len() {
            self.incoming = None;
            out.push(TransferAction::IncomingFiles(Vec::new()));
        }
    }

    fn tick(&mut self, now_us: u64, out: &mut Vec<TransferAction>) {
        let expired: Vec<u64> = self
            .pulls
            .iter()
            .filter(|&(_, &(deadline, _))| deadline <= now_us)
            .map(|(&paste, _)| paste)
            .collect();
        for paste in expired {
            self.pulls.remove(&paste);
            out.push(TransferAction::Deliver { paste, data: None });
        }
    }
}

impl Outgoing {
    fn progress(&self, id: u64, refusal: Option<wire::FileRefusal>) -> TransferProgress {
        TransferProgress {
            id,
            incoming: false,
            name: top_name(self.files.first().map(|file| file.name.as_str())),
            done_bytes: self.done,
            total_bytes: self.files.iter().map(|file| file.size).sum(),
            refusal,
        }
    }
}

impl Incoming {
    fn plan(&mut self, names: &[String]) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let mut taken: BTreeSet<String> = names.iter().map(|name| name.to_lowercase()).collect();
        let mut renamed: BTreeMap<String, String> = BTreeMap::new();
        self.plan = self
            .list
            .entries
            .iter()
            .map(|entry| {
                let mut parts = safe_relative(&entry.path)?;
                let top = renamed.entry(parts[0].clone()).or_insert_with(|| {
                    let unique = unique_name(&parts[0], |name| taken.contains(&name.to_lowercase()));
                    taken.insert(unique.to_lowercase());
                    unique
                });
                parts[0].clone_from(top);
                Some(parts.iter().fold(folder.clone(), |path, part| path.join(part)))
            })
            .collect();
    }

    fn advance(&mut self, out: &mut Vec<TransferAction>) {
        while let Some(entry) = self.list.entries.get(self.index) {
            match self.plan.get(self.index).cloned().flatten() {
                Some(dest) if entry.directory => out.push(TransferAction::MakeDir(dest)),
                Some(_) => return self.fetch(0, out),
                None => {}
            }
            self.index += 1;
        }
    }

    fn fetch(&self, offset: u64, out: &mut Vec<TransferAction>) {
        if let (Some(Some(dest)), Ok(index)) = (self.plan.get(self.index), u32::try_from(self.index)) {
            out.push(TransferAction::Fetch {
                transfer_id: self.list.transfer_id,
                index,
                offset,
                dest: dest.clone(),
            });
        }
    }

    fn bytes_to_write(&self) -> u64 {
        self.list
            .entries
            .iter()
            .filter(|entry| !entry.directory && safe_relative(&entry.path).is_some())
            .fold(0, |sum, entry| sum.saturating_add(entry.size))
    }

    fn progress(&self, refusal: Option<wire::FileRefusal>) -> TransferProgress {
        TransferProgress {
            id: self.list.transfer_id,
            incoming: true,
            name: top_name(self.list.entries.first().map(|entry| entry.path.as_str())),
            done_bytes: self.done,
            total_bytes: self.list.entries.iter().map(|entry| entry.size).sum(),
            refusal,
        }
    }
}

impl StateMachine for Transfers {
    type Event = TransferEvent;
    type Action = TransferAction;

    fn handle(&mut self, now_us: u64, event: TransferEvent, out: &mut Vec<TransferAction>) {
        match event {
            TransferEvent::Enable(abilities) => self.enable(abilities, out),
            TransferEvent::Disable => self.disable(out),
            TransferEvent::LocalCopied(formats) => self.offer(&formats, Vec::new(), out),
            TransferEvent::Pasted(items) => {
                let formats: Vec<ClipboardFormat> = items.iter().map(ClipboardData::format).collect();
                self.offer(&formats, items, out);
            }
            TransferEvent::HostOffer(offer) => self.host_offer(&offer, out),
            TransferEvent::ClipboardRequested { stream, request } => {
                self.clipboard_requested(stream, &request, out);
            }
            TransferEvent::PasteNeeded { paste, format } => self.paste_needed(now_us, paste, format, out),
            TransferEvent::Pulled { paste, data } => self.pulled(paste, data, out),
            TransferEvent::FileListPulled { data, .. } => self.file_list(data, out),
            TransferEvent::SendFiles(paths) => {
                if self.abilities.is_some_and(|abilities| abilities.control) {
                    out.push(TransferAction::ScanFiles(paths));
                }
            }
            TransferEvent::Scanned(files) => self.scanned(files, out),
            TransferEvent::OfferAnswered(answer) => self.answered(&answer, out),
            TransferEvent::FileRequested { stream, request } => self.file_requested(stream, &request, out),
            TransferEvent::Served { transfer_id, bytes } => self.served(transfer_id, bytes, out),
            TransferEvent::ReceiveFiles(folder) => self.receive(folder, out),
            TransferEvent::FolderListed { names, free_bytes } => self.folder_listed(&names, free_bytes, out),
            TransferEvent::Fetched {
                transfer_id,
                index,
                received,
                complete,
            } => self.fetched(transfer_id, index, received, complete, out),
            TransferEvent::Tick => self.tick(now_us, out),
        }
    }

    fn next_deadline(&self) -> Option<u64> {
        self.pulls.values().map(|&(deadline, _)| deadline).min()
    }
}

pub(crate) fn encode_clipboard(data: ClipboardData) -> Option<Bytes> {
    match data {
        ClipboardData::Text(text) | ClipboardData::Html(text) => Some(Bytes::from(text)),
        ClipboardData::Png(png) => Some(png),
        ClipboardData::Files(_) => None,
    }
}

fn decode_clipboard(format: ClipboardFormat, bytes: Bytes) -> Option<ClipboardData> {
    match format {
        ClipboardFormat::Text => String::from_utf8(bytes.to_vec()).ok().map(ClipboardData::Text),
        ClipboardFormat::Html => String::from_utf8(bytes.to_vec()).ok().map(ClipboardData::Html),
        ClipboardFormat::Png => Some(ClipboardData::Png(bytes)),
        ClipboardFormat::Files => None,
    }
}

fn top_name(path: Option<&str>) -> String {
    path.and_then(|path| path.split(['/', '\\']).find(|part| !part.is_empty()))
        .unwrap_or_default()
        .to_owned()
}

#[cfg(test)]
mod tests;
