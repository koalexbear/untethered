//! Screens and windows: libwebrtc captures them with Windows Graphics
//! Capture, or desktop duplication and GDI on versions without it.
use super::*;
use ::windows::Win32::{
    System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
    UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage},
};
use livekit::webrtc::{
    desktop_capturer::{
        CaptureError, CaptureSource, DesktopCaptureSourceType, DesktopCapturer,
        DesktopCapturerOptions, DesktopFrame,
    },
    native::yuv_helper,
};
use std::{fmt, sync::mpsc as std_mpsc};

const GONE: &str = "That screen or window is gone. Choose another.";

/// A screen or window Go Live can share.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShareSource {
    /// "screen:0" or "window:<handle>", which [`capture`] opens.
    pub id: String,
    pub screen: bool,
    label: String,
}
impl fmt::Display for ShareSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}
impl ShareSource {
    fn id(screen: bool, id: u64) -> String {
        format!("{}:{id}", if screen { "screen" } else { "window" })
    }
    #[cfg(test)]
    pub fn for_test(id: &str, label: &str) -> Self {
        Self {
            id: id.into(),
            screen: id.starts_with("screen:"),
            label: label.into(),
        }
    }
}

/// libwebrtc's capturers want what Chromium gives them: a thread with COM
/// and a message queue.
struct Apartment;
impl Apartment {
    fn start() -> Option<Self> {
        // SAFETY: balanced by the drop, on the same thread.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .is_ok()
            .then_some(Self)
    }
    /// Deliver what's waiting in the queue.
    fn pump(&self) {
        let mut message = MSG::default();
        // SAFETY: plain calls with a message of our own.
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: `start` succeeded on this thread.
        unsafe { CoUninitialize() };
    }
}

fn capturer(screen: bool) -> Option<DesktopCapturer> {
    let mut options = DesktopCapturerOptions::new(if screen {
        DesktopCaptureSourceType::Screen
    } else {
        DesktopCaptureSourceType::Window
    });
    options.set_include_cursor(true);
    DesktopCapturer::new(options)
}

/// The screens, then the windows, front first. Ours are left out.
pub(crate) fn list_sources() -> Vec<ShareSource> {
    std::thread::spawn(|| {
        let Some(_apartment) = Apartment::start() else {
            return vec![];
        };
        let list = |screen| capturer(screen).map(|c| c.get_source_list());
        let screens = list(true).unwrap_or_default();
        let several = screens.len() > 1;
        let screens = screens.iter().enumerate().map(|(i, s)| ShareSource {
            id: ShareSource::id(true, s.id()),
            screen: true,
            label: if several {
                format!("Screen {}", i + 1)
            } else {
                "Entire screen".into()
            },
        });
        let windows = list(false).unwrap_or_default();
        let windows = windows.iter().filter_map(|s| {
            let title: String = s
                .title()
                .chars()
                .filter(|c| !c.is_control())
                .take(80)
                .collect();
            let label = title.trim().to_owned();
            (!label.is_empty()).then(|| ShareSource {
                id: ShareSource::id(false, s.id()),
                screen: false,
                label,
            })
        });
        screens.chain(windows).collect()
    })
    .join()
    .unwrap_or_default()
}

fn find(capturer: &DesktopCapturer, screen: bool, chosen: &str) -> Option<CaptureSource> {
    capturer
        .get_source_list()
        .into_iter()
        .find(|s| ShareSource::id(screen, s.id()) == chosen)
}

pub(super) fn capture(
    chosen: &str,
    quality: Quality,
    opened: &dyn Fn((u32, u32)) -> Out,
) -> std::result::Result<(), &'static str> {
    const FAILED: &str = "Could not capture that screen or window.";
    let apartment = Apartment::start().ok_or(FAILED)?;
    let screen = chosen.starts_with("screen:");
    let mut capturer = capturer(screen).ok_or(FAILED)?;
    let source = find(&capturer, screen, chosen).ok_or(GONE)?;
    // The capturer answers on this thread, inside `capture_frame`.
    let (answer, answers) = std_mpsc::channel();
    capturer.start_capture(Some(source), move |frame| {
        let _ = answer.send(frame.map(|f| i420(&f)));
    });
    let period = SECOND / quality.fps.max(1);
    let mut out: Option<Out> = None;
    let mut last: Option<(I420Buffer, std::time::Instant)> = None;
    let started = std::time::Instant::now();
    let mut next = started;
    loop {
        apartment.pump();
        capturer.capture_frame();
        match answers.try_recv() {
            // A minimized window has no picture of its own; its last stays.
            Ok(Ok(Some(mut picture))) => {
                let out = out.get_or_insert_with(|| {
                    opened(quality.fit(Some((picture.width() as i32, picture.height() as i32))))
                });
                let (w, h) = (picture.width() as i32, picture.height() as i32);
                last = Some((picture.scale(w, h), std::time::Instant::now()));
                out.picture(picture);
            }
            Ok(Err(CaptureError::Permanent)) => {
                return if out.is_some() { Ok(()) } else { Err(FAILED) };
            }
            // Nothing new: a still screen. Late joiners need a picture to
            // start from, so the last one goes out now and then.
            _ => {
                if let (Some(out), Some((picture, sent))) = (&out, &mut last)
                    && sent.elapsed() > Duration::from_millis(300)
                {
                    let (w, h) = (picture.width() as i32, picture.height() as i32);
                    out.picture(picture.scale(w, h));
                    *sent = std::time::Instant::now();
                }
            }
        }
        match &out {
            Some(out) if out.closed() => return Ok(()),
            None if started.elapsed() > SECOND * 8 => return Err(FAILED),
            _ => {}
        }
        // Keep the rate, but don't hurry to make up for a slow capture.
        next = (next + period).max(std::time::Instant::now());
        std::thread::sleep(next.saturating_duration_since(std::time::Instant::now()));
    }
}

/// A captured frame (BGRA in memory, libyuv's ARGB), or none for the
/// placeholder libwebrtc gives for a window it can't see.
fn i420(frame: &DesktopFrame) -> Option<I420Buffer> {
    let (w, h) = (frame.width(), frame.height());
    if w < 2 || h < 2 {
        return None;
    }
    let mut out = I420Buffer::new(w as u32, h as u32);
    let (sy, su, sv) = out.strides();
    let (y, u, v) = out.data_mut();
    yuv_helper::argb_to_i420(frame.data(), frame.stride(), y, sy, u, su, v, sv, w, h);
    Some(out)
}
