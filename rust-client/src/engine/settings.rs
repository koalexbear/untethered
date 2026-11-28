//! Settings that follow the account to every device, as global account
//! data (ROADMAP S1; the App's side is settings.rs): read receipts, typing
//! notices and compact message display under our own name, and the link
//! preview default where Element keeps it.
//!
//! Read receipts and typing notices were first saved as
//! `com.untethered.*`. The first time this engine meets an account with a
//! value under the old name and none under the new one, it copies the value
//! over, so nobody loses a choice; after that only the new name counts.
use super::{Event, Failure, messaging, typing};
use crate::settings::{APPEARANCE, Appearance, Synced};
use matrix_sdk::{Client, ruma::events::GlobalAccountDataEventType};
use serde_json::{Value, json};

/// Whether read receipts are public: `{"public": true}`. Missing means
/// private.
pub const READ_RECEIPTS: &str = "io.github.koalexbear.untethered.read_receipts";
/// Whether to send typing notices: `{"send": false}`. Missing means on.
pub const TYPING: &str = "io.github.koalexbear.untethered.typing_notices";
/// Element's link preview default for unencrypted rooms:
/// `{"disable": true}`.
pub const PREVIEW_DEFAULT: &str = "org.matrix.preview_urls";
/// Where the first two lived before S1.
const LEGACY: [(&str, &str); 2] = [
    ("com.untethered.read_receipts.v1", READ_RECEIPTS),
    ("com.untethered.typing_notices.v1", TYPING),
];

/// The new name for an old one.
fn renamed(kind: &str) -> Option<&'static str> {
    LEGACY
        .iter()
        .find(|(old, _)| *old == kind)
        .map(|(_, new)| *new)
}

async fn current(client: &Client, kind: &str) -> Option<Value> {
    client
        .account()
        .account_data_raw(GlobalAccountDataEventType::from(kind))
        .await
        .ok()
        .flatten()
        .and_then(|raw| raw.deserialize_as::<Value>().ok())
}

/// `kind`'s content, copying a value saved under its old name over first.
async fn migrated(client: &Client, kind: &'static str) -> Option<Value> {
    if let Some(value) = current(client, kind).await {
        return Some(value);
    }
    let (old, _) = LEGACY.iter().find(|(_, new)| *new == kind)?;
    let value = current(client, old).await?;
    // Best effort: when it fails, the next start tries again.
    let _ = messaging::set_preference(client, kind, value.clone()).await;
    Some(value)
}

/// The App's event for `kind`'s content, if it's one of these settings.
pub fn event(kind: &str, content: &Value) -> Option<Event> {
    Some(match kind {
        READ_RECEIPTS => Event::ReadSharing(content["public"] == true),
        TYPING => Event::TypingSharing(typing::sends(content)),
        APPEARANCE => Event::Setting(Synced::Appearance(Appearance::from_content(content))),
        PREVIEW_DEFAULT => Event::Setting(Synced::PreviewDefault(content["disable"] != true)),
        _ => return None,
    })
}

/// Every setting's value now, for the App at startup.
pub async fn all(client: &Client) -> Vec<Event> {
    let mut found = Vec::new();
    for kind in [READ_RECEIPTS, TYPING] {
        let content = migrated(client, kind).await.unwrap_or(Value::Null);
        found.extend(event(kind, &content));
    }
    for kind in [APPEARANCE, PREVIEW_DEFAULT] {
        let content = current(client, kind).await.unwrap_or(Value::Null);
        found.extend(event(kind, &content));
    }
    found
}

/// A synced change to `kind`: the App's event, migrating an old name's
/// value when the new name has none yet (another device still running an
/// older Untethered, or this account's first start after S1).
pub async fn changed(client: &Client, kind: &str, content: &Value) -> Option<Event> {
    if let Some(new) = renamed(kind) {
        if current(client, new).await.is_some() {
            return None;
        }
        let _ = messaging::set_preference(client, new, content.clone()).await;
        return event(new, content);
    }
    event(kind, content)
}

pub async fn save(client: &Client, setting: Synced) -> Result<(), Failure> {
    let (kind, content) = match setting {
        Synced::Appearance(a) => (APPEARANCE, a.content()),
        Synced::PreviewDefault(on) => (PREVIEW_DEFAULT, json!({ "disable": !on })),
    };
    messaging::set_preference(client, kind, content).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_setting_reads_its_content_and_missing_values_take_the_default() {
        assert!(matches!(
            event(READ_RECEIPTS, &Value::Null),
            Some(Event::ReadSharing(false))
        ));
        assert!(matches!(
            event(READ_RECEIPTS, &json!({"public": true})),
            Some(Event::ReadSharing(true))
        ));
        assert!(matches!(
            event(TYPING, &Value::Null),
            Some(Event::TypingSharing(true))
        ));
        assert!(matches!(
            event(TYPING, &json!({"send": false})),
            Some(Event::TypingSharing(false))
        ));
        assert!(matches!(
            event(APPEARANCE, &json!({"message_display": "compact"})),
            Some(Event::Setting(Synced::Appearance(Appearance {
                compact: true
            })))
        ));
        assert!(matches!(
            event(PREVIEW_DEFAULT, &Value::Null),
            Some(Event::Setting(Synced::PreviewDefault(true)))
        ));
        assert!(matches!(
            event(PREVIEW_DEFAULT, &json!({"disable": true})),
            Some(Event::Setting(Synced::PreviewDefault(false)))
        ));
        assert!(event("m.push_rules", &Value::Null).is_none());
    }

    #[test]
    fn the_old_names_map_to_ours() {
        assert_eq!(
            renamed("com.untethered.read_receipts.v1"),
            Some(READ_RECEIPTS)
        );
        assert_eq!(renamed("com.untethered.typing_notices.v1"), Some(TYPING));
        assert_eq!(renamed(READ_RECEIPTS), None);
        for (_, new) in LEGACY {
            assert!(new.starts_with("io.github.koalexbear.untethered."));
        }
    }
}
