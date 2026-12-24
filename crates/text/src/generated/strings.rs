#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    En,
    Ko,
}

impl Language {
    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "en" => Some(Self::En),
            "ko" => Some(Self::Ko),
            _ => None,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Ko => "ko",
        }
    }
}

pub fn text(language: Language, key: &str) -> Option<&'static str> {
    let table = match language {
        Language::En => EN,
        Language::Ko => KO,
    };
    table
        .binary_search_by(|(candidate, _)| candidate.cmp(&key))
        .ok()
        .map(|index| table[index].1)
}

const EN: &[(&str, &str)] = &[
    ("approval.approve", "Approve"),
    ("approval.deny", "Deny"),
    ("approval.header", "Approval Request"),
    ("approval.request", "{user}’s {device} wants to connect"),
    ("approval.request_from_device", "{device} wants to connect"),
    ("approval.subtitle", "Wants to sign in with biometrics"),
    ("card.busy.control", "Controlled from {user}’s {device}"),
    ("card.busy.device_control", "Controlled from {device}"),
    ("card.busy.device_view", "Viewed from {device}"),
    ("card.busy.mine_control", "Controlled from your {device}"),
    ("card.busy.mine_view", "Viewed from your {device}"),
    ("card.busy.view", "Viewed from {user}’s {device}"),
    ("card.locked", "Locked"),
    ("card.menu.forget_host_key", "Forget Host Key"),
    ("card.menu.forget_machine", "Remove from List"),
    ("card.menu.view_only", "Connect View-Only"),
    ("card.offline", "Turned off {ago}"),
    ("card.offline_unknown", "Off"),
    ("codec.h264", "H.264"),
    ("codec.hevc", "HEVC"),
    ("common.close", "Close"),
    ("deny_hint.host_tagged.short", "Needs policy"),
    ("deny_hint.other_owner.short", "Needs {owner}’s OK"),
    ("deny_hint.unknown.short", "No access"),
    ("diagnostics.events", "Recent events"),
    ("diagnostics.sessions", "Sessions"),
    ("diagnostics.title", "OpenRemote diagnostics"),
    ("end.access_revoked.action", "Show Me How"),
    ("end.access_revoked.title", "You no longer have access to {name}"),
    ("end.capture_lost.action", "Reconnect"),
    ("end.capture_lost.title", "{name}’s screen is no longer available"),
    ("end.host_disabled.action", "Close"),
    ("end.host_disabled.title", "{name} turned off remote access"),
    ("end.host_ended.action", "Close"),
    ("end.host_ended.title", "Someone at {name} ended the session"),
    ("end.host_shutting_down.action", "Notify Me When It’s On"),
    ("end.host_shutting_down.title", "{name} is restarting"),
    ("end.taken_over.action", "View Here Again"),
    ("end.taken_over.title", "Now viewing on {device}"),
    ("file_refusal.invalid_name.title", "This name can’t be sent"),
    ("file_refusal.no_space.title", "{name} is out of space"),
    (
        "file_refusal.not_allowed.title",
        "View-only sessions can’t send files",
    ),
    ("file_refusal.unavailable.title", "{name} doesn’t accept files"),
    (
        "help.access_revoked.step1",
        "In OpenRemote settings on that computer, check that this device is among the approved devices",
    ),
    (
        "help.access_revoked.step2",
        "If it is, ask your administrator whether the Tailscale policy changed",
    ),
    ("help.access_revoked.title", "Get Back In"),
    (
        "help.host_disabled.step1",
        "On that computer, open OpenRemote and go to Settings",
    ),
    (
        "help.host_disabled.step2",
        "Turn on “Allow other devices to connect to this computer”",
    ),
    ("help.host_disabled.title", "Turn On Remote Access"),
    (
        "help.host_not_manageable.step1",
        "Open OpenRemote from the account that is signed in at this computer’s own screen",
    ),
    ("help.host_not_manageable.title", "Where to Change Remote Access"),
    (
        "help.input_permission.step1",
        "On that computer, open OpenRemote and go to Settings",
    ),
    (
        "help.input_permission.step2",
        "Under Permissions, click Allow next to the item that isn’t allowed yet",
    ),
    (
        "help.input_permission.step3",
        "When System Settings opens, let OpenRemote control the computer",
    ),
    ("help.input_permission.title", "Allow Control"),
    ("help.locked.step1", "Unlock that computer in person"),
    (
        "help.locked.step2",
        "If it locks after every session, turn off “Lock the screen when a session ends” in its OpenRemote settings",
    ),
    (
        "help.locked.step3",
        "On Linux, install the openremote-system package to see the sign-in screen too",
    ),
    ("help.locked.title", "View a Locked Computer"),
    (
        "help.no_access.step1",
        "If it’s your computer, check that both devices are signed in to the same Tailscale account",
    ),
    (
        "help.no_access.step2",
        "If it’s someone else’s, ask the owner to let you in with their Tailscale policy",
    ),
    ("help.no_access.title", "Get Access"),
    (
        "help.other_owner.step1",
        "Ask the owner to let you in with their Tailscale policy",
    ),
    (
        "help.other_owner.step2",
        "Once they do, you can connect from this list",
    ),
    ("help.other_owner.title", "Connect to Someone Else’s Computer"),
    (
        "help.relayed.step1",
        "Tailscale couldn’t link the two devices directly, so traffic goes through a relay",
    ),
    (
        "help.relayed.step2",
        "On a work or public network, try another network",
    ),
    (
        "help.relayed.step3",
        "At home, try turning on UPnP or NAT-PMP on your router",
    ),
    ("help.relayed.title", "Connect Without a Relay"),
    (
        "help.screen_permission.step1",
        "On that computer, open OpenRemote and go to Settings",
    ),
    (
        "help.screen_permission.step2",
        "Under Permissions, click Allow next to the screen item",
    ),
    (
        "help.screen_permission.step3",
        "When System Settings opens, turn on OpenRemote",
    ),
    ("help.screen_permission.title", "Allow Showing the Screen"),
    (
        "help.screen_sharing.step1",
        "At that computer, open OpenRemote and go to Settings",
    ),
    (
        "help.screen_sharing.step2",
        "Click Allow next to Screen sharing consent and choose the screen to share",
    ),
    ("help.screen_sharing.title", "Allow Screen Sharing Again"),
    (
        "help.tailscale_needs_login.step1",
        "On Windows, click the Tailscale icon in the taskbar and sign in",
    ),
    (
        "help.tailscale_needs_login.step2",
        "On Linux, run sudo tailscale up in a terminal and open the address it prints",
    ),
    ("help.tailscale_needs_login.title", "Sign In to Tailscale"),
    (
        "help.tailscale_stopped.step1",
        "On Windows, click the Tailscale icon in the taskbar and connect",
    ),
    (
        "help.tailscale_stopped.step2",
        "On Linux, run sudo tailscale up in a terminal",
    ),
    ("help.tailscale_stopped.title", "Turn On Tailscale"),
    (
        "help.update_host.step1",
        "On that computer, open github.com/minocorp/openremote/releases",
    ),
    (
        "help.update_host.step2",
        "Download the latest version and install it",
    ),
    ("help.update_host.title", "Update OpenRemote on That Computer"),
    ("help.video_format.step1", "Update OpenRemote on both devices"),
    (
        "help.video_format.step2",
        "If that doesn’t help, update the graphics driver on that computer",
    ),
    ("help.video_format.title", "Find a Shared Video Format"),
    ("home.add", "Add Computer"),
    ("home.card", "{name}, {os}, {status}"),
    ("home.connect", "Connect"),
    (
        "home.empty",
        "Install OpenRemote on your other computers and they’ll show up here",
    ),
    ("home.hidden", "Not Reachable Yet"),
    ("home.install", "Install on Another Device…"),
    ("home.title", "Computers"),
    ("home.tooltip", "{name} · {status}"),
    ("host.end", "Disconnect"),
    ("host.idle", "No devices connected"),
    ("host.open", "Open OpenRemote"),
    ("host.quit", "Quit OpenRemote"),
    ("host.settings", "Settings…"),
    (
        "keyboard.caps_lock_switches_input",
        "Caps Lock Switches Input Language",
    ),
    ("keyboard.send_ctrl_alt_del", "Send Ctrl+Alt+Del"),
    ("keyboard.swap_command_control", "Swap ⌘ and Ctrl"),
    ("machine.status.checking", "Checking"),
    ("machine.status.online.derp", "Relayed · {rtt} ms"),
    ("machine.status.online.direct", "Direct · {rtt} ms"),
    ("machine.status.online.peer_relay", "Nearby relay · {rtt} ms"),
    (
        "notice.approval_requested.device_title",
        "{device} wants to connect · {code}",
    ),
    (
        "notice.approval_requested.title",
        "{user}’s {device} wants to connect · {code}",
    ),
    ("notice.machine_online.title", "{name} is on"),
    ("notice.transfer_done.title", "Files received: {count}"),
    (
        "onboarding.ask",
        "Let your other devices connect to this computer too?",
    ),
    ("onboarding.done", "Done"),
    ("onboarding.enable", "Turn On"),
    ("onboarding.later", "Not Now"),
    ("onboarding.title", "Remote Access"),
    ("onboarding.warning", "What the system will show"),
    ("os.ios", "iOS"),
    ("os.ipados", "iPadOS"),
    ("os.linux", "Linux"),
    ("os.macos", "macOS"),
    ("os.windows", "Windows"),
    ("pairing.add", "Add"),
    ("pairing.checking", "Checking {name}…"),
    (
        "pairing.hint",
        "On the computer, open OpenRemote Settings and choose Connect from iPhone or iPad",
    ),
    ("pairing.name", "Computer name"),
    ("pairing.scan", "Scan Code"),
    ("pairing.title", "Add a Computer"),
    ("path.derp", "Relayed"),
    ("path.direct", "Direct"),
    ("path.peer_relay", "Nearby relay"),
    ("phase.authenticating.title", "Confirming with biometrics"),
    ("phase.awaiting_approval.action", "Cancel"),
    ("phase.awaiting_approval.code", "Approval code {digits}"),
    ("phase.awaiting_approval.prompt", "Approve this device on {name}"),
    (
        "phase.awaiting_approval.title",
        "Approve this device on {name} · {code}",
    ),
    ("phase.awaiting_take_over.action", "Continue Here"),
    ("phase.awaiting_take_over.cancel", "Cancel"),
    (
        "phase.awaiting_take_over.title",
        "{device} is viewing it. Continue here?",
    ),
    ("phase.reconnecting.action", "Disconnect"),
    ("phase.reconnecting.title", "Reconnecting"),
    ("phase.starting.title", "Connecting to {name}"),
    ("phase.streaming.title", "Connected to {name}"),
    ("problem.approval_denied.action", "Close"),
    (
        "problem.approval_denied.title",
        "{name} didn’t approve this device",
    ),
    ("problem.approval_expired.action", "Ask Again"),
    ("problem.approval_expired.title", "The approval request timed out"),
    ("problem.biometric_invalid.action", "Try Again"),
    (
        "problem.biometric_invalid.title",
        "Couldn’t confirm your biometrics",
    ),
    ("problem.biometric_unsupported.action", "Close"),
    (
        "problem.biometric_unsupported.title",
        "{name} only lets in devices with biometric sign-in",
    ),
    ("problem.capture_failed.action", "Try Again"),
    ("problem.capture_failed.title", "Couldn’t get {name}’s screen"),
    ("problem.connection_lost.action", "Reconnect"),
    ("problem.connection_lost.title", "Lost the connection to {name}"),
    ("problem.host_busy.action", "Close"),
    ("problem.host_busy.device_title", "Being viewed from {device}"),
    ("problem.host_busy.title", "Being viewed from {user}’s {device}"),
    ("problem.host_disabled.action", "Show Me How"),
    (
        "problem.host_disabled.title",
        "Remote access is turned off on {name}",
    ),
    ("problem.host_key_changed.action", "Details"),
    ("problem.host_key_changed.forget", "Forget Saved Identity"),
    ("problem.host_key_changed.pinned", "Saved identity"),
    (
        "problem.host_key_changed.title",
        "{name}’s identity changed. Don’t connect unless it was reinstalled",
    ),
    ("problem.host_needs_consent.action", "Show Me How"),
    (
        "problem.host_needs_consent.title",
        "Allow screen sharing on {name} once more",
    ),
    ("problem.host_not_manageable.action", "Details"),
    (
        "problem.host_not_manageable.title",
        "This computer’s host can’t be managed from this session",
    ),
    ("problem.host_offline.action", "Notify Me When It’s On"),
    ("problem.host_offline.title", "{name} is off or asleep"),
    ("problem.host_unreachable.action", "Try Again"),
    (
        "problem.host_unreachable.title",
        "{name} didn’t answer. Check that both devices are connected to Tailscale",
    ),
    ("problem.locked_unviewable.action", "Show Me How"),
    ("problem.locked_unviewable.action_linux", "About System Mode"),
    (
        "problem.locked_unviewable.title",
        "{name} is locked, so its screen can’t be shown",
    ),
    ("problem.name_not_found.action", "Close"),
    (
        "problem.name_not_found.title",
        "Couldn’t find a computer named {name}",
    ),
    ("problem.no_usable_codec.action", "Details"),
    (
        "problem.no_usable_codec.title",
        "This device and {name} have no video format in common",
    ),
    ("problem.not_allowed.host_tagged.action", "Copy Policy"),
    (
        "problem.not_allowed.host_tagged.title",
        "{name} needs one line in your Tailscale policy",
    ),
    ("problem.not_allowed.other_owner.action", "Show Me How"),
    (
        "problem.not_allowed.other_owner.title",
        "This is {owner}’s computer. {owner} needs to let you in",
    ),
    ("problem.not_allowed.unknown.action", "Show Me How"),
    (
        "problem.not_allowed.unknown.title",
        "You don’t have access to this computer",
    ),
    ("problem.pairing_code_invalid.action", "Close"),
    (
        "problem.pairing_code_invalid.title",
        "This isn’t an OpenRemote code",
    ),
    ("problem.pairing_key_mismatch.action", "Close"),
    (
        "problem.pairing_key_mismatch.title",
        "{name} doesn’t match this code, so it wasn’t added",
    ),
    ("problem.permission_missing.input.action", "Show Me How"),
    (
        "problem.permission_missing.input.title",
        "{name} doesn’t allow control, so you can only view",
    ),
    ("problem.permission_missing.screen.action", "Show Me How"),
    (
        "problem.permission_missing.screen.title",
        "Allow screen recording on {name}",
    ),
    ("problem.relayed.action", "Why"),
    (
        "problem.relayed.title",
        "Going through a relay, so it may be slow",
    ),
    ("problem.tailscale_needs_login.action", "Open Tailscale"),
    (
        "problem.tailscale_needs_login.title",
        "Sign in to Tailscale to continue",
    ),
    ("problem.tailscale_not_installed.action", "Get Tailscale"),
    (
        "problem.tailscale_not_installed.title",
        "OpenRemote needs Tailscale",
    ),
    ("problem.tailscale_stopped.action", "Open Tailscale"),
    ("problem.tailscale_stopped.title", "Tailscale is turned off"),
    ("problem.unattended_required.action", "Show Me How"),
    (
        "problem.unattended_required.title",
        "Turn on Tailscale unattended mode on {name}",
    ),
    ("problem.unexpected.action", "Copy Diagnostics"),
    ("problem.unexpected.title", "Something unexpected went wrong"),
    ("problem.update_required.host.action", "Show Me How"),
    (
        "problem.update_required.host.title",
        "Update OpenRemote on {name}",
    ),
    ("problem.update_required.viewer.action", "Update"),
    (
        "problem.update_required.viewer.title",
        "Update OpenRemote on this device",
    ),
    ("readiness.needs_setup", "Setup isn’t finished"),
    ("readiness.ready", "Ready"),
    ("readiness.unsupported", "This computer can’t be a host"),
    ("readiness.view_only", "Ready for viewing only"),
    ("readiness.waiting_for_tailnet", "Waiting for Tailscale"),
    ("session.connection.bitrate", "Bitrate"),
    ("session.connection.codec", "Codec"),
    ("session.connection.latency", "Input to screen"),
    (
        "session.connection.latency_split",
        "Host {host} · Network {network} · Decode {decode} · Display {present}",
    ),
    ("session.connection.megabits", "{value} Mbps"),
    ("session.connection.milliseconds", "{value} ms"),
    ("session.connection.overlay", "Show Stats Overlay"),
    ("session.connection.path", "Path"),
    ("session.connection.pixels", "{width}×{height} · {fps} fps"),
    ("session.connection.rtt", "Round trip"),
    ("session.connection.screen", "Screen"),
    ("session.files.header", "Files to Receive"),
    ("session.files.receive_all", "Receive All"),
    ("session.files.receiving", "Receiving {file}"),
    ("session.files.receiving_many", "Receiving {count} files"),
    ("session.files.send", "Send Files…"),
    ("session.files.sending", "Sending {file}"),
    ("session.files.sending_many", "Sending {count} files"),
    ("session.files.transferring_many", "Transferring {count} files"),
    ("session.remote_screen", "Remote screen, {name}"),
    ("session.toolbar", "Session tools"),
    ("session.tools.connection", "Connection"),
    ("session.tools.disconnect", "Disconnect"),
    ("session.tools.display", "Display"),
    ("session.tools.display_number", "Display {number}"),
    ("session.tools.files", "Files"),
    ("session.tools.files_incoming", "Files, {count} to receive"),
    ("session.tools.full_keyboard", "Full Keyboard"),
    ("session.tools.keyboard", "Keyboard"),
    ("session.tools.paste", "Paste"),
    ("session.tools.view_only", "View Only"),
    ("settings.add_device", "Add Device"),
    (
        "settings.allow_remote_access",
        "Allow other devices to connect to this computer",
    ),
    ("settings.approved_devices", "Approved devices"),
    ("settings.check_for_updates", "Check for updates automatically"),
    ("settings.check_now", "Check for Updates…"),
    ("settings.copy_diagnostics", "Copy Diagnostics"),
    ("settings.data_saver", "Data saver"),
    ("settings.licenses", "Licenses"),
    ("settings.lock_on_end", "Lock the screen when a session ends"),
    ("settings.pairing", "Connect from iPhone or iPad"),
    (
        "settings.pairing_hint",
        "Scan with OpenRemote on your iPhone or iPad",
    ),
    ("settings.permission_allow", "Allow…"),
    ("settings.permission_granted", "Allowed"),
    ("settings.permissions", "Permissions"),
    ("settings.remote_access", "Remote access"),
    ("settings.remove_device", "Revoke Approval"),
    ("settings.require_biometric", "Require biometrics to connect"),
    ("settings.save_last_screen", "Keep last screen"),
    ("settings.title", "Settings"),
    ("settings.updates", "Updates"),
    ("settings.verify", "Verification"),
    ("settings.version", "Version"),
    ("settings.view", "Viewing"),
    ("setup_step.input_permission.action", "Allow…"),
    (
        "setup_step.input_permission.sentence",
        "Allow Accessibility so your other devices can control this computer",
    ),
    (
        "setup_step.input_permission.sentence_device_control",
        "Turn on OpenRemote in Device Control and Data Access so your other devices can control this computer",
    ),
    (
        "setup_step.input_permission.sentence_override",
        "Add OpenRemote and click Override System Protections. Choose Apps would limit it to the apps you pick",
    ),
    (
        "setup_step.input_permission.sentence_override_limited",
        "OpenRemote can control only some apps. Change its access to Control Your Entire Mac and All Apps",
    ),
    ("setup_step.input_permission.title", "Accessibility"),
    (
        "setup_step.input_permission.title_device_control",
        "Device Control and Data Access",
    ),
    (
        "setup_step.input_permission.title_override",
        "System & App Protection Override",
    ),
    ("setup_step.portal_consent.action", "Allow…"),
    (
        "setup_step.portal_consent.sentence",
        "Allow screen sharing now so remote sessions won’t ask again",
    ),
    ("setup_step.portal_consent.title", "Screen sharing consent"),
    ("setup_step.remote_desktop_permission.action", "Done It"),
    (
        "setup_step.remote_desktop_permission.sentence",
        "To connect when nobody is here, turn on Remote Desktop in System Settings",
    ),
    ("setup_step.remote_desktop_permission.title", "Remote Desktop"),
    ("setup_step.screen_permission.action", "Allow…"),
    (
        "setup_step.screen_permission.sentence",
        "Turn on OpenRemote so your other devices can see this screen. macOS may ask again about once a month",
    ),
    (
        "setup_step.screen_permission.title",
        "Screen & System Audio Recording",
    ),
    ("setup_step.service.action", "Restart"),
    (
        "setup_step.service.sentence",
        "The OpenRemote service isn’t running",
    ),
    ("setup_step.service.title", "OpenRemote service"),
    ("setup_step.tailscale_unattended.action", "Show Me How"),
    (
        "setup_step.tailscale_unattended.sentence",
        "Signing out or restarting will disconnect remote access",
    ),
    (
        "setup_step.tailscale_unattended.title",
        "Tailscale unattended mode",
    ),
    ("setup_step.virtual_monitor.action", "Turn On Virtual Monitor"),
    (
        "setup_step.virtual_monitor.sentence",
        "No monitor is connected. Turn on a virtual monitor and restart",
    ),
    ("setup_step.virtual_monitor.title", "Virtual monitor"),
    ("size.byte", "1 byte"),
    ("size.bytes", "{value} bytes"),
    ("size.gigabytes", "{value} GB"),
    ("size.kilobytes", "{value} KB"),
    ("size.megabytes", "{value} MB"),
    ("time.day", "a day ago"),
    ("time.days", "{count} days ago"),
    ("time.hour", "an hour ago"),
    ("time.hours", "{count} hours ago"),
    ("time.just_now", "just now"),
    ("time.minute", "a minute ago"),
    ("time.minutes", "{count} minutes ago"),
];

const KO: &[(&str, &str)] = &[
    ("approval.approve", "승인"),
    ("approval.deny", "거절"),
    ("approval.header", "승인 요청"),
    ("approval.request", "{user}의 {device}에서 연결하려고 해요"),
    ("approval.request_from_device", "{device}에서 연결하려고 해요"),
    ("approval.subtitle", "생체 인증으로 들어오려고 해요"),
    ("card.busy.control", "{user}의 {device}에서 조작 중"),
    ("card.busy.device_control", "{device}에서 조작 중"),
    ("card.busy.device_view", "{device}에서 보는 중"),
    ("card.busy.mine_control", "내 {device}에서 조작 중"),
    ("card.busy.mine_view", "내 {device}에서 보는 중"),
    ("card.busy.view", "{user}의 {device}에서 보는 중"),
    ("card.locked", "잠겨 있음"),
    ("card.menu.forget_host_key", "호스트 키 잊기"),
    ("card.menu.forget_machine", "목록에서 지우기"),
    ("card.menu.view_only", "보기 전용으로 연결"),
    ("card.offline", "마지막 접속 {ago}"),
    ("card.offline_unknown", "오프라인"),
    ("codec.h264", "H.264"),
    ("codec.hevc", "HEVC"),
    ("common.close", "닫기"),
    ("deny_hint.host_tagged.short", "접근 규칙 필요"),
    ("deny_hint.other_owner.short", "{owner}의 허용 필요"),
    ("deny_hint.unknown.short", "권한 없음"),
    ("diagnostics.events", "최근 이벤트"),
    ("diagnostics.sessions", "연결"),
    ("diagnostics.title", "OpenRemote 진단 정보"),
    ("end.access_revoked.action", "방법 보기"),
    ("end.access_revoked.title", "{name}에 들어갈 권한이 사라졌어요"),
    ("end.capture_lost.action", "다시 연결"),
    ("end.capture_lost.title", "{name}의 화면을 더 가져올 수 없어요"),
    ("end.host_disabled.action", "닫기"),
    ("end.host_disabled.title", "{name}에서 접속 허용을 껐어요"),
    ("end.host_ended.action", "닫기"),
    ("end.host_ended.title", "{name} 앞에서 연결을 끊었어요"),
    ("end.host_shutting_down.action", "켜지면 알려주기"),
    (
        "end.host_shutting_down.title",
        "{name:이/가} 다시 시작하는 중이에요",
    ),
    ("end.taken_over.action", "여기서 다시 보기"),
    ("end.taken_over.title", "{device}에서 이어서 보고 있어요"),
    ("file_refusal.invalid_name.title", "보낼 수 없는 이름이에요"),
    ("file_refusal.no_space.title", "{name}에 공간이 모자라요"),
    (
        "file_refusal.not_allowed.title",
        "보기 전용이라 파일을 보낼 수 없어요",
    ),
    (
        "file_refusal.unavailable.title",
        "{name:은/는} 파일을 받지 않아요",
    ),
    (
        "help.access_revoked.step1",
        "그 컴퓨터의 OpenRemote 설정에서 이 기기가 승인된 기기에 있는지 확인하세요",
    ),
    (
        "help.access_revoked.step2",
        "목록에 있다면 관리자에게 Tailscale 정책이 바뀌었는지 물어보세요",
    ),
    ("help.access_revoked.title", "다시 들어가기"),
    (
        "help.host_disabled.step1",
        "그 컴퓨터에서 OpenRemote를 열고 설정으로 가세요",
    ),
    (
        "help.host_disabled.step2",
        "‘다른 기기에서 이 컴퓨터에 접속 허용’을 켜세요",
    ),
    ("help.host_disabled.title", "접속 허용 켜기"),
    (
        "help.host_not_manageable.step1",
        "이 컴퓨터의 화면에 직접 로그인한 계정에서 OpenRemote를 여세요",
    ),
    ("help.host_not_manageable.title", "접속 허용을 바꿀 수 있는 곳"),
    (
        "help.input_permission.step1",
        "그 컴퓨터에서 OpenRemote를 열고 설정으로 가세요",
    ),
    (
        "help.input_permission.step2",
        "권한에서 아직 허용하지 않은 항목 옆의 허용을 누르세요",
    ),
    (
        "help.input_permission.step3",
        "시스템 설정이 열리면 OpenRemote가 컴퓨터를 조작하도록 허용하세요",
    ),
    ("help.input_permission.title", "조작 허용하기"),
    ("help.locked.step1", "그 컴퓨터 앞에서 잠금을 푸세요"),
    (
        "help.locked.step2",
        "연결이 끝날 때마다 잠긴다면 그 컴퓨터의 OpenRemote 설정에서 ‘연결이 끝나면 화면 잠그기’를 끄세요",
    ),
    (
        "help.locked.step3",
        "Linux에서는 openremote-system 패키지를 설치하면 로그인 화면도 볼 수 있어요",
    ),
    ("help.locked.title", "잠긴 컴퓨터 보기"),
    (
        "help.no_access.step1",
        "내 컴퓨터라면 두 기기가 같은 Tailscale 계정으로 로그인되어 있는지 확인하세요",
    ),
    (
        "help.no_access.step2",
        "다른 사람의 컴퓨터라면 주인에게 Tailscale 정책에서 접속을 허용해 달라고 부탁하세요",
    ),
    ("help.no_access.title", "들어갈 권한 얻기"),
    (
        "help.other_owner.step1",
        "컴퓨터 주인에게 Tailscale 정책에서 내 접속을 허용해 달라고 부탁하세요",
    ),
    (
        "help.other_owner.step2",
        "허용되면 이 목록에서 바로 연결할 수 있어요",
    ),
    ("help.other_owner.title", "다른 사람의 컴퓨터에 들어가기"),
    (
        "help.relayed.step1",
        "지금은 Tailscale이 두 기기를 바로 잇지 못해 중계 서버를 거치고 있어요",
    ),
    (
        "help.relayed.step2",
        "회사나 공용 네트워크라면 다른 네트워크에서 연결해 보세요",
    ),
    (
        "help.relayed.step3",
        "집이라면 공유기에서 UPnP나 NAT-PMP를 켜 보세요",
    ),
    ("help.relayed.title", "중계 없이 연결하기"),
    (
        "help.screen_permission.step1",
        "그 컴퓨터에서 OpenRemote를 열고 설정으로 가세요",
    ),
    (
        "help.screen_permission.step2",
        "권한에서 화면 항목 옆의 허용을 누르세요",
    ),
    (
        "help.screen_permission.step3",
        "시스템 설정이 열리면 OpenRemote를 켜세요",
    ),
    ("help.screen_permission.title", "화면 보내기 허용하기"),
    (
        "help.screen_sharing.step1",
        "그 컴퓨터 앞에서 OpenRemote를 열고 설정으로 가세요",
    ),
    (
        "help.screen_sharing.step2",
        "화면 공유 동의 옆의 허용을 누르고 보여 줄 화면을 고르세요",
    ),
    ("help.screen_sharing.title", "화면 공유 다시 허용하기"),
    (
        "help.tailscale_needs_login.step1",
        "Windows에서는 작업 표시줄의 Tailscale 아이콘을 눌러 로그인하세요",
    ),
    (
        "help.tailscale_needs_login.step2",
        "Linux에서는 터미널에 sudo tailscale up을 입력하고 나오는 주소를 여세요",
    ),
    ("help.tailscale_needs_login.title", "Tailscale에 로그인하기"),
    (
        "help.tailscale_stopped.step1",
        "Windows에서는 작업 표시줄의 Tailscale 아이콘을 눌러 연결을 켜세요",
    ),
    (
        "help.tailscale_stopped.step2",
        "Linux에서는 터미널에 sudo tailscale up을 입력하세요",
    ),
    ("help.tailscale_stopped.title", "Tailscale 켜기"),
    (
        "help.update_host.step1",
        "그 컴퓨터에서 github.com/minocorp/openremote/releases를 여세요",
    ),
    ("help.update_host.step2", "새 버전을 받아 설치하세요"),
    ("help.update_host.title", "그 컴퓨터의 OpenRemote 업데이트하기"),
    (
        "help.video_format.step1",
        "두 기기의 OpenRemote를 모두 최신 버전으로 업데이트하세요",
    ),
    (
        "help.video_format.step2",
        "그래도 안 되면 그 컴퓨터의 그래픽 드라이버를 업데이트하세요",
    ),
    ("help.video_format.title", "영상 형식 맞추기"),
    ("home.add", "컴퓨터 추가"),
    ("home.card", "{name}, {os}, {status}"),
    ("home.connect", "연결"),
    ("home.empty", "다른 컴퓨터에도 설치하면 여기 나타나요"),
    ("home.hidden", "연결할 수 없는 컴퓨터"),
    ("home.install", "다른 컴퓨터에 설치할 다운로드 링크 복사"),
    ("home.title", "컴퓨터"),
    ("home.tooltip", "{name} · {status}"),
    ("host.end", "끊기"),
    ("host.idle", "들어와 있는 기기 없음"),
    ("host.open", "OpenRemote 열기"),
    ("host.quit", "OpenRemote 종료"),
    ("host.settings", "설정…"),
    ("keyboard.caps_lock_switches_input", "Caps Lock으로 한/영 전환"),
    ("keyboard.send_ctrl_alt_del", "Ctrl+Alt+Del 보내기"),
    ("keyboard.swap_command_control", "⌘와 Ctrl 바꾸기"),
    ("machine.status.checking", "확인 중"),
    ("machine.status.online.derp", "중계 연결 · {rtt}ms"),
    ("machine.status.online.direct", "바로 연결 · {rtt}ms"),
    ("machine.status.online.peer_relay", "가까운 중계 · {rtt}ms"),
    (
        "notice.approval_requested.device_title",
        "{device}에서 들어오려고 해요 · {code}",
    ),
    (
        "notice.approval_requested.title",
        "{user}의 {device}에서 들어오려고 해요 · {code}",
    ),
    ("notice.machine_online.title", "{name:이/가} 켜졌어요"),
    ("notice.transfer_done.title", "파일 {count}개를 받았어요"),
    ("onboarding.ask", "이 컴퓨터에도 다른 기기로 접속할까요?"),
    ("onboarding.done", "완료됨"),
    ("onboarding.enable", "켜기"),
    ("onboarding.later", "나중에"),
    ("onboarding.title", "접속 허용"),
    ("onboarding.warning", "시스템이 보여 줄 경고"),
    ("os.ios", "iOS"),
    ("os.ipados", "iPadOS"),
    ("os.linux", "Linux"),
    ("os.macos", "macOS"),
    ("os.windows", "Windows"),
    ("pairing.add", "추가"),
    ("pairing.checking", "{name} 확인하는 중…"),
    (
        "pairing.hint",
        "컴퓨터의 OpenRemote 설정에서 iPhone·iPad에서 연결을 여세요",
    ),
    ("pairing.name", "컴퓨터 이름"),
    ("pairing.scan", "코드 스캔"),
    ("pairing.title", "컴퓨터 추가"),
    ("path.derp", "중계 연결"),
    ("path.direct", "바로 연결"),
    ("path.peer_relay", "가까운 중계"),
    ("phase.authenticating.title", "생체 인증으로 확인하는 중"),
    ("phase.awaiting_approval.action", "취소"),
    ("phase.awaiting_approval.code", "승인 코드 {digits}"),
    (
        "phase.awaiting_approval.prompt",
        "{name}에서 이 기기를 승인해 주세요",
    ),
    (
        "phase.awaiting_approval.title",
        "{name}에서 이 기기를 승인해 주세요 · {code}",
    ),
    ("phase.awaiting_take_over.action", "이어서 보기"),
    ("phase.awaiting_take_over.cancel", "취소"),
    (
        "phase.awaiting_take_over.title",
        "{device}에서 보는 중이에요. 여기서 이어서 볼까요?",
    ),
    ("phase.reconnecting.action", "끊기"),
    ("phase.reconnecting.title", "다시 연결하는 중"),
    ("phase.starting.title", "{name}에 연결하는 중"),
    ("phase.streaming.title", "{name}에 연결됐어요"),
    ("problem.approval_denied.action", "닫기"),
    (
        "problem.approval_denied.title",
        "{name}에서 이 기기를 승인하지 않았어요",
    ),
    ("problem.approval_expired.action", "다시 요청"),
    (
        "problem.approval_expired.title",
        "승인을 기다리다 시간이 지났어요",
    ),
    ("problem.biometric_invalid.action", "다시 시도"),
    ("problem.biometric_invalid.title", "생체 인증을 확인하지 못했어요"),
    ("problem.biometric_unsupported.action", "닫기"),
    (
        "problem.biometric_unsupported.title",
        "{name:은/는} 생체 인증이 되는 기기에서만 들어갈 수 있어요",
    ),
    ("problem.capture_failed.action", "다시 시도"),
    (
        "problem.capture_failed.title",
        "{name}의 화면을 가져오지 못했어요",
    ),
    ("problem.connection_lost.action", "다시 연결"),
    ("problem.connection_lost.title", "{name:과/와}의 연결이 끊겼어요"),
    ("problem.host_busy.action", "닫기"),
    ("problem.host_busy.device_title", "{device}에서 보는 중이에요"),
    ("problem.host_busy.title", "{user}의 {device}에서 보는 중이에요"),
    ("problem.host_disabled.action", "방법 보기"),
    (
        "problem.host_disabled.title",
        "{name}에서 접속 허용이 꺼져 있어요",
    ),
    ("problem.host_key_changed.action", "자세히"),
    ("problem.host_key_changed.forget", "저장된 신원 지우기"),
    ("problem.host_key_changed.pinned", "저장된 신원"),
    (
        "problem.host_key_changed.title",
        "{name}의 신원이 바뀌었어요. 다시 설치한 게 아니라면 연결하지 마세요",
    ),
    ("problem.host_needs_consent.action", "방법 보기"),
    (
        "problem.host_needs_consent.title",
        "{name}에서 화면 공유를 한 번 더 허용해야 해요",
    ),
    ("problem.host_not_manageable.action", "자세히"),
    (
        "problem.host_not_manageable.title",
        "이 세션에서는 이 컴퓨터의 호스트를 다룰 수 없어요",
    ),
    ("problem.host_offline.action", "켜지면 알려주기"),
    (
        "problem.host_offline.title",
        "{name:이/가} 꺼져 있거나 잠자는 중이에요",
    ),
    ("problem.host_unreachable.action", "다시 시도"),
    (
        "problem.host_unreachable.title",
        "{name:이/가} 답하지 않아요. 두 기기 모두 Tailscale에 연결되어 있는지 확인해 주세요",
    ),
    ("problem.locked_unviewable.action", "방법 보기"),
    ("problem.locked_unviewable.action_linux", "시스템 모드 알아보기"),
    (
        "problem.locked_unviewable.title",
        "{name:이/가} 잠겨 있어 화면을 볼 수 없어요",
    ),
    ("problem.name_not_found.action", "닫기"),
    (
        "problem.name_not_found.title",
        "이름이 {name}인 컴퓨터를 찾지 못했어요",
    ),
    ("problem.no_usable_codec.action", "자세히"),
    (
        "problem.no_usable_codec.title",
        "이 기기와 {name:이/가} 함께 쓸 수 있는 영상 형식이 없어요",
    ),
    ("problem.not_allowed.host_tagged.action", "정책 복사"),
    (
        "problem.not_allowed.host_tagged.title",
        "{name}에 들어가려면 Tailscale 정책에 한 줄이 필요해요",
    ),
    ("problem.not_allowed.other_owner.action", "방법 보기"),
    (
        "problem.not_allowed.other_owner.title",
        "{owner}의 컴퓨터예요. {owner:이/가} 허용해야 들어갈 수 있어요",
    ),
    ("problem.not_allowed.unknown.action", "방법 보기"),
    (
        "problem.not_allowed.unknown.title",
        "이 컴퓨터에 들어갈 권한이 없어요",
    ),
    ("problem.pairing_code_invalid.action", "닫기"),
    (
        "problem.pairing_code_invalid.title",
        "OpenRemote 연결 코드가 아니에요",
    ),
    ("problem.pairing_key_mismatch.action", "닫기"),
    (
        "problem.pairing_key_mismatch.title",
        "{name:이/가} 이 코드와 맞지 않아 추가하지 않았어요",
    ),
    ("problem.permission_missing.input.action", "방법 보기"),
    (
        "problem.permission_missing.input.title",
        "{name}에서 조작을 허용하지 않아 보기만 돼요",
    ),
    ("problem.permission_missing.screen.action", "방법 보기"),
    (
        "problem.permission_missing.screen.title",
        "{name}에서 화면 기록을 허용해야 해요",
    ),
    ("problem.relayed.action", "이유 보기"),
    ("problem.relayed.title", "중계를 거치고 있어 느릴 수 있어요"),
    ("problem.tailscale_needs_login.action", "Tailscale 열기"),
    (
        "problem.tailscale_needs_login.title",
        "Tailscale에 로그인해야 해요",
    ),
    ("problem.tailscale_not_installed.action", "받기"),
    ("problem.tailscale_not_installed.title", "Tailscale이 필요해요"),
    ("problem.tailscale_stopped.action", "Tailscale 열기"),
    ("problem.tailscale_stopped.title", "Tailscale이 꺼져 있어요"),
    ("problem.unattended_required.action", "방법 보기"),
    (
        "problem.unattended_required.title",
        "{name}에서 Tailscale 무인 실행을 켜야 해요",
    ),
    ("problem.unexpected.action", "진단 정보 복사"),
    ("problem.unexpected.title", "예상하지 못한 문제가 생겼어요"),
    ("problem.update_required.host.action", "방법 보기"),
    (
        "problem.update_required.host.title",
        "{name}의 OpenRemote를 업데이트해야 해요",
    ),
    ("problem.update_required.viewer.action", "업데이트"),
    (
        "problem.update_required.viewer.title",
        "이 기기의 OpenRemote를 업데이트해야 해요",
    ),
    ("readiness.needs_setup", "설정이 남았어요"),
    ("readiness.ready", "준비됨"),
    ("readiness.unsupported", "이 컴퓨터는 호스트가 될 수 없어요"),
    ("readiness.view_only", "보기 전용으로 준비됨"),
    ("readiness.waiting_for_tailnet", "Tailscale을 기다리는 중"),
    ("session.connection.bitrate", "비트레이트"),
    ("session.connection.codec", "코덱"),
    ("session.connection.latency", "입력에서 화면까지"),
    (
        "session.connection.latency_split",
        "호스트 {host} · 네트워크 {network} · 디코드 {decode} · 표시 {present}",
    ),
    ("session.connection.megabits", "{value}Mbps"),
    ("session.connection.milliseconds", "{value}ms"),
    ("session.connection.overlay", "통계 오버레이 보기"),
    ("session.connection.path", "경로"),
    ("session.connection.pixels", "{width}×{height} · {fps}fps"),
    ("session.connection.rtt", "왕복"),
    ("session.connection.screen", "화면"),
    ("session.files.header", "받을 파일"),
    ("session.files.receive_all", "모두 받기"),
    ("session.files.receiving", "{file} 받는 중"),
    ("session.files.receiving_many", "파일 {count}개 받는 중"),
    ("session.files.send", "파일 보내기…"),
    ("session.files.sending", "{file} 보내는 중"),
    ("session.files.sending_many", "파일 {count}개 보내는 중"),
    ("session.files.transferring_many", "파일 {count}개 주고받는 중"),
    ("session.remote_screen", "원격 화면, {name}"),
    ("session.toolbar", "세션 도구"),
    ("session.tools.connection", "연결 상태"),
    ("session.tools.disconnect", "끊기"),
    ("session.tools.display", "디스플레이"),
    ("session.tools.display_number", "디스플레이 {number}"),
    ("session.tools.files", "파일"),
    ("session.tools.files_incoming", "파일, 받을 파일 {count}개"),
    ("session.tools.full_keyboard", "전체 키보드"),
    ("session.tools.keyboard", "키보드"),
    ("session.tools.paste", "붙여 넣기"),
    ("session.tools.view_only", "보기 전용"),
    ("settings.add_device", "iPhone·iPad 연결…"),
    (
        "settings.allow_remote_access",
        "다른 기기에서 이 컴퓨터에 접속 허용",
    ),
    ("settings.approved_devices", "승인된 기기"),
    ("settings.check_for_updates", "업데이트 자동 확인"),
    ("settings.check_now", "업데이트 확인…"),
    ("settings.copy_diagnostics", "진단 정보 복사"),
    ("settings.data_saver", "데이터 절약"),
    ("settings.licenses", "라이선스"),
    ("settings.lock_on_end", "연결이 끝나면 화면 잠그기"),
    ("settings.pairing", "iPhone·iPad에서 연결"),
    ("settings.pairing_hint", "iPhone이나 iPad의 OpenRemote로 찍으세요"),
    ("settings.permission_allow", "허용…"),
    ("settings.permission_granted", "허용됨"),
    ("settings.permissions", "권한"),
    ("settings.remote_access", "원격 접속"),
    ("settings.remove_device", "승인 취소"),
    ("settings.require_biometric", "새 기기는 이 컴퓨터에서 승인"),
    ("settings.save_last_screen", "목록에 마지막 화면 보여 주기"),
    ("settings.title", "설정"),
    ("settings.updates", "업데이트"),
    ("settings.verify", "보안"),
    ("settings.version", "버전"),
    ("settings.view", "보기"),
    ("setup_step.input_permission.action", "허용…"),
    (
        "setup_step.input_permission.sentence",
        "다른 기기에서 조작하려면 손쉬운 사용을 허용해 주세요",
    ),
    (
        "setup_step.input_permission.sentence_device_control",
        "다른 기기에서 조작하려면 기기 제어 및 데이터 접근에서 OpenRemote를 켜 주세요",
    ),
    (
        "setup_step.input_permission.sentence_override",
        "OpenRemote를 추가하고 ‘시스템 보호 기능 오버라이드’를 누르세요. ‘앱 선택’을 누르면 고른 앱만 조작할 수 있어요",
    ),
    (
        "setup_step.input_permission.sentence_override_limited",
        "지금은 고른 앱만 조작할 수 있어요. OpenRemote의 권한을 ‘Mac 전체 및 모든 앱 제어’로 바꿔 주세요",
    ),
    ("setup_step.input_permission.title", "손쉬운 사용"),
    (
        "setup_step.input_permission.title_device_control",
        "기기 제어 및 데이터 접근",
    ),
    (
        "setup_step.input_permission.title_override",
        "시스템 및 앱 보호 기능 오버라이드",
    ),
    ("setup_step.portal_consent.action", "허용…"),
    (
        "setup_step.portal_consent.sentence",
        "지금 화면 공유를 허용해 두면 원격으로 들어올 때 다시 묻지 않아요",
    ),
    ("setup_step.portal_consent.title", "화면 공유 동의"),
    ("setup_step.remote_desktop_permission.action", "했어요"),
    (
        "setup_step.remote_desktop_permission.sentence",
        "사람이 없을 때도 접속하려면 시스템 설정에서 원격 데스크톱을 켜 주세요",
    ),
    ("setup_step.remote_desktop_permission.title", "원격 데스크톱"),
    ("setup_step.screen_permission.action", "허용…"),
    (
        "setup_step.screen_permission.sentence",
        "다른 기기에서 이 화면을 보려면 OpenRemote를 켜 주세요. macOS가 한 달에 한 번쯤 다시 물을 수 있어요",
    ),
    ("setup_step.screen_permission.title", "화면 및 시스템 오디오 녹음"),
    ("setup_step.service.action", "다시 시작"),
    (
        "setup_step.service.sentence",
        "OpenRemote 서비스가 돌고 있지 않아요",
    ),
    ("setup_step.service.title", "OpenRemote 서비스"),
    ("setup_step.tailscale_unattended.action", "방법 보기"),
    (
        "setup_step.tailscale_unattended.sentence",
        "로그아웃하거나 재부팅하면 접속이 끊겨요",
    ),
    ("setup_step.tailscale_unattended.title", "Tailscale 무인 실행"),
    ("setup_step.virtual_monitor.action", "가상 모니터 켜기"),
    (
        "setup_step.virtual_monitor.sentence",
        "연결된 모니터가 없어요. 가상 모니터를 켜고 다시 시작해요",
    ),
    ("setup_step.virtual_monitor.title", "가상 모니터"),
    ("size.byte", "1바이트"),
    ("size.bytes", "{value}바이트"),
    ("size.gigabytes", "{value}GB"),
    ("size.kilobytes", "{value}KB"),
    ("size.megabytes", "{value}MB"),
    ("time.day", "하루 전"),
    ("time.days", "{count}일 전"),
    ("time.hour", "1시간 전"),
    ("time.hours", "{count}시간 전"),
    ("time.just_now", "방금"),
    ("time.minute", "1분 전"),
    ("time.minutes", "{count}분 전"),
];

pub(crate) fn render(language: Language, key: &str, args: &[(&str, &str)]) -> Option<String> {
    text(language, key).map(|template| fill(template, args))
}

fn fill(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some((before, inner, after)) = split_placeholder(rest) {
        out.push_str(before);
        let (name, particle) = inner.split_once(':').unwrap_or((inner, ""));
        let value = args
            .iter()
            .find(|(key, _)| *key == name)
            .map_or("", |(_, value)| *value);
        out.push_str(value);
        out.push_str(particle_for(value, particle));
        rest = after;
    }
    out.push_str(rest);
    out
}

fn split_placeholder(text: &str) -> Option<(&str, &str, &str)> {
    let (before, tail) = text.split_once('{')?;
    let (inner, after) = tail.split_once('}')?;
    Some((before, inner, after))
}

fn particle_for<'a>(word: &str, particle: &'a str) -> &'a str {
    let Some((after_consonant, after_vowel)) = particle.split_once('/') else {
        return particle;
    };
    match final_consonant(word) {
        Some(RIEUL) if after_vowel == "로" => after_vowel,
        Some(_) => after_consonant,
        None => after_vowel,
    }
}

const HANGUL_FIRST: u32 = 0xAC00;
const HANGUL_COUNT: u32 = 11_172;
const FINAL_COUNT: u32 = 28;
const RIEUL: u32 = 8;

fn final_consonant(word: &str) -> Option<u32> {
    let offset = u32::from(word.chars().last()?).checked_sub(HANGUL_FIRST)?;
    let index = (offset < HANGUL_COUNT).then_some(offset % FINAL_COUNT)?;
    (index != 0).then_some(index)
}

#[cfg(test)]
mod tests {
    use super::{EN, KO, Language, fill, render, text};

    #[test]
    fn a_name_ending_in_a_final_consonant_takes_the_first_particle() {
        assert_eq!(fill("{name:이/가}", &[("name", "작업실")]), "작업실이");
        assert_eq!(fill("{name:은/는}", &[("name", "집")]), "집은");
    }

    #[test]
    fn a_name_ending_in_a_vowel_takes_the_second_particle() {
        assert_eq!(fill("{name:이/가}", &[("name", "홈서버")]), "홈서버가");
        assert_eq!(fill("{name:과/와}", &[("name", "홈서버")]), "홈서버와");
    }

    #[test]
    fn a_final_rieul_takes_ro_rather_than_euro() {
        assert_eq!(fill("{name:으로/로}", &[("name", "작업실")]), "작업실로");
        assert_eq!(fill("{name:으로/로}", &[("name", "집")]), "집으로");
        assert_eq!(fill("{name:으로/로}", &[("name", "서버")]), "서버로");
    }

    #[test]
    fn a_name_ending_in_latin_letters_or_digits_takes_the_second_particle() {
        assert_eq!(fill("{name:이/가}", &[("name", "게임 PC")]), "게임 PC가");
        assert_eq!(fill("{name:을/를}", &[("name", "Mac mini 2")]), "Mac mini 2를");
    }

    #[test]
    fn placeholders_without_particles_are_replaced_verbatim() {
        assert_eq!(
            fill("{user}의 {device}", &[("user", "민수"), ("device", "iPad")]),
            "민수의 iPad"
        );
    }

    #[test]
    fn a_missing_argument_leaves_the_placeholder_empty() {
        assert_eq!(fill("[{name}]", &[]), "[]");
    }

    #[test]
    fn an_unknown_key_has_no_text() {
        assert_eq!(text(Language::En, "no.such.key"), None);
        assert_eq!(render(Language::Ko, "no.such.key", &[]), None);
    }

    #[test]
    fn language_codes_map_to_languages() {
        assert_eq!(Language::from_code("ko"), Some(Language::Ko));
        assert_eq!(Language::from_code("xx"), None);
    }

    #[test]
    fn every_language_names_its_own_code() {
        for language in [Language::En, Language::Ko] {
            assert_eq!(Language::from_code(language.code()), Some(language));
        }
    }

    #[test]
    fn every_table_is_sorted_so_lookups_find_every_key() {
        for table in [EN, KO] {
            assert!(table.windows(2).all(|pair| pair[0].0 < pair[1].0));
        }
    }
}
