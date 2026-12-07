//! Custom emoji and stickers (emotes.rs) on screen: their pictures, the
//! packs' sections in the emoji pickers, the composer's sticker picker, and
//! User Settings' Emoji page for your personal pack.
mod sticker;

use super::{
    App, BOLD, El, Icon, Msg, icon, icon_button, scroll_style, surface, thin_scrollbar, with_tip,
};
use crate::palette::pal;
use crate::{
    emotes::{FOUND, Input},
    engine::{
        packs::{Image, Pack},
        space_settings::PackAt,
    },
    preview::Picture,
    server_settings::{Editor, pack_images},
};
use iced::{
    Alignment::Center,
    Border, Fill, Length,
    widget::{
        Column, Row, Space, button, checkbox, column, container, image, row, scrollable, text,
        tooltip,
    },
};

/// A custom emoji's picture at `size`, animated if it moves (pausing off
/// screen, view/animated.rs), or room for it until it's here.
pub(super) fn emote_picture<'a>(picture: Option<&Picture>, size: f32) -> El<'a> {
    match picture {
        Some(Picture::Moving(frames)) => super::animated::animated(frames.clone())
            .width(size)
            .height(size)
            .into(),
        Some(Picture::Still(handle)) => image(handle.clone())
            .width(size)
            .height(size)
            .content_fit(iced::ContentFit::Contain)
            .into(),
        None => Space::new().width(size).height(size).into(),
    }
}

impl App {
    /// A custom emoji's picture at `size`, or room for it until it's here.
    pub(super) fn emote_image<'a>(&'a self, url: &str, size: f32) -> El<'a> {
        emote_picture(self.emotes.picture(url), size)
    }

    /// User Settings' Emoji page: your personal pack, edited as a server's
    /// is (server_settings.rs).
    pub(super) fn personal_emoji_page(&self) -> Column<'_, Msg> {
        let personal = &self.server_settings.personal;
        let at = PackAt::Account;
        let may = self.may_edit_pack(&at);
        let ready = may && !self.personal_saving() && !self.personal_picking();
        let note: El = match (&personal.note, personal.load_failed) {
            (Some(n), _) => text(&n.text)
                .size(14)
                .color(if n.problem {
                    pal().text_warning
                } else {
                    pal().positive
                })
                .into(),
            (None, true) => text("Couldn't read your pack. Check your connection.")
                .size(14)
                .color(pal().text_warning)
                .into(),
            (None, false) => Space::new().into(),
        };
        let mut page = column![
            text("Your Emoji")
                .size(20)
                .font(BOLD)
                .color(pal().text_strong),
            text(
                "Custom emoji and stickers of your own, in your pickers in every room. Others \
                 see what you send as the picture where their client reads image packs, and as \
                 its :shortcode: elsewhere."
            )
            .size(14)
            .color(pal().text_secondary),
            container(
                row![
                    icon(Icon::Smile, 16., pal().text_secondary),
                    text(
                        "Kept in your account data as Cinny keeps a personal pack \
                         (im.ponies.user_emotes), so Cinny, FluffyChat and Nheko show it in \
                         their pickers too. Element doesn't: the Matrix spec has no personal \
                         packs."
                    )
                    .size(14)
                    .color(pal().text_secondary)
                ]
                .spacing(8)
                .align_y(Center),
            )
            .padding(12)
            .width(Fill)
            .style(|_| surface(pal().bg_secondary, 6.)),
            note,
        ]
        .spacing(16);
        let Some(docs) = &personal.docs else {
            if !personal.load_failed {
                page = page.push(text("Loading…").size(12).color(pal().text_muted));
            }
            return page;
        };
        if may {
            page = page.push(super::server_settings::upload_buttons(at.clone(), ready));
        }
        if docs.is_empty() {
            return page.push(
                text("You have no emoji of your own yet. Upload one to start your pack.")
                    .size(16)
                    .font(BOLD)
                    .color(pal().text_strong),
            );
        }
        for doc in docs {
            let pack = pack_images(None, doc);
            let title = if pack.name.trim().is_empty() {
                "Your emoji".to_owned()
            } else {
                pack.name.clone()
            };
            page = page.push(self.pack_list(
                &title,
                &pack,
                &at,
                personal.rename.as_ref(),
                Editor::Personal,
                ready,
            ));
        }
        page
    }

    /// The image packs' emoji for a picker in `room`: by pack, each with
    /// Use everywhere for a room's pack, or what `query` finds. `pick` is
    /// what a click does and `active` marks one, as our own reactions are.
    /// None when there's nothing to show.
    pub(super) fn emote_sections<'a>(
        &'a self,
        room: &str,
        query: &str,
        pick: impl Fn(&Image) -> Option<Msg>,
        active: impl Fn(&Image) -> bool,
    ) -> Option<El<'a>> {
        let cell = |image: &'a Image| {
            let on = active(image);
            with_tip(
                button(self.emote_image(&image.url, 28.))
                    .padding(4)
                    .on_press_maybe(pick(image))
                    .style(move |_, s| button::Style {
                        background: (on || s == button::Status::Hovered)
                            .then(|| pal().selected.into()),
                        border: Border::default().rounded(6),
                        ..Default::default()
                    }),
                format!(":{}:", image.shortcode),
                tooltip::Position::Top,
            )
        };
        let query = query.trim();
        let body: El = if !query.is_empty() {
            let found = self.emote_search(room, query, FOUND);
            if found.is_empty() {
                return None;
            }
            Row::with_children(found.into_iter().map(|(_, i)| cell(i)))
                .spacing(2)
                .wrap()
                .into()
        } else {
            let mut sections = Column::new().spacing(8);
            let mut seen = std::collections::BTreeSet::new();
            let mut any = false;
            for pack in self.room_packs(room) {
                let images: Vec<&Image> = pack
                    .images
                    .iter()
                    .filter(|i| i.emoticon && seen.insert(i.shortcode.as_str()))
                    .collect();
                if images.is_empty() {
                    continue;
                }
                any = true;
                sections = sections.push(
                    column![
                        self.pack_header(pack),
                        Row::with_children(images.into_iter().map(cell))
                            .spacing(2)
                            .wrap()
                    ]
                    .spacing(4),
                );
            }
            if !any {
                return None;
            }
            scrollable(sections)
                .direction(thin_scrollbar())
                .style(scroll_style(None))
                .height(Length::Shrink)
                .into()
        };
        Some(container(body).max_height(240).into())
    }

    /// A pack's name, and for a room's pack whether you use it everywhere.
    fn pack_header<'a>(&'a self, pack: &'a Pack) -> El<'a> {
        let mut header = row![
            text(pack.name.to_uppercase())
                .size(12)
                .font(BOLD)
                .color(pal().text_muted)
                .width(Fill)
        ]
        .spacing(8)
        .align_y(Center);
        if let Some(room) = &pack.room {
            let on = self
                .emotes
                .packs
                .everywhere
                .contains(&(room.clone(), pack.key.clone()));
            let (room, key) = (room.clone(), pack.key.clone());
            header = header.push(
                checkbox(on)
                    .label("Use everywhere")
                    .size(14)
                    .text_size(12)
                    .on_toggle_maybe(
                        (self.verified && self.connected && !self.pack_pending()).then_some(
                            move |on| {
                                Msg::Emote(Input::Everywhere {
                                    room: room.clone(),
                                    key: key.clone(),
                                    on,
                                })
                            },
                        ),
                    ),
            );
        }
        header.into()
    }

    /// The composer's sticker button, with its picker over the composer.
    pub(super) fn sticker_button(&self, restricted: bool) -> El<'_> {
        let open = self.emotes.stickers;
        super::popover::popover(
            icon_button(
                Icon::Sticker,
                "Stickers",
                open,
                (!restricted && self.can_send_sticker())
                    .then_some(Msg::Emote(Input::ToggleStickers)),
                tooltip::Position::Top,
            ),
            open.then(|| self.sticker_picker()),
            super::popover::Place::Below,
            Msg::Emote(Input::CloseStickers),
        )
    }

    /// Stickers by pack; a click sends one.
    fn sticker_picker(&self) -> El<'_> {
        let packs = self.room_stickers(&self.selected);
        let body: El = if packs.is_empty() {
            text(
                "No stickers here yet. They come from image packs in this room, its \
                 space, your account, or packs you use everywhere.",
            )
            .size(13)
            .color(pal().text_muted)
            .into()
        } else {
            let mut sections = Column::new().spacing(10);
            for (pack, images) in packs {
                sections = sections.push(
                    column![
                        self.pack_header(pack),
                        Row::with_children(images.into_iter().map(|image| {
                            with_tip(
                                sticker::Gesture::Tile(image).over(
                                    button(self.emote_image(&image.url, 72.))
                                        .padding(4)
                                        .on_press(Msg::Emote(Input::Sticker(image.clone())))
                                        .style(|_, s| button::Style {
                                            background: (s == button::Status::Hovered)
                                                .then(|| pal().selected.into()),
                                            border: Border::default().rounded(8),
                                            ..Default::default()
                                        }),
                                ),
                                sticker_label(image),
                                tooltip::Position::Top,
                            )
                        }))
                        .spacing(4)
                        .wrap()
                    ]
                    .spacing(6),
                );
            }
            scrollable(sections)
                .direction(thin_scrollbar())
                .style(scroll_style(None))
                .height(Length::Shrink)
                .into()
        };
        let grid = container(
            column![
                text("STICKERS").size(12).font(BOLD).color(pal().text_muted),
                body
            ]
            .spacing(8),
        )
        .padding(10)
        .max_height(360);
        let body = if let Some(image) = &self.emotes.sticker_preview {
            let preview = container(
                column![
                    self.emote_image(&image.url, 200.),
                    text(sticker_label(image)).size(14).color(pal().text_strong),
                ]
                .spacing(8)
                .align_x(Center),
            )
            .padding(12)
            .center_x(Fill)
            .style(|_| surface(pal().bg_floating, 8.));
            iced::widget::stack![sticker::Gesture::Preview.over(preview)].push_under(grid)
        } else {
            iced::widget::stack![grid]
        };
        container(body)
            .width(360)
            .max_height(360)
            .style(|_| iced::widget::container::Style {
                border: Border {
                    color: pal().border,
                    width: 1.,
                    radius: 8.0.into(),
                },
                ..surface(pal().bg_floating, 8.)
            })
            .into()
    }
}

fn sticker_label(image: &Image) -> String {
    image
        .body
        .clone()
        .filter(|b| !b.trim().is_empty())
        .unwrap_or_else(|| format!(":{}:", image.shortcode))
}
