//! Left-button gestures in the sticker picker. The picture and its normal
//! touch button sit underneath this transparent input layer.
use super::{El, Image, Input, Msg};
use iced::{
    Event, Fill, Rectangle, Renderer, Theme, mouse,
    time::{Duration, Instant},
    widget::{Action, canvas},
    window,
};

const HOLD: Duration = Duration::from_millis(400);

pub(super) enum Gesture<'a> {
    Tile(&'a Image),
    Preview,
}

impl<'a> Gesture<'a> {
    pub(super) fn over(self, content: impl Into<El<'a>>) -> El<'a> {
        iced::widget::stack![content.into(), canvas(self).width(Fill).height(Fill)].into()
    }
}

#[derive(Default)]
pub(super) enum Press {
    #[default]
    Idle,
    Waiting {
        image: Image,
        deadline: Instant,
    },
    Previewing,
}

impl canvas::Program<Msg> for Gesture<'_> {
    type State = Press;

    fn update(
        &self,
        press: &mut Press,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Msg>> {
        let end_preview = || Action::publish(Msg::Emote(Input::PreviewSticker(None)));
        let released = matches!(
            event,
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
        );
        let cancelled = matches!(
            event,
            Event::Window(window::Event::Unfocused) | Event::Mouse(mouse::Event::CursorLeft)
        );
        let Self::Tile(image) = self else {
            // Let the pressed tile also observe the release and clear its
            // local state. It may have disappeared in a pack update.
            return if released || cancelled {
                Some(end_preview())
            } else if matches!(event, Event::Mouse(_) | Event::Touch(_)) {
                Some(Action::capture())
            } else {
                None
            };
        };
        let over = cursor.is_over(bounds);
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if over => {
                let deadline = Instant::now() + HOLD;
                *press = Press::Waiting {
                    image: (*image).clone(),
                    deadline,
                };
                Some(Action::request_redraw_at(deadline).and_capture())
            }
            _ if released || cancelled => match std::mem::take(press) {
                Press::Waiting {
                    image: pressed,
                    deadline,
                } if released && over && pressed == **image && Instant::now() < deadline => {
                    Some(Action::publish(Msg::Emote(Input::Sticker(pressed))).and_capture())
                }
                // A redraw and release can arrive together, before the app
                // has rebuilt the picker with the preview layer.
                Press::Previewing => Some(end_preview().and_capture()),
                _ => None,
            },
            _ if let Press::Waiting {
                image: pressed,
                deadline,
            } = press =>
            {
                if !over
                    || pressed != *image
                    || matches!(event, Event::Mouse(mouse::Event::WheelScrolled { .. }))
                {
                    *press = Press::Idle;
                    None
                } else if let Event::Window(window::Event::RedrawRequested(now)) = event {
                    if now < deadline {
                        Some(Action::request_redraw_at(*deadline))
                    } else {
                        *press = Press::Previewing;
                        Some(Action::publish(Msg::Emote(Input::PreviewSticker(Some(
                            (*image).clone(),
                        )))))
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
        _: &Press,
        _: &Renderer,
        _: &Theme,
        _: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        Vec::new()
    }
}
