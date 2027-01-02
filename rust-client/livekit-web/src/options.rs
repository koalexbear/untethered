//! How a track is published.
use crate::{js, prelude::TrackSource};
use wasm_bindgen::JsValue;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoCodec {
    VP8,
    H264,
    VP9,
    AV1,
    H265,
}
impl VideoCodec {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::VP8 => "vp8",
            Self::H264 => "h264",
            Self::VP9 => "vp9",
            Self::AV1 => "av1",
            Self::H265 => "h265",
        }
    }
}
/// The browser picks the encoder itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VideoEncoderBackend {
    #[default]
    Auto,
    Software,
    Nvenc,
    Vaapi,
}
impl VideoEncoderBackend {
    /// The browser doesn't say which it has.
    pub fn list_available() -> Vec<Self> {
        Vec::new()
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct VideoEncoding {
    pub max_bitrate: u64,
    pub max_framerate: f64,
}
#[derive(Clone, Debug)]
pub struct VideoPreset {
    pub width: u32,
    pub height: u32,
    pub encoding: VideoEncoding,
}
impl VideoPreset {
    pub const fn new(width: u32, height: u32, max_bitrate: u64, max_framerate: f64) -> Self {
        Self {
            width,
            height,
            encoding: VideoEncoding {
                max_bitrate,
                max_framerate,
            },
        }
    }
}

#[derive(Clone, Debug)]
pub struct TrackPublishOptions {
    pub source: TrackSource,
    pub simulcast: bool,
    pub simulcast_layers: Option<Vec<VideoPreset>>,
    pub video_encoding: Option<VideoEncoding>,
    pub video_codec: VideoCodec,
    pub video_encoder: VideoEncoderBackend,
}
impl Default for TrackPublishOptions {
    fn default() -> Self {
        Self {
            source: TrackSource::Unknown,
            simulcast: true,
            simulcast_layers: None,
            video_encoding: None,
            video_codec: VideoCodec::VP8,
            video_encoder: VideoEncoderBackend::Auto,
        }
    }
}
impl TrackPublishOptions {
    pub(crate) fn js(&self, name: &str) -> JsValue {
        let mut fields = vec![
            ("name", name.into()),
            ("source", self.source.as_str().into()),
            ("simulcast", self.simulcast.into()),
            ("videoCodec", self.video_codec.as_str().into()),
            // One codec only: a second one would need its own encoder.
            ("backupCodec", false.into()),
        ];
        if let Some(e) = &self.video_encoding {
            let encoding = encoding(e);
            let name = if self.source == TrackSource::Screenshare {
                "screenShareEncoding"
            } else {
                "videoEncoding"
            };
            fields.push((name, encoding));
        }
        if let Some(layers) = &self.simulcast_layers {
            let layers: js_sys::Array = layers
                .iter()
                .map(|l| {
                    JsValue::from(js::object(&[
                        ("width", l.width.into()),
                        ("height", l.height.into()),
                        ("maxBitrate", (l.encoding.max_bitrate as f64).into()),
                        ("maxFramerate", l.encoding.max_framerate.into()),
                    ]))
                })
                .collect();
            fields.push(("layers", layers.into()));
        }
        js::object(&fields).into()
    }
}
fn encoding(e: &VideoEncoding) -> JsValue {
    js::object(&[
        ("maxBitrate", (e.max_bitrate as f64).into()),
        ("maxFramerate", e.max_framerate.into()),
    ])
    .into()
}
