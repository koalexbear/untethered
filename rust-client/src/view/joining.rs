//! A room reached by a link or address, before joining (joining.rs): its
//! picture, name, topic and members, with Join, as Discord previews a
//! server from an invite link.
use super::{App, BOLD, El, Msg, face, surface};
use crate::palette::pal;
use crate::{
    engine::JoinRule,
    joining::{Preview, PreviewState, REFUSED},
};
use iced::{
    Alignment::Center,
    Border, Color, Fill,
    widget::{button, column, container, row, text},
};

fn choice<'a>(label: &'a str, msg: Option<Msg>, base: Color, hover: Color) -> El<'a> {
    button(text(label).size(14).font(BOLD))
        .padding([10, 24])
        .on_press_maybe(msg)
        .style(move |_, s| button::Style {
            background: Some(
                match s {
                    button::Status::Hovered => hover,
                    _ => base,
                }
                .into(),
            ),
            text_color: Color::WHITE,
            border: Border::default().rounded(4),
            ..Default::default()
        })
        .into()
}

impl App {
    pub(super) fn preview_card<'a>(&'a self, preview: &'a Preview) -> El<'a> {
        let target = preview.link.target.as_str();
        let joining = self.joining(preview.join_target());
        let ready = self.connected && self.verified && !joining;
        // Over Explore, closing goes back to its results (explore.rs).
        let close = choice(
            if self.explore.page.is_some() {
                "Back"
            } else {
                "Close"
            },
            Some(Msg::ClosePreview),
            pal().button_secondary,
            pal().button_secondary_hover,
        );
        let join_label = if joining { "Joining…" } else { "Join" };
        let card = match &preview.state {
            PreviewState::Loading => column![
                text("Looking up").size(14).color(pal().text_secondary),
                text(target).size(24).font(BOLD).color(pal().text_strong),
                close,
            ],
            PreviewState::Failed => column![
                text(target).size(24).font(BOLD).color(pal().text_strong),
                text("Couldn't preview this room. It may be private, or the link may be wrong.")
                    .size(14)
                    .color(pal().text_normal)
                    .center(),
                row![
                    close,
                    choice(
                        if joining { "Joining…" } else { "Try to join" },
                        ready.then_some(Msg::JoinPreviewed),
                        pal().button_positive,
                        pal().button_positive_hover
                    )
                ]
                .spacing(12),
            ],
            PreviewState::Ready(p) => {
                let name = p
                    .name
                    .as_deref()
                    .or(p.alias.as_deref())
                    .unwrap_or(p.room_id.as_str());
                let mut card = column![
                    face(name, self.avatars.get(p.avatar.as_deref()), 96.),
                    text(if p.space {
                        "A Matrix space"
                    } else {
                        "A Matrix room"
                    })
                    .size(14)
                    .color(pal().text_secondary),
                    text(name).size(28).font(BOLD).color(pal().text_strong),
                ];
                if let Some(alias) = p
                    .alias
                    .as_deref()
                    .filter(|a| p.name.is_some() && *a != name)
                {
                    card = card.push(text(alias).size(13).color(pal().text_muted));
                }
                if let Some(topic) = &p.topic {
                    let topic: String = topic.chars().take(240).collect();
                    card = card.push(text(topic).size(14).color(pal().text_normal).center());
                }
                card = card.push(
                    text(format!(
                        "{} {}",
                        p.members,
                        if p.members == 1 { "member" } else { "members" }
                    ))
                    .size(13)
                    .color(pal().text_muted),
                );
                let blocked = match p.join {
                    JoinRule::Open | JoinRule::Members => None,
                    JoinRule::Knock => {
                        Some("This room asks people to knock first, which Untethered can't do yet.")
                    }
                    JoinRule::Invite => Some("Invite-only: ask a member to invite you."),
                };
                if let Some(why) = blocked {
                    card = card.push(text(why).size(13).color(pal().text_warning).center());
                }
                card.push(
                    row![
                        close,
                        choice(
                            join_label,
                            (ready && blocked.is_none()).then_some(Msg::JoinPreviewed),
                            pal().button_positive,
                            pal().button_positive_hover
                        )
                    ]
                    .spacing(12),
                )
            }
        };
        let card = if preview.refused {
            card.push(text(REFUSED).size(13).color(pal().text_warning).center())
        } else {
            card
        }
        .spacing(12)
        .align_x(Center);
        container(
            container(card)
                .padding(32)
                .max_width(480)
                .style(|_| surface(pal().bg_secondary, 8.)),
        )
        .center(Fill)
        .style(|_| surface(pal().bg_primary, 0.))
        .into()
    }
}
