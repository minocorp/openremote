use std::{collections::HashMap, time::Duration};

use futures::StreamExt;
use openremote_media::{IndicatorInfo, IndicatorText};
use openremote_proto::StateMachine;
use tokio::{sync::mpsc, time::Instant};

use crate::{
    clock::monotonic_us,
    error::LinuxError,
    indicator::{END_ACTION, Indicator, IndicatorAction, IndicatorEvent},
};

const APP_NAME: &str = "OpenRemote";
const DESKTOP_ENTRY: &str = "io.minocorp.openremote";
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

pub(crate) async fn run_indicator(
    text: IndicatorText,
    mut requests: mpsc::UnboundedReceiver<Option<IndicatorInfo>>,
    end_requested: impl Fn() + Send + 'static,
) -> Result<(), LinuxError> {
    let connection = zbus::Connection::session()
        .await
        .map_err(|error| LinuxError::failed("session bus", error))?;
    let notifications = NotificationsProxy::new(&connection)
        .await
        .map_err(|error| LinuxError::failed("notifications", error))?;
    let mut closed = notifications
        .receive_notification_closed()
        .await
        .map_err(|error| LinuxError::failed("notifications", error))?;
    let mut invoked = notifications
        .receive_action_invoked()
        .await
        .map_err(|error| LinuxError::failed("notifications", error))?;
    let mut machine = Indicator::default();
    let mut pending = Vec::new();
    loop {
        let wake = machine.next_deadline().map(deadline_instant);
        let event = tokio::select! {
            request = requests.recv() => match request {
                Some(info) => IndicatorEvent::Set(info),
                None => IndicatorEvent::Set(None),
            },
            Some(signal) = closed.next() => match signal.args() {
                Ok(args) => IndicatorEvent::Closed(args.id),
                Err(_) => continue,
            },
            Some(signal) = invoked.next() => match signal.args() {
                Ok(args) => IndicatorEvent::Invoked { id: args.id, action: args.action_key.to_owned() },
                Err(_) => continue,
            },
            () = sleep_until(wake), if wake.is_some() => IndicatorEvent::Timer,
        };
        let finished = requests.is_closed() && event == IndicatorEvent::Set(None);
        machine.handle(monotonic_us(), event, &mut pending);
        while !pending.is_empty() {
            let action = pending.remove(0);
            match action {
                IndicatorAction::Post { replaces, info } => {
                    match post(&notifications, &text, replaces, &info).await {
                        Ok(id) => machine.handle(monotonic_us(), IndicatorEvent::Posted(id), &mut pending),
                        Err(error) => tracing::warn!(%error, "could not show the connection notification"),
                    }
                }
                IndicatorAction::Withdraw(id) => {
                    if let Err(error) = notifications.close_notification(id).await {
                        tracing::debug!(%error, "could not withdraw the connection notification");
                    }
                }
                IndicatorAction::EndRequested => end_requested(),
            }
        }
        if finished {
            return Ok(());
        }
    }
}

async fn post(
    notifications: &NotificationsProxy<'_>,
    text: &IndicatorText,
    replaces: u32,
    info: &IndicatorInfo,
) -> zbus::Result<u32> {
    let hints = HashMap::from([
        ("urgency", zbus::Variant::from(CRITICAL)),
        ("resident", zbus::Variant::from(true)),
        ("desktop-entry", zbus::Variant::from(DESKTOP_ENTRY)),
    ]);
    notifications
        .notify(
            APP_NAME,
            replaces,
            DESKTOP_ENTRY,
            &text.title(info),
            "",
            &[END_ACTION, text.end()],
            hints,
            NEVER_EXPIRES,
        )
        .await
}

fn deadline_instant(deadline_us: u64) -> Instant {
    Instant::now() + Duration::from_micros(deadline_us.saturating_sub(monotonic_us()))
}

async fn sleep_until(wake: Option<Instant>) {
    if let Some(wake) = wake {
        tokio::time::sleep_until(wake).await;
    }
}
