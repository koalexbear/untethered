//! Chromium captures Opus in WebM. Repackage the original packets in Ogg
//! rather than re-encoding them or labelling WebM as Ogg.
use super::{Clip, waveform};
use matroska_demuxer::{Frame, MatroskaFile};
use ogg::writing::{PacketWriteEndInfo, PacketWriter};
use std::{io::Cursor, time::Duration};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/web/voice-recorder.js")]
extern "C" {
    pub fn supported() -> bool;
    fn create_take() -> JsValue;
    #[wasm_bindgen(catch)]
    async fn start_take(
        take: &JsValue,
        limit_ms: u32,
        device: Option<String>,
    ) -> Result<(), JsValue>;
    fn failure(take: &JsValue) -> Option<String>;
    fn elapsed(take: &JsValue) -> f64;
    fn peaks(take: &JsValue, last: usize) -> js_sys::Float32Array;
    #[wasm_bindgen(catch)]
    async fn finish_take(take: &JsValue) -> Result<js_sys::Uint8Array, JsValue>;
    fn discard(take: &JsValue);
}

pub struct Capture(JsValue);

impl Capture {
    /// Record from `device`, or the browser's default microphone.
    pub async fn start(limit: Duration, device: Option<String>) -> Result<Self, String> {
        let capture = Self(create_take());
        start_take(&capture.0, limit.as_millis() as u32, device)
            .await
            .map_err(|_| "Couldn't start recording. Check your browser's microphone permission.")?;
        Ok(capture)
    }

    pub fn progress(&self, n: usize) -> (Duration, Vec<f32>) {
        (
            Duration::from_millis(elapsed(&self.0) as u64),
            peaks(&self.0, n).to_vec(),
        )
    }

    pub fn failure(&self) -> Option<String> {
        failure(&self.0)
    }

    pub async fn finish(self) -> Result<Clip, String> {
        let bytes = finish_take(&self.0)
            .await
            .map_err(|_| "Couldn't finish the recording.")?;
        let (ogg, duration_ms) =
            remux(&bytes.to_vec()).ok_or("Couldn't read the recorded Opus audio.")?;
        Ok(Clip {
            ogg,
            duration_ms,
            waveform: waveform(&peaks(&self.0, 0).to_vec()),
        })
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        discard(&self.0);
    }
}

/// Opus packet duration in 48 kHz samples (RFC 6716 §3.1, TOC byte).
fn samples(packet: &[u8]) -> Option<u64> {
    let toc = *packet.first()?;
    let config = toc >> 3;
    let per_frame = match config {
        0..=11 => [480, 960, 1920, 2880][usize::from(config % 4)],
        12..=15 => [480, 960][usize::from(config % 2)],
        _ => [120, 240, 480, 960][usize::from(config % 4)],
    };
    let count = match toc & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => u64::from(packet.get(1)? & 63),
    };
    let total = count * per_frame;
    (1..=5760).contains(&total).then_some(total)
}

fn remux(webm: &[u8]) -> Option<(Vec<u8>, u64)> {
    let mut input = MatroskaFile::open(Cursor::new(webm)).ok()?;
    let track = input.tracks().iter().find(|t| t.codec_id() == "A_OPUS")?;
    let number = track.track_number().get();
    let head = track.codec_private()?;
    if !head.starts_with(b"OpusHead") {
        return None;
    }
    let skip = u16::from_le_bytes(head.get(10..12)?.try_into().ok()?);
    let mut writer = PacketWriter::new(Vec::new());
    let mut serial = [0; 4];
    getrandom::fill(&mut serial).ok()?;
    let serial = u32::from_le_bytes(serial);
    use PacketWriteEndInfo::{EndPage, EndStream, NormalPacket};
    writer
        .write_packet(head.to_vec(), serial, EndPage, 0)
        .ok()?;
    // OpusTags, empty vendor and zero user comments (RFC 7845 §5.2).
    writer
        .write_packet(&b"OpusTags\0\0\0\0\0\0\0\0"[..], serial, EndPage, 0)
        .ok()?;
    let mut frame = Frame::default();
    let mut pending = None;
    let mut granule = 0;
    let mut page_start = 0;
    while input.next_frame(&mut frame).ok()? {
        if frame.track != number {
            continue;
        }
        let n = samples(&frame.data)?;
        if let Some(previous) = pending.replace(std::mem::take(&mut frame.data)) {
            // At least one seek point a second, also for low-bitrate speech.
            let page = if granule - page_start >= 48_000 {
                page_start = granule;
                EndPage
            } else {
                NormalPacket
            };
            writer.write_packet(previous, serial, page, granule).ok()?;
        }
        granule += n;
    }
    writer
        .write_packet(pending?, serial, EndStream, granule)
        .ok()?;
    let duration_ms = granule.checked_sub(u64::from(skip))? / 48;
    Some((writer.into_inner(), duration_ms))
}
