//! User Settings' sound switches (sounds.rs), on the Notifications page, or
//! Voice & Video on Windows, which has no notifications yet, and in the
//! browser, whose notifications bring their own: one per sound,
//! kept on this computer.
use super::{El, Msg};
use crate::palette::pal;
use crate::{
    App,
    sounds::{Event, Switch},
};
use iced::widget::{text, toggler};

type Setting<'s> = &'s dyn Fn(&'static str, String, El<'static>) -> El<'static>;

impl App {
    pub(super) fn sound_settings(&self, setting: Setting) -> Vec<El<'static>> {
        let s = &self.sounds;
        let mut rows: Vec<El<'static>> = Switch::ALL
            .iter()
            .map(|&switch| {
                let on = s.settings.on(switch);
                let name = match switch {
                    Switch::Messages => "sound-messages",
                    Switch::Mentions => "sound-mentions",
                    Switch::Join => "sound-join",
                    Switch::Leave => "sound-leave",
                    Switch::Mute => "sound-mute",
                    Switch::Deafen => "sound-deafen",
                };
                // Tagged for the fixtures (User Settings → Notifications).
                let control = crate::qa_layout::tag(
                    name,
                    if on { "on" } else { "off" },
                    "",
                    toggler(on).size(22).on_toggle_maybe(
                        (!s.saving).then_some(move |on| Msg::Sound(Event::Set(switch, on))),
                    ),
                );
                setting(switch.label(), switch.about().into(), control)
            })
            .collect();
        if let Some(note) = s.note {
            rows.push(text(note).size(14).color(pal().text_secondary).into());
        }
        rows
    }
}
