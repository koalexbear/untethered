//! The transparent drawing surface sits over the video, below the tile's
//! buttons. Nothing here interacts with the application being shared.
mod heatmap;
mod palette;
pub(super) use self::palette::chooser;
use super::{El, Msg};
use crate::{
    desktop_call::{
        ActiveCall,
        annotations::{Appearance, Mark, Mode, Packet, Position, Sheet},
    },
    stage::StageMsg,
};
use iced::{
    Color, ContentFit, Event, Fill, Point, Rectangle, Renderer, Size, Theme, mouse,
    time::Duration,
    widget::{
        canvas,
        canvas::{Path, Stroke},
        image::Handle,
        stack,
    },
    window,
};
use std::cell::RefCell;
use uuid::Uuid;
use web_time::Instant;

pub(super) fn overlay(
    video: El<'static>,
    call: &ActiveCall,
    sheet: Option<Sheet>,
    handle: &Handle,
    interactive: bool,
) -> El<'static> {
    let (Some(sheet), Handle::Rgba { width, height, .. }) = (sheet, handle) else {
        return video;
    };
    let mode = call.previews.annotation_mode();
    if mode == Mode::Off || *width == 0 || *height == 0 {
        return stack![video].into();
    }
    let layer = Layer {
        id: call.id,
        mode,
        appearance: call.annotation_appearance,
        sheet,
        interactive,
        source: Size::new(*width as f32, *height as f32),
    };
    stack![video, canvas(layer).width(Fill).height(Fill)].into()
}

struct Layer {
    id: Uuid,
    mode: Mode,
    appearance: Appearance,
    sheet: Sheet,
    source: Size,
    interactive: bool,
}

fn image_rect(source: Size, bounds: Rectangle) -> Rectangle {
    let size = ContentFit::Contain.fit(source, bounds.size());
    Rectangle::new(
        Point::new(
            bounds.center_x() - size.width / 2.,
            bounds.center_y() - size.height / 2.,
        ),
        size,
    )
}
fn normalize(rect: Rectangle, point: Point) -> Option<Position> {
    rect.contains(point).then(|| {
        let unit = |v: f32| (v * f32::from(u16::MAX)).round() as u16;
        [
            unit((point.x - rect.x) / rect.width),
            unit((point.y - rect.y) / rect.height),
        ]
    })
}

struct Drag {
    stroke: Option<u64>,
    track: String,
    mode: Mode,
    last: Position,
    sent: Instant,
}
#[derive(Default)]
struct State {
    drag: Option<Drag>,
    heat: RefCell<heatmap::Cache>,
}
impl Layer {
    fn input(&self) -> bool {
        self.interactive && !matches!(self.mode, Mode::Watch | Mode::Off)
    }
    fn send(&self, mark: Mark, stroke: Option<u64>) -> canvas::Action<Msg> {
        canvas::Action::publish(Msg::Stage(StageMsg::Annotate(
            self.id,
            Packet {
                track: self.sheet.track.clone(),
                mark,
                stroke,
            },
        )))
        .and_capture()
    }
    fn segment(&self, a: Position, b: Position) -> Mark {
        if self.mode == Mode::Laser {
            Mark::Laser(a, b)
        } else {
            Mark::Pen(a, b)
        }
    }
}

impl canvas::Program<Msg> for Layer {
    type State = State;
    fn update(
        &self,
        state: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Msg>> {
        let drag = &mut state.drag;
        if drag
            .as_ref()
            .is_some_and(|d| d.track != self.sheet.track || d.mode != self.mode || !self.input())
        {
            *drag = None;
        }
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let mut marks = self.sheet.marks.lock().unwrap();
            marks.expire(*now);
            let interval = if !marks.recent.is_empty() {
                Duration::from_millis(32)
            } else if self.appearance.heatmap
                && marks.clicks.back().is_some_and(|c| {
                    now.saturating_duration_since(c.at) < self.appearance.history.duration()
                })
            {
                heatmap::TICK
            } else {
                return None;
            };
            return Some(canvas::Action::request_redraw_at(*now + interval));
        }
        if !self.input() {
            return None;
        }
        let point = || normalize(image_rect(self.source, bounds), cursor.position()?);
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = point()?;
                if self.mode == Mode::Click {
                    return Some(self.send(Mark::Click(at), None));
                }
                let stroke = (self.mode == Mode::Pen).then(|| Uuid::new_v4().as_u64_pair().1);
                *drag = Some(Drag {
                    stroke,
                    track: self.sheet.track.clone(),
                    mode: self.mode,
                    last: at,
                    sent: Instant::now(),
                });
                Some(self.send(self.segment(at, at), stroke))
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let active = drag.as_mut()?;
                let Some(at) = point() else {
                    *drag = None;
                    return None;
                };
                if at == active.last || active.sent.elapsed() < Duration::from_millis(32) {
                    return Some(canvas::Action::capture());
                }
                active.sent = Instant::now();
                Some(self.send(
                    self.segment(std::mem::replace(&mut active.last, at), at),
                    active.stroke,
                ))
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let active = drag.take()?;
                Some(match point() {
                    Some(at) if at != active.last => {
                        self.send(self.segment(active.last, at), active.stroke)
                    }
                    _ => canvas::Action::capture(),
                })
            }
            Event::Window(window::Event::Unfocused) | Event::Mouse(mouse::Event::CursorLeft) => {
                *drag = None;
                None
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
        if self.input() && cursor.is_over(image_rect(self.source, bounds)) {
            mouse::Interaction::Crosshair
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
        let now = Instant::now();
        let marks = self.sheet.marks.lock().unwrap();
        if marks.recent.is_empty() && (!self.appearance.heatmap || marks.clicks.is_empty()) {
            return Vec::new();
        }
        let rect = image_rect(self.source, Rectangle::with_size(bounds.size()));
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let opacity = f32::from(self.appearance.opacity()) / 100.;
        if self.appearance.heatmap
            && let Some(image) = state.heat.borrow_mut().image(
                &self.sheet.track,
                self.source,
                self.appearance.history,
                &marks.clicks,
                now,
            )
        {
            frame.draw_image(
                rect,
                iced::advanced::image::Image::new(image.clone()).opacity(opacity),
            );
        }
        frame.with_clip(rect, |frame| {
            let point = |[x, y]: Position| {
                Point::new(
                    rect.x + rect.width * f32::from(x) / 65535.,
                    rect.y + rect.height * f32::from(y) / 65535.,
                )
            };
            for m in &marks.recent {
                let age = now.saturating_duration_since(m.at).as_secs_f32();
                let life = m.mark.lifetime().as_secs_f32();
                let alpha = opacity * ((life - age) / life.min(1.4)).clamp(0., 1.);
                if alpha == 0. {
                    continue;
                }
                let (r, g, b) = [
                    (1., 0.76, 0.12),
                    (0.15, 0.9, 1.),
                    (1., 0.36, 0.62),
                    (0.7, 1., 0.34),
                ][usize::from(m.color) % 4];
                let color = Color::from_rgba(r, g, b, alpha);
                let outline = Color::from_rgba(0.06, 0.05, 0.1, alpha * 0.85);
                match m.mark {
                    Mark::Click(at) => {
                        if !self.appearance.rings {
                            continue;
                        }
                        let at = point(at);
                        let ring = Path::circle(
                            at,
                            if self.appearance.reduced_motion {
                                9.
                            } else {
                                7. + age * 10.
                            },
                        );
                        frame.stroke(&ring, Stroke::default().with_width(5.).with_color(outline));
                        frame.stroke(&ring, Stroke::default().with_width(3.).with_color(color));
                        frame.fill(&Path::circle(at, 2.5), color);
                    }
                    Mark::ClearMine | Mark::ClearAll | Mark::UndoStroke(_) => (),
                    Mark::Pen(a, b) | Mark::Laser(a, b) => {
                        let (a, b) = (point(a), point(b));
                        if a == b {
                            frame.fill(&Path::circle(a, 2.), color);
                        } else {
                            let line = Path::line(a, b);
                            let stroke = Stroke::default().with_line_cap(canvas::LineCap::Round);
                            frame.stroke(&line, stroke.with_width(5.).with_color(outline));
                            frame.stroke(&line, stroke.with_width(3.).with_color(color));
                        }
                    }
                }
            }
        });
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_follow_the_contained_frame_in_portrait_and_wide_tiles() {
        let source = Size::new(1920., 1080.);
        let tall = image_rect(
            source,
            Rectangle::new(Point::new(30., 80.), Size::new(320., 460.)),
        );
        assert_eq!(
            tall,
            Rectangle::new(Point::new(30., 220.), Size::new(320., 180.))
        );
        assert_eq!(normalize(tall, Point::new(110., 265.)), Some([16384; 2]));
        assert_eq!(normalize(tall, Point::new(110., 210.)), None);
        let wide = image_rect(source, Rectangle::with_size(Size::new(1024., 288.)));
        assert_eq!(normalize(wide, Point::new(384., 72.)), Some([16384; 2]));
        assert_eq!(normalize(wide, Point::new(255., 72.)), None);
    }
}
