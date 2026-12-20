use std::collections::VecDeque;
use std::path::PathBuf;

use openremote_proto::wire::{FileList, FileRequest};

use crate::files::{bytes_to_write, plan};
use crate::machine::ConnId;

const TRIES_PER_LINK: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FetchEnd {
    Complete,
    Refused,
    Broken { link_closed: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Fetched {
    pub(crate) conn: ConnId,
    pub(crate) transfer_id: u64,
    pub(crate) index: u32,
    pub(crate) received: u64,
    pub(crate) end: FetchEnd,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum UploadEvent {
    Accepted { files: FileList, folder: PathBuf },
    Listed { transfer_id: u64, names: Vec<String> },
    Fetched(Fetched),
    Linked(Option<ConnId>),
    Forget,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum UploadOp {
    Measure {
        transfer_id: u64,
        folder: PathBuf,
    },
    List {
        transfer_id: u64,
        folder: PathBuf,
    },
    MakeDir(PathBuf),
    Fetch {
        conn: ConnId,
        request: FileRequest,
        path: PathBuf,
    },
    Discard(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Idle,
    Running(ConnId),
    Parked(u64),
}

#[derive(Debug)]
struct Upload {
    files: FileList,
    folder: PathBuf,
    plan: Option<Vec<Option<PathBuf>>>,
    index: u32,
    step: Step,
    tries: u32,
}

#[derive(Debug, Default)]
pub(crate) struct Uploads {
    link: Option<ConnId>,
    queue: VecDeque<Upload>,
}

impl Uploads {
    pub(crate) fn handle(&mut self, event: UploadEvent, out: &mut Vec<UploadOp>) {
        match event {
            UploadEvent::Accepted { files, folder } => self.accept(files, folder, out),
            UploadEvent::Listed { transfer_id, names } => self.listed(transfer_id, &names, out),
            UploadEvent::Fetched(fetched) => self.fetched(fetched, out),
            UploadEvent::Linked(link) => self.linked(link, out),
            UploadEvent::Forget => self.forget(out),
        }
    }

    pub(crate) fn queued_bytes(&self) -> u64 {
        self.queue
            .iter()
            .map(Upload::remaining_bytes)
            .fold(0, u64::saturating_add)
    }

    fn accept(&mut self, files: FileList, folder: PathBuf, out: &mut Vec<UploadOp>) {
        self.queue.push_back(Upload {
            files,
            folder,
            plan: None,
            index: 0,
            step: Step::Idle,
            tries: 0,
        });
        if self.queue.len() == 1 {
            self.list_next(out);
        }
    }

    fn list_next(&self, out: &mut Vec<UploadOp>) {
        if let Some(upload) = self.queue.front() {
            out.push(UploadOp::List {
                transfer_id: upload.files.transfer_id,
                folder: upload.folder.clone(),
            });
        }
    }

    fn listed(&mut self, transfer_id: u64, names: &[String], out: &mut Vec<UploadOp>) {
        let link = self.link;
        let Some(upload) = self
            .queue
            .front_mut()
            .filter(|upload| upload.files.transfer_id == transfer_id && upload.plan.is_none())
        else {
            return;
        };
        upload.plan = Some(plan(&upload.files.entries, &upload.folder, names));
        upload.advance(link, out);
        self.finish(out);
    }

    fn fetched(&mut self, fetched: Fetched, out: &mut Vec<UploadOp>) {
        let link = self.link;
        let Some(upload) = self.queue.front_mut().filter(|upload| upload.awaits(&fetched)) else {
            return;
        };
        match fetched.end {
            FetchEnd::Complete => upload.next(link, out),
            FetchEnd::Refused => upload.give_up(link, out),
            FetchEnd::Broken { link_closed } => upload.broken(link, fetched, link_closed, out),
        }
        self.finish(out);
    }

    fn linked(&mut self, link: Option<ConnId>, out: &mut Vec<UploadOp>) {
        self.link = link;
        if let Some(upload) = self.queue.front_mut() {
            upload.tries = 0;
            if let Step::Parked(offset) = upload.step {
                upload.fetch(link, offset, out);
            }
        }
    }

    fn forget(&mut self, out: &mut Vec<UploadOp>) {
        if let Some(path) = self.queue.front().and_then(Upload::partial) {
            out.push(UploadOp::Discard(path));
        }
        *self = Self::default();
    }

    fn finish(&mut self, out: &mut Vec<UploadOp>) {
        if self.queue.front().is_some_and(Upload::done) {
            self.queue.pop_front();
            self.list_next(out);
        }
    }
}

impl Upload {
    fn slot(&self) -> usize {
        usize::try_from(self.index).unwrap_or(usize::MAX)
    }

    fn path(&self) -> Option<PathBuf> {
        self.plan.as_ref()?.get(self.slot()).cloned().flatten()
    }

    fn partial(&self) -> Option<PathBuf> {
        match self.step {
            Step::Running(_) | Step::Parked(_) => self.path(),
            Step::Idle => None,
        }
    }

    fn remaining_bytes(&self) -> u64 {
        self.files.entries.get(self.slot()..).map_or(0, bytes_to_write)
    }

    fn done(&self) -> bool {
        self.plan.as_ref().is_some_and(|plan| self.slot() >= plan.len())
    }

    fn awaits(&self, fetched: &Fetched) -> bool {
        self.files.transfer_id == fetched.transfer_id
            && self.index == fetched.index
            && self.step == Step::Running(fetched.conn)
    }

    fn advance(&mut self, link: Option<ConnId>, out: &mut Vec<UploadOp>) {
        while !self.done() {
            let directory = self
                .files
                .entries
                .get(self.slot())
                .is_some_and(|entry| entry.directory);
            match self.path() {
                Some(path) if directory => out.push(UploadOp::MakeDir(path)),
                Some(_) => return self.fetch(link, 0, out),
                None => {}
            }
            self.index += 1;
        }
    }

    fn fetch(&mut self, link: Option<ConnId>, offset: u64, out: &mut Vec<UploadOp>) {
        match (link, self.path()) {
            (Some(conn), Some(path)) => {
                self.tries += 1;
                self.step = Step::Running(conn);
                out.push(UploadOp::Fetch {
                    conn,
                    request: FileRequest {
                        transfer_id: self.files.transfer_id,
                        index: self.index,
                        offset,
                    },
                    path,
                });
            }
            _ => self.step = Step::Parked(offset),
        }
    }

    fn broken(&mut self, link: Option<ConnId>, fetched: Fetched, link_closed: bool, out: &mut Vec<UploadOp>) {
        if link != Some(fetched.conn) {
            self.tries = 0;
            self.fetch(link, fetched.received, out);
        } else if link_closed {
            self.step = Step::Parked(fetched.received);
        } else if self.tries < TRIES_PER_LINK {
            self.fetch(link, fetched.received, out);
        } else {
            self.give_up(link, out);
        }
    }

    fn give_up(&mut self, link: Option<ConnId>, out: &mut Vec<UploadOp>) {
        if let Some(path) = self.path() {
            out.push(UploadOp::Discard(path));
        }
        self.next(link, out);
    }

    fn next(&mut self, link: Option<ConnId>, out: &mut Vec<UploadOp>) {
        self.step = Step::Idle;
        self.tries = 0;
        self.index += 1;
        self.advance(link, out);
    }
}

#[cfg(test)]
mod tests;
