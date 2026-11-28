//! Selection across messages (ROADMAP M14), as on Discord: press on a
//! message's text and drag, and the selection runs on through every
//! paragraph and message the pointer passes, quotes and code blocks too;
//! Ctrl+C (Cmd+C on macOS) copies their text in order, a line each. A double
//! click takes a word and a drag goes on by words; a triple click takes the
//! paragraph. Dragging near the timeline's top or bottom scrolls it, as a
//! browser does, and a click anywhere else clears the selection.
//!
//! The timeline's content sits in an [`Area`], which holds the selection:
//! where it started and where it ends now, each a place in a paragraph. It
//! finds the paragraphs ([`Part`]s of `view/selectable.rs`) by walking the
//! widget tree, in the order they show, and knows each by the ids of the
//! containers around it (each message row has one) and its place among
//! their paragraphs, so the selection keeps to its messages as new ones
//! arrive and the timeline lays out again. When the text it starts or ends
//! in changes, or that paragraph is no longer shown, the selection ends.
use super::selectable::Part;
use crate::selection::{copied, covered};
use iced::advanced::graphics::text::cosmic_text::Cursor;
use iced::advanced::layout;
use iced::advanced::mouse::{self, click};
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::widget::tree::{self, Tree};
use iced::advanced::widget::{Id, Operation};
use iced::advanced::{Clipboard, Layout, Shell, Widget};
use iced::time::Instant;
use iced::{Element, Event, Length, Point, Rectangle, Size, Theme, Vector, keyboard, window};
use std::any::Any;
use std::hash::{Hash, Hasher};

type Renderer = iced::Renderer;

/// How near the timeline's top or bottom a drag starts scrolling it.
const EDGE: f32 = 32.;
/// Scrolling speed, in pixels a second: this much at the edge, and this
/// much more for each pixel further.
const SPEED: f32 = 240.;
const ACCEL: f32 = 14.;
const MAX_SPEED: f32 = 3000.;

/// `content` with a selection across its paragraphs. `on_copy` puts the
/// selected text on the clipboard; `on_scroll` scrolls the scrollable it's
/// in by that many pixels down its content (negative: up).
pub(super) fn area<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    on_copy: impl Fn(String) -> Message + 'a,
    on_scroll: impl Fn(f32) -> Message + 'a,
) -> Element<'a, Message> {
    Element::new(Area {
        content: content.into(),
        on_copy: Box::new(on_copy),
        on_scroll: Box::new(on_scroll),
    })
}

struct Area<'a, Message> {
    content: Element<'a, Message>,
    on_copy: Box<dyn Fn(String) -> Message + 'a>,
    on_scroll: Box<dyn Fn(f32) -> Message + 'a>,
}

/// A paragraph, by the ids of the containers around it and its place among
/// their paragraphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    path: u64,
    ordinal: u32,
}

/// One end of the selection: a place in a paragraph, as long as its text is
/// the same.
#[derive(Clone, Copy, Debug, PartialEq)]
struct End {
    key: Key,
    fingerprint: u64,
    at: Cursor,
}

/// What a drag extends by: characters after a single click, words after a
/// double click.
#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Char,
    Word,
}

#[derive(Default)]
struct State {
    anchor: Option<End>,
    focus: Option<End>,
    /// After a double click, the word it took: a drag keeps all of it.
    word: Option<(End, End)>,
    dragging: Option<Unit>,
    last_click: Option<mouse::Click>,
    /// The last frame that scrolled while dragging at an edge.
    scrolled: Option<Instant>,
}

impl State {
    fn clear(&mut self) -> bool {
        let had = self.anchor.is_some();
        self.anchor = None;
        self.focus = None;
        self.word = None;
        self.dragging = None;
        self.scrolled = None;
        had
    }
}

/// A paragraph found in the content, in the order they show.
struct Found {
    key: Key,
    fingerprint: u64,
    bounds: Rectangle,
}

/// Where the pointer is among the paragraphs.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Spot {
    /// Over paragraph `.0`, or level with it, at this point in it.
    In(usize, Point),
    Start(usize),
    End(usize),
}

impl Spot {
    fn index(self) -> usize {
        match self {
            Spot::In(i, _) | Spot::Start(i) | Spot::End(i) => i,
        }
    }
}

/// Visits every [`Part`] under a widget, with its key and bounds.
struct Walk<F> {
    /// The ids around the current widget, hashed, and how many paragraphs
    /// so far under the innermost.
    stack: Vec<(u64, u32)>,
    /// A container's id, for the children it traverses next.
    pending: Option<u64>,
    visit: F,
}

impl<F: FnMut(Key, Rectangle, &mut Part) + Send> Operation for Walk<F> {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        match self.pending.take() {
            Some(path) => {
                self.stack.push((path, 0));
                operate(self);
                self.stack.pop();
            }
            None => operate(self),
        }
    }
    fn container(&mut self, id: Option<&Id>, _bounds: Rectangle) {
        self.pending = id.map(|id| {
            let mut hasher = std::hash::DefaultHasher::new();
            self.stack.last().map_or(0, |s| s.0).hash(&mut hasher);
            id.hash(&mut hasher);
            hasher.finish()
        });
    }
    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        _bounds: Rectangle,
        _content_bounds: Rectangle,
        _translation: Vector,
        _state: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        self.pending = None;
    }
    fn text(&mut self, _id: Option<&Id>, _bounds: Rectangle, _text: &str) {
        self.pending = None;
    }
    fn custom(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn Any) {
        self.pending = None;
        let Some(part) = state.downcast_mut::<Part>() else {
            return;
        };
        let Some(top) = self.stack.last_mut() else {
            return;
        };
        let key = Key {
            path: top.0,
            ordinal: top.1,
        };
        top.1 += 1;
        (self.visit)(key, bounds, part);
    }
}

impl<Message> Area<'_, Message> {
    /// Calls `visit` with each paragraph's index, key, bounds and state.
    fn walk(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        mut visit: impl FnMut(usize, Key, Rectangle, &mut Part) + Send,
    ) {
        let mut index = 0;
        let mut walk = Walk {
            stack: vec![(0, 0)],
            pending: None,
            visit: |key, bounds, part: &mut Part| {
                visit(index, key, bounds, part);
                index += 1;
            },
        };
        self.content
            .as_widget_mut()
            .operate(tree, layout, renderer, &mut walk);
    }

    fn found(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer) -> Vec<Found> {
        let mut found = Vec::new();
        self.walk(tree, layout, renderer, |_, key, bounds, part| {
            found.push(Found {
                key,
                fingerprint: part.fingerprint,
                bounds,
            });
        });
        found
    }

    /// Each paragraph's share of the selection; whether any changed.
    fn share(
        &mut self,
        state: &mut State,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
    ) -> bool {
        let found = self.found(tree, layout, renderer);
        let ends = match (state.anchor, state.focus) {
            (Some(a), Some(f)) => match (index(&found, a), index(&found, f)) {
                (Some(i), Some(j)) => Some(((i, a.at), (j, f.at))),
                // Its text changed, or it's no longer shown.
                _ => {
                    state.clear();
                    None
                }
            },
            _ => None,
        };
        let mut changed = false;
        self.walk(tree, layout, renderer, |i, _, _, part| {
            let slice = ends.and_then(|ends| covered(i, ends, part.start(), part.end()));
            if part.slice != slice {
                part.slice = slice;
                changed = true;
            }
        });
        changed
    }

    /// The selection's text, in order.
    fn text(
        &mut self,
        state: &State,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
    ) -> Option<String> {
        let (a, f) = (state.anchor?, state.focus?);
        let found = self.found(tree, layout, renderer);
        let ends = ((index(&found, a)?, a.at), (index(&found, f)?, f.at));
        let mut shares = Vec::new();
        self.walk(tree, layout, renderer, |i, _, _, part| {
            if let Some((from, to)) = covered(i, ends, part.start(), part.end()) {
                shares.push(part.copy(from, to));
            }
        });
        copied(shares)
    }

    /// The place at `spot`, and the word there.
    fn place(
        &mut self,
        spot: Spot,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
    ) -> Option<(usize, End, (End, End))> {
        let (target, point) = match spot {
            Spot::In(i, point) => (i, Some(point)),
            Spot::Start(i) | Spot::End(i) => (i, None),
        };
        let mut out = None;
        self.walk(tree, layout, renderer, |i, key, bounds, part| {
            if i != target {
                return;
            }
            let at = match (spot, point) {
                (_, Some(point)) => part.hit(point, bounds.size()),
                (Spot::Start(_), None) => part.start(),
                _ => part.end(),
            };
            let (a, b) = part.word(at);
            let end = |at| End {
                key,
                fingerprint: part.fingerprint,
                at,
            };
            out = Some((end(at), (end(a), end(b))));
        });
        out.map(|(end, word)| (target, end, word))
    }

    /// Moves the selection's moving end to `position` (in content
    /// coordinates) while dragging.
    fn drag_to(
        &mut self,
        state: &mut State,
        position: Point,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
    ) {
        let (Some(unit), Some(anchor)) = (state.dragging, state.anchor) else {
            return;
        };
        let found = self.found(tree, layout, renderer);
        let origin = state.word.map_or(anchor, |(first, _)| first);
        let Some(from) = index(&found, origin) else {
            state.clear();
            return;
        };
        let Some(spot) = spot(&found, position, Some(from)) else {
            return;
        };
        let Some((i, here, word)) = self.place(spot, tree, layout, renderer) else {
            return;
        };
        match (unit, state.word) {
            (Unit::Word, Some((first, last))) => {
                // By words: from the far end of the first word, past the
                // start or end of the word now under the pointer.
                if (i, word.0.at) < (from, first.at) {
                    state.anchor = Some(last);
                    state.focus = Some(word.0);
                } else if (i, word.1.at) > (from, last.at) {
                    state.anchor = Some(first);
                    state.focus = Some(word.1);
                } else {
                    state.anchor = Some(first);
                    state.focus = Some(last);
                }
            }
            _ => state.focus = Some(here),
        }
    }
}

/// Where `end` is among `found`, if it's there with the same text.
fn index(found: &[Found], end: End) -> Option<usize> {
    found
        .iter()
        .position(|f| f.key == end.key && f.fingerprint == end.fingerprint)
}

/// The paragraph at `point`: the one it's over or level with; between two,
/// the end of the one above when dragging down from `from` or above it, or
/// else the start of the one below.
fn spot(found: &[Found], point: Point, from: Option<usize>) -> Option<Spot> {
    if found.is_empty() {
        return None;
    }
    let local = |f: &Found| Point::new(point.x - f.bounds.x, point.y - f.bounds.y);
    if let Some(i) = found.iter().position(|f| f.bounds.contains(point)) {
        return Some(Spot::In(i, local(&found[i])));
    }
    if let Some(i) = found
        .iter()
        .position(|f| point.y >= f.bounds.y && point.y < f.bounds.y + f.bounds.height)
    {
        return Some(Spot::In(i, local(&found[i])));
    }
    let above = found
        .iter()
        .rposition(|f| f.bounds.y + f.bounds.height <= point.y);
    let below = found.iter().position(|f| f.bounds.y > point.y);
    Some(match (above, below) {
        (Some(a), Some(b)) => {
            if from.is_some_and(|from| from <= a) {
                Spot::End(a)
            } else {
                Spot::Start(b)
            }
        }
        (Some(a), None) => Spot::End(a),
        (None, Some(b)) => Spot::Start(b),
        (None, None) => return None,
    })
}

/// How far to scroll this frame while dragging at `y` (content
/// coordinates) in the visible `viewport`, over `seconds`: negative up.
fn edge_scroll(y: f32, viewport: &Rectangle, seconds: f32) -> f32 {
    let top = viewport.y + EDGE - y;
    let bottom = y - (viewport.y + viewport.height - EDGE);
    let speed = |past: f32| (SPEED + past * ACCEL).min(MAX_SPEED) * seconds;
    if top > 0. {
        -speed(top)
    } else if bottom > 0. {
        speed(bottom)
    } else {
        0.
    }
}

impl<Message> Widget<Message, Theme, Renderer> for Area<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let node = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        // The content may have changed under the selection: share it out
        // again by key, or end it if its ends are gone.
        let (state, children) = (tree.state.downcast_mut::<State>(), &mut tree.children);
        self.share(state, &mut children[0], Layout::new(&node), renderer);
        node
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        // Links, buttons and editors in the timeline answer first.
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        let (state, children) = (tree.state.downcast_mut::<State>(), &mut tree.children);
        let content = &mut children[0];
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = cursor.position_over(layout.bounds());
                let found = self.found(content, layout, renderer);
                let spot = at
                    .filter(|_| !shell.is_event_captured())
                    .and_then(|at| spot(&found, at, None));
                let place = spot.and_then(|spot| {
                    self.place(spot, content, layout, renderer)
                        .map(|p| (spot, p))
                });
                let Some((spot, (_, here, word))) = place else {
                    // A click anywhere else, or on a link or button, ends it.
                    state.last_click = None;
                    if state.clear() {
                        self.share(state, content, layout, renderer);
                        shell.request_redraw();
                    }
                    return;
                };
                let at = at.unwrap_or(Point::ORIGIN);
                let clicked = mouse::Click::new(at, mouse::Button::Left, state.last_click);
                state.last_click = Some(clicked);
                state.scrolled = None;
                match clicked.kind() {
                    click::Kind::Single => {
                        state.anchor = Some(here);
                        state.focus = Some(here);
                        state.word = None;
                        state.dragging = Some(Unit::Char);
                    }
                    click::Kind::Double => {
                        state.anchor = Some(word.0);
                        state.focus = Some(word.1);
                        state.word = Some(word);
                        state.dragging = Some(Unit::Word);
                    }
                    click::Kind::Triple => {
                        // The whole paragraph.
                        let mut ends = (here.at, here.at);
                        self.walk(content, layout, renderer, |j, _, _, part| {
                            if j == spot.index() {
                                ends = (part.start(), part.end());
                            }
                        });
                        let (start, end) = ends;
                        state.anchor = Some(End { at: start, ..here });
                        state.focus = Some(End { at: end, ..here });
                        state.word = None;
                        state.dragging = None;
                    }
                }
                self.share(state, content, layout, renderer);
                // Over text, the press is the selection's; elsewhere (between
                // messages) it may be someone else's too.
                if matches!(spot, Spot::In(i, _) if found[i].bounds.contains(at)) {
                    shell.capture_event();
                }
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.dragging.is_some() => {
                // The scrollable passes the pointer on in content coordinates
                // also while it's outside (levitating).
                let Some(position) = cursor.land().position() else {
                    return;
                };
                self.drag_to(state, position, content, layout, renderer);
                if self.share(state, content, layout, renderer) {
                    shell.request_redraw();
                }
                if edge_scroll(position.y, viewport, 1.) != 0. {
                    // At an edge: scroll each frame until it leaves.
                    shell.request_redraw();
                } else {
                    state.scrolled = None;
                }
            }
            Event::Window(window::Event::RedrawRequested(now)) if state.dragging.is_some() => {
                let Some(position) = cursor.land().position() else {
                    return;
                };
                let seconds = state
                    .scrolled
                    .map_or(1. / 60., |last| (*now - last).as_secs_f32().min(0.1));
                let by = edge_scroll(position.y, viewport, seconds);
                if by == 0. {
                    state.scrolled = None;
                    return;
                }
                if state.scrolled != Some(*now) {
                    state.scrolled = Some(*now);
                    shell.publish((self.on_scroll)(by));
                    // What's under the pointer moved with the content.
                    self.drag_to(state, position, content, layout, renderer);
                    self.share(state, content, layout, renderer);
                }
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.dragging = None;
                state.scrolled = None;
            }
            Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. })
                if modifiers.command()
                    && key.as_ref() == keyboard::Key::Character("c")
                    && !shell.is_event_captured() =>
            {
                if let Some(text) = self.text(state, content, layout, renderer) {
                    shell.publish((self.on_copy)(text));
                    shell.capture_event();
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if tree.state.downcast_ref::<State>().dragging.is_some() {
            return mouse::Interaction::Text;
        }
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(rows: &[(f32, f32)]) -> Vec<Found> {
        rows.iter()
            .enumerate()
            .map(|(i, &(y, height))| Found {
                key: Key {
                    path: 1,
                    ordinal: i as u32,
                },
                fingerprint: 0,
                bounds: Rectangle::new(Point::new(100., y), Size::new(200., height)),
            })
            .collect()
    }

    #[test]
    fn the_pointer_finds_the_paragraph_it_is_over_level_with_or_between() {
        let f = found(&[(0., 20.), (50., 40.), (120., 20.)]);
        assert_eq!(
            spot(&f, Point::new(110., 60.), None),
            Some(Spot::In(1, Point::new(10., 10.)))
        );
        // Level with one, left or right of it: still that one.
        assert_eq!(
            spot(&f, Point::new(400., 125.), None),
            Some(Spot::In(2, Point::new(300., 5.)))
        );
        // Between two: the end of the one above when dragging down to it...
        assert_eq!(
            spot(&f, Point::new(110., 100.), Some(0)),
            Some(Spot::End(1))
        );
        // ...and the start of the one below when dragging up, or pressing.
        assert_eq!(
            spot(&f, Point::new(110., 100.), Some(2)),
            Some(Spot::Start(2))
        );
        assert_eq!(spot(&f, Point::new(110., 100.), None), Some(Spot::Start(2)));
        // Past them all: the first's start, the last's end.
        assert_eq!(
            spot(&f, Point::new(110., -40.), Some(2)),
            Some(Spot::Start(0))
        );
        assert_eq!(
            spot(&f, Point::new(110., 900.), Some(0)),
            Some(Spot::End(2))
        );
        assert_eq!(spot(&[], Point::new(0., 0.), None), None);
    }

    #[test]
    fn a_drag_at_an_edge_scrolls_faster_the_further_past_it() {
        let viewport = Rectangle::new(Point::new(0., 1000.), Size::new(800., 600.));
        assert_eq!(edge_scroll(1300., &viewport, 1.), 0.);
        let near = edge_scroll(1000. + EDGE - 1., &viewport, 1.);
        let past = edge_scroll(900., &viewport, 1.);
        assert!(near < 0. && past < near, "{near} {past}");
        assert!(edge_scroll(1600. - EDGE + 1., &viewport, 1.) > 0.);
        assert_eq!(edge_scroll(-1e6, &viewport, 1.), -MAX_SPEED);
        assert!((edge_scroll(900., &viewport, 0.5) - past / 2.).abs() < 0.01);
    }
}
