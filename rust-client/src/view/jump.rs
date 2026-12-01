//! The bar at the bottom of the timeline while a jump looks for its message
//! (replies.rs): how far back it has loaded, with Cancel; or why it
//! couldn't find it, with Dismiss. It takes the place of Jump to present.
use super::{App, BOLD, Border, Color, El, Fill, Msg, Room, border, plain};
use crate::palette::pal;
use crate::replies::Stage;
use iced::{
    Alignment::Center,
    Padding,
    widget::{button, column, container, progress_bar, row, text},
};

/// When `ms` was, beside `other`: a date, or a time when they're on the
/// same day.
fn when(ms: i64, other: i64) -> String {
    let local = |ms| {
        chrono::DateTime::from_timestamp_millis(ms)
            .unwrap_or_default()
            .with_timezone(&chrono::Local)
    };
    let (at, beside) = (local(ms), local(other));
    if at.date_naive() == beside.date_naive() {
        at.format("%H:%M").to_string()
    } else {
        at.format("%-d %b %Y").to_string()
    }
}

impl App {
    pub(super) fn jump_bar<'a>(&'a self, r: &'a Room) -> Option<El<'a>> {
        let j = self.jumping.as_ref().filter(|j| j.room == self.selected)?;
        let (caption, action, progress) = match &j.stage {
            Stage::Shown(_) => return None,
            Stage::Missing(why) => ((*why).to_owned(), "Dismiss", None),
            Stage::Seeking(s) => {
                let oldest = r.posts().next().map(|p| p.time);
                let newest = r.posts().next_back().map(|p| p.time);
                let caption = match (s.time, oldest) {
                    (Some(t), Some(o)) => format!(
                        "Finding the message from {}… back to {}",
                        when(t, o),
                        when(o, t)
                    ),
                    (None, Some(o)) => format!("Finding the message… back to {}", when(o, 0)),
                    (Some(t), None) => format!("Finding the message from {}…", when(t, 0)),
                    (None, None) => "Finding the message…".to_owned(),
                };
                // How much of the way back to its time is loaded.
                let progress = match (s.time, oldest, newest) {
                    (Some(t), Some(o), Some(n)) if n > t => {
                        Some(((n - o) as f32 / (n - t) as f32).clamp(0., 1.))
                    }
                    _ => None,
                };
                (caption, "Cancel", progress)
            }
        };
        let line = row![
            text(caption).size(14).color(Color::WHITE).width(Fill),
            button(text(action).size(14).font(BOLD))
                .padding([2, 8])
                .style(plain(Color::WHITE, pal().on_accent_hover))
                .on_press(Msg::CancelJump),
        ]
        .spacing(8)
        .align_y(Center);
        let content: El = match progress {
            Some(done) => column![
                line,
                progress_bar(0.0..=1.0, done).girth(3).style(|_| {
                    progress_bar::Style {
                        background: Color::WHITE.scale_alpha(0.25).into(),
                        bar: Color::WHITE.into(),
                        border: Border::default().rounded(2),
                    }
                })
            ]
            .spacing(6)
            .into(),
            None => line.into(),
        };
        let bar = container(content)
            .padding([8, 16])
            .width(Fill)
            .style(|_| container::Style {
                background: Some(pal().banner.into()),
                border: Border::default().rounded(border::top(8)),
                ..Default::default()
            });
        Some(
            container(bar)
                .align_bottom(Fill)
                .padding(Padding {
                    left: 16.,
                    right: 16.,
                    ..Padding::ZERO
                })
                .into(),
        )
    }
}
