//! Personal tools and display settings, anchored to the same pencil button
//! in the stage and pop-out toolbars.
use crate::{
    desktop_call::{
        ActiveCall,
        annotations::{Appearance, History, Mark, Mode, Packet, Sheet},
    },
    palette::pal,
    qa_layout::tag,
    stage::StageMsg,
    view::{
        BOLD, El, Msg,
        call_stage::{tool, tool_style},
        icons::{Icon, icon},
        label, line_rule, nav,
        popover::{Place, popover},
        surface,
        voice_panel::menu_item,
    },
};
use iced::{
    Alignment::Center,
    Border, Fill,
    widget::{Row, button, column, container, row, scrollable, slider, text, toggler},
};

impl Mode {
    fn label(self) -> &'static str {
        match self {
            Self::Watch => "View only",
            Self::Click => "Ping",
            Self::Laser => "Laser",
            Self::Pen => "Draw",
            Self::Off => "Off for me",
        }
    }
}

pub(in crate::view) fn chooser(
    call: &ActiveCall,
    user: &str,
    sheet: &Sheet,
    own: bool,
) -> El<'static> {
    let mode = call.previews.annotation_mode();
    let open = call.annotation_panel.as_deref() == Some(&sheet.track);
    let close = Msg::Stage(StageMsg::AnnotationPanel(call.id, None));
    let (fill, ink, size) = tool_style();
    let anchor = tool(
        format!("annotations:{user}"),
        mode.label(),
        "Screen annotations",
        Icon::Pencil,
        (
            if open || !matches!(mode, Mode::Off | Mode::Watch) {
                pal().accent
            } else {
                fill
            },
            ink,
            size,
        ),
        Some(if open {
            close.clone()
        } else {
            Msg::Stage(StageMsg::AnnotationPanel(
                call.id,
                Some(sheet.track.clone()),
            ))
        }),
    );
    popover(
        anchor,
        open.then(|| panel(call, sheet, mode, own)),
        Place::Below,
        close,
    )
}

fn toggle(
    name: &'static str,
    caption: &'static str,
    on: bool,
    action: impl Fn(bool) -> Msg + 'static,
) -> El<'static> {
    row![
        text(caption).size(13).width(Fill),
        tag(
            name,
            if on { "on" } else { "off" },
            caption,
            toggler(on).size(19).on_toggle(action)
        )
    ]
    .align_y(Center)
    .into()
}

fn segments<const N: usize>(items: [(&'static str, &'static str, bool, Msg); N]) -> El<'static> {
    let buttons = Row::with_children(items.into_iter().map(|(name, caption, selected, action)| {
        let control = button(container(text(caption).size(12).font(BOLD)).center_x(Fill))
            .padding([6, 2])
            .width(Fill)
            .style(nav(selected))
            .on_press(action);
        container(tag(
            name,
            if selected { "selected" } else { "" },
            caption,
            control,
        ))
        .width(Fill)
        .into()
    }))
    .spacing(2);
    container(buttons)
        .padding(3)
        .style(|_| surface(pal().bg_input, 6.))
        .into()
}

fn clean(name: &'static str, caption: &'static str, action: Option<Msg>) -> El<'static> {
    tag(
        name,
        "",
        caption,
        button(text(caption).size(13))
            .width(Fill)
            .padding([4, 8])
            .style(menu_item)
            .on_press_maybe(action),
    )
}

fn panel(call: &ActiveCall, sheet: &Sheet, mode: Mode, own: bool) -> El<'static> {
    let id = call.id;
    let prefs = call.annotation_appearance;
    let change = move |p| Msg::Stage(StageMsg::AnnotationAppearance(id, p));
    let select = move |m| Msg::Stage(StageMsg::AnnotationMode(id, m));
    let close = Msg::Stage(StageMsg::AnnotationPanel(id, None));
    let header = row![
        icon(Icon::Pencil, 16., pal().icon),
        text("Screen annotations").font(BOLD).size(16).width(Fill),
        tag(
            "annotation-close",
            "",
            "Close",
            button(icon(Icon::Close, 14., pal().icon))
                .padding(4)
                .style(nav(false))
                .on_press(close)
        )
    ]
    .align_y(Center)
    .spacing(8);
    let on = mode != Mode::Off;
    let mut body = column![toggle(
        "annotation-enabled",
        "Enable for me",
        on,
        move |on| select(if on { Mode::Watch } else { Mode::Off })
    )]
    .spacing(8);
    if on {
        let tools = [
            (Mode::Watch, "annotation-watch"),
            (Mode::Click, "annotation-ping"),
            (Mode::Laser, "annotation-laser"),
            (Mode::Pen, "annotation-draw"),
        ]
        .map(|(m, name)| (name, m.label(), m == mode, select(m)));
        body = body
            .push(label("YOUR TOOL"))
            .push(segments(tools))
            .push(line_rule(pal().border))
            .push(toggle(
                "annotation-heat",
                "Click heatmap",
                prefs.heatmap,
                move |heatmap| change(Appearance { heatmap, ..prefs }),
            ));
        if prefs.heatmap {
            let durations = [
                (History::Short, "10 s", "annotation-10s"),
                (History::Normal, "30 s", "annotation-30s"),
                (History::Long, "60 s", "annotation-60s"),
            ]
            .map(|(history, title, name)| {
                (
                    name,
                    title,
                    history == prefs.history,
                    change(Appearance { history, ..prefs }),
                )
            });
            body = body
                .push(
                    text("Show where people clicked in the last…")
                        .size(12)
                        .color(pal().text_secondary),
                )
                .push(segments(durations));
        }
        let opacity = prefs.opacity();
        body = body
            .push(row![
                text("Overlay opacity").size(13).width(Fill),
                text(format!("{opacity}%"))
                    .size(12)
                    .color(pal().text_secondary)
            ])
            .push(tag(
                "annotation-opacity",
                "",
                format!("{opacity}%"),
                slider(20..=100u8, opacity, move |opacity| {
                    change(Appearance { opacity, ..prefs })
                })
                .step(5),
            ))
            .push(toggle(
                "annotation-rings",
                "Show click rings",
                prefs.rings,
                move |rings| change(Appearance { rings, ..prefs }),
            ))
            .extend(prefs.rings.then(|| {
                toggle(
                    "annotation-motion",
                    "Reduce ping motion",
                    prefs.reduced_motion,
                    move |reduced_motion| {
                        change(Appearance {
                            reduced_motion,
                            ..prefs
                        })
                    },
                )
            }))
            .push(line_rule(pal().border));
        let clear = |mark| {
            Msg::Stage(StageMsg::Annotate(
                id,
                Packet {
                    track: sheet.track.clone(),
                    mark,
                    stroke: None,
                },
            ))
        };
        let stroke = sheet.marks.lock().unwrap().last_local_stroke();
        let mut cleanup = column![label("CLEAN UP THIS SHARE")]
            .spacing(2)
            .push(clean(
                "annotation-undo",
                "Undo my last stroke",
                stroke.map(|s| clear(Mark::UndoStroke(s))),
            ))
            .push(clean(
                "annotation-clear-view",
                "Clear only my view",
                Some(Msg::Stage(StageMsg::ClearAnnotationView(
                    id,
                    sheet.track.clone(),
                ))),
            ))
            .push(clean(
                "annotation-clear-mine",
                "Remove my marks for everyone",
                Some(clear(Mark::ClearMine)),
            ));
        if own {
            cleanup = cleanup.push(clean(
                "annotation-clear-all",
                "Clear all marks for everyone",
                Some(clear(Mark::ClearAll)),
            ));
        }
        body = body.push(cleanup);
    } else {
        body = body.push(
            text("You won’t see or send marks. Others can keep annotating.")
                .size(13)
                .color(pal().text_secondary),
        );
    }
    let rail = scrollable::Scrollbar::new()
        .width(4)
        .scroller_width(4)
        .spacing(3);
    let body = container(
        scrollable(container(body).width(Fill).padding(iced::Padding {
            right: 9.,
            ..iced::Padding::ZERO
        }))
        .direction(scrollable::Direction::Vertical(rail)),
    )
    .max_height(468);
    tag(
        "annotation-panel",
        "",
        "Screen annotations",
        container(column![header, body].spacing(12))
            .padding(12)
            .width(300)
            .style(|_| iced::widget::container::Style {
                border: Border::default()
                    .color(pal().border_card)
                    .width(1.)
                    .rounded(8),
                ..surface(pal().bg_floating, 8.)
            }),
    )
}
