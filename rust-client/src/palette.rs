//! The app's colours by what they're for, one set per theme (ROADMAP S1).
//! Views ask [`pal()`] for the current theme's colour of a role (the
//! sidebar's background, muted text, a danger button) and never write a
//! colour of their own. The theme is chosen in User Settings' Appearance
//! page and kept on this device (settings.rs); `App` applies it with
//! [`set`] as it changes, so the next frame draws in it.
//!
//! Dark is Discord's classic dark theme, the colours Untethered always had,
//! kept bit for bit: QA fixtures look for some of them (green speaking
//! rings, red badges). The few colours that are the same in every theme
//! stay plain: white text on a coloured fill (an accent button, a red
//! badge), black behind a video, a picture's scrim.
use iced::{Color, color};
use std::{cell::Cell, sync::LazyLock};

/// The themes on offer, as Discord's: Dark, Light, and the greyer Ash and
/// near-black Onyx (Nitro's on Discord).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    #[default]
    Dark,
    Light,
    Ash,
    Onyx,
}

impl Theme {
    /// In the order the Appearance page shows them, lightest first, as
    /// Discord's.
    pub const ALL: [Theme; 4] = [Theme::Light, Theme::Ash, Theme::Dark, Theme::Onyx];
    pub fn name(self) -> &'static str {
        match self {
            Theme::Dark => "Dark",
            Theme::Light => "Light",
            Theme::Ash => "Ash",
            Theme::Onyx => "Onyx",
        }
    }
    /// Its name in settings.json and the QA control map.
    pub fn key(self) -> &'static str {
        match self {
            Theme::Dark => "dark",
            Theme::Light => "light",
            Theme::Ash => "ash",
            Theme::Onyx => "onyx",
        }
    }
    pub fn palette(self) -> &'static Palette {
        match self {
            Theme::Dark => &DARK,
            Theme::Light => &LIGHT,
            Theme::Ash => &ASH,
            Theme::Onyx => &ONYX,
        }
    }
    /// Iced's theme, for the widgets drawn in Iced's own styles (sliders,
    /// switches, pick lists, scrollbars): one made from this palette. Dark
    /// keeps Iced's built-in dark theme, as before themes.
    pub fn iced(self) -> iced::Theme {
        static THEMES: LazyLock<[iced::Theme; 3]> = LazyLock::new(|| {
            [Theme::Light, Theme::Ash, Theme::Onyx].map(|t| {
                let p = t.palette();
                iced::Theme::custom(
                    t.name(),
                    iced::theme::Palette {
                        // As Iced's dark theme: the sidebar's grey.
                        background: p.bg_secondary,
                        text: p.text_normal,
                        primary: p.accent,
                        success: p.button_positive,
                        warning: p.warning,
                        danger: p.button_danger,
                    },
                )
            })
        });
        match self {
            Theme::Dark => iced::Theme::Dark,
            Theme::Light => THEMES[0].clone(),
            Theme::Ash => THEMES[1].clone(),
            Theme::Onyx => THEMES[2].clone(),
        }
    }
}

impl serde::Serialize for Theme {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.key())
    }
}
impl<'de> serde::Deserialize<'de> for Theme {
    /// A name this version doesn't know (a later version's theme) is Dark,
    /// rather than losing the device's other settings.
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let key = String::deserialize(d)?;
        Ok(Theme::ALL
            .into_iter()
            .find(|t| t.key() == key)
            .unwrap_or_default())
    }
}

thread_local! {
    /// The theme being drawn. Views and widget styles run on the UI thread.
    static CURRENT: Cell<Theme> = const { Cell::new(Theme::Dark) };
}

/// Draws in `theme` from the next frame on.
pub fn set(theme: Theme) {
    CURRENT.set(theme);
}
pub fn current() -> Theme {
    CURRENT.get()
}
/// The current theme's colours.
pub fn pal() -> &'static Palette {
    current().palette()
}

/// The initials discs of people and rooms without a picture: the same in
/// every theme, as the white initials on them.
pub const AVATAR_HUES: [Color; 5] = [
    color!(0x5865a1),
    color!(0x337a79),
    color!(0x95613d),
    color!(0x865b89),
    color!(0x536bab),
];

/// One theme's colours by role.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// Light text on dark backgrounds. Hover shades lighten a dark theme's
    /// fills and darken a light one's.
    pub dark: bool,

    // Background layers, back to front.
    /// The server rail; text fields; code block edges.
    pub bg_tertiary: Color,
    /// The channel sidebar; cards, modals and settings pages.
    pub bg_secondary: Color,
    /// The user panel under the sidebar.
    pub bg_secondary_alt: Color,
    /// The chat.
    pub bg_primary: Color,
    /// Tooltips, menus and other floating surfaces.
    pub bg_floating: Color,
    /// The composer and inputs on the chat.
    pub bg_input: Color,
    /// A room preview's banner for signed-out visitors.
    pub bg_preview: Color,
    /// A space's "Welcome to #channel" disc.
    pub bg_welcome: Color,
    /// Tooltips: dark in every theme, so they read over anything.
    pub tooltip_bg: Color,
    pub tooltip_text: Color,

    // Hover and selection.
    /// A hovered sidebar row or control.
    pub hover: Color,
    /// The open channel; a chosen row.
    pub selected: Color,
    /// A hovered message.
    pub row_hover: Color,
    /// A hovered control in a message's toolbar.
    pub tool_hover: Color,
    /// Selected text in fields.
    pub selection: Color,
    /// Selected text in messages.
    pub selection_text: Color,

    // Borders and dividers.
    /// Lines between sections; outlines of checkboxes and fields.
    pub border: Color,
    /// The edge of cards and dialogs.
    pub border_card: Color,
    /// The edge of menus and popovers.
    pub border_floating: Color,
    /// The edge of a message's hover toolbar.
    pub border_toolbar: Color,
    /// A hovered reaction's edge.
    pub border_hover: Color,
    /// A divider between a menu's groups.
    pub divider_menu: Color,
    /// The line under the sidebar's and chat's headers.
    pub divider_header: Color,
    /// The short line under Direct Messages in the server rail.
    pub divider_rail: Color,

    // Text.
    /// Headings and names: the brightest text.
    pub text_strong: Color,
    /// Secondary headings, interactive labels.
    pub text_secondary: Color,
    /// Message bodies.
    pub text_normal: Color,
    /// Read channels, timestamps, hints.
    pub text_muted: Color,
    /// Placeholders in empty fields.
    pub text_placeholder: Color,
    /// Text and icons hovered, pressed or chosen.
    pub text_active: Color,
    pub text_link: Color,
    pub text_link_hover: Color,
    /// Accent-coloured labels: Invite People, a file's icon.
    pub text_brand: Color,
    /// Explanations of why something can't be done; notices.
    pub text_warning: Color,
    /// Errors.
    pub text_danger: Color,
    /// A failed upload's line.
    pub text_danger_soft: Color,
    /// "Connected" in a voice channel's header.
    pub text_positive: Color,
    /// "PREVIEW" in the signed-out banner.
    pub text_preview: Color,

    // Icons.
    pub icon: Color,
    /// A control that can't be used.
    pub icon_off: Color,
    /// The # or speaker before a channel, the @ of mentions.
    pub icon_channel: Color,
    /// A muted channel's icon and name.
    pub icon_channel_muted: Color,
    pub text_channel_muted: Color,
    /// The empty part of a progress ring.
    pub icon_track: Color,

    // The accent (Discord's blurple).
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_disabled: Color,
    pub accent_disabled_text: Color,
    /// A chosen option's tint.
    pub accent_tint: Color,
    /// Text on an accent tint: your own reaction's count.
    pub accent_tint_text: Color,
    /// A hovered link on an accent banner.
    pub on_accent_hover: Color,
    /// The accent banners: new messages, older messages, upgrades.
    pub banner: Color,

    // Mentions and highlights.
    /// A mention pill's background and text.
    pub mention_bg: Color,
    pub mention_text: Color,
    /// A message you jumped to: its tint and the bar on its left.
    pub jump_bg: Color,
    pub jump_bar: Color,
    /// A message mentioning you.
    pub highlight_bg: Color,
    pub highlight_bar: Color,

    // Status.
    /// Online; speaking; Verified.
    pub positive: Color,
    /// Idle; a fair connection.
    pub warning: Color,
    /// Do Not Disturb; red badges; a muted microphone.
    pub danger: Color,
    pub offline: Color,
    /// The green tint behind "Verified device".
    pub positive_tint: Color,

    // Buttons.
    /// Grey buttons: Cancel, Back.
    pub button_secondary: Color,
    pub button_secondary_hover: Color,
    pub button_secondary_disabled: Color,
    /// Green buttons: Join, Accept, Save.
    pub button_positive: Color,
    pub button_positive_hover: Color,
    /// Join call or Join voice in a header.
    pub button_join_hover: Color,
    /// Save in server settings.
    pub button_save_hover: Color,
    /// Red buttons: Leave, Delete, Ban.
    pub button_danger: Color,
    pub button_danger_hover: Color,
    pub button_danger_disabled: Color,
    /// Report message's Report button.
    pub button_report_hover: Color,
    pub button_report_disabled: Color,
    pub button_report_disabled_text: Color,
    /// The × on an attachment waiting in the composer, hovered.
    pub button_remove_hover: Color,

    // Messages.
    pub code_bg: Color,
    pub code_border: Color,
    pub spoiler: Color,
    /// A revealed spoiler's tint.
    pub spoiler_open: Color,
    pub quote_bar: Color,
    /// Attachment cards: the icon's colour by file kind.
    pub file_pdf: Color,
    pub file_archive: Color,
    pub file_media: Color,
    pub file_other: Color,
    /// Voice messages' waveform: played and not yet.
    pub wave_played: Color,
    pub wave_unplayed: Color,

    // Names: the built-in roles' colours.
    pub role_owner: Color,
    pub role_admin: Color,
    pub role_moderator: Color,

    // Scrollbars and sliders.
    pub scroll_thumb: Color,
    pub slider_track: Color,
    pub slider_knob: Color,
    pub slider_knob_hover: Color,
    pub slider_knob_border: Color,

    // Shades.
    /// Behind dialogs.
    pub backdrop: Color,
    /// Under floating surfaces.
    pub shadow: Color,

    // Calls.
    /// The call view's background.
    pub stage_bg: Color,
    /// A participant's tile, and while they speak.
    pub tile: Color,
    pub tile_speaking: Color,
    pub tile_edge: Color,
    pub tile_ring: Color,
    /// A tile's name badge.
    pub tile_badge: Color,
    /// The stage's toolbar buttons and their bar.
    pub tool: Color,
    pub tool_bar: Color,
    /// Hang up, Stop streaming.
    pub hang_up: Color,
    /// The LIVE badge on a stream.
    pub live: Color,
    /// The control bar's buttons, and a switched-off one (a muted mic).
    pub stage_button: Color,
    pub stage_button_off: Color,
    /// Go Live while it starts and while you're live.
    pub go_live_starting: Color,
    pub go_live_on: Color,
    /// The voice panel's buttons and a chosen menu item.
    pub panel_button: Color,
    pub panel_pick: Color,
    /// LIVE in the voice roster.
    pub roster_live: Color,
    /// The connection graph's background.
    pub graph_bg: Color,

    // Explore's hero banner.
    pub hero: Color,
    pub hero_fade: Color,
    pub hero_text: Color,
    pub hero_field_text: Color,
    pub hero_field_hint: Color,
}

impl Palette {
    /// A highlighted code token's colour (highlight.rs paints for a dark
    /// background): as painted in a dark theme, darkened in a light one so
    /// it reads on the light code block.
    pub fn token(&self, [r, g, b]: [u8; 3]) -> Color {
        let c = Color::from_rgb8(r, g, b);
        if self.dark {
            c
        } else {
            Color::from_rgb(c.r * 0.5, c.g * 0.5, c.b * 0.5)
        }
    }
}

/// Discord's classic dark theme: Untethered's colours before themes.
pub const DARK: Palette = Palette {
    dark: true,

    bg_tertiary: color!(0x1e1f22),
    bg_secondary: color!(0x2b2d31),
    bg_secondary_alt: color!(0x232428),
    bg_primary: color!(0x313338),
    bg_floating: color!(0x111214),
    bg_input: color!(0x383a40),
    bg_preview: color!(0x30334a),
    bg_welcome: color!(0x41434a),
    tooltip_bg: color!(0x111214),
    tooltip_text: color!(0xf2f3f5),

    hover: color!(0x35373c),
    selected: color!(0x404249),
    row_hover: color!(0x2e3035),
    tool_hover: color!(0x393c41),
    selection: color!(0x5865f2, 0.45),
    selection_text: Color::from_rgba(0.34, 0.4, 0.95, 0.45),

    border: color!(0x3f4147),
    border_card: color!(0x26272b),
    border_floating: color!(0x2b2d31),
    border_toolbar: color!(0x232428),
    border_hover: color!(0x4e5058),
    divider_menu: color!(0x2e2f34),
    divider_header: color!(0x1f2023),
    divider_rail: color!(0x35363c),

    text_strong: color!(0xf2f3f5),
    text_secondary: color!(0xb5bac1),
    text_normal: color!(0xdbdee1),
    text_muted: color!(0x949ba4),
    text_placeholder: color!(0xb5bac1),
    text_active: Color::WHITE,
    text_link: color!(0x00a8fc),
    text_link_hover: color!(0x5fc5ff),
    text_brand: color!(0x949cf7),
    text_warning: color!(0xffc785),
    text_danger: color!(0xfa777c),
    text_danger_soft: color!(0xffa5ad),
    text_positive: color!(0x9be8b6),
    text_preview: color!(0xb7bcff),

    icon: color!(0xb5bac1),
    icon_off: color!(0x5c5f66),
    icon_channel: color!(0x80848e),
    icon_channel_muted: color!(0x4e5058),
    text_channel_muted: color!(0x5c5e66),
    icon_track: color!(0x4e5058),

    accent: color!(0x5865f2),
    accent_hover: color!(0x4752c4),
    accent_disabled: color!(0x3c428a),
    accent_disabled_text: color!(0xa3a6c8),
    accent_tint: color!(0x5865f2, 0.25),
    accent_tint_text: color!(0xdee0fc),
    on_accent_hover: color!(0xdee0fc),
    banner: color!(0x4752c4),

    mention_bg: color!(0x5865f2, 0.3),
    mention_text: color!(0xc9cdfb),
    jump_bg: color!(0x5865f2, 0.1),
    jump_bar: color!(0x5865f2),
    highlight_bg: color!(0xf0b232, 0.08),
    highlight_bar: color!(0xf0b232),

    positive: color!(0x23a55a),
    warning: color!(0xf0b232),
    danger: color!(0xf23f43),
    offline: color!(0x80848e),
    positive_tint: color!(0x23a55a, 0.12),

    button_secondary: color!(0x4e5058),
    button_secondary_hover: color!(0x6d6f78),
    button_secondary_disabled: color!(0x3f4147),
    button_positive: color!(0x248046),
    button_positive_hover: color!(0x1a6334),
    button_join_hover: color!(0x1a8b4b),
    button_save_hover: color!(0x1a7f45),
    button_danger: color!(0xda373c),
    button_danger_hover: color!(0xa12828),
    button_danger_disabled: color!(0x7a2a2c),
    button_report_hover: color!(0xc22d31),
    button_report_disabled: color!(0xa12d2f),
    button_report_disabled_text: color!(0xd9a2a3),
    button_remove_hover: color!(0x943e47),

    code_bg: color!(0x2b2d31),
    code_border: color!(0x1e1f22),
    spoiler: color!(0x1e1f22),
    spoiler_open: color!(0xffffff, 0.1),
    quote_bar: color!(0x4e5058),
    file_pdf: color!(0xf2969d),
    file_archive: color!(0xe7be7c),
    file_media: color!(0xc4adee),
    file_other: color!(0xa7b6f6),
    wave_played: color!(0xdbdee1),
    wave_unplayed: color!(0x6d6f78),

    role_owner: color!(0xf1c40f),
    role_admin: color!(0xf47067),
    role_moderator: color!(0x3ccfae),

    scroll_thumb: color!(0x1e1f22),
    slider_track: color!(0x4e5058),
    slider_knob: color!(0xe3e5e8),
    slider_knob_hover: Color::WHITE,
    slider_knob_border: color!(0x1e1f22),

    backdrop: Color::from_rgba8(0, 0, 0, 0.7),
    shadow: Color::from_rgba8(0, 0, 0, 0.5),

    stage_bg: color!(0x111214),
    tile: color!(0x25262b),
    tile_speaking: color!(0x202e28),
    tile_edge: color!(0x303136),
    tile_ring: color!(0x42bd79),
    tile_badge: color!(0x202125),
    tool: color!(0x1e1f22, 0.92),
    tool_bar: color!(0x111214, 0.92),
    hang_up: color!(0xd83c3e),
    live: color!(0xb62941),
    stage_button: color!(0x2b2d31),
    stage_button_off: color!(0x3d2527),
    go_live_starting: color!(0x515468),
    go_live_on: color!(0x23764e),
    panel_button: color!(0x383a40),
    panel_pick: color!(0x4752c4),
    roster_live: color!(0xda373c),
    graph_bg: color!(0x1e1f22),

    hero: color!(0x404eed),
    hero_fade: color!(0x2c2f8c),
    hero_text: color!(0xe0e3ff),
    hero_field_text: color!(0x060607),
    hero_field_hint: color!(0x5c5e66),
};

/// Discord's light theme, with text at 4.5:1 or more against its
/// backgrounds. Tooltips stay dark; the accent, status colours and the
/// coloured buttons (white text on them) are Dark's.
pub const LIGHT: Palette = Palette {
    dark: false,

    bg_tertiary: color!(0xe3e5e8),
    bg_secondary: color!(0xf2f3f5),
    bg_secondary_alt: color!(0xebedef),
    bg_primary: color!(0xffffff),
    bg_floating: color!(0xffffff),
    bg_input: color!(0xebedef),
    bg_preview: color!(0xe0e3ff),
    bg_welcome: color!(0xdfe1e5),
    tooltip_bg: color!(0x111214),
    tooltip_text: color!(0xf2f3f5),

    hover: color!(0xe3e5e8),
    selected: color!(0xd7d9dd),
    row_hover: color!(0xf5f6f7),
    tool_hover: color!(0xebedef),
    selection: color!(0x5865f2, 0.3),
    selection_text: Color::from_rgba(0.34, 0.4, 0.95, 0.3),

    border: color!(0xd4d7dc),
    border_card: color!(0xe3e5e8),
    border_floating: color!(0xd4d7dc),
    border_toolbar: color!(0xd4d7dc),
    border_hover: color!(0xb9bdc3),
    divider_menu: color!(0xe3e5e8),
    divider_header: color!(0xe1e2e4),
    divider_rail: color!(0xc4c9ce),

    text_strong: color!(0x060607),
    text_secondary: color!(0x4e5058),
    text_normal: color!(0x313338),
    text_muted: color!(0x5c5e66),
    text_placeholder: color!(0x595c65),
    text_active: color!(0x060607),
    text_link: color!(0x0062d1),
    text_link_hover: color!(0x004a9e),
    text_brand: color!(0x4752c4),
    text_warning: color!(0x8f5500),
    text_danger: color!(0xc42b31),
    text_danger_soft: color!(0xc42b31),
    text_positive: color!(0x13703c),
    text_preview: color!(0x3b45b5),

    icon: color!(0x4e5058),
    icon_off: color!(0xb0b4ba),
    icon_channel: color!(0x6d6f78),
    icon_channel_muted: color!(0xb9bdc3),
    text_channel_muted: color!(0x9a9ea6),
    icon_track: color!(0xc4c9ce),

    accent: color!(0x5865f2),
    accent_hover: color!(0x4752c4),
    accent_disabled: color!(0xaab1f6),
    accent_disabled_text: color!(0xf0f1ff),
    accent_tint: color!(0x5865f2, 0.15),
    accent_tint_text: color!(0x3b45b5),
    on_accent_hover: color!(0xdee0fc),
    banner: color!(0x4752c4),

    mention_bg: color!(0x5865f2, 0.15),
    mention_text: color!(0x3b45b5),
    jump_bg: color!(0x5865f2, 0.08),
    jump_bar: color!(0x5865f2),
    highlight_bg: color!(0xf0b232, 0.12),
    highlight_bar: color!(0xf0b232),

    positive: color!(0x23a55a),
    warning: color!(0xf0b232),
    danger: color!(0xf23f43),
    offline: color!(0x80848e),
    positive_tint: color!(0x23a55a, 0.12),

    button_secondary: color!(0x6d6f78),
    button_secondary_hover: color!(0x4e5058),
    button_secondary_disabled: color!(0xc4c9ce),
    button_positive: color!(0x248046),
    button_positive_hover: color!(0x1a6334),
    button_join_hover: color!(0x1a8b4b),
    button_save_hover: color!(0x1a7f45),
    button_danger: color!(0xda373c),
    button_danger_hover: color!(0xa12828),
    button_danger_disabled: color!(0xeba3a5),
    button_report_hover: color!(0xc22d31),
    button_report_disabled: color!(0xeba3a5),
    button_report_disabled_text: color!(0xfdf2f2),
    button_remove_hover: color!(0xf5c2c5),

    code_bg: color!(0xf2f3f5),
    code_border: color!(0xe3e5e8),
    spoiler: color!(0xc4c9ce),
    spoiler_open: color!(0x060607, 0.06),
    quote_bar: color!(0xc4c9ce),
    file_pdf: color!(0xc8323f),
    file_archive: color!(0x9a5f00),
    file_media: color!(0x7048c0),
    file_other: color!(0x4153c4),
    wave_played: color!(0x313338),
    wave_unplayed: color!(0xc4c9ce),

    role_owner: color!(0x876500),
    role_admin: color!(0xc0392f),
    role_moderator: color!(0x10785f),

    scroll_thumb: color!(0xc4c9ce),
    slider_track: color!(0xc4c9ce),
    slider_knob: Color::WHITE,
    slider_knob_hover: color!(0xf2f3f5),
    slider_knob_border: color!(0xb9bdc3),

    backdrop: Color::from_rgba8(0, 0, 0, 0.6),
    shadow: Color::from_rgba8(0, 0, 0, 0.18),

    stage_bg: color!(0xe3e5e8),
    tile: color!(0xffffff),
    tile_speaking: color!(0xe6f6ec),
    tile_edge: color!(0xd4d7dc),
    tile_ring: color!(0x23a55a),
    tile_badge: color!(0xffffff),
    tool: color!(0xffffff, 0.92),
    tool_bar: color!(0xffffff, 0.92),
    hang_up: color!(0xd83c3e),
    live: color!(0xb62941),
    stage_button: color!(0xebedef),
    stage_button_off: color!(0xfbdcdd),
    go_live_starting: color!(0xd5d9fb),
    go_live_on: color!(0xa9e0c0),
    panel_button: color!(0xe3e5e8),
    panel_pick: color!(0x4752c4),
    roster_live: color!(0xda373c),
    graph_bg: color!(0xebedef),

    hero: color!(0x404eed),
    hero_fade: color!(0x2c2f8c),
    hero_text: color!(0xe0e3ff),
    hero_field_text: color!(0x060607),
    hero_field_hint: color!(0x5c5e66),
};

/// Ash: Discord's greyer dark theme, lighter and less blue than Dark, with
/// muted text a step brighter to keep its contrast.
pub const ASH: Palette = Palette {
    bg_tertiary: color!(0x2a2b30),
    bg_secondary: color!(0x323338),
    bg_secondary_alt: color!(0x2c2d32),
    bg_primary: color!(0x393a40),
    bg_floating: color!(0x1f2023),
    bg_input: color!(0x44454c),
    bg_preview: color!(0x3c3f58),
    bg_welcome: color!(0x4c4d55),
    tooltip_bg: color!(0x1f2023),

    hover: color!(0x3f4047),
    selected: color!(0x4b4c54),
    row_hover: color!(0x35363c),
    tool_hover: color!(0x45464d),

    border: color!(0x4b4c53),
    border_card: color!(0x2e2f34),
    border_floating: color!(0x393a40),
    border_toolbar: color!(0x2c2d32),
    border_hover: color!(0x5a5c64),
    divider_menu: color!(0x393a40),
    divider_header: color!(0x2b2c30),
    divider_rail: color!(0x3f4046),

    text_muted: color!(0xa3a9b1),
    icon_channel: color!(0x8e929b),
    icon_channel_muted: color!(0x5a5c64),
    text_channel_muted: color!(0x6a6c74),
    icon_off: color!(0x686b72),

    button_secondary_disabled: color!(0x4b4c53),
    code_bg: color!(0x323338),
    code_border: color!(0x2a2b30),
    spoiler: color!(0x2a2b30),
    quote_bar: color!(0x5a5c64),
    wave_unplayed: color!(0x787a83),

    scroll_thumb: color!(0x26272b),
    slider_track: color!(0x5a5c64),
    slider_knob_border: color!(0x2a2b30),

    stage_bg: color!(0x1f2023),
    tile: color!(0x2e2f34),
    tile_speaking: color!(0x2a3830),
    tile_edge: color!(0x3a3b41),
    tile_badge: color!(0x29292e),
    tool: color!(0x2a2b30, 0.92),
    tool_bar: color!(0x1f2023, 0.92),
    stage_button: color!(0x323338),
    stage_button_off: color!(0x45292b),
    panel_button: color!(0x44454c),
    graph_bg: color!(0x2a2b30),
    ..DARK
};

/// Onyx: Discord's near-black theme, for OLED screens. Floating surfaces
/// and fields sit lighter than the backgrounds, which are almost black.
pub const ONYX: Palette = Palette {
    bg_tertiary: color!(0x000000),
    bg_secondary: color!(0x0a0a0c),
    bg_secondary_alt: color!(0x060607),
    bg_primary: color!(0x111214),
    bg_floating: color!(0x1c1d20),
    bg_input: color!(0x1e1f22),
    bg_preview: color!(0x1d1f35),
    bg_welcome: color!(0x26272b),
    tooltip_bg: color!(0x1c1d20),

    hover: color!(0x1c1d20),
    selected: color!(0x26272b),
    row_hover: color!(0x18191b),
    tool_hover: color!(0x26272b),

    border: color!(0x26272b),
    border_card: color!(0x1e1f22),
    border_floating: color!(0x2b2d31),
    border_toolbar: color!(0x26272b),
    border_hover: color!(0x3f4147),
    divider_menu: color!(0x26272b),
    divider_header: color!(0x1a1b1e),
    divider_rail: color!(0x1e1f22),

    code_bg: color!(0x0a0a0c),
    code_border: color!(0x26272b),
    spoiler: color!(0x26272b),

    scroll_thumb: color!(0x2b2d31),
    slider_knob_border: color!(0x000000),

    stage_bg: color!(0x000000),
    tile: color!(0x141517),
    tile_speaking: color!(0x10221a),
    tile_edge: color!(0x222327),
    tile_badge: color!(0x101113),
    tool: color!(0x1c1d20, 0.92),
    tool_bar: color!(0x0a0a0c, 0.92),
    stage_button: color!(0x1c1d20),
    stage_button_off: color!(0x2e1a1c),
    panel_button: color!(0x1e1f22),
    graph_bg: color!(0x0a0a0c),
    ..DARK
};

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG's contrast ratio of two opaque colours.
    fn contrast(a: Color, b: Color) -> f32 {
        fn luminance(c: Color) -> f32 {
            let f = |v: f32| {
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
        }
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn dark_keeps_the_colours_untethered_always_had() {
        // The view's constants before themes (fixtures look for some).
        for (now, before) in [
            (DARK.bg_tertiary, color!(0x1e1f22)),
            (DARK.bg_secondary, color!(0x2b2d31)),
            (DARK.bg_primary, color!(0x313338)),
            (DARK.bg_secondary_alt, color!(0x232428)),
            (DARK.hover, color!(0x35373c)),
            (DARK.selected, color!(0x404249)),
            (DARK.accent, color!(0x5865f2)),
            (DARK.text_strong, color!(0xf2f3f5)),
            (DARK.text_secondary, color!(0xb5bac1)),
            (DARK.text_normal, color!(0xdbdee1)),
            (DARK.text_muted, color!(0x949ba4)),
            (DARK.bg_floating, color!(0x111214)),
            (DARK.bg_input, color!(0x383a40)),
            (DARK.border, color!(0x3f4147)),
            (DARK.danger, color!(0xf23f43)),
            (DARK.positive, color!(0x23a55a)),
            (DARK.text_link, color!(0x00a8fc)),
            (DARK.row_hover, color!(0x2e3035)),
            (DARK.icon, color!(0xb5bac1)),
            (DARK.icon_off, color!(0x5c5f66)),
        ] {
            assert_eq!(now, before);
        }
        assert_eq!(Theme::default(), Theme::Dark);
        assert_eq!(Theme::Dark.iced(), iced::Theme::Dark);
    }

    #[test]
    fn text_reads_in_every_theme() {
        for theme in Theme::ALL {
            let p = theme.palette();
            for (what, text, back) in [
                ("body text on the chat", p.text_normal, p.bg_primary),
                ("headings on the chat", p.text_strong, p.bg_primary),
                ("headings on the sidebar", p.text_strong, p.bg_secondary),
                ("body text on a card", p.text_normal, p.bg_secondary),
                ("tooltips", p.tooltip_text, p.tooltip_bg),
                ("menus", p.text_normal, p.bg_floating),
            ] {
                let ratio = contrast(text, back);
                assert!(ratio >= 4.5, "{}: {what} at {ratio:.2}:1", theme.name());
            }
            assert_eq!(
                p.dark,
                contrast(p.text_normal, Color::BLACK) > contrast(p.text_normal, Color::WHITE),
                "{}: light text on dark, or dark on light",
                theme.name()
            );
        }
    }

    #[test]
    fn light_keeps_every_line_of_text_at_4_5_to_1() {
        let p = &LIGHT;
        for (what, text) in [
            ("secondary", p.text_secondary),
            ("muted", p.text_muted),
            ("links", p.text_link),
            ("brand", p.text_brand),
            ("warnings", p.text_warning),
            ("errors", p.text_danger),
            ("mentions", p.mention_text),
            ("owners", p.role_owner),
            ("admins", p.role_admin),
            ("moderators", p.role_moderator),
        ] {
            for (on, back) in [("chat", p.bg_primary), ("sidebar", p.bg_secondary)] {
                let ratio = contrast(text, back);
                assert!(ratio >= 4.5, "Light {what} on the {on}: {ratio:.2}:1");
            }
        }
        assert!(contrast(p.text_positive, p.bg_secondary_alt) >= 4.5);
        // White on the coloured buttons.
        for fill in [
            p.accent,
            p.button_secondary,
            p.button_positive,
            p.button_danger,
        ] {
            assert!(contrast(Color::WHITE, fill) >= 4.4, "{fill:?}");
        }
    }

    #[test]
    fn code_reads_on_its_block_in_light() {
        // Base16 Ocean's colours, which highlight.rs paints with.
        for rgb in [
            [0xbf, 0x61, 0x6a],
            [0xd0, 0x87, 0x70],
            [0xeb, 0xcb, 0x8b],
            [0xa3, 0xbe, 0x8c],
            [0x96, 0xb5, 0xb4],
            [0x8f, 0xa1, 0xb3],
            [0xb4, 0x8e, 0xad],
        ] {
            assert_eq!(DARK.token(rgb), Color::from_rgb8(rgb[0], rgb[1], rgb[2]));
            let ratio = contrast(LIGHT.token(rgb), LIGHT.code_bg);
            assert!(ratio >= 4.5, "{rgb:x?} at {ratio:.2}:1");
        }
    }

    #[test]
    fn placeholders_are_readable_in_every_theme() {
        for theme in Theme::ALL {
            let p = theme.palette();
            for background in [p.bg_input, p.bg_tertiary] {
                let ratio = contrast(p.text_placeholder, background);
                assert!(
                    ratio >= 4.5,
                    "{} placeholder contrast: {ratio:.2}:1",
                    theme.name()
                );
            }
        }
    }

    #[test]
    fn each_theme_is_its_own() {
        let mut seen = Vec::new();
        for theme in Theme::ALL {
            let p = theme.palette();
            assert!(!seen.contains(&p), "{} repeats a palette", theme.name());
            seen.push(p);
            // Layers stay apart, so the rail, sidebar and chat show.
            assert_ne!(p.bg_tertiary, p.bg_secondary);
            assert_ne!(p.bg_secondary, p.bg_primary);
        }
        assert_eq!(Theme::ALL.len(), 4);
    }

    #[test]
    fn the_current_theme_is_the_one_set() {
        set(Theme::Ash);
        assert_eq!(pal(), &ASH);
        set(Theme::Light);
        assert_eq!(pal(), &LIGHT);
        set(Theme::Dark);
        assert_eq!(pal(), &DARK);
    }
}
