//! Camera and screen pictures on Linux: the desktop portals choose and allow
//! the source, and a GStreamer child reads its PipeWire stream.
use super::*;
use ashpd::desktop::{
    PersistMode, Session as PortalSession,
    camera::Camera,
    screencast::{CursorMode, Screencast, SourceType},
};
use ashpd::{zbus, zvariant};
use std::{os::fd::OwnedFd, process::Stdio};
use tokio::{
    io::AsyncReadExt,
    process::{Child, ChildStdout, Command},
};

type Session = PortalSession<'static, Screencast<'static>>;
struct Lease(Option<Session>);
impl Lease {
    async fn close(&mut self) {
        if let Some(session) = &self.0 {
            let _ = session.close().await;
            self.0 = None;
        }
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(session) = self.0.take() {
            tokio::spawn(async move {
                let _ = session.close().await;
            });
        }
    }
}

// Camera.AccessCamera has a Request but no Session. Keep its handle so cancelling
// from the call bar (or leaving voice) also dismisses the desktop prompt.
struct PermissionPrompt(Option<zbus::Proxy<'static>>);
impl Drop for PermissionPrompt {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            tokio::spawn(async move {
                let _: zbus::Result<()> = p.call("Close", &()).await;
            });
        }
    }
}
async fn authorize_camera(portal: &Camera<'_>) -> Result<()> {
    let conn = portal.connection();
    let sender = conn
        .unique_name()
        .ok_or("Camera portal disconnected.")?
        .as_str()
        .trim_start_matches(':')
        .replace('.', "_");
    let token = format!("untethered_{}", Uuid::new_v4().simple());
    let path = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
    let proxy = zbus::Proxy::new_owned(
        conn.clone(),
        "org.freedesktop.portal.Desktop",
        path.clone(),
        "org.freedesktop.portal.Request",
    )
    .await
    .map_err(|_| "Camera permission request unavailable.")?;
    let mut response = proxy
        .receive_signal("Response")
        .await
        .map_err(|_| "Cannot receive camera permission.")?;
    let mut prompt = PermissionPrompt(Some(proxy));
    let options =
        std::collections::HashMap::from([("handle_token", zvariant::Value::from(token.as_str()))]);
    let handle: zvariant::OwnedObjectPath = portal
        .call("AccessCamera", &(options,))
        .await
        .map_err(|_| "Camera permission request failed.")?;
    if handle.as_str() != path {
        return Err("Unexpected camera permission handle.");
    }
    let msg = response
        .next()
        .await
        .ok_or("Camera permission request closed.")?;
    let (code, _): (u32, std::collections::HashMap<String, zvariant::OwnedValue>) = msg
        .body()
        .deserialize()
        .map_err(|_| "Invalid camera permission response.")?;
    prompt.0 = None;
    if code != 0 {
        return Err("Camera access cancelled or denied.");
    }
    Ok(())
}
/// One I420 frame as GStreamer writes it to `fdsink`. Its default video
/// layout pads every row to 4 bytes, so a width that isn't a multiple of 8
/// has wider luma or chroma rows than pixels. Read as packed planes, such a
/// frame shears and runs into the next one: colour errors and tearing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Layout {
    width: u32,
    height: u32,
    stride_y: u32,
    stride_uv: u32,
}
impl Layout {
    /// Sides are even, as `Quality::fit` and the camera size make them.
    fn i420(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            stride_y: width.next_multiple_of(4),
            stride_uv: (width / 2).next_multiple_of(4),
        }
    }
    fn luma(self) -> usize {
        (self.stride_y * self.height) as usize
    }
    fn chroma(self) -> usize {
        (self.stride_uv * self.height / 2) as usize
    }
    fn size(self) -> usize {
        self.luma() + 2 * self.chroma()
    }
    /// A WebRTC buffer with GStreamer's strides, so each plane copies whole.
    fn buffer(self, frame: &[u8]) -> I420Buffer {
        let (luma, chroma) = (self.luma(), self.chroma());
        let mut buf = I420Buffer::with_strides(
            self.width,
            self.height,
            self.stride_y,
            self.stride_uv,
            self.stride_uv,
        );
        let (y, u, v) = buf.data_mut();
        y.copy_from_slice(&frame[..luma]);
        u.copy_from_slice(&frame[luma..luma + chroma]);
        v.copy_from_slice(&frame[luma + chroma..]);
        buf
    }
}
/// A screen or window share's portal session: the PipeWire node it gave and
/// the source's size. Stream settings read the same node again at another
/// size or rate, without asking the desktop.
struct Screen {
    lease: Lease,
    node: u32,
    size: Option<(i32, i32)>,
}
#[derive(Clone, Copy)]
enum ReaderTarget {
    Screen(u32),
    Camera,
    NativeCamera,
}
/// An open source and the child reading it.
pub(super) struct Reader {
    screen: Option<Screen>,
    child: Child,
    pipe: ChildStdout,
    /// Even I420 frame size chosen when the source opened. A source that
    /// later resizes is letterboxed into it by `videoscale add-borders`.
    layout: Layout,
    pixels: Vec<u8>,
}
impl Reader {
    /// A screen or window from the desktop's picker, or the one `restore`
    /// names, and the portal's token for sharing it again.
    pub(super) async fn screen(
        settings: ShareSettings,
        restore: Option<String>,
    ) -> Result<(Self, Option<String>)> {
        let (fd, node, lease, size, restore) = Self::portal(restore).await?;
        let quality = settings.quality();
        let mut reader = Self::spawn(
            fd,
            ReaderTarget::Screen(node),
            &CameraChoice::Default,
            quality,
            quality.fit(size),
        )?
        .first_frame()
        .await?;
        reader.screen = Some(Screen { lease, node, size });
        Ok((reader, restore))
    }
    /// The same screen or window at other settings (Stream settings): a new
    /// reader on the portal session that's open, so the desktop doesn't ask
    /// again and its PipeWire node stays.
    pub(super) async fn reopen(mut self, settings: ShareSettings) -> Result<Self> {
        self.stop().await;
        let screen = self.screen.take().ok_or("Screen sharing ended.")?;
        let session = screen.lease.0.as_ref().ok_or("Screen sharing ended.")?;
        let proxy = Screencast::new()
            .await
            .map_err(|_| "Screen capture portal unavailable.")?;
        // A window may have changed size since it was chosen.
        let mut size = screen.size;
        if let Ok(fd) = proxy.open_pipe_wire_remote(session).await
            && let Some(now) = probe_size(fd, screen.node).await
        {
            size = Some(now);
        }
        let fd = proxy
            .open_pipe_wire_remote(session)
            .await
            .map_err(|_| "Could not open the selected PipeWire stream.")?;
        let quality = settings.quality();
        let mut reader = Self::spawn(
            fd,
            ReaderTarget::Screen(screen.node),
            &CameraChoice::Default,
            quality,
            quality.fit(size),
        )?
        .first_frame()
        .await?;
        reader.screen = Some(Screen { size, ..screen });
        Ok(reader)
    }
    async fn portal(
        restore: Option<String>,
    ) -> Result<(OwnedFd, u32, Lease, Option<(i32, i32)>, Option<String>)> {
        crate::app_id::portal_ready().await;
        let proxy = Screencast::new()
            .await
            .map_err(|_| "Screen capture portal unavailable.")?;
        let wanted = SourceType::Window | SourceType::Monitor;
        let types = match proxy.available_source_types().await {
            Ok(offered) if offered.intersects(wanted) => offered & wanted,
            _ => wanted,
        };
        let cursor = match proxy.available_cursor_modes().await {
            Ok(modes) if modes.contains(CursorMode::Embedded) => CursorMode::Embedded,
            _ => CursorMode::Hidden,
        };
        let lease = Lease(Some(
            proxy
                .create_session()
                .await
                .map_err(|_| "Could not open the screen picker.")?,
        ));
        let session = lease.0.as_ref().unwrap();
        // Ask to keep the choice, so Go Live can offer "Share last
        // selection": with a valid token the desktop shares that source
        // again without its picker; with a stale one it shows the picker.
        proxy
            .select_sources(
                session,
                cursor,
                types,
                false,
                restore.as_deref(),
                PersistMode::ExplicitlyRevoked,
            )
            .await
            .and_then(|r| r.response())
            .map_err(|_| "The desktop could not select a screen or window.")?;
        let selection = proxy
            .start(session, None)
            .await
            .and_then(|r| r.response())
            .map_err(|_| "Screen sharing was cancelled or denied.")?;
        let [stream] = selection.streams() else {
            return Err("Select exactly one screen or window.");
        };
        if stream.source_type().is_some_and(|t| !wanted.contains(t)) {
            return Err("The selection was not a screen or window.");
        }
        let node = stream.pipe_wire_node_id();
        let mut size = stream.size();
        if size.is_none()
            && let Ok(fd) = proxy.open_pipe_wire_remote(session).await
        {
            size = probe_size(fd, node).await;
        }
        #[cfg(debug_assertions)]
        if trace_video_enabled() {
            eprintln!(
                "RTC video portal source={:?} size={:?} measured={size:?}",
                stream.source_type(),
                stream.size(),
            );
        }
        let fd = proxy
            .open_pipe_wire_remote(session)
            .await
            .map_err(|_| "Could not open the selected PipeWire stream.")?;
        let restore = selection.restore_token().map(str::to_owned);
        Ok((fd, node, lease, size, restore))
    }
    pub(super) async fn camera(route: &CameraChoice, quality: Quality) -> Result<Self> {
        let portal = authorized_camera().await?;
        let open = async |target| {
            let fd = open_camera_fd(&portal).await?;
            Self::spawn(fd, target, route, quality, (quality.width, quality.height))
        };
        // Prefer a mode close to the output on adjustable cameras. If the
        // device refuses it, retry on a fresh connection to the same grant.
        let preferred = open(ReaderTarget::Camera).await?;
        match preferred.first_frame().await {
            Ok(reader) => Ok(reader),
            Err(_) => open(ReaderTarget::NativeCamera).await?.first_frame().await,
        }
    }
    fn spawn(
        fd: OwnedFd,
        target: ReaderTarget,
        route: &CameraChoice,
        quality: Quality,
        (width, height): (u32, u32),
    ) -> Result<Self> {
        // Stdio maps the already-authorized FD to descriptor 0 in the child;
        // no inheritance of arbitrary FDs, temporary recording or shell needed.
        let mut pipeline = Command::new("gst-launch-1.0");
        pipeline.args(["-q", "pipewiresrc", "fd=0", "do-timestamp=true"]);
        if let ReaderTarget::Screen(node) = target {
            // A window resize renegotiates the PipeWire buffers and can reset
            // its stream clock. Pace against GStreamer's monotonic system
            // clock so new frames don't wait for the old clock time.
            pipeline
                .arg(format!("path={node}"))
                .args(["provide-clock=false", "keepalive-time=300"]);
            // Fix the pixel aspect, not the source dimensions: videoscale's
            // input range can otherwise fixate to 1/INT_MAX after a resize.
            pipeline.args(["!", "video/x-raw,pixel-aspect-ratio=1/1"]);
        } else if let CameraChoice::Source { target, .. } = route {
            pipeline.args([format!("target-object={target}"),"stream-properties=props,media.role=Camera,node.dont-fallback=true,node.dont-reconnect=true,node.name=untethered-camera-capture".into()]);
        } else {
            // Autoconnect on the camera-only portal remote; the media session
            // manager chooses the camera. Never fall back to a host device.
            pipeline.arg(
                "stream-properties=props,media.role=Camera,node.name=untethered-camera-capture",
            );
        }
        let fps = quality.fps.max(1);
        if matches!(target, ReaderTarget::NativeCamera) {
            // Let the camera choose a raw mode before negotiating the size
            // downstream. Otherwise pipewiresrc can ask a fixed-size V4L2
            // source for the preview/call size and fail before videoscale.
            pipeline.args(["!", "video/x-raw", "!", "typefind"]);
        }
        let mut child = pipeline
            .args([
                "!",
                "queue",
                "max-size-buffers=2",
                "leaky=downstream",
                "!",
                // PipeWire screen streams are variable-rate (0/1), and
                // videorate only enforces max-rate against a fixed output
                // rate. Prefer exactly fps; a slower fixed-rate camera falls
                // through to the range (drop-only cannot raise its rate).
                "videorate",
                "drop-only=true",
                &format!("max-rate={fps}"),
                "!",
                &format!("video/x-raw,framerate={fps}/1;video/x-raw,framerate=[1/1,{fps}/1]"),
                "!",
                "videoconvert",
                "n-threads=2",
                "!",
                "videoscale",
                "add-borders=true",
                "n-threads=2",
                "!",
                &format!(
                    "video/x-raw,format=I420,width={width},height={height},pixel-aspect-ratio=1/1"
                ),
                "!",
                "fdsink",
                "fd=1",
                "sync=false",
            ])
            .stdin(Stdio::from(fd))
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| "Install GStreamer and its PipeWire plugin to capture video.")?;
        let pipe = child.stdout.take().unwrap();
        let layout = Layout::i420(width, height);
        Ok(Self {
            screen: None,
            child,
            pipe,
            layout,
            pixels: vec![0; layout.size()],
        })
    }
    async fn first_frame(mut self) -> Result<Self> {
        let error = match time::timeout(SECOND * 12, self.pipe.read_exact(&mut self.pixels)).await {
            Ok(Ok(_)) => return Ok(self),
            Ok(Err(_)) => "Could not read video from the selected source.",
            Err(_) => "Video capture timed out.",
        };
        // Release the device before another reader tries a different mode.
        let _ = self.child.kill().await;
        Err(error)
    }
    /// The pictures' size.
    pub(super) fn size(&self) -> (u32, u32) {
        (self.layout.width, self.layout.height)
    }
    /// Stop reading; a share's portal session stays, to be read again.
    pub(super) async fn stop(&mut self) {
        let _ = self.child.kill().await;
    }
    /// End a share's portal session.
    pub(super) async fn close(&mut self) {
        if let Some(screen) = &mut self.screen {
            screen.lease.close().await;
        }
    }
    /// Hand every picture to `each`, from the one read on opening, until the
    /// desktop ends the share or the source stops.
    pub(super) async fn frames(&mut self, mut each: impl FnMut(I420Buffer) + Send) -> Result<()> {
        let lease = self.screen.as_ref().map(|s| &s.lease);
        let closed = async {
            if let Some(lease) = lease
                && let Some(session) = &lease.0
            {
                if let Ok(closed) = session.receive_closed().await {
                    tokio::pin!(closed);
                    closed.next().await;
                }
            } else {
                std::future::pending::<()>().await
            }
        };
        tokio::pin!(closed);
        loop {
            each(self.layout.buffer(&self.pixels));
            tokio::select! {
                _=&mut closed=>return Ok(()),
                f=time::timeout(SECOND*12,self.pipe.read_exact(&mut self.pixels))=>{f.map_err(|_|TIMED_OUT)?.map_err(|_|"Video capture ended.")?;}
            }
        }
    }
}
/// KDE's portal reports no size for window streams. Read the negotiated
/// buffer size from one frame on a separate PipeWire connection instead.
async fn probe_size(fd: OwnedFd, node: u32) -> Option<(i32, i32)> {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let mut child = Command::new("gst-launch-1.0")
        .args(["-v", "pipewiresrc", "fd=0"])
        .arg(format!("path={node}"))
        .args(["num-buffers=1", "!", "video/x-raw", "!", "fakesink"])
        .stdin(Stdio::from(fd))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let mut lines = BufReader::new(child.stdout.take()?).lines();
    let size = time::timeout(SECOND * 5, async {
        while let Ok(Some(line)) = lines.next_line().await {
            if let Some(size) = negotiated_size(&line) {
                return Some(size);
            }
        }
        None
    })
    .await
    .ok()
    .flatten();
    let _ = child.kill().await;
    size
}
/// `width=(int)W, height=(int)H` from a `gst-launch-1.0 -v` source caps line.
fn negotiated_size(line: &str) -> Option<(i32, i32)> {
    if !line.contains("GstPipeWireSrc") || !line.contains("caps = video/x-raw") {
        return None;
    }
    let field = |name: &str| -> Option<i32> {
        let rest = &line[line.find(&format!("{name}=(int)"))? + name.len() + 6..];
        rest[..rest.find(|c: char| !c.is_ascii_digit())?]
            .parse()
            .ok()
    };
    Some((field("width")?, field("height")?))
}
pub(in crate::desktop_call) async fn camera_remote() -> Result<OwnedFd> {
    open_camera_fd(&authorized_camera().await?).await
}
async fn authorized_camera() -> Result<Camera<'static>> {
    crate::app_id::portal_ready().await;
    let portal = Camera::new()
        .await
        .map_err(|_| "Camera portal unavailable.")?;
    if !portal
        .is_present()
        .await
        .map_err(|_| "Could not check for a camera.")?
    {
        return Err("No camera available.");
    }
    authorize_camera(&portal).await?;
    Ok(portal)
}
async fn open_camera_fd(portal: &Camera<'_>) -> Result<OwnedFd> {
    portal
        .open_pipe_wire_remote()
        .await
        .map_err(|_| "Could not open the camera connection.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_gstreamer_padded_i420_rows() {
        // Bytes per 900-row frame that `videoconvert ! videoscale !
        // video/x-raw,format=I420,width=W ! fdsink` wrote on GStreamer 1.28.
        for (width, written) in [(1600, 2_160_000), (1604, 2_167_200), (1598, 2_160_000)] {
            assert_eq!(Layout::i420(width, 900).size(), written, "{width}");
        }
        let odd = Layout::i420(1598, 900);
        assert_eq!((odd.stride_y, odd.stride_uv), (1600, 800));
        // Each plane lands whole, padding included, in a buffer with the same strides.
        let frame: Vec<u8> = (0..odd.size()).map(|i| (i % 251) as u8).collect();
        let buf = odd.buffer(&frame);
        assert_eq!(buf.strides(), (1600, 800, 800));
        let (y, u, v) = buf.data();
        assert_eq!([y, u, v].concat(), frame);
    }

    #[test]
    fn reads_the_negotiated_window_size() {
        let line = "/GstPipeline:pipeline0/GstPipeWireSrc:pipewiresrc0.GstPad:src: caps = video/x-raw, format=(string)BGRx, width=(int)1600, height=(int)930, framerate=(fraction)0/1";
        assert_eq!(negotiated_size(line), Some((1600, 930)));
        let filter = "/GstPipeline:pipeline0/GstCapsFilter:capsfilter0.GstPad:src: caps = video/x-raw, width=(int)8, height=(int)8";
        assert_eq!(negotiated_size(filter), None);
        assert_eq!(
            negotiated_size("GstPipeWireSrc caps = video/x-raw, width=(int)1600"),
            None
        );
    }
}
