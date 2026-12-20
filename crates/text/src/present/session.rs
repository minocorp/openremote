use openremote_proto::{ui, wire};

use super::problem;
use crate::keys;
use crate::number::{milliseconds, size, tenths};
use crate::words::Words;

type Phase = ui::session_phase::Phase;

pub(super) fn fill(words: Words, session: &mut ui::SessionView, machine: Option<&ui::Machine>) {
    let name = machine.map_or("", |machine| machine.name.as_str());
    name.clone_into(&mut session.title);
    (session.thumbnail_path, session.thumbnail_version) =
        machine.map_or_default(|machine| (machine.thumbnail_path.clone(), machine.thumbnail_version));
    if let Some(notice) = &mut session.notice {
        problem::fill(words, notice, name);
    }
    session.screen_label = words.fill("session.remote_screen", &[("name", name)]);
    session.stage = Some(stage(words, session.phase.as_mut(), name));
    session.tools = Some(toolbar(words, session));
    session.connection = connection(words, session);
    session.incoming = session
        .incoming_files
        .iter()
        .map(|file| file_row(words, file))
        .collect();
    session.files_progress = files_progress(words, &session.transfers);
    for transfer in &mut session.transfers {
        transfer.title = refusal(words, transfer, name);
    }
}

pub(super) fn code(words: Words, code: &str) -> ui::ApprovalCode {
    let digits: Vec<String> = code.chars().map(String::from).collect();
    ui::ApprovalCode {
        grouped: grouped(code),
        spoken: words.fill("phase.awaiting_approval.code", &[("digits", &digits.join(" "))]),
    }
}

pub(super) fn grouped(code: &str) -> String {
    let digits: Vec<char> = code.chars().collect();
    digits
        .chunks(3)
        .map(|group| group.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

fn stage(words: Words, phase: Option<&mut ui::SessionPhase>, name: &str) -> ui::StageView {
    let named = |key: &str| words.fill(key, &[("name", name)]);
    let (text, code, backdrop) = match phase.and_then(|phase| phase.phase.as_mut()) {
        None | Some(Phase::Starting(())) => (named("phase.starting.title"), None, ui::StageBackdrop::Clear),
        Some(Phase::Authenticating(())) => (
            words.get("phase.authenticating.title"),
            None,
            ui::StageBackdrop::Clear,
        ),
        Some(Phase::AwaitingApproval(approval)) => (
            named("phase.awaiting_approval.prompt"),
            Some(code(words, &approval.code)),
            ui::StageBackdrop::Blurred,
        ),
        Some(Phase::AwaitingTakeOver(busy)) => (
            words.fill("phase.awaiting_take_over.title", &[("device", &busy.device_name)]),
            None,
            ui::StageBackdrop::Blurred,
        ),
        Some(Phase::Streaming(())) => (named("phase.streaming.title"), None, ui::StageBackdrop::Clear),
        Some(Phase::Reconnecting(())) => (
            words.get("phase.reconnecting.title"),
            None,
            ui::StageBackdrop::Faded,
        ),
    };
    ui::StageView {
        text,
        code,
        backdrop: backdrop.into(),
    }
}

fn toolbar(words: Words, session: &ui::SessionView) -> ui::SessionToolbar {
    let view_only = session.role() == wire::Role::View;
    let display_number = display_number(session);
    let files_badge = if view_only {
        0
    } else {
        u32::try_from(session.incoming_files.len()).unwrap_or(u32::MAX)
    };
    ui::SessionToolbar {
        display: display_label(words, session, display_number),
        display_number,
        files: files_label(words, view_only, files_badge),
        files_badge,
        keyboard: !view_only,
        view_only,
    }
}

fn display_number(session: &ui::SessionView) -> u32 {
    if session.displays.len() < 2 {
        return 0;
    }
    session
        .displays
        .iter()
        .position(|display| display.id == session.active_display)
        .and_then(|index| u32::try_from(index + 1).ok())
        .unwrap_or(0)
}

fn display_label(words: Words, session: &ui::SessionView, number: u32) -> String {
    match (session.displays.is_empty(), number) {
        (true, _) => String::new(),
        (false, 0) => words.get("session.tools.display"),
        (false, number) => words.fill("session.tools.display_number", &[("number", &number.to_string())]),
    }
}

fn files_label(words: Words, view_only: bool, incoming: u32) -> String {
    match (view_only, incoming) {
        (true, _) => String::new(),
        (false, 0) => words.get("session.tools.files"),
        (false, count) => words.fill("session.tools.files_incoming", &[("count", &count.to_string())]),
    }
}

fn connection(words: Words, session: &ui::SessionView) -> Vec<ui::StatRow> {
    let row = |label: &str, value: String| ui::StatRow {
        label: words.get(label),
        value,
        detail: String::new(),
    };
    let mut rows = Vec::new();
    if let Some(path) = keys::path_key(session.path()) {
        rows.push(row("session.connection.path", words.get(path)));
    }
    let Some(stats) = &session.stats else {
        return rows;
    };
    rows.push(row(
        "session.connection.rtt",
        words.fill(
            "session.connection.milliseconds",
            &[("value", &stats.rtt_ms.to_string())],
        ),
    ));
    if let Some(pixels) = stats.pixel_size {
        rows.push(row(
            "session.connection.screen",
            words.fill(
                "session.connection.pixels",
                &[
                    ("width", &pixels.width.to_string()),
                    ("height", &pixels.height.to_string()),
                    ("fps", &stats.fps.to_string()),
                ],
            ),
        ));
    }
    if let Some(codec) = keys::codec_key(stats.codec()) {
        rows.push(row("session.connection.codec", words.get(codec)));
    }
    rows.push(row(
        "session.connection.bitrate",
        words.fill(
            "session.connection.megabits",
            &[("value", &tenths(stats.bitrate_bps, 1_000_000))],
        ),
    ));
    if let Some(latency) = stats.latency {
        rows.push(latency_row(words, latency));
    }
    rows
}

fn latency_row(words: Words, latency: ui::LatencySplit) -> ui::StatRow {
    let total = latency
        .host_us
        .saturating_add(latency.network_us)
        .saturating_add(latency.decode_us)
        .saturating_add(latency.present_us);
    ui::StatRow {
        label: words.get("session.connection.latency"),
        value: milliseconds(words, total),
        detail: words.fill(
            "session.connection.latency_split",
            &[
                ("host", &milliseconds(words, latency.host_us)),
                ("network", &milliseconds(words, latency.network_us)),
                ("decode", &milliseconds(words, latency.decode_us)),
                ("present", &milliseconds(words, latency.present_us)),
            ],
        ),
    }
}

fn file_row(words: Words, file: &wire::FileEntry) -> ui::FileRow {
    ui::FileRow {
        name: file.path.rsplit('/').next().unwrap_or_default().to_owned(),
        size: if file.directory {
            String::new()
        } else {
            size(words, file.size)
        },
    }
}

fn refusal(words: Words, transfer: &ui::Transfer, host: &str) -> String {
    keys::file_refusal_key(transfer.refusal()).map_or_default(|key| words.fill(key, &[("name", host)]))
}

fn files_progress(words: Words, transfers: &[ui::Transfer]) -> Option<ui::FilesProgress> {
    let moving: Vec<&ui::Transfer> = transfers.iter().filter(|transfer| moving(transfer)).collect();
    let sum = |bytes: fn(&ui::Transfer) -> u64| {
        moving
            .iter()
            .map(|transfer| bytes(transfer))
            .fold(0, u64::saturating_add)
    };
    let total_bytes = sum(|transfer| transfer.total_bytes);
    (total_bytes > 0).then(|| ui::FilesProgress {
        title: progress_title(words, &moving),
        done_bytes: sum(|transfer| transfer.done_bytes),
        total_bytes,
    })
}

fn moving(transfer: &ui::Transfer) -> bool {
    transfer.refusal() == wire::FileRefusal::Unspecified && transfer.done_bytes < transfer.total_bytes
}

fn progress_title(words: Words, moving: &[&ui::Transfer]) -> String {
    if let [only] = moving {
        let key = if only.incoming {
            "session.files.receiving"
        } else {
            "session.files.sending"
        };
        return words.fill(key, &[("file", &only.name)]);
    }
    let key = match (
        moving.iter().all(|transfer| transfer.incoming),
        moving.iter().any(|transfer| transfer.incoming),
    ) {
        (true, _) => "session.files.receiving_many",
        (false, false) => "session.files.sending_many",
        (false, true) => "session.files.transferring_many",
    };
    words.fill(key, &[("count", &moving.len().to_string())])
}
