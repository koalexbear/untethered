//! A popped-out stream's window (calls plan C5, popout.rs): the stream
//! filling it on black and, while the pointer is over it, whose it is (top
//! left) and its controls (top right): the person's volume (someone else's
//! stream), Full Screen and Return to stage. The video plays from the call's
//! newest frames at each redraw (view/video_frame.rs).
//!
//! Tagged for the QA control map, in the popout window's own coordinates:
//! `popout-view-<kind>:<user ID>` (the whole window; state "fullscreen" or
//! "windowed"; text: the caption), `popout-volume-<kind>:` (tip "User
//! Volume 100%") with `popout-volume-slider-<kind>:`,
//! `popout-fullscreen-<kind>:` (on/off) and `popout-return-<kind>:`, kind
//! being "screen" or "tile" as on the stage.
use super::call_stage::{kind, tool, tool_style};
use super::icons::{Icon, icon};
use super::{BOLD, El, Msg, face, surface, video_frame};
use crate::App;
use crate::desktop_call::VideoInput;
use crate::palette::pal;
use crate::popout::{PopoutMsg, feed_user};
use crate::qa_layout::tag;
use iced::{
    Alignment::Center,
    Color, Fill,
    widget::{Space, column, container, hover, row, slider, stack, text},
    window,
};

impl App {
    /// The view of popout `window`.
    pub(crate) fn popout_view(&self, window: window::Id) -> iced::Element<'_, Msg> {
        let (Some(p), Some(call)) = (self.popout_in(window), self.call.as_ref()) else {
            return Space::new().into();
        };
        let kind = kind(p.source == VideoInput::Window);
        let me = p.user == self.matrix_id;
        let room = self.live.list.get(&call.room);
        let person = if me {
            "You"
        } else {
            room.map_or(p.user.as_str(), |r| r.display(&p.user))
        };
        let caption = match (me, p.source) {
            (true, VideoInput::Window) => "Your screen".to_owned(),
            (false, VideoInput::Window) => format!("{person}’s screen"),
            (_, VideoInput::Camera) => person.to_owned(),
        };
        let user = feed_user(&p.user, &self.matrix_id);
        let newest = call.previews.newest(user, p.source);
        let sheet = newest
            .as_ref()
            .and_then(|(sid, _)| call.previews.sheet(sid));
        let body: El = if let Some((_, frame)) = newest {
            let video = video_frame::live(call.previews.clone(), user.to_owned(), p.source).into();
            super::share_annotations::overlay(video, call, sheet.clone(), &frame, true)
        } else {
            // Between tracks (Stream settings starting the share over).
            let url = room.and_then(|r| {
                if me {
                    self.own_picture(r)
                } else {
                    r.avatars.get(&p.user).map(String::as_str)
                }
            });
            let picture = self.avatars.get(url);
            container(
                column![
                    face(person, picture, 76.),
                    text("Waiting for video…")
                        .size(13)
                        .color(pal().text_secondary)
                ]
                .spacing(12)
                .align_x(Center),
            )
            .center(Fill)
            .into()
        };
        let full = p.in_fullscreen();
        let mut badge = row![text(caption).size(14).font(BOLD).color(pal().text_strong)]
            .spacing(6)
            .align_y(Center);
        if p.source == VideoInput::Window {
            badge = badge.push(
                container(text("LIVE").size(11).font(BOLD).color(Color::WHITE))
                    .padding([2, 5])
                    .style(|_| surface(pal().live, 4.)),
            );
        }
        let mut tools = row![].spacing(4).align_y(Center);
        if !me {
            let volume = call.audio.borrow().volume(&p.user);
            let (id, who) = (call.id, p.user.clone());
            let control = container(
                row![
                    icon(Icon::Speaker, 16., pal().text_strong),
                    tag(
                        format!("popout-volume-slider-{kind}:{}", p.user),
                        "",
                        format!("{volume}%"),
                        slider(0..=200u8, volume, move |v| {
                            Msg::PeerVolume(id, who.clone(), v)
                        })
                        .width(110),
                    ),
                ]
                .spacing(8)
                .align_y(Center),
            )
            .padding([5, 10])
            .style(|_| surface(tool_style().0, 7.));
            tools = tools.push(tag(
                format!("popout-volume-{kind}:{}", p.user),
                "",
                format!("User Volume {volume}%"),
                control,
            ));
        }
        tools = tools
            .push(tool(
                format!("popout-fullscreen-{kind}:{}", p.user),
                if full { "on" } else { "off" },
                if full {
                    "Exit Full Screen"
                } else {
                    "Full Screen"
                },
                if full { Icon::Shrink } else { Icon::Expand },
                tool_style(),
                Some(Msg::Popout(PopoutMsg::Fullscreen(window, !full))),
            ))
            .push(tool(
                format!("popout-return-{kind}:{}", p.user),
                "",
                "Return to stage",
                Icon::PopIn,
                tool_style(),
                Some(Msg::Popout(PopoutMsg::Close(window))),
            ));
        let overlay = container(
            row![
                container(badge).padding([4, 8]).style(|_| surface(
                    Color {
                        a: 0.9,
                        ..pal().tile_badge
                    },
                    5.
                )),
                Space::new().width(Fill),
                column![tools]
                    .extend(sheet.map(|_| super::share_annotations::chooser(call, &p.user)))
                    .align_x(iced::alignment::Horizontal::Right)
                    .spacing(4),
            ]
            .align_y(Center),
        )
        .width(Fill)
        .height(Fill)
        .padding(10)
        .align_y(iced::alignment::Vertical::Top);
        let view = container(hover(
            stack![container(body).width(Fill).height(Fill)],
            overlay,
        ))
        .width(Fill)
        .height(Fill)
        .style(|_| surface(Color::BLACK, 0.));
        tag(
            format!("popout-view-{kind}:{}", p.user),
            if full { "fullscreen" } else { "windowed" },
            "",
            view,
        )
    }
}
