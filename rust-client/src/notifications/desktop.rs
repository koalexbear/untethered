use super::{CallAction, CallNotice, Notice};
use crate::Msg;
use crate::incoming::Answer;
use ashpd::{zbus, zvariant};
use futures_util::{Sink, SinkExt, StreamExt};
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

// ID numbers belong to a notification daemon: a replacement daemon can
// start numbering from one again. Match the unique sender as well as the ID.
type Key = (String, u32);
enum Signal {
    Action(Key, String),
    Token(Key, String),
    Closed(Key),
}

fn signal(m: &zbus::Message) -> Option<Signal> {
    let header = m.header();
    let owner = header.sender()?.to_string();
    match header.member()?.as_str() {
        "ActionInvoked" => {
            let (id, action) = m.body().deserialize().ok()?;
            Some(Signal::Action((owner, id), action))
        }
        "ActivationToken" => {
            let (id, token) = m.body().deserialize().ok()?;
            Some(Signal::Token((owner, id), token))
        }
        "NotificationClosed" => {
            let (id, _) = m.body().deserialize::<(u32, u32)>().ok()?;
            Some(Signal::Closed((owner, id)))
        }
        _ => None,
    }
}

fn key(reply: zbus::Message) -> zbus::Result<Key> {
    let owner = reply
        .header()
        .sender()
        .ok_or_else(|| zbus::Error::Failure("Missing notification service sender".into()))?
        .to_string();
    Ok((owner, reply.body().deserialize()?))
}

pub(super) async fn deliver(
    notices: async_channel::Receiver<Vec<Notice>>,
    user: &str,
    out: &mut (impl Sink<Msg> + Unpin),
) -> zbus::Result<()> {
    let bus = zbus::Connection::session().await?;
    let proxy = service(&bus).await?;
    let mut signals = proxy.receive_all_signals().await?;
    let mut targets = HashMap::new();
    loop {
        tokio::select! {
            batch = notices.recv() => {
                let Ok(batch) = batch else { return Ok(()) };
                for n in batch {
                    let id = notify_message(&proxy, &n).await?;
                    targets.insert(id, (n.room, n.event, None));
                }
                if out.send(Msg::DesktopDelivery(true)).await.is_err() { return Ok(()) }
            }
            message = signals.next() => {
                let Some(message) = message else { return Ok(()) };
                match signal(&message) {
                    Some(Signal::Action(id, action)) if action == "default" => {
                        if let Some((room,event,token)) = targets.remove(&id)
                            && out.send(Msg::OpenDesktopAlert {user: user.into(), room,event,token}).await.is_err()
                        { return Ok(()) }
                    }
                    Some(Signal::Token(id, token)) => {
                        if let Some((_,_,slot)) = targets.get_mut(&id) { *slot = Some(token) }
                    }
                    Some(Signal::Closed(id)) => { targets.remove(&id); }
                    _ => {}
                }
            }
        }
    }
}

async fn notify_message(proxy: &zbus::Proxy<'_>, n: &Notice) -> zbus::Result<Key> {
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
    let args = (
        "Untethered",
        0u32,
        "internet-chat",
        &n.title,
        body,
        &["default", "Open"][..],
        hints,
        -1i32,
    );
    key(
        tokio::time::timeout(Duration::from_secs(5), proxy.call_method("Notify", &args))
            .await
            .map_err(|_| zbus::Error::Failure("Notify timed out".into()))??,
    )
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
) -> zbus::Result<(CallAction, Option<String>)> {
    let bus = zbus::Connection::session().await?;
    let proxy = service(&bus).await?;
    // Listen before showing it, so an instant answer isn't missed.
    let mut signals = proxy.receive_all_signals().await?;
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
    let notify = proxy.call_method("Notify", &args);
    let id = key(tokio::time::timeout(Duration::from_secs(5), notify)
        .await
        .map_err(|_| zbus::Error::Failure("Notify timed out".into()))??)?;
    let mut token = None;
    let action = loop {
        tokio::select! {
            _ = close.recv() => break CallAction::Closed,
            m = signals.next() => {
                let Some(m) = m else { return Ok((CallAction::Closed, None)) };
                match signal(&m) {
                    Some(Signal::Action(which, key)) if which == id => break call_action(&key),
                    Some(Signal::Token(which, value)) if which == id => token = Some(value),
                    Some(Signal::Closed(which)) if which == id => return Ok((CallAction::Closed,None)),
                    _ => {}
                }
            }
        }
    };
    // A server closes it after an action unless it's resident; a ring that
    // ended closes it here.
    let _: zbus::Result<()> = bus
        .call_method(
            Some(id.0.as_str()),
            "/org/freedesktop/Notifications",
            Some("org.freedesktop.Notifications"),
            "CloseNotification",
            &(id.1,),
        )
        .await
        .map(|_| ());
    Ok((action, token))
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
