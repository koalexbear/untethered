//! The rules, with no window or network in them. One client, the keeper,
//! holds the game and applies everyone's moves to it ([`Game::apply`]).
//! Everyone else gets it whole after every change ([`Game::public`]).
use super::board::{CELLS, Cell, distance};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;

pub const MAX_PLAYERS: usize = 10;
const MAX_TURNS: u8 = 3;
const CLUE_LENGTH: usize = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Who wants to play?
    Lobby,
    FirstClue,
    FirstGuess,
    SecondClue,
    SecondGuess,
    /// Everyone has guessed: the clue giver's client tells the colour.
    Reveal,
    Result,
    Final,
    Closed,
}
impl Phase {
    /// Which of the two guesses is being made.
    pub fn guess(self) -> Option<u8> {
        match self {
            Self::FirstGuess => Some(0),
            Self::SecondGuess => Some(1),
            _ => None,
        }
    }
    /// Which of the two clues is awaited.
    pub fn clue(self) -> Option<u8> {
        match self {
            Self::FirstClue => Some(0),
            Self::SecondClue => Some(1),
            _ => None,
        }
    }
    pub fn playing(self) -> bool {
        !matches!(self, Self::Lobby | Self::Final | Self::Closed)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Player {
    pub user: String,
    pub points: u16,
    /// Rounds this player gave the clues in.
    pub given: u8,
    /// The first round they play in: joining during a round waits for the next.
    pub since: u16,
    /// Left the game or the call. Their points stay, for when they return.
    pub away: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub player: u8,
    pub guess: u8,
    /// None while others are still guessing: placed, but not shown.
    pub cell: Option<Cell>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Game {
    pub id: u32,
    /// The LiveKit identity of the keeper, which alone sends the game.
    pub keeper: String,
    /// Goes up when another client takes over as keeper.
    pub term: u32,
    /// Goes up with every change.
    pub revision: u32,
    pub phase: Phase,
    /// Goes up with Play again, whose rounds count from 1 once more.
    pub rematch: u16,
    pub round: u16,
    /// How often each player gives the clues.
    pub turns: u8,
    /// The clue giver, in `players`.
    pub giver: u8,
    pub players: Vec<Player>,
    /// None: said out loud.
    pub clues: Vec<Option<String>>,
    pub marks: Vec<Mark>,
    pub target: Option<Cell>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Join,
    Leave,
    Start {
        turns: u8,
    },
    Clue(Option<String>),
    Place(Cell),
    Target(Cell),
    /// Don't wait any longer for a clue, a guess or the colour.
    Skip,
    Next,
    Again,
    Close,
}

/// A player's move, made in this round and phase: one that arrives late
/// changes nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Move {
    pub game: u32,
    pub round: u16,
    pub phase: Phase,
    pub action: Action,
}

/// The clue as everyone sees it, if the rules allow it: one word first, then
/// at most two.
pub fn clue(words: &str, which: u8) -> Option<String> {
    let words: Vec<&str> = words.split_whitespace().collect();
    let text = words.join(" ");
    let allowed = (1..=usize::from(which) + 1).contains(&words.len())
        && text.chars().count() <= CLUE_LENGTH
        && !text.chars().any(|c| {
            c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        });
    allowed.then_some(text)
}

impl Game {
    pub fn new(id: u32, keeper: String, user: String) -> Self {
        let mut game = Self {
            id,
            keeper,
            term: 0,
            revision: 0,
            phase: Phase::Lobby,
            rematch: 0,
            round: 0,
            turns: 1,
            giver: 0,
            players: Vec::new(),
            clues: Vec::new(),
            marks: Vec::new(),
            target: None,
        };
        game.join(&user);
        game
    }

    pub fn player(&self, user: &str) -> Option<usize> {
        self.players.iter().position(|p| p.user == user)
    }
    /// The player `user` is now, unless they left.
    pub fn active(&self, user: &str) -> Option<usize> {
        self.player(user).filter(|&i| !self.players[i].away)
    }
    pub fn count(&self) -> usize {
        self.players.iter().filter(|p| !p.away).count()
    }
    pub fn gives(&self, player: usize) -> bool {
        self.phase.playing() && usize::from(self.giver) == player
    }
    /// Whether this player guesses in this round.
    pub fn guesses(&self, player: usize) -> bool {
        let p = &self.players[player];
        self.phase.playing() && !self.gives(player) && !p.away && p.since <= self.round
    }
    pub fn mark(&self, player: usize, guess: u8) -> Option<&Mark> {
        self.marks
            .iter()
            .find(|m| usize::from(m.player) == player && m.guess == guess)
    }
    /// Whether this player can guess that colour: the second guess goes
    /// somewhere else than the first.
    pub fn free(&self, player: usize, cell: Cell) -> bool {
        let taken = |m: &Mark| usize::from(m.player) == player && m.cell == Some(cell);
        cell < CELLS && !self.marks.iter().any(taken)
    }
    /// Those whose guess the game waits for.
    pub fn awaited(&self) -> Vec<usize> {
        self.phase.guess().map_or_else(Vec::new, |guess| {
            (0..self.players.len())
                .filter(|&i| self.guesses(i) && self.mark(i, guess).is_none())
                .collect()
        })
    }
    /// What each player got in this round, once the colour is known: 3 for
    /// the very colour, 2 next to it, 1 a step further. The clue giver gets
    /// 1 for every guess at most a step away.
    pub fn gains(&self) -> Vec<u16> {
        let mut gains = vec![0; self.players.len()];
        let Some(target) = self.target else {
            return gains;
        };
        for m in &self.marks {
            let Some(cell) = m.cell else { continue };
            let off = distance(cell, target);
            gains[usize::from(m.player)] += 3u16.saturating_sub(off);
            gains[usize::from(self.giver)] += u16::from(off <= 1);
        }
        gains
    }

    /// Apply `user`'s move; whether it changed anything.
    pub fn apply(&mut self, user: &str, sent: &Move) -> bool {
        if sent.game != self.id || self.phase == Phase::Closed {
            return false;
        }
        let now = (sent.round, sent.phase) == (self.round, self.phase);
        let changed = match (&sent.action, self.active(user)) {
            (Action::Join, None) => self.join(user),
            (Action::Leave, Some(player)) => {
                self.leave(player);
                true
            }
            (_, Some(player)) if now => self.play(player, &sent.action),
            _ => false,
        };
        if changed {
            self.revision += 1;
        }
        changed
    }

    fn play(&mut self, player: usize, action: &Action) -> bool {
        let gives = self.gives(player);
        match action {
            Action::Start { turns } if self.phase == Phase::Lobby && self.count() > 1 => {
                self.turns = (*turns).clamp(1, MAX_TURNS);
                self.next_round();
            }
            Action::Clue(words) if gives && let Some(which) = self.phase.clue() => {
                let words = match words {
                    Some(words) => match clue(words, which) {
                        Some(words) => Some(words),
                        None => return false,
                    },
                    None => None,
                };
                self.clues.push(words);
                self.phase = if which == 0 {
                    Phase::FirstGuess
                } else {
                    Phase::SecondGuess
                };
                self.settle();
            }
            Action::Place(cell) if let Some(guess) = self.phase.guess() => {
                let again = self.mark(player, guess).is_some();
                if again || !self.free(player, *cell) || !self.guesses(player) {
                    return false;
                }
                self.marks.push(Mark {
                    player: player as u8,
                    guess,
                    cell: Some(*cell),
                });
                self.settle();
            }
            Action::Target(cell) if gives && self.phase == Phase::Reveal && *cell < CELLS => {
                self.target = Some(*cell);
                for (p, gained) in self.gains().into_iter().enumerate() {
                    let points = &mut self.players[p].points;
                    *points = points.saturating_add(gained);
                }
                self.phase = Phase::Result;
            }
            Action::Skip if self.phase.guess().is_some() => self.guessed(),
            Action::Skip if self.phase.playing() && self.phase != Phase::Result => {
                self.next_round();
            }
            Action::Next if self.phase == Phase::Result => self.next_round(),
            Action::Again if self.phase == Phase::Final => {
                self.players.retain(|p| !p.away);
                for p in &mut self.players {
                    (p.points, p.given, p.since) = (0, 0, 0);
                }
                self.rematch = self.rematch.wrapping_add(1);
                (self.round, self.giver) = (0, 0);
                self.clear();
                self.phase = Phase::Lobby;
            }
            Action::Close => self.phase = Phase::Closed,
            _ => return false,
        }
        true
    }

    fn join(&mut self, user: &str) -> bool {
        let since = if self.phase.playing() {
            self.round + 1
        } else {
            0
        };
        if let Some(player) = self.player(user) {
            let p = &mut self.players[player];
            (p.away, p.since) = (false, since);
        } else if self.players.len() < MAX_PLAYERS {
            self.players.push(Player {
                user: user.to_owned(),
                points: 0,
                given: 0,
                since,
                away: false,
            });
        } else {
            return false;
        }
        true
    }

    fn leave(&mut self, player: usize) {
        if self.phase == Phase::Lobby {
            self.players.remove(player);
            if self.players.is_empty() {
                self.phase = Phase::Closed;
            }
            return;
        }
        self.players[player].away = true;
        if self.count() == 0 {
            self.phase = Phase::Closed;
        } else if self.phase.playing() && self.count() < 2 {
            self.phase = Phase::Final;
        } else if self.gives(player) && self.phase != Phase::Result {
            self.next_round();
        } else {
            self.settle();
        }
    }

    /// Players no longer in the call leave the game.
    pub fn retain(&mut self, present: impl Fn(&str) -> bool) -> bool {
        let mut changed = false;
        while self.phase != Phase::Closed
            && let Some(gone) = self
                .players
                .iter()
                .position(|p| !p.away && !present(&p.user))
        {
            self.leave(gone);
            changed = true;
        }
        if changed {
            self.revision += 1;
        }
        changed
    }

    /// Go on once everyone has guessed.
    fn settle(&mut self) {
        if self.phase.guess().is_some() && self.awaited().is_empty() {
            self.guessed();
        }
    }
    fn guessed(&mut self) {
        self.phase = if self.phase == Phase::FirstGuess {
            Phase::SecondClue
        } else {
            Phase::Reveal
        };
    }
    fn clear(&mut self) {
        self.clues.clear();
        self.marks.clear();
        self.target = None;
    }
    /// The next clue giver is whoever gave the fewest; the game ends when
    /// everybody had their turns.
    fn next_round(&mut self) {
        self.clear();
        self.round = self.round.saturating_add(1);
        let next = self
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.away && p.given < self.turns)
            .min_by_key(|(i, p)| (p.given, *i))
            .map(|(i, _)| i);
        match next {
            Some(player) if self.count() > 1 => {
                self.players[player].given += 1;
                self.giver = player as u8;
                self.phase = Phase::FirstClue;
            }
            _ => self.phase = Phase::Final,
        }
    }

    /// The game as the others may see it: guesses still being made stay with
    /// the keeper.
    pub fn public(&self) -> Self {
        let mut game = self.clone();
        for m in &mut game.marks {
            if self.phase.guess() == Some(m.guess) {
                m.cell = None;
            }
        }
        game
    }

    /// Become the keeper of a game whose keeper left the call. It took the
    /// guesses nobody had seen yet with it: their players send them again.
    pub fn take_over(&mut self, keeper: String) {
        self.keeper = keeper;
        self.term += 1;
        self.revision += 1;
        self.marks.retain(|m| m.cell.is_some());
    }

    /// Whether `other` is a later state of this game, or the one of two
    /// games started at once that everyone keeps.
    pub fn yields_to(&self, other: &Self) -> bool {
        if self.id == other.id {
            let order = |g: &Self| (g.term, Reverse(g.keeper.clone()), g.revision);
            return order(other) > order(self);
        }
        let rank = |g: &Self| match g.phase {
            Phase::Closed => 0,
            Phase::Final => 1,
            Phase::Lobby => 2,
            _ => 3,
        };
        rank(other) > 0 && (rank(other), Reverse(other.id)) > (rank(self), Reverse(self.id))
    }

    /// Whether a game from another client makes sense.
    pub fn valid(&self) -> bool {
        let count = self.players.len();
        let player = |i: u8| usize::from(i) < count;
        let guessed = |i: usize| {
            let m = &self.marks[i];
            player(m.player)
                && m.guess < 2
                && m.cell.is_none_or(|c| c < CELLS)
                && !self.marks[..i]
                    .iter()
                    .any(|o| (o.player, o.guess) == (m.player, m.guess))
        };
        count <= MAX_PLAYERS
            && (player(self.giver) || self.phase == Phase::Closed)
            && (1..=MAX_TURNS).contains(&self.turns)
            && self
                .players
                .iter()
                .enumerate()
                .all(|(i, p)| p.user.len() <= 255 && self.player(&p.user) == Some(i))
            && self.clues.len() <= 2
            && self.clues.iter().zip(0..).all(|(words, which)| {
                words
                    .as_ref()
                    .is_none_or(|w| clue(w, which).as_ref() == Some(w))
            })
            && self.marks.len() <= 2 * count
            && (0..self.marks.len()).all(guessed)
            && self.target.is_none_or(|c| c < CELLS)
            && (self.phase != Phase::Result || self.target.is_some())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// `user` makes this move now.
    pub(in crate::colour_game) fn act(game: &mut Game, user: &str, action: Action) -> bool {
        let sent = Move {
            game: game.id,
            round: game.round,
            phase: game.phase,
            action,
        };
        let changed = game.apply(user, &sent);
        assert!(game.valid() && game.public().valid());
        changed
    }
    fn started(users: &[&str], turns: u8) -> Game {
        let mut game = Game::new(7, "keeper".into(), users[0].into());
        for user in &users[1..] {
            assert!(act(&mut game, user, Action::Join));
        }
        assert!(act(&mut game, users[0], Action::Start { turns }));
        game
    }
    fn say(words: &str) -> Action {
        Action::Clue(Some(words.into()))
    }

    #[test]
    fn a_round_scores_the_guesses_and_the_clues() {
        let mut game = started(&["a", "b", "c"], 1);
        assert_eq!((game.phase, game.giver), (Phase::FirstClue, 0));
        // Only the giver gives clues: one word, then two at most.
        assert!(!act(&mut game, "b", say("sea")));
        assert!(!act(&mut game, "a", say("deep sea")));
        assert!(act(&mut game, "a", say("  sea ")));
        assert_eq!(game.clues, [Some("sea".to_owned())]);
        // The giver doesn't guess; a guess stays as it was placed, and
        // hidden until the last one is in.
        assert!(!act(&mut game, "a", Action::Place(100)));
        assert!(act(&mut game, "b", Action::Place(100)));
        assert!(!act(&mut game, "b", Action::Place(101)));
        assert_eq!(game.awaited(), [2]);
        assert_eq!(game.public().marks[0].cell, None);
        assert!(act(&mut game, "c", Action::Place(103)));
        assert_eq!(game.phase, Phase::SecondClue);
        assert_eq!(game.public().marks[0].cell, Some(100));
        assert!(act(&mut game, "a", Action::Clue(None)));
        // The second guess goes somewhere else.
        assert!(!act(&mut game, "b", Action::Place(100)));
        assert!(act(&mut game, "b", Action::Place(101)));
        assert!(act(&mut game, "c", Action::Place(102)));
        assert_eq!(game.phase, Phase::Reveal);
        assert!(!act(&mut game, "b", Action::Target(101)));
        assert!(act(&mut game, "a", Action::Target(100)));
        // b: the colour and next to it. c: three and two steps away.
        assert_eq!(game.gains(), [2, 5, 1]);
        assert_eq!(game.phase, Phase::Result);
        assert!(act(&mut game, "c", Action::Next));
        assert_eq!((game.phase, game.giver), (Phase::FirstClue, 1));
        assert_eq!(
            game.players.iter().map(|p| p.points).collect::<Vec<_>>(),
            [2, 5, 1]
        );
    }

    #[test]
    fn everyone_gives_clues_as_often_and_then_it_ends() {
        let mut game = started(&["a", "b", "c"], 2);
        let mut givers = vec![];
        while game.phase != Phase::Final {
            givers.push(game.giver);
            assert!(act(&mut game, "b", Action::Skip));
        }
        assert_eq!(givers, [0, 1, 2, 0, 1, 2]);
        assert!(act(&mut game, "c", Action::Again));
        assert_eq!((game.phase, game.count()), (Phase::Lobby, 3));
        // The last clue giver's place may be gone before the next start.
        assert!(act(&mut game, "a", Action::Leave));
        assert!(act(&mut game, "b", Action::Start { turns: 1 }));
    }

    #[test]
    fn people_come_and_go() {
        let mut game = started(&["a", "b", "c"], 1);
        act(&mut game, "a", say("sea"));
        // Joining during a round waits for the next one.
        assert!(act(&mut game, "d", Action::Join));
        assert_eq!(game.awaited(), [1, 2]);
        act(&mut game, "b", Action::Place(1));
        // Nobody waits for someone who hung up.
        assert!(game.retain(|user| user != "c"));
        assert_eq!(game.phase, Phase::SecondClue);
        // The round ends with the one who knows the colour.
        assert!(act(&mut game, "a", Action::Leave));
        assert_eq!(
            (game.phase, game.giver, game.round),
            (Phase::FirstClue, 1, 2)
        );
        act(&mut game, "b", say("moss"));
        assert_eq!(game.awaited(), [3]);
        // Back with the points they had, from the next round on.
        assert!(act(&mut game, "c", Action::Join));
        assert_eq!(game.players.len(), 4);
        assert_eq!(game.awaited(), [3]);
        // Not enough players left.
        assert!(game.retain(|user| user == "d"));
        assert_eq!(game.phase, Phase::Final);
        assert!(act(&mut game, "d", Action::Leave));
        assert_eq!(game.phase, Phase::Closed);
    }

    #[test]
    fn late_moves_and_nonsense_change_nothing() {
        let mut game = started(&["a", "b"], 1);
        let late = Move {
            game: game.id,
            round: game.round,
            phase: Phase::Lobby,
            action: Action::Start { turns: 3 },
        };
        assert!(!game.apply("a", &late));
        assert!(!act(&mut game, "stranger", Action::Skip));
        assert!(!act(&mut game, "a", say("two\u{202e}x")));
        assert!(!act(&mut game, "a", say(&"x".repeat(31))));
        act(&mut game, "a", say("sea"));
        assert!(!act(&mut game, "b", Action::Place(CELLS)));
        let mut broken = game.clone();
        broken.giver = 2;
        assert!(!broken.valid());
        broken = game.clone();
        broken.players[1].user = "a".into();
        assert!(!broken.valid());
    }

    #[test]
    fn everyone_settles_on_the_same_game() {
        let game = started(&["a", "b"], 1);
        let mut later = game.clone();
        later.revision += 1;
        assert!(game.yields_to(&later) && !later.yields_to(&game));
        // A new keeper's word counts, also against its predecessor's.
        let mut taken = game.clone();
        taken.take_over("other".into());
        later.revision += 50;
        assert!(later.yields_to(&taken) && !taken.yields_to(&later));
        // Of two started at once, one wins for everybody, and a running
        // one is never lost to a lobby.
        let (one, two) = (
            Game::new(1, "x".into(), "a".into()),
            Game::new(2, "y".into(), "b".into()),
        );
        assert!(two.yields_to(&one) && !one.yields_to(&two));
        assert!(one.yields_to(&game) && !game.yields_to(&one));
        let mut over = game.clone();
        over.phase = Phase::Closed;
        assert!(over.yields_to(&one) && !one.yields_to(&over));
    }

    /// A long game with sensible and senseless moves, as both apps must play
    /// it: the Android app replays the same file (ColourGameTest.kt). After a
    /// change of the rules, write it anew with UPDATE_GAME_REPLAY=1.
    #[test]
    fn the_recorded_game_still_goes_the_same_way() {
        let mut seed = 20_270_102_u32;
        let mut random = |below: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) % below
        };
        let users = ["@ann:x", "@bo:x", "@cy:x", "@dee:x"];
        let words = [
            "ocean",
            "deep water",
            " moss ",
            "three word clue",
            "näve",
            "",
        ];
        let mut game = Game::new(7, "@ann:x:DEVICE".into(), users[0].into());
        let mut seen = vec![game.phase];
        let mut lines = serde_json::to_string(&game).unwrap() + "\n";
        for step in 0..150 {
            let player = random(4) as usize;
            let sure = random(5) > 0;
            let giver = game.players.get(usize::from(game.giver));
            let action = match (random(24), game.phase) {
                (0, _) => Action::Leave,
                (1..=3, _) => Action::Join,
                (4, _) => Action::Skip,
                (_, Phase::Lobby) => Action::Start {
                    turns: random(5) as u8,
                },
                (5..=8, Phase::FirstClue | Phase::SecondClue) => Action::Clue(None),
                (_, Phase::FirstClue | Phase::SecondClue) => {
                    Action::Clue(Some(words[random(6) as usize].into()))
                }
                (_, Phase::FirstGuess | Phase::SecondGuess) => {
                    Action::Place((208 + random(5) + COLUMNS_U32 * random(3)) as Cell)
                }
                (_, Phase::Reveal) => Action::Target(240 + random(2) as Cell),
                (_, Phase::Result) => Action::Next,
                _ => Action::Again,
            };
            let by_giver = matches!(action, Action::Clue(_) | Action::Target(_)) && sure;
            let user = match giver {
                Some(giver) if by_giver => giver.user.clone(),
                _ => users[player].to_owned(),
            };
            let sent = Move {
                game: game.id,
                round: game.round,
                phase: if random(30) > 0 {
                    game.phase
                } else {
                    Phase::Reveal
                },
                action: if step == 149 { Action::Close } else { action },
            };
            let changed = game.apply(&user, &sent);
            seen.push(game.phase);
            assert!(game.valid());
            let after = changed.then_some(&game);
            let line = serde_json::json!({ "user": user, "move": sent });
            let after = serde_json::to_string(&after).unwrap();
            lines.push_str(&format!("{line}\n{after}\n"));
        }
        for phase in [
            Phase::FirstGuess,
            Phase::SecondGuess,
            Phase::Result,
            Phase::Final,
            Phase::Closed,
        ] {
            assert!(seen.contains(&phase), "{phase:?} never came");
        }
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/colour_game/replay.jsonl");
        if std::env::var_os("UPDATE_GAME_REPLAY").is_some() {
            std::fs::write(path, &lines).unwrap();
        }
        assert!(
            std::fs::read_to_string(path).unwrap_or_default() == lines,
            "the rules play the recorded game differently"
        );
    }
    const COLUMNS_U32: u32 = super::super::board::COLUMNS as u32;
}
