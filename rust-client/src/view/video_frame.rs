//! A video frame drawn from this window's own GPU memory. File playback
//! supplies a fresh RGBA handle each frame; iced uploads pictures of 2 MiB
//! or more on a worker and shows nothing until the upload ends. Call tiles
//! can have the same issue in a second window (calls plan C5), since
//! `App::upload_video` only uploads to the first. Keep drawing the newest
//! frame this window has while the next one uploads, one at a time, asking
//! again after a second without an answer. Where the frame is on this GPU
//! already (the main window, first opened), it shows at once.
//!
//! A Linux popout (view/popout.rs) reads its feed's newest frame itself at
//! each redraw, so its video needs no app update per frame and
//! no window's view is rebuilt for it.
#[cfg(all(calls, not(target_arch = "wasm32")))]
use crate::desktop_call::{Previews, VideoInput};
use iced::{
    ContentFit, Element, Event, Length, Rectangle, Rotation, Size,
    advanced::{
        Clipboard, Layout, Shell, Widget,
        image::{Allocation, Handle, Id},
        layout, mouse, renderer,
        widget::{Tree, tree},
    },
    border,
    time::{Duration, Instant},
    widget::image::FilterMethod,
    window,
};
use std::sync::{Arc, Mutex};

/// How long an upload may stay unanswered before the newest frame is asked
/// instead (the renderer drops requests while its window is hidden).
const PATIENCE: Duration = Duration::from_secs(1);
/// How often a popout looks for a new frame: a share's fastest rate (60
/// fps, Go Live), a camera's (30).
#[cfg(all(calls, not(target_arch = "wasm32")))]
const POLL_SHARE: Duration = Duration::from_millis(16);
#[cfg(all(calls, not(target_arch = "wasm32")))]
const POLL_CAMERA: Duration = Duration::from_millis(33);

enum Source {
    /// The frame the view picked, from a file or a call.
    Frame(Handle),
    /// The feed's newest frame at each redraw: a popout's. `user` is empty
    /// for your own.
    #[cfg(all(calls, not(target_arch = "wasm32")))]
    Live {
        previews: Previews,
        user: String,
        input: VideoInput,
    },
}

pub(super) struct VideoFrame {
    source: Source,
    player: Option<u64>,
    poster: Option<Handle>,
    radius: border::Radius,
}

/// A stage tile's frame, filling its space (as `ContentFit::Contain`).
#[cfg(calls)]
pub(super) fn frame(handle: Handle) -> VideoFrame {
    VideoFrame {
        source: Source::Frame(handle),
        player: None,
        poster: None,
        radius: border::Radius::default(),
    }
}

/// Inline and viewer playback retain their own last uploaded frame. Keep
/// the same bounds as the poster, which can still show during the first upload.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn playback(
    player: &crate::player::Player,
    handle: &Handle,
    poster: Option<&Handle>,
    size: (f32, f32),
    radius: f32,
) -> super::El<'static> {
    iced::widget::container(VideoFrame {
        source: Source::Frame(handle.clone()),
        player: Some(player.id()),
        poster: poster.cloned(),
        radius: radius.into(),
    })
    .width(size.0)
    .height(size.1)
    .into()
}

/// `user`'s feed from `input` (your own with an empty `user`), as it plays.
#[cfg(all(calls, not(target_arch = "wasm32")))]
pub(super) fn live(previews: Previews, user: String, input: VideoInput) -> VideoFrame {
    VideoFrame {
        source: Source::Live {
            previews,
            user,
            input,
        },
        player: None,
        poster: None,
        radius: border::Radius::default(),
    }
}

/// What this window has of the feed: shared with the upload's answer,
/// which the renderer gives from wherever it finishes.
#[derive(Default)]
struct Shown {
    /// The frame drawn, on this window's GPU.
    ready: Option<Allocation>,
    /// The frame being uploaded, and since when.
    asked: Option<(Id, Instant)>,
    /// A popout's redraws and new frames, for the call fixtures.
    #[cfg(all(debug_assertions, calls, not(target_arch = "wasm32")))]
    probe: Option<Probe>,
}

/// With `UNTETHERED_QA_VIDEO_STATS=1` (debug builds), a popout logs how
/// often it redraws and how many new frames it showed, every 4 s.
#[cfg(all(debug_assertions, calls, not(target_arch = "wasm32")))]
struct Probe {
    since: Instant,
    redraws: u32,
    asked: u32,
    shown: u32,
}
#[cfg(all(debug_assertions, calls, not(target_arch = "wasm32")))]
impl Probe {
    fn enabled() -> bool {
        std::env::var("UNTETHERED_QA_VIDEO_STATS").as_deref() == Ok("1")
    }
    fn redraw(probe: &mut Option<Self>, now: Instant) {
        if probe.is_none() && Self::enabled() {
            *probe = Some(Self {
                since: now,
                redraws: 0,
                asked: 0,
                shown: 0,
            });
        }
        let Some(p) = probe else { return };
        p.redraws += 1;
        let elapsed = now.duration_since(p.since);
        if elapsed >= Duration::from_secs(4) {
            let rate = |n: u32| f64::from(n) / elapsed.as_secs_f64();
            eprintln!(
                "RTC video popout redraws={:.1} asked={:.1} fps={:.1}",
                rate(p.redraws),
                rate(p.asked),
                rate(p.shown),
            );
            *probe = None;
        }
    }
}
struct State {
    player: Option<u64>,
    shown: Arc<Mutex<Shown>>,
}
impl State {
    fn new(player: Option<u64>) -> Self {
        Self {
            player,
            shown: Arc::default(),
        }
    }
}

impl VideoFrame {
    fn wanted(&self) -> Option<Handle> {
        match &self.source {
            Source::Frame(handle) => Some(handle.clone()),
            #[cfg(all(calls, not(target_arch = "wasm32")))]
            Source::Live {
                previews,
                user,
                input,
            } => previews.newest(user, *input).map(|(_, frame)| frame),
        }
    }
}

/// Whether `want` should be uploaded now: it isn't drawn yet, and no
/// upload is out (or the one out was given up on).
fn should_ask(shown: &Shown, want: Id, now: Instant) -> bool {
    shown.ready.as_ref().is_none_or(|a| a.handle().id() != want)
        && shown
            .asked
            .is_none_or(|(_, since)| now.duration_since(since) >= PATIENCE)
}

/// An upload of `id` answered.
fn answer(shown: &mut Shown, id: Id, result: Result<Allocation, iced::advanced::image::Error>) {
    // An answer to a request given up on is older than what's asked now.
    let current = shown.asked.is_some_and(|(asked, _)| asked == id);
    if current {
        shown.asked = None;
    }
    if let Ok(frame) = result
        && (current || shown.ready.is_none())
    {
        shown.ready = Some(frame);
        #[cfg(all(debug_assertions, calls, not(target_arch = "wasm32")))]
        if let Some(p) = &mut shown.probe {
            p.shown += 1;
        }
    }
}

impl<Message, Theme> Widget<Message, Theme, iced::Renderer> for VideoFrame {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::new(self.player))
    }

    fn diff(&self, tree: &mut Tree) {
        // The same layout slot can start a different file. Its first draw
        // and any late callback from the previous player must stay separate.
        if tree.state.downcast_ref::<State>().player != self.player {
            tree.state = tree::State::new(State::new(self.player));
        }
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _: &mut Tree,
        _: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.width(Length::Fill).height(Length::Fill).max())
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &iced::Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let Event::Window(window::Event::RedrawRequested(now)) = event else {
            return;
        };
        if !viewport.intersects(&layout.bounds()) {
            return;
        }
        let state = &tree.state.downcast_ref::<State>().shown;
        match &self.source {
            // Nothing tells a popout a frame came: it looks again soon.
            #[cfg(all(calls, not(target_arch = "wasm32")))]
            Source::Live { input, .. } => {
                let poll = match input {
                    VideoInput::Window => POLL_SHARE,
                    VideoInput::Camera => POLL_CAMERA,
                };
                shell.request_redraw_at(window::RedrawRequest::At(*now + poll));
                #[cfg(debug_assertions)]
                Probe::redraw(&mut state.lock().unwrap().probe, *now);
            }
            // An upload out (or about to be asked) answers in a later
            // frame: draw again until the newest frame shows.
            Source::Frame(handle) => {
                let shown = state.lock().unwrap();
                if shown.asked.is_some() || should_ask(&shown, handle.id(), *now) {
                    shell.request_redraw();
                }
            }
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        if !viewport.intersects(&layout.bounds()) {
            return;
        }
        let state = &tree.state.downcast_ref::<State>().shown;
        if let Some(want) = self.wanted() {
            let id = want.id();
            let now = Instant::now();
            let ask = {
                let mut shown = state.lock().unwrap();
                let ask = should_ask(&shown, id, now);
                if ask {
                    shown.asked = Some((id, now));
                    #[cfg(all(debug_assertions, calls, not(target_arch = "wasm32")))]
                    if let Some(p) = &mut shown.probe {
                        p.asked += 1;
                    }
                }
                ask
            };
            // Unlocked: a frame already on this GPU answers at once.
            if ask {
                let slot = state.clone();
                renderer.allocate_image(&want, move |result| {
                    answer(&mut slot.lock().unwrap(), id, result);
                });
            }
        }
        // Unlocked too: measuring the frame hands the renderer's finished
        // uploads to their callbacks, this one's among them.
        let ready = state.lock().unwrap().ready.clone();
        if let Some(handle) = ready
            .as_ref()
            .map(Allocation::handle)
            .or(self.poster.as_ref())
        {
            iced::widget::image::draw(
                renderer,
                layout,
                handle,
                None,
                self.radius,
                ContentFit::Contain,
                FilterMethod::Linear,
                Rotation::default(),
                1.,
                1.,
            );
        }
    }
}

impl<'a, Message: 'a> From<VideoFrame> for Element<'a, Message> {
    fn from(frame: VideoFrame) -> Self {
        Element::new(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgba(n: u8) -> Handle {
        Handle::from_rgba(1, 1, vec![n, n, n, 255])
    }

    fn allocation(handle: &Handle) -> Allocation {
        #[allow(unsafe_code)]
        // A test stands in for the renderer, which allocates.
        unsafe {
            iced::advanced::image::allocate(handle, Size::new(1, 1))
        }
    }

    #[test]
    fn one_upload_at_a_time_and_late_answers_dont_go_back() {
        let (a, b, c) = (rgba(1), rgba(2), rgba(3));
        let start = Instant::now();
        let mut shown = Shown::default();
        assert!(should_ask(&shown, a.id(), start));
        shown.asked = Some((a.id(), start));
        // Newer frames wait for the upload that's out.
        assert!(!should_ask(&shown, b.id(), start));
        answer(&mut shown, a.id(), Ok(allocation(&a)));
        assert_eq!(shown.ready.as_ref().map(|r| r.handle().id()), Some(a.id()));
        assert!(!should_ask(&shown, a.id(), start));
        assert!(should_ask(&shown, b.id(), start));
        // Given up on after a second: the newest is asked instead, and the
        // old answer, arriving late, doesn't replace a newer frame.
        shown.asked = Some((b.id(), start));
        let later = start + PATIENCE;
        assert!(should_ask(&shown, c.id(), later));
        shown.asked = Some((c.id(), later));
        answer(&mut shown, c.id(), Ok(allocation(&c)));
        answer(&mut shown, b.id(), Ok(allocation(&b)));
        assert_eq!(shown.ready.as_ref().map(|r| r.handle().id()), Some(c.id()));
        assert!(shown.asked.is_none());
    }

    #[test]
    fn a_reused_player_slot_never_displays_the_previous_files_upload() {
        let frame = rgba(1);
        let old = State::new(Some(1));
        old.shown.lock().unwrap().asked = Some((frame.id(), Instant::now()));
        let pending = Arc::clone(&old.shown);
        let mut tree = Tree {
            tag: tree::Tag::of::<State>(),
            state: tree::State::new(old),
            children: Vec::new(),
        };
        let replacement = VideoFrame {
            source: Source::Frame(rgba(2)),
            player: Some(2),
            radius: border::Radius::default(),
            poster: None,
        };
        <VideoFrame as Widget<(), iced::Theme, iced::Renderer>>::diff(&replacement, &mut tree);
        answer(
            &mut pending.lock().unwrap(),
            frame.id(),
            Ok(allocation(&frame)),
        );
        let current = tree.state.downcast_ref::<State>();
        assert_eq!(current.player, Some(2));
        assert!(current.shown.lock().unwrap().ready.is_none());
    }
}
