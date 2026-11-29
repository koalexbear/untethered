//! Playback on Linux (player.rs): GStreamer's playbin decodes the file and
//! plays its sound; an appsink hands each frame over as RGBA.
use super::{Event, Poster};
use gstreamer::{self as gst, prelude::*};
use gstreamer_app as gst_app;
use gstreamer_video::{self as gst_video, prelude::*};
use iced::widget::image::Handle;
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// GStreamer's playbin, playing.
pub struct Pipeline {
    playbin: gst::Element,
    stop: Arc<AtomicBool>,
}

/// Start GStreamer off the UI thread while the video downloads: the first
/// start loads (or rebuilds) its plugin registry, which can take seconds.
pub fn warm_up() {
    let _ = std::thread::Builder::new()
        .name("gstreamer-init".into())
        .spawn(|| {
            let _ = gst::init();
        });
}

impl Pipeline {
    pub fn open(path: &Path, tx: async_channel::Sender<Event>) -> Result<Self, String> {
        gst::init().map_err(|e| e.to_string())?;
        let uri = gst::glib::filename_to_uri(path, None).map_err(|e| e.to_string())?;
        let playbin = gst::ElementFactory::make("playbin")
            .property("uri", uri.as_str())
            .build()
            .map_err(|_| "GStreamer's playbin is missing (gst-plugins-base)".to_owned())?;
        let sink = gst_app::AppSink::builder()
            .caps(
                &gst_video::VideoCapsBuilder::new()
                    .format(gst_video::VideoFormat::Rgba)
                    .build(),
            )
            .max_buffers(2)
            .drop(true)
            .build();
        let frames = tx.clone();
        let paused = tx.clone();
        sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    if let Some(frame) = rgba(&sample) {
                        // A frame the window hasn't drawn yet is dropped.
                        let _ = frames.try_send(Event::Frame(frame));
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                // Paused (and after a seek while paused) shows this frame.
                .new_preroll(move |sink| {
                    let sample = sink.pull_preroll().map_err(|_| gst::FlowError::Eos)?;
                    if let Some(frame) = rgba(&sample) {
                        let _ = paused.try_send(Event::Frame(frame));
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );
        playbin.set_property("video-sink", &sink);
        let stop = Arc::new(AtomicBool::new(false));
        let bus = playbin.bus().ok_or("no GStreamer bus")?;
        let done = stop.clone();
        std::thread::Builder::new()
            .name("media-viewer-bus".into())
            .spawn(move || {
                while !done.load(Ordering::Relaxed) {
                    let Some(msg) = bus.timed_pop(gst::ClockTime::from_mseconds(200)) else {
                        continue;
                    };
                    let event = match msg.view() {
                        gst::MessageView::Eos(_) => Event::Ended,
                        gst::MessageView::Error(e) => Event::Failed(e.error().to_string()),
                        _ => continue,
                    };
                    if tx.send_blocking(event).is_err() {
                        return;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        playbin
            .set_state(gst::State::Playing)
            .map_err(|_| "This video can't be played here.".to_owned())?;
        Ok(Self { playbin, stop })
    }

    pub fn position(&self) -> Option<Duration> {
        self.playbin
            .query_position::<gst::ClockTime>()
            .map(|t| Duration::from_nanos(t.nseconds()))
    }

    pub fn duration(&self) -> Option<Duration> {
        self.playbin
            .query_duration::<gst::ClockTime>()
            .map(|t| Duration::from_nanos(t.nseconds()))
    }

    /// Whether it took.
    pub fn set_playing(&self, playing: bool) -> bool {
        let state = if playing {
            gst::State::Playing
        } else {
            gst::State::Paused
        };
        self.playbin.set_state(state).is_ok()
    }

    /// Whether it took.
    pub fn seek(&self, at: Duration) -> bool {
        let flags = gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE;
        self.playbin
            .seek_simple(flags, gst::ClockTime::from_nseconds(at.as_nanos() as u64))
            .is_ok()
    }

    pub fn set_muted(&self, muted: bool) {
        self.playbin.set_property("mute", muted);
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.playbin.set_state(gst::State::Null);
    }
}

/// A sample's picture as tightly packed RGBA.
fn rgba(sample: &gst::Sample) -> Option<Handle> {
    let info = gst_video::VideoInfo::from_caps(sample.caps()?).ok()?;
    let frame = gst_video::VideoFrameRef::from_buffer_ref_readable(sample.buffer()?, &info).ok()?;
    let (w, h) = (info.width(), info.height());
    let stride = usize::try_from(frame.plane_stride()[0]).ok()?;
    let data = frame.plane_data(0).ok()?;
    let row = w as usize * 4;
    let mut pixels = Vec::with_capacity(row * h as usize);
    for y in 0..h as usize {
        pixels.extend_from_slice(data.get(y * stride..y * stride + row)?);
    }
    Some(Handle::from_rgba(w, h, pixels))
}

/// Read a video's first frame and duration without playing it.
pub fn poster(path: &Path) -> Result<Poster, String> {
    gst::init().map_err(|e| e.to_string())?;
    let uri = gst::glib::filename_to_uri(path, None).map_err(|e| e.to_string())?;
    let sink = gst_app::AppSink::builder()
        .caps(
            &gst_video::VideoCapsBuilder::new()
                .format(gst_video::VideoFormat::Rgba)
                .build(),
        )
        .max_buffers(1)
        .build();
    let silent = gst::ElementFactory::make("fakesink")
        .build()
        .map_err(|e| e.to_string())?;
    let playbin = gst::ElementFactory::make("playbin")
        .property("uri", uri.as_str())
        .property("video-sink", &sink)
        .property("audio-sink", &silent)
        .build()
        .map_err(|_| "GStreamer's playbin is missing (gst-plugins-base)".to_owned())?;
    let stop = |e: String| {
        let _ = playbin.set_state(gst::State::Null);
        e
    };
    playbin
        .set_state(gst::State::Paused)
        .map_err(|_| stop("This video can't be read.".into()))?;
    let bus = playbin
        .bus()
        .ok_or_else(|| stop("no GStreamer bus".into()))?;
    let ready = bus.timed_pop_filtered(
        gst::ClockTime::from_seconds(10),
        &[gst::MessageType::AsyncDone, gst::MessageType::Error],
    );
    if !matches!(
        ready.as_ref().map(|m| m.view()),
        Some(gst::MessageView::AsyncDone(_))
    ) {
        return Err(stop("This video can't be read.".into()));
    }
    let sample = sink
        .pull_preroll()
        .map_err(|_| stop("This video has no picture.".into()))?;
    let duration = playbin
        .query_duration::<gst::ClockTime>()
        .map(|t| Duration::from_nanos(t.nseconds()));
    let frame = rgba(&sample).ok_or_else(|| stop("This video has no picture.".into()))?;
    let _ = playbin.set_state(gst::State::Null);
    match frame {
        Handle::Rgba {
            width,
            height,
            pixels,
            ..
        } => Ok(Poster {
            width,
            height,
            pixels: pixels.to_vec(),
            duration,
        }),
        _ => Err("This video has no picture.".into()),
    }
}
