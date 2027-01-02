//! Input sensitivity and voice processing (call_settings.rs, calls plan steps
//! A2 and U2), for the Voice & Video page (user_settings.rs): an automatic
//! sensitivity switch, a live input meter with the manual threshold's slider
//! over it, the echo cancellation and gain control switches, and noise
//! suppression's three choices (Off, Standard, Strong). The page's mic test
//! shows the same meter.
use super::{BOLD, El, Msg, label};
use crate::palette::pal;
use crate::{
    call_settings::{Change, Event, Noise, THRESHOLD_RANGE, Voice},
    desktop_call::InputLevel,
    qa_layout::tag,
};
use iced::{
    Border, Color, Fill, Point, Rectangle, Renderer, Size, Theme, mouse,
    widget::{
        canvas::{self, Canvas, Frame, Geometry, Path},
        checkbox, column, container, row, slider, stack, text,
    },
};

/// The slider's handle; the meter is inset by it at both ends, so the
/// handle sits on the level it sets.
const HANDLE: f32 = 7.0;

/// The input meter: the processed microphone level on a −100…0 dB scale.
struct Meter {
    level: InputLevel,
    /// The manual threshold, splitting the meter's colours.
    threshold: Option<f32>,
}
fn x(db: f32, width: f32) -> f32 {
    let (low, high) = (*THRESHOLD_RANGE.start(), *THRESHOLD_RANGE.end());
    HANDLE + (width - 2.0 * HANDLE) * ((db.clamp(low, high) - low) / (high - low))
}
impl canvas::Program<Msg> for Meter {
    type State = ();
    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        let bar = |f: &mut Frame, from: f32, to: f32, color: Color| {
            if to > from {
                f.fill(
                    &Path::rounded_rectangle(
                        Point::new(from, 0.),
                        Size::new(to - from, h),
                        (h / 2.).into(),
                    ),
                    color,
                );
            }
        };
        let (start, end, level) = (x(-100.0, w), x(0.0, w), x(self.level.db, w));
        match self.threshold {
            Some(t) => {
                let split = x(t, w);
                bar(
                    &mut f,
                    start,
                    split,
                    Color {
                        a: 0.3,
                        ..pal().warning
                    },
                );
                bar(
                    &mut f,
                    split,
                    end,
                    Color {
                        a: 0.3,
                        ..pal().positive
                    },
                );
                bar(&mut f, start, level.min(split), pal().warning);
                bar(&mut f, split, level, pal().positive);
            }
            None => {
                bar(&mut f, start, end, pal().slider_track);
                bar(
                    &mut f,
                    start,
                    level,
                    if self.level.voice {
                        pal().positive
                    } else {
                        pal().warning
                    },
                );
            }
        }
        vec![f.into_geometry()]
    }
}

/// A switch, tagged for the QA control map by the setting it changes.
/// `enabled` is false while a call is ending.
fn switch(on: bool, name: &'static str, change: fn(bool) -> Change, enabled: bool) -> El<'static> {
    let id = match change(on) {
        Change::AutoSensitivity(_) => "voice-auto",
        Change::EchoCancellation(_) => "voice-echo",
        Change::GainControl(_) => "voice-gain",
        _ => "voice-switch",
    };
    tag(
        id,
        if on { "on" } else { "off" },
        "",
        checkbox(on)
            .label(name)
            .size(16)
            .text_size(14)
            .on_toggle_maybe(enabled.then_some(move |on| Msg::Voice(Event::Set(change(on))))),
    )
}

/// The input meter, tagged `name`: state "voice" while the gate hears
/// voice, the level in its tooltip slot ("-42 dB") for the fixtures.
pub(super) fn meter(name: &'static str, level: InputLevel, threshold: Option<f32>) -> El<'static> {
    tag(
        name,
        if level.voice { "voice" } else { "" },
        format!("{:.0} dB", level.db),
        Canvas::new(Meter { level, threshold })
            .width(Fill)
            .height(8),
    )
}

/// Input sensitivity: the automatic switch, and the threshold's slider over
/// the live meter when it's off. `level` is the microphone's, in a call or
/// the mic test.
pub(super) fn sensitivity(voice: Voice, level: InputLevel, enabled: bool) -> El<'static> {
    let mut sensitivity = column![
        label("INPUT SENSITIVITY"),
        switch(
            voice.auto_sensitivity,
            "Automatically determine input sensitivity",
            Change::AutoSensitivity,
            enabled,
        ),
    ]
    .spacing(8);
    if voice.auto_sensitivity {
        sensitivity = sensitivity.push(meter("voice-meter", level, None));
    } else {
        // Arrow keys move it a decibel while the pointer is over it.
        let threshold = slider(THRESHOLD_RANGE, voice.threshold, move |db| {
            if enabled {
                Msg::Voice(Event::Set(Change::Threshold(db)))
            } else {
                Msg::VoiceMeter
            }
        })
        .step(1.0_f32)
        .shift_step(5.0_f32)
        .height(18)
        .style(|_, status| slider::Style {
            rail: slider::Rail {
                backgrounds: (Color::TRANSPARENT.into(), Color::TRANSPARENT.into()),
                width: 0.,
                border: Border::default(),
            },
            handle: slider::Handle {
                shape: slider::HandleShape::Circle { radius: HANDLE },
                background: match status {
                    slider::Status::Hovered | slider::Status::Dragged => pal().slider_knob_hover,
                    slider::Status::Active => pal().slider_knob,
                }
                .into(),
                border_width: 1.,
                border_color: pal().slider_knob_border,
            },
        });
        sensitivity = sensitivity.push(stack![
            container(meter("voice-meter", level, Some(voice.threshold))).center_y(18),
            tag(
                "voice-slider",
                "",
                format!("{:.0} dB", voice.threshold),
                threshold
            ),
        ]);
        sensitivity = sensitivity.push(
            row![
                text("Threshold").size(12).color(pal().text_secondary),
                text(format!("{:.0} dB", voice.threshold))
                    .size(12)
                    .font(BOLD)
                    .color(pal().text_muted),
            ]
            .spacing(6),
        );
    }
    sensitivity.width(Fill).into()
}

/// Echo cancellation, noise suppression and automatic gain control.
pub(super) fn processing(voice: Voice, enabled: bool) -> El<'static> {
    column![
        label("VOICE PROCESSING"),
        switch(
            voice.echo_cancellation,
            "Echo cancellation",
            Change::EchoCancellation,
            enabled,
        ),
        noise_suppression(voice.noise(), enabled),
        switch(
            voice.gain_control,
            "Automatic gain control",
            Change::GainControl,
            enabled,
        ),
    ]
    .spacing(8)
    .width(Fill)
    .into()
}

/// Noise suppression's choices, as Discord's Krisp, Standard and None, each
/// tagged `voice-noise-…` for the fixtures. The voice panel's toggle
/// (voice_panel.rs) switches between Off and the last of the other two.
fn noise_suppression(chosen: Noise, enabled: bool) -> El<'static> {
    let chosen = match chosen {
        Noise::Strong if cfg!(target_arch = "wasm32") => Noise::Standard,
        chosen => chosen,
    };
    let pick = move |noise| {
        if enabled {
            Msg::Voice(Event::Set(Change::Noise(noise)))
        } else {
            Msg::VoiceMeter
        }
    };
    let choice = |name, title, detail, value| {
        super::settings_pages::choice(name, title, detail, value, Some(chosen), pick)
    };
    column![
        text("Noise suppression").size(14),
        // A browser has only its own (Standard).
        cfg!(not(target_arch = "wasm32")).then(|| choice(
            "voice-noise-strong",
            "Strong",
            "Removes most background noise, not just steady noise, with RNNoise. Uses a little more processing power.",
            Noise::Strong,
        )),
        choice(
            "voice-noise-standard",
            "Standard",
            "Removes steady background noise, such as fans and hum.",
            Noise::Standard,
        ),
        choice(
            "voice-noise-off",
            "Off",
            "Sends your microphone as it is.",
            Noise::Off,
        ),
    ]
    .spacing(8)
    .padding([4, 0])
    .into()
}
