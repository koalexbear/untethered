//! User Settings' Appearance, Notifications, Keybinds and Privacy pages
//! (ROADMAP S1; the settings are settings.rs). Privacy gathers what was on
//! My Account, in the search panel and in rooms' menus; Notifications
//! gathers the sounds (N9) and points to Do Not Disturb in the status menu.
use super::{BOLD, El, Icon, Msg, icon, label, surface, user_settings::Page};
#[cfg(any(target_os = "linux", target_arch = "wasm32"))]
use super::{input_style, primary};
use crate::palette::{Theme, pal};
#[cfg(any(target_os = "linux", target_arch = "wasm32"))]
use crate::view::text_field::edit_input;
use crate::{
    App,
    search::index,
    settings::{Input, Receipts},
};
#[cfg(any(target_os = "linux", target_arch = "wasm32"))]
use iced::Color;
use iced::{
    Alignment::Center,
    Border, Fill,
    widget::{
        Column, Row, Space, button, column, container, mouse_area, pick_list, radio, row, slider,
        text, toggler,
    },
};

/// `content` as a control of the QA control map, which exists on Linux.
#[cfg(target_os = "linux")]
fn tagged<'a>(name: impl Into<String>, state: &'static str, content: impl Into<El<'a>>) -> El<'a> {
    crate::qa_layout::tag(name, state, "", content)
}
#[cfg(not(target_os = "linux"))]
fn tagged<'a>(_: impl Into<String>, _: &'static str, content: impl Into<El<'a>>) -> El<'a> {
    content.into()
}

/// `content` as a control of the QA control map with a tooltip, such as a
/// slider's value.
#[cfg(target_os = "linux")]
fn tagged_tip<'a>(name: &'static str, tip: String, content: impl Into<El<'a>>) -> El<'a> {
    crate::qa_layout::tag(name, "", tip, content)
}
#[cfg(not(target_os = "linux"))]
fn tagged_tip<'a>(_: &'static str, _: String, content: impl Into<El<'a>>) -> El<'a> {
    content.into()
}

/// A setting's row: its title and what it does, and its control.
pub(super) fn setting(title: &'static str, detail: String, control: El<'static>) -> El<'static> {
    row![
        column![
            text(title).size(16).font(BOLD).color(pal().text_strong),
            text(detail).size(14).color(pal().text_secondary)
        ]
        .spacing(4)
        .width(Fill),
        control
    ]
    .spacing(16)
    .align_y(Center)
    .into()
}

/// A group of settings: its heading over its rows on a card.
fn group<'a>(heading: &'static str, rows: Vec<El<'a>>) -> El<'a> {
    column![
        label(heading),
        container(Column::with_children(rows).spacing(20))
            .padding(16)
            .width(Fill)
            .style(|_| surface(pal().bg_secondary, 8.))
    ]
    .spacing(8)
    .into()
}

fn note<'a>(s: impl text::IntoFragment<'a>) -> El<'a> {
    text(s).size(13).color(pal().text_secondary).into()
}

fn title(s: &'static str) -> El<'static> {
    text(s).size(20).font(BOLD).color(pal().text_strong).into()
}

/// A switch tagged for the fixtures: `name`'s state says on or off.
fn switch(name: &'static str, on: bool, change: Option<fn(bool) -> Msg>) -> El<'static> {
    tagged(
        name,
        if on { "on" } else { "off" },
        toggler(on).size(22).on_toggle_maybe(change),
    )
}

/// A grey button, as Discord's secondary buttons.
#[cfg(any(target_os = "linux", target_arch = "wasm32"))]
fn secondary(_: &iced::Theme, s: button::Status) -> button::Style {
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

/// One of the themes, as Discord shows them: a disc of its chat's colour
/// edged in its sidebar's, a check on the chosen one, its name below.
/// Tagged `theme-<key>` for the fixtures, `selected` when chosen.
fn theme_choice(theme: Theme, chosen: bool) -> El<'static> {
    let p = theme.palette();
    let mark: El = if chosen {
        icon(Icon::Check, 22., p.text_strong)
    } else {
        Space::new().into()
    };
    let disc = container(mark).center(56).style(move |_| container::Style {
        background: Some(p.bg_primary.into()),
        border: Border {
            color: if chosen { pal().accent } else { p.bg_tertiary },
            width: if chosen { 3. } else { 2. },
            radius: 28.0.into(),
        },
        ..Default::default()
    });
    let name = text(theme.name()).size(14).color(if chosen {
        pal().text_strong
    } else {
        pal().text_secondary
    });
    tagged(
        format!("theme-{}", theme.key()),
        if chosen { "selected" } else { "" },
        button(column![disc, name].spacing(6).align_x(Center))
            .padding(4)
            .style(|_, _| button::Style::default())
            .on_press(Msg::Settings(Input::Theme(theme))),
    )
}

/// A radio choice tagged for the fixtures, `selected` when chosen. Its
/// description picks it too.
pub(super) fn choice<V: Copy + Eq + 'static>(
    name: &'static str,
    title: &'static str,
    detail: &'static str,
    value: V,
    chosen: Option<V>,
    pick: impl Fn(V) -> Msg + 'static,
) -> El<'static> {
    let picked = pick(value);
    tagged(
        name,
        if chosen == Some(value) {
            "selected"
        } else {
            ""
        },
        mouse_area(
            column![
                radio(title, value, chosen, pick)
                    .size(18)
                    .text_size(15)
                    .spacing(10),
                container(text(detail).size(13).color(pal().text_secondary)).padding(
                    iced::Padding {
                        left: 28.,
                        ..iced::Padding::ZERO
                    }
                ),
            ]
            .spacing(2),
        )
        .on_press(picked)
        .interaction(iced::mouse::Interaction::Pointer),
    )
}

impl App {
    /// The page User Settings shows, unless it's My Account (view.rs).
    pub(super) fn settings_page_view(&self) -> Option<Column<'_, Msg>> {
        Some(match self.settings_page {
            #[cfg(target_os = "linux")]
            Page::Voice => self.voice_video_page(),
            // Voice & Video exists only where calls do.
            #[cfg(not(target_os = "linux"))]
            Page::Voice => return None,
            Page::Account => return None,
            Page::Appearance => self.appearance_page(),
            #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
            Page::Notifications => self.notifications_page(),
            // Notifications exist on Linux and the web.
            #[cfg(not(any(target_os = "linux", target_arch = "wasm32")))]
            Page::Notifications => return None,
            Page::Keybinds => self.keybinds_page(),
            Page::Privacy => self.privacy_page(),
            Page::Emoji => self.personal_emoji_page(),
        })
    }

    fn appearance_page(&self) -> Column<'_, Msg> {
        let chosen = self.settings.local.theme;
        let themes = column![
            Row::with_children(Theme::ALL.map(|t| theme_choice(t, t == chosen))).spacing(16),
            note("Kept on this device, as screens and rooms differ."),
        ]
        .spacing(14);
        let compact = self.compact();
        let display = column![
            choice(
                "display-cozy",
                "Cozy",
                "Pictures and names above each group of messages.",
                false,
                Some(compact),
                |c| Msg::Settings(Input::Compact(c)),
            ),
            choice(
                "display-compact",
                "Compact",
                "More messages on screen: each with its time and name beside it, no pictures.",
                true,
                Some(compact),
                |c| Msg::Settings(Input::Compact(c)),
            ),
            note("Follows your account to your other devices."),
        ]
        .spacing(14);
        let receipts = self.settings.local.receipts;
        let seen = column![
            choice(
                "receipts-text",
                "Seen by",
                "“Seen by” and who under the messages people have read up to.",
                Receipts::Text,
                Some(receipts),
                |r| Msg::Settings(Input::Receipts(r)),
            ),
            choice(
                "receipts-pictures",
                "Profile pictures",
                "Each person’s picture at the right of the newest message they’ve read, as on Element.",
                Receipts::Pictures,
                Some(receipts),
                |r| Msg::Settings(Input::Receipts(r)),
            ),
            note("Kept on this device. Whether others see your own is under Privacy."),
        ]
        .spacing(14);
        let px = self.settings.local.font_size;
        let scale = column![
            row![
                text("Chat font size")
                    .size(16)
                    .font(BOLD)
                    .color(pal().text_strong),
                Space::new().width(Fill),
                text(format!("{px}px")).size(14).color(pal().text_muted),
            ]
            .align_y(Center),
            tagged_tip(
                "font-size",
                format!("{px}px"),
                slider(crate::settings::FONT_SIZES, px, |px| {
                    Msg::Settings(Input::FontSize(px))
                })
                .default(crate::settings::FONT_SIZE)
                .step(1u8)
                .width(Fill),
            ),
            row![
                text(format!("{}px", crate::settings::FONT_SIZES.start()))
                    .size(12)
                    .color(pal().text_muted),
                Space::new().width(Fill),
                text(format!("{}px", crate::settings::FONT_SIZES.end()))
                    .size(12)
                    .color(pal().text_muted),
            ],
            // A sample at the chosen size.
            container(
                text("The quick brown fox jumps over the lazy dog.")
                    .size(self.font_size())
                    .color(pal().text_normal)
            )
            .padding([10, 12])
            .width(Fill)
            .style(|_| surface(pal().bg_primary, 4.)),
            note("Kept on this device, as screens differ."),
        ]
        .spacing(8);
        let mut page = column![
            title("Appearance"),
            group("THEME", vec![themes.into()]),
            group("MESSAGE DISPLAY", vec![display.into()]),
            group("READ RECEIPTS", vec![seen.into()]),
            group("CHAT FONT SCALING", vec![scale.into()]),
        ]
        .spacing(20);
        if let Some(why) = self.settings.note {
            page = page.push(note(why));
        }
        page
    }

    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    fn notifications_page(&self) -> Column<'_, Msg> {
        let desktop = self.desktop_notifications();
        #[cfg_attr(not(target_arch = "wasm32"), allow(unused_mut))]
        let mut desktop_rows = vec![setting(
            "Enable desktop notifications",
            "New messages, and incoming calls while Untethered isn’t in front. Kept on this device."
                .into(),
            switch(
                "desktop-notifications",
                desktop,
                Some(|on| Msg::Settings(Input::Desktop(on))),
            ),
        )];
        #[cfg(target_arch = "wasm32")]
        if desktop {
            let (state, can_ask) = match crate::notifications::browser::permission().as_str() {
                "granted" => ("Your browser lets Untethered show notifications.", false),
                "denied" => (
                    "Your browser blocks notifications from this site. Allow them in its site settings.",
                    false,
                ),
                _ if self.alerts.asking => ("Waiting for your browser…", false),
                _ => ("Your browser asks before showing notifications.", true),
            };
            desktop_rows.push(setting(
                "Browser permission",
                state.into(),
                button(text("Allow").size(14))
                    .padding([7, 14])
                    .style(secondary)
                    .on_press_maybe(can_ask.then_some(Msg::AllowBrowserAlerts))
                    .into(),
            ));
            use crate::notifications::browser;
            let enabled = browser::push_enabled(&self.matrix_id);
            if browser::push_available() || enabled {
                let can_change = self.verified
                    && self.connected
                    && !self.alerts.push_busy
                    && (enabled || browser::permission() == "granted");
                let detail = if self.alerts.push_error {
                    "Update failed. Check the browser permission and push gateway, then retry."
                } else if self.alerts.push_busy {
                    "Updating the browser subscription…"
                } else {
                    "Show room activity when all Untethered tabs are closed. Requires browser permission."
                };
                desktop_rows.push(setting(
                    "Closed-tab notifications",
                    detail.into(),
                    button(
                        text(if enabled {
                            "Disable push"
                        } else {
                            "Enable push"
                        })
                        .size(14),
                    )
                    .padding([7, 14])
                    .style(secondary)
                    .on_press_maybe(can_change.then_some(Msg::WebPush(!enabled)))
                    .into(),
                ));
            }
        }
        // The group room default, in the push rules.
        let all = self.all_messages();
        let pick = |all: bool| Msg::Settings(Input::AllMessages(all));
        let default: El<'_> = if all.is_some() {
            column![
                choice(
                    "notify-all",
                    "All messages",
                    "Every message in a group room notifies you.",
                    true,
                    all,
                    pick,
                ),
                choice(
                    "notify-mentions",
                    "Only @mentions and keywords",
                    "Group rooms notify you when you’re mentioned or a keyword comes up.",
                    false,
                    all,
                    pick,
                ),
                note(
                    "Direct messages always notify, and a room’s own notification setting comes first. Saved in your account’s push rules, so your other devices and Matrix apps follow it."
                ),
            ]
            .spacing(14)
            .into()
        } else {
            note("Waiting for your account’s push rules…")
        };
        // Keywords: content rules.
        let mut chips = Row::new().spacing(6).align_y(Center);
        let keywords = self.keywords();
        for (i, (keyword, adding)) in keywords.iter().enumerate() {
            let remove = (!adding && self.connected)
                .then(|| Msg::Settings(Input::RemoveKeyword(keyword.clone())));
            chips = chips.push(tagged(
                format!("keyword-{i}"),
                if *adding { "saving" } else { "" },
                container(
                    row![
                        text(keyword.clone()).size(14).color(pal().text_strong),
                        tagged(
                            format!("keyword-remove-{i}"),
                            "",
                            button(text("×").size(14))
                                .padding([0, 4])
                                .style(|_, s| button::Style {
                                    background: matches!(s, button::Status::Hovered)
                                        .then(|| pal().button_secondary.into()),
                                    text_color: pal().text_normal,
                                    border: Border::default().rounded(4),
                                    ..Default::default()
                                })
                                .on_press_maybe(remove),
                        ),
                    ]
                    .spacing(4)
                    .align_y(Center),
                )
                .padding([3, 8])
                .style(|_| surface(pal().bg_input, 12.)),
            ));
        }
        let can_add = self.connected && self.alerts.ready;
        let field = tagged(
            "keyword-field",
            "",
            edit_input("Add a keyword", &self.settings.keyword)
                .on_input_maybe(can_add.then_some(|s| Msg::Settings(Input::KeywordField(s))))
                .on_submit_maybe(can_add.then_some(Msg::Settings(Input::AddKeyword)))
                .padding(9)
                .size(14)
                .style(input_style),
        );
        let add = tagged(
            "keyword-add",
            "",
            button(text("Add").size(14))
                .padding([9, 16])
                .style(primary)
                .on_press_maybe(
                    (can_add && !self.settings.keyword.trim().is_empty())
                        .then_some(Msg::Settings(Input::AddKeyword)),
                ),
        );
        let mut keyword_rows = column![
            text(if keywords.is_empty() {
                "No keywords yet."
            } else {
                "Your keywords"
            })
            .size(14)
            .color(pal().text_secondary),
            chips.wrap(),
            row![field, add].spacing(8).align_y(Center),
            note(
                "A message containing a keyword notifies you as a mention does, in any room, on every device and in other Matrix apps."
            ),
        ]
        .spacing(10);
        if let Some(why) = self.settings.note {
            keyword_rows = keyword_rows.push(note(why));
        }
        // Do Not Disturb stays in the status menu.
        let dnd = match self.alerts.dnd {
            Some(true) => "On: notifications are paused across your account.",
            Some(false) => "Off.",
            None => "Your homeserver doesn’t offer it.",
        };
        let dnd_row = setting(
            "Do Not Disturb",
            format!("{dnd} Set it from your status in the user panel."),
            tagged(
                "dnd-link",
                if self.alerts.dnd == Some(true) {
                    "on"
                } else {
                    "off"
                },
                button(text("Open status menu").size(14))
                    .padding([7, 14])
                    .style(secondary)
                    .on_press_maybe(
                        self.dnd_available()
                            .then_some(Msg::Settings(Input::OpenStatus)),
                    ),
            ),
        );
        let page = column![
            title("Notifications"),
            group("DESKTOP NOTIFICATIONS", desktop_rows),
            group("DEFAULT FOR GROUP ROOMS", vec![default]),
            group("KEYWORDS", vec![keyword_rows.into()]),
        ]
        .spacing(20);
        #[cfg(target_os = "linux")]
        let page = page.push(group("SOUNDS", self.sound_settings(&setting)));
        page.push(group("DO NOT DISTURB", vec![dnd_row]))
    }

    fn keybinds_page(&self) -> Column<'_, Msg> {
        // Under the title, why a change didn't happen (a refused Reset, a
        // failed save); the slot is always there.
        let why = self.shortcuts.note.clone();
        let spacing = if why.is_some() { 8 } else { 0 };
        let why: El<'_> = match why {
            Some(why) => text(why).size(13).color(pal().text_danger).into(),
            None => Space::new().into(),
        };
        let heading = column![title("Keybinds"), tagged("kb-page-note", "", why)].spacing(spacing);
        #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
        let mut page = column![heading].spacing(20);
        #[cfg(target_os = "linux")]
        {
            let mut rows = vec![self.talk_key_settings()];
            rows.push(if self.voice.push_to_talk {
                note("Push to talk is your input mode. Hold the key to talk in voice channels and calls.")
            } else {
                row![
                    text("Voice Activity is your input mode, so the key does nothing until you switch to Push to Talk.")
                        .size(13)
                        .color(pal().text_secondary)
                        .width(Fill),
                    tagged(
                        "keybinds-voice-link",
                        "",
                        button(text("Voice & Video").size(14))
                            .padding([7, 14])
                            .style(secondary)
                            .on_press(Msg::SettingsPage(Page::Voice)),
                    ),
                ]
                .spacing(12)
                .align_y(Center)
                .into()
            });
            page = page.push(group("PUSH TO TALK", rows));
        }
        // Every other shortcut, to record, reset or clear (view/shortcuts.rs).
        for (heading, rows) in self.keybind_groups() {
            page = page.push(group(heading, vec![rows]));
        }
        let list = self
            .shortcut_combo(crate::keybinds::Action::ShowShortcuts)
            .map(|combo| format!(" {} shows them all anywhere.", combo.label()))
            .unwrap_or_default();
        page.push(note(format!(
            "Kept on this computer, as keyboards differ.{list}"
        )))
    }

    fn privacy_page(&self) -> Column<'_, Msg> {
        let public = self.read_sharing.public;
        let receipts = setting(
            "Send read receipts",
            if public {
                "Room members can see what you’ve read. Follows your account."
            } else {
                "Your read receipts are private: only your own devices see what you’ve read. Follows your account."
            }
            .into(),
            tagged(
                "read-receipts",
                if public { "on" } else { "off" },
                toggler(public).size(22).on_toggle_maybe(
                    (self.connected && !self.changing_read_sharing()).then_some(Msg::ShareReads),
                ),
            ),
        );
        let typing = tagged(
            "typing-notices",
            if self.typing.sharing.send {
                "on"
            } else {
                "off"
            },
            self.typing_setting(&setting),
        );
        let previews = match self.preview_default() {
            Some(on) => setting(
                "Show link previews",
                "Under links in unencrypted rooms, unless a room turns them off. Your homeserver fetches the page, so the site never learns who asked. Follows your account, in Element too."
                    .into(),
                tagged(
                    "link-previews",
                    if on { "on" } else { "off" },
                    toggler(on).size(22).on_toggle_maybe(
                        (self.connected && !self.saving_preview_default())
                            .then_some(|on| Msg::Settings(Input::PreviewDefault(on))),
                    ),
                ),
            ),
            None => note("Reading your link preview setting…"),
        };
        let encrypted = note(
            "Encrypted rooms show no previews unless you turn them on for a room from its menu, since asking tells your homeserver the link.",
        );
        let search = &self.search_index;
        let mut summary = search.summary(self.verified).to_owned();
        if let Some(why) = search.note {
            summary = format!("{summary} {why}");
        }
        let indexing = column![
            setting(
                "Index encrypted rooms in the background",
                "Loads older messages of encrypted rooms onto this device, so searching covers them. Kept on this device; the search panel has the same switch."
                    .into(),
                switch(
                    "search-indexing",
                    search.settings.on,
                    Some(index::switch)
                ),
            ),
            row![
                text("Back to").size(14).color(pal().text_secondary),
                pick_list(
                    index::Back::ALL,
                    Some(index::Back::of(search.settings.days)),
                    index::back
                )
                .text_size(14)
                .padding([4, 8]),
                text(summary).size(13).color(pal().text_secondary).width(Fill),
            ]
            .spacing(10)
            .align_y(Center),
        ]
        .spacing(10);
        column![
            title("Privacy"),
            group("READING AND TYPING", vec![receipts, typing]),
            group("LINK PREVIEWS", vec![previews, encrypted]),
            group("SEARCH", vec![indexing.into()]),
            group("BLOCKED", vec![self.blocked_list()]),
        ]
        .spacing(20)
    }
}
