//! Create a space or channel, or invite someone, in a Discord-style modal.
use super::{App, BOLD, El, Icon, Msg, icon, icon_button, input_style, plain, primary};
use crate::community::{Form, Input, Kind};
use crate::palette::pal;
use crate::view::text_field::edit_input;
use iced::{
    Alignment::Center,
    Border, Color, Fill, Padding,
    widget::{button, column, container, row, text, tooltip},
};

fn field_label(s: &str) -> El<'_> {
    text(s).size(12).font(BOLD).color(pal().text_muted).into()
}

/// One of the radio cards for choosing a channel type.
fn kind_card<'a>(
    glyph: Icon,
    title: &'a str,
    detail: &'a str,
    chosen: bool,
    msg: Option<Msg>,
) -> El<'a> {
    let dot = container(
        container(iced::widget::Space::new())
            .width(10)
            .height(10)
            .style(move |_| {
                super::surface(
                    if chosen {
                        pal().text_active
                    } else {
                        Color::TRANSPARENT
                    },
                    5.,
                )
            }),
    )
    .center(20)
    .style(move |_| container::Style {
        border: Border {
            color: if chosen {
                pal().text_active
            } else {
                pal().icon
            },
            width: 2.,
            radius: 10.0.into(),
        },
        ..Default::default()
    });
    button(
        row![
            icon(
                glyph,
                24.,
                if chosen {
                    pal().text_strong
                } else {
                    pal().icon
                }
            ),
            column![
                text(title).size(16).font(BOLD).color(pal().text_strong),
                text(detail).size(14).color(pal().text_secondary)
            ]
            .spacing(2)
            .width(Fill),
            dot
        ]
        .spacing(12)
        .align_y(Center),
    )
    .width(Fill)
    .padding([10, 12])
    .on_press_maybe(msg)
    .style(move |_, s| button::Style {
        background: Some(
            if chosen {
                pal().selected
            } else if s == button::Status::Hovered {
                pal().hover
            } else {
                pal().bg_secondary
            }
            .into(),
        ),
        border: Border::default().rounded(4),
        ..Default::default()
    })
    .into()
}

pub(super) fn view<'a>(app: &'a App, f: &'a Form) -> El<'a> {
    let busy = app.setup_busy();
    let unlocked = !busy && !f.done && f.created.is_none();
    let space = f.parent.as_ref().map(|parent| {
        app.live
            .list
            .get(parent)
            .map_or(parent.as_str(), |r| r.name.as_str())
    });
    let (title, subtitle) = match (f.kind, space) {
        (Kind::Invite, Some(space)) => ("Invite friends".to_owned(), format!("to {space}")),
        (_, Some(space)) => (
            format!(
                "Create {} Channel",
                if f.kind == Kind::Voice {
                    "Voice"
                } else {
                    "Text"
                }
            ),
            format!("in {space}"),
        ),
        _ => (
            "Create a space".to_owned(),
            "An invite-only Matrix space for your community. Add channels after you create it."
                .to_owned(),
        ),
    };
    let close = (!busy).then_some(Msg::Setup(Input::Close));
    let mut body = column![
        row![
            column![
                text(title).size(20).font(BOLD).color(pal().text_strong),
                text(subtitle).size(12).color(pal().text_secondary)
            ]
            .spacing(4)
            .width(Fill),
            icon_button(
                Icon::Close,
                "Close",
                false,
                close.clone(),
                tooltip::Position::Left
            )
        ]
        .align_y(iced::alignment::Vertical::Top)
    ]
    .spacing(16);
    if f.parent.is_some() && f.kind == Kind::Invite {
        body = body.push(
            text("Once they join this space, they can join its members-only channels.")
                .size(14)
                .color(pal().text_normal),
        );
    } else if f.parent.is_some() {
        body = body.push(
            column![
                field_label("CHANNEL TYPE"),
                kind_card(
                    Icon::Hash,
                    "Text",
                    "Send messages, images, files and replies",
                    f.kind == Kind::Text,
                    unlocked.then_some(Msg::Setup(Input::Kind(Kind::Text)))
                ),
                kind_card(
                    Icon::Speaker,
                    "Voice",
                    "Hang out together with voice, video and screen share",
                    f.kind == Kind::Voice,
                    unlocked.then_some(Msg::Setup(Input::Kind(Kind::Voice)))
                ),
            ]
            .spacing(8),
        );
    }
    if f.kind != Kind::Invite {
        let input = edit_input(
            if f.parent.is_some() {
                "new-channel"
            } else {
                "My community"
            },
            &f.name,
        )
        .id("setup-name")
        .on_input_maybe(unlocked.then_some(|s| Msg::Setup(Input::Name(s))))
        .size(16)
        .padding(10)
        .style(input_style);
        let named: El = if f.parent.is_some() {
            container(
                row![
                    icon(
                        if f.kind == Kind::Voice {
                            Icon::Speaker
                        } else {
                            Icon::Hash
                        },
                        18.,
                        pal().icon
                    ),
                    input
                ]
                .spacing(2)
                .align_y(Center),
            )
            .padding(Padding {
                left: 10.,
                ..Padding::ZERO
            })
            .style(|_| super::surface(pal().bg_tertiary, 4.))
            .into()
        } else {
            input.into()
        };
        body = body.push(
            column![
                field_label(if f.parent.is_some() {
                    "CHANNEL NAME"
                } else {
                    "SPACE NAME"
                }),
                named
            ]
            .spacing(8),
        );
        if f.parent.is_some() {
            body = body.push(
                row![
                    icon(Icon::Lock, 16., pal().text_muted),
                    text("Encrypted. Space members can join; others need a separate invitation.")
                        .size(13)
                        .color(pal().text_muted)
                ]
                .spacing(6)
                .align_y(Center),
            );
        }
    }
    if matches!(f.kind, Kind::Space | Kind::Invite) {
        body = body.push(
            column![
                field_label(if f.kind == Kind::Space {
                    "ADD A MEMBER (OPTIONAL)"
                } else {
                    "MATRIX USER ID"
                }),
                edit_input(
                    if f.kind == Kind::Space {
                        "Invite a Matrix user (optional)"
                    } else {
                        "@alex:example.org"
                    },
                    &f.invite,
                )
                .id("setup-invite")
                .on_input_maybe(unlocked.then_some(|s| Msg::Setup(Input::Invite(s))))
                .size(16)
                .padding(10)
                .style(input_style),
                text("Use the full ID, e.g. @alex:example.org.")
                    .size(12)
                    .color(pal().text_muted),
            ]
            .spacing(8),
        );
    }
    // As Discord's create window ends: joining with an invite instead.
    if f.parent.is_none() && f.kind == Kind::Space && f.created.is_none() {
        let address = edit_input("https://matrix.to/#/#room:example.org", &app.join_address)
            .id("join-address")
            .on_input_maybe((!busy).then_some(Msg::JoinAddressInput))
            .on_submit(Msg::JoinAddress)
            .size(16)
            .padding(10)
            .style(input_style);
        let join = button(text("Join a Server").size(14).font(BOLD))
            .padding([10, 14])
            .style(primary)
            .on_press_maybe(
                (app.connected && !busy && !app.join_address.trim().is_empty())
                    .then_some(Msg::JoinAddress),
            );
        body = body.push(
            column![
                text("Have an invite already?")
                    .size(16)
                    .font(BOLD)
                    .color(pal().text_strong),
                row![address, join].spacing(8).align_y(Center),
                text("A Matrix room link or address, like #room:example.org.")
                    .size(12)
                    .color(pal().text_muted),
            ]
            .spacing(8),
        );
    }
    if !f.note.is_empty() {
        body = body.push(text(&f.note).size(14).color(pal().text_warning));
    }
    if let Some(id) = &f.created {
        body = body.push(text(id).size(12).color(pal().text_muted));
    }
    let submit = button(
        text(if f.kind == Kind::Invite {
            "Send invite"
        } else if f.created.is_some() {
            "Retry link"
        } else if f.parent.is_some() {
            "Create Channel"
        } else {
            "Create"
        })
        .size(14)
        .font(BOLD),
    )
    .padding([10, 18])
    .style(primary)
    .on_press_maybe(
        (app.connected && !busy && !f.done && f.valid(&app.matrix_id))
            .then_some(Msg::Setup(Input::Submit)),
    );
    let cancel = button(
        text(if f.created.is_some() || f.done {
            "Close"
        } else {
            "Cancel"
        })
        .size(14),
    )
    .padding([10, 16])
    .style(plain(pal().text_normal, pal().text_active))
    .on_press_maybe(close);
    let footer = container(
        row![iced::widget::Space::new().width(Fill), cancel, submit]
            .spacing(8)
            .align_y(Center),
    )
    .padding(16)
    .width(Fill)
    .style(|_| container::Style {
        background: Some(pal().bg_secondary.into()),
        border: Border::default().rounded(iced::border::bottom(8)),
        ..Default::default()
    });
    container(column![container(body).padding([20, 16]), footer])
        .width(460)
        .style(|_| super::surface(pal().bg_primary, 8.))
        .into()
}
