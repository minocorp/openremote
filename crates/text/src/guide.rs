use openremote_proto::ui;

use crate::words::Words;

struct Entry {
    title: &'static str,
    steps: &'static [&'static str],
}

pub fn has_guide(key: &str) -> bool {
    entry(key).is_some()
}

pub(crate) fn fill(words: Words, guide: &mut ui::Guide) {
    if let Some(entry) = entry(&guide.key) {
        guide.title = words.get(entry.title);
        guide.steps = entry.steps.iter().map(|step| words.get(step)).collect();
    }
}

fn entry(key: &str) -> Option<Entry> {
    match key {
        "problem.tailscale_stopped" => Some(Entry {
            title: "help.tailscale_stopped.title",
            steps: &["help.tailscale_stopped.step1", "help.tailscale_stopped.step2"],
        }),
        "problem.tailscale_needs_login" => Some(Entry {
            title: "help.tailscale_needs_login.title",
            steps: &[
                "help.tailscale_needs_login.step1",
                "help.tailscale_needs_login.step2",
            ],
        }),
        "problem.not_allowed.other_owner" => Some(Entry {
            title: "help.other_owner.title",
            steps: &["help.other_owner.step1", "help.other_owner.step2"],
        }),
        "problem.not_allowed.unknown" => Some(Entry {
            title: "help.no_access.title",
            steps: &["help.no_access.step1", "help.no_access.step2"],
        }),
        "problem.host_disabled" => Some(Entry {
            title: "help.host_disabled.title",
            steps: &["help.host_disabled.step1", "help.host_disabled.step2"],
        }),
        "problem.update_required.host" => Some(Entry {
            title: "help.update_host.title",
            steps: &["help.update_host.step1", "help.update_host.step2"],
        }),
        "problem.permission_missing.screen" => Some(Entry {
            title: "help.screen_permission.title",
            steps: &[
                "help.screen_permission.step1",
                "help.screen_permission.step2",
                "help.screen_permission.step3",
            ],
        }),
        "problem.permission_missing.input" => Some(Entry {
            title: "help.input_permission.title",
            steps: &[
                "help.input_permission.step1",
                "help.input_permission.step2",
                "help.input_permission.step3",
            ],
        }),
        "problem.locked_unviewable" => Some(Entry {
            title: "help.locked.title",
            steps: &["help.locked.step1", "help.locked.step2", "help.locked.step3"],
        }),
        "problem.host_needs_consent" => Some(Entry {
            title: "help.screen_sharing.title",
            steps: &["help.screen_sharing.step1", "help.screen_sharing.step2"],
        }),
        "problem.no_usable_codec" => Some(Entry {
            title: "help.video_format.title",
            steps: &["help.video_format.step1", "help.video_format.step2"],
        }),
        "problem.relayed" => Some(Entry {
            title: "help.relayed.title",
            steps: &["help.relayed.step1", "help.relayed.step2", "help.relayed.step3"],
        }),
        "problem.host_not_manageable" => Some(Entry {
            title: "help.host_not_manageable.title",
            steps: &["help.host_not_manageable.step1"],
        }),
        "end.access_revoked" => Some(Entry {
            title: "help.access_revoked.title",
            steps: &["help.access_revoked.step1", "help.access_revoked.step2"],
        }),
        _ => None,
    }
}
