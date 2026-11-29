//! The Go Live sheet (calls plan U4), from the Voice Connected panel's
//! Screen button: where the share comes from (the desktop's picker, or
//! the screen or window shared last), its resolution and frame rate, and
//! which application's sound goes with it; then Go Live. While sharing,
//! the same sheet is Stream settings, from your own tile on the stage or
//! the panel's link: it applies a new size, rate or sound to the share
//! without asking the desktop again. The sound is one app's, or the entire
//! system's except Untethered's own (calls plan C2).
//!
//! It floats beside the sidebar's foot like Voice Settings, on the same
//! surface as the device menus. Its state and actions are
//! `desktop_call/go_live.rs`. Every control is tagged for the QA control
//! map: `go-live` (the sheet; state "live" while it's Stream settings),
//! `go-live-pick-picker` and `go-live-pick-last`, `go-live-res-720p`,
//! `-1080p`, `-source`, `go-live-fps-15`, `-30`, `-60` (state "selected"),
//! `go-live-fps-warning`, `go-live-audio-none`, `go-live-audio-system`
//! and `go-live-audio-N` (text: the app; state "selected"),
//! `go-live-apps-refresh`, `go-live-cancel`, `go-live-confirm` (text: Go
//! Live or Apply) and, while sharing, `go-live-stop`.
use super::{
    ACTIVE, BLURPLE, BODY, BOLD, El, FIELD, FLOAT, LINE, MUTED, Msg, RED, SIDE, TEXT, label, nav,
    primary, surface,
    voice_panel::{choice_item, menu_item},
};
use crate::{
    App,
    desktop_call::{GoLiveMsg, Pick, Resolution, ShareSettings, ShareSound, VideoInput},
    qa_layout::tag,
};
use iced::{
    Alignment::Center,
    Border, Color, Fill, Padding, color,
    widget::{Column, Row, Space, button, column, container, row, scrollable, text},
};

use super::icons::{ICON, Icon, hover_icon, icon};

pub(super) const SHEET_WIDTH: f32 = 360.;
/// The note under 60 fps: there's no hardware encoder yet (calls plan C1).
const WARN: Color = color!(0xf0b232);

impl App {
    /// The sheet, while there's a running call to share in.
    pub(super) fn go_live_sheet(&self) -> Option<El<'_>> {
        let call = self.call.as_ref().filter(|c| !c.cancel.is_closed())?;
        let state = &self.local_audio.go_live;
        let draft = &state.draft;
        let sharing = call.audio.borrow().video[VideoInput::Window as usize].is_some();
        let title = if sharing {
            "Stream settings"
        } else {
            "Go Live"
        };
        let close = button(hover_icon(Icon::Close, 18., 28., ICON, TEXT))
            .padding(0)
            .style(|_, _| button::Style::default())
            .on_press(Msg::VoiceMenu(None));
        let mut body = column![
            row![
                text(title).size(18).font(BOLD).color(TEXT).width(Fill),
                tag("go-live-close", "", "Close", close),
            ]
            .align_y(Center),
            text(if sharing {
                "Changes apply to your stream as it runs; viewers keep watching."
            } else {
                "Stream a screen or window to everyone in the call."
            })
            .size(12)
            .color(MUTED),
        ]
        .spacing(14)
        .width(Fill);
        if !sharing {
            let mut sources = column![
                label("SOURCE"),
                source_card(
                    "go-live-pick-picker",
                    Icon::ScreenShare,
                    "Screen or window",
                    "Choose one in your desktop’s picker",
                    draft.pick == Pick::Picker,
                    Pick::Picker,
                ),
            ]
            .spacing(6);
            if state.token.is_some() {
                sources = sources.push(source_card(
                    "go-live-pick-last",
                    Icon::Refresh,
                    "Share last selection",
                    "What you shared last time, without asking",
                    draft.pick == Pick::Last,
                    Pick::Last,
                ));
            }
            body = body.push(sources);
        }
        let settings = draft.settings;
        body = body.push(section(
            "RESOLUTION",
            segmented(Resolution::ALL.map(|r| {
                (
                    format!("go-live-res-{}", r.label().to_ascii_lowercase()),
                    r.label().to_owned(),
                    settings.resolution == r,
                    GoLiveMsg::Resolution(r),
                )
            })),
        ));
        let mut rate = column![segmented(ShareSettings::RATES.map(|fps| {
            (
                format!("go-live-fps-{fps}"),
                format!("{fps} FPS"),
                settings.fps == fps,
                GoLiveMsg::Fps(fps),
            )
        }))]
        .spacing(6);
        if settings.fps == 60 {
            rate = rate.push(tag(
                "go-live-fps-warning",
                "",
                "",
                text("60 FPS is encoded in software for now: expect heavy CPU use.")
                    .size(12)
                    .color(WARN),
            ));
        }
        body = body.push(section("FRAME RATE", rate));
        body = body.push(section("AUDIO", self.go_live_audio()));
        body = body.push(footer(sharing));
        let scrollbar = scrollable::Scrollbar::new()
            .width(4)
            .scroller_width(4)
            .spacing(4);
        Some(tag(
            "go-live",
            if sharing { "live" } else { "" },
            title,
            container(
                scrollable(container(body).padding(Padding {
                    right: 10.,
                    ..Padding::ZERO
                }))
                .direction(scrollable::Direction::Vertical(scrollbar)),
            )
            .width(SHEET_WIDTH)
            .max_height(700)
            .padding(Padding {
                top: 14.,
                bottom: 14.,
                left: 16.,
                right: 6.,
            })
            .style(|_| container::Style {
                border: Border {
                    color: color!(0x26272b),
                    width: 1.,
                    radius: 8.0.into(),
                },
                ..surface(FLOAT, 8.)
            }),
        ))
    }

    /// None, the entire system (calls plan C2) and each app playing (read
    /// when the sheet opened). The entire system comes second, so its row
    /// keeps its place however many apps play.
    fn go_live_audio(&self) -> El<'_> {
        let local = &self.local_audio;
        let chosen = local.go_live.draft.audio.as_ref();
        let pick = |selected: bool, msg: GoLiveMsg| (!selected).then_some(Msg::GoLive(msg));
        let mut list = Column::new().spacing(1).push(tag(
            "go-live-audio-none",
            if chosen.is_none() { "selected" } else { "" },
            "",
            choice_item(
                "No audio".into(),
                chosen.is_none(),
                pick(chosen.is_none(), GoLiveMsg::Audio(None)),
            ),
        ));
        let system = chosen == Some(&ShareSound::System);
        list = list.push(tag(
            "go-live-audio-system",
            if system { "selected" } else { "" },
            "",
            choice_item(
                ShareSound::System.to_string(),
                system,
                pick(system, GoLiveMsg::Audio(Some(ShareSound::System))),
            ),
        ));
        for (i, stream) in local.devices.streams.iter().enumerate() {
            let sound = ShareSound::App(stream.clone());
            let selected = chosen == Some(&sound);
            list = list.push(tag(
                format!("go-live-audio-{i}"),
                if selected { "selected" } else { "" },
                "",
                choice_item(
                    stream.to_string(),
                    selected,
                    pick(selected, GoLiveMsg::Audio(Some(sound))),
                ),
            ));
        }
        let hint = if system {
            "Everything you hear, except this call and Untethered’s own sounds."
        } else if local.devices.streams.is_empty() {
            "No app is playing sound. Play something, then refresh."
        } else {
            "Only the chosen sound is sent, never the call."
        };
        let refresh = button(
            text(if local.loading {
                "Looking for apps…"
            } else {
                "Refresh apps"
            })
            .size(12),
        )
        .padding([3, 8])
        .style(nav(false))
        .on_press_maybe((!local.loading).then_some(Msg::RefreshDevices));
        column![
            list,
            row![
                text(hint).size(12).color(MUTED).width(Fill),
                tag("go-live-apps-refresh", "", "", refresh),
            ]
            .spacing(8)
            .align_y(Center),
        ]
        .spacing(6)
        .into()
    }
}

fn section<'a>(title: &'a str, content: impl Into<El<'a>>) -> El<'a> {
    column![label(title), content.into()].spacing(6).into()
}

/// Where the share comes from: a card with its icon and a line about it,
/// outlined in blurple while chosen.
fn source_card<'a>(
    name: &'static str,
    glyph: Icon,
    title: &'a str,
    detail: &'a str,
    chosen: bool,
    pick: Pick,
) -> El<'a> {
    let badge = container(icon(glyph, 20., if chosen { TEXT } else { ICON }))
        .center_x(36)
        .center_y(36)
        .style(|_| surface(FIELD, 6.));
    let radio = container(Space::new().width(8).height(8))
        .center_x(18)
        .center_y(18)
        .style(move |_| container::Style {
            background: chosen.then(|| Color::WHITE.into()),
            border: Border {
                color: if chosen { BLURPLE } else { MUTED },
                width: if chosen { 5. } else { 2. },
                radius: 9.0.into(),
            },
            ..Default::default()
        });
    let card = button(
        row![
            badge,
            column![
                text(title).size(14).font(BOLD).color(TEXT),
                text(detail).size(12).color(MUTED),
            ]
            .spacing(2)
            .width(Fill),
            radio,
        ]
        .spacing(10)
        .align_y(Center),
    )
    .width(Fill)
    .padding([8, 10])
    .style(move |_, s| button::Style {
        background: Some(
            if s == button::Status::Hovered {
                color!(0x2e3035)
            } else {
                SIDE
            }
            .into(),
        ),
        border: Border {
            color: if chosen { BLURPLE } else { LINE },
            width: if chosen { 2. } else { 1. },
            radius: 8.0.into(),
        },
        text_color: TEXT,
        ..Default::default()
    })
    .on_press_maybe((!chosen).then_some(Msg::GoLive(GoLiveMsg::Pick(pick))));
    tag(name, if chosen { "selected" } else { "" }, "", card)
}

/// A row of equal choices, the chosen one filled in blurple, as Discord's
/// resolution and frame rate buttons.
fn segmented<'a, const N: usize>(items: [(String, String, bool, GoLiveMsg); N]) -> El<'a> {
    Row::with_children(items.into_iter().map(|(name, caption, chosen, msg)| {
        let choice = button(
            container(text(caption).size(13).font(BOLD))
                .center_x(Fill)
                .center_y(30),
        )
        .width(Fill)
        .padding(0)
        .style(move |_, s| {
            let hovered = matches!(s, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(
                    match (chosen, hovered) {
                        (true, _) => BLURPLE,
                        (false, true) => ACTIVE,
                        (false, false) => FIELD,
                    }
                    .into(),
                ),
                text_color: if chosen { Color::WHITE } else { BODY },
                border: Border::default().rounded(6),
                ..Default::default()
            }
        })
        .on_press_maybe((!chosen).then_some(Msg::GoLive(msg)));
        container(tag(name, if chosen { "selected" } else { "" }, "", choice))
            .width(Fill)
            .into()
    }))
    .spacing(6)
    .into()
}

/// Cancel and Go Live (Apply while sharing), with Stop streaming at the
/// left while sharing.
fn footer<'a>(sharing: bool) -> El<'a> {
    let mut line = Row::new().spacing(8).align_y(Center);
    if sharing {
        let stop = button(text("Stop streaming").size(13).font(BOLD))
            .padding([7, 10])
            .style(|theme, s| {
                let mut style = menu_item(theme, s);
                style.text_color = if matches!(s, button::Status::Hovered) {
                    Color::WHITE
                } else {
                    RED
                };
                if matches!(s, button::Status::Hovered | button::Status::Pressed) {
                    style.background = Some(color!(0xa12828).into());
                }
                style
            })
            .on_press(Msg::GoLive(GoLiveMsg::Stop));
        line = line.push(tag("go-live-stop", "", "", stop));
    }
    let cancel = button(text("Cancel").size(14))
        .padding([7, 12])
        .style(nav(false))
        .on_press(Msg::VoiceMenu(None));
    let confirm_label = if sharing { "Apply" } else { "Go Live" };
    let confirm = button(
        row![
            icon(Icon::ScreenShare, 16., Color::WHITE),
            text(confirm_label).size(14).font(BOLD)
        ]
        .spacing(6)
        .align_y(Center),
    )
    .padding([7, 14])
    .style(primary)
    .on_press(Msg::GoLive(GoLiveMsg::Confirm));
    line.push(Space::new().width(Fill))
        .push(tag("go-live-cancel", "", "", cancel))
        .push(tag(
            "go-live-confirm",
            if sharing { "apply" } else { "start" },
            confirm_label,
            confirm,
        ))
        .into()
}
