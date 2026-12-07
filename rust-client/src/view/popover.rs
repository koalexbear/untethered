//! A popup floating by what opened it, over everything else, as Discord's
//! reaction picker does: below its anchor, or above it when there's no room
//! below, and kept inside the window. A click or scroll outside closes it
//! and does nothing else; inside, it works like any other content.
use super::{El, Msg};
use iced::{
    Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector,
    advanced::{
        Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer,
        widget::{Operation, Tree, tree},
    },
};

/// Space kept between the popup and the window's edges.
const MARGIN: f32 = 8.;
/// Between the popup and its anchor.
const GAP: f32 = 4.;

/// Where the popup goes, relative to its anchor's bounds.
#[derive(Clone, Copy)]
pub(super) enum Place {
    /// Below, from its left edge: under a button.
    Below,
    /// Below a point `inset` in from the anchor's top-right corner and `drop`
    /// down, its right edge there: under a message's hover toolbar, which
    /// sits over the row's top-right corner.
    UnderCorner { inset: f32, drop: f32 },
}

/// `anchor`, with `popup` floating by it while there is one; a click
/// outside the popup publishes `dismiss`.
pub(super) fn popover<'a>(
    anchor: impl Into<El<'a>>,
    popup: Option<El<'a>>,
    place: Place,
    dismiss: Msg,
) -> El<'a> {
    with_preview(anchor, popup, place, dismiss, None)
}

/// A read-only preview next to the popup. It never changes the popup's
/// layout or intercepts input intended for its contents.
pub(super) fn with_preview<'a>(
    anchor: impl Into<El<'a>>,
    popup: Option<El<'a>>,
    place: Place,
    dismiss: Msg,
    preview: Option<El<'a>>,
) -> El<'a> {
    El::new(Popover {
        anchor: anchor.into(),
        popup,
        place,
        dismiss,
        preview,
    })
}

struct Popover<'a> {
    anchor: El<'a>,
    popup: Option<El<'a>>,
    preview: Option<El<'a>>,
    place: Place,
    dismiss: Msg,
}

impl Widget<Msg, Theme, Renderer> for Popover<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::stateless()
    }
    fn children(&self) -> Vec<Tree> {
        std::iter::once(&self.anchor)
            .chain(&self.popup)
            .chain(&self.preview)
            .map(Tree::new)
            .collect()
    }
    fn diff(&self, tree: &mut Tree) {
        // The anchor stays the first child, so it keeps its state when the
        // popup comes and goes.
        let children: Vec<_> = std::iter::once(&self.anchor)
            .chain(&self.popup)
            .chain(&self.preview)
            .collect();
        tree.diff_children(&children);
    }
    fn size(&self) -> Size<Length> {
        self.anchor.as_widget().size()
    }
    fn size_hint(&self) -> Size<Length> {
        self.anchor.as_widget().size_hint()
    }
    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.anchor
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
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
        self.anchor.as_widget().draw(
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
        shell: &mut Shell<'_, Msg>,
        viewport: &Rectangle,
    ) {
        self.anchor.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }
    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.anchor.as_widget().mouse_interaction(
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
        self.anchor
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
    ) -> Option<overlay::Element<'b, Msg, Theme, Renderer>> {
        let (anchor_tree, rest) = tree.children.split_first_mut()?;
        let base = self.anchor.as_widget_mut().overlay(
            anchor_tree,
            layout,
            renderer,
            viewport,
            translation,
        );
        let (Some(popup), Some((popup_tree, rest))) = (self.popup.as_mut(), rest.split_first_mut())
        else {
            return base;
        };
        let floating = overlay::Element::new(Box::new(Floating {
            content: popup,
            tree: popup_tree,
            preview: self.preview.as_mut().zip(rest.first_mut()),
            anchor: layout.bounds() + translation,
            place: self.place,
            dismiss: self.dismiss.clone(),
        }));
        Some(match base {
            Some(base) => overlay::Group::with_children(vec![base, floating]).overlay(),
            None => floating,
        })
    }
}

struct Floating<'a, 'b> {
    content: &'a mut El<'b>,
    tree: &'a mut Tree,
    preview: Option<(&'a mut El<'b>, &'a mut Tree)>,
    anchor: Rectangle,
    place: Place,
    dismiss: Msg,
}

/// The popup's top-left corner for `size`, by `anchor` and inside `window`.
fn position(anchor: Rectangle, place: Place, size: Size, window: Size) -> Point {
    let (x, below, above) = match place {
        Place::Below => (anchor.x, anchor.y + anchor.height + GAP, anchor.y - GAP),
        Place::UnderCorner { inset, drop } => {
            let corner = anchor.y + drop;
            (
                anchor.x + anchor.width - inset - size.width,
                corner + GAP,
                corner - GAP,
            )
        }
    };
    let y = if below + size.height <= window.height - MARGIN {
        below
    } else {
        above - size.height
    };
    Point::new(
        x.min(window.width - MARGIN - size.width).max(MARGIN),
        y.min(window.height - MARGIN - size.height).max(MARGIN),
    )
}

impl overlay::Overlay<Msg, Theme, Renderer> for Floating<'_, '_> {
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        let node = self.content.as_widget_mut().layout(
            self.tree,
            renderer,
            &layout::Limits::new(Size::ZERO, bounds),
        );
        let at = position(self.anchor, self.place, node.size(), bounds);
        let popup = node.move_to(at);
        let popup_bounds = popup.bounds();
        let mut children = vec![popup];
        if let Some((preview, tree)) = &mut self.preview {
            let widget = preview.as_widget_mut();
            let limits = layout::Limits::new(Size::ZERO, bounds);
            let natural = widget.layout(tree, renderer, &limits);
            if let Some(panel) = preview_bounds(popup_bounds, natural.size(), bounds) {
                let node = if panel.size() == natural.size() {
                    natural
                } else {
                    widget.layout(
                        tree,
                        renderer,
                        &layout::Limits::new(Size::ZERO, panel.size()),
                    )
                };
                children.push(node.move_to(panel.position()));
            }
        }
        layout::Node::with_children(bounds, children)
    }
    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Msg>,
    ) {
        let mut children = layout.children();
        let popup = children.next().expect("the popup is laid out");
        if matches!(
            event,
            Event::Window(iced::window::Event::RedrawRequested(_))
        ) && let Some(((preview, tree), panel)) = self.preview.as_mut().zip(children.next())
        {
            preview.as_widget_mut().update(
                tree,
                event,
                panel,
                mouse::Cursor::Unavailable,
                renderer,
                clipboard,
                shell,
                &panel.bounds(),
            );
        }
        let inside = cursor.is_over(popup.bounds());
        if !inside
            && matches!(
                event,
                Event::Mouse(mouse::Event::ButtonPressed(_) | mouse::Event::WheelScrolled { .. })
                    | Event::Touch(iced::touch::Event::FingerPressed { .. })
            )
        {
            shell.publish(self.dismiss.clone());
            shell.capture_event();
            return;
        }
        self.content.as_widget_mut().update(
            self.tree,
            event,
            popup,
            cursor,
            renderer,
            clipboard,
            shell,
            &popup.bounds(),
        );
        if inside && matches!(event, Event::Mouse(_)) {
            shell.capture_event();
        }
    }
    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        let mut children = layout.children();
        let popup = children.next().expect("the popup is laid out");
        self.content.as_widget().draw(
            self.tree,
            renderer,
            theme,
            style,
            popup,
            cursor,
            &popup.bounds(),
        );
        if let Some(((preview, tree), panel)) = self.preview.as_ref().zip(children.next()) {
            preview.as_widget().draw(
                tree,
                renderer,
                theme,
                style,
                panel,
                mouse::Cursor::Unavailable,
                &panel.bounds(),
            );
        }
    }
    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let popup = layout.children().next().expect("the popup is laid out");
        if !cursor.is_over(popup.bounds()) {
            return mouse::Interaction::None;
        }
        match self.content.as_widget().mouse_interaction(
            self.tree,
            popup,
            cursor,
            &popup.bounds(),
            renderer,
        ) {
            // Nothing beneath the popup reacts to the pointer over it.
            mouse::Interaction::None => mouse::Interaction::Idle,
            other => other,
        }
    }
    fn operate(&mut self, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        let popup = layout.children().next().expect("the popup is laid out");
        self.content
            .as_widget_mut()
            .operate(self.tree, popup, renderer, operation);
    }
    fn index(&self) -> f32 {
        // Above the hover toolbar it was opened from.
        2.
    }
    fn overlay<'c>(
        &'c mut self,
        layout: Layout<'c>,
        renderer: &Renderer,
    ) -> Option<overlay::Element<'c, Msg, Theme, Renderer>> {
        let popup = layout.children().next()?;
        self.content.as_widget_mut().overlay(
            self.tree,
            popup,
            renderer,
            &popup.bounds(),
            Vector::ZERO,
        )
    }
}

/// Choose the first side where the preview fits, otherwise the side that
/// needs the least shrinking. Every candidate is outside the picker.
fn preview_bounds(popup: Rectangle, preview: Size, window: Size) -> Option<Rectangle> {
    let right = window.width - MARGIN;
    let bottom = window.height - MARGIN;
    let avail = |x: f32, y: f32, end_x: f32, end_y: f32| Rectangle {
        x,
        y,
        width: (end_x - x).max(0.),
        height: (end_y - y).max(0.),
    };
    let sides = [
        avail(MARGIN, MARGIN, popup.x - GAP, bottom),
        avail(popup.x + popup.width + GAP, MARGIN, right, bottom),
        avail(MARGIN, MARGIN, right, popup.y - GAP),
        avail(MARGIN, popup.y + popup.height + GAP, right, bottom),
    ];
    let fit = |area: Rectangle| {
        (area.width / preview.width.max(1.))
            .min(area.height / preview.height.max(1.))
            .min(1.)
    };
    let area = sides
        .into_iter()
        .filter(|area| area.width > 0. && area.height > 0.)
        .reduce(|best, side| if fit(side) > fit(best) { side } else { best })?;
    let size = preview.min(area.size());
    let x = (popup.center_x() - size.width / 2.).clamp(area.x, area.x + (area.width - size.width));
    let y =
        (popup.center_y() - size.height / 2.).clamp(area.y, area.y + (area.height - size.height));
    Some(Rectangle::new(Point::new(x, y), size))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Size = Size::new(1000., 800.);

    #[test]
    fn preview_stays_outside_the_picker_even_when_it_only_fits_above() {
        let size = Size::new(224., 250.);
        for width in [1000., 480., 370.] {
            let window = Size::new(width, 600.);
            let grid = Rectangle::new(Point::new(width - 368., 299.), Size::new(360., 230.));
            let bounds = preview_bounds(grid, size, window).unwrap();
            assert_eq!(bounds.size(), size);
            assert!(!bounds.intersects(&grid));
            assert!(bounds.is_within(&Rectangle::with_size(window)));
            if width == 1000. {
                assert_eq!(bounds.x + size.width + GAP, grid.x);
            } else {
                assert_eq!(bounds.y + size.height + GAP, grid.y);
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[tokio::test]
    async fn moving_from_a_hover_row_to_a_quick_reaction_keeps_its_layout() {
        use iced::advanced::{clipboard, renderer::Headless};
        use iced::widget::{Space, button, column, container};
        use iced_runtime::UserInterface;

        let mut renderer = Renderer::new(Default::default(), 16.into(), Some("tiny-skia"))
            .await
            .unwrap();
        let space = |w, h| Space::new().width(w).height(h);

        for via_toolbar in [false, true] {
            let row = super::super::hover::row(
                space(300, 60),
                Space::new(),
                Some(space(80, 32).into()),
                false,
                None,
                16.,
            );
            let like = button("👍").on_press(Msg::ReactionInput("👍".into()));
            let picker = |anchor| {
                popover(
                    anchor,
                    Some(container(like).into()),
                    Place::Below,
                    Msg::Escape,
                )
            };
            // The toolbar can disappear on the picker's own row, or on a
            // neighboring row as the pointer crosses into the popup.
            let (root, like_y): (El<'_>, _) = if via_toolbar {
                (picker(row), 75.)
            } else {
                (column![row, picker(space(300, 40).into())].into(), 115.)
            };
            let mut ui = UserInterface::build(root, WINDOW, Default::default(), &mut renderer);
            let mut messages = Vec::new();
            let mut frame = |point, event| {
                let cursor = mouse::Cursor::Available(point);
                ui.update(
                    &[event],
                    cursor,
                    &mut renderer,
                    &mut clipboard::Null,
                    &mut messages,
                );
                ui.draw(&mut renderer, &Theme::Dark, &Default::default(), cursor);
            };
            let redraw = || {
                Event::Window(iced::window::Event::RedrawRequested(
                    iced::time::Instant::now(),
                ))
            };
            frame(Point::new(20., 45.), redraw());
            if via_toolbar {
                frame(Point::new(250., 8.), redraw());
            }
            let like = Point::new(15., like_y);
            frame(like, redraw());
            frame(
                like,
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            );
            frame(
                like,
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            );
            assert!(matches!(messages.as_slice(), [Msg::ReactionInput(key)] if key == "👍"));
        }
    }

    #[test]
    fn it_opens_below_and_flips_above_near_the_bottom() {
        let button = Rectangle::new(Point::new(100., 200.), Size::new(30., 24.));
        let size = Size::new(300., 250.);
        assert_eq!(
            position(button, Place::Below, size, WINDOW),
            Point::new(100., 228.)
        );
        let low = Rectangle::new(Point::new(100., 700.), Size::new(30., 24.));
        assert_eq!(
            position(low, Place::Below, size, WINDOW),
            Point::new(100., 446.)
        );
    }

    #[test]
    fn under_a_corner_it_lines_up_its_right_edge_and_stays_inside() {
        let row = Rectangle::new(Point::new(300., 100.), Size::new(680., 60.));
        let size = Size::new(300., 250.);
        let place = Place::UnderCorner {
            inset: 16.,
            drop: 18.,
        };
        assert_eq!(position(row, place, size, WINDOW), Point::new(664., 122.));
        let narrow = Rectangle::new(Point::new(0., 100.), Size::new(200., 60.));
        assert_eq!(position(narrow, place, size, WINDOW).x, MARGIN);
    }
}
