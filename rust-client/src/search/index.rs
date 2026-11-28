//! Background indexing of encrypted rooms for search, as the App sees it
//! (the indexer is engine/search_index.rs): its setting, on by default and
//! kept on this device; what it reports; and what the user does that should
//! pause it, scrolling a timeline or a call. The switch sits in the search
//! panel (view/room_search.rs).
use crate::{
    App, Msg,
    engine::{
        Command,
        rt::Instant,
        search_index::{Control, Coverage, Report, Settings, Status},
    },
    paging,
};
use std::{collections::HashMap, time::Duration};

/// Scrolling tells the indexer at most this often.
const PING: Duration = Duration::from_secs(2);
/// An open search runs again for the indexer's progress at most this often,
/// unless a room it covers got all its history.
const REFRESH: Duration = Duration::from_secs(20);

/// How far back to index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Back {
    All,
    Year,
    HalfYear,
    Quarter,
    Month,
}

impl Back {
    pub const ALL: [Back; 5] = [
        Back::All,
        Back::Year,
        Back::HalfYear,
        Back::Quarter,
        Back::Month,
    ];
    pub fn days(self) -> Option<u32> {
        match self {
            Back::All => None,
            Back::Year => Some(365),
            Back::HalfYear => Some(182),
            Back::Quarter => Some(91),
            Back::Month => Some(30),
        }
    }
    pub fn of(days: Option<u32>) -> Self {
        Back::ALL
            .into_iter()
            .find(|b| b.days() == days)
            .unwrap_or(Back::All)
    }
}

impl std::fmt::Display for Back {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Back::All => "All history",
            Back::Year => "1 year",
            Back::HalfYear => "6 months",
            Back::Quarter => "3 months",
            Back::Month => "1 month",
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Input {
    Switch(bool),
    Back(Back),
}

#[derive(Debug, Default)]
pub struct Indexing {
    pub settings: Settings,
    pub status: Status,
    /// How much of each encrypted room's history is on this device.
    pub rooms: HashMap<String, Coverage>,
    /// The setting couldn't be saved.
    pub note: Option<&'static str>,
    /// The engine's indexer said it's there: tell it the setting.
    heard: bool,
    /// What the engine was told: for which account, and what.
    sent: Option<(String, Settings)>,
    call: bool,
    scrolled: Option<(String, paging::Scrolled)>,
    pinged: Option<Instant>,
}

impl Indexing {
    pub fn load() -> Self {
        Self {
            settings: store::load().unwrap_or_default(),
            ..Default::default()
        }
    }

    /// What the search panel says about it, if anything.
    pub fn summary(&self, verified: bool) -> &'static str {
        if !self.settings.on {
            return "Off: searches in encrypted rooms cover only what this device has loaded.";
        }
        if !verified {
            return "Starts once this device is verified.";
        }
        match self.status {
            Status::Off => "Starting…",
            Status::Indexing => "Indexing older encrypted messages in the background…",
            Status::Scrolling => "Paused while you scroll.",
            Status::Call => "Paused during the call.",
            Status::Slowed => "Slowed down: the homeserver asked it to wait.",
            Status::Done if self.settings.days.is_none() => "Every encrypted room is indexed.",
            Status::Done => "Every encrypted room is indexed as far back as set.",
        }
    }
}

impl App {
    fn index_send(&self, control: Control) -> bool {
        self.sdk
            .as_ref()
            .is_some_and(|sdk| sdk.try_send(Command::SearchIndex(control)).is_ok())
    }

    pub fn search_index_input(&mut self, input: Input) {
        let mut settings = self.search_index.settings;
        match input {
            Input::Switch(on) => settings.on = on,
            Input::Back(back) => settings.days = back.days(),
        }
        self.search_index.settings = settings;
        self.search_index.note = store::save(settings).err();
        self.sync_search_index();
    }

    /// After every update: tell the indexer the setting once signed in and
    /// it said it's there (on only once verified, as keys decide what it
    /// can read), and when a call starts or ends, or a timeline scrolls.
    pub fn sync_search_index(&mut self) {
        if !self.logged_in || !self.connected || self.sdk.is_none() {
            let settings = self.search_index.settings;
            let rooms = std::mem::take(&mut self.search_index.rooms);
            self.search_index = Indexing {
                settings,
                note: self.search_index.note,
                heard: self.search_index.heard,
                rooms: if self.logged_in {
                    rooms
                } else {
                    HashMap::new()
                },
                ..Default::default()
            };
            return;
        }
        if !self.search_index.heard {
            return;
        }
        let settings = Settings {
            on: self.search_index.settings.on && self.verified,
            ..self.search_index.settings
        };
        let sent = Some((self.matrix_id.clone(), settings));
        if self.search_index.sent != sent && self.index_send(Control::Settings(settings)) {
            self.search_index.sent = sent;
        }
        #[cfg(target_os = "linux")]
        let call = self.call.is_some();
        #[cfg(not(target_os = "linux"))]
        let call = false;
        if self.search_index.call != call && self.index_send(Control::Call(call)) {
            self.search_index.call = call;
        }
        if self.scrolled != self.search_index.scrolled {
            self.search_index.scrolled.clone_from(&self.scrolled);
            let due = self
                .search_index
                .pinged
                .is_none_or(|at| at.elapsed() >= PING);
            if due && self.index_send(Control::Scrolled) {
                self.search_index.pinged = Some(Instant::now());
            }
        }
    }

    /// The indexer's news. An open search over a room it reached further
    /// back in runs again, so its matches and reach stay true.
    pub fn search_indexing(&mut self, report: Report) {
        let index = &mut self.search_index;
        index.heard = true;
        index.status = report.status;
        let mut finished = false;
        let mut further = false;
        let local: Vec<(String, Option<i64>, bool)> = self
            .search
            .as_ref()
            .map(|s| {
                s.reach
                    .iter()
                    .filter(|r| !r.server)
                    .map(|r| (r.room.clone(), r.oldest, r.complete))
                    .collect()
            })
            .unwrap_or_default();
        for indexed in report.rooms {
            if let Some((_, oldest, complete)) = local.iter().find(|(id, ..)| *id == indexed.room) {
                let c = indexed.coverage;
                finished |= c.complete && !complete;
                further |= c.back_to.is_some_and(|t| oldest.is_none_or(|o| t < o));
            }
            index.rooms.insert(indexed.room, indexed.coverage);
        }
        if finished || further {
            self.refresh_search(finished, REFRESH);
        }
    }
}

/// Where the setting is kept: beside the profile on the desktop (like
/// sounds.json), in the browser's storage on the web.
mod store {
    use super::Settings;
    const FAILED: &str = "Couldn’t save the setting on this device.";

    #[cfg(not(target_arch = "wasm32"))]
    fn path() -> Option<std::path::PathBuf> {
        Some(
            crate::engine::profile_root()
                .ok()?
                .join("search_index.json"),
        )
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn load() -> Option<Settings> {
        serde_json::from_slice(&std::fs::read(path()?).ok()?).ok()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn save(settings: Settings) -> Result<(), &'static str> {
        let path = path().ok_or(FAILED)?;
        let dir = path.parent().ok_or(FAILED)?;
        std::fs::create_dir_all(dir).map_err(|_| FAILED)?;
        // Replace the file whole, so a crash never leaves half a file.
        let next = path.with_extension("json.new");
        let bytes = serde_json::to_vec_pretty(&settings).map_err(|_| FAILED)?;
        std::fs::write(&next, bytes).map_err(|_| FAILED)?;
        std::fs::rename(&next, &path).map_err(|_| FAILED)
    }

    #[cfg(target_arch = "wasm32")]
    const KEY: &str = "untethered:search-index:v1";

    #[cfg(target_arch = "wasm32")]
    fn storage() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok()?
    }

    #[cfg(target_arch = "wasm32")]
    pub fn load() -> Option<Settings> {
        serde_json::from_str(&storage()?.get_item(KEY).ok()??).ok()
    }

    #[cfg(target_arch = "wasm32")]
    pub fn save(settings: Settings) -> Result<(), &'static str> {
        let value = serde_json::to_string(&settings).map_err(|_| FAILED)?;
        storage()
            .ok_or(FAILED)?
            .set_item(KEY, &value)
            .map_err(|_| FAILED)
    }
}

/// The search panel's switch and age limit, as messages.
pub fn switch(on: bool) -> Msg {
    Msg::SearchIndex(Input::Switch(on))
}

pub fn back(back: Back) -> Msg {
    Msg::SearchIndex(Input::Back(back))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> (App, async_channel::Receiver<Command>) {
        let (gomuks, _) = async_channel::bounded(1);
        let (tx, rx) = async_channel::bounded(16);
        let mut app = App::new(gomuks);
        app.sdk = Some(tx);
        app.logged_in = true;
        app.verified = true;
        app.connected = true;
        app.matrix_id = "@me:h".into();
        app.search_index = Indexing {
            heard: true,
            ..Default::default()
        };
        (app, rx)
    }

    fn controls(rx: &async_channel::Receiver<Command>) -> Vec<Control> {
        std::iter::from_fn(|| rx.try_recv().ok())
            .filter_map(|c| match c {
                Command::SearchIndex(control) => Some(control),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_setting_reaches_the_engine_once_and_again_when_it_changes() {
        let (mut app, rx) = app();
        // Not before the engine's indexer is there.
        app.search_index.heard = false;
        app.sync_search_index();
        assert!(controls(&rx).is_empty());
        app.search_indexing(Report::default());
        app.verified = false;
        app.sync_search_index();
        let off = Settings {
            on: false,
            days: None,
        };
        assert_eq!(controls(&rx), [Control::Settings(off)]);
        app.verified = true;
        app.sync_search_index();
        app.sync_search_index();
        assert_eq!(controls(&rx), [Control::Settings(Settings::default())]);
        app.search_index.settings.days = Back::Quarter.days();
        app.sync_search_index();
        assert_eq!(
            controls(&rx),
            [Control::Settings(Settings {
                on: true,
                days: Some(91)
            })]
        );
        // Signing out forgets it; signing in again tells the new engine.
        app.logged_in = false;
        app.sync_search_index();
        app.logged_in = true;
        app.sync_search_index();
        assert_eq!(controls(&rx).len(), 1);
    }

    #[test]
    fn scrolling_tells_the_indexer_at_most_every_two_seconds() {
        let (mut app, rx) = app();
        app.sync_search_index();
        let _ = controls(&rx);
        let at = |depth| {
            Some((
                "!r:h".to_owned(),
                paging::Scrolled {
                    depth,
                    ..Default::default()
                },
            ))
        };
        app.scrolled = at(0.1);
        app.sync_search_index();
        app.scrolled = at(0.2);
        app.sync_search_index();
        assert_eq!(controls(&rx), [Control::Scrolled]);
        app.search_index.pinged = Some(Instant::now() - PING);
        app.scrolled = at(0.3);
        app.sync_search_index();
        assert_eq!(controls(&rx), [Control::Scrolled]);
    }
}
