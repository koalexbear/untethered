//! Server Settings (server_settings.rs) on screen: Discord's layout, with
//! the tabs on the left, the page on the right, Escape to close, and the
//! unsaved-changes bar at the foot.
//!
//! Every slot of a page is emitted whether or not it shows anything, so a
//! note appearing never moves a text field (Iced keeps state by position).
mod audit;
mod roles;

use super::{
    App, BOLD, El, Icon, Msg, face, icon, icon_button, input_style, label, line_rule, plain,
    primary, scroll_style, surface, thin_scrollbar, with_tip,
};
use crate::engine::packs::ROOM_PACK;
use crate::palette::pal;
use crate::view::text_field::edit_input;
use crate::{
    engine::{
        packs::Pack,
        space_settings::{PackAt, PackDoc, Picture as Kind, Usage},
    },
    rooms::Room,
    server_settings::{
        ChannelPacks, Editor, Field, Input, Page, Rename, Tab, Target, picture_type,
        settings_pack_name,
    },
};
use iced::{
    Alignment::Center,
    Border, Color, Fill, Length, Padding, Theme,
    widget::{
        Column, Space, button, column, container, image, opaque, row, scrollable, text, tooltip,
    },
};

fn msg(input: Input) -> Msg {
    Msg::ServerSettings(input)
}

fn caption(s: &str) -> El<'_> {
    text(s).size(12).color(pal().text_muted).into()
}

/// A value this account can't change, where its field would be.
fn value_box(value: &str, empty: &'static str) -> El<'static> {
    let shown = if value.trim().is_empty() {
        text(empty).size(16).color(pal().text_muted)
    } else {
        text(value.to_owned()).size(16).color(pal().text_normal)
    };
    container(shown)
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
        })
        .into()
}

fn secondary(_: &Theme, s: button::Status) -> button::Style {
    button::Style {
        background: Some(
            match s {
                button::Status::Hovered | button::Status::Pressed => pal().button_secondary_hover,
                button::Status::Disabled => pal().button_secondary_disabled,
                button::Status::Active => pal().button_secondary,
            }
            .into(),
        ),
        text_color: if s == button::Status::Disabled {
            pal().text_muted
        } else {
            Color::WHITE
        },
        border: Border::default().rounded(4),
        ..Default::default()
    }
}

fn small_button<'a>(
    label: &'a str,
    style: fn(&Theme, button::Status) -> button::Style,
    on: Option<Msg>,
) -> El<'a> {
    button(text(label).size(14).font(BOLD))
        .padding([8, 16])
        .style(style)
        .on_press_maybe(on)
        .into()
}

/// Upload Emoji and Upload Sticker for the pack at `at`, and what they
/// take.
pub(super) fn upload_buttons<'a>(at: PackAt, ready: bool) -> El<'a> {
    column![
        row![
            small_button(
                "Upload Emoji",
                primary,
                ready.then(|| msg(Input::Pick(Target::Image(at.clone(), Usage::Emoticon))))
            ),
            small_button(
                "Upload Sticker",
                secondary,
                ready.then(|| msg(Input::Pick(Target::Image(at, Usage::Sticker))))
            ),
        ]
        .spacing(12),
        caption(
            "PNG, JPEG, GIF or WebP, up to 1 MiB and 1024 × 1024. For stickers, you can also \
             choose a WebM up to 10 seconds and 16 MiB. The file's name becomes its shortcode; \
             click a name to change it."
        ),
    ]
    .spacing(8)
    .into()
}

fn heading(title: &str) -> El<'_> {
    text(title)
        .size(20)
        .font(BOLD)
        .color(pal().text_strong)
        .into()
}

// The thumbnail is 32 px. Leave the remaining space for the shortcode,
// including when the settings window is at its minimum width.
const PACK_IMAGE_COLUMN: u32 = 40;

/// One choice of a segmented control.
pub(super) fn segment(label: &'static str, chosen: bool, on: Option<Msg>) -> El<'static> {
    button(text(label).size(13).font(BOLD))
        .padding([4, 10])
        .on_press_maybe(on)
        .style(move |_, s| button::Style {
            background: Some(
                if chosen {
                    pal().accent
                } else if s == button::Status::Hovered {
                    pal().hover
                } else {
                    Color::TRANSPARENT
                }
                .into(),
            ),
            text_color: if chosen {
                Color::WHITE
            } else if s == button::Status::Disabled {
                pal().text_muted
            } else {
                pal().text_secondary
            },
            border: Border::default().rounded(3),
            ..Default::default()
        })
        .into()
}

impl App {
    /// The page over the whole window, or None while it's closed.
    pub(super) fn server_settings_view(&self) -> Option<El<'_>> {
        let page = self.server_settings.page.as_ref()?;
        let space = self.live.list.get(&page.space).filter(|r| r.space)?;
        let mut nav = column![
            container(
                text(self.settings_value(Field::Name).to_uppercase())
                    .size(12)
                    .font(BOLD)
                    .color(pal().text_muted)
                    .wrapping(text::Wrapping::None)
            )
            .padding([6, 10])
        ]
        .spacing(2)
        .width(218);
        for tab in [
            Tab::Overview,
            Tab::Emoji,
            Tab::Channels,
            Tab::Roles,
            Tab::Invites,
            Tab::AuditLog,
            Tab::Bans,
        ] {
            if tab == Tab::AuditLog {
                nav = nav.push(
                    container(
                        text("MODERATION")
                            .size(12)
                            .font(BOLD)
                            .color(pal().text_muted),
                    )
                    .padding(Padding {
                        top: 16.,
                        right: 10.,
                        bottom: 6.,
                        left: 10.,
                    }),
                );
            }
            let active = page.tab == tab;
            nav = nav.push(
                button(text(tab.label()).size(16))
                    .width(Fill)
                    .padding([6, 10])
                    .on_press(msg(Input::Tab(tab)))
                    .style(move |_, s| button::Style {
                        background: Some(
                            if active {
                                pal().selected
                            } else if s == button::Status::Hovered {
                                pal().hover
                            } else {
                                Color::TRANSPARENT
                            }
                            .into(),
                        ),
                        text_color: if active {
                            pal().text_strong
                        } else {
                            pal().text_secondary
                        },
                        border: Border::default().rounded(4),
                        ..Default::default()
                    }),
            );
        }
        let left = container(nav)
            .width(Length::FillPortion(1))
            .height(Fill)
            .align_x(iced::alignment::Horizontal::Right)
            .padding(Padding {
                top: 60.,
                right: 8.,
                bottom: 20.,
                left: 20.,
            })
            .style(|_| surface(pal().bg_secondary, 0.));

        let body = match page.tab {
            Tab::Overview => self.overview(page, space),
            Tab::Emoji => self.emoji_tab(page),
            Tab::Channels => self.channels_tab(page),
            Tab::Roles => self.roles_tab(page),
            Tab::Invites => self.invites_tab(page),
            Tab::AuditLog => self.audit_log_tab(page),
            Tab::Bans => self.bans_tab(page),
        };
        // Fixed slots: the title, the read-only notice and the last note.
        let notice: El = if self.settings_read_only(page) {
            container(
                row![
                    icon(Icon::Lock, 16., pal().text_secondary),
                    text(
                        "You can view these settings. Changing them needs a role with more \
                         power in this server."
                    )
                    .size(14)
                    .color(pal().text_secondary)
                ]
                .spacing(8)
                .align_y(Center),
            )
            .padding(12)
            .width(Fill)
            .style(|_| surface(pal().bg_secondary, 6.))
            .into()
        } else {
            Space::new().into()
        };
        let note: El = match (&page.note, page.load_failed) {
            (Some(n), _) => text(&n.text)
                .size(14)
                .color(if n.problem {
                    pal().text_warning
                } else {
                    pal().positive
                })
                .into(),
            (None, true) => text("Couldn't load this server's settings. Showing what has synced.")
                .size(14)
                .color(pal().text_warning)
                .into(),
            (None, false) => Space::new().into(),
        };
        let content = column![
            heading(page.tab.title()),
            column![notice, note].spacing(8),
            body
        ]
        .spacing(16)
        .max_width(740);
        let close = column![
            with_tip(
                button(container(icon(Icon::Close, 18., pal().icon)).center(36))
                    .padding(0)
                    .on_press(msg(Input::Close))
                    .style(|_, s| button::Style {
                        background: (s == button::Status::Hovered).then(|| pal().hover.into()),
                        border: Border {
                            color: if s == button::Status::Hovered {
                                pal().text_normal
                            } else {
                                pal().icon
                            },
                            width: 2.,
                            radius: 18.0.into(),
                        },
                        ..Default::default()
                    }),
                "Close",
                tooltip::Position::Bottom
            ),
            text("ESC").size(13).font(BOLD).color(pal().text_muted)
        ]
        .spacing(8)
        .align_x(Center);
        let main = row![
            scrollable(container(content).padding(Padding {
                top: 60.,
                right: 20.,
                bottom: 40.,
                left: 40.,
            }))
            .direction(thin_scrollbar())
            .style(scroll_style(None))
            .width(Fill)
            .height(Fill),
            container(close).padding(Padding {
                top: 60.,
                right: 21.,
                ..Padding::ZERO
            })
        ]
        .height(Fill);
        let right = container(column![main, self.unsaved_bar()].height(Fill))
            .width(Length::FillPortion(2))
            .height(Fill)
            .style(|_| surface(pal().bg_primary, 0.));
        // A background of its own: the halves' fractional widths can leave
        // a pixel between them, where the screen below would show.
        Some(opaque(
            container(row![left, right].height(Fill))
                .width(Fill)
                .height(Fill)
                .style(|_| surface(pal().bg_secondary, 0.)),
        ))
    }

    /// Nothing on this tab can be changed by this account.
    fn settings_read_only(&self, page: &Page) -> bool {
        let space = &page.space;
        match page.tab {
            Tab::Overview => ![
                "m.room.name",
                "m.room.topic",
                picture_type(Kind::Icon),
                picture_type(Kind::Banner),
            ]
            .iter()
            .any(|kind| self.may_set(space, kind)),
            Tab::Emoji => match self.settings_pack() {
                Some(at) => !self.may_edit_pack(&at),
                None => true,
            },
            Tab::Channels => match &page.channel {
                Some(channel) => match self.new_image_pack(&channel.room) {
                    Some(at) => !self.may_edit_pack(&at),
                    None => true,
                },
                None => !self.settings_channels(space).iter().any(|room| {
                    self.may_set(room, "m.room.name")
                        || self.may_set(room, "m.room.topic")
                        || self.may_set(room, ROOM_PACK)
                }),
            },
            Tab::Roles => self.roles_read_only(space),
            Tab::Invites => self.invites_read_only(space),
            // Nothing there changes anything, for anyone.
            Tab::AuditLog => false,
            Tab::Bans => self.bans_read_only(space),
        }
    }

    /// Discord's "Careful — you have unsaved changes!" bar; an empty slot
    /// while there are none.
    fn unsaved_bar(&self) -> El<'_> {
        if !self.settings_unsaved() {
            return Space::new().into();
        }
        let saving = self.settings_saving();
        let save = button(
            text(if saving { "Saving…" } else { "Save Changes" })
                .size(14)
                .font(BOLD),
        )
        .padding([8, 16])
        .on_press_maybe((!saving && self.settings_valid()).then_some(msg(Input::Save)))
        .style(|_, s| button::Style {
            background: Some(
                match s {
                    button::Status::Hovered | button::Status::Pressed => pal().button_save_hover,
                    button::Status::Disabled => pal().button_secondary_disabled,
                    button::Status::Active => pal().positive,
                }
                .into(),
            ),
            text_color: Color::WHITE,
            border: Border::default().rounded(4),
            ..Default::default()
        });
        let reset = button(text("Reset").size(14))
            .padding([8, 12])
            .style(plain(pal().text_normal, pal().text_active))
            .on_press_maybe((!saving).then_some(msg(Input::Reset)));
        let words = if self.settings_valid() {
            "Careful — you have unsaved changes!"
        } else {
            "A name can't be empty."
        };
        container(
            container(
                row![
                    text(words).size(14).color(pal().text_normal).width(Fill),
                    reset,
                    save
                ]
                .spacing(8)
                .align_y(Center),
            )
            .padding([10, 16])
            .max_width(700)
            .style(|_| surface(pal().bg_floating, 6.)),
        )
        .padding(Padding {
            top: 0.,
            right: 40.,
            bottom: 20.,
            left: 40.,
        })
        .width(Fill)
        .into()
    }

    fn overview<'a>(&'a self, page: &'a Page, space: &'a Room) -> El<'a> {
        let id = &page.space;
        let saving = self.settings_saving();
        let picking = self.settings_picking();
        let name = self.settings_value(Field::Name);
        let may_icon = self.may_set(id, picture_type(Kind::Icon));
        let may_banner = self.may_set(id, picture_type(Kind::Banner));
        let icon_url = self.settings_icon();
        let picture = self.avatars.get(icon_url);
        let ready = !saving && !picking;
        let mut icon_controls = column![].spacing(8).align_x(Center);
        if may_icon {
            icon_controls = icon_controls.push(small_button(
                "Upload Image",
                secondary,
                ready.then(|| msg(Input::Pick(Target::Picture(Kind::Icon)))),
            ));
            if icon_url.is_some() {
                icon_controls = icon_controls.push(
                    button(text("Remove").size(14))
                        .padding([2, 4])
                        .style(plain(pal().text_secondary, pal().text_active))
                        .on_press_maybe(ready.then(|| msg(Input::RemovePicture(Kind::Icon)))),
                );
            }
        }
        let icon_column = column![face(&name, picture, 100.), icon_controls]
            .spacing(12)
            .align_x(Center)
            .width(140);
        let name_field: El = if self.may_set(id, "m.room.name") {
            edit_input("Server name", &name)
                .id("server-name")
                .on_input_maybe((!saving).then_some(|v| msg(Input::Name(v))))
                .size(16)
                .padding(10)
                .style(input_style)
                .into()
        } else {
            value_box(&name, "No name")
        };
        let topic = self.settings_value(Field::Topic);
        let topic_field: El = if self.may_set(id, "m.room.topic") {
            edit_input("What this server is about", &topic)
                .id("server-topic")
                .on_input_maybe((!saving).then_some(|v| msg(Input::Topic(v))))
                .size(16)
                .padding(10)
                .style(input_style)
                .into()
        } else {
            value_box(&topic, "No topic")
        };
        let fields = column![
            column![label("SERVER NAME"), name_field].spacing(8),
            column![
                label("TOPIC"),
                topic_field,
                caption("Every Matrix client shows this as the space's topic.")
            ]
            .spacing(8),
        ]
        .spacing(20)
        .width(Fill);
        let icon_hint = column![
            text("Server icon")
                .size(16)
                .font(BOLD)
                .color(pal().text_strong),
            caption(if may_icon {
                "We recommend an image of at least 512 × 512."
            } else {
                "The space's picture in every Matrix client."
            }),
        ]
        .spacing(4);

        // The banner: Untethered's own state event.
        let banner_url = page.snapshot.as_ref().and_then(|s| s.banner.as_deref());
        let preview: El = match banner_url
            .and_then(|u| self.server_settings.picture(u))
            .map(crate::preview::Picture::still)
        {
            // In a layer of its box: tiny-skia ignores a covering
            // picture's own clip (view/zoom.rs).
            Some(handle) => super::zoom::layered(
                image(handle.clone())
                    .width(Fill)
                    .height(Fill)
                    .content_fit(iced::ContentFit::Cover)
                    .border_radius(8.),
            ),
            None => container(
                text(if banner_url.is_some() {
                    "Loading…"
                } else {
                    "No banner"
                })
                .size(14)
                .color(pal().text_muted),
            )
            .center(Fill)
            .into(),
        };
        let mut banner_controls = row![].spacing(12).align_y(Center);
        if may_banner {
            banner_controls = banner_controls.push(small_button(
                "Upload Banner",
                secondary,
                ready.then(|| msg(Input::Pick(Target::Picture(Kind::Banner)))),
            ));
            if banner_url.is_some() {
                banner_controls = banner_controls.push(
                    button(text("Remove").size(14))
                        .padding([2, 4])
                        .style(plain(pal().text_secondary, pal().text_active))
                        .on_press_maybe(ready.then(|| msg(Input::RemovePicture(Kind::Banner)))),
                );
            }
        }
        let banner = column![
            label("SERVER BANNER BACKGROUND"),
            caption(
                "Untethered only: other Matrix clients don't show banners. It shows at the top \
                 of the channel list here."
            ),
            container(preview)
                .width(330)
                .height(186)
                .style(|_| surface(pal().bg_secondary_alt, 8.)),
            banner_controls,
        ]
        .spacing(8);
        let _ = space;
        column![
            row![
                icon_column,
                column![icon_hint, fields].spacing(20).width(Fill)
            ]
            .spacing(24),
            line_rule(pal().border),
            banner,
        ]
        .spacing(24)
        .into()
    }

    fn emoji_tab<'a>(&'a self, page: &'a Page) -> El<'a> {
        let intro = text(
            "Custom emoji and stickers for everyone in this server, in the emoji and sticker \
             pickers here and in Matrix clients that read image packs (Cinny, FluffyChat, \
             Nheko). Other clients show the :shortcode:.",
        )
        .size(14)
        .color(pal().text_secondary);
        self.room_pack_editor(
            page,
            &page.space,
            intro.into(),
            page.snapshot.as_ref().map(|s| s.packs.as_slice()),
            page.load_failed,
            self.settings_value(Field::Name),
        )
    }

    /// A room's packs with their controls: the space's on the Emoji tab, a
    /// channel's on the Channels tab. `docs` is None until they're read;
    /// `fallback` names a pack without a name of its own.
    fn room_pack_editor<'a>(
        &'a self,
        page: &'a Page,
        room: &'a str,
        intro: El<'a>,
        docs: Option<&'a [PackDoc]>,
        load_failed: bool,
        fallback: String,
    ) -> El<'a> {
        let pack_saving = self.pack_saving();
        let picking = self.settings_picking();
        let target = self.new_image_pack(room);
        let may = target.as_ref().is_some_and(|at| self.may_edit_pack(at));
        let ready = !pack_saving && !picking;
        let space = room == page.space;
        let mut out = column![intro].spacing(20);
        let Some(docs) = docs else {
            out = out.push(caption(if load_failed {
                "Couldn't load the emoji."
            } else {
                "Loading…"
            }));
            return out.into();
        };
        if docs.is_empty() {
            return out
                .push(
                    column![
                        text(if space {
                            "This server has no emoji yet."
                        } else {
                            "This channel has no emoji of its own."
                        })
                        .size(16)
                        .font(BOLD)
                        .color(pal().text_strong),
                        if may {
                            small_button(
                                "Create Emoji Pack",
                                primary,
                                ready.then(|| msg(Input::CreatePack(room.to_owned()))),
                            )
                        } else {
                            caption("Someone with permission to manage emoji can add a pack.")
                        }
                    ]
                    .spacing(12),
                )
                .into();
        }
        if may && let Some(at) = target {
            out = out.push(upload_buttons(at, ready));
        }
        let several = docs.len() > 1;
        for doc in docs {
            let pack = crate::server_settings::pack_images(Some(room), doc);
            let at = PackAt::Room {
                room: room.to_owned(),
                pack: doc.pack.clone(),
            };
            let editable = self.may_edit_pack(&at) && ready;
            let mut title = settings_pack_name(&pack, &fallback);
            if !doc.pack.stable {
                title.push_str(" (Cinny's older format)");
            } else if several && !doc.pack.key.is_empty() {
                title = format!("{title} ({})", doc.pack.key);
            }
            out = out.push(self.pack_list(
                &title,
                &pack,
                &at,
                page.rename.as_ref(),
                Editor::Page,
                editable,
            ));
        }
        out.into()
    }

    /// One pack's images under its title, each with its controls when
    /// `editable`.
    pub(super) fn pack_list<'a>(
        &'a self,
        title: &str,
        pack: &Pack,
        at: &PackAt,
        rename: Option<&'a Rename>,
        editor: Editor,
        editable: bool,
    ) -> El<'a> {
        let mut rows = column![
            row![
                text(format!("{} — {}", title.to_uppercase(), pack.images.len()))
                    .size(12)
                    .font(BOLD)
                    .color(pal().text_muted)
                    .width(Fill),
            ],
            row![
                text("IMAGE")
                    .size(12)
                    .font(BOLD)
                    .color(pal().text_muted)
                    .width(PACK_IMAGE_COLUMN),
                text("NAME")
                    .size(12)
                    .font(BOLD)
                    .color(pal().text_muted)
                    .width(Fill),
                text("USE AS")
                    .size(12)
                    .font(BOLD)
                    .color(pal().text_muted)
                    .width(190),
                Space::new().width(32),
            ]
            .spacing(12),
            line_rule(pal().border),
        ]
        .spacing(8);
        if pack.images.is_empty() {
            rows = rows.push(caption("No images yet."));
        }
        for img in &pack.images {
            let renaming = rename.filter(|r| &r.at == at && r.from == img.shortcode);
            rows = rows.push(self.emoji_row(at, img, renaming, editor, editable));
        }
        rows.into()
    }

    fn emoji_row<'a>(
        &'a self,
        at: &PackAt,
        img: &crate::engine::packs::Image,
        renaming: Option<&'a Rename>,
        editor: Editor,
        editable: bool,
    ) -> El<'a> {
        let picture = super::emotes::emote_picture(self.server_settings.picture(&img.url), 32.);
        let field = match editor {
            Editor::Page => crate::server_settings::RENAME_FIELD,
            Editor::Personal => crate::server_settings::PERSONAL_RENAME_FIELD,
        };
        let name: El = match renaming {
            Some(r) => edit_input("shortcode", &r.input)
                .id(field)
                .on_input(move |v| msg(Input::Shortcode(editor, v)))
                .on_submit(msg(Input::SaveRename(editor)))
                .size(15)
                .padding([6, 8])
                .width(Fill)
                .style(input_style)
                .into(),
            None if editable => with_tip(
                button(
                    text(format!(":{}:", img.shortcode))
                        .size(15)
                        .wrapping(text::Wrapping::Glyph)
                        .color(pal().text_normal),
                )
                .padding([6, 8])
                .width(Fill)
                .on_press(msg(Input::Rename(at.clone(), img.shortcode.clone())))
                .style(|_, s| button::Style {
                    background: (s == button::Status::Hovered).then(|| pal().bg_tertiary.into()),
                    border: Border::default().rounded(4),
                    ..Default::default()
                }),
                "Rename",
                tooltip::Position::Top,
            ),
            None => container(
                text(format!(":{}:", img.shortcode))
                    .size(15)
                    .wrapping(text::Wrapping::Glyph)
                    .color(pal().text_normal),
            )
            .padding([6, 8])
            .into(),
        };
        let usage = Usage::from_flags(img.emoticon, img.sticker);
        let choose = |u: Usage| {
            (editable && u != usage)
                .then(|| msg(Input::Usage(at.clone(), img.shortcode.clone(), u)))
        };
        let usage_control: El = if editable {
            container(
                row![
                    segment("Emoji", usage == Usage::Emoticon, choose(Usage::Emoticon)),
                    segment("Sticker", usage == Usage::Sticker, choose(Usage::Sticker)),
                    segment("Both", usage == Usage::Both, choose(Usage::Both)),
                ]
                .spacing(2),
            )
            .padding(2)
            .style(|_| surface(pal().bg_tertiary, 4.))
            .into()
        } else {
            text(match usage {
                Usage::Emoticon => "Emoji",
                Usage::Sticker => "Sticker",
                Usage::Both => "Emoji and sticker",
            })
            .size(14)
            .color(pal().text_secondary)
            .into()
        };
        let delete: El = if editable {
            icon_button(
                Icon::Close,
                "Delete",
                false,
                Some(msg(Input::Delete(at.clone(), img.shortcode.clone()))),
                tooltip::Position::Left,
            )
        } else {
            Space::new().width(32).into()
        };
        row![
            container(picture).width(PACK_IMAGE_COLUMN),
            // Isolate the name's redraw from the thumbnail and usage
            // controls; tiny-skia can otherwise repaint only half the text.
            super::zoom::layered(container(name).width(Fill)),
            container(usage_control).width(190),
            container(delete).width(32),
        ]
        .spacing(12)
        .align_y(Center)
        .into()
    }

    fn channels_tab<'a>(&'a self, page: &'a Page) -> El<'a> {
        if let Some(channel) = &page.channel {
            return self.channel_packs(page, channel);
        }
        let id = &page.space;
        let saving = self.settings_saving();
        let reorder: El = if self.may_arrange(id) {
            small_button(
                "Reorder in the Channel List",
                secondary,
                Some(msg(Input::Reorder)),
            )
        } else {
            Space::new().into()
        };
        let mut out = column![
            column![
                text(
                    "Rename channels and set their topics. To reorder channels and categories, \
                     drag them in the channel list."
                )
                .size(14)
                .color(pal().text_secondary),
                reorder
            ]
            .spacing(12)
        ]
        .spacing(20);
        let store = self.rooms();
        let mut groups: Vec<(Option<&str>, Vec<&str>)> = store
            .groups
            .get(id)
            .into_iter()
            .flatten()
            .map(|g| {
                let title = g
                    .category
                    .then(|| store.list.get(&g.space).map(|r| r.name.as_str()))
                    .flatten();
                (title, g.channels.iter().map(|c| c.room.as_str()).collect())
            })
            .collect();
        if groups.iter().all(|(_, rooms)| rooms.is_empty()) {
            groups = vec![(None, self.settings_channels(id))];
        }
        for (title, rooms) in groups {
            if rooms.is_empty() {
                continue;
            }
            let mut list = Column::new().spacing(8);
            list = list.push(label_owned(
                title.map_or_else(|| "CHANNELS".to_owned(), str::to_uppercase),
            ));
            for room in rooms {
                let Some(r) = store.list.get(room) else {
                    continue;
                };
                list = list.push(self.channel_card(room, r, saving));
            }
            out = out.push(list);
        }
        out.into()
    }

    fn channel_card<'a>(&'a self, room: &'a str, r: &'a Room, saving: bool) -> El<'a> {
        let name = self.channel_value(room, Field::Name);
        let topic = self.channel_value(room, Field::Topic);
        let name_field: El = if self.may_set(room, "m.room.name") {
            edit_input("channel-name", &name)
                .on_input_maybe(
                    (!saving).then_some(move |v| msg(Input::ChannelName(room.to_owned(), v))),
                )
                .size(15)
                .padding(8)
                .style(input_style)
                .into()
        } else {
            value_box(&name, "No name")
        };
        let topic_field: El = if self.may_set(room, "m.room.topic") {
            edit_input("Let everyone know how to use this channel", &topic)
                .on_input_maybe(
                    (!saving).then_some(move |v| msg(Input::ChannelTopic(room.to_owned(), v))),
                )
                .size(15)
                .padding(8)
                .style(input_style)
                .into()
        } else {
            value_box(&topic, "No topic")
        };
        container(
            row![
                container(icon(
                    if r.voice { Icon::Speaker } else { Icon::Hash },
                    20.,
                    pal().icon
                ))
                .padding(Padding {
                    top: 26.,
                    ..Padding::ZERO
                }),
                column![
                    column![label("CHANNEL NAME"), name_field].spacing(6),
                    column![label("CHANNEL TOPIC"), topic_field].spacing(6),
                    self.channel_emoji_line(room),
                ]
                .spacing(12)
                .width(Fill)
            ]
            .spacing(12),
        )
        .padding(16)
        .width(Fill)
        .style(|_| surface(pal().bg_secondary, 8.))
        .into()
    }
}

impl App {
    /// A channel card's emoji: how many it has of its own, and the button
    /// that opens them.
    fn channel_emoji_line<'a>(&'a self, room: &'a str) -> El<'a> {
        let count: usize = self
            .emotes
            .packs
            .packs
            .iter()
            .filter(|p| p.room.as_deref() == Some(room))
            .map(|p| p.images.len())
            .sum();
        let words = match count {
            0 => "None of its own: the server's emoji serve it.".to_owned(),
            1 => "1 emoji or sticker only for this channel.".to_owned(),
            n => format!("{n} emoji and stickers only for this channel."),
        };
        let open = if self.may_set(room, ROOM_PACK) {
            "Edit Emoji"
        } else {
            "View Emoji"
        };
        let button = small_button(
            open,
            secondary,
            Some(msg(Input::ChannelPacks(Some(room.to_owned())))),
        );
        #[cfg(target_os = "linux")]
        let button = crate::qa_layout::tag(format!("channel-emoji:{room}"), "", open, button);
        row![
            column![label("CHANNEL EMOJI"), caption_owned(words)]
                .spacing(6)
                .width(Fill),
            button,
        ]
        .spacing(12)
        .align_y(Center)
        .into()
    }

    /// A channel's own packs, in place of the Channels tab's list.
    fn channel_packs<'a>(&'a self, page: &'a Page, channel: &'a ChannelPacks) -> El<'a> {
        let name = self
            .live
            .list
            .get(&channel.room)
            .map_or("", |r| r.name.as_str());
        let back = button(
            row![
                icon(Icon::ChevronLeft, 16., pal().text_secondary),
                text("Back to Channels").size(14)
            ]
            .spacing(4)
            .align_y(Center),
        )
        .padding([4, 8])
        .style(plain(pal().text_secondary, pal().text_normal))
        .on_press(msg(Input::ChannelPacks(None)));
        let intro = column![
            row![
                icon(Icon::Hash, 20., pal().icon),
                text(name).size(18).font(BOLD).color(pal().text_strong)
            ]
            .spacing(8)
            .align_y(Center),
            text(format!(
                "Emoji and stickers only for #{name}: its members find them in the pickers \
                 there, after the server's, and Cinny, FluffyChat and Nheko show them too. \
                 Discord has no channel emoji; for the whole server, use the Emoji tab."
            ))
            .size(14)
            .color(pal().text_secondary),
        ]
        .spacing(8);
        column![
            back,
            self.room_pack_editor(
                page,
                &channel.room,
                intro.into(),
                channel.docs.as_deref(),
                channel.load_failed,
                name.to_owned(),
            )
        ]
        .spacing(16)
        .into()
    }
}

fn caption_owned(s: String) -> El<'static> {
    text(s).size(12).color(pal().text_muted).into()
}

fn label_owned(s: String) -> El<'static> {
    text(s).font(BOLD).size(12).color(pal().text_muted).into()
}

impl App {
    /// The channel list's header with the open space's banner behind it,
    /// as Discord shows a server's banner; the header alone without one.
    pub(super) fn banner_head<'a>(&'a self, head: El<'a>) -> El<'a> {
        let Some(banner) = self.space_banner() else {
            return head;
        };
        iced::widget::stack![
            // In a layer of its box, as the preview.
            super::zoom::layered(
                image(banner.clone())
                    .width(Fill)
                    .height(BANNER_HEIGHT)
                    .content_fit(iced::ContentFit::Cover)
            ),
            container(head)
                .width(Fill)
                .height(48)
                .style(|_| container::Style {
                    background: Some(Color::from_rgba8(0, 0, 0, 0.45).into()),
                    ..Default::default()
                }),
        ]
        .height(BANNER_HEIGHT)
        .into()
    }
}

/// Discord's banner, 240 × 135 at the sidebar's width.
const BANNER_HEIGHT: f32 = 135.;
