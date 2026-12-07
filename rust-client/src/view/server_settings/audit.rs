//! The Invites, Audit Log and Bans tabs of Server Settings (audit.rs).
//!
//! Every slot is emitted whether or not it shows anything, and the address
//! field sits above the lists that grow, so it never moves (Iced keeps
//! state by position).
use super::{
    caption,
    roles::{menu_style, picker_style},
    secondary, small_button,
};
use crate::palette::pal;
use crate::view::text_field::edit_input;
use crate::{
    audit::{
        ADDRESS_FIELD, ADDRESS_LIMIT, Filter, Input, Person, Who, address_link, join_rule_label,
        msg, when,
    },
    engine::space_settings::audit::{Action, Membership},
    server_settings::Page,
    view::{
        App, BOLD, El, Icon, icon, input_style, label, label_owned, line_rule, plain, primary,
        surface,
    },
};
use iced::{
    Alignment::Center,
    Border, Color, Fill, Font, Theme,
    widget::{
        Column, Space, button, column, container, pick_list, rich_text, row, span, text, text::Span,
    },
};

fn danger(_: &Theme, s: button::Status) -> button::Style {
    button::Style {
        background: Some(
            match s {
                button::Status::Hovered | button::Status::Pressed => pal().button_danger_hover,
                button::Status::Disabled => pal().button_secondary_disabled,
                button::Status::Active => pal().button_danger,
            }
            .into(),
        ),
        text_color: Color::WHITE,
        border: Border::default().rounded(4),
        ..Default::default()
    }
}

fn caption_owned<'a>(s: String) -> El<'a> {
    text(s).size(12).color(pal().text_muted).into()
}

/// An action's mark in the log, as Discord colours its entries.
fn mark(action: &Action) -> (Icon, Color) {
    match action {
        Action::Created => (Icon::Plus, pal().positive),
        Action::Member { change, .. } => match change {
            Membership::Kick => (Icon::Close, pal().danger),
            Membership::Ban => (Icon::Flag, pal().danger),
            Membership::Unban => (Icon::Flag, pal().positive),
            Membership::Invite => (Icon::UserPlus, pal().accent),
            Membership::Uninvite => (Icon::UserPlus, pal().danger),
        },
        Action::Power(_) => (Icon::Shield, pal().accent),
        Action::Name { .. } | Action::Topic { .. } => (Icon::Pencil, pal().text_secondary),
        Action::Picture { .. } => (Icon::Gear, pal().text_secondary),
        Action::Channel { added, .. } => (
            Icon::Hash,
            if *added { pal().positive } else { pal().danger },
        ),
        Action::Addresses { .. } => (Icon::Copy, pal().text_secondary),
        Action::JoinRule { .. } => (Icon::Lock, pal().text_secondary),
    }
}

/// A row's card.
fn card<'a>(content: impl Into<El<'a>>) -> El<'a> {
    container(content)
        .padding([10, 14])
        .width(Fill)
        .style(|_| surface(pal().bg_secondary, 6.))
        .into()
}

impl App {
    pub(in crate::view) fn audit_log_tab<'a>(&'a self, page: &'a Page) -> El<'a> {
        let draft = &page.audit;
        let intro = text(
            "What moderators did: kicks, bans, roles and permissions, and changes to the server \
             and its channels. It's read from their history, so actions taken in any Matrix \
             client show here. Matrix shares that history with every member, so everyone in \
             the server can read this log.",
        )
        .size(14)
        .color(pal().text_secondary);
        let actors = self.audit_actors();
        let actor = actors
            .iter()
            .find(|w| w.id == draft.actor)
            .cloned()
            .or_else(|| actors.first().cloned());
        let who = pick_list(actors, actor, |w: Who| msg(Input::Actor(w.id)))
            .text_size(14)
            .padding([6, 10])
            .width(220)
            .style(picker_style)
            .menu_style(menu_style);
        let what = pick_list(Filter::ALL, Some(draft.filter), |f| msg(Input::Filter(f)))
            .text_size(14)
            .padding([6, 10])
            .width(240)
            .style(picker_style)
            .menu_style(menu_style);
        let filters = row![
            column![label("FILTER BY USER"), who].spacing(6),
            column![label("FILTER BY ACTION"), what].spacing(6),
        ]
        .spacing(16);
        let loading = self.audit_log_loading();
        let entries = self.audit_entries();
        let mut list = Column::new().spacing(8);
        if entries.is_empty() {
            list = list.push(caption(if loading || !draft.log.started() {
                "Loading…"
            } else if draft.actor.is_some() || draft.filter != Filter::All {
                "No entries match. Older history may have some: load it below."
            } else {
                "Nothing yet."
            }));
        }
        for e in entries {
            list = list.push(self.audit_row(e));
        }
        let failed: Vec<String> = draft
            .log
            .failed()
            .map(|room| self.audit_place(room))
            .collect();
        let failed: El = if failed.is_empty() {
            Space::new().into()
        } else {
            text(format!(
                "Couldn't read the history of {}.",
                failed.join(", ")
            ))
            .size(13)
            .color(pal().text_warning)
            .into()
        };
        let foot: El = if loading {
            caption("Loading…")
        } else if draft.log.more() {
            small_button("Load Older Entries", secondary, Some(msg(Input::More)))
        } else if draft.log.started() {
            caption(
                "That's as far back as this account can read: Matrix may hide history from \
                 before you joined.",
            )
        } else {
            Space::new().into()
        };
        column![intro, filters, failed, list, foot]
            .spacing(16)
            .into()
    }

    fn audit_row<'a>(&'a self, e: &'a crate::engine::space_settings::audit::Entry) -> El<'a> {
        let line = self.audit_line(e);
        let (glyph, tint) = mark(&e.action);
        let spans: Vec<Span<'a, crate::Msg, Font>> = line
            .parts
            .into_iter()
            .map(|(words, bold)| {
                if bold {
                    span(words).font(BOLD).color(pal().text_strong)
                } else {
                    span(words).color(pal().text_normal)
                }
            })
            .collect();
        let mut body = column![
            rich_text(spans).size(15).width(Fill),
            text(format!("{} · {}", self.audit_place(&e.room), when(e.ts)))
                .size(12)
                .color(pal().text_muted),
        ]
        .spacing(2)
        .width(Fill);
        for d in line.details {
            body = body.push(text(d).size(13).color(pal().text_secondary));
        }
        card(row![container(icon(glyph, 18., tint)).padding([2, 0]), body].spacing(12))
    }

    pub(in crate::view) fn bans_tab<'a>(&'a self, page: &'a Page) -> El<'a> {
        let draft = &page.audit;
        let intro = text(
            "People banned from the server or any of its channels. Matrix bans are per room: \
             Unban lifts a ban everywhere your role allows. Everyone in the server can see who \
             is banned.",
        )
        .size(14)
        .color(pal().text_secondary);
        let people = self.audit_people(true);
        let mut list = column![label_owned(format!("BANS — {}", people.len()))].spacing(8);
        if draft.roster.is_none() {
            list = list.push(caption(if draft.roster_failed {
                "Couldn't load the server's bans."
            } else {
                "Loading…"
            }));
        } else if people.is_empty() {
            list = list.push(caption("Nobody is banned."));
        }
        let writing = self.audit_writing();
        for p in &people {
            list = list.push(self.listed_row(&page.space, p, true, writing));
        }
        column![intro, self.roster_problem(page), list]
            .spacing(16)
            .into()
    }

    /// The rooms a roster couldn't read, or an empty slot.
    fn roster_problem<'a>(&'a self, page: &'a Page) -> El<'a> {
        let failed: Vec<String> = page
            .audit
            .roster
            .iter()
            .flat_map(|r| &r.failed)
            .map(|room| self.audit_place(room))
            .collect();
        if failed.is_empty() {
            Space::new().into()
        } else {
            text(format!(
                "Couldn't read the members of {}.",
                failed.join(", ")
            ))
            .size(13)
            .color(pal().text_warning)
            .into()
        }
    }

    fn listed_row<'a>(
        &'a self,
        space: &'a str,
        p: &Person<'a>,
        banned: bool,
        writing: bool,
    ) -> El<'a> {
        let name = self.audit_name(space, p.user, p.name);
        let first = p.first();
        let places: Vec<String> = p.rooms.iter().map(|l| self.audit_place(&l.room)).collect();
        let by = self.audit_name(&first.room, &first.sender, "");
        let what = if banned { "Banned from" } else { "Invited to" };
        let mut info = column![
            row![
                text(name).size(15).font(BOLD).color(pal().text_strong),
                text(p.user.to_owned()).size(13).color(pal().text_muted),
            ]
            .spacing(8)
            .align_y(Center),
            text(format!(
                "{what} {} · by {by} · {}",
                places.join(", "),
                when(first.ts)
            ))
            .size(13)
            .color(pal().text_secondary),
        ]
        .spacing(2)
        .width(Fill);
        let reasons: Vec<&str> = p
            .rooms
            .iter()
            .map(|l| l.reason.as_str())
            .filter(|r| !r.is_empty())
            .collect();
        if let Some(reason) = reasons.first() {
            info = info.push(
                text(format!("Reason: {reason}"))
                    .size(13)
                    .color(pal().text_normal),
            );
        }
        let rooms = self.audit_rooms(p, banned);
        let action: El = if rooms.is_empty() {
            Space::new().into()
        } else {
            let (words, style, input) = if banned {
                (
                    "Unban",
                    secondary as fn(&Theme, button::Status) -> button::Style,
                    Input::Unban(p.user.to_owned()),
                )
            } else {
                (
                    "Revoke",
                    danger as fn(&Theme, button::Status) -> button::Style,
                    Input::Uninvite(p.user.to_owned()),
                )
            };
            small_button(words, style, (!writing).then(|| msg(input)))
        };
        card(row![info, action].spacing(12).align_y(Center))
    }

    pub(in crate::view) fn invites_tab<'a>(&'a self, page: &'a Page) -> El<'a> {
        let space = &page.space;
        let draft = &page.audit;
        let may = self.may_address(space);
        let writing = self.audit_writing();
        let addresses = draft.roster.as_ref().map(|r| &r.addresses);
        let intro = text(
            "People join through the server's addresses, or by an invite. Matrix has no invite \
             links that expire or run out of uses: an address works until it's removed, and \
             removing it is how its link stops working.",
        )
        .size(14)
        .color(pal().text_secondary);
        let link = self.space_link(space, addresses);
        let rule = addresses.map(|a| a.join_rule.as_str()).unwrap_or_default();
        let link_row = row![
            container(text(link.clone()).size(15).color(pal().text_normal))
                .padding(10)
                .width(Fill)
                .style(|_| container::Style {
                    background: Some(pal().bg_tertiary.into()),
                    border: Border {
                        color: pal().border,
                        width: 1.,
                        radius: 4.0.into(),
                    },
                    ..Default::default()
                }),
            small_button("Copy", primary, Some(msg(Input::Copy(link)))),
        ]
        .spacing(8)
        .align_y(Center);
        let rule_line = row![
            icon(
                if rule == "public" {
                    Icon::Members
                } else {
                    Icon::Lock
                },
                14.,
                pal().text_secondary
            ),
            text(if addresses.is_some() {
                join_rule_label(rule)
            } else {
                ""
            })
            .size(13)
            .color(pal().text_secondary)
        ]
        .spacing(6)
        .align_y(Center);
        let server = self.address_server();
        let add: El = if may {
            let valid = crate::audit::valid_local(&draft.address);
            row![
                text("#").size(16).color(pal().text_secondary),
                edit_input("your-server", &draft.address)
                    .id(ADDRESS_FIELD)
                    .on_input(|v| msg(Input::Address(v)))
                    .on_submit(msg(Input::AddAddress))
                    .size(15)
                    .padding(8)
                    .width(Fill)
                    .style(input_style),
                text(format!(":{server}"))
                    .size(16)
                    .color(pal().text_secondary),
                small_button(
                    "Add Address",
                    secondary,
                    (valid && !writing).then(|| msg(Input::AddAddress))
                ),
            ]
            .spacing(6)
            .align_y(Center)
            .into()
        } else {
            Space::new().into()
        };
        let add_hint: El = if may {
            caption_owned(format!(
                "Up to {ADDRESS_LIMIT} letters, numbers, dots, dashes or underscores, on your \
                 homeserver ({server})."
            ))
        } else {
            Space::new().into()
        };
        let mut list = Column::new().spacing(6);
        match addresses {
            None => {
                list = list.push(caption(if draft.roster_failed {
                    "Couldn't load the server's addresses."
                } else {
                    "Loading…"
                }))
            }
            Some(a) if a.all().is_empty() => {
                list = list.push(caption(
                    "No addresses yet: the link above uses the server's room ID, which works \
                     but is hard to share.",
                ))
            }
            Some(a) => {
                for alias in a.all() {
                    list = list.push(self.address_row(a, alias, may && !writing, server));
                }
            }
        }
        let addresses_section =
            column![label("ADDRESSES"), rule_line, link_row, add, add_hint, list].spacing(10);

        let people = self.audit_people(false);
        let mut invites =
            column![label_owned(format!("PENDING INVITES — {}", people.len()))].spacing(8);
        if draft.roster.is_some() && people.is_empty() {
            invites = invites.push(caption("No invites are waiting."));
        }
        for p in &people {
            invites = invites.push(self.listed_row(space, p, false, writing));
        }
        column![
            intro,
            self.roster_problem(page),
            addresses_section,
            line_rule(pal().border),
            invites
        ]
        .spacing(16)
        .into()
    }

    fn address_row<'a>(
        &'a self,
        a: &crate::engine::space_settings::audit::Addresses,
        alias: &str,
        editable: bool,
        server: &str,
    ) -> El<'a> {
        let main = a.main.as_deref() == Some(alias);
        let tag = if main {
            "Main address"
        } else if a.published(alias) {
            "Published"
        } else {
            "Only in this homeserver's directory"
        };
        let ours = alias.rsplit_once(':').is_some_and(|(_, s)| s == server);
        let mut actions = row![
            button(text("Copy Link").size(13))
                .padding([4, 8])
                .style(plain(pal().text_secondary, pal().text_active))
                .on_press(msg(Input::Copy(address_link(alias))))
        ]
        .spacing(4)
        .align_y(Center);
        if editable && !main {
            actions = actions.push(
                button(text("Make Main").size(13))
                    .padding([4, 8])
                    .style(plain(pal().text_secondary, pal().text_active))
                    .on_press(msg(Input::MainAddress(alias.to_owned()))),
            );
        }
        if editable {
            actions = actions.push(
                button(text("Remove").size(13))
                    .padding([4, 8])
                    .style(plain(pal().text_secondary, pal().danger))
                    .on_press(msg(Input::RemoveAddress(alias.to_owned()))),
            );
        }
        let second = if ours {
            tag.to_owned()
        } else {
            format!("{tag} · on another homeserver")
        };
        card(
            row![
                column![
                    text(alias.to_owned())
                        .size(15)
                        .font(BOLD)
                        .color(pal().text_strong),
                    text(second).size(12).color(pal().text_muted),
                ]
                .spacing(2)
                .width(Fill),
                actions
            ]
            .spacing(12)
            .align_y(Center),
        )
    }
}
