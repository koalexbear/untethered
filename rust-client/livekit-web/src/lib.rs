//! The parts of the LiveKit Rust SDK's interface that Yapwing's calls use, on
//! LiveKit's browser library (`js/livekit.js`). Names, shapes and meanings
//! follow the SDK, so the call code (`desktop_call.rs` and its modules) is
//! the same one on the desktop and in the browser: there `livekit` names this
//! crate.
//!
//! Media stays in the browser. An audio or video source is a
//! `MediaStreamTrack`, not frames handed over one by one, and a remote track
//! gives its `MediaStreamTrack` to whoever plays or draws it.
//!
//! Keys and cryptors differ in one way. The SDK has a cryptor for each track
//! that picks its own key; the library has one key in use for each
//! participant. Selecting a key on any of our tracks selects it for all of
//! them, which is what calls do anyway.
#![cfg(target_arch = "wasm32")]

pub mod e2ee;
mod js;
pub mod options;
mod participant;
mod room;
pub mod stats;
pub mod track;

pub use room::{Room, RoomError, RoomEvent, RoomOptions, RoomResult, SessionStats};

/// Load LiveKit's library from beside the page, which connecting does too, to
/// learn early whether it's there. Only here: the SDK is always there.
pub async fn load() -> Result<(), ()> {
    js::load().await.map(drop).map_err(drop)
}

pub mod prelude {
    pub use crate::{
        options::TrackPublishOptions,
        participant::{
            DataPacket, DisconnectReason, LocalParticipant, ParticipantIdentity, RemoteParticipant,
        },
        room::{ConnectionState, Room, RoomError, RoomEvent, RoomOptions, RoomResult},
        track::{
            LocalAudioTrack, LocalTrack, LocalTrackPublication, LocalVideoTrack, RemoteAudioTrack,
            RemoteTrack, RemoteTrackPublication, RemoteVideoTrack, TrackDimension, TrackKind,
            TrackSid, TrackSource,
        },
    };
}

/// Where the SDK has libwebrtc's own types.
pub mod webrtc {
    pub use crate::stats;
    pub mod native {
        pub mod frame_cryptor {
            pub use crate::e2ee::FrameCryptor;
        }
    }
}
