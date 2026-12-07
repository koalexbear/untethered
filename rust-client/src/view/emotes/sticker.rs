//! Left-button gestures in the sticker picker. The picture and its normal
//! touch button sit underneath this transparent input layer.
use super::{El, Image, Input, Msg};
use iced::{
    Event, Fill, Rectangle, Renderer, Theme, mouse,
    time::{Duration, Instant},
    widget::{Action, canvas},
    window,
};
use std::{cell::Cell, rc::Rc};

const HOLD: Duration = Duration::from_millis(400);

pub(super) struct Gesture<'a> {
    tile: Option<&'a Image>,
    // Iced can deliver a release and more moves before rebuilding the view.
    // Every tile must see the release immediately, even in the same batch.
    shown: Rc<Cell<Option<&'a Image>>>,
}

impl<'a> Gesture<'a> {
    pub(super) fn picker(preview: Option<&'a Image>) -> Self {
        Self {
            tile: None,
            shown: Rc::new(Cell::new(preview)),
        }
    }

    pub(super) fn tile(&self, image: &'a Image) -> Self {
        Self {
            tile: Some(image),
            shown: self.shown.clone(),
        }
    }

    fn show(&self, image: &'a Image) -> Action<Msg> {
        self.shown.set(Some(image));
        Action::publish(Msg::Emote(Input::PreviewSticker(Some(image.clone()))))
    }

    pub(super) fn over(self, content: impl Into<El<'a>>) -> El<'a> {
        iced::widget::stack![content.into(), canvas(self).width(Fill).height(Fill)].into()
    }
}

pub(super) struct Press {
    image: Image,
    deadline: Instant,
}

impl canvas::Program<Msg> for Gesture<'_> {
    type State = Option<Press>;

    fn update(
        &self,
        press: &mut Option<Press>,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Msg>> {
        let released = matches!(
            event,
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
        );
        let cancelled = matches!(
            event,
            Event::Window(window::Event::Unfocused) | Event::Mouse(mouse::Event::CursorLeft)
        );
        let Some(image) = self.tile else {
            // End the gesture even outside the grid or if the original tile disappeared.
            return ((released || cancelled) && self.shown.take().is_some())
                .then(|| Action::publish(Msg::Emote(Input::PreviewSticker(None))));
        };
        let over = cursor.is_over(bounds);
        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. })
            | Event::Window(window::Event::RedrawRequested(_))
                if over && self.shown.get().is_some_and(|shown| shown != image) =>
            {
                Some(self.show(image))
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if over => {
                let deadline = Instant::now() + HOLD;
                *press = Some(Press {
                    image: image.clone(),
                    deadline,
                });
                Some(Action::request_redraw_at(deadline).and_capture())
            }
            _ if released || cancelled => {
                let pending = press.take()?;
                (released && over && pending.image == *image && Instant::now() < pending.deadline)
                    .then(|| {
                        Action::publish(Msg::Emote(Input::Sticker(pending.image))).and_capture()
                    })
            }
            _ if let Some(pending) = press => {
                if !over
                    || pending.image != *image
                    || matches!(event, Event::Mouse(mouse::Event::WheelScrolled { .. }))
                {
                    *press = None;
                    None
                } else if let Event::Window(window::Event::RedrawRequested(now)) = event {
                    if *now < pending.deadline {
                        Some(Action::request_redraw_at(pending.deadline))
                    } else {
                        *press = None;
                        Some(self.show(image))
                    }
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        _: &Option<Press>,
        _: &Renderer,
        _: &Theme,
        _: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::{Point, Size, widget::canvas::Program};

    #[test]
    fn a_release_ends_scrubbing_even_before_the_next_view_rebuild() {
        let image = |code: &str| Image {
            shortcode: code.into(),
            url: format!("mxc://test/{code}"),
            body: None,
            info: None,
            emoticon: false,
            sticker: true,
        };
        let a = image("a");
        let b = image("b");
        let picker = Gesture::picker(None);
        let (first, second) = (picker.tile(&a), picker.tile(&b));
        let bounds = Rectangle::with_size(Size::new(80., 80.));
        let point = Point::new(40., 40.);
        let over = mouse::Cursor::Available(point);
        let down = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let up = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        let moved = Event::Mouse(mouse::Event::CursorMoved { position: point });
        let mut pending = None;
        first.update(&mut pending, &down, bounds, over);
        let redraw = Event::Window(window::Event::RedrawRequested(
            pending.as_ref().unwrap().deadline,
        ));
        let message = |action: Option<Action<Msg>>| action.and_then(|a| a.into_inner().0);
        assert!(
            matches!(message(first.update(&mut pending, &redraw, bounds, over)),
            Some(Msg::Emote(Input::PreviewSticker(Some(image)))) if image == a)
        );
        assert!(
            matches!(message(second.update(&mut None, &moved, bounds, over)),
            Some(Msg::Emote(Input::PreviewSticker(Some(image)))) if image == b)
        );
        assert!(matches!(
            message(picker.update(&mut None, &up, bounds, mouse::Cursor::Unavailable)),
            Some(Msg::Emote(Input::PreviewSticker(None)))
        ));
        assert!(first.update(&mut pending, &up, bounds, over).is_none());
        assert!(first.update(&mut pending, &moved, bounds, over).is_none());
    }
}
