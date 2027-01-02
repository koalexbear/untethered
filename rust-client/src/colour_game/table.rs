//! One client's seat at the game: what it knows, what it alone knows, and
//! what it still has to tell the others.
//!
//! Packets can get lost (someone joins the call, or reconnects), so nothing
//! depends on a single one. The keeper sends the whole game after each change
//! and with every tick. The others send their move to the keeper until the
//! game shows it.
use super::{
    board::{CELLS, Cell, distance},
    rules::{Action, Game, Move, Phase},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Far above the largest game: ten players with the longest Matrix IDs.
const MAX_PACKET: usize = 12_000;
/// Ticks without someone's call membership before they are gone: it changes
/// while they reconnect.
const GONE: u8 = 2;
/// Ticks without a word from the keeper, which sends the game with each.
const SILENT: u8 = 4;
/// How often a closed game is still announced.
const FAREWELLS: u8 = 3;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Packet {
    Game(Game),
    Move(Move),
}

/// What this client alone knows about a round.
#[derive(Clone, Debug, Default)]
pub struct Hand {
    /// The colours the clue giver chooses from.
    pub card: Vec<Cell>,
    pub target: Option<Cell>,
    /// The clue came from this client, so it is the one to tell the colour:
    /// the same person's other device drew other cards.
    told: bool,
    /// Our guesses, which the keeper hides from everyone until all are in.
    pub guesses: [Option<Cell>; 2],
}

pub struct Table {
    user: String,
    /// Our LiveKit identity, once connected.
    identity: Option<String>,
    game: Option<Game>,
    pub hand: Hand,
    /// The round `hand` belongs to.
    dealt: Option<(u32, u16, u16)>,
    /// We take part, so return to the game after an outage.
    seated: bool,
    /// Our last move, until the game shows it.
    wish: Option<Move>,
    /// Something to send.
    due: bool,
    missing: BTreeMap<String, u8>,
    /// Ticks since the keeper last sent the game.
    silent: u8,
    farewells: u8,
}

fn random() -> u32 {
    uuid::Uuid::new_v4().as_u128() as u32
}

/// Four colours that don't look alike.
fn draw() -> Vec<Cell> {
    let mut card: Vec<Cell> = Vec::with_capacity(4);
    while card.len() < 4 {
        let cell = (random() % u32::from(CELLS)) as Cell;
        if card.iter().all(|&c| distance(c, cell) > 3) {
            card.push(cell);
        }
    }
    card
}

impl Table {
    pub fn new(user: String) -> Self {
        Self {
            user,
            identity: None,
            game: None,
            hand: Hand::default(),
            dealt: None,
            seated: false,
            wish: None,
            due: false,
            missing: BTreeMap::new(),
            silent: 0,
            farewells: 0,
        }
    }

    /// The game going on in this call.
    pub fn game(&self) -> Option<&Game> {
        self.game.as_ref().filter(|g| g.phase != Phase::Closed)
    }
    pub fn user(&self) -> &str {
        &self.user
    }
    pub fn connected(&self) -> bool {
        self.identity.is_some()
    }
    pub fn due(&self) -> bool {
        self.due
    }
    fn keeps(&self) -> bool {
        self.game
            .as_ref()
            .is_some_and(|g| Some(&g.keeper) == self.identity.as_ref())
    }

    /// Invite the call to a game, unless there is one.
    pub fn start(&mut self) -> bool {
        let Some(identity) = self.identity.clone().filter(|_| self.game().is_none()) else {
            return false;
        };
        self.game = Some(Game::new(random(), identity, self.user.clone()));
        self.seated = true;
        self.wish = None;
        self.changed();
        true
    }

    /// Make a move.
    pub fn act(&mut self, action: Action) {
        let Some(game) = self.game() else { return };
        let sent = Move {
            game: game.id,
            round: game.round,
            phase: game.phase,
            action,
        };
        match &sent.action {
            Action::Join => {
                self.seated = true;
                self.wish = None;
            }
            Action::Place(cell) => {
                // One the game would refuse must not count as our guess.
                let free = game
                    .active(&self.user)
                    .is_some_and(|me| game.free(me, *cell));
                if let Some(guess) = sent.phase.guess().filter(|_| free) {
                    self.hand.guesses[usize::from(guess)].get_or_insert(*cell);
                }
            }
            action => {
                match action {
                    Action::Leave => self.seated = false,
                    Action::Clue(_) if self.hand.target.is_none() => return,
                    Action::Clue(_) => self.hand.told = true,
                    _ => (),
                }
                self.wish = Some(sent);
            }
        }
        self.settle();
        self.due = true;
    }

    /// The moves the game doesn't show yet.
    fn moves(&self) -> Vec<Move> {
        let Some(game) = self.game() else {
            return Vec::new();
        };
        let mut actions = Vec::new();
        match game.active(&self.user) {
            None if self.seated => actions.push(Action::Join),
            Some(me) => {
                if let Some(guess) = game.phase.guess()
                    && game.guesses(me)
                    && game.mark(me, guess).is_none()
                    && let Some(cell) = self.hand.guesses[usize::from(guess)]
                {
                    actions.push(Action::Place(cell));
                }
                if game.phase == Phase::Reveal
                    && game.gives(me)
                    && self.hand.told
                    && let Some(cell) = self.hand.target
                {
                    actions.push(Action::Target(cell));
                }
            }
            None => (),
        }
        let now = |action| Move {
            game: game.id,
            round: game.round,
            phase: game.phase,
            action,
        };
        self.wish
            .iter()
            .cloned()
            .chain(actions.into_iter().map(now))
            .collect()
    }

    /// As the keeper, make our own moves at once. Each can lead to another:
    /// the last guess to the reveal of our colour.
    fn settle(&mut self) {
        self.fit();
        while self.keeps() {
            let moves = self.moves();
            let (Some(game), user) = (self.game.as_mut(), &self.user) else {
                return;
            };
            let mut moved = false;
            for m in &moves {
                moved |= game.apply(user, m);
            }
            if !moved {
                return;
            }
            self.changed();
        }
    }

    /// The game changed: bring what belongs to it along.
    fn changed(&mut self) {
        self.due = true;
        self.fit();
    }
    fn fit(&mut self) {
        let Some(game) = &self.game else { return };
        let round = (game.id, game.rematch, game.round);
        if self.dealt != Some(round) {
            self.dealt = Some(round);
            self.hand = Hand {
                card: draw(),
                ..Hand::default()
            };
        }
        if let Some(wish) = &self.wish {
            let gone = match wish.action {
                Action::Leave => game.active(&self.user).is_none(),
                _ => (wish.round, wish.phase) != (game.round, game.phase),
            };
            if gone || wish.game != game.id {
                self.wish = None;
            }
        }
        if game.phase == Phase::Closed {
            self.seated = false;
        }
    }

    /// A packet from `user`'s client `from`; whether the game changed.
    pub fn receive(&mut self, from: &str, user: &str, payload: &[u8]) -> bool {
        if payload.len() > MAX_PACKET {
            return false;
        }
        match serde_json::from_slice(payload) {
            Ok(Packet::Move(sent)) if self.keeps() => {
                if !self.game.as_mut().is_some_and(|g| g.apply(user, &sent)) {
                    return false;
                }
                self.changed();
                self.settle();
                true
            }
            Ok(Packet::Game(game)) if game.keeper == from && game.valid() => {
                if self.game.as_ref().is_some_and(|g| g.keeper == from) {
                    self.silent = 0;
                }
                let wanted = match &self.game {
                    Some(ours) => ours.yields_to(&game),
                    None => game.phase != Phase::Closed,
                };
                if !wanted {
                    return false;
                }
                // Of two games started at once, ours was the one to go:
                // we take part in the other instead.
                if let Some(ours) = &self.game
                    && ours.id != game.id
                    && matches!(ours.phase, Phase::Final | Phase::Closed)
                {
                    self.seated = false;
                }
                self.game = Some(game);
                self.silent = 0;
                self.fit();
                self.due |= !self.moves().is_empty();
                true
            }
            _ => false,
        }
    }

    /// Every few seconds while connected, as `identity`, with the others in
    /// the call by identity; whether the game changed.
    pub fn tick(&mut self, identity: &str, others: &BTreeMap<String, String>) -> bool {
        // Rejoining the call gives us a new identity.
        let before = self.identity.replace(identity.to_owned());
        let Some(game) = &mut self.game else {
            return before.is_none();
        };
        let revision = (game.term, game.revision);
        if before.as_ref() == Some(&game.keeper) && game.keeper != identity {
            game.take_over(identity.to_owned());
        }

        let present = |user: &str| user == self.user || others.values().any(|u| u == user);
        let mut missing = BTreeMap::new();
        for id in game
            .players
            .iter()
            .filter(|p| !p.away && !present(&p.user))
            .map(|p| &p.user)
            .chain(
                Some(&game.keeper).filter(|k| *k != identity && !others.contains_key(k.as_str())),
            )
        {
            let ticks = self.missing.get(id).copied().unwrap_or(0);
            missing.insert(id.clone(), ticks.saturating_add(1));
        }
        self.missing = missing;
        let gone = |id: &str| self.missing.get(id).is_some_and(|&t| t >= GONE);

        // A keeper that hangs up and calls back at once never seems to leave,
        // but it no longer has the game.
        self.silent = if game.keeper == identity {
            0
        } else {
            self.silent.saturating_add(1)
        };
        let mute = self.silent >= SILENT;

        if game.keeper != identity && (gone(&game.keeper) || mute) {
            // The first player still here takes over, on one of their devices.
            let former = others.get(&game.keeper).filter(|_| mute);
            let heir = game
                .players
                .iter()
                .find(|p| !p.away && present(&p.user) && Some(&p.user) != former);
            let Some(heir) = heir.filter(|_| game.phase != Phase::Closed) else {
                self.game = None;
                return true;
            };
            let first = others
                .iter()
                .filter(|(_, user)| **user == heir.user)
                .all(|(other, _)| identity < other.as_str());
            if heir.user == self.user && first {
                game.take_over(identity.to_owned());
            }
        }
        if game.keeper == identity {
            if game.phase == Phase::Closed {
                self.farewells += 1;
                if self.farewells > FAREWELLS {
                    self.farewells = 0;
                    self.game = None;
                    return false;
                }
            }
            game.retain(|user| !gone(user));
            self.due = true;
            self.settle();
        } else {
            self.due |= !self.moves().is_empty();
        }
        self.game
            .as_ref()
            .is_some_and(|g| (g.term, g.revision) != revision)
            || before.is_none()
    }

    /// What to send now: to one client, or to everyone in the call.
    pub fn take(&mut self) -> Vec<(Option<String>, Vec<u8>)> {
        if !std::mem::take(&mut self.due) {
            return Vec::new();
        }
        let pack = |p: &Packet| serde_json::to_vec(p).expect("serializable game");
        let Some(game) = &self.game else {
            return Vec::new();
        };
        if self.keeps() {
            return vec![(None, pack(&Packet::Game(game.public())))];
        }
        self.moves()
            .into_iter()
            .map(|m| (Some(game.keeper.clone()), pack(&Packet::Move(m))))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Clients in a call, by identity. Packets of those in `deaf` get lost,
    /// both ways.
    struct Call {
        clients: BTreeMap<String, Table>,
        deaf: Vec<&'static str>,
    }
    impl Call {
        fn new(users: &[&str]) -> Self {
            let mut call = Self {
                clients: BTreeMap::new(),
                deaf: vec![],
            };
            for user in users {
                call.enter(user);
            }
            call.tick();
            call
        }
        fn enter(&mut self, user: &str) {
            let table = Table::new(format!("@{user}"));
            self.clients.insert(user.into(), table);
        }
        fn at(&mut self, id: &str) -> &mut Table {
            self.clients.get_mut(id).unwrap()
        }
        fn deliver(&mut self) {
            loop {
                let mut sent = vec![];
                for (from, table) in &mut self.clients {
                    for (to, payload) in table.take() {
                        if !self.deaf.contains(&from.as_str()) {
                            sent.push((from.clone(), table.user.clone(), to, payload));
                        }
                    }
                }
                if sent.is_empty() {
                    return;
                }
                for (from, user, to, payload) in sent {
                    for (id, table) in &mut self.clients {
                        let addressed = to.as_ref().is_none_or(|to| to == id);
                        if *id != from && addressed && !self.deaf.contains(&id.as_str()) {
                            table.receive(&from, &user, &payload);
                        }
                    }
                }
            }
        }
        fn tick(&mut self) {
            let all: BTreeMap<_, _> = self
                .clients
                .iter()
                .map(|(id, t)| (id.clone(), t.user.clone()))
                .collect();
            for (id, table) in &mut self.clients {
                let mut others = all.clone();
                others.remove(id);
                table.tick(id, &others);
            }
            self.deliver();
        }
        fn act(&mut self, id: &str, action: Action) {
            self.at(id).act(action);
            self.deliver();
        }
        /// `id` picks its first colour and says it out loud.
        fn clue(&mut self, id: &str) -> Cell {
            let table = self.at(id);
            let target = table.hand.target.unwrap_or(table.hand.card[0]);
            table.hand.target = Some(target);
            self.act(id, Action::Clue(None));
            target
        }
        fn same(&self) -> &Game {
            let mut games = self.clients.values().map(|t| t.game().unwrap());
            let first = games.next().unwrap();
            for game in games {
                assert_eq!(
                    (game.id, game.term, game.revision, game.phase),
                    (first.id, first.term, first.revision, first.phase)
                );
            }
            first
        }
        fn playing(users: &[&str]) -> Self {
            let mut call = Self::new(users);
            assert!(call.at(users[0]).start());
            call.deliver();
            for user in &users[1..] {
                call.act(user, Action::Join);
            }
            call.act(users[1], Action::Start { turns: 1 });
            assert_eq!(call.same().phase, Phase::FirstClue);
            call
        }
    }
    fn beside(cell: Cell) -> Cell {
        (cell + 30) % CELLS
    }

    #[test]
    fn a_round_goes_round_the_call() {
        let mut call = Call::playing(&["a", "b", "c"]);
        let target = call.clue("a");
        call.act("b", Action::Place(target));
        // Nobody else can see where, not even in the packets.
        let seen = call.clients["c"].game().unwrap();
        assert_eq!(seen.marks.len(), 1);
        assert_eq!(seen.marks[0].cell, None);
        call.act("c", Action::Place(beside(target)));
        assert_eq!(call.same().phase, Phase::SecondClue);
        assert_eq!(call.same().target, None);
        call.clue("a");
        call.act("b", Action::Place(beside(target)));
        call.act("c", Action::Place(target));
        // The giver's client told the colour by itself.
        assert_eq!(call.same().phase, Phase::Result);
        assert_eq!(call.same().target, Some(target));
        call.act("b", Action::Next);
        assert_eq!(call.same().giver, 1);
        assert!(call.clients["a"].hand.target.is_none());
    }

    #[test]
    fn lost_packets_are_made_up_for() {
        let mut call = Call::playing(&["a", "b", "c"]);
        let target = call.clue("a");
        call.deaf = vec!["b"];
        call.act("b", Action::Place(target));
        call.act("c", Action::Place(target));
        assert_eq!(call.clients["a"].game().unwrap().marks.len(), 1);
        call.deaf.clear();
        call.tick();
        assert_eq!(call.same().phase, Phase::SecondClue);
        // Someone who joins the call later sees the game, and can join it.
        call.enter("d");
        call.tick();
        call.tick();
        assert_eq!(call.same().players.len(), 3);
        call.act("d", Action::Join);
        assert_eq!(call.same().players[3].since, 2);
    }

    #[test]
    fn another_client_takes_over() {
        let mut call = Call::playing(&["a", "b", "c", "d"]);
        call.clue("a");
        call.act("b", Action::Place(1));
        call.clients.remove("a");
        call.tick();
        // A short absence changes nothing.
        assert_eq!(call.same().keeper, "a");
        call.tick();
        call.tick();
        let game = call.same();
        assert_eq!((game.keeper.as_str(), game.term), ("b", 1));
        // The clue giver is gone, so the next round began.
        assert_eq!((game.round, game.giver), (2, 1));

        // The keeper leaves while guesses are hidden: they aren't lost.
        call.clue("b");
        call.act("c", Action::Place(7));
        call.enter("e");
        call.tick();
        call.clients.remove("b");
        for _ in 0..3 {
            call.tick();
        }
        assert_eq!(call.same().keeper, "c");
    }

    #[test]
    fn a_guess_survives_its_keeper() {
        let mut call = Call::playing(&["a", "b", "c", "d"]);
        call.clue("a");
        call.act("b", Action::Skip);
        call.act("a", Action::Skip);
        // b gives the clues, a keeps the game.
        assert_eq!(call.same().giver, 1);
        call.clue("b");
        call.act("c", Action::Place(7));
        call.clients.remove("a");
        for _ in 0..3 {
            call.tick();
        }
        assert_eq!(call.same().keeper, "b");
        call.act("d", Action::Place(8));
        let game = call.same();
        assert_eq!(game.phase, Phase::SecondClue);
        let cells: Vec<_> = game.marks.iter().map(|m| m.cell).collect();
        assert_eq!(cells.len(), 2);
        assert!(cells.contains(&Some(7)) && cells.contains(&Some(8)));
    }

    #[test]
    fn an_outage_brings_players_back() {
        let mut call = Call::playing(&["a", "b", "c"]);
        // b loses its membership, and rejoins as another LiveKit identity.
        let b = call.clients.remove("b").unwrap();
        for _ in 0..3 {
            call.tick();
        }
        assert!(call.same().players[1].away);
        call.clients.insert("b2".into(), b);
        call.tick();
        call.tick();
        assert!(!call.same().players[1].away);
        // So does the keeper, and keeps the game.
        let a = call.clients.remove("a").unwrap();
        call.clients.insert("a2".into(), a);
        call.tick();
        call.tick();
        assert_eq!(call.same().keeper, "a2");
        // Leaving is different.
        call.act("c", Action::Leave);
        call.tick();
        assert!(call.same().players[2].away);
    }

    #[test]
    fn a_keeper_who_calls_back_at_once_finds_the_game_again() {
        let mut call = Call::playing(&["a", "b", "c"]);
        // The same device gets the same identity, so nobody sees it leave.
        call.enter("a");
        for _ in 0..SILENT {
            call.tick();
        }
        assert_eq!(call.same().keeper, "b");
        assert!(!call.clients["b"].game().unwrap().players[0].away);
        call.act("a", Action::Join);
        call.clue("a");
        assert_eq!(call.same().phase, Phase::FirstGuess);
        // A keeper whose packets arrive keeps the game.
        for _ in 0..3 * SILENT {
            call.tick();
        }
        assert_eq!(call.same().keeper, "b");
    }

    #[test]
    fn two_games_become_one_and_closing_ends_it() {
        let mut call = Call::new(&["a", "b", "c"]);
        assert!(call.at("a").start() && call.at("b").start());
        call.deliver();
        call.tick();
        // Both who started one are in the one that stayed.
        assert_eq!(call.same().players.len(), 2);
        assert!(!call.at("c").start());
        call.act("b", Action::Close);
        assert!(call.clients.values().all(|t| t.game().is_none()));
        for _ in 0..5 {
            call.tick();
        }
        assert!(call.at("c").start());
        call.deliver();
        assert_eq!(call.same().players.len(), 1);
    }

    #[test]
    fn nonsense_is_ignored() {
        let mut call = Call::playing(&["a", "b"]);
        let game = call.same().clone();
        let mut forged = game.clone();
        forged.revision += 1;
        forged.phase = Phase::Final;
        let packet = serde_json::to_vec(&Packet::Game(forged)).unwrap();
        // Only its keeper sends a game.
        assert!(!call.at("b").receive("c", "@c", &packet));
        assert!(!call.at("b").receive("a", "@a", b"{\"game\":{}}"));
        assert!(!call.at("b").receive("a", "@a", &vec![b' '; MAX_PACKET + 1]));
        assert_eq!(call.same().phase, game.phase);
        // The largest game still fits a packet.
        let mut full = Game::new(u32::MAX, "k".repeat(255), format!("@0{}", "u".repeat(253)));
        for i in 1..10 {
            let user = format!("@{i}{}", "u".repeat(253));
            let sent = Move {
                game: full.id,
                round: 0,
                phase: Phase::Lobby,
                action: Action::Join,
            };
            assert!(full.apply(&user, &sent));
        }
        assert!(serde_json::to_vec(&Packet::Game(full)).unwrap().len() < MAX_PACKET / 2);
    }
}
