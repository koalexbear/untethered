use super::Input;
use crate::{Msg, engine::rt, palette::pal};
use iced::{
    Color, Element, Fill, Point, Rectangle, Renderer, Size, Task, Theme, mouse, touch,
    widget::{button, canvas, column, row, text},
};
use std::{ops::Range, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    PlayPause,
    Start(usize),
    End(usize),
    Seek(usize),
}

pub(super) struct Timeline {
    pub range: Range<usize>,
    pub current: usize,
    playing: Option<(rt::Instant, usize)>,
    generation: u64,
}
impl Timeline {
    pub fn new(count: usize) -> Self {
        Self {
            range: 0..count,
            current: 0,
            playing: (count > 1).then(|| (rt::Instant::now(), 0)),
            generation: 0,
        }
    }
    pub fn change(&mut self, change: Change, count: usize) {
        self.generation += 1;
        match change {
            Change::PlayPause => {
                self.playing = if self.playing.is_some() {
                    None
                } else {
                    Some((rt::Instant::now(), self.current))
                };
            }
            Change::Seek(i) => {
                self.current = i.clamp(self.range.start, self.range.end - 1);
                self.playing = None;
            }
            Change::Start(i) => {
                self.range.start = i.min(self.range.end - 1);
                self.current = self.range.start;
                self.playing = self.playing.map(|_| (rt::Instant::now(), self.current));
            }
            Change::End(i) => {
                self.range.end = i.clamp(self.range.start + 1, count);
                self.current = self.range.end - 1;
                self.playing = self.playing.map(|_| (rt::Instant::now(), self.current));
            }
        }
    }
    pub fn tick(&mut self, id: i64, times: &[u64]) -> Task<Msg> {
        let Some((since, from)) = self.playing else {
            return Task::none();
        };
        if self.range.len() == 1 {
            return Task::none();
        }
        let start = times[self.range.start];
        let duration = times[self.range.end] - start;
        let time = start + (times[from] - start + since.elapsed().as_millis() as u64) % duration;
        self.current = times.partition_point(|&ms| ms <= time) - 1;
        let delay = Duration::from_millis(times[self.current + 1] - time);
        let generation = self.generation;
        Task::perform(rt::sleep(delay), move |_| {
            Msg::ImageEdit(Input::Tick(id, generation))
        })
    }
    pub fn accepts(&self, generation: u64) -> bool {
        self.playing.is_some() && self.generation == generation
    }
    pub fn view<'a>(&'a self, times: &'a [u64]) -> Element<'a, Msg> {
        let sec = |i: usize| times[i] as f64 / 1000.;
        let (start, end) = (self.range.start, self.range.end);
        column![
            row![
                text("Trim animation").width(Fill),
                text(format!(
                    "{:.2}–{:.2} s  ·  {:.2} s selected",
                    sec(start),
                    sec(end),
                    sec(end) - sec(start)
                ))
                .size(13)
            ],
            canvas(Track {
                timeline: self,
                times
            })
            .width(Fill)
            .height(32),
            row![
                button(if self.playing.is_some() {
                    "Pause"
                } else {
                    "Play"
                })
                .style(button::background)
                .on_press(Msg::ImageEdit(Input::Timeline(Change::PlayPause))),
                text("Drag the ends to trim. Click the range to scrub.")
                    .size(13)
                    .color(pal().text_secondary)
            ]
            .align_y(iced::Alignment::Center)
            .spacing(10)
        ]
        .spacing(3)
        .into()
    }
}

struct Track<'a> {
    timeline: &'a Timeline,
    times: &'a [u64],
}
#[derive(Clone, Copy)]
enum Grip {
    Start,
    End,
    Seek,
}
impl Track<'_> {
    fn x(&self, i: usize, w: f32) -> f32 {
        8. + (w - 16.).max(1.) * (self.times[i] as f64 / *self.times.last().unwrap() as f64) as f32
    }
    fn grip(&self, x: f32, w: f32) -> Grip {
        let a = x - self.x(self.timeline.range.start, w);
        let b = x - self.x(self.timeline.range.end, w);
        if a <= 10. && a.abs() <= b.abs() {
            Grip::Start
        } else if b >= -10. {
            Grip::End
        } else {
            Grip::Seek
        }
    }
    fn change(&self, grip: Grip, x: f32, w: f32) -> Change {
        let t = (((x - 8.) / (w - 16.).max(1.)).clamp(0., 1.) as f64
            * *self.times.last().unwrap() as f64)
            .round() as u64;
        let right = self
            .times
            .partition_point(|&ms| ms < t)
            .min(self.times.len() - 1);
        let left = right.saturating_sub(1);
        let nearest = if t.abs_diff(self.times[left]) < t.abs_diff(self.times[right]) {
            left
        } else {
            right
        };
        match grip {
            Grip::Start => Change::Start(nearest),
            Grip::End => Change::End(nearest),
            Grip::Seek => Change::Seek(self.times.partition_point(|&ms| ms <= t).saturating_sub(1)),
        }
    }
}
impl canvas::Program<Msg> for Track<'_> {
    type State = Option<(Grip, Option<touch::Finger>)>;
    fn update(
        &self,
        drag: &mut Self::State,
        event: &iced::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Msg>> {
        use iced::Event;
        let (press, at, finger) = match *event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                (true, cursor.position()?, None)
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => (false, position, None),
            Event::Touch(touch::Event::FingerPressed { id, position }) => {
                (true, position, Some(id))
            }
            Event::Touch(touch::Event::FingerMoved { id, position }) => (false, position, Some(id)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if drag.is_some_and(|(_, id)| id.is_none()) =>
            {
                *drag = None;
                return Some(canvas::Action::capture());
            }
            Event::Touch(
                touch::Event::FingerLifted { id, .. } | touch::Event::FingerLost { id, .. },
            ) if drag.is_some_and(|(_, f)| f == Some(id)) => {
                *drag = None;
                return Some(canvas::Action::capture());
            }
            Event::Window(iced::window::Event::Unfocused) => {
                *drag = None;
                return None;
            }
            _ => return None,
        };
        let x = at.x - bounds.x;
        if press && drag.is_none() && bounds.contains(at) {
            *drag = Some((self.grip(x, bounds.width), finger))
        }
        let (grip, active) = (*drag)?;
        if active != finger {
            return None;
        }
        Some(
            canvas::Action::publish(Msg::ImageEdit(Input::Timeline(self.change(
                grip,
                x,
                bounds.width,
            ))))
            .and_capture(),
        )
    }
    fn draw(
        &self,
        _: &Self::State,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut f = canvas::Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        let a = self.x(self.timeline.range.start, w);
        let b = self.x(self.timeline.range.end, w);
        f.fill_rectangle(
            Point::new(8., h * 0.25),
            Size::new((w - 16.).max(1.), h * 0.5),
            pal().bg_tertiary,
        );
        f.fill_rectangle(
            Point::new(a, h * 0.25),
            Size::new(b - a, h * 0.5),
            pal().accent,
        );
        f.fill_rectangle(
            Point::new(self.x(self.timeline.current, w), 4.),
            Size::new(2., h - 8.),
            Color::WHITE,
        );
        for x in [a, b] {
            f.fill_rectangle(
                Point::new(x - 4., 2.),
                Size::new(8., h - 4.),
                pal().text_strong,
            );
        }
        vec![f.into_geometry()]
    }
    fn mouse_interaction(
        &self,
        drag: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        let grip = drag.map(|(g, _)| g).or_else(|| {
            cursor
                .position_in(bounds)
                .map(|p| self.grip(p.x, bounds.width))
        });
        match grip {
            Some(Grip::Seek) => mouse::Interaction::Pointer,
            Some(_) => mouse::Interaction::ResizingHorizontally,
            None => mouse::Interaction::None,
        }
    }
}
