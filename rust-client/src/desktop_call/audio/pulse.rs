//! Call audio on Linux, through PulseAudio's command-line clients.
use super::{AudioIo, BoxFuture, Catalog, Frame, Input, Output, Result, SAMPLES};
use std::{process::Stdio, sync::Arc};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{Child, ChildStdin, ChildStdout, Command},
};

pub(in crate::desktop_call) fn platform() -> Arc<dyn AudioIo> {
    Arc::new(Pulse)
}

/// `pacat` children, killed when their stream is dropped. In-process PipeWire
/// clashes with libwebrtc's embedded PipeWire symbols (see `cameras.rs`).
struct Pulse;
impl Pulse {
    fn spawn(record: bool, device: Option<&str>) -> Result<Child> {
        let mut p = Command::new("pacat");
        p.args([
            if record { "--record" } else { "--playback" },
            "--raw",
            "--format=s16le",
            "--rate=48000",
            "--channels=1",
            "--latency-msec=40",
            "--client-name=Untethered",
            "--stream-name=Voice call",
        ])
        .kill_on_drop(true)
        .stderr(Stdio::null());
        if let Some(device) = device {
            p.arg("--device").arg(device);
        }
        if record {
            p.stdin(Stdio::null()).stdout(Stdio::piped());
        } else {
            p.stdin(Stdio::piped()).stdout(Stdio::null());
        }
        p.spawn()
            .map_err(|_| "Cannot open audio. Install the PulseAudio client tools.")
    }
}
impl AudioIo for Pulse {
    fn open_input(&self, device: Option<&str>) -> Result<Box<dyn Input>> {
        let mut child = Self::spawn(true, device)?;
        let pipe = child.stdout.take().ok_or("Cannot open audio.")?;
        Ok(Box::new(PacatInput {
            _child: child,
            pipe,
            bytes: [0; SAMPLES * 2],
        }))
    }
    fn open_output(&self, device: Option<&str>) -> Result<Box<dyn Output>> {
        let mut child = Self::spawn(false, device)?;
        let pipe = child.stdin.take().ok_or("Cannot open audio.")?;
        bound(&pipe);
        Ok(Box::new(PacatOutput {
            _child: child,
            pipe,
            bytes: [0; SAMPLES * 2],
        }))
    }
    fn list_devices(&self) -> BoxFuture<'static, Result<Catalog>> {
        Box::pin(Catalog::read())
    }
}
/// Let at most a page (about 43 ms of audio) wait in the pipe to a playback
/// `pacat`, so `pacat` paces the mixer. The mixer runs on a timer: whatever
/// it wrote while `pacat` started, or in a burst after a stall, would
/// otherwise wait in the 64 KiB pipe for good, up to 680 ms of delay that a
/// listener hears and the echo canceller has to find between its reference
/// and the microphone.
fn bound(pipe: &ChildStdin) {
    use std::os::fd::AsRawFd;
    // SAFETY: fcntl on a pipe descriptor this process owns; on failure the
    // pipe keeps its default size.
    unsafe { libc::fcntl(pipe.as_raw_fd(), libc::F_SETPIPE_SZ, 4096) };
}
struct PacatInput {
    _child: Child,
    pipe: ChildStdout,
    bytes: [u8; SAMPLES * 2],
}
impl Input for PacatInput {
    fn read<'a>(&'a mut self, frame: &'a mut Frame) -> BoxFuture<'a, bool> {
        Box::pin(async move {
            if self.pipe.read_exact(&mut self.bytes).await.is_err() {
                return false;
            }
            for (sample, bytes) in frame.iter_mut().zip(self.bytes.as_chunks::<2>().0) {
                *sample = i16::from_le_bytes(*bytes);
            }
            true
        })
    }
}
struct PacatOutput {
    _child: Child,
    pipe: ChildStdin,
    bytes: [u8; SAMPLES * 2],
}
impl Output for PacatOutput {
    fn write<'a>(&'a mut self, frame: &'a Frame) -> BoxFuture<'a, bool> {
        Box::pin(async move {
            for (bytes, sample) in self.bytes.as_chunks_mut::<2>().0.iter_mut().zip(frame) {
                *bytes = sample.to_le_bytes();
            }
            self.pipe.write_all(&self.bytes).await.is_ok()
        })
    }
}
