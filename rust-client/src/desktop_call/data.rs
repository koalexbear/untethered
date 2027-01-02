//! Encrypted data packets between a call's clients: screen annotations and
//! the colour game.
use super::SenderKey;
use crate::colour_game::{self, Seat};
use livekit::prelude::*;
use std::collections::BTreeMap;

/// Send `payload` to these participants; whether the SDK took it.
pub(super) async fn send(
    room: &Room,
    key: &SenderKey,
    topic: &str,
    payload: Vec<u8>,
    reliable: bool,
    to: Vec<ParticipantIdentity>,
) -> bool {
    if to.is_empty() {
        return false;
    }
    // The SDK uses the index of the last key installed, possibly a peer's.
    // Select our index before sending, without reinstalling a key per packet.
    let manager = room.e2ee_manager();
    let Some(provider) = manager.key_provider() else {
        return false;
    };
    let local = room.local_participant();
    let index = i32::from(key.index);
    #[cfg(not(target_arch = "wasm32"))]
    let current = provider.get_latest_key_index() == index;
    // The browser's library keeps one per participant.
    #[cfg(target_arch = "wasm32")]
    let current = provider.selected(&local.identity()) == index;
    if !manager.is_dc_encryption_enabled()
        || (!current && !provider.set_key(&local.identity(), index, key.bytes.to_vec()))
    {
        return false;
    }
    let data = DataPacket {
        reliable,
        payload,
        topic: Some(topic.into()),
        destination_identities: to,
    };
    super::time::timeout(super::SECOND, local.publish_data(data))
        .await
        .is_ok_and(|sent| sent.is_ok())
}

/// Send what the colour game has to say. `others` are the call's other
/// members, their users by LiveKit identity.
pub(super) async fn play(
    seat: &Seat,
    room: &Room,
    key: &SenderKey,
    others: &BTreeMap<String, String>,
) {
    for (to, payload) in seat.take() {
        let to = match to {
            Some(one) => vec![one.into()],
            None => others.keys().cloned().map(Into::into).collect(),
        };
        // A lost packet is made up for at the next tick.
        send(room, key, colour_game::TOPIC, payload, true, to).await;
    }
}
