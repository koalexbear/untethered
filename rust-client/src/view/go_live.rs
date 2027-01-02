//! The Go Live sheet (calls plan U4), from the Voice Connected panel's
//! Screen button: where the share comes from (the desktop's picker or the
//! screen or window shared last; on Windows, a list of them), its resolution and frame rate, and
//! which application's sound goes with it; then Go Live. While sharing,
//! the same sheet is Stream settings, from your own tile on the stage or
//! the panel's link: it applies a new size, rate, codec or sound to the
//! share without asking the desktop again. The sound is one app's, or the
//! entire system's except Yapwing's own (calls plan C2). The codec
//! (calls plan C1) is Auto (H.264 on a hardware encoder, else VP8), H.264,
//! VP9 or VP8; a line under it says what will encode it (while live, what
//! does), and 60 FPS warns about CPU only when that's software.
//!
//! It floats beside the sidebar's foot like Voice Settings, on the same
//! surface as the device menus. Its state and actions are
//! `desktop_call/go_live.rs`. Every control is tagged for the QA control
//! map: `go-live` (the sheet; state "live" while it's Stream settings),
//! `go-live-pick-picker` and `go-live-pick-last` (`go-live-source-N` on
//! Windows; text: its title), `go-live-res-720p`,
//! `-1080p`, `-source`, `go-live-fps-15`, `-30`, `-60` (state "selected"),
//! `go-live-fps-warning`, `go-live-codec-auto`, `-h264`, `-vp9`, `-vp8`
//! (state "selected"), `go-live-codec-note` (state "hardware" or
//! "software"; tip the line), `go-live-audio-none`, `go-live-audio-system`
//! and `go-live-audio-N` (text: the app; state "selected"),
//! `go-live-apps-refresh`, `go-live-cancel`, `go-live-confirm` (text: Go
//! Live or Apply) and, while sharing, `go-live-stop`.
use super::{
    BOLD, El, Msg, label, nav, primary, surface,
    voice_panel::{choice_item, menu_item},
};
#[cfg(target_os = "linux")]
use crate::desktop_call::Pick;
use crate::palette::pal;
use crate::{
    App,
    desktop_call::{
        Codec, Encoder, GoLiveMsg, Resolution, ShareSettings, ShareSound, VideoInput,
        encoding::{self, Choice},
    },
    qa_layout::tag,
};
use iced::{
    Alignment::Center,
    Border, Color, Fill, Padding,
    widget::{Column, Row, Space, button, column, container, row, scrollable, text},
};

use super::icons::{Icon, hover_icon, icon};

pub(super) const SHEET_WIDTH: f32 = 360.;
/// The sheet's tallest, and what its padding, the footer's buttons and the
/// gap above them take of it.
const SHEET_HEIGHT: f32 = 700.;
const FOOTER_ROOM: f32 = 28. + 14. + 40.;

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
        let close = button(hover_icon(
            Icon::Close,
            18.,
            28.,
            pal().icon,
            pal().text_strong,
        ))
        .padding(0)
        .style(|_, _| button::Style::default())
        .on_press(Msg::VoiceMenu(None));
        let mut body = column![
            row![
                text(title)
                    .size(18)
                    .font(BOLD)
                    .color(pal().text_strong)
                    .width(Fill),
                tag("go-live-close", "", "Close", close),
            ]
            .align_y(Center),
            text(if sharing {
                "Changes apply to your stream as it runs; viewers keep watching."
            } else {
                "Stream a screen or window to everyone in the call."
            })
            .size(12)
            .color(pal().text_secondary),
        ]
        .spacing(14)
        .width(Fill);
        #[cfg(windows)]
        if !sharing {
            body = body.push(section(
                "SCREEN OR WINDOW",
                source_list(
                    &self.local_audio.devices.sources,
                    draft.source.as_deref(),
                    self.local_audio.loading,
                ),
            ));
        }
        #[cfg(target_os = "linux")]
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
        // What will encode the share: the probe's finding (it started with
        // the call; until it's done, assume software). While live with the
        // same codec, use stats so the sheet reflects any software fallback.
        let planned = encoding::plan(VideoInput::Window, settings.codec, encoding::known());
        let running = (sharing && call.audio.borrow().share.codec == settings.codec)
            .then(|| call.connection.borrow().screen.clone())
            .flatten();
        let hardware = running
            .as_ref()
            .map_or(planned.hardware.is_some(), |e| e.hardware);
        // A browser doesn't say what it will encode with before it does.
        let unknown = cfg!(target_arch = "wasm32") && running.is_none();
        if settings.fps == 60 && !hardware && !unknown {
            rate = rate.push(tag(
                "go-live-fps-warning",
                "",
                "",
                text("60 FPS is encoded in software: expect heavy CPU use.")
                    .size(12)
                    .color(pal().warning),
            ));
        }
        body = body.push(section("FRAME RATE", rate));
        body = body.push(section(
            "CODEC",
            codec_choice(settings.codec, planned, running.as_ref()),
        ));
        body = body.push(section("AUDIO", self.go_live_audio()));
        let scrollbar = scrollable::Scrollbar::new()
            .width(4)
            .scroller_width(4)
            .spacing(4);
        let gutter = Padding {
            right: 10.,
            ..Padding::ZERO
        };
        // Go Live and Apply stay in view under the choices, however many
        // apps the audio list holds: only the choices scroll.
        let choices = container(
            scrollable(container(body).padding(gutter))
                .direction(scrollable::Direction::Vertical(scrollbar)),
        )
        .max_height(SHEET_HEIGHT - FOOTER_ROOM);
        Some(tag(
            "go-live",
            if sharing { "live" } else { "" },
            title,
            container(
                column![
                    choices,
                    container(footer(sharing, self.can_go_live())).padding(gutter)
                ]
                .spacing(14),
            )
            .width(SHEET_WIDTH)
            .max_height(SHEET_HEIGHT)
            .padding(Padding {
                top: 14.,
                bottom: 14.,
                left: 16.,
                right: 6.,
            })
            .style(|_| container::Style {
                border: Border {
                    color: pal().border_card,
                    width: 1.,
                    radius: 8.0.into(),
                },
                ..surface(pal().bg_floating, 8.)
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
        // In the browser a share's sound comes with what its picker gives.
        let web = cfg!(target_arch = "wasm32");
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
        #[cfg(not(target_arch = "wasm32"))]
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
        let hint = if web && system {
            "Tick the sound box in your browser’s picker. It’s offered for a tab, and for a whole screen on some systems."
        } else if web {
            "Only the picture is sent."
        } else if system {
            "Everything you hear, except this call and Yapwing’s own sounds."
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
                text(hint).size(12).color(pal().text_secondary).width(Fill),
                (!web).then(|| tag("go-live-apps-refresh", "", "", refresh)),
            ]
            .spacing(8)
            .align_y(Center),
        ]
        .spacing(6)
        .into()
    }
}

/// Auto, H.264, VP9 and VP8, and a line saying what will encode the
/// chosen one. While sharing, show the encoder reported by WebRTC.
fn codec_choice<'a>(codec: Codec, planned: Choice, running: Option<&Encoder>) -> El<'a> {
    let note = match (running, codec, planned.hardware) {
        (None, Codec::Auto, _) if cfg!(target_arch = "wasm32") => {
            "Your browser’s VP8 encoder.".to_owned()
        }
        (None, ..) if cfg!(target_arch = "wasm32") => {
            "Your browser encodes it, on the graphics card if it can.".to_owned()
        }
        (Some(e), _, Some(_)) if !e.hardware => {
            format!(
                "Now {}: the graphics card's encoder didn't start.",
                e.describe()
            )
        }
        (Some(e), ..) => format!("Now {}.", e.describe()),
        (None, _, Some(h)) => format!("H.264 on your graphics card ({}).", h.name()),
        (None, Codec::Auto, None) => "VP8 in software: no hardware encoder found.".to_owned(),
        (None, Codec::H264, None) => {
            "In software (OpenH264): no hardware encoder found.".to_owned()
        }
        (None, Codec::Vp9, None) => "In software: sharper text than VP8, for more CPU.".to_owned(),
        (None, Codec::Vp8, None) => "In software, as most clients send.".to_owned(),
    };
    let hardware = running.map_or(planned.hardware.is_some(), |e| e.hardware);
    column![
        segmented(Codec::ALL.map(|c| {
            (
                format!("go-live-codec-{}", c.tag()),
                c.label().to_owned(),
                codec == c,
                GoLiveMsg::Codec(c),
            )
        })),
        tag(
            "go-live-codec-note",
            if hardware { "hardware" } else { "software" },
            note.clone(),
            text(note).size(12).color(pal().text_secondary),
        ),
    ]
    .spacing(6)
    .into()
}

fn section<'a>(title: &'a str, content: impl Into<El<'a>>) -> El<'a> {
    column![label(title), content.into()].spacing(6).into()
}

/// The screens and windows to choose from, where the desktop has no picker
/// of its own to ask (Windows).
#[cfg(windows)]
fn source_list<'a>(
    sources: &[crate::desktop_call::ShareSource],
    chosen: Option<&str>,
    loading: bool,
) -> El<'a> {
    if sources.is_empty() {
        return text(if loading {
            "Looking for screens and windows…"
        } else {
            "No screen or window to share was found."
        })
        .size(12)
        .color(pal().text_secondary)
        .into();
    }
    let rows = sources.iter().enumerate().map(|(i, source)| {
        let picked = chosen == Some(source.id.as_str());
        tag(
            format!("go-live-source-{i}"),
            if picked { "selected" } else { "" },
            source.to_string(),
            choice_item(
                source.to_string(),
                picked,
                Some(Msg::GoLive(GoLiveMsg::Source(source.id.clone()))),
            ),
        )
    });
    // Tall enough for a handful; the rest scroll.
    container(scrollable(Column::with_children(rows).spacing(2)).width(Fill))
        .max_height(170)
        .padding(4)
        .width(Fill)
        .style(|_| surface(pal().bg_input, 6.))
        .into()
}

/// Where the share comes from: a card with its icon and a line about it,
/// outlined in blurple while chosen.
#[cfg(target_os = "linux")]
fn source_card<'a>(
    name: &'static str,
    glyph: Icon,
    title: &'a str,
    detail: &'a str,
    chosen: bool,
    pick: Pick,
) -> El<'a> {
    let badge = container(icon(
        glyph,
        20.,
        if chosen {
            pal().text_strong
        } else {
            pal().icon
        },
    ))
    .center_x(36)
    .center_y(36)
    .style(|_| surface(pal().bg_input, 6.));
    let radio = container(Space::new().width(8).height(8))
        .center_x(18)
        .center_y(18)
        .style(move |_| container::Style {
            background: chosen.then(|| pal().text_active.into()),
            border: Border {
                color: if chosen {
                    pal().accent
                } else {
                    pal().text_secondary
                },
                width: if chosen { 5. } else { 2. },
                radius: 9.0.into(),
            },
            ..Default::default()
        });
    let card = button(
        row![
            badge,
            column![
                text(title).size(14).font(BOLD).color(pal().text_strong),
                text(detail).size(12).color(pal().text_secondary),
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
                pal().row_hover
            } else {
                pal().bg_secondary
            }
            .into(),
        ),
        border: Border {
            color: if chosen { pal().accent } else { pal().border },
            width: if chosen { 2. } else { 1. },
            radius: 8.0.into(),
        },
        text_color: pal().text_strong,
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
                        (true, _) => pal().accent,
                        (false, true) => pal().selected,
                        (false, false) => pal().bg_input,
                    }
                    .into(),
                ),
                text_color: if chosen {
                    Color::WHITE
                } else {
                    pal().text_normal
                },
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
fn footer<'a>(sharing: bool, ready: bool) -> El<'a> {
    let mut line = Row::new().spacing(8).align_y(Center);
    if sharing {
        let stop = button(text("Stop streaming").size(13).font(BOLD))
            .padding([7, 10])
            .style(|theme, s| {
                let mut style = menu_item(theme, s);
                style.text_color = if matches!(s, button::Status::Hovered) {
                    Color::WHITE
                } else {
                    pal().danger
                };
                if matches!(s, button::Status::Hovered | button::Status::Pressed) {
                    style.background = Some(pal().button_danger_hover.into());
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
    .on_press_maybe(ready.then_some(Msg::GoLive(GoLiveMsg::Confirm)));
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
