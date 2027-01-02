//! A colour guessing game for calls. One player secretly gets a colour and
//! gives a clue of one word, then one of two. After each, the others say which
//! of the board's colours it is.
//!
//! It runs on the call's own encrypted data packets ([`TOPIC`]), as screen
//! annotations do, with no server besides the call's. `rules.rs` is the game,
//! `table.rs` keeps the clients together, `view/colour_game.rs` draws it.
pub mod board;
pub mod rules;
mod table;

use crate::{App, Msg};
use board::Cell;
use iced::Task;
use rules::Action;
use std::{
    collections::BTreeMap,
    sync::{Mutex, MutexGuard, PoisonError},
};
use tokio::sync::Notify;

pub use table::Table;

pub const NAME: &str = "Tint Hint";
/// The clue's text field.
pub const CLUE: &str = "game-clue";
pub const TOPIC: &str = "io.untethered.game.tint.v1";

/// The table, shared between the window and the call's task.
pub struct Seat {
    table: Mutex<Table>,
    wake: Notify,
}
impl Seat {
    pub fn new(user: String) -> Self {
        Self {
            table: Mutex::new(Table::new(user)),
            wake: Notify::new(),
        }
    }
    pub fn table(&self) -> MutexGuard<'_, Table> {
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// Change the table, and send what follows from it.
    fn with<T>(&self, change: impl FnOnce(&mut Table) -> T) -> T {
        let mut table = self.table();
        let done = change(&mut table);
        if table.due() {
            self.wake.notify_one();
        }
        done
    }
    /// Waits until there is something to send ([`Seat::take`]).
    pub async fn woken(&self) {
        self.wake.notified().await;
    }
    pub fn take(&self) -> Vec<(Option<String>, Vec<u8>)> {
        self.table().take()
    }
    pub fn receive(&self, from: &str, user: &str, payload: &[u8]) -> bool {
        self.with(|t| t.receive(from, user, payload))
    }
    pub fn tick(&self, identity: &str, others: &BTreeMap<String, String>) -> bool {
        self.with(|t| t.tick(identity, others))
    }
}

/// How this window shows the game.
#[derive(Default)]
pub struct View {
    /// The board takes the stage.
    pub open: bool,
    /// The game whose invitation was put away.
    pub dismissed: Option<u32>,
    /// The clue being written.
    pub clue: String,
    /// The colour picked on the board, not yet placed.
    pub pick: Option<Cell>,
}

#[derive(Clone, Debug)]
pub enum GameMsg {
    /// Show the board, inviting the call to a game if there is none; or hide it.
    Open(bool),
    Dismiss,
    /// The clue giver's colour, from their card.
    Choose(Cell),
    Clue(String),
    /// Give the clue: as written, or said out loud.
    Tell {
        aloud: bool,
    },
    Pick(Cell),
    Place,
    Move(Action),
}

impl App {
    pub fn play(&mut self, id: uuid::Uuid, msg: GameMsg) -> Task<Msg> {
        let Some(call) = self
            .call
            .as_mut()
            .filter(|c| c.id == id && !c.cancel.is_closed())
        else {
            return Task::none();
        };
        let (seat, view) = (&call.game, &mut call.game_view);
        match msg {
            GameMsg::Open(open) => {
                if open {
                    seat.with(Table::start);
                }
                view.open = open && seat.table().game().is_some();
                view.dismissed = None;
            }
            GameMsg::Dismiss => view.dismissed = seat.table().game().map(|g| g.id),
            GameMsg::Choose(cell) => {
                let hand = &mut seat.table().hand;
                if hand.card.contains(&cell) {
                    hand.target = Some(cell);
                }
                return iced::widget::operation::focus(CLUE);
            }
            GameMsg::Clue(words) => view.clue = words,
            GameMsg::Tell { aloud } => {
                let which = seat.table().game().and_then(|g| g.phase.clue());
                let clue = which.and_then(|which| rules::clue(&view.clue, which));
                if aloud || clue.is_some() {
                    view.clue.clear();
                    seat.with(|t| t.act(Action::Clue(clue.filter(|_| !aloud))));
                }
            }
            GameMsg::Pick(cell) => view.pick = Some(cell),
            GameMsg::Place => {
                if let Some(cell) = view.pick.take() {
                    seat.with(|t| t.act(Action::Place(cell)));
                }
            }
            GameMsg::Move(action) => {
                view.open = action != Action::Close;
                seat.with(|t| t.act(action));
            }
        }
        Task::none()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::stage::tests::in_call;
    use rules::Phase;

    /// Us in a call, and Bo's client at the other end of it.
    pub(crate) struct Two {
        pub app: App,
        bo: Seat,
        _commands: async_channel::Receiver<crate::backend::Command>,
    }
    impl Two {
        pub fn new() -> Self {
            let (app, _commands) = in_call();
            let two = Self {
                app,
                bo: Seat::new("@bo:x".into()),
                _commands,
            };
            let other = |id: &str, user: &str| BTreeMap::from([(id.to_owned(), user.to_owned())]);
            let ours = two.app.call.as_ref().unwrap().game.clone();
            ours.tick("me", &other("bo", "@bo:x"));
            two.bo.tick("bo", &other("me", "@me:x"));
            two.deliver();
            two
        }
        /// What the call's task does: carry packets until nobody has any.
        fn deliver(&self) {
            let ours = self.app.call.as_ref().unwrap().game.clone();
            loop {
                let (here, there) = (ours.take(), self.bo.take());
                if here.is_empty() && there.is_empty() {
                    return;
                }
                for (_, packet) in here {
                    self.bo.receive("me", "@me:x", &packet);
                }
                for (_, packet) in there {
                    ours.receive("bo", "@bo:x", &packet);
                }
            }
        }
        pub fn we(&mut self, msg: GameMsg) {
            let id = self.app.call.as_ref().unwrap().id;
            let _ = self.app.update(Msg::Game(id, msg));
            self.deliver();
        }
        pub fn bo(&self, action: Action) {
            self.bo.with(|t| t.act(action));
            self.deliver();
        }
        pub fn phase(&self) -> Option<Phase> {
            let phase = self.bo.table().game().map(|g| g.phase);
            let ours = self.app.call.as_ref().unwrap().game.table();
            assert_eq!(ours.game().map(|g| g.phase), phase, "one game for both");
            phase
        }
        pub fn view(&self) -> &View {
            &self.app.call.as_ref().unwrap().game_view
        }
        /// We started, and Bo joined; our turn to give a clue.
        pub fn started() -> Self {
            let mut two = Self::new();
            two.we(GameMsg::Open(true));
            two.bo(Action::Join);
            two.we(GameMsg::Move(Action::Start { turns: 1 }));
            two
        }
        pub fn card(&self) -> Vec<Cell> {
            let table = self.app.call.as_ref().unwrap().game.table();
            table.hand.card.clone()
        }
    }

    #[test]
    fn a_round_from_the_window_reaches_the_other_client() {
        let mut two = Two::started();
        assert_eq!(two.phase(), Some(Phase::FirstClue));
        // A clue needs a colour of ours, and has to be one word.
        let card = two.card();
        let strange = (0..board::CELLS).find(|c| !card.contains(c)).unwrap();
        two.we(GameMsg::Choose(strange));
        two.we(GameMsg::Clue("ocean".into()));
        two.we(GameMsg::Tell { aloud: false });
        assert_eq!(two.phase(), Some(Phase::FirstClue));
        two.we(GameMsg::Choose(card[1]));
        two.we(GameMsg::Clue("deep ocean".into()));
        two.we(GameMsg::Tell { aloud: false });
        assert_eq!(two.phase(), Some(Phase::FirstClue));
        assert_eq!(two.view().clue, "deep ocean", "kept to be corrected");
        two.we(GameMsg::Clue("ocean".into()));
        two.we(GameMsg::Tell { aloud: false });
        assert_eq!(two.phase(), Some(Phase::FirstGuess));
        assert_eq!(two.view().clue, "");
        two.bo(Action::Place(card[1]));
        two.we(GameMsg::Tell { aloud: true });
        // The same again is no guess: Bo's client still asks for one.
        two.bo(Action::Place(card[1]));
        assert_eq!(two.phase(), Some(Phase::SecondGuess));
        assert_eq!(two.bo.table().hand.guesses[1], None);
        let beside = card[1] ^ 1;
        two.bo(Action::Place(beside));
        // Nobody asked us for the colour: the client sent it by itself.
        assert_eq!(two.phase(), Some(Phase::Result));
        assert_eq!(two.bo.table().game().unwrap().target, Some(card[1]));
        let points: Vec<u16> = {
            let table = two.bo.table();
            table
                .game()
                .unwrap()
                .players
                .iter()
                .map(|p| p.points)
                .collect()
        };
        assert_eq!(points, [2, 5]);

        // Bo's turn; we guess.
        two.bo(Action::Next);
        two.bo.table().hand.target = Some(7);
        two.bo(Action::Clue(None));
        assert_eq!(two.phase(), Some(Phase::FirstGuess));
        two.we(GameMsg::Place);
        assert_eq!(two.phase(), Some(Phase::FirstGuess), "nothing was picked");
        two.we(GameMsg::Pick(8));
        two.we(GameMsg::Place);
        assert_eq!(two.phase(), Some(Phase::SecondClue));
        assert_eq!(two.view().pick, None);
    }

    #[test]
    fn the_board_shows_only_when_asked_and_closes_with_the_game() {
        let mut two = Two::new();
        assert!(!two.view().open);
        // Bo invites: our board stays shut, and the invitation can go away.
        two.bo.with(Table::start);
        two.deliver();
        assert_eq!(two.phase(), Some(Phase::Lobby));
        assert!(!two.view().open);
        two.we(GameMsg::Dismiss);
        let id = two.bo.table().game().unwrap().id;
        assert_eq!(two.view().dismissed, Some(id));
        // Looking at it doesn't join, nor start another.
        two.we(GameMsg::Open(true));
        assert!(two.view().open);
        assert_eq!(two.bo.table().game().unwrap().players.len(), 1);
        two.we(GameMsg::Move(Action::Join));
        assert_eq!(two.bo.table().game().unwrap().players.len(), 2);
        two.we(GameMsg::Open(false));
        assert!(!two.view().open);
        assert_eq!(two.phase(), Some(Phase::Lobby), "hidden, not left");

        // A message from a call that is over changes nothing.
        let _ = two
            .app
            .update(Msg::Game(uuid::Uuid::new_v4(), GameMsg::Open(true)));
        assert!(!two.view().open);
    }
}
