//! Keeps a scrolled-up timeline still as it changes below what's shown, as
//! Discord does. The live timeline is anchored at the bottom: Iced counts
//! its offset from the newest message, so new messages, pictures that
//! finish loading and anything else growing under the view would push the
//! messages you're reading up by its height.
//!
//! While the timeline is away from its newest message, [`Anchored`]
//! remembers the top row showing (a container with an id: each message row
//! has `post-…`) and how far below the view's top it starts. After each
//! layout it scrolls the timeline so that row is back where it was. It
//! takes a new look whenever the timeline scrolls, so the wheel, the
//! scrollbar, Page Up/Down and the app's own scrolling (Jump to present,
//! going back to a remembered place) move the row it keeps. At the newest
//! message it keeps nothing, so new messages show as they arrive.
use iced::advanced::layout;
use iced::advanced::mouse;
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::widget::operation::Scrollable;
use iced::advanced::widget::operation::scrollable::AbsoluteOffset;
use iced::advanced::widget::tree::{self, Tree};
use iced::advanced::widget::{Id, Operation};
use iced::advanced::{Clipboard, Layout, Shell, Widget};
use iced::{Element, Event, Length, Rectangle, Size, Theme, Vector};

type Renderer = iced::Renderer;

/// `scrollable`, the bottom-anchored scrollable with id `timeline`, kept
/// still while scrolled up when `keep` is true. Always wrap it, also when
/// `keep` is false: the wrapper changing would rebuild the scrollable and
/// lose its place.
pub(super) fn keep<'a, Message: 'a>(
    scrollable: impl Into<Element<'a, Message>>,
    timeline: Id,
    keep: bool,
) -> Element<'a, Message> {
    Element::new(Anchored {
        content: scrollable.into(),
        timeline,
        keep,
    })
}

struct Anchored<'a, Message> {
    content: Element<'a, Message>,
    timeline: Id,
    keep: bool,
}

/// A row and how far below the view's top it starts.
#[derive(Clone, Debug, PartialEq)]
struct Place {
    row: Id,
    dy: f32,
}

/// Where the timeline was scrolled to, and how big it and its content were.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Geometry {
    bounds: Rectangle,
    content: f32,
    /// The content's offset at the view's top.
    top: f32,
}

impl Geometry {
    /// Away from the newest message at the bottom.
    fn away(&self) -> bool {
        (self.content - self.bounds.height).max(0.) - self.top > 1.
    }
}

#[derive(Default)]
struct State {
    timeline: Option<Id>,
    /// The row kept in place, while away from the newest message.
    place: Option<Place>,
    /// The geometry when `place` was last looked for: until it changes,
    /// nothing has moved.
    seen: Option<Geometry>,
}

/// Looks at the timeline: its geometry, then (unless that's `unchanged`)
/// the first row showing, or where `wanted` is now.
struct Look<'a> {
    timeline: &'a Id,
    wanted: Option<&'a Id>,
    unchanged: Option<Geometry>,
    geometry: Option<Geometry>,
    /// The timeline's content comes next, and the walk is inside it.
    enter: bool,
    inside: bool,
    /// The last container was a row: what's in it isn't.
    skip: bool,
    done: bool,
    first: Option<Place>,
    found: Option<f32>,
}

impl<'a> Look<'a> {
    fn new(timeline: &'a Id, wanted: Option<&'a Id>, unchanged: Option<Geometry>) -> Self {
        Self {
            timeline,
            wanted,
            unchanged,
            geometry: None,
            enter: false,
            inside: false,
            skip: false,
            done: false,
            first: None,
            found: None,
        }
    }
}

impl Operation for Look<'_> {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        if self.done || std::mem::take(&mut self.skip) {
            return;
        }
        let was = self.inside;
        if std::mem::take(&mut self.enter) {
            if self.geometry.is_some() && self.geometry == self.unchanged {
                self.done = true;
                return;
            }
            self.inside = true;
        }
        operate(self);
        self.inside = was;
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        self.skip = false;
        let (Some(id), Some(g), true) = (id, self.geometry, self.inside) else {
            return;
        };
        // Not a container around all of the content.
        if bounds.height >= g.content - 1. {
            return;
        }
        self.skip = true;
        let dy = bounds.y - g.bounds.y - g.top;
        if let Some(wanted) = self.wanted {
            if wanted == id {
                self.found = Some(dy);
                self.done = true;
            }
        } else if dy + bounds.height > 0. && dy < g.bounds.height {
            self.first = Some(Place {
                row: id.clone(),
                dy,
            });
            self.done = true;
        }
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content: Rectangle,
        translation: Vector,
        _: &mut dyn Scrollable,
    ) {
        self.skip = false;
        if id == Some(self.timeline) && self.geometry.is_none() {
            self.geometry = Some(Geometry {
                bounds,
                content: content.height,
                top: translation.y,
            });
            self.enter = true;
        }
    }
}

/// Scrolls the timeline by `by` (bottom-anchored: positive is up, toward
/// older messages).
struct ScrollBy<'a> {
    timeline: &'a Id,
    by: f32,
    done: bool,
}

impl Operation for ScrollBy<'_> {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        if !self.done {
            operate(self);
        }
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content: Rectangle,
        _: Vector,
        state: &mut dyn Scrollable,
    ) {
        if !self.done && id == Some(self.timeline) {
            state.scroll_by(AbsoluteOffset { x: 0., y: self.by }, bounds, content);
            self.done = true;
        }
    }
}

impl<Message> Anchored<'_, Message> {
    fn look<'b>(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        look: &mut Look<'b>,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, look);
    }

    /// Notes the row to keep, if the timeline moved since the last look.
    fn note(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, fresh: bool) {
        let timeline = self.timeline.clone();
        let state = tree.state.downcast_mut::<State>();
        if state.timeline.as_ref() != Some(&timeline) {
            *state = State {
                timeline: Some(timeline.clone()),
                ..State::default()
            };
        }
        let unchanged = if fresh { None } else { state.seen };
        let mut look = Look::new(&timeline, None, unchanged);
        self.look(tree, layout, renderer, &mut look);
        let state = tree.state.downcast_mut::<State>();
        let Some(g) = look.geometry else {
            state.place = None;
            state.seen = None;
            return;
        };
        if Some(g) == unchanged {
            return;
        }
        state.seen = Some(g);
        state.place = if g.away() { look.first } else { None };
    }
}

impl<Message> Widget<Message, Theme, Renderer> for Anchored<'_, Message> {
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
        if !self.keep {
            return node;
        }
        let state = tree.state.downcast_ref::<State>();
        let place = state
            .place
            .clone()
            .filter(|_| state.timeline.as_ref() == Some(&self.timeline));
        if let Some(place) = place {
            let timeline = self.timeline.clone();
            let mut look = Look::new(&timeline, Some(&place.row), None);
            self.look(tree, Layout::new(&node), renderer, &mut look);
            if let (Some(g), Some(dy)) = (look.geometry, look.found)
                && g.away()
            {
                let shift = dy - place.dy;
                if shift.abs() >= 0.5 {
                    // The row moved down the view by `shift`: scroll down
                    // the content as far, which for a bottom-anchored
                    // scrollable is a smaller offset.
                    let mut scroll = ScrollBy {
                        timeline: &timeline,
                        by: -shift,
                        done: false,
                    };
                    self.content.as_widget_mut().operate(
                        &mut tree.children[0],
                        Layout::new(&node),
                        renderer,
                        &mut scroll,
                    );
                }
                // Keep aiming at the same place: a look now would round
                // it to the pixel, and those roundings would add up.
                let mut look = Look::new(&timeline, None, None);
                look.done = true;
                self.look(tree, Layout::new(&node), renderer, &mut look);
                let state = tree.state.downcast_mut::<State>();
                state.seen = look.geometry;
                return node;
            }
        }
        self.note(tree, Layout::new(&node), renderer, true);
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
        if self.keep {
            self.note(tree, layout, renderer, false);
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
        // Scrolled by the app (Page Up/Down, Jump to present, a place
        // restored): keep the row showing now.
        if self.keep {
            self.note(tree, layout, renderer, false);
        }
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

    fn geometry(content: f32, top: f32) -> Geometry {
        Geometry {
            bounds: Rectangle::new(iced::Point::new(0., 80.), Size::new(800., 700.)),
            content,
            top,
        }
    }

    #[test]
    fn away_from_the_newest_message() {
        // At the bottom: the content's top is its height less the view's.
        assert!(!geometry(3000., 2300.).away());
        assert!(!geometry(3000., 2299.5).away());
        assert!(geometry(3000., 2000.).away());
        // Shorter than the view: nowhere to be away to.
        assert!(!geometry(500., 0.).away());
    }
}
