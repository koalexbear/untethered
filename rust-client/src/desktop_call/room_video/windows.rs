//! Camera and screen pictures on Windows. Each source is read on a thread of
//! its own, since COM objects stay where they were made: screens and windows
//! through libwebrtc's desktop capturer (`windows/screen.rs`), cameras
//! through Media Foundation (`windows/camera.rs`). Pictures reach the call
//! at one size, chosen when the source opened, as they do on Linux.
use super::*;
use tokio::sync::{mpsc, oneshot};

mod camera;
mod screen;
pub(crate) use camera::list_cameras;
pub(crate) use screen::{ShareSource, list_sources};

/// What a source's thread reports.
enum Report {
    Picture(I420Buffer),
    /// The source is gone: its window closed, say.
    Ended,
    Failed(&'static str),
}

/// The thread's end: pictures go out at [`Self::size`], and one the call
/// has no room for is dropped.
struct Out {
    reports: mpsc::Sender<Report>,
    size: (u32, u32),
}
impl Out {
    /// Whether the call let go of the source.
    fn closed(&self) -> bool {
        self.reports.is_closed()
    }
    fn picture(&self, picture: I420Buffer) {
        let _ = self
            .reports
            .try_send(Report::Picture(place(picture, self.size)));
    }
}

/// An open source and its thread.
pub(super) struct Reader {
    /// The share's source, to open again at other settings.
    source: Option<String>,
    size: (u32, u32),
    first: Option<I420Buffer>,
    reports: mpsc::Receiver<Report>,
    finished: oneshot::Receiver<()>,
}
impl Reader {
    /// The screen or window `chosen` names, one of [`list_sources`]. Windows
    /// has no picker of its own to ask: Go Live lists them.
    pub(super) async fn screen(
        settings: ShareSettings,
        chosen: Option<String>,
    ) -> Result<(Self, Option<String>)> {
        let chosen = chosen.ok_or("Choose a screen or window to share.")?;
        let source = chosen.clone();
        let quality = settings.quality();
        let mut reader =
            Self::start(move |opened| screen::capture(&source, quality, opened)).await?;
        reader.source = Some(chosen.clone());
        Ok((reader, Some(chosen)))
    }
    /// The same screen or window at other settings (Stream settings).
    pub(super) async fn reopen(mut self, settings: ShareSettings) -> Result<Self> {
        self.stop().await;
        let (reader, _) = Self::screen(settings, self.source.take()).await?;
        Ok(reader)
    }
    pub(super) async fn camera(route: &CameraChoice, quality: Quality) -> Result<Self> {
        let target = route.target().map(str::to_owned);
        Self::start(move |opened| camera::capture(target.as_deref(), quality, opened)).await
    }
    /// Run `capture` on its own thread and wait for its first picture. It
    /// says how large its pictures are through `opened`, which gives it
    /// where to send them, and returns when the call lets go or it fails.
    async fn start(
        capture: impl FnOnce(&dyn Fn((u32, u32)) -> Out) -> std::result::Result<(), &'static str>
        + Send
        + 'static,
    ) -> Result<Self> {
        let (reports, mut received) = mpsc::channel(2);
        let (done, finished) = oneshot::channel();
        let (sized, size) = oneshot::channel();
        std::thread::Builder::new()
            .name("call-video".into())
            .spawn(move || {
                let sized = std::cell::Cell::new(Some(sized));
                let opened = |size| {
                    if let Some(sized) = sized.take() {
                        let _ = sized.send(size);
                    }
                    Out {
                        reports: reports.clone(),
                        size,
                    }
                };
                let report = match capture(&opened) {
                    Ok(()) => Report::Ended,
                    Err(why) => Report::Failed(why),
                };
                // The last word isn't lost to two waiting pictures; a call
                // that let go has closed the channel.
                let _ = reports.blocking_send(report);
                let _ = done.send(());
            })
            .map_err(|_| "Could not start video capture.")?;
        let first = match time::timeout(SECOND * 12, received.recv()).await {
            Ok(Some(Report::Picture(first))) => first,
            Ok(Some(Report::Failed(why))) => return Err(why),
            Ok(_) => return Err("Could not read video from the selected source."),
            Err(_) => return Err(TIMED_OUT),
        };
        Ok(Self {
            source: None,
            size: size.await.map_err(|_| "Video capture ended.")?,
            first: Some(first),
            reports: received,
            finished,
        })
    }
    /// The pictures' size.
    pub(super) fn size(&self) -> (u32, u32) {
        self.size
    }
    /// Let go of the source and wait until it's free to open again.
    pub(super) async fn stop(&mut self) {
        self.reports.close();
        let _ = time::timeout(SECOND * 2, &mut self.finished).await;
    }
    /// Nothing outlives the thread.
    pub(super) async fn close(&mut self) {}
    /// Hand every picture to `each`, from the one read on opening, until the
    /// source is gone or fails.
    pub(super) async fn frames(&mut self, mut each: impl FnMut(I420Buffer) + Send) -> Result<()> {
        if let Some(first) = self.first.take() {
            each(first);
        }
        loop {
            match time::timeout(SECOND * 12, self.reports.recv()).await {
                Ok(Some(Report::Picture(picture))) => each(picture),
                Ok(Some(Report::Failed(why))) => return Err(why),
                Ok(Some(Report::Ended) | None) => return Ok(()),
                Err(_) => return Err(TIMED_OUT),
            }
        }
    }
}

/// `picture` inside `size`, as large as fits, in the middle of black bars:
/// a window resized while it's shared, or a camera of another shape.
fn place(mut picture: I420Buffer, size: (u32, u32)) -> I420Buffer {
    let (w, h) = (picture.width(), picture.height());
    if (w, h) == size {
        return picture;
    }
    let scale = (f64::from(size.0) / f64::from(w)).min(f64::from(size.1) / f64::from(h));
    // Even sides and offsets, so the colour planes line up.
    let even =
        |v: u32, most: u32| (((f64::from(v) * scale).round() as u32).clamp(2, most) + 1) & !1;
    let (sw, sh) = (even(w, size.0), even(h, size.1));
    let scaled = if (sw, sh) == (w, h) {
        picture
    } else {
        picture.scale(sw as i32, sh as i32)
    };
    if (sw, sh) == size {
        return scaled;
    }
    let (left, top) = ((size.0 - sw) / 2 & !1, (size.1 - sh) / 2 & !1);
    let mut out = I420Buffer::new_black(size.0, size.1);
    let (from, to) = (scaled.strides(), out.strides());
    let ((fy, fu, fv), (ty, tu, tv)) = (scaled.data(), out.data_mut());
    for (from, to, strides, half) in [
        (fy, ty, (from.0, to.0), 1),
        (fu, tu, (from.1, to.1), 2),
        (fv, tv, (from.2, to.2), 2),
    ] {
        let width = (sw / half) as usize;
        for row in 0..sh / half {
            let source = (row * strides.0) as usize;
            let target = ((row + top / half) * strides.1 + left / half) as usize;
            to[target..target + width].copy_from_slice(&from[source..source + width]);
        }
    }
    out
}
