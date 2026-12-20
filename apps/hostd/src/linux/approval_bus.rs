use std::collections::HashMap;

use futures::StreamExt;
use openremote_host::StatusUpdates;
use openremote_proto::{
    StateMachine,
    ipc::{ApprovalRequest, HostStatus},
};

use super::{
    approval_text::ApprovalText,
    approvals::{ApprovalAction, ApprovalEvent, Approvals},
};

const APP_ID: &str = "io.minocorp.openremote";
const APP_NAME: &str = "OpenRemote";
const APPROVALS_ACTION: &str = "approvals";
const DEFAULT_ACTION: &str = "default";
const CRITICAL: u8 = 2;
const NEVER_EXPIRES: i32 = 0;

#[zbus::proxy(
    interface = "org.freedesktop.Notifications",
    default_service = "org.freedesktop.Notifications",
    default_path = "/org/freedesktop/Notifications"
)]
trait Notifications {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: &[&str],
        hints: HashMap<&str, zbus::Variant<'_>>,
        expire_timeout: i32,
    ) -> zbus::Result<u32>;

    fn close_notification(&self, id: u32) -> zbus::Result<()>;

    #[zbus(signal)]
    fn notification_closed(&self, id: u32, reason: u32) -> zbus::Result<()>;

    #[zbus(signal)]
    fn action_invoked(&self, id: u32, action_key: &str) -> zbus::Result<()>;
}

#[zbus::proxy(
    interface = "org.freedesktop.Application",
    default_service = "io.minocorp.openremote",
    default_path = "/io/minocorp/openremote"
)]
trait Application {
    fn activate_action(
        &self,
        action_name: &str,
        parameter: &[zbus::Variant<'_>],
        platform_data: HashMap<&str, zbus::Variant<'_>>,
    ) -> zbus::Result<()>;
}

pub(super) async fn notify_approvals(current: HostStatus, updates: StatusUpdates, text: ApprovalText) {
    if let Err(error) = run(current, updates, &text).await {
        tracing::warn!(%error, "approval requests will only show in the app");
    }
}

async fn run(current: HostStatus, mut updates: StatusUpdates, text: &ApprovalText) -> zbus::Result<()> {
    let connection = zbus::Connection::session().await?;
    let notifications = NotificationsProxy::new(&connection).await?;
    let bus = zbus::fdo::DBusProxy::new(&connection).await?;
    let application = ApplicationProxy::builder(&connection)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await?;
    let mut closed = notifications.receive_notification_closed().await?;
    let mut invoked = notifications.receive_action_invoked().await?;
    let mut owners = bus.receive_name_owner_changed_with_args(&[(0, APP_ID)]).await?;
    let mut machine = Approvals::default();
    let mut pending = Vec::new();
    let app_id = zbus::names::BusName::try_from(APP_ID)?;
    let open = bus.name_has_owner(app_id).await.unwrap_or(false);
    machine.handle(0, ApprovalEvent::AppOpen(open), &mut pending);
    let mut event = Some(ApprovalEvent::Requests(current.approval_requests));
    loop {
        if let Some(event) = event.take() {
            machine.handle(0, event, &mut pending);
        }
        while !pending.is_empty() {
            let action = pending.remove(0);
            act(
                action,
                &notifications,
                &application,
                text,
                &mut machine,
                &mut pending,
            )
            .await;
        }
        event = tokio::select! {
            status = updates.next() => match status {
                Some(status) => Some(ApprovalEvent::Requests(status.approval_requests)),
                None => return Ok(()),
            },
            Some(signal) = owners.next() => signal
                .args()
                .ok()
                .map(|args| ApprovalEvent::AppOpen(args.new_owner().is_some())),
            Some(signal) = closed.next() => signal.args().ok().map(|args| ApprovalEvent::Closed(args.id)),
            Some(signal) = invoked.next() => signal
                .args()
                .ok()
                .filter(|args| args.action_key == DEFAULT_ACTION)
                .map(|args| ApprovalEvent::Invoked(args.id)),
        };
    }
}

async fn act(
    action: ApprovalAction,
    notifications: &NotificationsProxy<'_>,
    application: &ApplicationProxy<'_>,
    text: &ApprovalText,
    machine: &mut Approvals,
    pending: &mut Vec<ApprovalAction>,
) {
    match action {
        ApprovalAction::Post(request) => match post(notifications, text, &request).await {
            Ok(id) => machine.handle(0, ApprovalEvent::Posted { request, id }, pending),
            Err(error) => tracing::warn!(%error, "could not show an approval request"),
        },
        ApprovalAction::Withdraw(id) => {
            if let Err(error) = notifications.close_notification(id).await {
                tracing::debug!(%error, "could not withdraw an approval request");
            }
        }
        ApprovalAction::OpenApp => {
            if let Err(error) = application
                .activate_action(APPROVALS_ACTION, &[], HashMap::new())
                .await
            {
                tracing::warn!(%error, "could not open the app at its approvals");
            }
        }
    }
}

async fn post(
    notifications: &NotificationsProxy<'_>,
    text: &ApprovalText,
    request: &ApprovalRequest,
) -> zbus::Result<u32> {
    let hints = HashMap::from([
        ("urgency", zbus::Variant::from(CRITICAL)),
        ("desktop-entry", zbus::Variant::from(APP_ID)),
    ]);
    notifications
        .notify(
            APP_NAME,
            0,
            APP_ID,
            &text.title(request),
            "",
            &[DEFAULT_ACTION, &text.open],
            hints,
            NEVER_EXPIRES,
        )
        .await
}
