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
use std::cell::Cell;

/// The themes on offer, as Discord's: Dark, Light, and the greyer Ash and
/// near-black Onyx (Nitro's on Discord).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Dark,
    Light,
    Ash,
    Onyx,
}

impl Theme {
    pub fn palette(self) -> &'static Palette {
        match self {
            Theme::Dark => &DARK,
            Theme::Light => &DARK,
            Theme::Ash => &DARK,
            Theme::Onyx => &DARK,
        }
    }
    /// Iced's theme, for the widgets drawn in Iced's own styles. Dark keeps
    /// Iced's built-in dark theme, as before themes.
    pub fn iced(self) -> iced::Theme {
        match self {
            Theme::Dark => iced::Theme::Dark,
            _ => iced::Theme::Dark,
        }
    }
}

thread_local! {
    /// The theme being drawn. Views and widget styles run on the UI thread.
    static CURRENT: Cell<Theme> = const { Cell::new(Theme::Dark) };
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
    /// "Search match" or "Original message" over a jumped-to message.
    pub text_jump: Color,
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
    text_placeholder: color!(0x6d6f78),
    text_active: Color::WHITE,
    text_link: color!(0x00a8fc),
    text_link_hover: color!(0x5fc5ff),
    text_brand: color!(0x949cf7),
    text_warning: color!(0xffc785),
    text_danger: color!(0xfa777c),
    text_danger_soft: color!(0xffa5ad),
    text_positive: color!(0x9be8b6),
    text_jump: color!(0xa8b1ff),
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
