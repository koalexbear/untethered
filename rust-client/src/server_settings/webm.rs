//! Convert a local WebM once. The pack and `m.sticker` event contain only WebP.
use super::{EMOTE_BYTES, EMOTE_SIDE};
use crate::media::LocalFile;
use std::io::Cursor;

const SOURCE_LIMIT: u64 = 16 << 20;
const INVALID: &str = "Choose a WebM with a VP8, VP9 or AV1 video track.";
const TOO_BIG: &str = "The converted sticker exceeds 1 MiB. Try a shorter clip.";

pub(crate) fn candidate(file: &LocalFile) -> bool {
    #[cfg(target_arch = "wasm32")]
    if file.file.type_() == "video/webm" {
        return true;
    }
    file.name
        .rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("webm"))
}

struct Clip {
    width: u32,
    height: u32,
    seconds: f64,
    #[cfg(not(target_arch = "wasm32"))]
    decoder: Option<&'static str>,
}

impl Clip {
    fn inspect(bytes: &[u8]) -> Result<Self, &'static str> {
        let container =
            matroska_demuxer::MatroskaFile::open(Cursor::new(bytes)).map_err(|_| INVALID)?;
        if container.ebml_header().doc_type() != "webm" {
            return Err(INVALID);
        }
        let track = container
            .tracks()
            .iter()
            .find(|t| t.video().is_some())
            .ok_or(INVALID)?;
        let video = track.video().ok_or(INVALID)?;
        let (w, h) = (video.pixel_width().get(), video.pixel_height().get());
        if w > 4096 || h > 4096 {
            return Err("Choose a WebM up to 4096 × 4096.");
        }
        // FFmpeg's default VP8/9 decoders discard the WebM alpha plane.
        let _decoder = match track.codec_id() {
            "V_VP8" => Some("libvpx"),
            "V_VP9" => Some("libvpx-vp9"),
            "V_AV1" => None,
            _ => return Err(INVALID),
        };
        let info = container.info();
        let seconds =
            info.duration().unwrap_or_default() * info.timestamp_scale().get() as f64 / 1e9;
        if !(seconds > 0. && seconds <= 10.) {
            return Err("Choose a WebM with a known duration of up to 10 seconds.");
        }
        Ok(Self {
            width: w as u32,
            height: h as u32,
            seconds,
            #[cfg(not(target_arch = "wasm32"))]
            decoder: _decoder,
        })
    }

    fn size(&self, side: u32) -> (u32, u32) {
        let longest = self.width.max(self.height);
        let fit = |n: u32| ((n * longest.min(side) + longest / 2) / longest).max(1);
        (fit(self.width), fit(self.height))
    }

    fn fps(&self) -> u32 {
        // The sticker picker keeps 4 MiB of decoded frames. At 160×160
        // that fits 40 frames; sample longer clips over their full duration.
        ((40. / self.seconds) as u32).min(12)
    }
}

pub(super) async fn convert(file: LocalFile) -> Result<Vec<u8>, &'static str> {
    if file.size > SOURCE_LIMIT {
        return Err("Choose a WebM up to 16 MiB.");
    }
    let bytes = file.read_bytes(SOURCE_LIMIT).await?;
    let clip = Clip::inspect(&bytes)?;
    for side in [384, 192] {
        let (width, height) = clip.size(side);
        #[cfg(not(target_arch = "wasm32"))]
        let result = native(&bytes, &clip, width, height).await;
        #[cfg(target_arch = "wasm32")]
        let result = browser(&file.file, &clip, width, height).await;
        if matches!(result, Err(TOO_BIG)) && side > 192 && clip.width.max(clip.height) > 192 {
            continue;
        }
        let webp = result?;
        let (mime, (w, h)) =
            super::engine::describe(&webp).ok_or("Couldn't encode the WebP sticker.")?;
        if mime.essence_str() != "image/webp" || w > EMOTE_SIDE || h > EMOTE_SIDE {
            return Err("Couldn't encode the WebP sticker.");
        }
        return Ok(webp);
    }
    Err(TOO_BIG)
}

#[cfg(not(target_arch = "wasm32"))]
async fn native(
    bytes: &[u8],
    clip: &Clip,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, &'static str> {
    use std::{process::Stdio, time::Duration};
    use tokio::{fs, process::Command, time::timeout};
    const IO: &str = "Couldn't prepare the local sticker conversion.";
    let dir = tempfile::tempdir().map_err(|_| IO)?;
    let input = dir.path().join("input.webm");
    let output = dir.path().join("sticker.webp");
    fs::write(&input, bytes).await.map_err(|_| IO)?;
    let mut cmd = Command::new("ffmpeg");
    cmd.kill_on_drop(true)
        .args(["-nostdin", "-v", "error", "-f", "matroska", "-threads", "2"]);
    if let Some(decoder) = clip.decoder {
        cmd.args(["-c:v", decoder]);
    }
    let mut child = cmd
        .arg("-i")
        .arg(input)
        .args([
            "-map",
            "0:v:0",
            "-an",
            "-sn",
            "-dn",
            "-t",
            &clip.seconds.to_string(),
            "-vf",
            &format!(
                "fps={}:round=up,scale={width}:{height},setsar=1",
                clip.fps()
            ),
            "-c:v",
            "libwebp_anim",
            "-quality",
            "75",
            "-loop",
            "0",
        ])
        .arg(&output)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "Install FFmpeg and add it to PATH to import WebM stickers."
            } else {
                IO
            }
        })?;
    let status = match timeout(Duration::from_secs(30), child.wait()).await {
        Ok(status) => status.map_err(|_| IO)?,
        Err(_) => {
            let _ = child.kill().await;
            return Err("WebM conversion timed out. Try a smaller clip.");
        }
    };
    if !status.success() {
        return Err(
            "Couldn't convert the video. Check that FFmpeg supports its codec and animated WebP.",
        );
    }
    if fs::metadata(&output).await.map_err(|_| IO)?.len() > EMOTE_BYTES {
        return Err(TOO_BIG);
    }
    fs::read(output).await.map_err(|_| IO)
}

#[cfg(target_arch = "wasm32")]
async fn browser(
    file: &web_sys::File,
    clip: &Clip,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, &'static str> {
    use wasm_bindgen::prelude::*;
    #[wasm_bindgen(module = "/web/sticker.js")]
    extern "C" {
        #[wasm_bindgen(catch)]
        async fn sticker_webp(
            file: &web_sys::File,
            width: u32,
            height: u32,
            seconds: f64,
            fps: u32,
            limit: u32,
        ) -> Result<js_sys::Uint8Array, JsValue>;
    }
    sticker_webp(
        file,
        width,
        height,
        clip.seconds,
        clip.fps(),
        EMOTE_BYTES as u32,
    )
    .await
    .map(|bytes| bytes.to_vec())
    .map_err(|err| {
        if err.as_string().as_deref() == Some("size") {
            TOO_BIG
        } else {
            "This browser couldn't convert the WebM to WebP."
        }
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use image::{AnimationDecoder, codecs::webp::WebPDecoder, metadata::LoopCount};

    #[tokio::test]
    #[ignore = "requires FFmpeg with libvpx-vp9 and libwebp_anim"]
    async fn transparent_webm_becomes_a_looping_pack_image() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wave.WEBM");
        let source = concat!(
            "testsrc2=s=512x128:r=12:d=1,format=yuva420p,",
            "geq=lum='lum(X,Y)':cb='cb(X,Y)':cr='cr(X,Y)':a='if(lt(X,64),0,255)'"
        );
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                source,
                "-c:v",
                "libvpx-vp9",
                "-f",
                "webm",
            ])
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success());
        let file = LocalFile::from_path(path).unwrap();
        assert!(candidate(&file));
        let webp = convert(file).await.unwrap();
        assert!(webp.len() as u64 <= EMOTE_BYTES);
        let decoder = WebPDecoder::new(Cursor::new(&webp)).unwrap();
        assert!(matches!(decoder.loop_count(), LoopCount::Infinite));
        let frames = decoder.into_frames().collect_frames().unwrap();
        assert!(frames.len() >= 2);
        let first = frames[0].buffer();
        assert_eq!(first.dimensions(), (384, 96));
        assert_eq!(first[(0, 0)][3], 0);
        assert_eq!(first[(64, 64)][3], 255);
        assert_ne!(first, frames.last().unwrap().buffer());
    }
}
