//! Read receipts as Element shows them: User Settings' "Profile pictures"
//! (settings.rs, `Receipts::Pictures`). Each reader's small picture sits at
//! the right of the newest message they've read (reading.rs `row_readers`),
//! three at most, overlapping, and "+N" for the rest (`pictures_shown`).
//! Hovering names them; a click lists them all with when they read.
//!
//! The pictures take a column of the same width at every row's right,
//! readers or not, and never set a row's height: message text neither
//! reflows nor moves as receipts come and go. The column is always the
//! row's last child, so nothing before it changes place in the widget tree.
use super::{BOLD, El, Msg, hover, icons, popover, surface};
use crate::{App, palette::pal, reading, rooms::Room};
use iced::{
    Alignment::Center,
    Border, Fill, Padding,
    alignment::{Horizontal, Vertical},
    widget::{Column, Space, Stack, button, column, container, row, scrollable, text, tooltip},
};
use std::collections::BTreeMap;

/// A reader's picture, and the ring of the chat's colour round it that
/// parts it from the picture it overlaps.
const PICTURE: f32 = 14.;
const RING: f32 = 1.5;
const FACE: f32 = PICTURE + 2. * RING;
/// From one overlapping picture to the next.
const STEP: f32 = 11.;
/// The column at a row's right, its margin included.
pub(super) const COLUMN: f32 = 64.;
/// Right of the pictures.
const MARGIN: f32 = 12.;
/// Under them: the pictures line up with a one-line message's text.
const BOTTOM: f32 = 2.;
/// Readers the tooltip names before "and N others".
const NAMED: usize = 5;

/// What hovering a row's pictures says: "Seen by Alice", "Seen by Alice and
/// Bob", "Seen by Alice, Bob, Carol, Dan and 3 others".
pub(super) fn seen_by(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => format!("Seen by {one}"),
        [rest @ .., last] if names.len() <= NAMED => {
            format!("Seen by {} and {last}", rest.join(", "))
        }
        _ => format!(
            "Seen by {} and {} others",
            names[..NAMED - 1].join(", "),
            names.len() - (NAMED - 1)
        ),
    }
}

impl App {
    /// The message row's right-hand margin before the receipt column (the
    /// column itself is [`COLUMN`] wide when the pictures show).
    pub(super) fn row_margin(&self) -> f32 {
        if self.receipt_pictures() { 8. } else { 48. }
    }
    /// The hover toolbar's (and the reaction picker's) inset from a row's
    /// right edge: left of the pictures when they show, so hovering them
    /// never covers them with the toolbar.
    pub(super) fn toolbar_inset(&self) -> f32 {
        if self.receipt_pictures() {
            COLUMN + 4.
        } else {
            hover::INSET
        }
    }
    /// A row's receipt column: the pictures of who has read up to the
    /// row's messages, `posts` as (event, author). `key` names the row (its
    /// message, or a gallery's last) for the readers' list. Nothing at all
    /// when receipts show as text, so the row's children stay the same.
    pub(super) fn receipt_column<'a, 'b>(
        &'a self,
        r: &'a Room,
        seen: &BTreeMap<&str, Vec<(&'a str, i64)>>,
        posts: impl IntoIterator<Item = (&'b str, &'b str)>,
        key: Option<&str>,
    ) -> El<'a> {
        if !self.receipt_pictures() {
            return Space::new().into();
        }
        let readers = if self.logged_in {
            reading::row_readers(seen, posts)
        } else {
            Vec::new()
        };
        let content: El = match key {
            Some(key) if !readers.is_empty() => self.receipt_pictures_of(r, key, readers),
            _ => Space::new().into(),
        };
        container(content)
            .width(COLUMN)
            .height(Fill)
            .padding(Padding {
                right: MARGIN,
                bottom: BOTTOM,
                ..Padding::ZERO
            })
            .align_x(Horizontal::Right)
            .align_y(Vertical::Bottom)
            .into()
    }

    /// The overlapping pictures, "+N" before them, that hover to name the
    /// readers and click to list them.
    fn receipt_pictures_of<'a>(
        &'a self,
        r: &'a Room,
        key: &str,
        readers: Vec<(&'a str, i64)>,
    ) -> El<'a> {
        let (shown, more) = reading::pictures_shown(readers.len());
        // The latest reader rightmost and on top, as later layers draw over
        // earlier ones.
        let pictures = Stack::with_children(readers[..shown].iter().rev().enumerate().map(
            |(i, (user, _))| {
                let picture = container(self.user_face(r, user, r.display(user), PICTURE))
                    .padding(RING)
                    .style(|_| surface(pal().bg_primary, FACE / 2.));
                container(picture)
                    .padding(Padding {
                        left: i as f32 * STEP,
                        ..Padding::ZERO
                    })
                    .into()
            },
        ))
        .width(FACE + STEP * shown.saturating_sub(1) as f32)
        .height(FACE);
        // "+N" keeps its place (empty without one), so the pictures keep
        // theirs in the widget tree as readers come and go.
        let count = if more > 0 {
            format!("+{more}")
        } else {
            String::new()
        };
        let group = row![
            text(count).size(11).font(BOLD).color(pal().text_muted),
            pictures
        ]
        .spacing(3)
        .align_y(Center);
        let names: Vec<&str> = readers.iter().map(|(u, _)| r.display(u)).collect();
        let hint = seen_by(&names);
        let open = self.readers_open() == Some(key);
        let control = button(group)
            .padding(0)
            .style(|_, _| button::Style::default())
            .on_press(Msg::Readers(Some(key.to_owned())));
        // The names show under the pictures: the hovered row's toolbar
        // (view/hover.rs) floats left of them and above, and draws over
        // what is there. While the list is open it says who, so the tip
        // is empty rather than gone, keeping the widget tree the same.
        let tip: El = if open {
            Space::new().into()
        } else {
            icons::tip(hint.clone())
        };
        let anchor = tooltip(control, tip, tooltip::Position::Bottom)
            .gap(6)
            .style(move |_| {
                if open {
                    container::Style::default()
                } else {
                    surface(pal().tooltip_bg, 5.)
                }
            });
        let list = open.then(|| self.readers_list(r, &readers));
        let content = popover::popover(
            anchor,
            list,
            popover::Place::UnderCorner {
                inset: 0.,
                drop: FACE,
            },
            Msg::Readers(None),
        );
        #[cfg(target_os = "linux")]
        let content = crate::qa_layout::tag(
            format!("receipts-{key}"),
            if open { "open" } else { "" },
            hint,
            content,
        );
        content
    }

    /// Everyone who has read up to a row, latest first, with when.
    fn readers_list<'a>(&'a self, r: &'a Room, readers: &[(&'a str, i64)]) -> El<'a> {
        let mut list = Column::new().spacing(2);
        for (_i, (user, ts)) in readers.iter().enumerate() {
            let name = r.display(user);
            let mut lines = column![
                text(name)
                    .size(14)
                    .font(BOLD)
                    .color(pal().text_strong)
                    .wrapping(text::Wrapping::None)
            ];
            // A receipt without a time (rare) shows just the name.
            if *ts > 0 {
                lines = lines.push(
                    text(crate::audit::when(*ts))
                        .size(12)
                        .color(pal().text_muted),
                );
            }
            let line: El = container(
                row![
                    self.user_face(r, user, name, 24.),
                    container(lines).clip(true).width(Fill)
                ]
                .spacing(10)
                .align_y(Center),
            )
            .padding([4, 8])
            .width(Fill)
            .into();
            #[cfg(target_os = "linux")]
            let line = crate::qa_layout::tag(format!("reader-{_i}"), "", "", line);
            list = list.push(line);
        }
        let heading = text(format!("SEEN BY {}", readers.len()))
            .size(12)
            .font(BOLD)
            .color(pal().text_muted);
        let card: El = container(
            column![
                container(heading).padding([4, 8]),
                container(scrollable(list)).max_height(300.)
            ]
            .spacing(4),
        )
        .width(240)
        .padding(6)
        // No shadow, as the context menu: tiny-skia leaves its edge behind.
        .style(|_| container::Style {
            border: Border {
                color: pal().border_floating,
                width: 1.,
                radius: 6.0.into(),
            },
            ..surface(pal().bg_floating, 6.)
        })
        .into();
        #[cfg(target_os = "linux")]
        let card = crate::qa_layout::tag("readers", "", "", card);
        card
    }
}

#[cfg(test)]
mod tests {
    use super::seen_by;

    #[test]
    fn the_tooltip_names_five_readers_then_counts_the_rest() {
        assert_eq!(seen_by(&[]), "");
        assert_eq!(seen_by(&["Alice"]), "Seen by Alice");
        assert_eq!(seen_by(&["Alice", "Bob"]), "Seen by Alice and Bob");
        assert_eq!(
            seen_by(&["A", "B", "C", "D", "E"]),
            "Seen by A, B, C, D and E"
        );
        assert_eq!(
            seen_by(&["A", "B", "C", "D", "E", "F"]),
            "Seen by A, B, C, D and 2 others"
        );
    }
}
