//! The call's controls as Discord lays them out (calls plan U1): a Voice
//! Connected panel above the user panel, with the call's status, a link back
//! to its stage, Disconnect, and the Camera and Screen buttons; and Mute and
//! Deafen in the user panel, each with a menu of devices. They work before
//! joining too, and the call starts muted or deafened.
//!
//! Devices, input mode, processing and the camera are on the Voice & Video
//! settings page (U2, user_settings.rs), which the device menus open. Each
//! participant's volume is in their right-click menu (U3, context_menu.rs).
//! Screen opens the Go Live sheet (U4, go_live.rs), which also picks the
//! sound sent with the share. A Voice Settings popup from the panel's gear
//! links to the page and says whether shared audio plays.
//!
//! The signal beside "Voice Connected" takes the connection's colour (calls
//! plan C4, desktop_call/connection.rs): hovering shows the ping, clicking
//! opens ping, packet loss, the last minute's graph, the server and the
//! encoder of each video we send (calls plan C1). Under
//! Disconnect, Discord's noise suppression toggle switches A2's setting,
//! which the Voice & Video page shows and saves too.
//!
//! Every control is tagged for the QA control map (qa_layout.rs).
use super::{BOLD, El, Msg, label, popover, surface, user_settings::Page};
use crate::hotkeys;
use crate::palette::pal;
use crate::{
    App,
    call_devices::Port,
    call_settings::{Change, Event, Noise, PeerVoiceChange},
    desktop_call::{
        ActiveCall, Connection, Encoder, GoLiveMsg, Peer, Quality, TalkGate, VideoInput, VoiceMenu,
        can_share,
    },
    qa_layout::tag,
};
use iced::{
    Alignment::Center,
    Border, Color, Fill, Length, Padding, Point, Rectangle, Renderer, Theme, mouse,
    widget::{
        Column, Space, button,
        canvas::{self, Canvas, Path, Stroke},
        checkbox, column, container, row, scrollable, text, tooltip,
    },
};

use super::go_live::SHEET_WIDTH;
use super::icons::{Icon, hover_icon, icon, with_tip};

const SETTINGS_WIDTH: f32 = 300.;
const CONNECTION_WIDTH: f32 = 260.;

/// The call is running: not ending or ended.
fn running(call: &ActiveCall) -> bool {
    !call.cancel.is_closed()
}

fn connected(call: &ActiveCall) -> bool {
    call.label == "Connected" || call.label.starts_with("In voice ·")
}

impl App {
    /// The call's status for its panel and its colour.
    fn call_status(call: &ActiveCall) -> (&str, Color) {
        if !running(call) {
            (call.label.as_str(), pal().text_secondary)
        } else if connected(call) {
            ("Voice Connected", pal().positive)
        } else {
            (call.label.as_str(), pal().warning)
        }
    }

    /// "Room / Space": the call's room and a space it's in.
    fn call_place(&self, call: &ActiveCall) -> String {
        let room = self.live.list.get(&call.room);
        let name = room.map_or(if call.group { "Voice room" } else { "DM" }, |r| {
            r.name.as_str()
        });
        let space = self
            .live
            .children
            .iter()
            .find(|(_, rooms)| rooms.contains(&call.room))
            .and_then(|(space, _)| self.live.list.get(space));
        match space {
            Some(space) if call.group => format!("{name} / {}", space.name),
            _ => name.to_owned(),
        }
    }

    /// The Voice Connected panel, while there's a call.
    pub(super) fn voice_panel(&self) -> Option<El<'_>> {
        let call = self.call.as_ref()?;
        let active = running(call);
        let mode = call.audio.borrow();
        let (status, color) = Self::call_status(call);
        let disconnect = button(hover_icon(
            Icon::PhoneOff,
            20.,
            32.,
            pal().icon,
            pal().text_strong,
        ))
        .padding(0)
        .style(plain)
        .on_press_maybe(active.then_some(Msg::EndCall));
        let settings_open = self.voice_popup == Some(VoiceMenu::Settings);
        let settings = button(hover_icon(
            Icon::Gear,
            18.,
            32.,
            if settings_open {
                pal().text_strong
            } else {
                pal().icon
            },
            pal().text_strong,
        ))
        .padding(0)
        .style(plain)
        .on_press(Msg::VoiceMenu(
            (!settings_open).then_some(VoiceMenu::Settings),
        ));
        let header = row![
            self.connection_signal(call, color),
            tag(
                "call-status",
                if active && connected(call) {
                    "connected"
                } else {
                    ""
                },
                "",
                text(status)
                    .size(14)
                    .font(BOLD)
                    .color(color)
                    .wrapping(text::Wrapping::None),
            ),
            Space::new().width(Fill),
            tag(
                "voice-settings-open",
                if settings_open { "on" } else { "off" },
                "Voice Settings",
                with_tip(settings, "Voice Settings", tooltip::Position::Top),
            ),
            tag(
                "disconnect",
                "",
                "Disconnect",
                with_tip(disconnect, "Disconnect", tooltip::Position::Top),
            ),
        ]
        .spacing(6)
        .align_y(Center);
        // The room's name opens its stage, as Discord's link does.
        let place = button(
            text(self.call_place(call))
                .size(12)
                .color(pal().text_secondary)
                .wrapping(text::Wrapping::None),
        )
        .padding(0)
        .style(|_, s| button::Style {
            text_color: if s == button::Status::Hovered {
                pal().text_strong
            } else {
                pal().text_secondary
            },
            ..Default::default()
        })
        .on_press_maybe(active.then_some(Msg::ReturnToCall(call.id)));
        let place = container(tag("call-room", "", "Open the call", place))
            .width(Fill)
            .padding(Padding {
                left: 24.,
                ..Padding::ZERO
            })
            .clip(true);
        // Noise suppression at hand, as on Discord: A2's setting, which the
        // Voice & Video page shows and saves too. Off, or back to the last
        // suppressor chosen there.
        let noise_on = self.voice.voice.noise_suppression;
        let noise_tip = match self.voice.voice.noise() {
            Noise::Off => "Noise suppression: off",
            Noise::Standard => "Noise suppression: Standard",
            Noise::Strong => "Noise suppression: Strong",
        };
        let noise = button(hover_icon(
            if noise_on {
                Icon::Waveform
            } else {
                Icon::WaveformOff
            },
            18.,
            24.,
            pal().icon,
            pal().text_strong,
        ))
        .padding(0)
        .style(plain)
        .on_press_maybe(
            active.then_some(Msg::Voice(Event::Set(Change::NoiseSuppression(!noise_on)))),
        );
        let place = row![
            place,
            tag(
                "noise-suppression",
                if noise_on { "on" } else { "off" },
                noise_tip,
                with_tip(noise, noise_tip, tooltip::Position::Top),
            ),
        ]
        .align_y(Center);
        let mut media = row![].spacing(8);
        for (input, glyph, name) in [
            (VideoInput::Camera, Icon::Video, "camera"),
            (VideoInput::Window, Icon::ScreenShare, "screen"),
        ] {
            let slot = input as usize;
            let requested = mode.video[slot].is_some();
            let live = call.video_status[slot].live;
            let fill = match (requested, live) {
                (true, true) => pal().go_live_on,
                (true, false) => pal().go_live_starting,
                _ => pal().panel_button,
            };
            let tip = input.control(requested, live);
            // Screen opens Go Live; while sharing (or starting), it stops.
            let action = if input == VideoInput::Window && !requested {
                Msg::GoLive(GoLiveMsg::Open)
            } else {
                Msg::ToggleVideo(input)
            };
            let control = button(
                container(icon(glyph, 20., pal().text_strong))
                    .center_x(Fill)
                    .center_y(32),
            )
            .width(Fill)
            .padding(0)
            .style(move |_, status| {
                let background = match status {
                    button::Status::Hovered | button::Status::Pressed => Color {
                        r: fill.r + 0.06,
                        g: fill.g + 0.06,
                        b: fill.b + 0.06,
                        ..fill
                    },
                    button::Status::Disabled => Color { a: 0.45, ..fill },
                    _ => fill,
                };
                button::Style {
                    background: Some(background.into()),
                    border: Border::default().rounded(8),
                    ..Default::default()
                }
            })
            .on_press_maybe(
                (active && (input == VideoInput::Camera || can_share())).then_some(action),
            );
            let state = match (requested, live) {
                (true, true) => "live",
                (true, false) => "starting",
                _ => "off",
            };
            media = media.push(
                container(tag(
                    name,
                    state,
                    tip,
                    with_tip(control, tip, tooltip::Position::Top),
                ))
                .width(Length::FillPortion(1)),
            );
        }
        let notes = self.call_notes(call, &mode);
        let panel = column![header, place, media]
            .push(tag("call-notes", "", "", notes))
            .spacing(6);
        Some(
            container(panel)
                .width(Fill)
                .padding(Padding {
                    top: 9.,
                    bottom: 8.,
                    left: 10.,
                    right: 8.,
                })
                .style(|_| surface(pal().bg_secondary_alt, 0.))
                .into(),
        )
    }

    /// The panel's signal: the connection's colour once connected, its ping
    /// on hover, and connection info on a click.
    fn connection_signal<'a>(&'a self, call: &'a ActiveCall, status: Color) -> El<'a> {
        let live = running(call) && connected(call);
        let (quality, ping) = {
            let link = call.connection.borrow();
            (link.quality(), link.ping())
        };
        let color = match quality {
            _ if !live => status,
            Quality::Unknown => status,
            quality => quality_color(quality),
        };
        let open = running(call) && self.voice_popup == Some(VoiceMenu::Connection);
        let tip = match ping {
            Some(ping) if live => format!("Ping: {} ms", ping.round()),
            _ if live => "Checking the connection…".to_owned(),
            _ => "Connection info".to_owned(),
        };
        let signal = button(icon(Icon::Signal, 18., color))
            .padding(0)
            .style(plain)
            .on_press_maybe(
                running(call).then_some(Msg::VoiceMenu((!open).then_some(VoiceMenu::Connection))),
            );
        // No tooltip over its own open popover.
        let signal: El<'a> = if open {
            signal.into()
        } else {
            with_tip(signal, tip.clone(), tooltip::Position::Top)
        };
        popover::popover(
            tag(
                "connection",
                if live { quality.name() } else { "unknown" },
                tip,
                signal,
            ),
            open.then(|| connection_info(&call.connection.borrow(), &call.incoming_audio.borrow())),
            popover::Place::Below,
            Msg::VoiceMenu(None),
        )
    }

    /// The call's status lines under the panel's controls, one per line:
    /// push-to-talk, camera and share errors, device failures, app audio.
    fn call_notes<'a>(
        &'a self,
        call: &'a ActiveCall,
        mode: &crate::desktop_call::AudioMode,
    ) -> El<'a> {
        let note = |s: String| -> El<'a> { text(s).size(12).color(pal().text_secondary).into() };
        let mut notes = Column::new().spacing(2);
        if mode.talk != TalkGate::Open {
            notes = notes.push(note(if mode.deafened {
                "Undeafen to use push-to-talk.".into()
            } else if mode.muted {
                "Unmute to use push-to-talk.".into()
            } else {
                let window = hotkeys::window_key(self.voice.talk_key.as_deref());
                self.hotkeys
                    .hint(mode.talk != TalkGate::Waiting, &hotkeys::label(&window))
            }));
        }
        for status in &call.video_status {
            if !status.label.is_empty() {
                notes = notes.push(note(status.label.clone()));
            }
        }
        let screen = VideoInput::Window as usize;
        if call.video_status[screen].live && mode.video[screen].is_some() {
            notes = notes.push(note(if call.app_note.is_empty() {
                "No stream audio · choose it in Stream settings.".into()
            } else {
                call.app_note.clone()
            }));
        }
        // While sharing, Stream settings is at hand here too, as Discord's
        // panel has it, not only on your own tile on the stage.
        if mode.video[screen].is_some() {
            let open = self.voice_popup == Some(VoiceMenu::GoLive);
            let link = button(text("Stream settings").size(12))
                .padding(0)
                .style(move |_, s| button::Style {
                    text_color: if open || s == button::Status::Hovered {
                        pal().text_strong
                    } else {
                        pal().text_link
                    },
                    ..Default::default()
                })
                .on_press_maybe(running(call).then(|| {
                    if open {
                        Msg::VoiceMenu(None)
                    } else {
                        Msg::GoLive(GoLiveMsg::Open)
                    }
                }));
            notes = notes.push(tag(
                "stream-settings-panel",
                if open { "on" } else { "off" },
                "Stream settings",
                link,
            ));
        }
        // Someone shares their screen: whether its sound plays, at hand.
        if call.previews.remote_share() {
            let id = call.id;
            notes = notes.push(tag(
                "share-sound-panel",
                if mode.share_silent { "off" } else { "on" },
                "",
                checkbox(!mode.share_silent)
                    .label("Play shared audio")
                    .size(14)
                    .text_size(12)
                    .on_toggle_maybe(
                        running(call).then_some(move |enabled| Msg::SetShareSound(id, enabled)),
                    ),
            ));
        }
        if call.mic_error {
            notes = notes.push(note(
                "Microphone unavailable · choose an input under Mute's menu.".into(),
            ));
        }
        if call.speaker_error {
            notes = notes.push(note(
                "Speaker unavailable · choose an output under Deafen's menu.".into(),
            ));
        }
        notes.into()
    }

    /// Mute and Deafen, each with its device menu's chevron, for the user
    /// panel. They work with or without a call.
    pub(super) fn voice_buttons(&self) -> El<'_> {
        let local = &self.local_audio;
        let (muted, deafened) = (local.muted, local.deafened);
        let mic_off = muted || deafened;
        let mic_tip = if deafened {
            "Mic muted while deafened"
        } else if muted {
            "Unmute"
        } else {
            "Mute"
        };
        let mute = self.voice_toggle(
            "mute",
            if deafened {
                "deafened"
            } else if muted {
                "on"
            } else {
                "off"
            },
            if mic_off { Icon::MicOff } else { Icon::Mic },
            mic_off,
            mic_tip,
            (!deafened).then_some(Msg::ToggleMic),
            VoiceMenu::Input,
        );
        let deafen = self.voice_toggle(
            "deafen",
            if deafened { "on" } else { "off" },
            if deafened {
                Icon::HeadphonesOff
            } else {
                Icon::Headphones
            },
            deafened,
            if deafened { "Undeafen" } else { "Deafen" },
            Some(Msg::ToggleDeafen),
            VoiceMenu::Output,
        );
        row![mute, deafen].align_y(Center).into()
    }

    /// One of Mute and Deafen: its button and its menu's chevron.
    #[allow(clippy::too_many_arguments)]
    fn voice_toggle(
        &self,
        name: &'static str,
        state: &'static str,
        glyph: Icon,
        off: bool,
        tip: &'static str,
        action: Option<Msg>,
        menu: VoiceMenu,
    ) -> El<'_> {
        let color = if off { pal().danger } else { pal().icon };
        let hover = if off { pal().danger } else { pal().text_strong };
        let main = button(hover_icon(glyph, 20., 30., color, hover))
            .padding(0)
            .style(hovered)
            .on_press_maybe(action);
        let open = self.voice_popup == Some(menu);
        let chevron = button(
            container(icon(
                Icon::ChevronDown,
                10.,
                if open { pal().text_strong } else { pal().icon },
            ))
            .center_x(12)
            .center_y(30),
        )
        .padding(0)
        .style(hovered)
        .on_press(Msg::VoiceMenu((!open).then_some(menu)));
        let (menu_name, menu_tip) = match menu {
            VoiceMenu::Input => ("mute-menu", "Input Options"),
            _ => ("deafen-menu", "Output Options"),
        };
        // No tooltip over its own open menu.
        let chevron: El<'_> = if open {
            chevron.into()
        } else {
            with_tip(chevron, menu_tip, tooltip::Position::Top)
        };
        let chevron = popover::popover(
            tag(
                menu_name,
                if open { "on" } else { "off" },
                menu_tip,
                chevron,
            ),
            open.then(|| self.device_menu(menu)),
            popover::Place::Below,
            Msg::VoiceMenu(None),
        );
        row![
            tag(
                name,
                state,
                tip,
                with_tip(main, tip, tooltip::Position::Top)
            ),
            chevron
        ]
        .align_y(Center)
        .into()
    }

    /// A device menu: the inputs or outputs, the chosen one ticked, then
    /// Refresh and Voice Settings (the Voice & Video page).
    fn device_menu(&self, menu: VoiceMenu) -> El<'_> {
        let local = &self.local_audio;
        let (port, title, prefix) = match menu {
            VoiceMenu::Input => (Port::Mic, "INPUT DEVICE", "input"),
            _ => (Port::Speaker, "OUTPUT DEVICE", "output"),
        };
        let route = local.route(port);
        let chosen = local.devices.selected(port, &route);
        let mut items = column![container(label(title)).padding([4, 8])].spacing(1);
        // A chosen device that's gone shows as unavailable, first.
        let listed = local.devices.list(port);
        let unavailable = (!listed.contains(&chosen)).then(|| chosen.clone());
        for (i, choice) in unavailable.iter().chain(listed).enumerate() {
            let selected = *choice == chosen;
            let line = row![
                text(choice.to_string())
                    .size(14)
                    .width(Fill)
                    .wrapping(text::Wrapping::WordOrGlyph),
            ]
            .extend(selected.then(|| icon(Icon::Check, 16., pal().text_strong)))
            .spacing(6)
            .align_y(Center);
            let item = button(line)
                .width(Fill)
                .padding([6, 8])
                .style(menu_item)
                .on_press_maybe(
                    listed
                        .contains(choice)
                        .then(|| Msg::SelectDevice(port, choice.clone())),
                );
            items = items.push(tag(
                format!("{prefix}-device-{i}"),
                if selected { "selected" } else { "" },
                "",
                item,
            ));
        }
        if let Some(error) = local.list_error {
            items = items
                .push(container(text(error).size(12).color(pal().text_secondary)).padding([4, 8]));
        }
        let refresh = button(
            text(if local.loading {
                "Looking for devices…"
            } else {
                "Refresh devices"
            })
            .size(14),
        )
        .width(Fill)
        .padding([6, 8])
        .style(menu_item)
        .on_press_maybe((!local.loading).then_some(Msg::RefreshDevices));
        let settings = button(
            row![
                text("Voice Settings").size(14).width(Fill),
                icon(Icon::Gear, 16., pal().icon)
            ]
            .align_y(Center),
        )
        .width(Fill)
        .padding([6, 8])
        .style(menu_item)
        .on_press(Msg::SettingsPage(Page::Voice));
        items = items
            .push(separator())
            .push(tag(format!("{prefix}-refresh"), "", "", refresh))
            .push(tag(format!("{prefix}-settings"), "", "", settings));
        tag(
            format!("{prefix}-menu"),
            "",
            "",
            container(items)
                .width(240)
                .padding(6)
                .style(|_| container::Style {
                    border: Border {
                        color: pal().border_card,
                        width: 1.,
                        radius: 8.0.into(),
                    },
                    ..surface(pal().bg_floating, 8.)
                }),
        )
    }

    /// The bottom of the sidebar: the Voice Connected panel during a call,
    /// then the user panel, with the voice settings popup beside them.
    pub(super) fn call_corner<'a>(&'a self, user_panel: El<'a>) -> El<'a> {
        // The panel's slot is always there, so the user panel keeps its
        // place, and its widgets their state, as calls come and go.
        let panel = self
            .voice_panel()
            .unwrap_or_else(|| Space::new().height(0).into());
        let corner = column![panel, user_panel];
        self.with_voice_settings(corner)
    }

    /// `anchor` with the voice settings popup or the Go Live sheet beside
    /// it while one is open: right of it, at the window's foot, so the
    /// voice roster and Mute and Deafen stay in sight.
    pub(super) fn with_voice_settings<'a>(&'a self, anchor: impl Into<El<'a>>) -> El<'a> {
        let (popup, width) = match self.voice_popup {
            Some(VoiceMenu::Settings) => (Some(self.voice_settings()), SETTINGS_WIDTH),
            Some(VoiceMenu::GoLive) => (self.go_live_sheet(), SHEET_WIDTH),
            _ => (None, SETTINGS_WIDTH),
        };
        popover::popover(
            anchor,
            popup,
            // The popup is `width` wide: its left edge 8 px right of the
            // anchor's. Dropped far below, it's moved up to fit.
            popover::Place::UnderCorner {
                inset: -(width + 8.),
                drop: 10_000.,
            },
            Msg::VoiceMenu(None),
        )
    }

    /// Where the call is shown without the sidebar (theater, account
    /// settings, the sign-in page): the panel and Mute and Deafen.
    pub(super) fn call_dock_compact(&self) -> Option<El<'_>> {
        let panel = self.voice_panel()?;
        let buttons = container(
            row![Space::new().width(Fill), self.voice_buttons()]
                .align_y(Center)
                .spacing(4),
        )
        .width(Fill)
        .padding([4, 8])
        .style(|_| surface(pal().bg_secondary_alt, 0.));
        Some(
            self.with_voice_settings(
                container(column![panel, buttons])
                    .width(240)
                    .style(|_| container::Style {
                        border: Border::default().rounded(8),
                        ..surface(pal().bg_secondary_alt, 8.)
                    })
                    .clip(true),
            ),
        )
    }

    /// The call's settings that have no other home yet, and the way to the
    /// Voice & Video page, which has the rest.
    fn voice_settings(&self) -> El<'_> {
        let call = self.call.as_ref().filter(|c| running(c));
        let page = button(
            row![
                text("Voice & Video settings").size(13).width(Fill),
                icon(Icon::ChevronRight, 14., pal().icon)
            ]
            .align_y(Center),
        )
        .width(Fill)
        .padding([6, 8])
        .style(menu_item)
        .on_press(Msg::SettingsPage(Page::Voice));
        let mut body = column![
            text("Voice Settings")
                .size(16)
                .font(BOLD)
                .color(pal().text_strong),
            column![
                text("Devices, input mode, voice processing and the camera:")
                    .size(12)
                    .color(pal().text_secondary),
                tag("voice-settings-page", "", "", page),
            ]
            .spacing(4),
        ]
        .spacing(10)
        .width(Fill);
        if let Some(call) = call {
            if let Some(peer) = call.peer.as_deref() {
                body = body.push(self.dm_peer_settings(call, peer));
            } else {
                body = body.push(text("Right-click a participant for volume, noise suppression and automatic gain.")
                    .size(12).color(pal().text_secondary));
            }
            body = body.push(self.share_settings(call));
        }
        let scrollbar = scrollable::Scrollbar::new()
            .width(4)
            .scroller_width(4)
            .spacing(4);
        tag(
            "voice-settings",
            "",
            "",
            container(
                scrollable(container(body).padding(Padding {
                    right: 10.,
                    ..Padding::ZERO
                }))
                .direction(scrollable::Direction::Vertical(scrollbar)),
            )
            .width(SETTINGS_WIDTH)
            .max_height(560)
            .padding(Padding {
                top: 12.,
                bottom: 12.,
                left: 14.,
                right: 4.,
            })
            .style(|_| container::Style {
                border: Border {
                    color: pal().border_card,
                    width: 1.,
                    radius: 8.0.into(),
                },
                ..surface(pal().bg_floating, 8.)
            }),
        )
    }

    fn dm_peer_settings(&self, call: &ActiveCall, peer: &str) -> El<'static> {
        let settings = call.audio.borrow().peer_voice(peer);
        let id = call.id;
        let who = peer.to_owned();
        let change = move |setting| Msg::Participant(id, who.clone(), Peer::Voice(setting));
        let mut choices = row![].spacing(3);
        for (name, noise) in Noise::CHOICES {
            let selected = settings.noise == noise;
            let pick = super::server_settings::segment(
                name,
                selected,
                Some(change(PeerVoiceChange::Noise(noise))),
            );
            choices = choices.push(tag(
                format!("dm-noise-{}", name.to_ascii_lowercase()),
                if selected { "on" } else { "off" },
                "",
                pick,
            ));
        }
        column![
            label("INCOMING VOICE"),
            text(format!("Only changes how you hear {}.", self.someone(peer)))
                .size(12)
                .color(pal().text_secondary),
            text("Noise suppression").size(13),
            choices,
            tag(
                "dm-automatic-gain",
                if settings.automatic_gain { "on" } else { "off" },
                "",
                checkbox(settings.automatic_gain)
                    .label("Automatic gain")
                    .size(16)
                    .text_size(13)
                    .on_toggle(move |on| change(PeerVoiceChange::AutomaticGain(on)))
            ),
        ]
        .spacing(5)
        .into()
    }

    /// Whether shared audio plays. The sound you send with your own share
    /// is chosen in the Go Live sheet.
    fn share_settings<'a>(&'a self, call: &'a ActiveCall) -> El<'a> {
        let mode = call.audio.borrow();
        let id = call.id;
        column![
            label("SCREEN SHARE AUDIO"),
            text("The sound you stream: Stream settings, while you share.")
                .size(12)
                .color(pal().text_secondary),
        ]
        .spacing(5)
        .push(tag(
            "share-sound",
            if mode.share_silent { "off" } else { "on" },
            "",
            checkbox(!mode.share_silent)
                .label("Play shared audio")
                .size(16)
                .text_size(13)
                .on_toggle(move |enabled| Msg::SetShareSound(id, enabled)),
        ))
        .into()
    }
}

/// A choice in a list: its label, ticked when chosen.
pub(super) fn choice_item(label: String, chosen: bool, action: Option<Msg>) -> El<'static> {
    let line = row![
        text(label)
            .size(13)
            .width(Fill)
            .wrapping(text::Wrapping::WordOrGlyph)
    ]
    .extend(chosen.then(|| icon(Icon::Check, 14., pal().text_strong)))
    .spacing(6)
    .align_y(Center);
    button(line)
        .width(Fill)
        .padding([4, 8])
        .style(move |theme, status| {
            let mut style = menu_item(theme, status);
            if chosen {
                style.background = Some(pal().selected.into());
                style.text_color = pal().text_active;
            }
            style
        })
        .on_press_maybe(action)
        .into()
}

/// The signal's colour for a measured connection, as Discord's.
fn quality_color(quality: Quality) -> Color {
    match quality {
        Quality::Good => pal().positive,
        Quality::Fair => pal().warning,
        Quality::Poor => pal().danger,
        Quality::Unknown => pal().text_secondary,
    }
}

/// The signal's popover: the connection's verdict, the last minute's ping,
/// then ping, loss each way, the server and the route. Each figure is
/// tagged for the QA control map with its value as the tooltip.
fn connection_info(
    link: &Connection,
    incoming: &crate::desktop_call::IncomingAudio,
) -> El<'static> {
    let quality = link.quality();
    let verdict = match quality {
        Quality::Good => "Good",
        Quality::Fair => "Fair",
        Quality::Poor => "Poor",
        Quality::Unknown => "Measuring…",
    };
    let ms = |ping: Option<f32>| ping.map_or("—".to_owned(), |p| format!("{} ms", p.round()));
    let share = |loss: Option<f32>| loss.map_or("—".to_owned(), |l| format!("{:.1} %", l * 100.));
    let line = |name: &'static str, label: &'static str, value: String| -> El<'static> {
        tag(
            name,
            "",
            value.clone(),
            row![
                text(label).size(12).color(pal().text_secondary).width(Fill),
                text(value).size(12).color(pal().text_strong),
            ]
            .spacing(8),
        )
    };
    // Which encoder each video we send runs on (calls plan C1): the map's
    // state says hardware or software, its tip the codec and libwebrtc's
    // name for the encoder.
    let encoder = |name: &'static str, label: &'static str, e: Option<&Encoder>| -> El<'static> {
        let value = e.map_or("—".to_owned(), Encoder::describe);
        tag(
            name,
            match e {
                Some(e) if e.hardware => "hardware",
                Some(_) => "software",
                None => "",
            },
            e.map_or(String::new(), |e| {
                format!("{}: {}", e.codec, e.implementation)
            }),
            row![
                text(label).size(12).color(pal().text_secondary).width(Fill),
                text(value).size(12).color(pal().text_strong),
            ]
            .spacing(8),
        )
    };
    let mut body = column![
        row![
            text("Connection")
                .size(14)
                .font(BOLD)
                .color(pal().text_strong)
                .width(Fill),
            tag(
                "connection-quality",
                quality.name(),
                verdict,
                text(verdict)
                    .size(12)
                    .font(BOLD)
                    .color(if quality == Quality::Unknown {
                        pal().text_secondary
                    } else {
                        quality_color(quality)
                    }),
            ),
        ]
        .align_y(Center),
        Canvas::new(Graph {
            pings: link.pings().collect(),
        })
        .width(Fill)
        .height(64),
        text("Ping over the last minute")
            .size(11)
            .color(pal().text_secondary),
        line("connection-ping", "Ping", ms(link.ping())),
        line(
            "connection-average",
            "Average ping",
            ms(link.average_ping())
        ),
        line(
            "connection-outbound-loss",
            "Outbound packet loss",
            share(link.outbound_loss()),
        ),
        line(
            "connection-inbound-loss",
            "Inbound packet loss",
            share(link.inbound_loss()),
        ),
        line(
            "connection-server",
            "Server",
            link.server.clone().unwrap_or_else(|| "Unknown".into()),
        ),
        line(
            "connection-route",
            "Route",
            link.route.unwrap_or("—").to_owned(),
        ),
        encoder(
            "connection-screen-encoder",
            "Screen encoder",
            link.screen.as_ref()
        ),
        encoder(
            "connection-camera-encoder",
            "Camera encoder",
            link.camera.as_ref()
        ),
    ]
    .spacing(6);
    if !incoming.is_empty() {
        let mut devices = Column::new().spacing(6);
        for ((user, device), state) in incoming {
            devices = devices.push(tag(
                format!("incoming-audio:{user}:{device}"),
                "",
                *state,
                column![
                    text(user.clone()).size(12),
                    text(format!("{device} · {state}"))
                        .size(12)
                        .color(pal().text_secondary),
                ],
            ));
        }
        body = body
            .push(label("INCOMING AUDIO"))
            .push(container(scrollable(devices)).max_height(144));
    }
    tag(
        "connection-info",
        quality.name(),
        "",
        container(body)
            .width(CONNECTION_WIDTH)
            .padding(12)
            .style(|_| container::Style {
                border: Border {
                    color: pal().border_card,
                    width: 1.,
                    radius: 8.0.into(),
                },
                ..surface(pal().bg_floating, 8.)
            }),
    )
}

/// The last minute's ping as a line, newest at the right, coloured by
/// bucket, with the amber and red thresholds where the scale reaches them.
/// Gaps (reconnecting) break the line.
struct Graph {
    pings: Vec<Option<f32>>,
}

/// The graph's top: a round figure above the minute's worst ping.
fn graph_scale(pings: &[Option<f32>]) -> f32 {
    let worst = pings.iter().flatten().copied().fold(0., f32::max) * 1.1;
    [
        100., 200., 300., 500., 750., 1000., 1500., 2000., 3000., 5000.,
    ]
    .into_iter()
    .find(|step| worst <= *step)
    .unwrap_or_else(|| (worst / 1000.).ceil() * 1000.)
}

impl canvas::Program<Msg> for Graph {
    type State = ();
    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        use crate::desktop_call::{FAIR_PING, POOR_PING, WINDOW};
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        frame.fill(
            &Path::rounded_rectangle(Point::ORIGIN, bounds.size(), 4.0.into()),
            pal().graph_bg,
        );
        let scale = graph_scale(&self.pings);
        let y = |ping: f32| h - 4. - (h - 8.) * (ping / scale).min(1.);
        for (limit, line) in [(FAIR_PING, pal().warning), (POOR_PING, pal().danger)] {
            if limit < scale {
                frame.stroke(
                    &Path::line(Point::new(0., y(limit)), Point::new(w, y(limit))),
                    Stroke::default()
                        .with_width(1.)
                        .with_color(Color { a: 0.35, ..line }),
                );
            }
        }
        frame.fill_text(canvas::Text {
            content: format!("{scale} ms"),
            position: Point::new(4., 2.),
            color: pal().text_secondary,
            size: 10.into(),
            ..canvas::Text::default()
        });
        let step = w / (WINDOW - 1) as f32;
        let n = self.pings.len();
        let at = |i: usize, ping: f32| Point::new(w - (n - 1 - i) as f32 * step, y(ping));
        for (i, ping) in self.pings.iter().enumerate() {
            let Some(ping) = *ping else { continue };
            let color = quality_color(Quality::of(Some(ping), None));
            match self.pings.get(i + 1).copied().flatten() {
                Some(next) => frame.stroke(
                    &Path::line(at(i, ping), at(i + 1, next)),
                    Stroke::default()
                        .with_width(2.)
                        .with_color(quality_color(Quality::of(Some(ping.max(next)), None))),
                ),
                // A lone reading, or the newest: a dot.
                None => frame.fill(&Path::circle(at(i, ping), 2.), color),
            }
        }
        vec![frame.into_geometry()]
    }
}

fn separator() -> El<'static> {
    container(
        container(Space::new())
            .width(Fill)
            .height(1)
            .style(|_| surface(pal().border, 0.)),
    )
    .padding([4, 6])
    .into()
}

fn plain(_: &iced::Theme, _: button::Status) -> button::Style {
    button::Style::default()
}

fn hovered(_: &iced::Theme, s: button::Status) -> button::Style {
    button::Style {
        background: matches!(s, button::Status::Hovered | button::Status::Pressed)
            .then(|| pal().selected.into()),
        border: Border::default().rounded(4),
        ..Default::default()
    }
}

pub(super) fn menu_item(_: &iced::Theme, s: button::Status) -> button::Style {
    let hovered = matches!(s, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: hovered.then(|| pal().panel_pick.into()),
        text_color: if hovered {
            Color::WHITE
        } else if s == button::Status::Disabled {
            pal().text_secondary
        } else {
            pal().text_normal
        },
        border: Border::default().rounded(4),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_graph_tops_out_at_a_round_figure_over_the_worst_ping() {
        assert_eq!(graph_scale(&[]), 100.);
        assert_eq!(graph_scale(&[None, Some(12.), Some(80.)]), 100.);
        assert_eq!(graph_scale(&[Some(95.)]), 200.);
        assert_eq!(graph_scale(&[Some(310.), None]), 500.);
        assert_eq!(graph_scale(&[Some(650.)]), 750.);
        assert_eq!(graph_scale(&[Some(4800.)]), 6000.);
    }
}
