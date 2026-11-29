//! How a message row is laid out, as Appearance sets it (ROADMAP S1,
//! settings.rs). Cozy, Discord's default: the author's picture and name
//! over each group of messages, a later message's time in the gutter on
//! hover. Compact: every message on its own line after its time and its
//! author's name, without pictures, as on IRC. Both follow the chat font
//! size.
use super::{El, names, profile};
use crate::palette::pal;
use crate::{App, rooms::Room};
use iced::{
    Alignment::Center,
    Fill, Padding,
    widget::{Space, column, container, row, text},
};

/// A message row's parts.
pub(super) struct Layout<'a> {
    /// The author (as the layout shows them) and the content.
    pub block: El<'a>,
    /// Left of the block: the time, or room for it.
    pub gutter: El<'a>,
    /// Space above the row.
    pub top: f32,
}

/// One message (or a gallery of pictures sent together) as the timeline
/// lays it out.
pub(super) struct Row<'a> {
    pub room: &'a Room,
    pub sender: &'a str,
    /// What tells this row's places apart in the context menu.
    pub place: String,
    /// It starts a group: a new author, after a while, a reply.
    pub group: bool,
    /// "Today at 12:34", over a cozy group.
    pub stamp: String,
    /// "12:34".
    pub clock: &'a str,
    /// The time may show in the gutter (not while editing).
    pub clock_shown: bool,
}

impl App {
    pub(super) fn message_layout<'a>(&'a self, m: Row<'a>, content: El<'a>) -> Layout<'a> {
        let name = m.room.display(m.sender);
        let author = self.user_area(
            m.sender,
            format!("name {}", m.place),
            profile::link(
                self,
                m.sender,
                names::author(name, m.room.role(m.sender), self.font_size()),
            ),
        );
        if self.compact() {
            // The time always shows, before the name, with room for
            // "12:34 PM" at the chosen size.
            let time = container(text(m.clock).size(self.scaled(11.)).color(pal().text_muted))
                .width(self.scaled(52.))
                .padding(Padding {
                    top: self.scaled(4.),
                    ..Padding::ZERO
                });
            return Layout {
                block: row![time, author, container(content).width(Fill)]
                    .spacing(8)
                    .into(),
                gutter: Space::new().width(56).into(),
                top: if m.group { 6. } else { 0. },
            };
        }
        let gutter: El<'a> = if m.clock_shown && !m.group {
            container(text(m.clock).size(self.scaled(11.)).color(pal().text_muted))
                .width(56)
                .align_x(iced::alignment::Horizontal::Right)
                .padding(Padding {
                    top: self.scaled(6.),
                    right: 4.,
                    ..Padding::ZERO
                })
                .into()
        } else {
            Space::new().width(56).into()
        };
        let block = if m.group {
            let head = row![
                author,
                text(m.stamp).size(self.scaled(12.)).color(pal().text_muted)
            ]
            .spacing(8)
            .align_y(Center);
            row![
                container(self.user_area(
                    m.sender,
                    format!("picture {}", m.place),
                    profile::link(self, m.sender, self.user_face(m.room, m.sender, name, 40.))
                ))
                .padding(Padding {
                    top: 2.,
                    ..Padding::ZERO
                }),
                column![head, content].spacing(2).width(Fill)
            ]
            .spacing(16)
            .into()
        } else {
            row![Space::new().width(40), container(content).width(Fill)]
                .spacing(16)
                .into()
        };
        Layout {
            block,
            gutter,
            top: if m.group { 14. } else { 0. },
        }
    }
}
