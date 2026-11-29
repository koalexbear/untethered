//! Who is in each voice channel's call, under the channel in the sidebar
//! (calls plan U3), as Discord draws them: an avatar with a green ring while
//! they speak, their name, then at the right a red MicOff while their
//! microphone is muted, a red HeadphonesOff while deafened, a camera while
//! it's on, and a red LIVE pill while they share their screen, which opens
//! the stage on that share.
//!
//! What they're doing is known only while you're in that call yourself
//! (`desktop_call/roster.rs`): outside it, rows have names and avatars
//! only. Deafen shows for you and for other Untethered users; MatrixRTC and
//! Element don't signal it.
//!
//! Right-click opens their user menu, which in the call has User Volume,
//! Mute and Disable Video (`context_menu.rs`). Rows and their icons are
//! tagged for the QA control map: `voice-user:<user ID>` (state "speaking";
//! text: the name), `voice-avatar:<user ID>` (the ring's bounds) and, while
//! shown, `voice-muted:`, `voice-deafened:`, `voice-video:` and
//! `voice-live:` with the same ID.
use super::{
    App, BOLD, El, Msg, Room, face,
    icons::{Icon, icon, with_tip},
};
use crate::context_menu::Target;
use crate::desktop_call::{ActiveCall, Participant, Peer, Roster, VideoInput};
use crate::palette::pal;
use crate::qa_layout::tag;
use iced::{
    Alignment::Center,
    Border, Color, Fill, Padding,
    widget::{Column, button, container, row, text, tooltip},
};

impl App {
    /// The voice channel `id`'s participants, under its row.
    pub(super) fn voice_people<'a>(&'a self, id: &'a String, r: &'a Room) -> Column<'a, Msg> {
        let call = self
            .call
            .as_ref()
            .filter(|c| c.group && c.room == *id && !c.cancel.is_closed());
        let roster = call.map(|c| c.roster.borrow().clone());
        let mut people = Column::new().spacing(2);
        for user in r.voice_users() {
            let state = call
                .zip(roster.as_ref())
                .and_then(|(call, roster)| self.participant_state(call, roster, user));
            people = people.push(self.voice_row(id, r, user, state, call.map(|c| c.id)));
        }
        people
    }

    /// What `user`'s row shows while you're in the call: yours from this
    /// window (it knows first), everyone else's from the SFU.
    fn participant_state(
        &self,
        call: &ActiveCall,
        roster: &Roster,
        user: &str,
    ) -> Option<Participant> {
        if user != self.matrix_id {
            return roster.get(user).cloned();
        }
        let live = |input: VideoInput| call.video_status[input as usize].live;
        let screen = live(VideoInput::Window).then(|| {
            let (_, feeds) = call.previews.snapshot();
            feeds
                .into_iter()
                .find(|f| f.user.is_empty() && f.source == VideoInput::Window)
                .map(|f| f.sid)
                .unwrap_or_default()
        });
        Some(Participant {
            speaking: roster.get(user).is_some_and(|p| p.speaking),
            muted: self.local_audio.muted || self.local_audio.deafened,
            deafened: self.local_audio.deafened,
            camera: live(VideoInput::Camera),
            screen,
        })
    }

    fn voice_row<'a>(
        &'a self,
        room: &str,
        r: &'a Room,
        user: &'a str,
        state: Option<Participant>,
        call: Option<uuid::Uuid>,
    ) -> El<'a> {
        let speaking = state.as_ref().is_some_and(|p| p.speaking);
        let name = r.display(user);
        // 2 px of green a pixel off the avatar while they speak; always
        // drawn, transparent otherwise, so rows don't shift.
        let avatar = container(face(name, self.user_picture(r, user), 24.))
            .padding(3)
            .style(move |_| container::Style {
                border: Border {
                    color: if speaking {
                        pal().positive
                    } else {
                        Color::TRANSPARENT
                    },
                    width: 2.,
                    radius: 15.0.into(),
                },
                ..Default::default()
            });
        let speaking_state = if speaking { "speaking" } else { "" };
        let label = text(name)
            .size(14)
            .wrapping(text::Wrapping::None)
            .color(if speaking {
                pal().text_strong
            } else {
                pal().text_muted
            });
        let mut line = row![
            tag(format!("voice-avatar:{user}"), speaking_state, "", avatar),
            container(label).width(Fill).clip(true),
        ]
        .spacing(6)
        .align_y(Center);
        if let Some(p) = &state {
            let mark = |kind: &str, glyph, color, hint: &'static str| {
                tag(
                    format!("voice-{kind}:{user}"),
                    "",
                    hint,
                    with_tip(icon(glyph, 16., color), hint, tooltip::Position::Top),
                )
            };
            if p.muted {
                line = line.push(mark("muted", Icon::MicOff, pal().danger, "Muted"));
            }
            if p.deafened {
                line = line.push(mark(
                    "deafened",
                    Icon::HeadphonesOff,
                    pal().danger,
                    "Deafened",
                ));
            }
            if p.camera {
                line = line.push(mark("video", Icon::Video, pal().text_muted, "Camera on"));
            }
            if let (Some(sid), Some(id)) = (&p.screen, call) {
                let watch = Msg::Participant(id, user.to_owned(), Peer::Watch(sid.clone()));
                line = line.push(tag(
                    format!("voice-live:{user}"),
                    "",
                    "Watch stream",
                    with_tip(live_pill(watch), "Watch stream", tooltip::Position::Top),
                ));
            }
        }
        let body = container(line).width(Fill).padding(Padding {
            left: 34.,
            right: 8.,
            top: 1.,
            bottom: 1.,
        });
        self.menu_area(
            tag(format!("voice-user:{user}"), speaking_state, "", body),
            Target::User {
                room: room.to_owned(),
                user: user.to_owned(),
            },
            "voice".into(),
            Some(pal().hover),
        )
    }
}

/// The red LIVE pill of someone sharing their screen; it opens the stage on
/// their share.
fn live_pill<'a>(watch: Msg) -> El<'a> {
    button(text("LIVE").size(11).font(BOLD).color(Color::WHITE))
        .padding([1, 5])
        .on_press(watch)
        .style(|_, s| button::Style {
            background: Some(
                match s {
                    button::Status::Hovered | button::Status::Pressed => pal().button_danger_hover,
                    _ => pal().roster_live,
                }
                .into(),
            ),
            text_color: Color::WHITE,
            border: Border::default().rounded(4),
            ..Default::default()
        })
        .into()
}
