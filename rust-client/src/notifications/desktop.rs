use super::{CallAction, CallNotice, Notice};
use crate::incoming::Answer;
use ashpd::{zbus, zvariant};
use std::{collections::HashMap, time::Duration};

async fn service(bus: &zbus::Connection) -> zbus::Result<zbus::Proxy<'static>> {
    zbus::Proxy::new(
        bus,
        "org.freedesktop.Notifications",
        "/org/freedesktop/Notifications",
        "org.freedesktop.Notifications",
    )
    .await
}

pub(super) async fn deliver(notices: Vec<Notice>) -> zbus::Result<()> {
    let bus = zbus::Connection::session().await?;
    let proxy = service(&bus).await?;
    for n in notices {
        let hints = HashMap::from([
            (
                "desktop-entry",
                zvariant::Value::from(crate::app_id::APP_ID),
            ),
            ("category", zvariant::Value::from("im.received")),
            ("suppress-sound", zvariant::Value::from(!n.sound)),
        ]);
        // Unlike browser notification bodies, the freedesktop body accepts markup.
        let body = n
            .body
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let _: u32 = proxy
            .call(
                "Notify",
                &(
                    "Untethered",
                    0u32,
                    "internet-chat",
                    n.title,
                    body,
                    Vec::<String>::new(),
                    hints,
                    -1i32,
                ),
            )
            .await?;
    }
    Ok(())
}

/// The action keys of a call notification, with their labels. "default" is
/// a click on the notification itself.
fn call_actions(video: bool) -> Vec<&'static str> {
    let mut actions = vec!["default", "Open", "decline", "Decline", "accept", "Accept"];
    if video {
        actions.extend(["accept-video", "Accept with video"]);
    }
    actions
}

fn call_action(key: &str) -> CallAction {
    match key {
        "decline" => CallAction::Answer(Answer::Decline),
        "accept" => CallAction::Answer(Answer::Accept),
        "accept-video" => CallAction::Answer(Answer::AcceptVideo),
        _ => CallAction::Open,
    }
}

/// An incoming call's notification, up until it's acted on, dismissed, or
/// `close` closes because the ring ended.
pub(super) async fn call(
    n: CallNotice,
    close: async_channel::Receiver<()>,
) -> zbus::Result<CallAction> {
    use futures_util::StreamExt;
    let bus = zbus::Connection::session().await?;
    let proxy = service(&bus).await?;
    // Listen before showing it, so an instant answer isn't missed.
    let mut invoked = proxy.receive_signal("ActionInvoked").await?;
    let mut dismissed = proxy.receive_signal("NotificationClosed").await?;
    let hints = HashMap::from([
        (
            "desktop-entry",
            zvariant::Value::from(crate::app_id::APP_ID),
        ),
        ("category", zvariant::Value::from("call.incoming")),
        // Untethered rings itself (incoming.rs), and only outside DND.
        ("suppress-sound", zvariant::Value::from(true)),
    ]);
    let body = if n.video {
        "Incoming video call"
    } else {
        "Incoming voice call"
    };
    // It stays up (timeout 0) until the ring ends, which closes it here.
    let args = (
        "Untethered",
        0u32,
        "call-start",
        n.caller,
        body,
        call_actions(n.video),
        hints,
        0i32,
    );
    let notify = proxy.call("Notify", &args);
    let id: u32 = tokio::time::timeout(Duration::from_secs(5), notify)
        .await
        .map_err(|_| zbus::Error::Failure("Notify timed out".into()))??;
    let action = loop {
        tokio::select! {
            _ = close.recv() => break CallAction::Closed,
            Some(m) = invoked.next() => {
                if let Ok((which, key)) = m.body().deserialize::<(u32, String)>()
                    && which == id
                {
                    break call_action(&key);
                }
            }
            Some(m) = dismissed.next() => {
                if let Ok((which, _)) = m.body().deserialize::<(u32, u32)>()
                    && which == id
                {
                    return Ok(CallAction::Closed);
                }
            }
            else => break CallAction::Closed,
        }
    };
    // A server closes it after an action unless it's resident; a ring that
    // ended closes it here.
    let _: zbus::Result<()> = proxy.call("CloseNotification", &(id,)).await;
    Ok(action)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn call_actions_pair_keys_with_labels_and_map_back() {
        let voice = call_actions(false);
        assert_eq!(voice.len() % 2, 0);
        assert!(!voice.contains(&"accept-video"));
        let video = call_actions(true);
        assert_eq!(
            &video[video.len() - 2..],
            ["accept-video", "Accept with video"]
        );
        assert_eq!(call_action("decline"), CallAction::Answer(Answer::Decline));
        assert_eq!(call_action("accept"), CallAction::Answer(Answer::Accept));
        assert_eq!(
            call_action("accept-video"),
            CallAction::Answer(Answer::AcceptVideo)
        );
        assert_eq!(call_action("default"), CallAction::Open);
    }
}
