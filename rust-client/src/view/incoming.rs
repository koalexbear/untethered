//! The incoming call card (calls plan U5), as on Discord: centred over the
//! window whatever is open, with the caller's avatar in a pulsing ring, their
//! display name, the kind of call, and Decline, Accept and (for a video
//! invite) Accept with video. Under the DM's header a strip says "Calling…"
//! while the DM rings, either way, and then how a ring ended elsewhere.
//! A group DM's ring (calls plan C3) names its caller and the group.
//!
//! The ring itself, its desktop notification and the answers are in
//! incoming.rs. Every control is tagged for the QA control map (qa_layout.rs).
use super::{
    BOLD, El, Msg, face,
    icons::{Icon, icon},
    nav, surface,
};
use crate::palette::pal;
use crate::{App, incoming::Answer, qa_layout::tag, rooms::Room};
use iced::{
    Alignment::Center,
    Border, Color, Element, Event, Fill, Length, Rectangle, Shadow, Size, Vector,
    advanced::{
        Clipboard, Layout, Shell, Widget, layout, mouse, renderer,
        widget::{Tree, tree},
    },
    time::Instant,
    widget::{Space, button, column, container, opaque, row, stack, text},
    window,
};
use std::time::Duration;

const AVATAR: f32 = 80.;
/// The ring's box: the avatar and the room the pulse grows into.
const RING: f32 = 124.;

fn answer_button<'a>(glyph: Icon, label: &'a str, base: Color, msg: Msg) -> El<'a> {
    button(
        row![
            icon(glyph, 18., Color::WHITE),
            text(label).size(15).font(BOLD).color(Color::WHITE)
        ]
        .spacing(8)
        .align_y(Center),
    )
    .padding([9, 18])
    .on_press(msg)
    .style(move |_, s| button::Style {
        background: Some(
            match s {
                button::Status::Hovered | button::Status::Pressed => Color {
                    r: base.r * 0.85,
                    g: base.g * 0.85,
                    b: base.b * 0.85,
                    a: 1.,
                },
                _ => base,
            }
            .into(),
        ),
        text_color: Color::WHITE,
        border: Border::default().rounded(20),
        ..Default::default()
    })
    .into()
}

impl App {
    /// The card while a DM call rings, for the top layer of `view`.
    pub(super) fn incoming_card(&self) -> Option<El<'_>> {
        let (i, _) = self.inbox.ringing.as_ref()?;
        let room = self.live.list.get(&i.room)?;
        let kind = if i.video {
            "Incoming video call"
        } else {
            "Incoming voice call"
        };
        // A group DM's ring says which group is calling.
        let kind = if i.group {
            format!("{kind} · {}", room.name)
        } else {
            kind.to_owned()
        };
        let avatar = match self.user_picture(room, &i.peer) {
            Some(_) => self.user_face(room, &i.peer, &i.name, AVATAR),
            // A DM's picture is usually its other member's.
            None => face(&i.name, self.avatars.get(room.avatar.as_deref()), AVATAR),
        };
        let id = &i.event;
        let mut answers = row![
            tag(
                "incoming-decline",
                "",
                "Decline",
                answer_button(
                    Icon::PhoneOff,
                    "Decline",
                    pal().danger,
                    Msg::DecideRing(id.clone(), Answer::Decline)
                ),
            ),
            tag(
                "incoming-accept",
                "",
                if i.video {
                    "Accept with your camera off"
                } else {
                    "Accept"
                },
                answer_button(
                    Icon::Phone,
                    "Accept",
                    pal().positive,
                    Msg::DecideRing(id.clone(), Answer::Accept)
                ),
            ),
        ]
        .spacing(12);
        if i.video {
            answers = answers.push(tag(
                "incoming-video",
                "",
                "Accept with video",
                answer_button(
                    Icon::Video,
                    "Accept with video",
                    pal().positive,
                    Msg::DecideRing(id.clone(), Answer::AcceptVideo),
                ),
            ));
        }
        let card = container(
            column![
                stack![
                    Element::from(Pulse { size: RING }),
                    container(avatar).center(RING)
                ],
                text(i.name.as_str())
                    .size(22)
                    .font(BOLD)
                    .color(pal().text_strong)
                    .wrapping(text::Wrapping::None),
                text(kind).size(15).color(pal().text_secondary),
                Space::new().height(8),
                answers,
            ]
            .spacing(6)
            .align_x(Center),
        )
        .padding([22, 32])
        .style(|_| container::Style {
            shadow: Shadow {
                color: Color {
                    a: 0.55,
                    ..pal().shadow
                },
                offset: Vector::new(0., 8.),
                blur_radius: 28.,
            },
            border: Border {
                color: pal().border,
                width: 1.,
                radius: 12.0.into(),
            },
            ..surface(pal().bg_secondary_alt, 12.)
        });
        let card = tag(
            "incoming-card",
            if i.video { "video" } else { "voice" },
            "",
            card,
        );
        // Clicks on the card stay on it; around it they reach the window.
        Some(container(opaque(card)).center(Fill).into())
    }

    /// The strip under a DM's header: "Calling…" while it rings, either
    /// way, then how a ring ended on another device. Always the same slot,
    /// empty when there's nothing to say, so the timeline below keeps its
    /// widget state (iced keeps state by position).
    pub(super) fn call_strip(&self, room: Option<&Room>) -> El<'_> {
        let empty = || -> El<'_> { Space::new().width(Fill).height(0).into() };
        let Some(r) = room.filter(|r| r.dm_peer.is_some() || r.group_dm()) else {
            return empty();
        };
        let ringing = self
            .inbox
            .ringing
            .as_ref()
            .map(|(i, _)| i)
            .filter(|i| i.room == self.selected);
        // Our call rings: a DM's, or a group DM's until someone answers.
        let calling = self
            .call
            .as_ref()
            .filter(|c| c.room == self.selected && !c.cancel.is_closed() && c.label == "Ringing");
        let line =
            |state: &'static str, glyph: Icon, lead: &'static str, detail: String| -> El<'static> {
                tag(
                    "call-strip",
                    state,
                    "",
                    container(
                        row![
                            icon(glyph, 18., pal().positive),
                            text(lead).size(14).font(BOLD).color(pal().text_strong),
                            text(detail)
                                .size(14)
                                .color(pal().text_secondary)
                                .width(Fill),
                        ]
                        .spacing(10)
                        .align_y(Center),
                    )
                    .width(Fill)
                    .padding([7, 16])
                    .style(|_| {
                        surface(
                            Color {
                                a: 0.14,
                                ..pal().positive
                            },
                            0.,
                        )
                    }),
                )
            };
        if let Some(i) = ringing {
            let kind = if i.video { "video" } else { "voice" };
            return line(
                "ringing",
                Icon::Phone,
                "Calling…",
                format!("{} · incoming {kind} call", i.name),
            );
        }
        if calling.is_some() {
            let whom = match r.dm_peer.as_deref() {
                Some(peer) => r.display(peer),
                None => r.name.as_str(),
            };
            return line(
                "calling",
                Icon::Phone,
                "Calling…",
                format!("Ringing {whom}"),
            );
        }
        match &self.inbox.handled {
            Some((handled, note)) if *handled == self.selected => tag(
                "call-strip",
                "handled",
                "",
                container(
                    row![
                        text(*note).width(Fill).size(14).color(pal().text_strong),
                        tag(
                            "call-strip-dismiss",
                            "",
                            "Dismiss",
                            button(text("Dismiss").size(13))
                                .style(nav(false))
                                .on_press(Msg::DismissCallNotice)
                        )
                    ]
                    .align_y(Center),
                )
                .width(Fill)
                .padding([4, 16])
                .style(|_| surface(pal().bg_secondary_alt, 0.)),
            ),
            _ => empty(),
        }
    }
}

/// Rings growing out from behind the caller's avatar and fading, two at a
/// time. It asks for its next frame only while it's on screen, at about
/// 30 frames a second, so the card costs no `update` calls.
struct Pulse {
    size: f32,
}

#[derive(Default)]
struct PulseState {
    start: Option<Instant>,
    now: Option<Instant>,
}

const PERIOD: f32 = 1.6;
const FRAME: Duration = Duration::from_millis(33);

impl<Message, Theme> Widget<Message, Theme, iced::Renderer> for Pulse {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<PulseState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(PulseState::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(self.size), Length::Fixed(self.size))
    }

    fn layout(
        &mut self,
        _: &mut Tree,
        _: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.resolve(self.size, self.size, Size::new(self.size, self.size)))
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
        let state = tree.state.downcast_mut::<PulseState>();
        state.start.get_or_insert(*now);
        state.now = Some(*now);
        if viewport.intersects(&layout.bounds()) {
            shell.request_redraw_at(window::RedrawRequest::At(*now + FRAME));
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
        _: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        let state = tree.state.downcast_ref::<PulseState>();
        let elapsed = match (state.start, state.now) {
            (Some(start), Some(now)) => now.saturating_duration_since(start).as_secs_f32(),
            _ => 0.,
        };
        let bounds = layout.bounds();
        let centre = bounds.center();
        for k in 0..2 {
            let phase = (elapsed / PERIOD + k as f32 * 0.5).fract();
            let diameter = AVATAR + 4. + (self.size - AVATAR - 4.) * phase;
            let quad = renderer::Quad {
                bounds: Rectangle::new(
                    centre - Vector::new(diameter, diameter) * 0.5,
                    Size::new(diameter, diameter),
                ),
                border: Border {
                    color: Color {
                        a: 0.7 * (1. - phase),
                        ..pal().positive
                    },
                    width: 3.,
                    radius: (diameter / 2.).into(),
                },
                ..Default::default()
            };
            renderer.fill_quad(quad, Color::TRANSPARENT);
        }
    }
}

impl<'a, Message: 'a, Theme: 'a> From<Pulse> for Element<'a, Message, Theme, iced::Renderer> {
    fn from(pulse: Pulse) -> Self {
        Element::new(pulse)
    }
}
