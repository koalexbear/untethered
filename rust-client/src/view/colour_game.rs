//! The colour game on the call's stage (colour_game.rs): who plays and their
//! points, what happens now with the buttons for it, and the board.
use super::icons::{Icon, icon, icon_button};
use super::text_field::edit_input;
use super::{BOLD, El, Msg, Room, input_style, nav, primary, surface};
use crate::colour_game::{
    CLUE, GameMsg, NAME, Table,
    board::{CELLS, COLUMNS, Cell, ROWS, colour, distance, name},
    rules::{Action, Game, Phase, clue},
};
use crate::desktop_call::ActiveCall;
use crate::palette::pal;
use crate::qa_layout::tag;
use iced::{
    Alignment::Center,
    Border, Color, Event, Fill, Font, Point, Rectangle, Renderer, Size, Theme, mouse,
    widget::{
        Column, Row, Space, button, canvas, canvas::Path, canvas::Stroke, column, container, row,
        scrollable, text, tooltip,
    },
};
use uuid::Uuid;

/// Dark and light together read on any of the board's colours.
const INK: Color = Color::from_rgb(0.07, 0.07, 0.09);

fn paint(cell: Cell) -> Color {
    let [r, g, b] = colour(cell);
    Color::from_rgb8(r, g, b)
}

/// The short sign of each player's guesses: their initial, numbered where
/// two share it.
fn signs(names: &[String]) -> Vec<String> {
    let first = |name: &String| {
        name.chars()
            .find(|c| c.is_alphanumeric())
            .map_or_else(|| "?".to_owned(), |c| c.to_uppercase().collect())
    };
    let initials: Vec<String> = names.iter().map(first).collect();
    (0..initials.len())
        .map(|i| {
            let same = |range: std::ops::Range<usize>| {
                range.filter(|&j| initials[j] == initials[i]).count()
            };
            if same(0..initials.len()) > 1 {
                format!("{}{}", initials[i], same(0..i) + 1)
            } else {
                initials[i].clone()
            }
        })
        .collect()
}

/// "Ann", "Ann and Bo", "Ann, Bo and Cy".
fn list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn plural(count: u16, one: &str) -> String {
    format!("{count} {one}{}", if count == 1 { "" } else { "s" })
}

struct Scene<'a> {
    id: Uuid,
    call: &'a ActiveCall,
    table: &'a Table,
    game: &'a Game,
    /// Us, while we play.
    me: Option<usize>,
    names: Vec<String>,
    /// The same on everyone's board, ours from our name too.
    signs: Vec<String>,
}

/// The game in place of the stage's tiles, while it's open.
pub(super) fn stage(call: &ActiveCall, room: &Room) -> Option<El<'static>> {
    if !call.game_view.open {
        return None;
    }
    let table = call.game.table();
    let scene = Scene::new(call, room, &table)?;
    let body = match scene.game.phase {
        Phase::Lobby => scene.lobby(),
        Phase::Final => scene.standings(),
        _ => scene.board(),
    };
    Some(
        column![scene.header(), scene.players(), body]
            .spacing(8)
            .width(Fill)
            .height(Fill)
            .into(),
    )
}

/// Above the tiles: someone invites the call to a game.
pub(super) fn invitation(call: &ActiveCall, room: &Room) -> Option<El<'static>> {
    let view = &call.game_view;
    let table = call.game.table();
    let scene = Scene::new(call, room, &table)?;
    if view.open || scene.me.is_some() || view.dismissed == Some(scene.game.id) {
        return None;
    }
    let names: Vec<&str> = scene.names.iter().map(String::as_str).collect();
    let who = if scene.game.phase == Phase::Lobby {
        format!("{} invited everyone to {NAME}", names.first()?)
    } else {
        format!("{NAME} is going on in this call")
    };
    let line = row![
        icon(Icon::Dice, 20., pal().text_strong),
        text(who).size(14).color(pal().text_strong).width(Fill),
        scene.small("game-not-now", "Not now", GameMsg::Dismiss),
        scene.main("game-look", "Have a look", Some(GameMsg::Open(true))),
    ]
    .spacing(10)
    .align_y(Center);
    Some(tag(
        "game-invitation",
        "",
        "",
        container(line)
            .padding([8, 12])
            .width(Fill)
            .style(|_| surface(pal().bg_secondary_alt, 8.)),
    ))
}

/// What the control bar's game button says and does: its state, tooltip and
/// action.
pub(super) fn control(call: &ActiveCall) -> (&'static str, &'static str, Option<Msg>) {
    let table = call.game.table();
    let open = |open| Some(Msg::Game(call.id, GameMsg::Open(open)));
    match table.game() {
        Some(_) if call.game_view.open => ("on", "Hide Tint Hint", open(false)),
        Some(_) => ("waiting", "Show Tint Hint", open(true)),
        None if table.connected() => ("off", "Play Tint Hint", open(true)),
        None => ("off", "Play Tint Hint", None),
    }
}

impl<'a> Scene<'a> {
    fn new(call: &'a ActiveCall, room: &Room, table: &'a Table) -> Option<Self> {
        let game = table.game()?;
        let real: Vec<String> = game
            .players
            .iter()
            .map(|p| room.display(&p.user).to_owned())
            .collect();
        let signs = signs(&real);
        let mut names = real;
        if let Some(me) = game.player(table.user()) {
            names[me] = "You".to_owned();
        }
        Some(Self {
            id: call.id,
            call,
            table,
            game,
            me: game.active(table.user()),
            names,
            signs,
        })
    }
    fn msg(&self, msg: GameMsg) -> Msg {
        Msg::Game(self.id, msg)
    }
    fn act(&self, action: Action) -> GameMsg {
        GameMsg::Move(action)
    }
    /// The button for what comes next.
    fn main(
        &self,
        name: &'static str,
        label: impl text::IntoFragment<'static>,
        msg: Option<GameMsg>,
    ) -> El<'static> {
        let control = button(text(label).size(14).font(BOLD))
            .padding([8, 14])
            .style(primary)
            .on_press_maybe(msg.map(|m| self.msg(m)));
        tag(name, "", "", control)
    }
    fn small(&self, name: &'static str, label: &'static str, msg: GameMsg) -> El<'static> {
        let control = button(text(label).size(13))
            .padding([8, 10])
            .style(nav(false))
            .on_press(self.msg(msg));
        tag(name, "", "", control)
    }

    fn header(&self) -> El<'static> {
        let game = self.game;
        let about = match game.phase {
            Phase::Lobby => "A colour guessing game".to_owned(),
            Phase::Final => "The game is over".to_owned(),
            _ => format!("Round {} of {}", game.round, self.rounds()),
        };
        let mut line = row![
            icon(Icon::Dice, 20., pal().text_strong),
            text(NAME).size(16).font(BOLD).color(pal().text_strong),
            text(about).size(13).color(pal().text_secondary),
            Space::new().width(Fill),
        ]
        .spacing(8)
        .align_y(Center);
        line = line.push(match self.me {
            Some(_) => self.small("game-leave", "Leave game", self.act(Action::Leave)),
            None => self.small("game-join", "Join", self.act(Action::Join)),
        });
        line.push(tag(
            "game-hide",
            "",
            "Hide",
            icon_button(
                Icon::Close,
                "Hide the Game",
                false,
                Some(self.msg(GameMsg::Open(false))),
                tooltip::Position::Bottom,
            ),
        ))
        .into()
    }

    /// How many rounds there will be, as it stands.
    fn rounds(&self) -> u16 {
        let left: u16 = self
            .game
            .players
            .iter()
            .filter(|p| !p.away)
            .map(|p| u16::from(self.game.turns.saturating_sub(p.given)))
            .sum();
        self.game.round + left
    }

    fn players(&self) -> El<'static> {
        let game = self.game;
        let gains = game.gains();
        let awaited = game.awaited();
        let signs = &self.signs;
        let chips = game.players.iter().enumerate().map(|(i, p)| {
            let out = p.away || game.phase.playing() && p.since > game.round;
            let color = if out {
                pal().text_muted
            } else {
                pal().text_strong
            };
            let mut chip = row![
                sign(&signs[i]),
                text(self.names[i].clone()).size(13).color(color),
            ]
            .spacing(6)
            .align_y(Center);
            if game.phase != Phase::Lobby {
                chip = chip.push(
                    text(p.points.to_string())
                        .size(13)
                        .font(BOLD)
                        .color(pal().text_secondary),
                );
            }
            let (state, note): (_, El) = if p.away {
                ("away", small("left"))
            } else if out {
                ("next", small("from the next round"))
            } else if game.phase == Phase::Result {
                let gained = format!("+{}", gains[i]);
                (
                    "gained",
                    text(gained)
                        .size(13)
                        .font(BOLD)
                        .color(pal().text_positive)
                        .into(),
                )
            } else if game.gives(i) {
                ("gives", icon(Icon::Pencil, 14., pal().text_secondary))
            } else if game.phase.guess().is_some() && !awaited.contains(&i) {
                ("placed", icon(Icon::Check, 14., pal().text_positive))
            } else {
                ("", Space::new().into())
            };
            let about = match state {
                "gives" => "Gives the clues",
                "placed" => "Has guessed",
                _ => "",
            };
            tag(
                format!("game-player:{}", p.user),
                state,
                about,
                container(chip.push(note))
                    .padding([4, 8])
                    .style(|_| surface(pal().bg_secondary_alt, 14.)),
            )
        });
        Row::with_children(chips).spacing(6).wrap().into()
    }

    fn lobby(&self) -> El<'static> {
        let enough = self.game.count() > 1;
        let line = |s: &'static str| text(s).size(14).color(pal().text_normal);
        let mut card = column![
            text("How it goes")
                .size(18)
                .font(BOLD)
                .color(pal().text_strong),
            line(
                "One of you secretly gets a colour and gives a clue of one word, such as “ocean”. \
                 Everyone else guesses which colour on the board it is."
            ),
            line("Then comes a second clue of one or two words, and a second guess somewhere else."),
            line(
                "The very colour is worth 3 points, one right next to it 2, and one a step further 1. \
                 The clue giver gets a point for every guess that is at most a step away."
            ),
            line("Clues don’t name colours, and don’t say where on the board to look."),
        ]
        .spacing(10);
        card = card.push(if self.me.is_none() {
            row![
                self.main(
                    "game-join-in",
                    "Join the game",
                    Some(self.act(Action::Join))
                ),
                small(if enough {
                    "It hasn’t started yet."
                } else {
                    "It takes at least two players."
                }),
            ]
            .spacing(12)
            .align_y(Center)
        } else {
            let start = |turns| enough.then(|| self.act(Action::Start { turns }));
            row![
                self.main("game-start-1", "Start, one turn each", start(1)),
                self.main("game-start-2", "Start, two turns each", start(2)),
                small(if enough {
                    "Others can join later, too."
                } else {
                    "Waiting for someone to join…"
                }),
            ]
            .spacing(12)
            .align_y(Center)
        });
        container(scrollable(
            container(card)
                .padding(24)
                .max_width(620)
                .style(|_| surface(pal().bg_secondary_alt, 10.)),
        ))
        .center(Fill)
        .into()
    }

    fn standings(&self) -> El<'static> {
        let players = &self.game.players;
        let mut order: Vec<usize> = (0..players.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(players[i].points));
        let best = players.iter().map(|p| p.points).max().unwrap_or(0);
        let first: Vec<usize> = (order.iter().copied())
            .filter(|&i| players[i].points == best)
            .collect();
        let points = plural(best, "point");
        let headline = match &first[..] {
            // Two players are one team: each scores through the other.
            _ if players.len() == 2 => format!(
                "Together you got {}",
                plural(players.iter().map(|p| p.points).sum(), "point")
            ),
            [one] if Some(*one) == self.me => format!("You win with {points}"),
            [one] => format!("{} wins with {points}", self.names[*one]),
            tied => {
                let names: Vec<&str> = tied.iter().map(|&i| self.names[i].as_str()).collect();
                format!("{} share first place with {points}", list(&names))
            }
        };
        let rows = order.iter().map(|&i| {
            row![
                text(self.names[i].clone())
                    .size(15)
                    .color(pal().text_normal)
                    .width(Fill),
                text(players[i].points.to_string())
                    .size(15)
                    .font(BOLD)
                    .color(pal().text_strong),
            ]
            .into()
        });
        let mut card = column![
            text(headline).size(20).font(BOLD).color(pal().text_strong),
            Column::with_children(rows).spacing(6),
        ]
        .spacing(16);
        if self.me.is_some() {
            card = card.push(
                row![
                    self.main("game-again", "Play again", Some(self.act(Action::Again))),
                    self.small("game-close", "Close the game", self.act(Action::Close)),
                ]
                .spacing(8),
            );
        }
        container(scrollable(
            container(tag("game-standings", "", "", card))
                .padding(24)
                .width(420)
                .style(|_| surface(pal().bg_secondary_alt, 10.)),
        ))
        .center(Fill)
        .into()
    }

    /// A round: what happens now, over the board.
    fn board(&self) -> El<'static> {
        let game = self.game;
        let hand = &self.table.hand;
        let guess = game.phase.guess();
        let gives = self.me.is_some_and(|me| game.gives(me));
        let turn = guess.filter(|&g| {
            self.me
                .is_some_and(|me| game.guesses(me) && game.mark(me, g).is_none())
                && hand.guesses[usize::from(g)].is_none()
        });
        let signs = &self.signs;
        let mut marks: Vec<(Cell, String)> = Vec::new();
        for m in &game.marks {
            let own = Some(usize::from(m.player)) == self.me;
            // Ours shows at once; the others' once everyone has guessed.
            let cell = m.cell.filter(|_| own || guess != Some(m.guess));
            let ours = hand.guesses[usize::from(m.guess)].filter(|_| own);
            if let Some(cell) = cell.or(ours) {
                marks.push((cell, signs[usize::from(m.player)].clone()));
            }
        }
        let board = Board {
            id: self.id,
            picks: turn.is_some(),
            used: turn.and(self.used()),
            pick: self.pick().filter(|_| turn.is_some()),
            marks,
            target: game.target.or(hand.target.filter(|_| gives)),
            card: if gives && game.phase == Phase::FirstClue {
                hand.card.clone()
            } else {
                Vec::new()
            },
            frame: game.target.is_some(),
        };
        let state = if turn.is_some() { "pick" } else { "" };
        column![
            container(self.prompt(gives, turn.is_some()))
                .padding([10, 12])
                .width(Fill)
                .style(|_| surface(pal().bg_secondary_alt, 8.)),
            tag(
                "game-board",
                state,
                "",
                canvas(board).width(Fill).height(Fill)
            ),
        ]
        .spacing(8)
        .width(Fill)
        .height(Fill)
        .into()
    }

    /// Our first guess of this round, which the second can't repeat.
    fn used(&self) -> Option<Cell> {
        let placed = self.me.and_then(|me| self.game.mark(me, 0)?.cell);
        placed.or(self.table.hand.guesses[0])
    }

    /// The colour we picked on the board.
    fn pick(&self) -> Option<Cell> {
        let pick = self.call.game_view.pick;
        pick.filter(|_| pick != self.used())
    }

    /// The clues so far, for those who look at the board only now.
    fn clues(&self) -> Vec<String> {
        let said = |c: &Option<String>| match c {
            Some(words) => format!("“{words}”"),
            None => "said out loud".to_owned(),
        };
        self.game.clues.iter().map(said).collect()
    }

    fn prompt(&self, gives: bool, turn: bool) -> El<'static> {
        let game = self.game;
        let hand = &self.table.hand;
        let plays = self.me.is_some();
        let giver = self.names[usize::from(game.giver)].clone();
        let clues = self.clues();
        let skip = |label| self.small("game-skip", label, self.act(Action::Skip));
        let mut controls = row![].spacing(8).align_y(Center);
        let (headline, detail) = match game.phase {
            Phase::FirstClue | Phase::SecondClue if gives => {
                let first = game.phase == Phase::FirstClue;
                if first {
                    for (i, &cell) in hand.card.iter().enumerate() {
                        controls = controls.push(self.swatch(i, cell));
                    }
                }
                match hand.target {
                    Some(target) => {
                        controls = controls.push(self.clue_field(u8::from(!first)));
                        if first {
                            (
                                format!("Your colour is {}", name(target)),
                                "Give a clue of one word. Don’t name a colour.".to_owned(),
                            )
                        } else {
                            (
                                "Second clue: one or two words".to_owned(),
                                format!(
                                    "Your colour is {}. First clue: {}",
                                    name(target),
                                    clues[0]
                                ),
                            )
                        }
                    }
                    None if first => (
                        "Pick a colour to give clues for".to_owned(),
                        "Only you can see these four.".to_owned(),
                    ),
                    None => {
                        controls = controls.push(skip("Skip this round"));
                        (
                            "You’re giving the clues on another device".to_owned(),
                            "Only that one knows the colour.".to_owned(),
                        )
                    }
                }
            }
            Phase::FirstClue | Phase::SecondClue => {
                if plays {
                    controls = controls.push(skip("Skip this round"));
                }
                (
                    format!("{giver} is thinking of a clue…"),
                    clues
                        .first()
                        .map_or_else(String::new, |c| format!("First clue: {c}")),
                )
            }
            Phase::FirstGuess | Phase::SecondGuess => {
                let clue = clues.last().cloned().unwrap_or_default();
                let headline = if game.clues.last().is_some_and(Option::is_some) {
                    clue
                } else if gives {
                    "You said the clue out loud".to_owned()
                } else {
                    format!("{giver} said the clue out loud")
                };
                let before = if clues.len() > 1 {
                    format!(" First clue: {}.", clues[0])
                } else {
                    String::new()
                };
                if turn {
                    let pick = self.pick();
                    if let Some(cell) = pick {
                        controls = controls.push(patch(cell, 44., 32.));
                    }
                    controls = controls.push(self.main(
                        "game-place",
                        pick.map_or_else(
                            || "Guess".to_owned(),
                            |cell| format!("Guess {}", name(cell)),
                        ),
                        pick.map(|_| GameMsg::Place),
                    ));
                    let ask = if game.phase == Phase::FirstGuess {
                        "Click the colour you think it is."
                    } else {
                        "Guess again, somewhere else."
                    };
                    (headline, format!("{ask}{before}"))
                } else {
                    let awaited: Vec<&str> = game
                        .awaited()
                        .into_iter()
                        .filter(|i| Some(*i) != self.me)
                        .map(|i| self.names[i].as_str())
                        .collect();
                    if plays && !awaited.is_empty() {
                        controls = controls.push(skip("Don’t wait"));
                    }
                    (headline, format!("Waiting for {}.{before}", list(&awaited)))
                }
            }
            Phase::Result => {
                let target = game.target.unwrap_or_default();
                controls = controls.push(patch(target, 44., 32.));
                if plays {
                    controls = controls.push(self.main(
                        "game-next",
                        if self.rounds() > game.round {
                            "Next round"
                        } else {
                            "See who won"
                        },
                        Some(self.act(Action::Next)),
                    ));
                }
                let gained = self.me.map(|me| game.gains()[me]);
                let clues = list(&clues.iter().map(String::as_str).collect::<Vec<_>>());
                (
                    format!("It was {}", name(target)),
                    match gained {
                        Some(points) => {
                            format!("You got {}. Clues: {clues}", plural(points, "point"))
                        }
                        None => format!("Clues: {clues}"),
                    },
                )
            }
            _ => {
                if plays {
                    controls = controls.push(skip("Skip this round"));
                }
                (format!("Waiting for {giver}’s colour…"), String::new())
            }
        };
        let words = column![
            text(headline).size(18).font(BOLD).color(pal().text_strong),
            text(detail).size(13).color(pal().text_secondary),
        ]
        .spacing(2);
        row![tag("game-prompt", "", "", words), controls]
            .spacing(16)
            .align_y(Center)
            .wrap()
            .vertical_spacing(8)
            .into()
    }

    /// One of the clue giver's four colours.
    fn swatch(&self, i: usize, cell: Cell) -> El<'static> {
        let chosen = self.table.hand.target == Some(cell);
        let color = paint(cell);
        let control = button(Space::new().width(44).height(28))
            .padding(3)
            .style(move |_, status| button::Style {
                background: Some(color.into()),
                border: Border {
                    color: if chosen {
                        pal().text_strong
                    } else if status == button::Status::Hovered {
                        pal().text_secondary
                    } else {
                        pal().bg_secondary_alt
                    },
                    width: 3.,
                    radius: 6.0.into(),
                },
                ..Default::default()
            })
            .on_press(self.msg(GameMsg::Choose(cell)));
        tag(
            format!("game-card-{i}"),
            if chosen { "on" } else { "off" },
            name(cell),
            control,
        )
    }

    fn clue_field(&self, which: u8) -> El<'static> {
        let words = &self.call.game_view.clue;
        let fits = clue(words, which).is_some();
        let tell = GameMsg::Tell { aloud: false };
        let id = self.id;
        let field = edit_input(
            if which == 0 {
                "One word"
            } else {
                "One or two words"
            },
            words,
        )
        .id(CLUE)
        .size(15)
        .width(170)
        .padding([7, 10])
        .style(input_style)
        .on_input(move |words| Msg::Game(id, GameMsg::Clue(words)))
        .on_submit_maybe(fits.then(|| self.msg(tell.clone())));
        row![
            tag(CLUE, "", "", field),
            self.main("game-tell", "Give clue", fits.then_some(tell)),
            self.small(
                "game-aloud",
                "I said it out loud",
                GameMsg::Tell { aloud: true }
            ),
        ]
        .spacing(8)
        .align_y(Center)
        .into()
    }
}

fn small(words: &'static str) -> El<'static> {
    text(words).size(12).color(pal().text_muted).into()
}

/// A player's sign as on the board.
fn sign(letters: &str) -> El<'static> {
    container(text(letters.to_owned()).size(11).font(BOLD).color(INK))
        .center(20)
        .style(|_| surface(Color::WHITE, 10.))
        .into()
}

fn patch(cell: Cell, width: f32, height: f32) -> El<'static> {
    let color = paint(cell);
    container(Space::new())
        .width(width)
        .height(height)
        .style(move |_| surface(color, 6.))
        .into()
}

struct Board {
    id: Uuid,
    /// Whether a click picks a colour.
    picks: bool,
    /// Except this one, our first guess.
    used: Option<Cell>,
    pick: Option<Cell>,
    /// Where guesses are, each with its player's sign.
    marks: Vec<(Cell, String)>,
    target: Option<Cell>,
    card: Vec<Cell>,
    /// Show what scores, around the target.
    frame: bool,
}

#[derive(Default)]
struct BoardState {
    colours: canvas::Cache,
    hover: Option<Cell>,
}

/// Where the cells are: as large as fits, with the rows' letters to their
/// left and the columns' numbers above.
#[derive(Clone, Copy)]
struct Grid {
    at: Point,
    cell: f32,
}
impl Grid {
    fn new(size: Size) -> Self {
        let (across, down) = (f32::from(COLUMNS) + 1., f32::from(ROWS) + 1.);
        let cell = (size.width / across).min(size.height / down).max(1.);
        Self {
            at: Point::new(
                (size.width - across * cell) / 2. + cell,
                (size.height - down * cell) / 2. + cell,
            ),
            cell,
        }
    }
    fn rect(self, cell: Cell) -> Rectangle {
        let (x, y) = (f32::from(cell % COLUMNS), f32::from(cell / COLUMNS));
        Rectangle::new(
            Point::new(self.at.x + x * self.cell, self.at.y + y * self.cell),
            Size::new(self.cell, self.cell),
        )
    }
    fn hit(self, at: Point) -> Option<Cell> {
        let (x, y) = (
            ((at.x - self.at.x) / self.cell).floor(),
            ((at.y - self.at.y) / self.cell).floor(),
        );
        let inside = (0. ..f32::from(COLUMNS)).contains(&x) && (0. ..f32::from(ROWS)).contains(&y);
        inside.then(|| y as Cell * COLUMNS + x as Cell)
    }
}

/// A line that reads on any colour.
fn line(frame: &mut canvas::Frame, path: &Path, width: f32) {
    let stroke = |color, width| {
        Stroke::default()
            .with_color(color)
            .with_width(width)
            .with_line_cap(canvas::LineCap::Round)
    };
    frame.stroke(path, stroke(INK, width + 2.));
    frame.stroke(path, stroke(Color::WHITE, width));
}

impl Board {
    /// The edge around every cell at most `steps` from the target. It stays
    /// open at the board's sides, where it goes on at the other one.
    fn edge(&self, grid: Grid, target: Cell, steps: u16) -> Path {
        let inside = |cell: Cell| distance(cell, target) <= steps;
        Path::new(|b| {
            for cell in (0..CELLS).filter(|&c| inside(c)) {
                let r = grid.rect(cell);
                let (left, right) = (r.x, r.x + r.width);
                let (top, bottom) = (r.y, r.y + r.height);
                let first = cell - cell % COLUMNS;
                let beside = |by: u16| first + (cell % COLUMNS + by) % COLUMNS;
                let mut side = |from: (f32, f32), to: (f32, f32)| {
                    b.move_to(from.into());
                    b.line_to(to.into());
                };
                if cell < COLUMNS || !inside(cell - COLUMNS) {
                    side((left, top), (right, top));
                }
                if cell + COLUMNS >= CELLS || !inside(cell + COLUMNS) {
                    side((left, bottom), (right, bottom));
                }
                if !inside(beside(COLUMNS - 1)) {
                    side((left, top), (left, bottom));
                }
                if !inside(beside(1)) {
                    side((right, top), (right, bottom));
                }
            }
        })
    }
}

impl canvas::Program<Msg> for Board {
    type State = BoardState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Msg>> {
        let under = cursor
            .position_in(bounds)
            .filter(|_| self.picks)
            .and_then(|at| Grid::new(bounds.size()).hit(at))
            .filter(|cell| self.used != Some(*cell));
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let pick = Msg::Game(self.id, GameMsg::Pick(under?));
                Some(canvas::Action::publish(pick).and_capture())
            }
            Event::Mouse(_) if state.hover != under => {
                state.hover = under;
                Some(canvas::Action::request_redraw())
            }
            _ => None,
        }
    }

    fn mouse_interaction(
        &self,
        _: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        let over = |at| {
            let cell = Grid::new(bounds.size()).hit(at);
            cell.is_some() && cell != self.used
        };
        if self.picks && cursor.position_in(bounds).is_some_and(over) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::None
        }
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let grid = Grid::new(bounds.size());
        let colours = state.colours.draw(renderer, bounds.size(), |frame| {
            for cell in 0..CELLS {
                let r = grid.rect(cell);
                frame.fill_rectangle(
                    Point::new(r.x + 0.5, r.y + 0.5),
                    Size::new(r.width - 1., r.height - 1.),
                    paint(cell),
                );
            }
        });
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let label = |frame: &mut canvas::Frame, words: String, at: Point, size, color, font| {
            frame.fill_text(canvas::Text {
                content: words,
                position: at,
                color,
                size: iced::Pixels(size),
                font,
                align_x: iced::advanced::text::Alignment::Center,
                align_y: iced::alignment::Vertical::Center,
                ..canvas::Text::default()
            });
        };
        let half = grid.cell / 2.;
        let small = (grid.cell * 0.42).clamp(7., 12.);
        // Two digits don't fit above every column of a small board.
        let every = if grid.cell < 12. { 5 } else { 1 };
        for column in (0..COLUMNS).filter(|c| (c + 1) % every == 0) {
            let at = Point::new(grid.rect(column).center_x(), grid.at.y - half);
            let number = (column + 1).to_string();
            label(
                &mut frame,
                number,
                at,
                small,
                pal().text_muted,
                Font::DEFAULT,
            );
        }
        for r in 0..ROWS {
            let at = Point::new(grid.at.x - half, grid.rect(r * COLUMNS).center_y());
            let letter = char::from(b'A' + r as u8).to_string();
            label(
                &mut frame,
                letter,
                at,
                small,
                pal().text_muted,
                Font::DEFAULT,
            );
        }
        let square = |cell| {
            let r = grid.rect(cell);
            Path::rectangle(r.position(), r.size())
        };
        for &cell in &self.card {
            line(&mut frame, &square(cell), 1.5);
        }
        if let Some(cell) = state.hover.filter(|_| self.picks) {
            line(&mut frame, &square(cell), 1.5);
        }
        if let Some(cell) = self.pick {
            line(&mut frame, &square(cell), 3.);
        }
        if let Some(target) = self.target {
            if self.frame {
                line(&mut frame, &self.edge(grid, target, 2), 1.);
                line(&mut frame, &self.edge(grid, target, 1), 2.);
            }
            line(&mut frame, &square(target), 3.);
        }
        for (i, (cell, letters)) in self.marks.iter().enumerate() {
            // Guesses on the same colour stand side by side.
            let same = |range: &[(Cell, String)]| range.iter().filter(|(c, _)| c == cell).count();
            let (before, all) = (same(&self.marks[..i]), same(&self.marks));
            let shift = (before as f32 - (all as f32 - 1.) / 2.) * grid.cell * 0.5;
            let center = grid.rect(*cell).center();
            let at = Point::new(center.x + shift, center.y);
            let radius = grid.cell * 0.4;
            frame.fill(&Path::circle(at, radius + 1.5), INK);
            frame.fill(&Path::circle(at, radius), Color::WHITE);
            let size = grid.cell * if letters.len() > 1 { 0.4 } else { 0.52 };
            label(&mut frame, letters.clone(), at, size, INK, BOLD);
        }
        vec![colours, frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_finds_its_colour_at_any_size() {
        for size in [Size::new(844., 420.), Size::new(300., 600.)] {
            let grid = Grid::new(size);
            for cell in [0, 29, 225, 450, 479] {
                let rect = grid.rect(cell);
                assert_eq!(grid.hit(rect.center()), Some(cell));
                assert!(rect.x + rect.width <= size.width + 0.01);
                assert!(rect.y + rect.height <= size.height + 0.01);
            }
            assert_eq!(grid.hit(Point::new(grid.at.x - 2., grid.at.y + 2.)), None);
        }
    }

    #[test]
    fn names_and_signs_tell_players_apart() {
        let names = ["Ann", "Bo", "anton", "…"].map(str::to_owned);
        assert_eq!(signs(&names), ["A1", "B", "A2", "?"]);
        assert_eq!(list(&["Ann", "Bo", "Cy"]), "Ann, Bo and Cy");
        assert_eq!(list(&["Ann"]), "Ann");
    }
}
