//! The call's stage: a grid of tiles, or one focused with the rest in a
//! strip below. Screen shares (calls plan U4): your own tile has Stream
//! settings and Stop streaming; someone else's shows their picture and
//! Watch Stream until you watch it (voice rooms; DMs watch at once), then
//! the stream with Stop watching.
use super::{
    ACTIVE, BOLD, El, HOVER, MUTED, Msg, RAIL, RED, Room, TEXT, TRAY, face, nav, primary, surface,
};
use crate::avatars::Avatars;
use crate::desktop_call::{
    ActiveCall, Feed, GoLiveMsg, Layer, Peer, Scroll, Scrolled, StageScroll, VideoInput,
};
use iced::widget::image::Handle;
use iced::{
    Alignment::Center,
    Border, Fill, Length, color,
    widget::{
        Column, Row, Space, button, column, container, image, row, scrollable, sensor, stack, text,
    },
};

/// Thumbnails under the focused tile, and the grid's rows once it scrolls.
const THUMB_W: f32 = 162.;
const THUMB_GAP: f32 = 6.;
const ROW_H: f32 = 165.;
const ROW_GAP: f32 = 8.;

/// Whether item `i` of `count` in a scrolling row or column (items `size`
/// long, `gap` apart) shows. Until the area reported its size every item
/// counts as shown; once everything fits, all are, whatever it scrolled to.
fn in_view(scroll: Scroll, (i, count): (usize, usize), size: f32, gap: f32) -> bool {
    if scroll.extent <= 0. {
        return true;
    }
    let content = count as f32 * (size + gap) - gap;
    let offset = scroll.offset.clamp(0., (content - scroll.extent).max(0.));
    let start = i as f32 * (size + gap);
    start < offset + scroll.extent && start + size > offset
}

/// A scrolling area of the stage that reports where it is (`in_view`).
fn scroller<'a>(content: impl Into<El<'a>>, id: uuid::Uuid, area: StageScroll) -> El<'a> {
    let across = matches!(area, StageScroll::Thumbnails);
    let along = move |x: f32, y: f32| if across { x } else { y };
    let scroll = scrollable(content).on_scroll(move |v| {
        let o = v.absolute_offset();
        Msg::StageScroll(id, area, Scrolled::Offset(along(o.x, o.y)))
    });
    let scroll = if across {
        scroll.horizontal()
    } else {
        scroll.height(Fill)
    };
    sensor(scroll)
        .on_resize(move |size| {
            Msg::StageScroll(id, area, Scrolled::Extent(along(size.width, size.height)))
        })
        .into()
}

/// The layer a grid tile needs: one fills the stage, up to six share it
/// two to a row, more sit in short scrolling rows.
fn grid_layer(cards: usize) -> Layer {
    match cards {
        0 | 1 => Layer::High,
        2..=6 => Layer::Medium,
        _ => Layer::Low,
    }
}

struct Card {
    /// Whose it is, for their menu (calls plan U3).
    user: String,
    /// The tile's caption ("Alice’s screen"), and the person's own name
    /// for their picture's initials.
    name: String,
    person: String,
    picture: Option<Handle>,
    live: bool,
    speaking: bool,
    feed: Option<Feed>,
    local: bool,
    /// Someone else's screen share: its track, and whether we watch it.
    /// Without a feed yet, its tile offers Watch Stream, or waits for the
    /// first frame of a stream we watch.
    share: Option<(String, bool)>,
}
impl Card {
    /// The track this tile shows: its feed's, or the share's it offers.
    fn sid(&self) -> Option<&String> {
        self.feed
            .as_ref()
            .map(|f| &f.sid)
            .or(self.share.as_ref().map(|(sid, _)| sid))
    }
}
/// A tile, tagged for the QA control map: `stage-tile:<user ID>` for their
/// camera or picture, `stage-screen:<user ID>` for their screen, and its
/// buttons `watch-stream:`, `stop-watching:` (with the same ID),
/// `stream-settings` and `stream-stop` (your own share).
fn card(c: &Card, id: uuid::Uuid, small: bool, selectable: bool) -> El<'static> {
    let kind = if c.live { "screen" } else { "tile" };
    crate::qa_layout::tag(
        format!("stage-{kind}:{}", c.user),
        if c.speaking { "speaking" } else { "" },
        "",
        tile(c, id, small, selectable),
    )
}
/// A share's button on its tile: Watch Stream (blurple), Stream settings,
/// Stop watching and Stop streaming (red).
fn tile_button(
    name: String,
    caption: &'static str,
    style: fn(&iced::Theme, button::Status) -> button::Style,
    action: Msg,
) -> El<'static> {
    crate::qa_layout::tag(
        name,
        "",
        caption,
        button(text(caption).size(13).font(BOLD))
            .padding([6, 12])
            .style(style)
            .on_press(action),
    )
}
fn on_tile(_: &iced::Theme, s: button::Status) -> button::Style {
    button::Style {
        background: Some(
            if matches!(s, button::Status::Hovered | button::Status::Pressed) {
                color!(0x4e5058)
            } else {
                color!(0x202125, 0.92)
            }
            .into(),
        ),
        text_color: TEXT,
        border: Border::default().rounded(5),
        ..Default::default()
    }
}
fn stop_on_tile(_: &iced::Theme, s: button::Status) -> button::Style {
    button::Style {
        background: Some(
            if matches!(s, button::Status::Hovered | button::Status::Pressed) {
                color!(0xa12828)
            } else {
                RED
            }
            .into(),
        ),
        text_color: iced::Color::WHITE,
        border: Border::default().rounded(5),
        ..Default::default()
    }
}
fn tile(c: &Card, id: uuid::Uuid, small: bool, selectable: bool) -> El<'static> {
    let watch = c.share.as_ref().filter(|_| c.feed.is_none());
    let body: El = if let Some(frame) = c.feed.as_ref().and_then(Feed::picture) {
        image(frame.clone())
            .content_fit(iced::ContentFit::Contain)
            .width(Fill)
            .height(Fill)
            .into()
    } else {
        let mut middle = column![face(
            &c.person,
            c.picture.as_ref(),
            if small { 40. } else { 76. },
        )]
        .spacing(12)
        .align_x(Center);
        // Someone's stream nobody here watches yet: Watch Stream under
        // their picture, as Discord's tile has it.
        match watch {
            Some((sid, false)) if !small => {
                middle = middle.push(tile_button(
                    format!("watch-stream:{}", c.user),
                    "Watch Stream",
                    primary,
                    Msg::Participant(id, c.user.clone(), Peer::Watch(sid.clone())),
                ));
            }
            Some((_, true)) if !small => {
                middle = middle.push(text("Joining stream…").size(13).color(MUTED));
            }
            _ => (),
        }
        container(middle).center(Fill).into()
    };
    let mut badge = row![
        text(c.name.clone())
            .size(if small { 12 } else { 14 })
            .font(BOLD)
            .color(TEXT)
    ]
    .align_y(Center)
    .spacing(6);
    if c.live {
        badge = badge.push(
            container(text("LIVE").size(11).font(BOLD).color(iced::Color::WHITE))
                .padding([2, 5])
                .style(|_| surface(color!(0xb62941), 4.)),
        );
    }
    let mut foot = row![
        container(badge)
            .padding([3, 7])
            .style(|_| surface(color!(0x202125), 5.)),
        Space::new().width(Fill),
    ]
    .spacing(6)
    .align_y(Center);
    if !small && c.live {
        if c.local {
            foot = foot
                .push(tile_button(
                    "stream-settings".into(),
                    "Stream settings",
                    on_tile,
                    Msg::GoLive(GoLiveMsg::Open),
                ))
                .push(tile_button(
                    "stream-stop".into(),
                    "Stop streaming",
                    stop_on_tile,
                    Msg::GoLive(GoLiveMsg::Stop),
                ));
        } else if c.feed.is_some() {
            foot = foot.push(tile_button(
                format!("stop-watching:{}", c.user),
                "Stop watching",
                on_tile,
                Msg::Participant(id, c.user.clone(), Peer::StopWatching),
            ));
        }
    }
    let caption = container(foot)
        .padding(7)
        .width(Fill)
        .height(Fill)
        .align_y(iced::alignment::Vertical::Bottom);
    let speaking = c.speaking;
    let visual = container(stack![body, caption])
        .padding(2)
        .width(Fill)
        .height(Fill)
        .style(move |_| {
            let mut s = surface(
                if speaking {
                    color!(0x202e28)
                } else {
                    color!(0x25262b)
                },
                10.,
            );
            s.border = Border::default()
                .rounded(10)
                .color(if speaking {
                    color!(0x42bd79)
                } else {
                    color!(0x303136)
                })
                .width(if speaking { 2. } else { 1. });
            s
        });
    // A thumbnail of a stream nobody here watches: a click watches it.
    let action = match (&c.feed, watch) {
        (Some(f), _) => Some(Msg::FocusVideo(id, Some(f.sid.clone()))),
        (None, Some((sid, false))) if small => Some(Msg::Participant(
            id,
            c.user.clone(),
            Peer::Watch(sid.clone()),
        )),
        _ => None,
    };
    if selectable && let Some(action) = action {
        button(visual)
            .padding(1)
            .style(nav(false))
            .width(Fill)
            .height(Fill)
            .on_press(action)
            .into()
    } else {
        visual.into()
    }
}

/// Whose pictures the cards show: the loaded ones and the account's own.
pub(super) struct Pictures<'a> {
    pub avatars: &'a Avatars,
    pub own: Option<&'a str>,
}

fn cards(
    call: &ActiveCall,
    room: &Room,
    me: &str,
    pictures: &Pictures,
) -> (Option<String>, Vec<Card>) {
    let (focus, feeds) = call.previews.snapshot();
    let roster = call.roster.borrow();
    let watching = call.audio.borrow().watching.clone();
    let speaking = |u: &str| roster.get(u).is_some_and(|p| p.speaking);
    let mut out = Vec::new();
    let mut users = room.voice_users();
    users.insert(me);
    if !call.group
        && let Some(peer) = room.dm_peer.as_deref()
    {
        users.insert(peer);
    }
    for f in &feeds {
        if !f.user.is_empty() {
            users.insert(&f.user);
        }
    }
    // Whoever shares, even before their membership shows here.
    users.extend(
        roster
            .iter()
            .filter(|(_, p)| p.screen.is_some())
            .map(|(u, _)| u.as_str()),
    );
    for u in users {
        let local = u == me;
        let name = if local { "You" } else { room.display(u) };
        let theirs = pictures
            .avatars
            .get(room.avatars.get(u).map(String::as_str));
        let picture = if local {
            pictures.avatars.get(pictures.own).or(theirs)
        } else {
            theirs
        }
        .cloned();
        let mut camera = false;
        let mut streaming = false;
        let screen_name = || {
            if local {
                "Your screen".to_owned()
            } else {
                format!("{name}’s screen")
            }
        };
        for f in feeds.iter().filter(|f| {
            if local {
                f.user.is_empty()
            } else {
                f.user == u
            }
        }) {
            let live = f.source == VideoInput::Window;
            camera |= !live;
            streaming |= live;
            out.push(Card {
                user: u.to_owned(),
                name: if live { screen_name() } else { name.into() },
                person: name.into(),
                picture: picture.clone(),
                local,
                live,
                speaking: !live && speaking(u),
                feed: Some(f.clone()),
                share: (live && !local).then(|| (f.sid.clone(), true)),
            });
        }
        // Their share, while we don't receive it: Watch Stream.
        if !local
            && !streaming
            && let Some(sid) = roster.get(u).and_then(|p| p.screen.clone())
        {
            out.push(Card {
                user: u.to_owned(),
                name: screen_name(),
                person: name.into(),
                picture: picture.clone(),
                local,
                live: true,
                speaking: false,
                feed: None,
                share: Some((sid, watching.watches(u))),
            });
        }
        if !camera {
            out.push(Card {
                user: u.to_owned(),
                name: name.into(),
                person: name.into(),
                picture,
                local,
                live: false,
                speaking: speaking(u),
                feed: None,
                share: None,
            });
        }
    }
    out.sort_by_key(|c| (!c.live, c.feed.is_none(), c.local, c.name.clone()));
    (focus, out)
}

/// Wraps a tile in its person's right-click menu: the tile, their user ID,
/// and which of their tiles it is (`context_menu::Open::place`).
pub(super) type Menu<'m, 'a> = &'m dyn Fn(El<'static>, &str, String) -> El<'a>;

pub(super) fn view<'a>(
    call: &ActiveCall,
    room: &Room,
    me: &str,
    pictures: &Pictures,
    menu: Menu<'_, 'a>,
) -> El<'a> {
    let (focus, cards) = cards(call, room, me, pictures);
    let card = |c: &Card, id, small, selectable| {
        let place = match c.sid() {
            Some(sid) => format!("tile {sid}"),
            None => "tile".into(),
        };
        menu(card(c, id, small, selectable), &c.user, place)
    };
    let pinned = cards
        .iter()
        .position(|c| c.sid().is_some_and(|sid| Some(sid) == focus.as_ref()));
    let selected = pinned.or_else(|| {
        if call.group {
            None
        } else {
            cards
                .iter()
                .position(|c| c.live)
                .or_else(|| cards.iter().position(|c| !c.local))
        }
    });
    let content: El = if let Some(index) = selected {
        let active = &cards[index];
        let mut stage = column![].spacing(8);
        if active.live || pinned.is_some() && call.group {
            let mut label = row![
                text(if active.live {
                    "SCREEN SHARE"
                } else {
                    "FOCUS VIEW"
                })
                .font(BOLD)
                .size(11)
                .color(MUTED),
                text(active.name.clone()).size(14).color(TEXT),
                Space::new().width(Fill)
            ]
            .align_y(Center)
            .spacing(8);
            if call.group {
                label = label.push(
                    button("Back to grid")
                        .style(nav(false))
                        .on_press(Msg::FocusVideo(call.id, None)),
                );
            }
            stage = stage.push(label);
        } else if !active.local
            && active.feed.is_none()
            && call.video_peer.is_some()
            && call.label == "Connected"
        {
            stage = stage.push(text("No incoming video").size(13).color(MUTED));
        }
        if let Some(f) = &active.feed {
            call.previews.draws(&f.sid, Layer::High);
        }
        stage = stage.push(
            container(card(active, call.id, false, false))
                .width(Fill)
                .height(Fill),
        );
        if cards.len() > 1 {
            let thumbs: Vec<&Card> = cards
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != index)
                .map(|(_, c)| c)
                .collect();
            let scrolls = thumbs.len() > 3;
            let shown = call.stage_scroll[StageScroll::Thumbnails as usize];
            for (i, c) in thumbs.iter().enumerate() {
                if let Some(f) = &c.feed
                    && (!scrolls || in_view(shown, (i, thumbs.len()), THUMB_W, THUMB_GAP))
                {
                    call.previews.draws(&f.sid, Layer::Low);
                }
            }
            let strip = Row::with_children(thumbs.into_iter().map(|c| {
                container(card(c, call.id, true, true))
                    .width(THUMB_W)
                    .height(94)
                    .into()
            }))
            .spacing(THUMB_GAP);
            let strip: El = if scrolls {
                scroller(strip, call.id, StageScroll::Thumbnails)
            } else {
                strip.into()
            };
            stage = stage.push(container(strip).width(Fill).height(102).align_x(Center));
        }
        stage.into()
    } else {
        let mut grid = Column::new().spacing(ROW_GAP);
        let scrolls = cards.len() > 6;
        let cols = cards.len().min(if scrolls { 3 } else { 2 });
        let rows = cards.len().div_ceil(cols.max(1));
        let shown = call.stage_scroll[StageScroll::Grid as usize];
        for (r, chunk) in cards.chunks(cols.max(1)).enumerate() {
            if !scrolls || in_view(shown, (r, rows), ROW_H, ROW_GAP) {
                for f in chunk.iter().filter_map(|c| c.feed.as_ref()) {
                    call.previews.draws(&f.sid, grid_layer(cards.len()));
                }
            }
            let mut cells =
                Row::with_children(chunk.iter().map(|c| card(c, call.id, false, true))).spacing(8);
            for _ in chunk.len()..cols {
                cells = cells.push(Space::new().width(Fill));
            }
            grid = grid.push(cells.height(if scrolls { Length::Fixed(ROW_H) } else { Fill }));
        }
        if scrolls {
            scroller(grid, call.id, StageScroll::Grid)
        } else {
            grid.height(Fill).into()
        }
    };
    container(content)
        .width(Fill)
        .height(Fill)
        .padding([6, 12])
        .into()
}

/// Keep the call preview above the controls until the user opens the stage.
pub(super) fn popover(
    call: &ActiveCall,
    room: &Room,
    picture: Option<&Handle>,
    can_expand: bool,
) -> El<'static> {
    let feed = call.previews.docked();
    let has_feed = feed.is_some();
    if let Some(f) = feed.as_ref().filter(|_| !call.preview_hidden) {
        call.previews.draws(&f.sid, Layer::Low);
    }
    let hint = text("Open call view").size(12).font(BOLD);
    let frame = feed
        .as_ref()
        .filter(|_| !call.preview_hidden)
        .and_then(|f| f.picture().cloned());
    let preview: El<'static> = if let Some(frame) = frame {
        column![
            container(
                image(frame)
                    .width(Fill)
                    .height(Fill)
                    .content_fit(iced::ContentFit::Contain)
            )
            .width(Fill)
            .height(56)
            .style(|_| surface(RAIL, 5.)),
            hint
        ]
        .spacing(4)
        .into()
    } else {
        row![
            face(&room.name, picture, 30.),
            column![
                text(room.name.clone()).size(13).color(TEXT).height(17),
                hint.color(MUTED),
            ]
            .spacing(2)
        ]
        .spacing(8)
        .align_y(Center)
        .into()
    };
    let preview = button(preview)
        .padding(7)
        .width(Fill)
        .on_press_maybe(can_expand.then_some(Msg::ReturnToCall(call.id)))
        .style(|_, status| button::Style {
            background: Some(
                if status == button::Status::Hovered {
                    HOVER
                } else {
                    TRAY
                }
                .into(),
            ),
            border: Border {
                color: ACTIVE,
                width: 1.,
                ..Border::default().rounded(10)
            },
            text_color: TEXT,
            ..Default::default()
        });
    let mut card = column![preview].spacing(2);
    if has_feed {
        card = card.push(
            button(
                text(if call.preview_hidden {
                    "Show video preview"
                } else {
                    "Hide video preview"
                })
                .size(11),
            )
            .padding([2, 6])
            .style(nav(false))
            .on_press(Msg::HideCallPreview(call.id, !call.preview_hidden)),
        );
    }
    card.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_share_shows_watch_stream_until_watched() {
        use crate::desktop_call::{Participant, Roster};
        let (commands, backend) = async_channel::bounded(8);
        let mut app = crate::App::new(commands);
        app.logged_in = true;
        app.verified = true;
        app.connected = true;
        app.matrix_id = "@me:x".into();
        let lounge = || Room {
            name: "lounge".into(),
            has_metadata: true,
            voice: true,
            encrypted: true,
            ..Default::default()
        };
        let room = lounge();
        app.live.list.insert("!lounge".into(), lounge());
        let _ = app.update(Msg::OpenVoice("!lounge".into()));
        let Ok(crate::backend::Command::Voice { controls, .. }) = backend.try_recv() else {
            panic!("the call didn't start");
        };
        controls.roster().send_replace(Roster::from([(
            "@bo:x".to_owned(),
            Participant {
                screen: Some("TR_s".into()),
                ..Participant::default()
            },
        )]));
        let avatars = Avatars::default();
        let pictures = Pictures {
            avatars: &avatars,
            own: None,
        };
        let share = |app: &crate::App| {
            let call = app.call.as_ref().unwrap();
            let (_, cards) = cards(call, &room, "@me:x", &pictures);
            cards
                .into_iter()
                .find(|c| c.live)
                .map(|c| (c.user, c.share, c.feed.is_some(), c.person))
        };
        // A voice room's share: their picture with Watch Stream, first.
        let (user, offer, feed, person) = share(&app).expect("a share tile");
        assert_eq!(user, "@bo:x");
        assert_eq!(offer, Some(("TR_s".to_owned(), false)));
        assert!(!feed);
        assert_ne!(person, "");
        // Watched, it waits for the first frame.
        let id = app.call.as_ref().unwrap().id;
        let _ = app.update(Msg::Participant(
            id,
            "@bo:x".into(),
            crate::desktop_call::Peer::Watch("TR_s".into()),
        ));
        assert_eq!(share(&app).unwrap().1, Some(("TR_s".to_owned(), true)));
        // Their share ended: no tile.
        controls
            .roster()
            .send_replace(Roster::from([("@bo:x".to_owned(), Participant::default())]));
        assert!(share(&app).is_none());
    }

    #[test]
    fn scrolled_away_tiles_are_not_in_view() {
        // Seven thumbnails (1170 px) in a 500-px strip: scrolled by 340 px,
        // the third (336-498) through the fifth (672-834) show.
        let at = |offset, extent| Scroll { offset, extent };
        let shown = |scroll| {
            (0..7)
                .filter(|&i| in_view(scroll, (i, 7), THUMB_W, THUMB_GAP))
                .collect::<Vec<_>>()
        };
        assert_eq!(shown(at(0., 500.)), [0, 1, 2]);
        assert_eq!(shown(at(340., 500.)), [2, 3, 4]);
        assert_eq!(shown(at(676., 500.)), [4, 5, 6]);
        // Before the strip reported its size, and once the window is wide
        // enough for all of it (scrolling stops being reported), all show.
        assert_eq!(shown(at(340., 0.)), [0, 1, 2, 3, 4, 5, 6]);
        assert_eq!(shown(at(676., 1200.)), [0, 1, 2, 3, 4, 5, 6]);
        // Fewer tiles than when it scrolled: the offset can't pass the end.
        assert!(in_view(at(676., 500.), (4, 5), THUMB_W, THUMB_GAP));
        // A grid of four 165-px rows in 400 px, scrolled to the bottom.
        let rows: Vec<_> = (0..4)
            .filter(|&r| in_view(at(292., 400.), (r, 4), ROW_H, ROW_GAP))
            .collect();
        assert_eq!(rows, [1, 2, 3]);
    }

    #[test]
    fn grid_tiles_need_less_picture_as_they_shrink() {
        assert_eq!(grid_layer(1), Layer::High);
        assert_eq!(grid_layer(2), Layer::Medium);
        assert_eq!(grid_layer(6), Layer::Medium);
        assert_eq!(grid_layer(7), Layer::Low);
    }
}
