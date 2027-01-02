//! Popped-out streams (calls plan C5): a screen share or camera from the
//! call's stage in a window of its own, resizable and titled with whose it is
//! and what it shows, as Discord's Pop Out. The stage shows "Popped out" in
//! its place (view/call_stage.rs); the window has its own hover controls
//! (view/popout.rs): the person's volume, Full Screen and Return to stage.
//!
//! Yapwing already runs as an iced daemon for the tray, so a popout is one
//! more window: the daemon's view and title ask which window they're for
//! (main.rs). The window reads the feed's newest frame itself at each redraw
//! and uploads it to its own GPU memory (view/video_frame.rs): the frames the
//! stage tile would show, decoded once, with no app update per frame. While
//! it's popped out the call keeps the feed on screen at its large layer
//! (`Previews::pop_out`), whatever the main window shows: another channel,
//! another server, or nothing, closed to the tray.
//!
//! Closing the window, or Return to stage, puts the tile back. The window
//! closes by itself when its stream ends: the call ending or leaving it, the
//! share or camera stopping, or Stop watching. A popout follows the person
//! and the kind of stream, not one track, so a share that starts over on a
//! new track (Stream settings) keeps its window.
// A browser tab has only its own window: nothing opens one there.
#![cfg_attr(target_arch = "wasm32", allow(dead_code))]
use crate::desktop_call::{ActiveCall, VideoInput};
use crate::stage::{Restore, measure, restore};
use crate::{App, Msg};
use iced::{Size, Subscription, Task, window};

/// One popped-out stream and its window.
pub struct Popout {
    pub window: window::Id,
    /// The call it's from.
    pub call: uuid::Uuid,
    /// Whose stream: a Matrix user ID, yours for your own.
    pub user: String,
    pub source: VideoInput,
    /// Its window in full screen, as the stage's (stage.rs).
    pub fullscreen: Option<Fullscreen>,
}

/// A popout's full screen: asked for while its geometry is read, then on.
#[derive(Clone, Copy, Debug)]
pub enum Fullscreen {
    Entering,
    On(Restore),
}

#[derive(Clone, Debug)]
pub enum PopoutMsg {
    /// Pop out `user`'s stream from `source` in call `id`, or raise the
    /// window it's in.
    Open(uuid::Uuid, String, VideoInput),
    /// Return to stage, from the window or the stage's placeholder, or the
    /// window's close button.
    Close(window::Id),
    /// The window closed (the desktop closed it, say).
    Closed(window::Id),
    Fullscreen(window::Id, bool),
    /// The window's geometry before full screen.
    Measured(window::Id, Restore),
}

impl Popout {
    /// Whether this is `user`'s stream from `source` in `call`.
    pub fn shows(&self, call: uuid::Uuid, user: &str, source: VideoInput) -> bool {
        self.call == call && self.user == user && self.source == source
    }
    pub fn in_fullscreen(&self) -> bool {
        self.fullscreen.is_some()
    }
}

/// A new popout window: wide for a share, smaller for a camera, never so
/// small its controls don't fit.
fn settings(source: VideoInput) -> window::Settings {
    window::Settings {
        size: match source {
            VideoInput::Window => Size::new(960., 540.),
            VideoInput::Camera => Size::new(640., 360.),
        },
        min_size: Some(Size::new(360., 200.)),
        exit_on_close_request: false,
        #[cfg(target_os = "linux")]
        platform_specific: window::settings::PlatformSpecific {
            application_id: crate::app_id::APP_ID.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// The user a feed of `user`'s is filed under: yours under none.
pub fn feed_user<'u>(user: &'u str, me: &str) -> &'u str {
    if user == me { "" } else { user }
}

impl App {
    pub fn popout(&mut self, msg: PopoutMsg) -> Task<Msg> {
        match msg {
            PopoutMsg::Open(id, user, source) => self.pop_out(id, user, source),
            PopoutMsg::Close(window) => {
                if self.forget_popout(window) {
                    window::close(window)
                } else {
                    Task::none()
                }
            }
            PopoutMsg::Closed(window) => {
                self.forget_popout(window);
                Task::none()
            }
            PopoutMsg::Fullscreen(window, true) => {
                let Some(p) = self.popout_mut(window) else {
                    return Task::none();
                };
                if p.fullscreen.is_some() {
                    return Task::none();
                }
                p.fullscreen = Some(Fullscreen::Entering);
                measure(window).map(move |r| Msg::Popout(PopoutMsg::Measured(window, r)))
            }
            PopoutMsg::Fullscreen(window, false) => self.popout_windowed(window),
            PopoutMsg::Measured(window, r) => {
                let Some(p) = self.popout_mut(window) else {
                    return Task::none();
                };
                // Left again before the geometry came back.
                if !matches!(p.fullscreen, Some(Fullscreen::Entering)) {
                    return Task::none();
                }
                p.fullscreen = Some(Fullscreen::On(r));
                window::set_mode(window, window::Mode::Fullscreen)
            }
        }
    }

    fn pop_out(&mut self, id: uuid::Uuid, user: String, source: VideoInput) -> Task<Msg> {
        if let Some(p) = self
            .stage
            .popouts
            .iter()
            .find(|p| p.shows(id, &user, source))
        {
            return window::gain_focus(p.window);
        }
        let Some(call) = self.call_by_id(id) else {
            return Task::none();
        };
        // Only a stream that's playing pops out (not Watch Stream's offer).
        if call
            .previews
            .newest(feed_user(&user, &self.matrix_id), source)
            .is_none()
        {
            return Task::none();
        }
        let (window, opened) = window::open(settings(source));
        self.stage.popouts.push(Popout {
            window,
            call: id,
            user,
            source,
            fullscreen: None,
        });
        // The stage leaves full screen: the tile it showed is in the window.
        let leave = self.leave_fullscreen();
        Task::batch([opened.discard(), leave])
    }

    /// Leave a popout's full screen: its window as it was before.
    fn popout_windowed(&mut self, window: window::Id) -> Task<Msg> {
        match self.popout_mut(window).and_then(|p| p.fullscreen.take()) {
            Some(Fullscreen::On(r)) => restore(r),
            _ => Task::none(),
        }
    }

    /// Forget a popout; false if it wasn't one.
    fn forget_popout(&mut self, window: window::Id) -> bool {
        let before = self.stage.popouts.len();
        self.stage.popouts.retain(|p| p.window != window);
        self.stage.popouts.len() != before
    }

    fn popout_mut(&mut self, window: window::Id) -> Option<&mut Popout> {
        self.stage.popouts.iter_mut().find(|p| p.window == window)
    }

    /// The popout in `window`, if that's one.
    pub fn popout_in(&self, window: window::Id) -> Option<&Popout> {
        self.stage.popouts.iter().find(|p| p.window == window)
    }

    /// The call `id`, while it's on.
    fn call_by_id(&self, id: uuid::Uuid) -> Option<&ActiveCall> {
        self.call
            .as_ref()
            .filter(|c| c.id == id && !c.cancel.is_closed())
    }

    /// Something from a popout window (main.rs routes window events by the
    /// window they happened in): Escape leaves its full screen. Focus and
    /// dropped files are the main window's business, not a popout's.
    pub fn popout_window_event(&mut self, window: window::Id, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Escape | Msg::FreeEscape => self.popout_windowed(window),
            _ => Task::none(),
        }
    }

    /// A popout window's title: whose stream it is and what it shows.
    pub fn popout_title(&self, p: &Popout) -> String {
        let what = match p.source {
            VideoInput::Window => "screen",
            VideoInput::Camera => "camera",
        };
        let whose = if p.user == self.matrix_id {
            format!("Your {what}")
        } else {
            let name = self
                .call
                .as_ref()
                .and_then(|c| self.live.list.get(&c.room))
                .map_or(p.user.as_str(), |r| r.display(&p.user));
            format!("{name}’s {what}")
        };
        format!("{whose}  ·  Yapwing")
    }

    /// Whether `p`'s stream still plays, or is only between tracks: a share
    /// starting over on a new one (Stream settings) is still offered.
    fn still_streaming(&self, p: &Popout) -> bool {
        let Some(call) = self.call_by_id(p.call) else {
            return false;
        };
        let me = p.user == self.matrix_id;
        if call
            .previews
            .newest(feed_user(&p.user, &self.matrix_id), p.source)
            .is_some()
        {
            return true;
        }
        let mode = call.audio.borrow();
        if me {
            return mode.video[p.source as usize].is_some();
        }
        let roster = call.roster.borrow();
        let Some(them) = roster.get(&p.user) else {
            return false;
        };
        match p.source {
            VideoInput::Window => them.screen.is_some() && mode.watching.watches(&p.user),
            VideoInput::Camera => them.camera && !mode.camera_off(&p.user),
        }
    }

    /// After each update: close the popouts whose stream ended, and tell
    /// the call which feeds are popped out, to keep them on screen.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn keep_popouts(&mut self, task: Task<Msg>) -> Task<Msg> {
        let ended: Vec<window::Id> = self
            .stage
            .popouts
            .iter()
            .filter(|p| !self.still_streaming(p))
            .map(|p| p.window)
            .collect();
        self.stage.popouts.retain(|p| !ended.contains(&p.window));
        if let Some(call) = &self.call {
            let popped = self
                .stage
                .popouts
                .iter()
                .filter(|p| p.call == call.id)
                .filter_map(|p| {
                    call.previews
                        .newest(feed_user(&p.user, &self.matrix_id), p.source)
                        .map(|(sid, _)| sid)
                })
                .collect();
            call.previews.pop_out(popped);
        }
        if ended.is_empty() {
            return task;
        }
        Task::batch(std::iter::once(task).chain(ended.into_iter().map(window::close)))
    }

    /// A popout window the desktop closed itself.
    pub fn popout_subscription(&self) -> Subscription<Msg> {
        if self.stage.popouts.is_empty() {
            return Subscription::none();
        }
        window::close_events().map(|id| Msg::Popout(PopoutMsg::Closed(id)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rooms::Room;

    /// A voice room's call with its stage open, and the backend's end of
    /// the command channel, which holds the call's controls.
    fn in_call() -> (App, async_channel::Receiver<crate::backend::Command>) {
        let (commands, backend) = async_channel::bounded(8);
        let mut app = App::new(commands);
        app.logged_in = true;
        app.verified = true;
        app.connected = true;
        app.matrix_id = "@me:x".into();
        app.live.list.insert(
            "!lounge".into(),
            Room {
                name: "lounge".into(),
                has_metadata: true,
                voice: true,
                encrypted: true,
                ..Default::default()
            },
        );
        let _ = app.update(Msg::OpenVoice("!lounge".into()));
        app.call.as_mut().expect("the call started").stage_open = true;
        (app, backend)
    }

    #[test]
    fn only_a_playing_stream_pops_out_and_the_window_goes_with_the_call() {
        let (mut app, _backend) = in_call();
        let id = app.call.as_ref().unwrap().id;
        // No feed of Bo's: nothing to pop out.
        let _ = app.step(Msg::Popout(PopoutMsg::Open(
            id,
            "@bo:x".into(),
            VideoInput::Window,
        )));
        assert!(app.stage.popouts.is_empty());
        // A popout whose stream nobody offers any more closes after the
        // next update.
        app.stage.popouts.push(Popout {
            window: window::Id::unique(),
            call: id,
            user: "@bo:x".into(),
            source: VideoInput::Window,
            fullscreen: None,
        });
        let _ = app.step(Msg::Tab(false));
        assert!(app.stage.popouts.is_empty());
        // Your own camera, while it's on, keeps its window between tracks.
        let camera = uuid::Uuid::new_v4();
        app.call.as_ref().unwrap().audio.send_modify(|m| {
            m.video[VideoInput::Camera as usize] = Some(camera);
        });
        let window = window::Id::unique();
        app.stage.popouts.push(Popout {
            window,
            call: id,
            user: "@me:x".into(),
            source: VideoInput::Camera,
            fullscreen: None,
        });
        let _ = app.step(Msg::Tab(false));
        assert!(app.popout_in(window).is_some());
        assert_eq!(
            app.popout_title(app.popout_in(window).unwrap()),
            "Your camera  ·  Yapwing"
        );
        // Full screen waits for the geometry; Escape in the window leaves it.
        let _ = app.step(Msg::Popout(PopoutMsg::Fullscreen(window, true)));
        assert!(app.popout_in(window).unwrap().in_fullscreen());
        let _ = app.step(Msg::Popout(PopoutMsg::Measured(
            window,
            crate::stage::tests::restore(),
        )));
        assert!(matches!(
            app.popout_in(window).unwrap().fullscreen,
            Some(Fullscreen::On(_))
        ));
        let _ = app.popout_window_event(window, Msg::Escape);
        assert!(!app.popout_in(window).unwrap().in_fullscreen());
        // Ending the call closes it.
        let _ = app.step(Msg::EndCall);
        let _ = app.step(Msg::Tab(false));
        assert!(app.stage.popouts.is_empty());
    }

    #[test]
    fn return_to_stage_forgets_the_window() {
        let (mut app, _backend) = in_call();
        let id = app.call.as_ref().unwrap().id;
        let window = window::Id::unique();
        app.call.as_ref().unwrap().audio.send_modify(|m| {
            m.video[VideoInput::Window as usize] = Some(uuid::Uuid::new_v4());
        });
        app.stage.popouts.push(Popout {
            window,
            call: id,
            user: "@me:x".into(),
            source: VideoInput::Window,
            fullscreen: None,
        });
        let _ = app.step(Msg::Popout(PopoutMsg::Close(window)));
        assert!(app.popout_in(window).is_none());
    }
}
