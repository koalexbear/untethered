//! Ctrl+/'s list of keyboard shortcuts (shortcuts.rs), shaped like
//! Discord's: each thing you can do, with its keys drawn as keycaps. User
//! Settings' Keybinds page shows the same shortcuts with controls to record,
//! reset or clear each one (view/settings_pages.rs), and the binding dialog
//! that listens for a new combination.
use super::{BOLD, El, Icon, Msg, icon_button, scroll_style, surface, thin_scrollbar};
use crate::palette::pal;
use crate::{
    App,
    keybinds::Action,
    shortcuts::{Input, Kind},
};
use iced::{
    Alignment::Center,
    Border, Color, Fill, Padding, Theme,
    widget::{
        Column, Row, Space, button, column, container, mouse_area, opaque, row, scrollable, stack,
        text, tooltip,
    },
};

/// `content` as the control `name` of the QA control map, which exists on
/// Linux.
#[cfg(target_os = "linux")]
fn tag<'a>(
    name: impl Into<String>,
    state: &'static str,
    tip: impl Into<String>,
    content: impl Into<El<'a>>,
) -> El<'a> {
    crate::qa_layout::tag(name, state, tip, content)
}
#[cfg(not(target_os = "linux"))]
fn tag<'a>(
    _: impl Into<String>,
    _: &'static str,
    _: impl Into<String>,
    content: impl Into<El<'a>>,
) -> El<'a> {
    content.into()
}

/// One key, as a keycap.
fn keycap(key: String) -> El<'static> {
    container(text(key).size(13).font(BOLD).color(pal().text_strong))
        .padding([3, 8])
        .style(|_| container::Style {
            background: Some(pal().bg_input.into()),
            border: Border {
                color: pal().shadow,
                width: 1.,
                radius: 4.0.into(),
            },
            ..Default::default()
        })
        .into()
}

/// "Ctrl+Alt+↓" as keycaps, and each other way of doing it after a slash;
/// "Not set" when there's none.
fn combos(ways: &[Vec<String>]) -> El<'static> {
    if ways.is_empty() {
        return text("Not set").size(13).color(pal().text_muted).into();
    }
    let mut line = Row::new().spacing(4).align_y(Center);
    for (i, way) in ways.iter().enumerate() {
        if i > 0 {
            line = line.push(text("/").size(14).color(pal().text_muted));
        }
        for key in way {
            line = line.push(keycap(key.clone()));
        }
    }
    line.into()
}

/// A small grey button, as Discord's secondary ones.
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

fn small(label: &'static str, width: f32, press: Option<Msg>) -> El<'static> {
    button(text(label).size(13).center().width(Fill))
        .padding([5, 8])
        .width(width)
        .style(secondary)
        .on_press_maybe(press)
        .into()
}

impl App {
    /// Every shortcut by group, push to talk on the key it's set to.
    fn shortcut_rows_view(&self) -> Column<'static, Msg> {
        let mut groups = Column::new().spacing(18);
        for (heading, rows) in self.shortcut_list() {
            let mut group = Column::new()
                .spacing(6)
                .push(text(heading).size(12).font(BOLD).color(pal().text_muted));
            for row in rows {
                group = group.push(
                    container(
                        row![
                            text(row.title)
                                .size(15)
                                .color(pal().text_secondary)
                                .width(Fill),
                            combos(&row.ways)
                        ]
                        .spacing(12)
                        .align_y(Center),
                    )
                    .padding([6, 10])
                    .style(|_| surface(pal().bg_primary, 4.)),
                );
            }
            groups = groups.push(group);
        }
        groups
    }

    /// The Keybinds page's groups: each shortcut with its keys and
    /// Record, Reset and Clear, then the keys that can't change. Push to
    /// talk has its own group above them (settings_pages.rs).
    pub(super) fn keybind_groups(&self) -> Vec<(&'static str, El<'static>)> {
        let mut out = Vec::new();
        let mut fixed = Vec::new();
        for (heading, rows) in self.shortcut_list() {
            let mut list = Column::new().spacing(8);
            let mut any = false;
            for row in rows {
                match row.kind {
                    Kind::Action(action) => {
                        any = true;
                        list = list.push(self.keybind_row(action, row.title, &row.ways));
                    }
                    Kind::Fixed => fixed.push(row),
                    #[cfg(target_os = "linux")]
                    Kind::Talk => {}
                }
            }
            #[cfg(target_os = "linux")]
            if heading == "CALLS" {
                // First, under push to talk.
                out.insert(0, (heading, list.push(self.global_note()).into()));
                continue;
            }
            if any {
                out.push((heading, list.into()));
            }
        }
        let mut keys = Column::new().spacing(6);
        for row in fixed {
            keys = keys.push(
                row![
                    text(row.title)
                        .size(15)
                        .color(pal().text_secondary)
                        .width(Fill),
                    combos(&row.ways)
                ]
                .spacing(12)
                .align_y(Center),
            );
        }
        out.push(("KEYS THAT DON’T CHANGE", keys.into()));
        out
    }

    /// One shortcut on the Keybinds page.
    fn keybind_row(
        &self,
        action: Action,
        title: &'static str,
        ways: &[Vec<String>],
    ) -> El<'static> {
        let id = action.id();
        let label = ways.first().map(|w| w.join("+")).unwrap_or_default();
        let bound = !ways.is_empty();
        let changed = self.shortcuts.keys.changed(action);
        let keys = tag(
            format!("kb-keys:{id}"),
            if bound { "set" } else { "unset" },
            label,
            container(combos(ways)).align_right(220),
        );
        row![
            text(title).size(15).color(pal().text_strong).width(Fill),
            keys,
            tag(
                format!("kb-record:{id}"),
                "",
                "",
                small(
                    "Record",
                    72.,
                    Some(Msg::Shortcut(Input::Record(Some(action))))
                ),
            ),
            tag(
                format!("kb-reset:{id}"),
                if changed { "changed" } else { "" },
                "",
                small(
                    "Reset",
                    62.,
                    changed.then_some(Msg::Shortcut(Input::Reset(action)))
                ),
            ),
            tag(
                format!("kb-clear:{id}"),
                "",
                "",
                small(
                    "Clear",
                    62.,
                    bound.then_some(Msg::Shortcut(Input::Clear(action)))
                ),
            ),
        ]
        .spacing(8)
        .align_y(Center)
        .into()
    }

    /// What the toggles in any app do on this desktop.
    #[cfg(target_os = "linux")]
    fn global_note(&self) -> El<'static> {
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        let keys = &self.hotkeys;
        let bound: Vec<String> = [("Toggle mute", &keys.mute), ("Toggle deafen", &keys.deafen)]
            .into_iter()
            .filter_map(|(what, key)| Some(format!("{what} on {}", key.as_ref()?)))
            .collect();
        let line = if wayland && !bound.is_empty() {
            format!(
                "Your desktop holds {} in other apps. Change it in its shortcut settings.",
                bound.join(" and ")
            )
        } else if wayland {
            "The toggles in any app work while other apps have focus. Your desktop asks you to confirm each one the first time, keeps the key you confirm, and keeps that key from other apps.".into()
        } else {
            "The toggles in any app work while other apps have focus; those apps still get the key too.".into()
        };
        text(line).size(13).color(pal().text_secondary).into()
    }

    /// The Keybinds page's binding dialog, over the page while it listens.
    /// Its slot is always there (user_settings.rs).
    pub(super) fn keybind_dialog(&self) -> El<'_> {
        let Some(recording) = self.shortcut_recording() else {
            return Space::new().into();
        };
        let action = recording.action;
        let mut card = column![
            text(action.title()).size(20).font(BOLD).color(pal().text_strong),
            text("Press the combination you want, holding Ctrl, Alt, Shift or Super as you need. Esc cancels.")
                .size(14)
                .color(pal().text_normal),
        ]
        .spacing(12)
        .width(420);
        if action.global() {
            card = card.push(
                text("It works while other apps have focus too.")
                    .size(13)
                    .color(pal().text_secondary),
            );
        }
        let why = recording.note.clone().unwrap_or_default();
        card = card.push(tag(
            "kb-note",
            if why.is_empty() { "" } else { "refused" },
            why.clone(),
            text(why).size(13).color(pal().text_danger),
        ));
        card = card.push(row![
            Space::new().width(Fill),
            tag(
                "kb-cancel",
                "",
                "",
                button(text("Cancel").size(14))
                    .padding([9, 16])
                    .style(secondary)
                    .on_press(Msg::Shortcut(Input::Record(None))),
            )
        ]);
        opaque(
            container(tag(
                "kb-dialog",
                "",
                action.id(),
                container(card)
                    .padding(20)
                    .style(|_| surface(pal().bg_primary, 8.)),
            ))
            .center(Fill)
            .style(|_| surface(pal().backdrop, 0.)),
        )
    }

    pub(super) fn shortcuts_view(&self) -> Option<El<'_>> {
        if !self.shortcuts.open {
            return None;
        }
        let close = icon_button(
            Icon::Close,
            "Close",
            false,
            Some(Msg::Shortcut(Input::Close)),
            tooltip::Position::Bottom,
        );
        let title = row![
            text("Keyboard Shortcuts")
                .size(20)
                .font(BOLD)
                .color(pal().text_strong)
                .width(Fill),
            close
        ]
        .align_y(Center);
        let groups = self.shortcut_rows_view();
        let dialog = container(
            column![
                title,
                scrollable(groups.padding(Padding {
                    right: 12.,
                    ..Padding::ZERO
                }))
                .direction(thin_scrollbar())
                .style(scroll_style(None))
                .height(iced::Length::Shrink)
            ]
            .spacing(16),
        )
        .padding(16)
        .width(620)
        .max_height(640)
        .style(|_| surface(pal().bg_secondary, 8.));
        let dialog = tag("shortcuts-dialog", "", "", dialog);
        let backdrop = mouse_area(container(Space::new()).width(Fill).height(Fill).style(|_| {
            container::Style {
                background: Some(pal().backdrop.into()),
                ..Default::default()
            }
        }))
        .on_press(Msg::Shortcut(Input::Close));
        let placed = container(dialog).center_x(Fill).padding(Padding {
            top: 80.,
            bottom: 40.,
            ..Padding::ZERO
        });
        Some(stack![opaque(backdrop), placed].into())
    }
}
