//! The screen share's sound: one explicitly chosen application's playback
//! stream, or everything the desktop plays except Untethered (calls plan C2),
//! never the plain output mix, which has the call in it.
use super::{room_video::Extra, *};
use crate::call_devices::AppStream;
use std::fmt;
use uuid::Uuid;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux::{record_app, record_system};
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use self::windows::{record_app, record_system};
#[cfg(not(target_arch = "wasm32"))]
use livekit::webrtc::{
    audio_source::native::NativeAudioSource,
    prelude::{AudioFrame, AudioSourceOptions, RtcAudioSource},
};

/// The sound that goes with a screen share (Go Live's Audio).
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub enum ShareSound {
    /// One application's playback stream.
    App(AppStream),
    /// Every application's playback except Untethered's own: the call,
    /// ringing and notification sounds never reach it. On Linux the
    /// `untethered-system-audio` helper links each app to a virtual sink
    /// of its own and records that; on Windows, WASAPI's process loopback
    /// leaves this process out. In the browser it's the sound of what you
    /// share, when its picker gives any.
    System,
}
impl fmt::Display for ShareSound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::App(app) => app.fmt(f),
            Self::System if cfg!(target_arch = "wasm32") => f.write_str("What you share"),
            Self::System => f.write_str("Entire system"),
        }
    }
}
impl fmt::Debug for ShareSound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}
impl ShareSound {
    /// The panel's note while it starts.
    pub fn starting(&self) -> &'static str {
        match self {
            Self::App(_) => "Starting application audio…",
            Self::System if cfg!(target_arch = "wasm32") => "Starting the share’s sound…",
            Self::System => "Starting system audio…",
        }
    }
}

#[derive(Default)]
pub(super) struct Publisher {
    window: Option<Uuid>,
    attempt: Option<Uuid>,
    retired: Option<Uuid>,
    sid: Option<TrackSid>,
    worker: JoinSet<Result<()>>,
}
impl Publisher {
    async fn stop(&mut self, lk: &Room) -> Result<()> {
        self.worker.shutdown().await;
        if let Some(sid) = self.sid.take() {
            lk.local_participant()
                .unpublish_track(&sid)
                .await
                .map_err(|_| "Could not stop sharing application audio.")?;
        }
        Ok(())
    }
    pub(super) async fn sync(
        &mut self,
        capture: Option<(Uuid, watch::Receiver<Extra>)>,
        lk: &Room,
        key: u8,
        mode: &watch::Receiver<AudioMode>,
        events: &Sender<Value>,
        room: &str,
    ) -> Result<()> {
        let window = capture.as_ref().map(|(id, _)| *id);
        let request = {
            let m = mode.borrow();
            if window.is_some() && window == m.video[VideoInput::Window as usize] {
                m.send_app.clone()
            } else {
                None
            }
        };
        let attempt = request.as_ref().map(|(id, _)| *id);
        if self.window == window && self.attempt == attempt {
            return Ok(());
        }
        if self.window != window && self.attempt.is_some() {
            self.retired = self.attempt;
        }
        self.stop(lk).await?;
        self.attempt = attempt;
        self.window = window;
        if let (Some(window), Some((id, app))) = (capture, request) {
            if self.retired == Some(id) {
                self.finish(
                    Err("Window share changed. Select application audio again."),
                    lk,
                    events,
                    room,
                )
                .await?;
                return Ok(());
            }
            let result = self
                .start(lk, key, mode.clone(), window, id, app.clone())
                .await;
            if result.is_err() {
                self.stop(lk).await?;
            }
            let _=events.send(json!({"command":"share_audio_status","data":{"room":room,"attempt":id.to_string(),
                "live":result.is_ok(),"label":result.map(|()|format!("Sharing audio: {app}")).unwrap_or_else(str::to_owned)}})).await;
        }
        Ok(())
    }
    async fn start(
        &mut self,
        lk: &Room,
        key: u8,
        mode: watch::Receiver<AudioMode>,
        window: (Uuid, watch::Receiver<Extra>),
        id: Uuid,
        sound: ShareSound,
    ) -> Result<()> {
        if let ShareSound::App(app) = &sound
            && !app.present().await
        {
            return Err("Playback stream disappeared. Refresh and choose again.");
        }
        #[cfg(not(target_arch = "wasm32"))]
        let src = NativeAudioSource::new(AudioSourceOptions::default(), 48000, 1, 50);
        #[cfg(not(target_arch = "wasm32"))]
        let sent = RtcAudioSource::Native(src.clone());
        #[cfg(target_arch = "wasm32")]
        let src = window.1.borrow().clone().ok_or(
            "Your browser gave no sound with this share. To send sound, go live again and \
             choose a tab, or a screen with its sound.",
        )?;
        #[cfg(target_arch = "wasm32")]
        let sent = audio::source(src.clone());
        let track = LocalAudioTrack::create_audio_track("Application audio", sent);
        let p = lk
            .local_participant()
            .publish_track(
                LocalTrack::Audio(track),
                TrackPublishOptions {
                    source: TrackSource::ScreenshareAudio,
                    ..Default::default()
                },
            )
            .await
            .map_err(|_| "Could not publish application audio.")?;
        self.sid = Some(p.sid());
        let fc = lk
            .e2ee_manager()
            .frame_cryptors()
            .remove(&(lk.local_participant().identity(), p.sid()))
            .ok_or("Application audio encryption unavailable.")?;
        if p.encryption_type() != EncryptionType::Gcm || !fc.enabled() {
            return Err("Application audio encryption unavailable.");
        }
        fc.set_key_index(key.into());
        if fc.key_index() != i32::from(key) {
            return Err("Cannot encrypt application audio.");
        }
        self.worker.spawn(record(src, sound, mode, window, id));
        Ok(())
    }
    /// A LiveKit restart republished our track under a new SID.
    pub(super) fn rebind(&mut self, previous: &TrackSid, now: &LocalTrackPublication) {
        if self.sid.as_ref() == Some(previous) {
            self.sid = Some(now.sid());
        }
    }
    pub(super) async fn ended(&mut self) -> Result<()> {
        if self.worker.is_empty() {
            return std::future::pending().await;
        }
        self.worker
            .join_next()
            .await
            .and_then(|j| j.ok())
            .unwrap_or(Err("Application audio interrupted."))
    }
    pub(super) async fn finish(
        &mut self,
        result: Result<()>,
        lk: &Room,
        events: &Sender<Value>,
        room: &str,
    ) -> Result<()> {
        self.stop(lk).await?;
        if let Some(id) = self.attempt {
            let _=events.send(json!({"command":"share_audio_status","data":{"room":room,"attempt":id.to_string(),"live":false,
                "label":result.err().unwrap_or("Application audio stopped.")}})).await;
        }
        Ok(())
    }
}
async fn record(
    #[cfg(not(target_arch = "wasm32"))] src: NativeAudioSource,
    #[cfg(target_arch = "wasm32")] src: web_sys::MediaStreamTrack,
    sound: ShareSound,
    mut mode: watch::Receiver<AudioMode>,
    (window, mut capture_lifetime): (Uuid, watch::Receiver<Extra>),
    id: Uuid,
) -> Result<()> {
    let stop = |m: &AudioMode| {
        m.video[VideoInput::Window as usize] != Some(window)
            || m.send_app.as_ref().is_none_or(|r| r.0 != id)
    };
    #[cfg(target_arch = "wasm32")]
    let capture = async {
        let _ = sound;
        audio::ended(&src).await;
        Ok(())
    };
    #[cfg(not(target_arch = "wasm32"))]
    let capture = async {
        match sound {
            ShareSound::App(app) => record_app(&src, app).await,
            ShareSound::System => record_system(&src).await,
        }
    };
    tokio::select! {biased;_=capture_lifetime.changed()=>Ok(()),_=mode.wait_for(stop)=>Ok(()),r=capture=>r}
}
