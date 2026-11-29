//! Hardware video encoding and the codec each track goes out in (calls plan
//! C1).
//!
//! webrtc-sys compiles NVIDIA's NVENC (through CUDA) and VA-API encoders into
//! the client when their headers are there at build time (`cuda.h` under
//! `CUDA_HOME` or `/usr/local/cuda`; libva's pkg-config file), and loads
//! libcuda, libnvidia-encode and libva only when it starts, so the same
//! binary runs where they're missing. Both encode H.264; NVENC also encodes
//! H.265 and AV1, which are no use in a call with Element: Chromium's WebRTC
//! doesn't decode H.265, and Element Call's end-to-end encryption (its
//! livekit-client 2.23) refuses AV1 frames. VP8 and VP9 are always libvpx,
//! in software. So a hardware encoder means H.264.
//!
//! Cameras, and screens on Auto, use H.264 where a hardware encoder takes
//! the track and VP8 where none does (what Element Call itself sends, and
//! what this client sent before). A share can ask for H.264, VP9 or VP8
//! instead (Go Live's Codec). H.264 without a hardware encoder is Cisco's
//! OpenH264. LiveKit's frame cryptor is codec-aware on both sides: VP8
//! keeps its payload header in the clear, VP9 nothing, H.264 each slice's
//! NAL header.
//!
//! webrtc-sys 0.3.55's NVENC H.264 encoder takes tracks up to 720p at 30
//! fps only ([`Hardware::takes`]). It hands NVENC the level of the
//! negotiated `profile-level-id`, and LiveKit's SFU answers `42e01f`: level
//! 3.1, at most 3600 macroblocks a frame and 108,000 a second. Above that,
//! `nvEncInitializeEncoder` mostly fails with `NV_ENC_ERR_INVALID_PARAM`
//! (8) and libwebrtc falls back to OpenH264; it also never sets the
//! profile GUID it hands NVENC (`nv_profile_guid_` in
//! `src/nvidia/h264_encoder_impl.h`), so whether a bigger one starts
//! depends on what the heap held (1 of 6 runs of a 1596×928 share did).
//! Within level 3.1 it started every time. A webrtc-sys that sets
//! `NV_ENC_LEVEL_AUTOSELECT` and a constrained baseline profile GUID would
//! lift the limit (calls plan C1).
//!
//! libwebrtc picks NVENC first, then VA-API, then software for H.264 by
//! itself; a sender names a backend only when it must differ (software, or
//! VA-API beside an NVENC). A named backend swaps the encoder it started
//! with once the first bitrate is known, and libwebrtc retries a named
//! encoder that fails to start instead of falling back: a named NVENC that
//! can't start sends nothing at all. Which encoder actually runs is in the
//! stats (`encoderImplementation`); the connection popover shows it
//! (`connection.rs`).
//!
//! `UNTETHERED_VIDEO_ENCODER=software` turns hardware encoding off (cameras
//! and Auto then send VP8; a share set to H.264 uses OpenH264), `nvenc` or
//! `vaapi` allows only that one, and tries it at any size (to measure it).
//! Anything else, or nothing, uses whichever is there.
//!
//! Decoding stays in software: webrtc-sys's NVDEC H.264 decoder corrupts the
//! heap when a stream changes size (a simulcast camera switching layers
//! crashed the receiving client), so [`before_threads`] turns it off and
//! libwebrtc's FFmpeg decoder takes H.264.
use super::VideoInput;
use livekit::options::{VideoCodec, VideoEncoderBackend};
use std::sync::{
    OnceLock,
    atomic::{AtomicBool, Ordering},
};

/// The codec Go Live asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Codec {
    /// H.264 on a hardware encoder, else VP8.
    #[default]
    Auto,
    H264,
    Vp9,
    Vp8,
}

impl Codec {
    pub const ALL: [Self; 4] = [Self::Auto, Self::H264, Self::Vp9, Self::Vp8];
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::H264 => "H.264",
            Self::Vp9 => "VP9",
            Self::Vp8 => "VP8",
        }
    }
    /// Its name in QA control tags: `auto`, `h264`, `vp9`, `vp8`.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::H264 => "h264",
            Self::Vp9 => "vp9",
            Self::Vp8 => "vp8",
        }
    }
}

/// A hardware video encoder this machine has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hardware {
    Nvenc,
    Vaapi,
}

impl Hardware {
    pub fn name(self) -> &'static str {
        match self {
            Self::Nvenc => "NVIDIA NVENC",
            Self::Vaapi => "VA-API",
        }
    }
    fn backend(self) -> VideoEncoderBackend {
        match self {
            Self::Nvenc => VideoEncoderBackend::Nvenc,
            Self::Vaapi => VideoEncoderBackend::Vaapi,
        }
    }
}

/// What `UNTETHERED_VIDEO_ENCODER` allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Allow {
    Any,
    Software,
    Only(Hardware),
}

impl Allow {
    fn from_env() -> Self {
        Self::parse(std::env::var("UNTETHERED_VIDEO_ENCODER").ok().as_deref())
    }
    fn parse(value: Option<&str>) -> Self {
        match value.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
            Some("software" | "off" | "0") => Self::Software,
            Some("nvenc") => Self::Only(Hardware::Nvenc),
            Some("vaapi") => Self::Only(Hardware::Vaapi),
            _ => Self::Any,
        }
    }
    /// The hardware encoder to use among those libwebrtc found, in its own
    /// order (NVENC before VA-API).
    fn pick(self, available: &[VideoEncoderBackend]) -> Option<Hardware> {
        let has = |h: Hardware| available.contains(&h.backend());
        match self {
            Self::Software => None,
            Self::Only(h) => has(h).then_some(h),
            Self::Any => [Hardware::Nvenc, Hardware::Vaapi]
                .into_iter()
                .find(|&h| has(h)),
        }
    }
}

/// Before any thread starts: turn webrtc-sys's NVIDIA decoder off
/// (`LK_DISABLE_NVDEC`, read when LiveKit makes its first peer connection
/// factory). Its H.264 decoder re-feeds packets until a frame comes out and
/// reconfigures on every SPS of a new size; switching a simulcast camera's
/// layers that way crashed a receiving client with heap corruption
/// (`malloc(): invalid size`). `UNTETHERED_NVDEC=1` keeps it, for testing.
pub fn before_threads() {
    if std::env::var_os("LK_DISABLE_NVDEC").is_none()
        && std::env::var_os("UNTETHERED_NVDEC").is_none()
    {
        // SAFETY: no other thread exists yet to read the environment.
        unsafe { std::env::set_var("LK_DISABLE_NVDEC", "1") };
    }
}

/// The machine's encoders, once probed: the hardware one allowed, if any.
static PROBED: OnceLock<(Allow, Option<Hardware>)> = OnceLock::new();
static PROBING: AtomicBool = AtomicBool::new(false);

/// Probe the hardware encoders, once. libwebrtc opens a CUDA context and an
/// NVENC session, or a VA-API display, to tell: it can take a moment.
fn probe() -> (Allow, Option<Hardware>) {
    *PROBED.get_or_init(|| {
        let allow = Allow::from_env();
        let available: Vec<_> = VideoEncoderBackend::list_available().into_iter().collect();
        (allow, allow.pick(&available))
    })
}

/// A track's frames: their size and top rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

/// H.264 level 3.1's limits, in 16×16 macroblocks: a frame, and a second.
const LEVEL_3_1_FRAME: u32 = 3_600;
const LEVEL_3_1_RATE: u32 = 108_000;

impl Hardware {
    /// Whether this encoder takes such frames with this webrtc-sys: NVENC
    /// within H.264 level 3.1 only (720p at 30 fps; see the module notes).
    /// VA-API isn't limited that way (untested here: no VA-API driver).
    pub fn takes(self, frame: Frame) -> bool {
        match self {
            Self::Nvenc => {
                let blocks = frame.width.div_ceil(16) * frame.height.div_ceil(16);
                blocks <= LEVEL_3_1_FRAME && blocks * frame.fps <= LEVEL_3_1_RATE
            }
            Self::Vaapi => true,
        }
    }
}

/// Start probing in the background, if nobody has. Calls do it when they
/// start, so Go Live knows by the time it opens.
pub fn warm() {
    if PROBED.get().is_none() && !PROBING.swap(true, Ordering::Relaxed) {
        std::thread::Builder::new()
            .name("video-encoders".into())
            .spawn(|| {
                probe();
            })
            .ok();
    }
}

/// The hardware encoder in use, if the probe has finished and found one.
/// Unknown counts as none: Go Live warns rather than promise too much.
pub fn known() -> Option<Hardware> {
    PROBED.get().and_then(|(_, hw)| *hw)
}

/// How one track is encoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub codec: VideoCodec,
    pub backend: VideoEncoderBackend,
    /// The hardware encoder expected to run it.
    pub hardware: Option<Hardware>,
    /// The hardware encoder found that doesn't take these frames.
    pub too_big: Option<Hardware>,
}

/// The codec and encoder backend for a track of these frames: a camera's,
/// or a share's with Go Live's codec. Blocks on the probe if it hasn't
/// finished.
pub fn choose(input: VideoInput, codec: Codec, frame: Frame) -> Choice {
    let (allow, found) = probe();
    decide(input, codec, allow, found, frame)
}

/// [`choose`] with the probe's result given: the view's (`known()`).
pub fn plan(input: VideoInput, codec: Codec, found: Option<Hardware>, frame: Frame) -> Choice {
    decide(input, codec, Allow::Any, found, frame)
}

fn decide(
    input: VideoInput,
    codec: Codec,
    allow: Allow,
    found: Option<Hardware>,
    frame: Frame,
) -> Choice {
    // Naming the encoder (a measurement) tries it at any size.
    let takes = |h: &Hardware| allow == Allow::Only(*h) || h.takes(frame);
    let hardware = found.filter(takes);
    let too_big = found.filter(|h| !takes(h));
    let codec = match (input, codec) {
        (VideoInput::Camera, _) | (VideoInput::Window, Codec::Auto) => {
            if hardware.is_some() {
                Codec::H264
            } else {
                Codec::Vp8
            }
        }
        (VideoInput::Window, codec) => codec,
    };
    match codec {
        Codec::H264 => Choice {
            codec: VideoCodec::H264,
            backend: match hardware {
                // libwebrtc's own order starts with NVENC. Naming a backend
                // makes libwebrtc retry it when it fails to start, and an
                // NVENC that can't start never sends a frame then.
                Some(Hardware::Nvenc) => VideoEncoderBackend::Auto,
                // Only to pass over an NVENC beside it.
                Some(Hardware::Vaapi) if allow == Allow::Only(Hardware::Vaapi) => {
                    VideoEncoderBackend::Vaapi
                }
                Some(Hardware::Vaapi) => VideoEncoderBackend::Auto,
                // Never the GPU's, even if libwebrtc has one.
                None => VideoEncoderBackend::Software,
            },
            hardware,
            too_big,
        },
        Codec::Vp9 => software(VideoCodec::VP9, too_big),
        Codec::Vp8 | Codec::Auto => software(VideoCodec::VP8, too_big),
    }
}

fn software(codec: VideoCodec, too_big: Option<Hardware>) -> Choice {
    Choice {
        codec,
        backend: VideoEncoderBackend::Auto,
        hardware: None,
        too_big,
    }
}

/// A codec's name from its MIME type in the stats ("video/H264" → "H.264").
pub fn codec_name(mime: &str) -> String {
    let name = mime.rsplit('/').next().unwrap_or(mime);
    match name.to_ascii_uppercase().as_str() {
        "H264" => "H.264".into(),
        "H265" => "H.265".into(),
        upper => upper.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HD: Frame = Frame {
        width: 1280,
        height: 720,
        fps: 30,
    };

    #[test]
    fn hardware_means_h264_and_software_means_vp8() {
        let nvenc = Some(Hardware::Nvenc);
        for input in VideoInput::ALL {
            let hw = decide(input, Codec::Auto, Allow::Any, nvenc, HD);
            assert_eq!(
                (hw.codec, hw.backend, hw.hardware, hw.too_big),
                (VideoCodec::H264, VideoEncoderBackend::Auto, nvenc, None)
            );
            let sw = decide(input, Codec::Auto, Allow::Any, None, HD);
            assert_eq!((sw.codec, sw.hardware), (VideoCodec::VP8, None));
        }
        // A camera has no codec choice; a share does.
        let camera = decide(VideoInput::Camera, Codec::Vp9, Allow::Any, nvenc, HD);
        assert_eq!(camera.codec, VideoCodec::H264);
        let vp9 = decide(VideoInput::Window, Codec::Vp9, Allow::Any, nvenc, HD);
        assert_eq!((vp9.codec, vp9.hardware), (VideoCodec::VP9, None));
        let vp8 = decide(VideoInput::Window, Codec::Vp8, Allow::Any, nvenc, HD);
        assert_eq!((vp8.codec, vp8.hardware), (VideoCodec::VP8, None));
        // H.264 without hardware is OpenH264, never the GPU's.
        let open = decide(VideoInput::Window, Codec::H264, Allow::Software, None, HD);
        assert_eq!(
            (open.codec, open.backend, open.hardware),
            (VideoCodec::H264, VideoEncoderBackend::Software, None)
        );
    }

    #[test]
    fn nvenc_takes_level_3_1_only() {
        let nvenc = Some(Hardware::Nvenc);
        let frame = |width, height, fps| Frame { width, height, fps };
        // 720p at 30 fps is level 3.1's whole budget; a 720p share fits.
        assert!(Hardware::Nvenc.takes(HD));
        assert!(Hardware::Nvenc.takes(frame(1238, 720, 30)));
        assert!(Hardware::Nvenc.takes(frame(640, 360, 60)));
        assert!(!Hardware::Nvenc.takes(frame(1596, 928, 30)));
        assert!(!Hardware::Nvenc.takes(frame(1280, 720, 60)));
        assert!(Hardware::Vaapi.takes(frame(1920, 1080, 60)));
        // Too big for NVENC: Auto sends VP8, H.264 goes to OpenH264.
        let big = frame(1920, 1080, 30);
        let auto = decide(VideoInput::Window, Codec::Auto, Allow::Any, nvenc, big);
        assert_eq!(
            (auto.codec, auto.hardware, auto.too_big),
            (VideoCodec::VP8, None, nvenc)
        );
        let h264 = decide(VideoInput::Window, Codec::H264, Allow::Any, nvenc, big);
        assert_eq!(
            (h264.codec, h264.backend, h264.hardware),
            (VideoCodec::H264, VideoEncoderBackend::Software, None)
        );
        // UNTETHERED_VIDEO_ENCODER=nvenc tries it anyway.
        let only = Allow::Only(Hardware::Nvenc);
        let forced = decide(VideoInput::Window, Codec::Auto, only, nvenc, big);
        assert_eq!(
            (forced.codec, forced.backend, forced.hardware),
            (VideoCodec::H264, VideoEncoderBackend::Auto, nvenc)
        );
    }

    #[test]
    fn the_environment_limits_the_hardware() {
        let both = [
            VideoEncoderBackend::Auto,
            VideoEncoderBackend::Software,
            VideoEncoderBackend::Nvenc,
            VideoEncoderBackend::Vaapi,
            VideoEncoderBackend::Hardware,
        ];
        let nvidia_only = [VideoEncoderBackend::Software, VideoEncoderBackend::Nvenc];
        assert_eq!(Allow::parse(None).pick(&both), Some(Hardware::Nvenc));
        assert_eq!(
            Allow::parse(Some("auto")).pick(&both),
            Some(Hardware::Nvenc)
        );
        assert_eq!(Allow::parse(Some("software")).pick(&both), None);
        assert_eq!(
            Allow::parse(Some(" Vaapi ")).pick(&both),
            Some(Hardware::Vaapi)
        );
        // Asking for one that isn't there falls back to software.
        assert_eq!(Allow::parse(Some("vaapi")).pick(&nvidia_only), None);
        assert_eq!(Allow::Any.pick(&[VideoEncoderBackend::Software]), None);
        // Naming one of two hardware encoders names it to libwebrtc too.
        let vaapi = decide(
            VideoInput::Window,
            Codec::Auto,
            Allow::Only(Hardware::Vaapi),
            Some(Hardware::Vaapi),
            HD,
        );
        assert_eq!(vaapi.backend, VideoEncoderBackend::Vaapi);
    }

    #[test]
    fn codec_names_from_stats() {
        assert_eq!(codec_name("video/H264"), "H.264");
        assert_eq!(codec_name("video/VP8"), "VP8");
        assert_eq!(codec_name("video/vp9"), "VP9");
        assert_eq!(codec_name("AV1"), "AV1");
    }

    /// What this machine's libwebrtc offers: `cargo test probe_encoders --
    /// --ignored --nocapture`.
    #[test]
    #[ignore = "probes the GPU"]
    fn probe_encoders() {
        use livekit::webrtc::peer_connection_factory::PeerConnectionFactory;
        let backends: Vec<_> = VideoEncoderBackend::list_available().into_iter().collect();
        println!("backends: {backends:?}");
        let factory = PeerConnectionFactory::default();
        for b in backends {
            println!("{b:?}: {:?}", factory.video_encoder_codecs(b));
        }
        let receive = factory.get_rtp_receiver_capabilities(livekit::webrtc::MediaType::Video);
        let decoders: Vec<_> = receive
            .codecs
            .iter()
            .map(|c| {
                format!(
                    "{} {}",
                    c.mime_type,
                    c.sdp_fmtp_line.as_deref().unwrap_or("")
                )
            })
            .collect();
        println!("decoders: {decoders:#?}");
        println!("chosen: {:?}", probe());
    }
}
