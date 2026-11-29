//! Background indexing for search in encrypted rooms (ROADMAP N7).
//!
//! The homeserver can't read encrypted rooms, so search covers what this
//! device's event cache holds (search.rs). This task pages their history
//! back into it slowly, so a search reaches old messages nobody loaded:
//!
//! - Order: the rooms of the latest search first, then the most recently
//!   active. A room open in the App is left to its timeline.
//! - Pace: a burst of a few pages with a pause after each, then a rest. A
//!   page that took long (on the desktop the SDK waits out a 429's
//!   Retry-After inside the request before it asks again; a busy homeserver
//!   answers slowly) or failed makes the pauses longer; fast pages shorten
//!   them again. In the browser the SDK asks once, so the 429 itself comes
//!   back: the indexer waits twice its Retry-After and asks for the same
//!   page again. Nothing is fetched while the user scrolls a timeline or a
//!   call runs.
//! - Resuming: where each room stands comes from the event cache store,
//!   which persists: its chunks of events and the gaps between them, each
//!   with the homeserver's token to fill it. After a restart a room goes on
//!   from its newest gap; the stored chunks newer than it are read from
//!   disk on the way, without requests.
//! - It stops at the start of a room's history, or at the age limit.
//! - Off means no requests at all. The App sends the setting
//!   (search/index.rs) once it hears from this; nothing runs before.
//! - Memory: while a room runs, its cache holds what the run loaded; after
//!   it the SDK lets go of all but the newest chunk (nothing else listens),
//!   and the rest stays on disk, where search reads it.
use super::{Event, rt, timeline::Timelines};
use async_channel::{Receiver, Sender, TryRecvError};
use matrix_sdk::{
    Client,
    config::RequestConfig,
    cross_process_lock::MappedCrossProcessLockState,
    deserialized_responses::TimelineEvent,
    event_cache::EventCacheError,
    linked_chunk::{ChunkContent, ChunkIdentifier, ChunkMetadata, LinkedChunkId},
    ruma::{
        MilliSecondsSinceUnixEpoch, OwnedRoomId, RoomId,
        api::{
            client::membership::joined_rooms,
            error::{ErrorKind, RetryAfter},
        },
    },
};
use rt::Instant;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

/// Events asked for per page.
const PAGE: u16 = 100;
/// The pause after a page, before the back-off multiplies it.
const PAUSE: Duration = Duration::from_millis(1500);
/// Pages per burst, before a rest.
const BURST: u32 = 4;
/// The rest after a burst and between rooms.
const REST: Duration = Duration::from_secs(10);
/// Pages one room gets before the next room's turn.
const RUN: u32 = 100;
/// A page that takes this long counts as the homeserver pushing back.
const SLOW: Duration = Duration::from_secs(3);
/// The back-off's largest multiple of the pauses.
const MOST: u32 = 64;
/// How long after the last scroll the timeline counts as still.
const QUIET: Duration = Duration::from_secs(8);
/// A short wait between chunks read back from disk.
const STEP: Duration = Duration::from_millis(2);
/// Everything indexed: look again after this long.
const IDLE: Duration = Duration::from_secs(600);
/// Rooms left for later (failing, or open): look again after this long.
const RECHECK: Duration = Duration::from_secs(30);
/// No setting yet: ask the App again after this long.
const ASK: Duration = Duration::from_secs(5);
/// A room whose pages fail sits out this long, doubling each time.
const COOL: Duration = Duration::from_secs(300);
const DAY: i64 = 24 * 60 * 60 * 1000;

/// What the App decides (search/index.rs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub on: bool,
    /// Index back this many days at most; `None`: to the start.
    pub days: Option<u32>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            on: true,
            days: None,
        }
    }
}

/// What the App tells the indexer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Control {
    Settings(Settings),
    /// The user scrolled a timeline just now.
    Scrolled,
    /// A call started (true) or ended.
    Call(bool),
    /// The rooms a search covered, to index first.
    Focus(Vec<String>),
}

/// What the indexer is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    /// Off, or no setting yet.
    #[default]
    Off,
    /// Paging a room's history back.
    Indexing,
    /// Waiting for the user to stop scrolling.
    Scrolling,
    /// Waiting for the call to end.
    Call,
    /// Waiting longer: the homeserver was slow or refused.
    Slowed,
    /// Every encrypted room is indexed as far as it goes.
    Done,
}

/// How much of a room's history is on this device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coverage {
    /// The oldest event stored with no gap between it and the newest.
    pub back_to: Option<i64>,
    /// No gap at all: the room's whole history is stored.
    pub complete: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Indexed {
    pub room: String,
    pub coverage: Coverage,
}

/// The indexer's news for the App: what it does now, and the rooms whose
/// coverage changed since its last report.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub status: Status,
    pub rooms: Vec<Indexed>,
}

/// A room the indexer could page back.
#[derive(Clone, Debug, PartialEq)]
struct Candidate {
    id: OwnedRoomId,
    /// The SDK's recency stamp: higher is more recently active.
    recency: u64,
}

/// The order rooms are indexed in: the latest search's rooms first, then
/// the most recently active.
fn order(mut rooms: Vec<Candidate>, focus: &[OwnedRoomId]) -> Vec<OwnedRoomId> {
    rooms.sort_by_key(|c| (!focus.contains(&c.id), std::cmp::Reverse(c.recency)));
    rooms.into_iter().map(|c| c.id).collect()
}

/// Nothing more to do in a room: its history is all here, or reaches past
/// the age limit (`cutoff`, a time in milliseconds).
fn finished(coverage: &Coverage, cutoff: Option<i64>) -> bool {
    coverage.complete
        || coverage
            .back_to
            .zip(cutoff)
            .is_some_and(|(back, cut)| back <= cut)
}

/// How a page went.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Page {
    Fast,
    /// It took long: the SDK waited out a 429 before asking again, or the
    /// homeserver is busy.
    Slow,
    /// A 429 that came back, with the homeserver's wait: the SDK gave up
    /// waiting it out, or (in the browser) never does.
    Limited(Option<Duration>),
    Failed,
}

impl Page {
    fn took(took: Duration) -> Self {
        if took >= SLOW { Page::Slow } else { Page::Fast }
    }
    fn failed(e: &EventCacheError) -> Self {
        match e {
            EventCacheError::PaginationError(e) => Self::refused(e.client_api_error_kind()),
            _ => Page::Failed,
        }
    }
    fn refused(kind: Option<&ErrorKind>) -> Self {
        match kind {
            Some(ErrorKind::LimitExceeded(data)) => Page::Limited(match data.retry_after {
                Some(RetryAfter::Delay(wait)) => Some(wait),
                _ => None,
            }),
            _ => Page::Failed,
        }
    }
    /// After a page that went wrong: whether to ask for it again once the
    /// pause is over (the homeserver asked to wait) rather than let the room
    /// sit out.
    fn again(self) -> bool {
        matches!(self, Page::Limited(_))
    }
}

/// The back-off: a multiple of the pauses, doubled by a slow or refused
/// page (four times by a failure) up to [`MOST`], halved by a fast one.
#[derive(Debug)]
struct Pace {
    factor: u32,
}

impl Default for Pace {
    fn default() -> Self {
        Self { factor: 1 }
    }
}

impl Pace {
    /// The pause after a page.
    fn after(&mut self, page: Page) -> Duration {
        self.factor = match page {
            Page::Fast => (self.factor / 2).max(1),
            Page::Slow | Page::Limited(_) => self.factor * 2,
            Page::Failed => self.factor * 4,
        }
        .min(MOST);
        let pause = PAUSE * self.factor;
        match page {
            // Twice the homeserver's wait: others share its limit.
            Page::Limited(Some(wait)) => pause.max(wait * 2),
            Page::Failed => pause.max(REST),
            _ => pause,
        }
    }
    /// The rest after a burst.
    fn rest(&self) -> Duration {
        REST * self.factor
    }
    fn slowed(&self) -> bool {
        self.factor > 1
    }
}

/// Whether the user is busy: scrolling a timeline, or in a call.
#[derive(Debug, Default)]
struct Quiet {
    scrolled: Option<Instant>,
    call: bool,
}

impl Quiet {
    /// What to wait for, and for how long at most (`None`: until told).
    fn busy(&self, now: Instant) -> Option<(Status, Option<Duration>)> {
        if self.call {
            return Some((Status::Call, None));
        }
        let still = self.scrolled.map(|at| at + QUIET)?;
        (still > now).then(|| (Status::Scrolling, Some(still - now)))
    }
}

/// A room whose pages failed: how often, and until when it sits out.
#[derive(Debug)]
struct Cooling {
    failures: u32,
    until: Instant,
}

fn millis(ts: MilliSecondsSinceUnixEpoch) -> i64 {
    u64::from(ts.0) as i64
}

fn now() -> i64 {
    millis(MilliSecondsSinceUnixEpoch::now())
}

/// How much of `room`'s history the event cache store holds, read from its
/// chunks: the newest gap ends what's stored without a hole. Reading the
/// oldest time of that stored stretch loads its oldest chunk, so only with
/// `back_to`. `None`: the store couldn't be read.
pub async fn coverage(client: &Client, room: &RoomId, back_to: bool) -> Option<Coverage> {
    // The chunk before `after`, or the newest without it. (A macro: the
    // store's types aren't exported.)
    macro_rules! load {
        ($store:expr, $id:expr, $after:expr) => {
            match $after {
                Some(after) => $store
                    .load_previous_chunk($id, after.identifier)
                    .await
                    .ok()
                    .flatten(),
                None => $store.load_last_chunk($id).await.ok().and_then(|(c, _)| c),
            }
        };
    }
    let guard = match client.event_cache_store().lock().await.ok()? {
        MappedCrossProcessLockState::Clean(guard) | MappedCrossProcessLockState::Dirty(guard) => {
            guard
        }
    };
    let id = LinkedChunkId::Room(room);
    let chunks = guard.load_all_chunks_metadata(id).await.ok()?;
    let by_id: HashMap<ChunkIdentifier, &ChunkMetadata> =
        chunks.iter().map(|c| (c.identifier, c)).collect();
    // From the newest chunk back: the oldest with events before a gap, and
    // the chunk after it (none: it's the newest), to load it by.
    let mut at = chunks.iter().find(|c| c.next.is_none());
    let mut newer: Option<&ChunkMetadata> = None;
    let mut oldest: Option<(&ChunkMetadata, Option<&ChunkMetadata>)> = None;
    let mut gap = false;
    let mut steps = 0;
    while let Some(chunk) = at {
        steps += 1;
        if steps > chunks.len() {
            break;
        }
        // No items: a gap by convention, or a chunk whose events went away.
        if chunk.num_items == 0
            && let Some(raw) = load!(guard, id, newer)
            && matches!(raw.content, ChunkContent::Gap(_))
        {
            gap = true;
            break;
        }
        if chunk.num_items > 0 {
            oldest = Some((chunk, newer));
        }
        newer = Some(chunk);
        at = chunk.previous.and_then(|p| by_id.get(&p).copied());
    }
    let mut coverage = Coverage {
        back_to: None,
        complete: !gap && oldest.is_some(),
    };
    if back_to
        && let Some((_, after)) = oldest
        && let Some(raw) = load!(guard, id, after)
        && let ChunkContent::Items(events) = raw.content
    {
        coverage.back_to = events
            .iter()
            .filter_map(TimelineEvent::timestamp)
            .map(millis)
            .min();
    }
    Some(coverage)
}

/// The rooms the homeserver says this account is in: the store can keep a
/// room left elsewhere as joined (rooms.rs). `None`: it didn't answer.
async fn joined(client: &Client) -> Option<HashSet<OwnedRoomId>> {
    let response = client
        .send(joined_rooms::v3::Request::new())
        .with_request_config(RequestConfig::short_retry())
        .await
        .ok()?;
    Some(response.joined_rooms.into_iter().collect())
}

enum Wake {
    Elapsed,
    Told,
    Closed,
}

enum Sweep {
    /// Something changed (off, a call, a new search): start over.
    Again,
    Closed,
    /// The homeserver didn't answer.
    Offline,
    /// Nothing to do now; `all`: every room is indexed as far as it goes.
    Idle {
        all: bool,
    },
}

enum End {
    /// The room's history is in, as far as it goes.
    Finished,
    /// Its turn is over, or it got stuck: the next room.
    Next,
    /// Off, a call, or a search elsewhere: start over.
    Stopped,
    Closed,
}

struct Indexer {
    client: Client,
    timelines: Arc<Timelines>,
    events: Sender<Event>,
    controls: Receiver<Control>,
    settings: Option<Settings>,
    quiet: Quiet,
    focus: Vec<OwnedRoomId>,
    pace: Pace,
    cooling: HashMap<OwnedRoomId, Cooling>,
    /// Rooms the store has as joined that the homeserver says we left.
    left: HashSet<OwnedRoomId>,
    /// Rooms whose keys were asked of key backup this session.
    keys: HashSet<OwnedRoomId>,
    /// What the App was told.
    status: Option<Status>,
    told: HashMap<OwnedRoomId, Coverage>,
    news: Vec<Indexed>,
}

/// Run for the session: index encrypted rooms while the App's setting says
/// so (see the module docs).
pub async fn run(
    client: Client,
    timelines: Arc<Timelines>,
    events: Sender<Event>,
    controls: Receiver<Control>,
) {
    Indexer {
        client,
        timelines,
        events,
        controls,
        settings: None,
        quiet: Quiet::default(),
        focus: Vec::new(),
        pace: Pace::default(),
        cooling: HashMap::new(),
        left: HashSet::new(),
        keys: HashSet::new(),
        status: None,
        told: HashMap::new(),
        news: Vec::new(),
    }
    .go()
    .await;
}

impl Indexer {
    fn on(&self) -> bool {
        self.settings.is_some_and(|s| s.on)
    }

    /// The age limit as a time, in milliseconds.
    fn cutoff(&self) -> Option<i64> {
        let days = self.settings?.days?;
        Some(now() - i64::from(days) * DAY)
    }

    fn apply(&mut self, control: Control) {
        match control {
            Control::Settings(settings) => self.settings = Some(settings),
            Control::Scrolled => self.quiet.scrolled = Some(Instant::now()),
            Control::Call(on) => self.quiet.call = on,
            Control::Focus(rooms) => {
                self.focus = rooms.iter().filter_map(|r| RoomId::parse(r).ok()).collect();
            }
        }
    }

    /// Take what the App said meanwhile. False: the engine is gone.
    fn drain(&mut self) -> bool {
        loop {
            match self.controls.try_recv() {
                Ok(control) => self.apply(control),
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Closed) => return false,
            }
        }
    }

    /// Wait `limit` (`None`: until told), or until the App says something.
    async fn wait(&mut self, limit: Option<Duration>) -> Wake {
        let told = match limit {
            Some(limit) => match rt::timeout(limit, self.controls.recv()).await {
                Ok(told) => told,
                Err(_) => return Wake::Elapsed,
            },
            None => self.controls.recv().await,
        };
        match told {
            Ok(control) => {
                self.apply(control);
                Wake::Told
            }
            Err(_) => Wake::Closed,
        }
    }

    /// Wait out `pause`, minding the App meanwhile. False: stop (off, or the
    /// engine is gone).
    async fn pause(&mut self, pause: Duration) -> bool {
        let until = Instant::now() + pause;
        loop {
            let now = Instant::now();
            if now >= until {
                return self.on();
            }
            if matches!(self.wait(Some(until - now)).await, Wake::Closed) || !self.on() {
                return false;
            }
        }
    }

    /// Tell the App what changed: the status, and coverage noted since.
    async fn report(&mut self, status: Status) {
        if self.status == Some(status) && self.news.is_empty() {
            return;
        }
        self.status = Some(status);
        let rooms = std::mem::take(&mut self.news);
        let _ = self
            .events
            .send(Event::SearchIndex(Report { status, rooms }))
            .await;
    }

    fn note(&mut self, room: &RoomId, coverage: Coverage) {
        if self.told.get(room) != Some(&coverage) {
            self.told.insert(room.to_owned(), coverage);
            self.news.push(Indexed {
                room: room.to_string(),
                coverage,
            });
        }
    }

    /// The working status: slowed while the back-off holds.
    fn working(&self) -> Status {
        if self.pace.slowed() {
            Status::Slowed
        } else {
            Status::Indexing
        }
    }

    async fn go(&mut self) {
        loop {
            if !self.drain() {
                return;
            }
            if self.settings.is_none() {
                // Ask for the setting: the App sends it once it hears from
                // this, so say so again until it does.
                self.status = None;
                self.report(Status::Off).await;
                if matches!(self.wait(Some(ASK)).await, Wake::Closed) {
                    return;
                }
                continue;
            }
            if !self.on() {
                self.report(Status::Off).await;
                if matches!(self.wait(None).await, Wake::Closed) {
                    return;
                }
                continue;
            }
            if let Some((status, left)) = self.quiet.busy(Instant::now()) {
                self.report(status).await;
                if matches!(self.wait(left).await, Wake::Closed) {
                    return;
                }
                continue;
            }
            let wait = match self.sweep().await {
                Sweep::Again => continue,
                Sweep::Closed => return,
                Sweep::Offline => {
                    self.report(Status::Slowed).await;
                    RECHECK
                }
                Sweep::Idle { all } => {
                    self.report(if all { Status::Done } else { Status::Slowed })
                        .await;
                    if all {
                        // A room left elsewhere may be joined again by then.
                        self.left.clear();
                        IDLE
                    } else {
                        RECHECK
                    }
                }
            };
            if !self.idle(wait).await {
                return;
            }
        }
    }

    /// Wait `limit` with nothing to do: a new setting, a search over other
    /// rooms or a call (to say so) ends it early, not every scroll or a
    /// search over the same rooms. False: the engine is gone.
    async fn idle(&mut self, limit: Duration) -> bool {
        let until = Instant::now() + limit;
        let (settings, focus) = (self.settings, self.focus.clone());
        loop {
            let now = Instant::now();
            if now >= until || self.settings != settings || self.focus != focus || self.quiet.call {
                return true;
            }
            if matches!(self.wait(Some(until - now)).await, Wake::Closed) {
                return false;
            }
        }
    }

    /// The encrypted rooms that may have history to load: joined, not a
    /// space, not open in the App, not sitting out.
    async fn candidates(&self) -> Vec<Candidate> {
        let shown = self.timelines.shown().await;
        let now = Instant::now();
        self.client
            .joined_rooms()
            .into_iter()
            .filter(|room| {
                !room.is_space()
                    && room.encryption_state().is_encrypted()
                    && !shown.contains(room.room_id())
                    && !self.left.contains(room.room_id())
                    && self
                        .cooling
                        .get(room.room_id())
                        .is_none_or(|c| c.until <= now)
            })
            .map(|room| Candidate {
                id: room.room_id().to_owned(),
                recency: room.recency_stamp().map_or(0, u64::from),
            })
            .collect()
    }

    /// One pass over the rooms with history left to load, in order.
    async fn sweep(&mut self) -> Sweep {
        let cutoff = self.cutoff();
        let mut todo = Vec::new();
        for candidate in self.candidates().await {
            // Only an age limit needs how far back a room goes to decide.
            let Some(coverage) = coverage(&self.client, &candidate.id, cutoff.is_some()).await
            else {
                continue;
            };
            if finished(&coverage, cutoff) {
                self.note(&candidate.id, coverage);
            } else {
                todo.push(candidate);
            }
        }
        if todo.is_empty() {
            return Sweep::Idle {
                all: self.cooling.values().all(|c| c.until <= Instant::now()),
            };
        }
        let Some(joined) = joined(&self.client).await else {
            return Sweep::Offline;
        };
        let (todo, left): (Vec<_>, Vec<_>) = todo.into_iter().partition(|c| joined.contains(&c.id));
        self.left.extend(left.into_iter().map(|c| c.id));
        let focus = self.focus.clone();
        let mut worked = false;
        for room in order(todo, &focus) {
            if !self.drain() {
                return Sweep::Closed;
            }
            if !self.on() || self.quiet.busy(Instant::now()).is_some() || self.focus != focus {
                return Sweep::Again;
            }
            let Some(coverage) = coverage(&self.client, &room, true).await else {
                continue;
            };
            self.note(&room, coverage);
            if finished(&coverage, self.cutoff()) {
                continue;
            }
            if worked {
                self.report(self.working()).await;
                if !self.pause(self.pace.rest()).await {
                    return Sweep::Again;
                }
            }
            worked = true;
            match self.index(&room, coverage).await {
                End::Finished | End::Next => {}
                End::Stopped => return Sweep::Again,
                End::Closed => return Sweep::Closed,
            }
        }
        if worked {
            Sweep::Again
        } else {
            Sweep::Idle { all: false }
        }
    }

    /// Note how far `room` goes now, and tell the App.
    async fn progress(&mut self, room: &RoomId) {
        if let Some(coverage) = coverage(&self.client, room, true).await {
            self.note(room, coverage);
        }
        self.report(self.working()).await;
    }

    fn cool(&mut self, room: &RoomId) {
        let failures = self.cooling.get(room).map_or(0, |c| c.failures) + 1;
        let wait = (COOL * 2u32.pow(failures.min(4) - 1)).min(Duration::from_secs(3600));
        self.cooling.insert(
            room.to_owned(),
            Cooling {
                failures,
                until: Instant::now() + wait,
            },
        );
    }

    /// Messages that wait for their keys: ask key backup for all of the
    /// room's at once, as timeline.rs does, instead of one per message.
    fn fetch_keys(&mut self, room: &RoomId, events: &[TimelineEvent]) {
        if !events.iter().any(|e| e.kind.is_utd()) || !self.keys.insert(room.to_owned()) {
            return;
        }
        let (client, room) = (self.client.clone(), room.to_owned());
        rt::spawn(async move {
            let backups = client.encryption().backups();
            if backups.are_enabled().await {
                let _ = backups.download_room_keys_for_room(&room).await;
            }
        });
    }

    /// Page `room` back until its history is in, its turn is over, or
    /// something stops it.
    async fn index(&mut self, room: &RoomId, coverage: Coverage) -> End {
        let Some(caches) = self.client.event_cache() else {
            return End::Next;
        };
        let Ok((cache, _handles)) = caches.room(room).await else {
            return End::Next;
        };
        // Listen while this runs, so the SDK lets go of what it loaded once
        // it stops (no other listener: the room isn't open).
        let Ok((_, _listening)) = cache.subscribe().await else {
            return End::Next;
        };
        let pagination = cache.pagination();
        let focus = self.focus.clone();
        let (mut pages, mut burst, mut empty) = (0, 0, 0);
        self.report(self.working()).await;
        loop {
            if !self.drain() {
                return End::Closed;
            }
            if !self.on() || (self.focus != focus && !self.focus.iter().any(|f| f == room)) {
                return End::Stopped;
            }
            match self.quiet.busy(Instant::now()) {
                // A call can be long: let go of the room meanwhile.
                Some((Status::Call, _)) => return End::Stopped,
                Some((status, left)) => {
                    self.report(status).await;
                    if !self.pause(left.unwrap_or(QUIET)).await {
                        return End::Stopped;
                    }
                    continue;
                }
                None => {}
            }
            if self.timelines.shown().await.contains(room) {
                return End::Next;
            }
            let started = Instant::now();
            let result = pagination.run_backwards_once(PAGE).await;
            let took = started.elapsed();
            let outcome = match result {
                Ok(outcome) => outcome,
                Err(e) => {
                    let page = Page::failed(&e);
                    let pause = self.pace.after(page);
                    if page.again() {
                        // A 429 (in the browser the SDK asks only once, so
                        // it comes back here): wait twice what the homeserver
                        // asked and try the same page again.
                        self.report(Status::Slowed).await;
                        if !self.pause(pause).await {
                            return End::Stopped;
                        }
                        continue;
                    }
                    self.cool(room);
                    self.report(Status::Slowed).await;
                    return if self.pause(pause).await {
                        End::Next
                    } else {
                        End::Stopped
                    };
                }
            };
            self.cooling.remove(room);
            self.fetch_keys(room, &outcome.events);
            if outcome.reached_start {
                self.progress(room).await;
                return End::Finished;
            }
            empty = if outcome.events.is_empty() {
                empty + 1
            } else {
                0
            };
            if empty >= 3 {
                // Stuck (a gap with nothing behind it yet): try later.
                self.cool(room);
                self.progress(room).await;
                return End::Next;
            }
            let oldest = outcome
                .events
                .iter()
                .filter_map(TimelineEvent::timestamp)
                .map(millis)
                .min();
            // Newer than where the stored stretch ended: read back from disk.
            if oldest
                .zip(coverage.back_to)
                .is_some_and(|(oldest, back)| oldest >= back)
            {
                rt::sleep(STEP).await;
                continue;
            }
            pages += 1;
            burst += 1;
            if oldest
                .zip(self.cutoff())
                .is_some_and(|(oldest, cut)| oldest <= cut)
            {
                self.progress(room).await;
                return End::Finished;
            }
            if pages >= RUN {
                self.progress(room).await;
                return End::Next;
            }
            let mut pause = self.pace.after(Page::took(took));
            if burst >= BURST {
                burst = 0;
                pause = pause.max(self.pace.rest());
                self.progress(room).await;
            } else {
                self.report(self.working()).await;
            }
            if !self.pause(pause).await {
                return End::Stopped;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(name: &str, recency: u64) -> Candidate {
        Candidate {
            id: RoomId::parse(format!("!{name}:h")).unwrap(),
            recency,
        }
    }

    fn names(ids: Vec<OwnedRoomId>) -> Vec<String> {
        ids.iter()
            .map(|id| id.as_str()[1..].split(':').next().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn the_searched_rooms_go_first_then_the_most_recently_active() {
        let rooms = vec![
            room("quiet", 1),
            room("busy", 90),
            room("vault", 5),
            room("attic", 40),
            room("unstamped", 0),
        ];
        assert_eq!(
            names(order(rooms.clone(), &[])),
            ["busy", "attic", "vault", "quiet", "unstamped"]
        );
        let focus = [rooms[2].id.clone(), rooms[0].id.clone()];
        assert_eq!(
            names(order(rooms, &focus)),
            ["vault", "quiet", "busy", "attic", "unstamped"]
        );
    }

    #[test]
    fn a_room_is_finished_at_its_start_or_past_the_age_limit() {
        let partial = Coverage {
            back_to: Some(1_000),
            complete: false,
        };
        assert!(!finished(&partial, None));
        assert!(!finished(&partial, Some(999)));
        assert!(finished(&partial, Some(1_000)));
        let whole = Coverage {
            back_to: None,
            complete: true,
        };
        assert!(finished(&whole, None));
        assert!(!finished(&Coverage::default(), Some(5)));
    }

    #[test]
    fn slow_or_refused_pages_back_off_and_fast_ones_recover() {
        let mut pace = Pace::default();
        assert_eq!(pace.after(Page::took(Duration::from_millis(200))), PAUSE);
        assert!(!pace.slowed());
        // The SDK waited out a 429 inside the request: the page took long.
        assert_eq!(pace.after(Page::took(Duration::from_secs(4))), PAUSE * 2);
        assert_eq!(pace.after(Page::Slow), PAUSE * 4);
        assert!(pace.slowed());
        assert_eq!(pace.rest(), REST * 4);
        // A 429 that surfaced waits at least twice what the homeserver asked.
        assert_eq!(
            pace.after(Page::Limited(Some(Duration::from_secs(60)))),
            Duration::from_secs(120)
        );
        assert_eq!(pace.factor, 8);
        // Failures back off faster, and never below a rest.
        assert_eq!(pace.after(Page::Failed), PAUSE * 32);
        for _ in 0..5 {
            pace.after(Page::Failed);
        }
        assert_eq!(pace.factor, MOST);
        assert_eq!(pace.after(Page::Slow), PAUSE * MOST);
        // Fast pages halve it back down.
        let mut pauses = Vec::new();
        while pace.slowed() {
            pauses.push(pace.after(Page::Fast));
        }
        assert_eq!(pauses.len(), 6);
        assert_eq!(pauses.last(), Some(&PAUSE));
        assert_eq!(pace.after(Page::Failed).max(REST), REST);
    }

    #[test]
    fn scrolling_pauses_for_a_moment_and_a_call_until_it_ends() {
        let start = Instant::now();
        let mut quiet = Quiet::default();
        assert_eq!(quiet.busy(start), None);
        quiet.scrolled = Some(start);
        assert_eq!(
            quiet.busy(start + Duration::from_secs(3)),
            Some((Status::Scrolling, Some(QUIET - Duration::from_secs(3))))
        );
        assert_eq!(quiet.busy(start + QUIET), None);
        quiet.call = true;
        assert_eq!(quiet.busy(start + QUIET), Some((Status::Call, None)));
        quiet.call = false;
        assert_eq!(quiet.busy(start + QUIET * 2), None);
    }

    #[test]
    fn a_429_that_surfaced_is_read_as_limited() {
        use matrix_sdk::ruma::api::error::LimitExceededErrorData;
        let mut data = LimitExceededErrorData::new();
        data.retry_after = Some(RetryAfter::Delay(Duration::from_secs(7)));
        assert_eq!(
            Page::refused(Some(&ErrorKind::LimitExceeded(data))),
            Page::Limited(Some(Duration::from_secs(7)))
        );
        assert_eq!(Page::refused(Some(&ErrorKind::Forbidden)), Page::Failed);
        assert_eq!(Page::refused(None), Page::Failed);
        // A 429 asks for the same page again after the pause; a failure lets
        // the room sit out.
        assert!(Page::Limited(None).again());
        assert!(!Page::Failed.again());
    }
}
