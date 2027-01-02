/// Calls in the browser run on its own LiveKit library, under the same names.
#[cfg(target_arch = "wasm32")]
extern crate livekit_web as livekit;

#[cfg(calls)]
pub mod rtc_keys;
pub mod rtc_membership;
