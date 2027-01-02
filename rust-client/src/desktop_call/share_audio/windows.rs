//! Recording shared sound on Windows with WASAPI's process loopback: what
//! one app plays, or everything except what this process does.
use super::{
    audio::{
        self, Input,
        wasapi::{Tap, record},
    },
    *,
};

const UNAVAILABLE: &str =
    "Could not record sound. Sharing sound needs Windows 10 version 2004 or later.";

/// One app's sound, until the app closes.
pub(super) async fn record_app(src: &NativeAudioSource, app: AppStream) -> Result<()> {
    let ended = async {
        loop {
            time::sleep(SECOND * 2).await;
            if !app.present().await {
                return Err("The app whose sound you shared closed. Choose another to resume.");
            }
        }
    };
    tokio::select! {r=pump(src, Tap::Process(app.process))=>r,r=ended=>r}
}
/// Everything the computer plays except Yapwing.
pub(super) async fn record_system(src: &NativeAudioSource) -> Result<()> {
    pump(src, Tap::AllBut(std::process::id())).await
}
async fn pump(src: &NativeAudioSource, tap: Tap) -> Result<()> {
    let mut recording = record(tap)?;
    let mut frame = [0; audio::SAMPLES];
    while recording.read(&mut frame).await {
        src.capture_frame(&AudioFrame {
            data: frame.as_slice().into(),
            sample_rate: audio::RATE,
            num_channels: 1,
            samples_per_channel: audio::SAMPLES as u32,
        })
        .await
        .map_err(|_| "Application audio capture failed.")?;
    }
    Err(UNAVAILABLE)
}
