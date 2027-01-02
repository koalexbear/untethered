//! Recording shared sound on Linux: `parec` on one playback stream, or the
//! `untethered-system-audio` helper.
use super::*;
use std::process::Stdio;
use tokio::{io::AsyncReadExt, process::Command};

/// One application's stream, until it ends.
pub(super) async fn record_app(src: &NativeAudioSource, app: AppStream) -> Result<()> {
    let mut child = Command::new("parec")
        .args([
            "--raw",
            "--format=s16le",
            "--rate=48000",
            "--channels=1",
            "--latency-msec=40",
            "--client-name=Untethered",
            "--stream-name=Shared application audio",
        ])
        .arg(format!("--monitor-stream={}", app.index))
        .arg(format!("--device={}", app.monitor))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| "Cannot open application audio. Is parec installed?")?;
    let mut pipe = child.stdout.take().unwrap();
    // Verify again after binding. The recorder stays bound to this individual sink input.
    if !app.present().await {
        return Err("Selected playback stream is no longer available.");
    }
    let read = pump(&mut pipe, src, "Selected application audio ended.");
    let watch_source = async {
        loop {
            time::sleep(SECOND * 2).await;
            if !app.present().await {
                return Err("Selected playback stream ended. Choose another to resume.");
            }
        }
    };
    tokio::select! {r=read=>r,r=watch_source=>r}
}
/// Everything the desktop plays except Untethered, from the
/// `untethered-system-audio` helper (calls plan C2). It exits with us: its
/// stdin is a pipe from this process, and stopping kills it. Its virtual
/// sink and links go with it.
pub(super) async fn record_system(src: &NativeAudioSource) -> Result<()> {
    let helper = cameras::helper("untethered-system-audio")
        .ok_or("Could not locate the system audio helper.")?;
    let mut child = Command::new(helper)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        // Its few lines (what it links) go to our log.
        .stderr(Stdio::inherit())
        .kill_on_drop(true)
        .spawn()
        .map_err(
            |_| "System audio helper unavailable. Build or install untethered-system-audio.",
        )?;
    // Held, never written: it closes when this task ends, or we do.
    let _stdin = child.stdin.take();
    let mut pipe = child.stdout.take().unwrap();
    let ended = pump(&mut pipe, src, "System audio ended.").await;
    drop(pipe);
    let status = time::timeout(SECOND, child.wait()).await;
    Err(
        match status.ok().and_then(|s| s.ok()).and_then(|s| s.code()) {
            Some(2) => "Entire system needs PipeWire.",
            Some(3) => "Could not set up system audio.",
            Some(4) => "System audio stopped: PipeWire went away.",
            _ => ended.err().unwrap_or("System audio ended."),
        },
    )
}
/// 10 ms frames of 48 kHz mono PCM from a recorder's stdout, until it ends.
async fn pump(
    pipe: &mut tokio::process::ChildStdout,
    src: &NativeAudioSource,
    ended: &'static str,
) -> Result<()> {
    let mut buf = [0; 960];
    loop {
        pipe.read_exact(&mut buf).await.map_err(|_| ended)?;
        let data = buf
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(i16::from_le_bytes)
            .collect::<Vec<_>>();
        src.capture_frame(&AudioFrame {
            data: data.into(),
            sample_rate: 48000,
            num_channels: 1,
            samples_per_channel: 480,
        })
        .await
        .map_err(|_| "Application audio capture failed.")?;
    }
}
