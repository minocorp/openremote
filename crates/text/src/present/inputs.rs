use std::mem;

use openremote_proto::{ipc, ui, wire};

type Phase = ui::session_phase::Phase;

pub(super) fn clear(state: &mut ui::AppState) {
    if let Some(problem) = &mut state.problem {
        clear_problem(problem);
    }
    for machine in &mut state.machines {
        clear_machine(machine);
    }
    for hidden in &mut state.hidden_machines {
        hidden.hint = None;
        clear_remedy(hidden.remedy.as_mut());
    }
    for session in &mut state.sessions {
        clear_session(session);
    }
    if let Some(pairing) = &mut state.pairing {
        pairing.name.clear();
        if let Some(problem) = &mut pairing.problem {
            clear_problem(problem);
        }
    }
    if let Some(setup) = &mut state.setup {
        for item in &mut setup.steps {
            item.set_input_access(ui::InputAccess::Unspecified);
        }
    }
    if let Some(host) = &mut state.host {
        clear_host(host);
    }
}

pub(super) fn clear_notice(notice: &mut ui::Notice) {
    notice.notice = None;
    for action in &mut notice.actions {
        action.label.clear();
    }
}

fn clear_problem(problem: &mut ui::Problem) {
    problem.problem = None;
    clear_remedy(problem.remedy.as_mut());
}

fn clear_remedy(remedy: Option<&mut ui::Remedy>) {
    if let Some(remedy) = remedy {
        remedy.label.clear();
    }
}

fn clear_machine(machine: &mut ui::Machine) {
    machine.set_os(wire::Os::Unspecified);
    machine.status = None;
    machine.busy = None;
    if let Some(problem) = &mut machine.problem {
        clear_problem(problem);
    }
    if let Some(cause) = machine.ending.as_mut().and_then(|ending| ending.cause.as_mut()) {
        clear_ending(cause);
    }
}

fn clear_session(session: &mut ui::SessionView) {
    session.set_role(wire::Role::Unspecified);
    session.set_path(ui::Path::Unspecified);
    session.incoming_files.clear();
    session.stats = None;
    if let Some(notice) = &mut session.notice {
        clear_problem(notice);
    }
    for transfer in &mut session.transfers {
        transfer.incoming = false;
        transfer.name.clear();
        transfer.done_bytes = 0;
        transfer.total_bytes = 0;
    }
    if let Some(phase) = session.phase.as_mut().and_then(|phase| phase.phase.as_mut()) {
        clear_phase(phase);
    }
}

fn clear_phase(phase: &mut Phase) {
    match phase {
        Phase::AwaitingApproval(approval) => approval.code.clear(),
        Phase::AwaitingTakeOver(busy) => *busy = wire::Busy::default(),
        Phase::Starting(()) | Phase::Authenticating(()) | Phase::Streaming(()) | Phase::Reconnecting(()) => {}
    }
}

fn clear_ending(cause: &mut ui::EndCause) {
    cause.cause = None;
    cause.by_device.clear();
    clear_remedy(cause.remedy.as_mut());
}

fn clear_host(host: &mut ipc::HostStatus) {
    host.set_readiness(ipc::Readiness::Unspecified);
    host.current = None;
    for request in &mut host.approval_requests {
        clear_request(request);
    }
}

fn clear_request(request: &mut ipc::ApprovalRequest) {
    *request = ipc::ApprovalRequest {
        key_sha256: mem::take(&mut request.key_sha256),
        ..ipc::ApprovalRequest::default()
    };
}
