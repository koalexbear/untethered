//! Message text you can select and copy, as on Discord: iced's rich text
//! (`iced_widget` 0.14 `text::Rich`, MIT) with its share of a selection
//! drawn under the glyphs, and links that open on a click. The selection
//! itself belongs to the timeline (`view/selection.rs`), which finds each
//! paragraph's [`Part`] by walking the tree, so it can run from one
//! paragraph or message into the next.
use super::animated::Clock;
use crate::{
    preview::Picture,
    selection::{Swap, Text},
};
use iced::advanced::graphics::text::cosmic_text::{BidiParagraphs, Buffer, Cursor};
use iced::advanced::layout;
use iced::advanced::mouse;
use iced::advanced::renderer::{self, Renderer as _};
use iced::advanced::text::{Paragraph as _, Renderer as _, Span};
use iced::advanced::widget::Operation;
use iced::advanced::widget::text::{self as text_widget, LineHeight, Shaping, Wrapping};
use iced::advanced::widget::tree::{self, Tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget};
use iced::{
    Color, Element, Event, Font, Length, Pixels, Point, Rectangle, Size, Theme, Vector, alignment,
    window,
};
use std::hash::{Hash, Hasher};

type Renderer = iced::Renderer;
type Paragraph = <Renderer as iced::advanced::text::Renderer>::Paragraph;

/// Discord's selection colour over the dark theme.
const SELECTION: Color = Color::from_rgba(0.34, 0.4, 0.95, 0.45);

pub fn rich<'a, Link: Clone + 'static, Message>(
    spans: impl AsRef<[Span<'a, Link, Font>]> + 'a,
) -> Selectable<'a, Link, Message> {
    Selectable {
        spans: Box::new(spans),
        size: None,
        line_height: LineHeight::default(),
        font: None,
        color: None,
        wrapping: Wrapping::default(),
        hovered_link: None,
        on_link_click: None,
        images: Vec::new(),
        swaps: Vec::new(),
    }
}

pub struct Selectable<'a, Link: Clone + 'static, Message> {
    spans: Box<dyn AsRef<[Span<'a, Link, Font>]> + 'a>,
    size: Option<Pixels>,
    line_height: LineHeight,
    font: Option<Font>,
    color: Option<Color>,
    wrapping: Wrapping,
    hovered_link: Option<usize>,
    on_link_click: Option<Box<dyn Fn(Link) -> Message + 'a>>,
    /// Pictures drawn over spans that make room for them: custom emoji,
    /// animated ones playing while on screen (view/animated.rs).
    images: Vec<(usize, Picture)>,
    /// What spans copy as instead of their text, by span.
    swaps: Vec<(usize, Swap)>,
}

impl<'a, Link: Clone + 'static, Message> Selectable<'a, Link, Message> {
    pub fn size(mut self, size: impl Into<Pixels>) -> Self {
        self.size = Some(size.into());
        self
    }
    pub fn line_height(mut self, line_height: impl Into<LineHeight>) -> Self {
        self.line_height = line_height.into();
        self
    }
    pub fn font(mut self, font: Font) -> Self {
        self.font = Some(font);
        self
    }
    pub fn color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }
    pub fn wrapping(mut self, wrapping: Wrapping) -> Self {
        self.wrapping = wrapping;
        self
    }
    pub fn on_link_click(mut self, on_link_click: impl Fn(Link) -> Message + 'a) -> Self {
        self.on_link_click = Some(Box::new(on_link_click));
        self
    }
    /// Draw `picture` over span `index`, whose text only makes room for it.
    pub fn images(mut self, images: Vec<(usize, Picture)>) -> Self {
        self.images = images;
        self
    }
    /// Copy span `index` as `swap` says instead of as its text.
    pub fn swaps(mut self, swaps: Vec<(usize, Swap)>) -> Self {
        self.swaps = swaps;
        self
    }
    fn spans(&self) -> &[Span<'a, Link, Font>] {
        self.spans.as_ref().as_ref()
    }
}

struct State<Link> {
    spans: Vec<Span<'static, Link, Font>>,
    span_pressed: Option<usize>,
    swaps: Vec<(usize, Swap)>,
    part: Part,
    /// Each animated picture's frame, by its place in `images`.
    clocks: Vec<Option<Clock>>,
}

/// A paragraph as the timeline's selection sees it (`view/selection.rs`):
/// its layout, its text for copying, and its share of the selection.
#[derive(Default)]
pub(super) struct Part {
    paragraph: Paragraph,
    text: Text,
    /// Changes with the text: a selection that started here ends when it does.
    pub fingerprint: u64,
    /// The selected stretch, in order and not empty.
    pub slice: Option<(Cursor, Cursor)>,
}

impl Part {
    fn buffer(&self) -> &Buffer {
        self.paragraph.buffer()
    }
    pub fn start(&self) -> Cursor {
        Cursor::new(0, 0)
    }
    pub fn end(&self) -> Cursor {
        let lines = &self.buffer().lines;
        let last = lines.len().saturating_sub(1);
        Cursor::new(last, lines.get(last).map_or(0, |l| l.text().len()))
    }
    /// The text position under `point` (relative to the paragraph), held
    /// to the paragraph's start or end once the pointer leaves it.
    pub fn hit(&self, point: Point, bounds: Size) -> Cursor {
        if point.y < 0. {
            return self.start();
        }
        if point.y >= bounds.height {
            return self.end();
        }
        self.buffer()
            .hit(point.x.clamp(0., bounds.width), point.y)
            .map_or_else(|| self.end(), |c| Cursor::new(c.line, c.index))
    }
    /// The word around `at`: letters, digits and underscores, or else the
    /// single character there.
    pub fn word(&self, at: Cursor) -> (Cursor, Cursor) {
        let Some(line) = self.buffer().lines.get(at.line) else {
            return (at, at);
        };
        let text = line.text();
        let index = at.index.min(text.len());
        let wordy = |c: char| c.is_alphanumeric() || c == '_';
        let before = text[..index].char_indices().rev();
        let after = text[index..].char_indices();
        let mut start = index;
        for (i, c) in before {
            if !wordy(c) {
                break;
            }
            start = i;
        }
        let mut end = index;
        for (i, c) in after {
            if !wordy(c) {
                break;
            }
            end = index + i + c.len_utf8();
        }
        if start == end {
            // Not in a word: the character after the cursor.
            end = text[index..]
                .chars()
                .next()
                .map_or(index, |c| index + c.len_utf8());
        }
        (Cursor::new(at.line, start), Cursor::new(at.line, end))
    }
    /// The text from `from` to `to` as copying gives it.
    pub fn copy(&self, from: Cursor, to: Cursor) -> String {
        let at = |c: Cursor| self.text.offset(c.line, c.index);
        self.text.copy(at(from), at(to))
    }
    /// The text of `spans` and how it copies, split into lines as the
    /// layout splits it.
    fn set_text<Link>(&mut self, spans: &[Span<'_, Link, Font>], swaps: &[(usize, Swap)]) {
        let mut text = String::new();
        let mut ranges = Vec::with_capacity(spans.len());
        for span in spans {
            let start = text.len();
            text.push_str(&span.text);
            ranges.push(start..text.len());
        }
        let base = text.as_ptr() as usize;
        let lines = BidiParagraphs::new(&text)
            .map(|line| {
                let start = line.as_ptr() as usize - base;
                start..start + line.len()
            })
            .collect();
        let mut swaps: Vec<_> = swaps
            .iter()
            .filter_map(|(i, swap)| Some((ranges.get(*i)?.clone(), swap.clone())))
            .collect();
        swaps.sort_by_key(|(r, _)| r.start);
        let mut hasher = std::hash::DefaultHasher::new();
        text.hash(&mut hasher);
        swaps.hash(&mut hasher);
        self.fingerprint = hasher.finish();
        self.text = Text::new(text, lines, swaps);
        self.slice = None;
    }
}

impl<Link: Clone + 'static, Message> Widget<Message, Theme, Renderer>
    for Selectable<'_, Link, Message>
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State<Link>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::<Link> {
            spans: Vec::new(),
            span_pressed: None,
            swaps: Vec::new(),
            part: Part::default(),
            clocks: Vec::new(),
        })
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let state = tree.state.downcast_mut::<State<Link>>();
        let spans = self.spans.as_ref().as_ref();
        layout::sized(limits, Length::Shrink, Length::Shrink, |limits| {
            let bounds = limits.max();
            let size = self.size.unwrap_or_else(|| renderer.default_size());
            let font = self.font.unwrap_or_else(|| renderer.default_font());
            let (line_height, wrapping) = (self.line_height, self.wrapping);
            let text = |content| text(content, bounds, size, line_height, font, wrapping);
            if state.spans != spans || state.swaps != self.swaps {
                state.part.paragraph = Paragraph::with_spans(text(spans));
                state.spans = spans.iter().cloned().map(Span::to_static).collect();
                state.swaps.clone_from(&self.swaps);
                // The text changed: a share of an old selection no longer
                // fits it (the timeline gives it a new one if it still has one).
                state.part.set_text(spans, &self.swaps);
            } else {
                match state.part.paragraph.compare(self::text(
                    (),
                    bounds,
                    size,
                    line_height,
                    font,
                    wrapping,
                )) {
                    iced::advanced::text::Difference::None => {}
                    iced::advanced::text::Difference::Bounds => state.part.paragraph.resize(bounds),
                    iced::advanced::text::Difference::Shape => {
                        state.part.paragraph = Paragraph::with_spans(text(spans));
                    }
                }
            }
            state.part.paragraph.min_bounds()
        })
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        defaults: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        if !layout.bounds().intersects(viewport) {
            return;
        }
        let state = tree.state.downcast_ref::<State<Link>>();
        let translation = layout.position() - Point::ORIGIN;
        if let Some((start, end)) = state.part.slice {
            for run in state.part.buffer().layout_runs() {
                if let Some((x, width)) = run.highlight(start, end) {
                    // An empty line inside the selection still shows a sliver.
                    let width = if width < 1. && run.line_i > start.line && run.line_i < end.line {
                        4.
                    } else {
                        width
                    };
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds: Rectangle::new(
                                Point::new(x, run.line_top),
                                Size::new(width, run.line_height),
                            ) + translation,
                            ..Default::default()
                        },
                        SELECTION,
                    );
                }
            }
        }
        let style = text_widget::Style { color: self.color };
        for (index, span) in self.spans().iter().enumerate() {
            let hovered = self.on_link_click.is_some() && Some(index) == self.hovered_link;
            if span.highlight.is_none() && !span.underline && !span.strikethrough && !hovered {
                continue;
            }
            let regions = state.part.paragraph.span_bounds(index);
            if let Some(highlight) = span.highlight {
                for bounds in &regions {
                    let bounds = Rectangle::new(
                        bounds.position() - Vector::new(span.padding.left, span.padding.top),
                        bounds.size() + Size::new(span.padding.x(), span.padding.y()),
                    );
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds: bounds + translation,
                            border: highlight.border,
                            ..Default::default()
                        },
                        highlight.background,
                    );
                }
            }
            if span.underline || span.strikethrough || hovered {
                let size = span.size.or(self.size).unwrap_or(renderer.default_size());
                let line_height = span
                    .line_height
                    .unwrap_or(self.line_height)
                    .to_absolute(size);
                let color = span.color.or(style.color).unwrap_or(defaults.text_color);
                let baseline =
                    translation + Vector::new(0.0, size.0 + (line_height.0 - size.0) / 2.0);
                let mut line = |drop: f32| {
                    for bounds in &regions {
                        renderer.fill_quad(
                            renderer::Quad {
                                bounds: Rectangle::new(
                                    bounds.position() + baseline - Vector::new(0.0, drop),
                                    Size::new(bounds.width, 1.0),
                                ),
                                ..Default::default()
                            },
                            color,
                        );
                    }
                };
                if span.underline || hovered {
                    line(size.0 * 0.08);
                }
                if span.strikethrough {
                    line(size.0 / 2.0);
                }
            }
        }
        text_widget::draw(
            renderer,
            defaults,
            layout.bounds(),
            &state.part.paragraph,
            style,
            viewport,
        );
        // Each picture fills the square its span makes, centred on the line.
        for (i, (index, picture)) in self.images.iter().enumerate() {
            let handle = match picture {
                Picture::Still(handle) => handle,
                Picture::Moving(frames) => match state.clocks.get(i) {
                    Some(Some(clock)) => clock.frame(frames),
                    _ => &frames.frames[0].0,
                },
            };
            for bounds in state.part.paragraph.span_bounds(*index) {
                let side = bounds.width.min(bounds.height);
                if side < 1. {
                    continue;
                }
                let square = Rectangle::new(
                    Point::new(
                        bounds.x + (bounds.width - side) / 2.,
                        bounds.y + (bounds.height - side) / 2.,
                    ),
                    Size::new(side, side),
                ) + translation;
                iced::advanced::image::Renderer::draw_image(
                    renderer,
                    iced::advanced::image::Image::new(handle.clone()),
                    square,
                    *viewport,
                );
            }
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let state = tree.state.downcast_mut::<State<Link>>();
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let visible = viewport.intersects(&bounds);
            state.clocks.resize_with(self.images.len(), || None);
            for ((_, picture), clock) in self.images.iter().zip(&mut state.clocks) {
                match picture {
                    Picture::Moving(frames) => clock
                        .get_or_insert_with(|| Clock::new(frames))
                        .tick(frames, *now, visible, shell),
                    Picture::Still(_) => *clock = None,
                }
            }
        }
        let was_hovered = self.hovered_link.is_some();
        self.hovered_link = cursor.position_in(bounds).and_then(|at| {
            let span = state.part.paragraph.hit_span(at)?;
            self.spans.as_ref().as_ref().get(span)?.link.as_ref()?;
            self.on_link_click.as_ref().map(|_| span)
        });
        if was_hovered != self.hovered_link.is_some() {
            shell.request_redraw();
        }
        match event {
            // A press on a link is the link's; the timeline's selection
            // takes any other (`view/selection.rs`).
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if self.hovered_link.is_some() =>
            {
                state.span_pressed = self.hovered_link;
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let (Some(span), Some(on_click)) =
                    (state.span_pressed.take(), &self.on_link_click)
                    && Some(span) == self.hovered_link
                    && let Some(link) = self
                        .spans
                        .as_ref()
                        .as_ref()
                        .get(span)
                        .and_then(|s| s.link.clone())
                {
                    shell.publish(on_click(link));
                }
            }
            _ => {}
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        _renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let state = tree.state.downcast_mut::<State<Link>>();
        operation.custom(None, layout.bounds(), &mut state.part);
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        if self.hovered_link.is_some() {
            mouse::Interaction::Pointer
        } else if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Text
        } else {
            mouse::Interaction::None
        }
    }
}

fn text<C>(
    content: C,
    bounds: Size,
    size: Pixels,
    line_height: LineHeight,
    font: Font,
    wrapping: Wrapping,
) -> iced::advanced::Text<C, Font> {
    iced::advanced::Text {
        content,
        bounds,
        size,
        line_height,
        font,
        align_x: text_widget::Alignment::Default,
        align_y: alignment::Vertical::Top,
        shaping: Shaping::Advanced,
        wrapping,
    }
}

impl<'a, Link: Clone + 'static, Message: 'a> From<Selectable<'a, Link, Message>>
    for Element<'a, Message, Theme, Renderer>
{
    fn from(text: Selectable<'a, Link, Message>) -> Self {
        Element::new(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(spans: &[Span<'_, (), Font>], swaps: &[(usize, Swap)]) -> Part {
        let mut part = Part {
            paragraph: Paragraph::with_spans(text(
                spans,
                Size::new(400., 400.),
                Pixels(16.),
                LineHeight::default(),
                Font::DEFAULT,
                Wrapping::Word,
            )),
            ..Part::default()
        };
        part.set_text(spans, swaps);
        part
    }

    #[test]
    fn a_double_click_takes_the_word_and_a_drag_copies_across_lines() {
        let s = part(&[Span::new("hello brave_new world, ok?\nsecond line")], &[]);
        let (a, b) = s.word(Cursor::new(0, 9));
        assert_eq!((a.index, b.index), (6, 15), "brave_new");
        // Just after a word: that word; off one: the character there.
        let (a, b) = s.word(Cursor::new(0, 21));
        assert_eq!((a.index, b.index), (16, 21), "world");
        let (a, b) = s.word(Cursor::new(0, 22));
        assert_eq!((a.index, b.index), (22, 23), "the space");
        assert_eq!(
            s.copy(Cursor::new(0, 6), Cursor::new(1, 6)),
            "brave_new world, ok?\nsecond"
        );
        assert_eq!(
            s.copy(s.start(), s.end()),
            "hello brave_new world, ok?\nsecond line"
        );
    }

    #[test]
    fn a_drag_past_the_paragraph_stops_at_its_ends() {
        let s = part(&[Span::new("one line")], &[]);
        let size = Size::new(400., 22.);
        assert_eq!(s.hit(Point::new(50., -30.), size), Cursor::new(0, 0));
        assert_eq!(s.hit(Point::new(5., 90.), size), Cursor::new(0, 8));
    }

    #[test]
    fn spans_copy_as_their_swaps_say_across_the_layouts_lines() {
        // A line break inside a span, a custom emoji and "(edited)".
        let s = part(
            &[
                Span::new("hi\nthere "),
                Span::new(crate::rich::EMOTE),
                Span::new(" (edited)"),
            ],
            &[
                (1, Swap::Whole(":blob:".into())),
                (2, Swap::Whole(String::new())),
            ],
        );
        assert_eq!(s.end(), Cursor::new(1, "there ".len() + 3 + 9));
        assert_eq!(s.copy(s.start(), s.end()), "hi\nthere :blob:");
        assert_eq!(s.copy(Cursor::new(1, 2), Cursor::new(1, 7)), "ere :blob:");
        let other = part(
            &[Span::new("hi\nthere "), Span::new(crate::rich::EMOTE)],
            &[],
        );
        assert_ne!(s.fingerprint, other.fingerprint);
    }
}
