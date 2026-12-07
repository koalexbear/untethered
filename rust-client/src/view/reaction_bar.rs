use super::{App, El, Icon, Msg, icons, input_style, with_tip};
use crate::palette::pal;
use crate::view::text_field::edit_input;
use crate::{
    reactions::{Chip, Toggle, label},
    rooms::Post,
};
use iced::{
    Alignment::Center,
    Border, Color,
    widget::{Row, button, container, row, text, tooltip},
};

/// Reaction pills, like Discord's: emoji and count, outlined in blurple when
/// one of them is yours.
fn pill<'a>(caption: El<'a>, own: bool, action: Option<Msg>) -> button::Button<'a, Msg> {
    button(caption)
        .padding([2, 7])
        .on_press_maybe(action)
        .style(move |_, s| {
            let hovered = s == button::Status::Hovered;
            button::Style {
                background: Some(
                    if own {
                        Color {
                            a: 0.15,
                            ..pal().accent
                        }
                    } else {
                        pal().bg_secondary
                    }
                    .into(),
                ),
                text_color: if own {
                    pal().accent_tint_text
                } else {
                    pal().text_normal
                },
                border: Border {
                    color: if own {
                        pal().accent
                    } else if hovered {
                        pal().border_hover
                    } else {
                        Color::TRANSPARENT
                    },
                    width: 1.,
                    radius: 8.0.into(),
                },
                ..Default::default()
            }
        })
}

/// The message's reactions with the smile to add one; the picker floats
/// under that smile when it was opened there.
pub(super) fn view<'a>(app: &'a App, post: &'a Post) -> Option<El<'a>> {
    let id = post.event_id.as_ref()?;
    // An older room's reactions (upgrades.rs) show, but don't change.
    if !(post.reactable || post.from.is_some()) || post.chips.is_empty() {
        return None;
    }
    let picker = app.reaction_picker.as_ref().filter(|p| &p.target == id);
    let action = |key: &str| action(app, post, key);
    let own = |key: &str| own(post, key);
    let mut chips = Row::new().spacing(4);
    for (key, chip) in &post.chips {
        let mine = own(key);
        // A custom emoji's key is its picture's mxc URI (emotes.rs).
        let custom = key.starts_with("mxc://");
        let face: El = if custom {
            app.emote_image(key, 18.)
        } else {
            text(key.to_string()).size(15).into()
        };
        let caption = row![
            face,
            text(chip.count.to_string()).size(14).font(super::BOLD)
        ]
        .spacing(6)
        .align_y(Center);
        let name = if custom {
            app.emote_name(key)
                .map_or_else(|| "Custom emoji".to_owned(), |n| format!(":{n}:"))
        } else {
            label(key)
        };
        let toggle = action(key);
        let hint = match (&toggle, mine) {
            (Some(_), true) => format!("{name} · {} · Remove your reaction", chip.count),
            (Some(_), false) => format!("{name} · {} · Add your reaction", chip.count),
            (None, _) => format!("{name} · {}", chip.count),
        };
        chips = chips.push(with_tip(
            pill(caption.into(), mine, toggle),
            hint,
            tooltip::Position::Top,
        ));
    }
    // Where the room's power levels refuse reactions, there's no smile to
    // add one (C2); it's the row's last item, so nothing before it moves.
    if !app.may_react(&app.selected) {
        return Some(chips.wrap().into());
    }
    let open = picker.is_some();
    let smile = pill(
        icons::icon(
            Icon::Smile,
            18.,
            if open {
                pal().text_strong
            } else {
                pal().text_muted
            },
        ),
        false,
        (app.verified && app.connected && post.reactable)
            .then(|| Msg::ReactionPickerChips(id.clone())),
    );
    // Its tooltip would cover the open picker.
    let smile: El = if open {
        smile.into()
    } else {
        with_tip(smile, "Add Reaction", tooltip::Position::Top)
    };
    let popup = picker
        .filter(|p| p.beside_chips)
        .and_then(|_| panel(app, post));
    chips = chips.push(super::popover::popover(
        smile,
        popup,
        super::popover::Place::Below,
        Msg::ReactionPicker(id.clone()),
    ));
    Some(chips.wrap().into())
}

fn action(app: &App, post: &Post, key: &str) -> Option<Msg> {
    let id = post.event_id.as_ref()?;
    if app.connected && app.verified && !app.reaction_pending(id, key) {
        Toggle::for_post(&app.selected, post, key)
            .filter(|op| app.may_toggle(op))
            .map(Msg::ToggleReaction)
    } else {
        None
    }
}

fn own(post: &Post, key: &str) -> bool {
    post.chips.get(key).and_then(Chip::mine).is_some()
}

/// The open reaction picker for `post`: the quick reactions, a search field
/// and what it finds, or a reaction typed as text.
pub(super) fn panel<'a>(app: &'a App, post: &'a Post) -> Option<El<'a>> {
    let id = post.event_id.as_ref()?;
    let p = app.reaction_picker.as_ref().filter(|p| &p.target == id)?;
    let key = p.custom.trim();
    let act = action(app, post, key);
    let input = edit_input("Search emoji, or react with text", &p.custom)
        .id(crate::reactions::SEARCH)
        .width(220)
        .size(14)
        .padding(7)
        .style(input_style)
        .on_input(Msg::ReactionInput)
        .on_submit_maybe(act.clone());
    let add = button(
        text(if own(post, key) { "Remove" } else { "Add" })
            .size(14)
            .font(super::BOLD),
    )
    .padding([6, 12])
    .style(|_, s| button::Style {
        background: Some(
            match s {
                button::Status::Hovered => pal().accent_hover,
                button::Status::Disabled => pal().accent_disabled,
                _ => pal().accent,
            }
            .into(),
        ),
        text_color: Color::WHITE,
        border: Border::default().rounded(4),
        ..Default::default()
    })
    .on_press_maybe(act);
    let panel = super::emoji_picker::panel(
        "QUICK REACTIONS",
        &p.custom,
        input.into(),
        Some(add.into()),
        app.emote_sections(
            &app.selected,
            &p.custom,
            |i| {
                (app.connected && app.verified && !app.reaction_pending(id, &i.url)).then(|| {
                    Msg::Emote(crate::emotes::Input::React {
                        event: id.clone(),
                        url: i.url.clone(),
                        shortcode: i.shortcode.clone(),
                    })
                })
            },
            |i| own(post, &i.url),
        ),
        |key| action(app, post, key),
        |key| own(post, key),
    );
    Some(container(panel).width(340).into())
}
