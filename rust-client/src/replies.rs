//! Jumping to a message: a reply's quoted line, a desktop notification, the
//! mentions inbox, a search hit, a pin or a link. The open room's own
//! timeline moves there, as Discord's does. A message that's loaded already
//! is scrolled to at once. Otherwise older pages load until it is, with the
//! progress and a Cancel at the bottom of the timeline; then the shown
//! window moves to it and the timeline scrolls it into view. Its highlight
//! fades away; you're in the room as usual: scroll either way, reply, send.
//!
//! While older pages load, the engine looks the message up on its own (one
//! `/context` request). A message this account can't see (sent before it
//! joined, or not in this room at all) ends the search at once with a short
//! notice instead of loading the room's whole history. Otherwise its time
//! says how far back the search still has to go, and a search that has
//! loaded a few pages past that time without finding it (an event the
//! timeline doesn't show) gives up the same way.
use crate::{App, Msg, Request, engine::rt::Instant, rooms::Room};
use iced::Task;

/// Posts shown below the message once it's found.
const BELOW: usize = 60;
/// Posts loaded above it before it's shown, unless the room starts
/// sooner: it opens with what led up to it, and loading more above it
/// later moves nothing on screen.
const ABOVE: usize = 10;
/// Older pages loaded past the message's time before it counts as not
/// in the timeline: servers' clocks differ a little.
const PAST: u32 = 3;
/// Older pages loaded when the engine couldn't say when the message was
/// sent (it was offline, say): about two thousand messages.
const BLIND: u32 = 40;
/// How long to wait before believing a room's start is reached.
const SETTLE: std::time::Duration = std::time::Duration::from_millis(500);

/// What the bar says when the message can't be found.
pub const MISSING: &str =
    "Couldn’t find that message. It may have been deleted, or sent before you joined.";
pub const TOO_FAR: &str = "Couldn’t find that message in this room’s history.";

/// A jump in the open room.
#[derive(Clone, Debug, PartialEq)]
pub struct Jump {
    pub room: String,
    pub event: String,
    pub stage: Stage,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    /// Loading older pages until the message is there.
    Seeking(Seeking),
    /// When the destination was revealed. Keep the navigation target even
    /// after the visual highlight fades.
    Shown(Instant),
    /// Not found; the bar says why until dismissed.
    Missing(&'static str),
}

/// How the search for a message that isn't loaded is going.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seeking {
    /// Older pages asked for.
    pub pages: u32,
    /// Of those, pages asked for once posts older than the message's time
    /// were loaded.
    pub past: u32,
    /// When the message was sent, once the engine has looked it up.
    pub time: Option<i64>,
    /// It was loaded among the oldest posts, and a page above it was
    /// asked for.
    pub above: bool,
    /// The engine is still looking it up.
    pub locating: bool,
    /// How many posts the room had when its start first seemed reached,
    /// and when: a snapshot can say so before a page's older posts are all
    /// in it.
    pub ended: Option<(usize, Instant)>,
}

/// Whether the room's history can load an older page now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pager {
    Ready,
    /// A page is loading.
    Busy,
    /// Offline, or the room's timeline isn't open (yet).
    Off,
}

/// What a search does next, given the room's loaded posts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Next {
    /// The message is loaded, at this index.
    Show(usize),
    /// Nothing for now: a page is loading, or the room's timeline isn't
    /// open yet.
    Wait,
    /// It's loaded, but among the oldest posts: load a page above it
    /// first.
    Above,
    /// The start seems reached: look again in a moment, once the page's
    /// last posts are in (this many posts now).
    Settle(usize),
    /// Load an older page.
    Page,
    /// Not in the timeline: the start is reached, or the posts are well
    /// past its time, or too many pages went by without knowing its time.
    Missing(&'static str),
}

impl Seeking {
    /// The next step, with the room's history `pager`.
    pub fn next(&self, r: &Room, event: &str, pager: Pager) -> Next {
        if let Some(index) = r.position(event) {
            return match pager {
                _ if index >= ABOVE || r.end || self.above => Next::Show(index),
                Pager::Ready => Next::Above,
                Pager::Busy => Next::Wait,
                // Without more to load, it shows as it is.
                Pager::Off => Next::Show(index),
            };
        }
        if pager != Pager::Ready {
            return Next::Wait;
        }
        let len = r.posts().len();
        if r.end && self.locating {
            // The target may be a thread reply, absent from every room page.
            return Next::Wait;
        }
        if r.end {
            return match self.ended {
                Some((n, at)) if n == len && at.elapsed() >= SETTLE => Next::Missing(MISSING),
                Some((n, _)) if n == len => Next::Wait,
                _ => Next::Settle(len),
            };
        }
        if self.past >= PAST {
            return Next::Missing(TOO_FAR);
        }
        if self.time.is_none() && !self.locating && self.pages >= BLIND {
            return Next::Missing(TOO_FAR);
        }
        Next::Page
    }

    /// The oldest loaded post is older than the message: pages from here
    /// on count toward giving up.
    fn passed(&self, r: &Room) -> bool {
        self.time
            .zip(r.posts().next())
            .is_some_and(|(time, oldest)| oldest.time < time)
    }
}

impl App {
    /// The open room's loaded post with this ID.
    pub fn visible_post(&self, id: &str) -> Option<&crate::rooms::Post> {
        self.live.list.get(&self.selected)?.by_id(id)
    }
    pub fn timeline_id(&self) -> iced::widget::Id {
        format!("timeline-{}", self.selected).into()
    }
    /// Scroll the timeline to its newest message (it's anchored at the
    /// bottom: offset 0 is the newest).
    pub fn anchor_history(&self) -> Task<Msg> {
        iced::widget::operation::scroll_to(
            self.timeline_id(),
            iced::widget::operation::AbsoluteOffset {
                x: None,
                y: Some(0.),
            },
        )
    }

    /// Older pages are loading to find a message: the timeline's own paging
    /// and window moves wait.
    pub fn seeking(&self) -> bool {
        self.jumping
            .as_ref()
            .is_some_and(|j| matches!(j.stage, Stage::Seeking(_)))
    }

    /// The open room's jump destination and the start of its visual cue.
    pub fn shown_jump(&self) -> Option<(&str, Instant)> {
        let j = self.jumping.as_ref().filter(|j| j.room == self.selected)?;
        match j.stage {
            Stage::Shown(at) => Some((&j.event, at)),
            _ => None,
        }
    }

    pub fn jumped_to(&self) -> Option<&str> {
        self.shown_jump().map(|(event, _)| event)
    }

    /// Stop a jump: its search, highlight or notice.
    pub fn end_jump(&mut self) {
        self.jumping = None;
        self.discussions.clear_jump();
    }

    /// Jump to `id` in the open room: show it now if it's loaded, else
    /// start looking for it.
    pub fn jump(&mut self, id: String) -> Task<Msg> {
        self.start_jump(id);
        self.continue_jump()
    }

    /// Start a jump to `id` in the open room. The rest happens after each
    /// update (`continue_jump`), so a caller that returns its own task
    /// early uses [`App::jump`] instead.
    pub fn start_jump(&mut self, id: String) {
        self.discussions.clear_jump();
        self.status.clear();
        let room = self.selected.clone();
        let Some(r) = self.live.list.get(&room) else {
            return;
        };
        let loaded = r.by_id(&id).is_some();
        self.show_timeline();
        // The jump wins over going back to the room's remembered place.
        self.returning = None;
        self.jumping = Some(Jump {
            room: room.clone(),
            event: id.clone(),
            stage: Stage::Seeking(Seeking::default()),
        });
        if !loaded && self.logged_in && self.connected {
            let (r, e) = (room.clone(), id.clone());
            self.command(
                |seq| crate::engine::Command::Locate {
                    id: seq,
                    room: r,
                    event: e,
                },
                Request::Locate(room, id),
            );
            if let Some(Jump {
                stage: Stage::Seeking(s),
                ..
            }) = &mut self.jumping
            {
                s.locating = matches!(self.pending.get(&self.seq), Some(Request::Locate(..)));
            }
        }
    }

    /// The engine found when the message was sent.
    pub(crate) fn jump_located(
        &mut self,
        room: &str,
        event: &str,
        time: i64,
        thread: Option<String>,
    ) {
        if let Some(s) = self.seeking_for(room, event) {
            s.locating = false;
            s.time = Some(time);
            if let Some(root) = thread
                && self.selected == room
            {
                self.end_jump();
                self.jump_to_thread(root, event.to_owned());
            }
        }
    }

    /// The engine couldn't look the message up: the homeserver says it
    /// isn't there for this account, or couldn't be asked.
    pub(crate) fn jump_unlocated(
        &mut self,
        room: &str,
        event: &str,
        failure: crate::engine::Failure,
    ) {
        use crate::engine::Failure;
        let missing = matches!(failure, Failure::Failed | Failure::Unavailable);
        let Some(s) = self.seeking_for(room, event) else {
            return;
        };
        s.locating = false;
        if missing && let Some(j) = &mut self.jumping {
            j.stage = Stage::Missing(MISSING);
        }
    }

    fn seeking_for(&mut self, room: &str, event: &str) -> Option<&mut Seeking> {
        match &mut self.jumping {
            Some(Jump {
                room: r,
                event: e,
                stage: Stage::Seeking(s),
            }) if r == room && e == event => Some(s),
            _ => None,
        }
    }

    /// Carry a jump on: show the message once it's loaded, or load the
    /// next older page. Runs after every update.
    pub(crate) fn continue_jump(&mut self) -> Task<Msg> {
        let Some(j) = &self.jumping else {
            return Task::none();
        };
        let (room, event) = (j.room.clone(), j.event.clone());
        if room != self.selected || !self.logged_in {
            self.jumping = None;
            return Task::none();
        }
        // The search view or the mentions inbox is up instead of the
        // timeline: nothing to scroll.
        if self.search.is_some() || self.mentions.is_some() {
            return Task::none();
        }
        let Stage::Seeking(s) = &j.stage else {
            return Task::none();
        };
        let Some(r) = self.live.list.get(&room) else {
            return Task::none();
        };
        let pager = if !self.verified
            || !self.connected
            || !self.loaded.contains(&room)
            || self.released.contains(&room)
            || self.reopening.as_ref() == Some(&room)
        {
            Pager::Off
        } else if self.paging(&room) {
            Pager::Busy
        } else {
            Pager::Ready
        };
        let (next, passed) = (s.next(r, &event, pager), s.passed(r));
        match next {
            Next::Show(index) => self.show_jump(index),
            Next::Wait => Task::none(),
            Next::Settle(len) => {
                if let Some(s) = self.seeking_for(&room, &event) {
                    s.ended = Some((len, Instant::now()));
                }
                let later = SETTLE + std::time::Duration::from_millis(50);
                Task::perform(crate::engine::rt::sleep(later), |()| Msg::JumpTick)
            }
            Next::Missing(why) => {
                if let Some(j) = &mut self.jumping {
                    j.stage = Stage::Missing(why);
                }
                Task::none()
            }
            Next::Page | Next::Above => {
                self.page();
                if self.paging(&room)
                    && let Some(s) = self.seeking_for(&room, &event)
                {
                    s.pages += 1;
                    s.above |= next == Next::Above;
                    if passed {
                        s.past += 1;
                    }
                }
                Task::none()
            }
        }
    }

    /// The message is loaded at `index`: move the shown window to it, with
    /// posts below, and scroll it into view.
    fn show_jump(&mut self, index: usize) -> Task<Msg> {
        let Some(j) = &mut self.jumping else {
            return Task::none();
        };
        if !matches!(j.stage, Stage::Shown(_)) {
            j.stage = Stage::Shown(Instant::now());
        }
        let event = j.event.clone();
        let Some(r) = self.live.list.get(&self.selected) else {
            return Task::none();
        };
        // A message in the shown window stays where it is (the timeline
        // says whether it scrolled away); otherwise the window moves to it.
        if !self.timeline_range(r).contains(&index) {
            let len = r.posts().len();
            let end = (index + BELOW).min(len);
            self.timeline_end = if end >= len { None } else { r.key_at(end) };
            self.scrolled_away = true;
        }
        // The room may have just opened: this scroll replaces the one to
        // its newest messages.
        self.snap_to_newest = false;
        self.timeline_restoring = true;
        crate::search::bookmark::reveal(self.timeline_id(), &event)
            .chain(Task::done(Msg::TimelineRestored))
    }

    /// Restore the jump destination when reopening from the tray without
    /// starting a new visual cue.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn reveal_jump(&mut self) -> Option<Task<Msg>> {
        let event = self.jumped_to()?;
        let index = self.live.list.get(&self.selected)?.position(event)?;
        Some(self.show_jump(index))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{
        Command, Event, Failure, Message, RoomList, RoomSummary, TimelineSnapshot,
    };

    fn app() -> (App, async_channel::Receiver<Command>) {
        let (gomuks, _) = async_channel::bounded(1);
        let (tx, rx) = async_channel::bounded(64);
        let mut app = App::new(gomuks);
        app.sdk = Some(tx);
        app.logged_in = true;
        app.verified = true;
        app.connected = true;
        app.matrix_id = "@me:h".into();
        let room = |id: &str, name: &str| RoomSummary {
            id: id.into(),
            name: name.into(),
            ..Default::default()
        };
        app.engine_event(Event::Rooms(RoomList {
            invites: Vec::new(),
            rooms: vec![room("!a:h", "alpha"), room("!b:h", "bravo")],
            children: Default::default(),
        }));
        (app, rx)
    }

    fn message(row: i64) -> Message {
        Message {
            row,
            event_id: Some(format!("${row}")),
            sender: "@mira:h".into(),
            sender_name: None,
            sender_avatar: None,
            time: row,
            body: format!("message {row}"),
            formatted: None,
            kind: crate::engine::Kind::Text,
            encrypted: false,
            delivery: crate::engine::Delivery::Sent,
            edited: false,
            reply_to: None,
            thread_replies: None,
            reactions: Vec::new(),
            text: true,
            editable: false,
            mentions: None,
            edit_id: None,
            edit_time: None,
            receipts: Vec::new(),
            media: None,
            from: None,
            poll: None,
            emote: false,
        }
    }

    fn snapshot(room: &str, rows: std::ops::RangeInclusive<i64>, start: bool) -> Event {
        Event::Timeline(TimelineSnapshot {
            room: room.into(),
            messages: rows.map(message).collect(),
            start_reached: start,
            latest_event: None,
            seams: Vec::new(),
        })
    }

    fn room(rows: std::ops::RangeInclusive<i64>, start: bool) -> Room {
        let mut r = Room::default();
        r.apply_engine(rows.map(message).collect(), start);
        r
    }

    /// Answer the open room's history request, as the engine would.
    fn page_done(app: &mut App) -> bool {
        let Some(id) = app
            .pending
            .iter()
            .find(|(_, r)| matches!(r, Request::Page(room) if *room == app.selected))
            .map(|(id, _)| *id)
        else {
            return false;
        };
        app.engine_event(Event::Done { id, result: Ok(()) });
        true
    }

    fn sent(rx: &async_channel::Receiver<Command>) -> Vec<Command> {
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    fn pages(commands: &[Command]) -> usize {
        commands
            .iter()
            .filter(|c| matches!(c, Command::Paginate { .. }))
            .count()
    }

    fn stage(app: &App) -> Option<&Stage> {
        app.jumping.as_ref().map(|j| &j.stage)
    }

    /// `room` open with posts `rows` loaded, and no request in flight.
    fn opened(
        rows: std::ops::RangeInclusive<i64>,
        start: bool,
    ) -> (App, async_channel::Receiver<Command>) {
        let (mut app, rx) = app();
        let _ = app.update(Msg::Open("!b:h".into()));
        assert!(page_done(&mut app));
        app.engine_event(snapshot("!b:h", rows, start));
        let _ = sent(&rx);
        (app, rx)
    }

    #[test]
    fn the_next_step_of_a_search() {
        let r = room(200..=300, false);
        let s = Seeking::default();
        assert_eq!(s.next(&r, "$250", Pager::Busy), Next::Show(50));
        assert_eq!(s.next(&r, "$20", Pager::Busy), Next::Wait);
        assert_eq!(s.next(&r, "$20", Pager::Off), Next::Wait);
        assert_eq!(s.next(&r, "$20", Pager::Ready), Next::Page);
        // Among the oldest loaded: a page above it first, unless one was
        // asked for already, or the room starts there, or nothing loads.
        assert_eq!(s.next(&r, "$205", Pager::Ready), Next::Above);
        assert_eq!(s.next(&r, "$205", Pager::Busy), Next::Wait);
        assert_eq!(s.next(&r, "$205", Pager::Off), Next::Show(5));
        let above = Seeking {
            above: true,
            ..Seeking::default()
        };
        assert_eq!(above.next(&r, "$205", Pager::Ready), Next::Show(5));
        assert_eq!(
            s.next(&room(200..=300, true), "$205", Pager::Ready),
            Next::Show(5)
        );
        // Its time known, pages past it count toward giving up.
        let known = Seeking {
            time: Some(20),
            ..Seeking::default()
        };
        assert!(!known.passed(&r));
        assert!(known.passed(&room(10..=300, false)));
        let past = Seeking {
            past: PAST,
            ..known.clone()
        };
        assert_eq!(past.next(&r, "$20", Pager::Ready), Next::Missing(TOO_FAR));
        // Its time unknown: give up after a while, unless the engine is
        // still looking it up.
        let blind = Seeking {
            pages: BLIND,
            ..Seeking::default()
        };
        assert_eq!(blind.next(&r, "$20", Pager::Ready), Next::Missing(TOO_FAR));
        let locating = Seeking {
            locating: true,
            ..blind
        };
        assert_eq!(locating.next(&r, "$20", Pager::Ready), Next::Page);
        assert_eq!(
            known.next(&room(200..=300, false), "$20", Pager::Ready),
            Next::Page
        );
        // The start: look again once, then it's not there.
        let start = room(100..=300, true);
        assert_eq!(s.next(&start, "$20", Pager::Ready), Next::Settle(201));
        // Not until a moment has passed.
        let just = Seeking {
            ended: Some((201, Instant::now())),
            ..Seeking::default()
        };
        assert_eq!(just.next(&start, "$20", Pager::Ready), Next::Wait);
        let settled = Seeking {
            ended: Some((201, Instant::now() - SETTLE)),
            ..Seeking::default()
        };
        assert_eq!(
            settled.next(&start, "$20", Pager::Ready),
            Next::Missing(MISSING)
        );
        // More came in meanwhile: look again.
        assert_eq!(
            settled.next(&room(90..=300, true), "$20", Pager::Ready),
            Next::Settle(211)
        );
    }

    #[test]
    fn a_loaded_message_is_scrolled_to_without_asking_the_homeserver() {
        let (mut app, rx) = opened(1..=300, false);
        let _ = app.update(Msg::Jump("$50".into()));
        assert!(matches!(stage(&app), Some(Stage::Shown(_))));
        assert_eq!(app.jumped_to(), Some("$50"));
        let commands = sent(&rx);
        assert!(!commands.iter().any(|c| matches!(c, Command::Locate { .. })));
        assert_eq!(pages(&commands), 0);
        // The shown window moved to it, with posts below.
        let r = &app.live.list["!b:h"];
        let range = app.timeline_range(r);
        let index = r.position("$50").unwrap();
        assert!(range.contains(&index) && range.end == index + BELOW);
        assert!(app.scrolled_away && app.timeline_restoring && !app.snap_to_newest);
        // One in the shown window leaves it where it is.
        let _ = app.update(Msg::Latest);
        assert!(app.jumping.is_none() && app.timeline_end.is_none());
        let _ = app.update(Msg::Jump("$250".into()));
        assert_eq!(app.jumped_to(), Some("$250"));
        assert!(app.timeline_end.is_none());
        // Nothing may have scrolled: the timeline says whether it did, and
        // the read marker can follow at the newest message.
        assert!(!app.scrolled_away);
    }

    #[test]
    fn older_pages_load_until_the_message_is_there() {
        let (mut app, rx) = opened(200..=300, false);
        let _ = app.update(Msg::Jump("$20".into()));
        let commands = sent(&rx);
        assert!(
            commands
                .iter()
                .any(|c| matches!(c, Command::Locate { event, .. } if event == "$20"))
        );
        assert_eq!(pages(&commands), 1, "an older page at once");
        assert!(app.seeking());
        app.engine_event(Event::Located {
            room: "!b:h".into(),
            event: "$20".into(),
            time: 20,
            thread: None,
        });
        let Some(Stage::Seeking(s)) = stage(&app) else {
            panic!("still looking")
        };
        assert_eq!((s.time, s.locating, s.pages), (Some(20), false, 1));
        // While a page loads, nothing more is asked for.
        let _ = app.update(Msg::JumpTick);
        assert_eq!(pages(&sent(&rx)), 0);
        // A page that doesn't bring it: another.
        assert!(page_done(&mut app));
        app.engine_event(snapshot("!b:h", 150..=300, false));
        let _ = app.update(Msg::JumpTick);
        assert_eq!(pages(&sent(&rx)), 1);
        // Meanwhile the timeline's own paging and window moves wait.
        let _ = app.update(Msg::TimelineEdge(true));
        assert!(app.timeline_end.is_none());
        // The page with it: shown, the window moved there.
        assert!(page_done(&mut app));
        app.engine_event(snapshot("!b:h", 1..=300, false));
        let _ = app.update(Msg::JumpTick);
        assert_eq!(app.jumped_to(), Some("$20"));
        assert_eq!(pages(&sent(&rx)), 0);
        let r = &app.live.list["!b:h"];
        let index = r.position("$20").unwrap();
        assert!(app.timeline_range(r).contains(&index));
        // Opening another room ends the jump.
        let _ = app.update(Msg::Open("!a:h".into()));
        assert!(app.jumping.is_none());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn restoring_the_window_keeps_the_cue_time_but_a_new_jump_restarts_it() {
        let (mut app, _) = opened(1..=300, false);
        let _ = app.jump("$50".into());
        let before = Instant::now() - std::time::Duration::from_secs(10);
        app.jumping.as_mut().unwrap().stage = Stage::Shown(before);
        let _ = app
            .reveal_jump()
            .expect("remember the destination after fading");
        assert_eq!(app.shown_jump(), Some(("$50", before)));
        let _ = app.jump("$50".into());
        let (event, at) = app.shown_jump().unwrap();
        assert_eq!(event, "$50");
        assert!(at > before);
    }

    #[test]
    fn a_message_among_the_oldest_loaded_waits_for_a_page_above_it() {
        let (mut app, rx) = opened(200..=300, false);
        let _ = app.update(Msg::Jump("$150".into()));
        assert!(page_done(&mut app));
        app.engine_event(snapshot("!b:h", 148..=300, false));
        let _ = app.update(Msg::JumpTick);
        assert!(app.seeking(), "a page above it first");
        assert!(page_done(&mut app));
        app.engine_event(snapshot("!b:h", 100..=300, false));
        let _ = app.update(Msg::JumpTick);
        assert_eq!(app.jumped_to(), Some("$150"));
        assert_eq!(pages(&sent(&rx)), 2);
    }

    #[test]
    fn a_message_the_homeserver_says_isnt_there_stops_the_search() {
        let (mut app, rx) = opened(200..=300, false);
        let _ = app.update(Msg::Jump("$gone".into()));
        let id = *app
            .pending
            .iter()
            .find(|(_, r)| matches!(r, Request::Locate(..)))
            .unwrap()
            .0;
        app.engine_event(Event::Done {
            id,
            result: Err(Failure::Failed),
        });
        assert_eq!(stage(&app), Some(&Stage::Missing(MISSING)));
        let _ = sent(&rx);
        assert!(page_done(&mut app));
        let _ = app.update(Msg::JumpTick);
        assert_eq!(pages(&sent(&rx)), 0, "no more pages");
        // Dismissed, the bar goes.
        let _ = app.update(Msg::CancelJump);
        assert!(app.jumping.is_none());
    }

    #[test]
    fn offline_lookups_leave_the_search_to_the_pages() {
        let (mut app, _rx) = opened(200..=300, false);
        let _ = app.update(Msg::Jump("$20".into()));
        let id = *app
            .pending
            .iter()
            .find(|(_, r)| matches!(r, Request::Locate(..)))
            .unwrap()
            .0;
        app.engine_event(Event::Done {
            id,
            result: Err(Failure::Unreachable),
        });
        let Some(Stage::Seeking(s)) = stage(&app) else {
            panic!("still looking")
        };
        assert!(!s.locating && s.time.is_none());
    }

    #[test]
    fn locating_a_thread_reply_opens_its_panel_and_ignores_stale_lookups() {
        let (mut app, rx) = opened(1..=4, true);
        let _ = app.update(Msg::Jump("$reply".into()));
        app.jump_located("!b:h", "$old", 2, Some("$other".into()));
        assert!(app.discussions.panel.is_none());
        app.jump_located("!b:h", "$reply", 2, Some("$1".into()));
        assert!(app.jumping.is_none());
        assert_eq!(
            app.discussions.panel,
            Some(crate::view::discussions::Panel::Replies("$1".into()))
        );
        assert!(sent(&rx).iter().any(|cmd| matches!(cmd, Command::Discussion { action: crate::engine::threads::Request::Replies { root, .. }, .. } if root == "$1")));
    }

    #[test]
    fn reaching_the_start_without_it_says_so() {
        let (mut app, rx) = opened(200..=300, false);
        let _ = app.update(Msg::Jump("$20".into()));
        app.jump_located("!b:h", "$20", 20, None);
        assert!(page_done(&mut app));
        // The start seems reached, but the page's older posts aren't in yet.
        app.engine_event(snapshot("!b:h", 100..=300, true));
        let _ = app.update(Msg::JumpTick);
        assert!(app.seeking());
        // Another update at once doesn't count as the moment passing.
        let _ = app.update(Msg::JumpTick);
        assert!(app.seeking());
        std::thread::sleep(SETTLE);
        let _ = app.update(Msg::JumpTick);
        assert_eq!(stage(&app), Some(&Stage::Missing(MISSING)));
        assert_eq!(pages(&sent(&rx)), 1);
    }

    #[test]
    fn pages_well_past_its_time_give_up() {
        let (mut app, rx) = opened(900..=1000, false);
        // An event the timeline doesn't show, sent at 950.
        let _ = app.update(Msg::Jump("$hidden".into()));
        app.engine_event(Event::Located {
            room: "!b:h".into(),
            event: "$hidden".into(),
            time: 950,
            thread: None,
        });
        let mut oldest = 900;
        for _ in 0..10 {
            if !page_done(&mut app) {
                break;
            }
            oldest -= 50;
            app.engine_event(snapshot("!b:h", oldest..=1000, false));
            let _ = app.update(Msg::JumpTick);
        }
        assert_eq!(stage(&app), Some(&Stage::Missing(TOO_FAR)));
        // The first page plus PAST more once past its time.
        assert_eq!(pages(&sent(&rx)), 1 + PAST as usize);
    }

    #[test]
    fn cancel_stops_the_search_and_keeps_what_loaded() {
        let (mut app, rx) = opened(200..=300, false);
        let _ = app.update(Msg::Jump("$20".into()));
        let _ = app.update(Msg::CancelJump);
        assert!(app.jumping.is_none());
        assert!(page_done(&mut app));
        app.engine_event(snapshot("!b:h", 150..=300, false));
        let _ = sent(&rx);
        let _ = app.update(Msg::JumpTick);
        assert_eq!(pages(&sent(&rx)), 0);
        assert_eq!(app.live.list["!b:h"].posts().len(), 151);
        // A revealed destination isn't cancelled, only replaced or left.
        let _ = app.update(Msg::Jump("$250".into()));
        let _ = app.update(Msg::CancelJump);
        assert_eq!(app.jumped_to(), Some("$250"));
        let _ = app.update(Msg::Escape);
        assert_eq!(app.jumped_to(), Some("$250"));
        // Escape stops a search as Cancel does.
        let _ = app.update(Msg::Jump("$20".into()));
        assert!(app.seeking());
        let _ = app.update(Msg::Escape);
        assert!(app.jumping.is_none());
    }

    #[test]
    fn a_jump_wins_over_going_back_to_the_rooms_place() {
        let (mut app, _rx) = app();
        app.places.rooms.insert(
            "!b:h".into(),
            crate::places::Place {
                event: "$280".into(),
                dy: 0.,
            },
        );
        let _ = app.update(Msg::Open("!b:h".into()));
        assert!(app.returning.is_some());
        app.start_jump("$290".into());
        assert!(app.returning.is_none());
    }
}
