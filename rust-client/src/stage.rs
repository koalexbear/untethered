//! The call stage's own state (calls plan U6): Hide members without video,
//! and full screen, which shows only the stage. Full screen remembers the
//! window's size, place and maximised state first; Escape, its buttons, or
//! anything that takes the stage away (the call ending, another room
//! opening) gives them back. The stage itself is `view/call_stage.rs`.
//! Popped-out streams (calls plan C5) are `popout.rs`; their windows go full
//! screen the same way.
use crate::desktop_call::annotations::{Appearance, Mode, Packet};
use crate::{App, Msg};
use iced::{Point, Size, Task, window};

/// How the stage shows, besides the call's own Theater. It outlives calls:
/// Hide members without video stays chosen for the next one.
#[derive(Default)]
pub struct StageView {
    /// Only the tiles with video: cameras and screen shares.
    pub hide_no_video: bool,
    /// At narrow window widths the chat dock takes the sidebar's space.
    pub compact: bool,
    pub fullscreen: Option<Fullscreen>,
    /// The streams popped out into windows of their own (popout.rs).
    pub popouts: Vec<crate::popout::Popout>,
}

/// Full screen: asked for while the window's geometry is read, then on.
#[derive(Clone, Copy, Debug)]
pub enum Fullscreen {
    Entering,
    On(Restore),
}

/// What leaving full screen gives the window back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Restore {
    window: window::Id,
    size: Size,
    /// None where the desktop doesn't say (Wayland), which restores it.
    position: Option<Point>,
    maximized: bool,
}

#[derive(Clone, Debug)]
pub enum StageMsg {
    AnnotationMode(uuid::Uuid, Mode),
    AnnotationPanel(uuid::Uuid, Option<String>),
    AnnotationAppearance(uuid::Uuid, Appearance),
    ClearAnnotationView(uuid::Uuid, String),
    Annotate(uuid::Uuid, Packet),
    HideNoVideo(bool),
    ChatDock(uuid::Uuid, bool),
    Compact(bool),
    /// Enter full screen, focusing this tile's track first, or leave it.
    Fullscreen(bool, Option<String>),
    /// The window's geometry before full screen.
    Measured(Restore),
}

impl App {
    pub fn stage(&mut self, msg: StageMsg) -> Task<Msg> {
        match msg {
            StageMsg::Compact(compact) => {
                self.stage.compact = compact;
                Task::none()
            }
            StageMsg::ChatDock(id, open) => {
                if self.stage_shown()
                    && let Some(call) = self.call.as_mut().filter(|c| c.id == id)
                {
                    call.chat_docked = open;
                    if open {
                        return iced::widget::operation::focus("composer");
                    }
                }
                Task::none()
            }
            StageMsg::AnnotationPanel(id, track) => {
                if let Some(call) = self.call.as_mut().filter(|c| c.id == id) {
                    call.annotation_panel = track;
                }
                Task::none()
            }
            StageMsg::AnnotationAppearance(id, appearance) => {
                if let Some(call) = self
                    .call
                    .as_mut()
                    .filter(|c| c.id == id && !c.cancel.is_closed())
                {
                    call.annotation_appearance = appearance;
                    self.voice.annotation_appearance = appearance;
                    return self.save_voice();
                }
                Task::none()
            }
            StageMsg::ClearAnnotationView(id, track) => {
                if let Some(call) = self.call.as_ref().filter(|c| c.id == id) {
                    call.previews.clear_view(&track);
                }
                Task::none()
            }
            StageMsg::AnnotationMode(id, mode) => {
                if let Some(call) = self
                    .call
                    .as_mut()
                    .filter(|c| c.id == id && !c.cancel.is_closed())
                {
                    if mode != Mode::Off && call.previews.annotation_mode() != Mode::Off {
                        call.annotation_panel = None;
                    }
                    call.previews.set_annotation_mode(mode);
                    self.voice.annotations_off = mode == Mode::Off;
                    return self.save_voice();
                }
                Task::none()
            }
            StageMsg::Annotate(id, packet) => {
                if let Some(call) = self
                    .call
                    .as_ref()
                    .filter(|c| c.id == id && !c.cancel.is_closed())
                    && call.previews.record(&packet, &self.matrix_id, true)
                {
                    let clear = packet.mark.is_clear();
                    if let Err(async_channel::TrySendError::Full(queued)) = call
                        .annotation_tx
                        .try_send((web_time::Instant::now(), packet))
                        && clear
                    {
                        // Drawing samples may be dropped under load; make room
                        // for an explicit cleanup without blocking the window.
                        let tx = call.annotation_tx.clone();
                        return Task::future(async move {
                            let _ = tx.send(queued).await;
                        })
                        .discard();
                    }
                }
                Task::none()
            }
            StageMsg::HideNoVideo(hide) => {
                self.stage.hide_no_video = hide;
                Task::none()
            }
            StageMsg::Fullscreen(true, focus) => {
                if !self.stage_shown() {
                    return Task::none();
                }
                if let (Some(call), Some(sid)) = (&self.call, focus) {
                    call.previews.focus(Some(sid));
                }
                if self.stage.fullscreen.is_some() {
                    return Task::none();
                }
                // The popups float by the sidebar, which full screen hides.
                self.voice_popup = None;
                self.stage.fullscreen = Some(Fullscreen::Entering);
                // The main window's, not a popout's (the latest opened).
                #[cfg(not(target_arch = "wasm32"))]
                let window = Task::done(self.main_window_id());
                #[cfg(target_arch = "wasm32")]
                let window = window::oldest();
                window
                    .and_then(measure)
                    .map(|restore| Msg::Stage(StageMsg::Measured(restore)))
            }
            StageMsg::Fullscreen(false, _) => self.leave_fullscreen(),
            StageMsg::Measured(restore) => {
                // Left again before the geometry came back.
                if !matches!(self.stage.fullscreen, Some(Fullscreen::Entering)) {
                    return Task::none();
                }
                self.stage.fullscreen = Some(Fullscreen::On(restore));
                window::set_mode(restore.window, window::Mode::Fullscreen)
            }
        }
    }

    /// Leave full screen: the window as it was before.
    pub fn leave_fullscreen(&mut self) -> Task<Msg> {
        let Some(Fullscreen::On(r)) = self.stage.fullscreen.take() else {
            return Task::none();
        };
        restore(r)
    }

    /// Whether the window's main area shows the call's stage, as
    /// `view::screen` decides: what full screen shows.
    pub fn stage_shown(&self) -> bool {
        !self.account
            && self.verified
            && self.mentions.is_none()
            && self.room_preview.is_none()
            && self.invite_open.is_none()
            && self.call.as_ref().is_some_and(|c| {
                c.stage_open
                    && c.room == self.selected
                    && !c.cancel.is_closed()
                    && self.live.list.contains_key(&c.room)
            })
    }

    /// Whether the stage fills the whole window now.
    pub fn stage_fullscreen(&self) -> bool {
        self.stage.fullscreen.is_some() && self.stage_shown()
    }

    /// After each update: full screen ends with the stage it showed.
    pub fn fit_window(&mut self, task: Task<Msg>) -> Task<Msg> {
        if self.stage.fullscreen.is_some() && !self.stage_shown() {
            let restore = self.leave_fullscreen();
            return Task::batch([task, restore]);
        }
        task
    }
}

/// Read a window's size, place and maximised state, for full screen to
/// give back.
pub fn measure(id: window::Id) -> Task<Restore> {
    window::size(id).then(move |size| {
        window::position(id).then(move |position| {
            window::is_maximized(id).map(move |maximized| Restore {
                window: id,
                size,
                position,
                maximized,
            })
        })
    })
}

/// Give a window in full screen its earlier geometry back.
pub fn restore(r: Restore) -> Task<Msg> {
    let back = window::set_mode(r.window, window::Mode::Windowed);
    if r.maximized {
        return back.chain(window::maximize(r.window, true));
    }
    let back = back.chain(window::resize(r.window, r.size));
    match r.position {
        Some(at) => back.chain(window::move_to(r.window, at)),
        None => back,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::rooms::Room;

    /// A voice room's call with its stage open, and the backend's end of
    /// the command channel, which holds the call's controls: dropping it
    /// would end the call.
    pub(crate) fn in_call() -> (App, async_channel::Receiver<crate::backend::Command>) {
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
        let call = app.call.as_mut().expect("the call started");
        call.stage_open = true;
        (app, backend)
    }

    pub(crate) fn restore() -> Restore {
        Restore {
            window: window::Id::unique(),
            size: Size::new(1180., 822.),
            position: None,
            maximized: false,
        }
    }

    #[test]
    fn full_screen_waits_for_the_geometry_and_ends_with_the_stage() {
        let (mut app, _backend) = in_call();
        assert!(app.stage_shown());
        let _ = app.stage(StageMsg::Fullscreen(true, None));
        assert!(matches!(app.stage.fullscreen, Some(Fullscreen::Entering)));
        assert!(app.stage_fullscreen());
        let _ = app.stage(StageMsg::Measured(restore()));
        assert!(matches!(app.stage.fullscreen, Some(Fullscreen::On(_))));
        // Escape leaves it (main.rs's Escape chain).
        let _ = app.update(Msg::Escape);
        assert!(app.stage.fullscreen.is_none());

        // Left before the geometry came: the late answer changes nothing.
        let _ = app.stage(StageMsg::Fullscreen(true, None));
        let _ = app.stage(StageMsg::Fullscreen(false, None));
        let _ = app.stage(StageMsg::Measured(restore()));
        assert!(app.stage.fullscreen.is_none());

        // Opening the chat takes the stage away, and full screen with it.
        let _ = app.stage(StageMsg::Fullscreen(true, None));
        let _ = app.stage(StageMsg::Measured(restore()));
        let id = app.call.as_ref().unwrap().id;
        let _ = app.step(Msg::CallLayout(id, true));
        assert!(!app.stage_shown());
        assert!(app.stage.fullscreen.is_none());
    }

    #[test]
    fn dock_follows_the_call_and_keeps_the_room_draft() {
        let (mut app, _backend) = in_call();
        let id = app.call.as_ref().unwrap().id;
        app.editor = iced::widget::text_editor::Content::with_text("in progress");
        let _ = app.update(Msg::CallLayout(id, false)); // Theater
        let _ = app.stage(StageMsg::ChatDock(id, true));
        assert!(app.stage_shown());
        assert!(
            app.call
                .as_ref()
                .is_some_and(|c| c.chat_docked && c.theater)
        );
        let _ = app.stage(StageMsg::ChatDock(uuid::Uuid::new_v4(), false));
        assert!(app.call.as_ref().unwrap().chat_docked);
        // The channel's text-only action minimizes the call without leaving it.
        let _ = app.update(Msg::Open("!lounge".into()));
        assert!(!app.stage_shown());
        let _ = app.stage(StageMsg::ChatDock(id, true));
        let call = app.call.as_ref().unwrap();
        assert!(!call.chat_docked && !call.theater && !call.cancel.is_closed());
        assert_eq!(app.editor.text(), "in progress");
    }

    #[test]
    fn full_screen_needs_the_stage() {
        let (mut app, _backend) = in_call();
        app.call.as_mut().unwrap().stage_open = false;
        let _ = app.stage(StageMsg::Fullscreen(true, None));
        assert!(app.stage.fullscreen.is_none());
    }
}
