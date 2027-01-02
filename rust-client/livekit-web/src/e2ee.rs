//! End-to-end encryption: each participant's keys, and what our own tracks
//! are encrypted with.
use crate::{
    js,
    participant::ParticipantIdentity,
    prelude::{LocalTrackPublication, TrackSid},
};
use std::{collections::HashMap, rc::Rc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncryptionType {
    None,
    Gcm,
}

#[derive(Clone)]
pub struct E2eeOptions {
    pub encryption_type: EncryptionType,
    pub key_provider: key_provider::KeyProvider,
}

pub mod key_provider {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum KeyDerivationAlgorithm {
        /// The only one MatrixRTC uses, and the only one here.
        HKDF,
    }
    #[derive(Clone, Debug)]
    pub struct KeyProviderOptions {
        pub ratchet_window_size: i32,
        pub key_ring_size: i32,
        pub key_derivation_algorithm: KeyDerivationAlgorithm,
    }
    impl Default for KeyProviderOptions {
        fn default() -> Self {
            Self {
                ratchet_window_size: 0,
                key_ring_size: 16,
                key_derivation_algorithm: KeyDerivationAlgorithm::HKDF,
            }
        }
    }

    /// Every participant's keys, for all the rooms of a call.
    #[derive(Clone)]
    pub struct KeyProvider {
        pub(crate) js: Rc<js::Keys>,
        ring: i32,
    }
    impl KeyProvider {
        pub fn new(options: KeyProviderOptions) -> Self {
            Self {
                js: Rc::new(js::Keys::new(
                    options.ratchet_window_size,
                    options.key_ring_size,
                )),
                ring: options.key_ring_size,
            }
        }
        /// The index of the key `identity` encrypts with; -1 without one.
        pub fn selected(&self, identity: &ParticipantIdentity) -> i32 {
            self.js.selected(identity.as_str())
        }
        /// Keep a participant's key; the newest is the one in use.
        pub fn set_key(&self, identity: &ParticipantIdentity, index: i32, key: Vec<u8>) -> bool {
            if !(0..self.ring).contains(&index) || key.is_empty() {
                return false;
            }
            self.js.set(identity.as_str(), index, &key);
            true
        }
    }
}

/// What one of our tracks is encrypted with.
#[derive(Clone)]
pub struct FrameCryptor {
    keys: key_provider::KeyProvider,
    identity: ParticipantIdentity,
    enabled: bool,
}
impl FrameCryptor {
    pub fn enabled(&self) -> bool {
        self.enabled
    }
    pub fn set_key_index(&self, index: i32) {
        self.keys.js.select(self.identity.as_str(), index);
    }
    pub fn key_index(&self) -> i32 {
        self.keys.js.selected(self.identity.as_str())
    }
}

pub struct E2eeManager {
    pub(crate) link: js::Link,
    pub(crate) keys: Option<key_provider::KeyProvider>,
}
impl E2eeManager {
    pub fn enabled(&self) -> bool {
        self.keys.is_some() && self.link.encrypted()
    }
    pub fn key_provider(&self) -> Option<key_provider::KeyProvider> {
        self.keys.clone()
    }
    /// Whether data packets are encrypted too.
    pub fn is_dc_encryption_enabled(&self) -> bool {
        self.enabled() && self.link.encrypts_data()
    }
    /// Our own tracks' cryptors. Nobody asks for the others'.
    pub fn frame_cryptors(&self) -> HashMap<(ParticipantIdentity, TrackSid), FrameCryptor> {
        let Some(keys) = &self.keys else {
            return HashMap::new();
        };
        let local = self.link.room().local();
        let identity = ParticipantIdentity(local.identity());
        js::publications(&local)
            .into_iter()
            .map(|js| {
                let publication = LocalTrackPublication { js };
                let cryptor = FrameCryptor {
                    keys: keys.clone(),
                    identity: identity.clone(),
                    enabled: self.link.encrypted()
                        && publication.encryption_type() == EncryptionType::Gcm,
                };
                ((identity.clone(), publication.sid()), cryptor)
            })
            .collect()
    }
}
