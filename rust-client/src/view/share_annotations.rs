//! The transparent drawing surface sits over the video, below the tile's
//! buttons. Nothing here interacts with the application being shared.
use super::{El, Msg};
use crate::{
    desktop_call::{
        ActiveCall,
        annotations::{GRID, Mark, Mode, Packet, Position, Sheet},
    },
    qa_layout::tag,
    stage::StageMsg,
};
use iced::{
    Color, ContentFit, Event, Fill, Point, Rectangle, Renderer, Size, Theme, mouse,
    time::{Duration, Instant},
    widget::{
        canvas,
        canvas::{Path, Stroke},
        image::Handle,
        pick_list, stack,
    },
    window,
};
use uuid::Uuid;

impl Mode {
    fn label(self) -> &'static str {
        match self {
            Self::Watch => "View only",
            Self::Click => "Click ping",
            Self::Heatmap => "Click heatmap",
            Self::Laser => "Laser pointer",
            Self::Pen => "Draw",
            Self::Off => "Off for me",
        }
    }
}
impl std::fmt::Display for Mode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

pub(super) fn chooser(call: &ActiveCall, user: &str) -> El<'static> {
    use Mode::*;
    let mode = call.previews.annotation_mode();
    let id = call.id;
    let choices = [Watch, Click, Heatmap, Laser, Pen, Off];
    tag(
        format!("annotations:{user}"),
        mode.label(),
        "Screen annotations",
        pick_list(choices, (mode != Watch).then_some(mode), move |mode| {
            Msg::Stage(StageMsg::AnnotationMode(id, mode))
        })
        .placeholder("Annotate…")
        .text_size(13)
        .padding([5, 8]),
    )
}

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
        sheet,
        interactive,
        source: Size::new(*width as f32, *height as f32),
    };
    stack![video, canvas(layer).width(Fill).height(Fill)].into()
}

struct Layer {
    id: Uuid,
    mode: Mode,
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
    track: String,
    mode: Mode,
    last: Position,
    sent: Instant,
}
impl Layer {
    fn input(&self) -> bool {
        self.interactive && !matches!(self.mode, Mode::Watch | Mode::Off)
    }
    fn send(&self, mark: Mark) -> canvas::Action<Msg> {
        canvas::Action::publish(Msg::Stage(StageMsg::Annotate(
            self.id,
            Packet {
                track: self.sheet.track.clone(),
                mark,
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
    type State = Option<Drag>;
    fn update(
        &self,
        drag: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Msg>> {
        if drag
            .as_ref()
            .is_some_and(|d| d.track != self.sheet.track || d.mode != self.mode || !self.input())
        {
            *drag = None;
        }
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let mut marks = self.sheet.marks.lock().unwrap();
            marks.expire(*now);
            return (!marks.recent.is_empty())
                .then(|| canvas::Action::request_redraw_at(*now + Duration::from_millis(32)));
        }
        if !self.input() {
            return None;
        }
        let point = || normalize(image_rect(self.source, bounds), cursor.position()?);
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = point()?;
                if matches!(self.mode, Mode::Click | Mode::Heatmap) {
                    return Some(self.send(Mark::Click(at)));
                }
                *drag = Some(Drag {
                    track: self.sheet.track.clone(),
                    mode: self.mode,
                    last: at,
                    sent: Instant::now(),
                });
                Some(self.send(self.segment(at, at)))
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
                Some(self.send(self.segment(std::mem::replace(&mut active.last, at), at)))
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let active = drag.take()?;
                Some(match point() {
                    Some(at) if at != active.last => self.send(self.segment(active.last, at)),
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
        _: &Self::State,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let now = Instant::now();
        let marks = self.sheet.marks.lock().unwrap();
        if marks.recent.is_empty() && (self.mode != Mode::Heatmap || marks.heat.is_empty()) {
            return Vec::new();
        }
        let rect = image_rect(self.source, Rectangle::with_size(bounds.size()));
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        frame.with_clip(rect, |frame| {
            let point = |[x, y]: Position| {
                Point::new(
                    rect.x + rect.width * f32::from(x) / 65535.,
                    rect.y + rect.height * f32::from(y) / 65535.,
                )
            };
            if self.mode == Mode::Heatmap {
                for (&(x, y), &count) in &marks.heat {
                    let center = Point::new(
                        rect.x + (f32::from(x) + 0.5) * rect.width / GRID as f32,
                        rect.y + (f32::from(y) + 0.5) * rect.height / GRID as f32,
                    );
                    let heat = ((count as f32).log2() / 4.).min(1.);
                    let radius = (rect.width.min(rect.height) * 0.034).max(5.) * (1. + heat);
                    for (scale, alpha) in [(1., 0.18), (0.7, 0.32), (0.4, 0.62)] {
                        frame.fill(
                            &Path::circle(center, radius * scale),
                            Color::from_rgba(1., 0.8 - heat * 0.7, 0.06, alpha),
                        );
                    }
                }
            }
            for m in &marks.recent {
                let age = now.saturating_duration_since(m.at).as_secs_f32();
                let life = m.mark.lifetime().as_secs_f32();
                let alpha = ((life - age) / life.min(1.4)).clamp(0., 1.);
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
                        let at = point(at);
                        let ring = Path::circle(at, 7. + age * 10.);
                        frame.stroke(&ring, Stroke::default().with_width(5.).with_color(outline));
                        frame.stroke(&ring, Stroke::default().with_width(3.).with_color(color));
                        frame.fill(&Path::circle(at, 2.5), color);
                    }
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
