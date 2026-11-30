//! Both panes use the same rectangle, in oriented source pixels. The
//! thumbnail is only a texture: dragging never re-encodes or rescales it.
use super::{Input, Ratio};
use crate::{Msg, palette::pal};
use iced::{
    Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector,
    advanced::{
        Clipboard, Layout, Renderer as _, Shell, Widget, image, layout, mouse, renderer,
        widget::{Tree, tree},
    },
    touch, window,
};

/// Reframe around the current center, preserving area as far as the image allows.
pub(super) fn with_ratio(r: Rectangle<u32>, image: Size<u32>, ratio: Ratio) -> Rectangle<u32> {
    let Some(aspect) = ratio.aspect(image) else {
        return r;
    };
    let width = (r.width as f32 * r.height as f32 * aspect)
        .sqrt()
        .min(image.width as f32)
        .min(image.height as f32 * aspect);
    let height = (width / aspect).round().clamp(1., image.height as f32) as u32;
    let width = width.round().clamp(1., image.width as f32) as u32;
    let center = Rectangle::from(r).center();
    Rectangle {
        x: (center.x - width as f32 / 2.)
            .round()
            .clamp(0., (image.width - width) as f32) as u32,
        y: (center.y - height as f32 / 2.)
            .round()
            .clamp(0., (image.height - height) as f32) as u32,
        width,
        height,
    }
}

#[derive(Clone, Copy)]
pub(super) struct CropView<'a> {
    handle: &'a image::Handle,
    size: Size<u32>,
    region: Rectangle<u32>,
    ratio: Ratio,
}

impl<'a> CropView<'a> {
    pub(super) fn new(
        handle: &'a image::Handle,
        size: Size<u32>,
        region: Rectangle<u32>,
        ratio: Ratio,
    ) -> Self {
        Self {
            handle,
            size,
            region,
            ratio,
        }
    }
    pub(super) fn selection(self, height: f32, enabled: bool) -> Element<'a, Msg> {
        Element::new(Pane {
            view: self,
            height,
            preview: false,
            enabled,
        })
    }
    pub(super) fn preview(self, height: f32) -> Element<'a, Msg> {
        Element::new(Pane {
            view: self,
            height,
            preview: true,
            enabled: false,
        })
    }
}

struct Pane<'a> {
    view: CropView<'a>,
    height: f32,
    preview: bool,
    enabled: bool,
}

#[derive(Clone, Copy)]
enum Grip {
    Move,
    Corner {
        point: Point,
        opposite: Point,
        descending: bool,
    },
    Draw,
}

#[derive(Clone, Copy)]
struct Drag {
    finger: Option<touch::Finger>,
    image: image::Id,
    grip: Grip,
    start: Point,
    original: Rectangle<u32>,
}

fn corners(r: Rectangle) -> [Point; 4] {
    [
        r.position(),
        Point::new(r.x + r.width, r.y),
        Point::new(r.x + r.width, r.y + r.height),
        Point::new(r.x, r.y + r.height),
    ]
}

/// Map the indicated pixel rectangle onto a pane without stretching.
fn fitted(bounds: Rectangle, pixels: Rectangle) -> (Rectangle, f32) {
    let scale = ((bounds.width - 16.).max(1.) / pixels.width)
        .min((bounds.height - 16.).max(1.) / pixels.height);
    let size = pixels.size() * scale;
    (
        Rectangle::new(
            bounds.center() - Vector::new(size.width, size.height) * 0.5,
            size,
        ),
        scale,
    )
}

impl Pane<'_> {
    fn full(&self) -> Rectangle {
        Rectangle::with_size(self.view.size).into()
    }
    fn pixel(&self, at: Point, bounds: Rectangle) -> Point {
        let (image, scale) = fitted(bounds, self.full());
        Point::new((at.x - image.x) / scale, (at.y - image.y) / scale)
    }
    fn grip(&self, at: Point, bounds: Rectangle) -> Option<Grip> {
        if !self.enabled || !bounds.contains(at) {
            return None;
        }
        let (image, scale) = fitted(bounds, self.full());
        let pixel = self.pixel(at, bounds);
        let region = Rectangle::from(self.view.region);
        let corners = corners(region);
        if let Some((index, point)) = corners
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.distance(pixel).total_cmp(&b.distance(pixel)))
            .filter(|(_, p)| p.distance(pixel) * scale <= 10.)
        {
            return Some(Grip::Corner {
                point: *point,
                opposite: corners[(index + 2) % 4],
                descending: index % 2 == 0,
            });
        }
        if !image.contains(at) {
            return None;
        }
        if region.contains(pixel) && region != self.full() {
            Some(Grip::Move)
        } else {
            Some(Grip::Draw)
        }
    }
}

impl Drag {
    fn region(self, pixel: Point, size: Size<u32>, ratio: Ratio) -> Rectangle<u32> {
        let delta = pixel - self.start;
        let (anchor, end) = match self.grip {
            Grip::Move => {
                let r = self.original;
                return Rectangle {
                    x: (r.x as f32 + delta.x)
                        .round()
                        .clamp(0., (size.width - r.width) as f32) as u32,
                    y: (r.y as f32 + delta.y)
                        .round()
                        .clamp(0., (size.height - r.height) as f32) as u32,
                    ..r
                };
            }
            Grip::Corner {
                point, opposite, ..
            } => (opposite, point + delta),
            Grip::Draw => (
                Point::new(self.start.x.round(), self.start.y.round()),
                pixel,
            ),
        };
        let end = Point::new(
            end.x.clamp(0., size.width as f32),
            end.y.clamp(0., size.height as f32),
        );
        let mut dx = end.x - anchor.x;
        let mut dy = end.y - anchor.y;
        if let Some(ratio) = ratio.aspect(size) {
            let room_x = if dx < 0. {
                anchor.x
            } else {
                size.width as f32 - anchor.x
            };
            let room_y = if dy < 0. {
                anchor.y
            } else {
                size.height as f32 - anchor.y
            };
            // Project the pointer onto the aspect-locked diagonal. Pulling
            // a corner straight left or straight up can still shrink it.
            let projected = (dx.abs() * ratio + dy.abs()) * ratio / (ratio * ratio + 1.);
            let width = projected.min(room_x).min(room_y * ratio);
            dx = width.copysign(dx);
            dy = (width / ratio).copysign(dy);
        }
        let span = |a: f32, b: f32, limit: u32| {
            let start = (a.min(b).round() as u32).min(limit - 1);
            let stop = (a.max(b).round() as u32).clamp(start + 1, limit);
            (start, stop - start)
        };
        let (x, width) = span(anchor.x, anchor.x + dx, size.width);
        let (y, height) = span(anchor.y, anchor.y + dy, size.height);
        Rectangle {
            x,
            y,
            width,
            height,
        }
    }
}

impl Widget<Msg, Theme, Renderer> for Pane<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Option<Drag>>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(None::<Drag>)
    }
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, self.height.into())
    }
    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Fill, self.height)
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Msg>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<Option<Drag>>();
        if !self.enabled || state.is_some_and(|d| d.image != self.view.handle.id()) {
            *state = None;
            return;
        }
        let bounds = layout.bounds();
        let press = match *event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                cursor.position().map(|p| (None, p))
            }
            Event::Touch(touch::Event::FingerPressed { id, position }) => {
                Some((Some(id), position))
            }
            _ => None,
        };
        if let Some((finger, at)) = press {
            if state.is_none()
                && viewport.contains(at)
                && let Some(grip) = self.grip(at, bounds)
            {
                *state = Some(Drag {
                    finger,
                    image: self.view.handle.id(),
                    grip,
                    start: self.pixel(at, bounds),
                    original: self.view.region,
                });
                shell.capture_event();
                shell.request_redraw();
            }
            return;
        }
        let Some(drag) = *state else { return };
        let at = match *event {
            Event::Mouse(mouse::Event::CursorMoved { position }) if drag.finger.is_none() => {
                position
            }
            Event::Touch(touch::Event::FingerMoved { id, position }) if drag.finger == Some(id) => {
                position
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if drag.finger.is_none() =>
            {
                *state = None;
                shell.capture_event();
                shell.request_redraw();
                return;
            }
            Event::Touch(
                touch::Event::FingerLifted { id, .. } | touch::Event::FingerLost { id, .. },
            ) if drag.finger == Some(id) => {
                *state = None;
                shell.capture_event();
                shell.request_redraw();
                return;
            }
            Event::Window(window::Event::Unfocused) => {
                *state = None;
                return;
            }
            _ => return,
        };
        let region = drag.region(self.pixel(at, bounds), self.view.size, self.view.ratio);
        if region != self.view.region {
            shell.publish(Msg::ImageEdit(Input::Select(region)));
        }
        shell.capture_event();
    }
    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        let drag = tree.state.downcast_ref::<Option<Drag>>();
        let hover = cursor
            .position_over(*viewport)
            .and_then(|at| self.grip(at, layout.bounds()));
        match drag.map(|d| d.grip).or(hover) {
            Some(Grip::Move) if drag.is_some() => mouse::Interaction::Grabbing,
            Some(Grip::Move) => mouse::Interaction::Grab,
            Some(Grip::Draw) => mouse::Interaction::Crosshair,
            Some(Grip::Corner {
                descending: true, ..
            }) => mouse::Interaction::ResizingDiagonallyDown,
            Some(Grip::Corner { .. }) => mouse::Interaction::ResizingDiagonallyUp,
            None => mouse::Interaction::None,
        }
    }
    fn draw(
        &self,
        _: &Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use image::Renderer as _;
        let bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };
        let full = self.full();
        let region = Rectangle::from(self.view.region);
        let pixels = if self.preview { region } else { full };
        let (area, scale) = fitted(bounds, pixels);
        let origin = area.position() - Vector::new(pixels.x, pixels.y) * scale;
        renderer.fill_quad(
            renderer::Quad {
                bounds: clip,
                ..Default::default()
            },
            pal().bg_tertiary,
        );
        if let Some(visible) = area.intersection(&clip) {
            renderer.with_layer(visible, |renderer| {
                renderer.draw_image(
                    image::Image::new(self.view.handle.clone()),
                    Rectangle::new(origin, full.size() * scale),
                    visible,
                );
            });
        }
        if self.preview {
            return;
        }
        // A separate layer keeps the mask and handles above the image on
        // both renderers; quads within an image layer can be batched behind it.
        renderer.with_layer(clip, |renderer| {
            let crop = Rectangle::new(
                origin + Vector::new(region.x, region.y) * scale,
                region.size() * scale,
            );
            let right = crop.x + crop.width;
            let bottom = crop.y + crop.height;
            for (x, y, w, h) in [
                (area.x, area.y, area.width, crop.y - area.y),
                (area.x, bottom, area.width, area.y + area.height - bottom),
                (area.x, crop.y, crop.x - area.x, crop.height),
                (right, crop.y, area.x + area.width - right, crop.height),
            ] {
                if w > 0. && h > 0. {
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds: Rectangle::new(Point::new(x, y), Size::new(w, h)),
                            ..Default::default()
                        },
                        Color::BLACK.scale_alpha(0.62),
                    );
                }
            }
            renderer.fill_quad(
                renderer::Quad {
                    bounds: crop,
                    border: iced::Border::default().color(Color::WHITE).width(1.5),
                    ..Default::default()
                },
                Color::TRANSPARENT,
            );
            for p in corners(crop) {
                let bounds = Rectangle::new(p - Vector::new(4.5, 4.5), Size::new(9., 9.));
                renderer.fill_quad(
                    renderer::Quad {
                        bounds,
                        border: iced::Border::default()
                            .color(Color::BLACK)
                            .width(1.)
                            .rounded(2.),
                        ..Default::default()
                    },
                    Color::WHITE,
                );
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backwards_square_stays_anchored_and_inside_the_image() {
        let size = Size::new(120, 240);
        let drag = Drag {
            finger: None,
            image: image::Handle::from_rgba(1, 1, vec![0; 4]).id(),
            grip: Grip::Draw,
            start: Point::new(85.3, 178.8),
            original: Rectangle::with_size(size),
        };
        let region = drag.region(Point::new(-200., -50.), size, Ratio::Square);
        assert_eq!(
            (region.x, region.y, region.width, region.height),
            (0, 94, 85, 85)
        );
        let moved = Drag {
            grip: Grip::Move,
            original: region,
            ..drag
        }
        .region(Point::new(900., 900.), size, Ratio::Square);
        assert_eq!(
            (moved.x, moved.y, moved.width, moved.height),
            (35, 155, 85, 85)
        );
    }
}
