//! The call's stage: a grid of tiles, or one focused with the rest in a
//! strip below, and under them the control bar (calls plan U6): Camera,
//! Screen, Mute, Deafen, Disconnect and Full screen. Each tile's name badge
//! shows a red MicOff while that person is muted and HeadphonesOff while
//! deafened; hovering a big tile shows its toolbar: Focus or Unfocus, Full
//! screen, their volume (their menu, with User Volume) and, on a screen
//! share, Stop watching, or Stream settings and Stop streaming on your own
//! (calls plan U4). Someone else's share shows their picture and Watch
//! Stream until you watch it (voice rooms; DMs watch at once). In full
//! screen (stage.rs) the stage is the whole window: the focused tile or the
//! grid, with the control bar floating over its foot. A tile with video
//! pops out into a window of its own (calls plan C5, popout.rs) from its
//! toolbar's Pop Out, or the header's for the focused tile; the stage then
//! shows "Popped out" in its place, with Bring back.
use super::icons::{Icon, hover_icon, icon, with_tip};
use super::{BOLD, El, Msg, Room, colour_game, face, nav, primary, surface, video_frame};
use crate::avatars::Avatars;
use crate::desktop_call::{
    ActiveCall, Feed, GoLiveMsg, Layer, Peer, Scroll, Scrolled, StageScroll, VideoInput, can_share,
};
use crate::palette::pal;
use crate::popout::{Popout, PopoutMsg};
use crate::qa_layout::tag;
use crate::stage::StageMsg;
use iced::widget::image::Handle;
use iced::{
    Alignment::Center,
    Border, Color, Fill, Length,
    widget::{
        Column, Row, Space, button, column, container, hover, row, scrollable, sensor, stack, text,
        tooltip,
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
    /// Their microphone is muted, and they're deafened: the badge's MicOff
    /// and HeadphonesOff. Never on a screen share's tile.
    muted: bool,
    deafened: bool,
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
    /// The window its video is popped out into (calls plan C5).
    popped: Option<iced::window::Id>,
}
impl Card {
    /// The track this tile shows: its feed's, or the share's it offers.
    fn sid(&self) -> Option<&String> {
        self.feed
            .as_ref()
            .map(|f| &f.sid)
            .or(self.share.as_ref().map(|(sid, _)| sid))
    }
    /// "screen" or "tile", for its QA names.
    fn kind(&self) -> &'static str {
        kind(self.live)
    }
    /// What its video comes from.
    fn source(&self) -> VideoInput {
        if self.live {
            VideoInput::Window
        } else {
            VideoInput::Camera
        }
    }
    /// Whether it has video, or offers some: what Hide members without
    /// video keeps.
    fn video(&self) -> bool {
        self.feed.is_some() || self.share.is_some()
    }
}
/// "screen" for a screen share's tile, "tile" for a camera's or picture's:
/// the kind in their QA names, and in a popout's.
pub(super) fn kind(live: bool) -> &'static str {
    if live { "screen" } else { "tile" }
}

/// A tile, tagged for the QA control map: `stage-tile:<user ID>` for their
/// camera or picture, `stage-screen:<user ID>` for their screen; on the
/// badge `stage-muted:` and `stage-deafened:`; on an unwatched share
/// `watch-stream:` (all with the same ID); and its hover toolbar's buttons
/// (see [`toolbar`]).
fn card(
    c: &Card,
    call: &ActiveCall,
    small: bool,
    selectable: bool,
    tools: Option<El<'static>>,
) -> El<'static> {
    tag(
        format!("stage-{}:{}", c.kind(), c.user),
        if c.speaking { "speaking" } else { "" },
        "",
        tile(c, call, small, selectable, tools),
    )
}
/// Watch Stream, under the picture on someone's share nobody here watches.
fn watch_button(name: String, action: Msg) -> El<'static> {
    tag(
        name,
        "",
        "Watch Stream",
        button(text("Watch Stream").size(13).font(BOLD))
            .padding([6, 12])
            .style(primary)
            .on_press(action),
    )
}

/// What a big tile's hover toolbar offers.
struct Tools {
    /// Focus it (false), or Unfocus it (true, it's the focused one).
    focus: Option<bool>,
    fullscreen: bool,
    /// The room, for the volume shortcut's menu (someone else's tile).
    room: String,
}

/// A button of the hover toolbar or the control bar (or a popout's, view/
/// popout.rs): an icon on `fill`, lighter while hovered, with its tooltip,
/// tagged `name` in `state`.
pub(super) fn tool(
    name: String,
    state: &'static str,
    tip: &'static str,
    glyph: Icon,
    (fill, glyph_color, size): (Color, Color, f32),
    action: Option<Msg>,
) -> El<'static> {
    let control = button(hover_icon(
        glyph,
        size * 0.5,
        size,
        glyph_color,
        glyph_color,
    ))
    .padding(0)
    .style(move |_, status| {
        let lift = match status {
            button::Status::Hovered | button::Status::Pressed => 0.08,
            _ => 0.,
        };
        let background = Color {
            r: fill.r + lift,
            g: fill.g + lift,
            b: fill.b + lift,
            a: if status == button::Status::Disabled {
                fill.a * 0.45
            } else {
                fill.a
            },
        };
        button::Style {
            background: Some(background.into()),
            border: Border::default().rounded(size / 4.),
            ..Default::default()
        }
    })
    .on_press_maybe(action);
    tag(
        name,
        state,
        tip,
        with_tip(control, tip, tooltip::Position::Top),
    )
}

/// Toolbar buttons: neutral, and red for Stop streaming.
pub(super) fn tool_style() -> (Color, Color, f32) {
    (pal().tool, pal().text_strong, 30.)
}
fn tool_stop_style() -> (Color, Color, f32) {
    (pal().hang_up, Color::WHITE, 30.)
}

/// A big tile's hover toolbar, at its top-right corner: Stream settings and
/// Stop streaming on your own share, Stop watching on someone's watched
/// share, their volume (their menu, with User Volume) on someone else's
/// tile, Focus or Unfocus, Pop Out on a tile with video (calls plan C5), and
/// Full screen; a popped-out tile has neither of the last two. Tagged
/// `stream-settings`, `stream-stop`, `stop-watching:<user ID>`, and
/// `volume-<kind>:`, `focus-<kind>:` (state on while focused),
/// `popout-<kind>:` and `fullscreen-<kind>:` (state on in full screen) with
/// the tile's kind and user ID.
fn toolbar(c: &Card, call: &ActiveCall, tools: &Tools) -> El<'static> {
    let id = call.id;
    let kind = c.kind();
    let mut bar = row![].spacing(4);
    if c.live && c.local {
        bar = bar
            .push(tool(
                "stream-settings".into(),
                "",
                "Stream settings",
                Icon::Gear,
                tool_style(),
                Some(Msg::GoLive(GoLiveMsg::Open)),
            ))
            .push(tool(
                "stream-stop".into(),
                "",
                "Stop streaming",
                Icon::ScreenShareOff,
                tool_stop_style(),
                Some(Msg::GoLive(GoLiveMsg::Stop)),
            ));
    } else if c.live && c.feed.is_some() {
        bar = bar.push(tool(
            format!("stop-watching:{}", c.user),
            "",
            "Stop watching",
            Icon::ScreenShareOff,
            tool_style(),
            Some(Msg::Participant(id, c.user.clone(), Peer::StopWatching)),
        ));
    }
    if !c.local {
        let open = crate::context_menu::Event::Open {
            target: crate::context_menu::Target::User {
                room: tools.room.clone(),
                user: c.user.clone(),
            },
            place: place(c),
            at: None,
            keyboard: false,
        };
        bar = bar.push(tool(
            format!("volume-{kind}:{}", c.user),
            "",
            "User Volume",
            Icon::Speaker,
            tool_style(),
            Some(Msg::ContextMenu(open)),
        ));
    }
    if let (Some(focused), Some(sid)) = (tools.focus, c.sid()) {
        bar = bar.push(tool(
            format!("focus-{kind}:{}", c.user),
            if focused { "on" } else { "off" },
            if focused { "Unfocus" } else { "Focus" },
            if focused { Icon::Grid } else { Icon::Focus },
            tool_style(),
            Some(Msg::FocusVideo(id, (!focused).then(|| sid.clone()))),
        ));
    }
    if c.popped.is_some() {
        return toolbar_at_corner(c, call, bar);
    }
    // A browser tab has only its own window.
    if c.feed.is_some() && cfg!(not(target_arch = "wasm32")) {
        bar = bar.push(tool(
            format!("popout-{kind}:{}", c.user),
            "",
            "Pop Out",
            Icon::PopOut,
            tool_style(),
            Some(Msg::Popout(PopoutMsg::Open(id, c.user.clone(), c.source()))),
        ));
    }
    bar = bar.push(tool(
        format!("fullscreen-{kind}:{}", c.user),
        if tools.fullscreen { "on" } else { "off" },
        if tools.fullscreen {
            "Exit Full Screen"
        } else {
            "Full Screen"
        },
        if tools.fullscreen {
            Icon::Shrink
        } else {
            Icon::Expand
        },
        tool_style(),
        Some(Msg::Stage(StageMsg::Fullscreen(
            !tools.fullscreen,
            c.sid().cloned(),
        ))),
    ));
    toolbar_at_corner(c, call, bar)
}

fn toolbar_at_corner(c: &Card, call: &ActiveCall, bar: Row<'static, Msg>) -> El<'static> {
    let sheet = c
        .feed
        .as_ref()
        .filter(|_| c.popped.is_none())
        .and_then(|f| f.sheet.as_ref());
    let bar =
        bar.extend(sheet.map(|s| super::share_annotations::chooser(call, &c.user, s, c.local)));
    container(tag(format!("tools-{}:{}", c.kind(), c.user), "", "", bar))
        .width(Fill)
        .height(Fill)
        .padding(8)
        .align_x(iced::alignment::Horizontal::Right)
        .align_y(iced::alignment::Vertical::Top)
        .into()
}

/// What a popped-out tile shows in its place (calls plan C5): "Popped out"
/// and, on a big tile, Bring back, which closes the window. Tagged
/// `popped-<kind>:<user ID>` and `popped-return-<kind>:`.
fn popped_out(c: &Card, window: iced::window::Id, small: bool) -> El<'static> {
    let kind = c.kind();
    let mut middle = column![
        icon(
            Icon::PopOut,
            if small { 22. } else { 36. },
            pal().text_secondary
        ),
        text("Popped out")
            .size(if small { 12 } else { 15 })
            .font(BOLD)
            .color(pal().text_strong),
    ]
    .spacing(if small { 4 } else { 10 })
    .align_x(Center);
    if !small {
        middle = middle.push(tag(
            format!("popped-return-{kind}:{}", c.user),
            "",
            "Return to stage",
            button(text("Bring back").size(13).font(BOLD))
                .padding([6, 12])
                .style(primary)
                .on_press(Msg::Popout(PopoutMsg::Close(window))),
        ));
    }
    container(tag(format!("popped-{kind}:{}", c.user), "", "", middle))
        .center(Fill)
        .into()
}

/// Which of its person's places a tile is, for their right-click menu
/// (`context_menu::Open::place`).
fn place(c: &Card) -> String {
    match c.sid() {
        Some(sid) => format!("tile {sid}"),
        None => "tile".into(),
    }
}

/// A red mark on a tile's badge: MicOff or HeadphonesOff.
fn badge_mark(name: String, glyph: Icon, tip: &'static str, small: bool) -> El<'static> {
    tag(
        name,
        "",
        tip,
        icon(glyph, if small { 13. } else { 16. }, pal().danger),
    )
}

fn tile(
    c: &Card,
    call: &ActiveCall,
    small: bool,
    selectable: bool,
    tools: Option<El<'static>>,
) -> El<'static> {
    let id = call.id;
    let watch = c.share.as_ref().filter(|_| c.feed.is_none());
    let body: El = if let Some(window) = c.popped {
        popped_out(c, window, small)
    } else if let Some(f) = &c.feed
        && let Some(frame) = f.picture()
    {
        super::share_annotations::overlay(
            video_frame::frame(frame.clone()).into(),
            call,
            f.sheet.clone(),
            frame,
            !small,
        )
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
                middle = middle.push(watch_button(
                    format!("watch-stream:{}", c.user),
                    Msg::Participant(id, c.user.clone(), Peer::Watch(sid.clone())),
                ));
            }
            Some((_, true)) if !small => {
                middle = middle.push(text("Joining stream…").size(13).color(pal().text_secondary));
            }
            _ => (),
        }
        container(middle).center(Fill).into()
    };
    let mut badge = row![
        text(c.name.clone())
            .size(if small { 12 } else { 14 })
            .font(BOLD)
            .color(pal().text_strong)
    ]
    .align_y(Center)
    .spacing(6);
    if c.live {
        badge = badge.push(
            container(text("LIVE").size(11).font(BOLD).color(iced::Color::WHITE))
                .padding([2, 5])
                .style(|_| surface(pal().live, 4.)),
        );
    }
    // A deafened person's microphone is off too, as U3's roster shows.
    if c.muted || c.deafened {
        badge = badge.push(badge_mark(
            format!("stage-muted:{}", c.user),
            Icon::MicOff,
            "Muted",
            small,
        ));
    }
    if c.deafened {
        badge = badge.push(badge_mark(
            format!("stage-deafened:{}", c.user),
            Icon::HeadphonesOff,
            "Deafened",
            small,
        ));
    }
    let foot = row![
        container(badge)
            .padding([3, 7])
            .style(|_| surface(pal().tile_badge, 5.)),
        Space::new().width(Fill),
    ]
    .spacing(6)
    .align_y(Center);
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
                    pal().tile_speaking
                } else {
                    pal().tile
                },
                10.,
            );
            s.border = Border::default()
                .rounded(10)
                .color(if speaking {
                    pal().tile_ring
                } else {
                    pal().tile_edge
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
    let base: El = if selectable && let Some(action) = action {
        button(visual)
            .padding(1)
            .style(nav(false))
            .width(Fill)
            .height(Fill)
            .on_press(action)
            .into()
    } else {
        visual.into()
    };
    // The toolbar shows while the pointer is over the tile. Its buttons are
    // in the tree (and the QA map) either way.
    match tools {
        Some(tools) => hover(base, tools),
        None => base,
    }
}

/// What the stage shows besides the call: whose pictures the cards show
/// (the loaded ones and the account's own), your own Mute and Deafen (the
/// window's, which the roster doesn't have), and how it's shown (stage.rs).
pub(super) struct Context<'a> {
    pub avatars: &'a Avatars,
    pub own: Option<&'a str>,
    pub muted: bool,
    pub deafened: bool,
    pub hide_no_video: bool,
    pub fullscreen: bool,
    /// The window is low: a game's board needs the strip's height.
    pub low: bool,
    /// The streams popped out into windows of their own (calls plan C5).
    pub popouts: &'a [Popout],
}

fn cards(
    call: &ActiveCall,
    room: &Room,
    me: &str,
    pictures: &Context,
) -> (Option<String>, Vec<Card>) {
    let (focus, feeds) = call.previews.snapshot();
    let roster = call.roster.borrow();
    let watching = call.audio.borrow().watching.clone();
    let speaking = |u: &str| roster.get(u).is_some_and(|p| p.speaking);
    // Muted and deafened: yours from the window, theirs from the roster.
    let silenced = |u: &str| {
        if u == me {
            (pictures.muted || pictures.deafened, pictures.deafened)
        } else {
            roster
                .get(u)
                .map_or((false, false), |p| (p.muted, p.deafened))
        }
    };
    let mut out = Vec::new();
    let mut users = room.voice_users();
    users.insert(me);
    if let Some(peer) = call.peer.as_deref() {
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
                muted: !live && silenced(u).0,
                deafened: !live && silenced(u).1,
                name: if live { screen_name() } else { name.into() },
                person: name.into(),
                picture: picture.clone(),
                local,
                live,
                speaking: !live && speaking(u),
                feed: Some(f.clone()),
                share: (live && !local).then(|| (f.sid.clone(), true)),
                popped: pictures
                    .popouts
                    .iter()
                    .find(|p| p.shows(call.id, u, f.source))
                    .map(|p| p.window),
            });
        }
        // Their share, while we don't receive it: Watch Stream.
        if !local
            && !streaming
            && let Some(sid) = roster.get(u).and_then(|p| p.screen.clone())
        {
            out.push(Card {
                user: u.to_owned(),
                muted: false,
                deafened: false,
                name: screen_name(),
                person: name.into(),
                picture: picture.clone(),
                local,
                live: true,
                speaking: false,
                feed: None,
                share: Some((sid, watching.watches(u))),
                popped: None,
            });
        }
        if !camera {
            out.push(Card {
                user: u.to_owned(),
                muted: silenced(u).0,
                deafened: silenced(u).1,
                name: name.into(),
                person: name.into(),
                picture,
                local,
                live: false,
                speaking: speaking(u),
                feed: None,
                share: None,
                popped: None,
            });
        }
    }
    out.sort_by_key(|c| (!c.live, c.feed.is_none(), c.local, c.name.clone()));
    (focus, out)
}

/// The focused tile, if one is (pinned, chosen by Focus), and the tile the
/// stage shows big: the pinned one, or in a DM a share or the other
/// person. A voice room without one shows the grid.
fn select(
    call: &ActiveCall,
    cards: &[Card],
    focus: Option<&String>,
) -> (Option<usize>, Option<usize>) {
    let pinned = cards
        .iter()
        .position(|c| c.sid().is_some_and(|sid| Some(sid) == focus));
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
    (pinned, selected)
}

/// The stream the stage shows big, for the header's Pop Out: whose it is
/// and what it shows, while it plays and isn't popped out already.
pub(super) fn focused_stream(
    call: &ActiveCall,
    room: &Room,
    me: &str,
    ctx: &Context,
) -> Option<(String, VideoInput)> {
    let (focus, mut cards) = cards(call, room, me, ctx);
    if ctx.hide_no_video {
        cards.retain(Card::video);
    }
    let (_, selected) = select(call, &cards, focus.as_ref());
    let c = &cards[selected?];
    (c.feed.is_some() && c.popped.is_none()).then(|| (c.user.clone(), c.source()))
}

/// Wraps a tile in its person's right-click menu: the tile, their user ID,
/// and which of their tiles it is (`context_menu::Open::place`).
pub(super) type Menu<'m, 'a> = &'m dyn Fn(El<'static>, &str, String) -> El<'a>;

/// The stage: its tiles, then `bar` (the control bar, which the caller may
/// wrap in the Go Live sheet's popover) under them, or over their foot in
/// full screen. While the colour game is open it has the tiles' place, and
/// everyone is in the strip under it, if the window has the height for both.
pub(super) fn view<'a>(
    call: &ActiveCall,
    room: &Room,
    me: &str,
    ctx: &Context,
    menu: Menu<'_, 'a>,
    bar: El<'a>,
) -> El<'a> {
    let (focus, mut cards) = cards(call, room, me, ctx);
    if ctx.hide_no_video {
        cards.retain(Card::video);
    }
    let full = ctx.fullscreen;
    let tools = |focus: Option<bool>| Tools {
        focus,
        fullscreen: full,
        room: call.room.clone(),
    };
    let card = |c: &Card, small, selectable, tools: Option<Tools>| {
        let tools = tools.map(|t| toolbar(c, call, &t));
        menu(card(c, call, small, selectable, tools), &c.user, place(c))
    };
    let (pinned, selected) = select(call, &cards, focus.as_ref());
    // The tiles in a row, but for the one shown big.
    let strip = |big: Option<usize>| -> El {
        let thumbs: Vec<&Card> = cards
            .iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != big)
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
            container(card(c, true, true, None))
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
        container(strip)
            .width(Fill)
            .height(102)
            .align_x(Center)
            .into()
    };
    let game = colour_game::stage(call, room);
    let playing = game.is_some();
    let content: El = if let Some(game) = game {
        let mut stage = column![container(game).width(Fill).height(Fill)].spacing(8);
        if !cards.is_empty() && !full && !ctx.low {
            stage = stage.push(strip(None));
        }
        stage.into()
    } else if cards.is_empty() {
        container(
            text("Nobody here has their video on")
                .size(14)
                .color(pal().text_secondary),
        )
        .center(Fill)
        .into()
    } else if let Some(index) = selected {
        let active = &cards[index];
        let mut stage = column![].spacing(8);
        if full {
            // Full screen: the one tile, nothing above or below it.
        } else if active.live || pinned.is_some() && call.group {
            let mut label = row![
                text(if active.live {
                    "SCREEN SHARE"
                } else {
                    "FOCUS VIEW"
                })
                .font(BOLD)
                .size(11)
                .color(pal().text_secondary),
                text(active.name.clone()).size(14).color(pal().text_strong),
                Space::new().width(Fill)
            ]
            .align_y(Center)
            .spacing(8);
            if call.group {
                label = label.push(tag(
                    "stage-grid",
                    "",
                    "Back to grid",
                    button("Back to grid")
                        .style(nav(false))
                        .on_press(Msg::FocusVideo(call.id, None)),
                ));
            }
            stage = stage.push(label);
        } else if !active.local
            && active.feed.is_none()
            && call.video_peer.is_some()
            && call.label == "Connected"
        {
            stage = stage.push(
                text("No incoming video")
                    .size(13)
                    .color(pal().text_secondary),
            );
        }
        if let Some(f) = &active.feed {
            call.previews.draws(&f.sid, Layer::High);
        }
        // Focused by choice, it offers Unfocus; picked by itself (a DM's
        // other person, a share), there's nothing to unfocus.
        let focused = pinned.is_some().then_some(true);
        stage = stage.push(
            container(card(active, false, false, Some(tools(focused))))
                .width(Fill)
                .height(Fill),
        );
        if cards.len() > 1 && !full {
            stage = stage.push(strip(Some(index)));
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
            let mut cells = Row::with_children(
                chunk
                    .iter()
                    .map(|c| card(c, false, true, Some(tools(Some(false))))),
            )
            .spacing(8);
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
    if full && !playing {
        // The bar floats over the tiles' foot.
        let bar = container(bar)
            .width(Fill)
            .height(Fill)
            .padding(16)
            .align_x(iced::alignment::Horizontal::Center)
            .align_y(iced::alignment::Vertical::Bottom);
        return stack![container(content).width(Fill).height(Fill), bar].into();
    }
    // An invitation comes and goes without moving the tiles' place in the
    // tree, which holds how far they are scrolled.
    let invitation: El = colour_game::invitation(call, room).map_or_else(
        || Space::new().into(),
        |card| {
            container(card)
                .padding(iced::Padding::from([0, 12]).top(6))
                .into()
        },
    );
    column![
        invitation,
        container(content).width(Fill).height(Fill).padding([6, 12]),
        container(bar).center_x(Fill).padding([6, 12]),
    ]
    .into()
}

const BAR: f32 = 44.;

/// The stage's control bar (calls plan U6), at its bottom centre: Camera,
/// Screen (Go Live while off), the colour game, Mute, Deafen, Disconnect and
/// Full screen, all icons. Tagged `stage-bar`, and `bar-camera`, `bar-screen`
/// (off/starting/live), `bar-game` (off/waiting/on), `bar-mute` (off/on/deafened), `bar-deafen`
/// (off/on), `bar-disconnect` and `bar-fullscreen` (off/on).
pub(super) fn control_bar(
    call: &ActiveCall,
    muted: bool,
    deafened: bool,
    fullscreen: bool,
) -> El<'static> {
    let active = !call.cancel.is_closed();
    let mode = call.audio.borrow();
    let mut bar = row![].spacing(8).align_y(Center);
    for (input, glyph, name) in [
        (VideoInput::Camera, Icon::Video, "bar-camera"),
        (VideoInput::Window, Icon::ScreenShare, "bar-screen"),
    ] {
        let slot = input as usize;
        let requested = mode.video[slot].is_some();
        let live = call.video_status[slot].live;
        let (state, fill) = match (requested, live) {
            (true, true) => ("live", pal().go_live_on),
            (true, false) => ("starting", pal().go_live_starting),
            _ => ("off", pal().stage_button),
        };
        // Screen opens Go Live; while sharing (or starting), it stops.
        let action = if input == VideoInput::Window && !requested {
            Msg::GoLive(GoLiveMsg::Open)
        } else {
            Msg::ToggleVideo(input)
        };
        bar = bar.push(tool(
            name.into(),
            state,
            input.control(requested, live),
            glyph,
            (fill, pal().text_strong, BAR),
            (active && (input == VideoInput::Camera || can_share())).then_some(action),
        ));
    }
    let (state, tip, action) = colour_game::control(call);
    let fill = match state {
        "waiting" => pal().accent,
        "on" => pal().selected,
        _ => pal().stage_button,
    };
    bar = bar.push(tool(
        "bar-game".into(),
        state,
        tip,
        Icon::Dice,
        (fill, pal().text_strong, BAR),
        action.filter(|_| active),
    ));
    let mic_off = muted || deafened;
    bar = bar
        .push(tool(
            "bar-mute".into(),
            if deafened {
                "deafened"
            } else if muted {
                "on"
            } else {
                "off"
            },
            if deafened {
                "Mic muted while deafened"
            } else if muted {
                "Unmute"
            } else {
                "Mute"
            },
            if mic_off { Icon::MicOff } else { Icon::Mic },
            if mic_off {
                (pal().stage_button_off, pal().danger, BAR)
            } else {
                (pal().stage_button, pal().text_strong, BAR)
            },
            (!deafened).then_some(Msg::ToggleMic),
        ))
        .push(tool(
            "bar-deafen".into(),
            if deafened { "on" } else { "off" },
            if deafened { "Undeafen" } else { "Deafen" },
            if deafened {
                Icon::HeadphonesOff
            } else {
                Icon::Headphones
            },
            if deafened {
                (pal().stage_button_off, pal().danger, BAR)
            } else {
                (pal().stage_button, pal().text_strong, BAR)
            },
            Some(Msg::ToggleDeafen),
        ))
        .push(tool(
            "bar-disconnect".into(),
            "",
            "Disconnect",
            Icon::PhoneOff,
            (pal().hang_up, Color::WHITE, BAR),
            active.then_some(Msg::EndCall),
        ))
        .extend(fullscreen.then(|| {
            tool(
                "bar-chat".into(),
                if call.chat_docked { "on" } else { "off" },
                if call.chat_docked {
                    "Close Chat Dock"
                } else {
                    "Open Chat Dock"
                },
                Icon::Chat,
                (pal().stage_button, pal().icon, BAR),
                active.then_some(Msg::Stage(StageMsg::ChatDock(call.id, !call.chat_docked))),
            )
        }))
        .push(tool(
            "bar-fullscreen".into(),
            if fullscreen { "on" } else { "off" },
            if fullscreen {
                "Exit Full Screen"
            } else {
                "Full Screen"
            },
            if fullscreen {
                Icon::Shrink
            } else {
                Icon::Expand
            },
            (pal().stage_button, pal().icon, BAR),
            active.then_some(Msg::Stage(StageMsg::Fullscreen(!fullscreen, None))),
        ));
    tag(
        "stage-bar",
        "",
        "",
        container(bar)
            .padding(8)
            .style(|_| surface(pal().tool_bar, 14.)),
    )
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
        .and_then(|f| Some((f, f.picture()?)));
    let preview: El<'static> = if let Some((feed, frame)) = frame {
        column![
            container(super::share_annotations::overlay(
                video_frame::frame(frame.clone()).into(),
                call,
                feed.sheet.clone(),
                frame,
                false
            ))
            .width(Fill)
            .height(56)
            .style(|_| surface(pal().bg_tertiary, 5.)),
            hint
        ]
        .spacing(4)
        .into()
    } else {
        row![
            face(&room.name, picture, 30.),
            column![
                text(room.name.clone())
                    .size(13)
                    .color(pal().text_strong)
                    .height(17),
                hint.color(pal().text_secondary),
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
                    pal().hover
                } else {
                    pal().bg_secondary_alt
                }
                .into(),
            ),
            border: Border {
                color: pal().selected,
                width: 1.,
                ..Border::default().rounded(10)
            },
            text_color: pal().text_strong,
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
        let pictures = Context {
            avatars: &avatars,
            own: None,
            muted: false,
            deafened: false,
            hide_no_video: false,
            fullscreen: false,
            low: false,
            popouts: &[],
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
    fn badges_show_who_is_muted_and_the_filter_keeps_video() {
        use crate::desktop_call::{Participant, Roster};
        let (commands, backend) = async_channel::bounded(8);
        let mut app = crate::App::new(commands);
        app.logged_in = true;
        app.verified = true;
        app.connected = true;
        app.matrix_id = "@me:x".into();
        // Bo's membership shows in the room; Cy's share brings Cy in.
        let lounge = || Room {
            name: "lounge".into(),
            has_metadata: true,
            voice: true,
            encrypted: true,
            voice_members: [(
                "bo-device".to_owned(),
                ("@bo:x".to_owned(), crate::desktop_call::now() + 60_000),
            )]
            .into(),
            ..Default::default()
        };
        let room = lounge();
        app.live.list.insert("!lounge".into(), lounge());
        let _ = app.update(Msg::OpenVoice("!lounge".into()));
        let Ok(crate::backend::Command::Voice { controls, .. }) = backend.try_recv() else {
            panic!("the call didn't start");
        };
        // Bo is muted; Cy is deafened (so muted too) and shares.
        controls.roster().send_replace(Roster::from([
            (
                "@bo:x".to_owned(),
                Participant {
                    muted: true,
                    ..Participant::default()
                },
            ),
            (
                "@cy:x".to_owned(),
                Participant {
                    muted: true,
                    deafened: true,
                    screen: Some("TR_c".into()),
                    ..Participant::default()
                },
            ),
        ]));
        let avatars = Avatars::default();
        // Your own state is the window's: deafened shows MicOff too.
        let ctx = Context {
            avatars: &avatars,
            own: None,
            muted: false,
            deafened: true,
            hide_no_video: false,
            fullscreen: false,
            low: false,
            popouts: &[],
        };
        let call = app.call.as_ref().unwrap();
        let (_, mut all) = cards(call, &room, "@me:x", &ctx);
        let badge = |user: &str, live: bool| {
            all.iter()
                .find(|c| c.user == user && c.live == live)
                .map(|c| (c.muted, c.deafened))
        };
        assert_eq!(badge("@bo:x", false), Some((true, false)));
        assert_eq!(badge("@cy:x", false), Some((true, true)));
        // A screen share's tile has no microphone to show.
        assert_eq!(badge("@cy:x", true), Some((false, false)));
        assert_eq!(badge("@me:x", false), Some((true, true)));
        // Hide members without video: only Cy's share (offered, unwatched).
        all.retain(Card::video);
        assert_eq!(all.len(), 1);
        assert!(all[0].live && all[0].user == "@cy:x");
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
