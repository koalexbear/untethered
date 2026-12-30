//! Message bodies with formatting ([`crate::rich`]): spans for inline styles,
//! and their own blocks for code, quotes and lists.
use super::{
    El, Msg,
    icons::{Icon, icon},
    line_rule, plain, surface,
};
use crate::palette::pal;
use crate::{
    App,
    engine::Delivery,
    highlight::Painted,
    rich::{Block, Link, Run},
    rooms::{Notice, Post, Room},
    selection::Swap,
};
use iced::{
    Border, Color, Fill, Font, Length, Padding, font,
    widget::{Column, button, column, container, hover, row, span, text, text::Span},
};

const SANS: Font = Font::with_name("Liberation Sans");
const MONO: Font = Font::with_name("Liberation Mono");
/// The text size of a message of only emoji, as Discord's jumbo emoji
/// (jumbo.rs); custom emoji draw at 1.375 times it, about 48 px.
const JUMBO: f32 = 36.;
const LINE: f32 = 1.375;

struct Context<'a> {
    app: &'a App,
    /// The message's event; spoilers in a message not yet sent can't open.
    event: Option<&'a str>,
    /// Paragraphs' text size.
    size: f32,
    /// The chat font size over its default (Appearance, settings.rs), for
    /// the sizes besides paragraphs'.
    scale: f32,
    /// An action (`/me`): its text in italics, as Discord shows it.
    italic: bool,
}
impl Context<'_> {
    fn revealed(&self, spoiler: u16) -> bool {
        self.event
            .and_then(|e| self.app.spoilers.get(e))
            .is_some_and(|open| open.contains(&spoiler))
    }
    fn reveal(&self, spoiler: u16) -> Option<Msg> {
        self.event
            .map(|e| Msg::RevealSpoiler(e.to_owned(), spoiler))
    }
}

impl App {
    /// A message's text, formatted or plain. An action (`/me`, `m.emote`)
    /// follows "* Name", and a message of only emoji shows them larger
    /// (ROADMAP M13). "(edited)" goes after the last paragraph.
    pub(super) fn message_body<'a>(&'a self, room: &'a Room, p: &'a Post) -> El<'a> {
        if let Some(why) = p.notice {
            return notice(why, p.text(), self.font_size());
        }
        let jumbo = !p.emote && crate::jumbo::emoji_only(p.text(), p.rich.as_deref());
        let scale = self.font_size() / f32::from(crate::settings::FONT_SIZE);
        let c = Context {
            app: self,
            event: p.event_id.as_deref(),
            size: if jumbo {
                JUMBO * scale
            } else {
                self.font_size()
            },
            scale,
            italic: p.emote,
        };
        let lead = p.emote.then(|| lead(room.display(&p.sender)));
        let tail = Tail::of(p);
        if let Some(doc) = p.rich.as_deref() {
            return blocks(&c, &doc.blocks, 0, tail, lead).into();
        }
        let mut spans = lead.unwrap_or_default();
        spans.push(
            span(p.text())
                .font(italic(c.italic))
                .color(pal().text_normal),
        );
        let mut swaps = Vec::new();
        tail.push(&c, c.size, &mut spans, &mut swaps);
        super::selectable::rich(spans)
            .size(c.size)
            .line_height(LINE)
            .on_link_click(|m: Msg| m)
            .swaps(swaps)
            .into()
    }
    /// What follows a message's text, for an attachment without a caption.
    pub(super) fn message_tail(&self, p: &Post) -> Option<El<'static>> {
        let words = Tail::of(p).words();
        (!words.is_empty()).then(|| {
            let scale = self.font_size() / f32::from(crate::settings::FONT_SIZE);
            row(words
                .into_iter()
                .map(|(says, size, color)| text(says).size(size * scale).color(color).into()))
            .spacing(6)
            .into()
        })
    }
}

/// The app's own words where a message can't show: grey italics after an
/// icon, which no message can have, whatever its text and formatting.
pub(super) fn notice<'a>(why: Notice, says: impl text::IntoFragment<'a>, size: f32) -> El<'a> {
    let glyph = match why {
        Notice::Removed => Icon::Trash,
        Notice::Unreadable => Icon::Lock,
    };
    row![
        // Level with the first line, should the words need more.
        container(icon(glyph, size, pal().text_muted)).padding(Padding {
            top: size * (LINE - 1.) / 2.,
            ..Padding::ZERO
        }),
        super::selectable::rich(vec![span(says).font(italic(true)).color(pal().text_muted)])
            .size(size)
            .line_height(LINE)
            .on_link_click(|m: Msg| m)
    ]
    .spacing(6)
    .into()
}

/// The app's words after a message's text: "(edited)", and how sending it
/// goes. Small and grey (red once it failed), and never part of the text.
#[derive(Clone, Copy)]
struct Tail {
    edited: bool,
    delivery: Delivery,
}
impl Tail {
    const NONE: Self = Self {
        edited: false,
        delivery: Delivery::Sent,
    };
    fn of(p: &Post) -> Self {
        Self {
            edited: p.revision.is_some(),
            delivery: p.delivery,
        }
    }
    fn words(self) -> Vec<(&'static str, f32, Color)> {
        let mut words = Vec::new();
        if self.edited {
            words.push(("(edited)", 11., pal().text_muted));
        }
        match self.delivery {
            Delivery::Sent => {}
            Delivery::Sending => words.push(("Sending…", 12., pal().text_muted)),
            Delivery::Failed => words.push(("Failed to send", 12., pal().text_danger)),
        }
        words
    }
    /// Copying leaves them out. `size` is the text's: smaller words would
    /// otherwise make their line lower, and it would jump once they go.
    fn push<'a>(
        self,
        c: &Context<'_>,
        size: f32,
        spans: &mut Vec<Span<'a, Msg, Font>>,
        swaps: &mut Vec<(usize, Swap)>,
    ) {
        let line = text::LineHeight::Absolute((size * LINE).into());
        for (says, size, color) in self.words() {
            swaps.push((spans.len(), Swap::Whole(String::new())));
            spans.push(
                span(format!("  {says}"))
                    .size(size * c.scale)
                    .line_height(line)
                    .color(color),
            );
        }
    }
}

/// "* Name " before an action's text, as Element and IRC show `/me`.
fn lead<'a>(name: &str) -> Vec<Span<'a, Msg, Font>> {
    vec![
        span("* ").color(pal().text_normal),
        span(name.to_owned())
            .font(super::BOLD)
            .color(pal().text_strong),
        span(" ").color(pal().text_normal),
    ]
}

fn italic(on: bool) -> Font {
    Font {
        style: if on {
            font::Style::Italic
        } else {
            font::Style::Normal
        },
        ..SANS
    }
}

/// `lead` goes before the first paragraph's text, or on a line of its own
/// when the blocks start otherwise.
fn blocks<'a>(
    c: &Context<'a>,
    blocks: &'a [Block],
    depth: usize,
    tail: Tail,
    lead: Option<Vec<Span<'a, Msg, Font>>>,
) -> Column<'a, Msg> {
    let ends_in_text = matches!(
        blocks.last(),
        Some(Block::Paragraph(_) | Block::Heading(..))
    );
    let mut column = Column::new().spacing(4).width(Fill);
    let mut lead = lead;
    for (i, b) in blocks.iter().enumerate() {
        let last = i + 1 == blocks.len();
        let tail = if last && ends_in_text {
            tail
        } else {
            Tail::NONE
        };
        column = column.push(match (lead.take(), b) {
            (Some(lead), Block::Paragraph(runs)) => paragraph(c, runs, c.size, false, tail, lead),
            (Some(lead), b) => column![
                paragraph(c, &[], c.size, false, Tail::NONE, lead),
                block(c, b, depth, tail)
            ]
            .spacing(4)
            .into(),
            (None, b) => block(c, b, depth, tail),
        });
    }
    if !ends_in_text {
        for (says, size, color) in tail.words() {
            column = column.push(text(says).size(size * c.scale).color(color));
        }
    }
    column
}

fn block<'a>(c: &Context<'a>, b: &'a Block, depth: usize, tail: Tail) -> El<'a> {
    match b {
        Block::Paragraph(runs) => paragraph(c, runs, c.size, false, tail, Vec::new()),
        Block::Heading(level, runs) => {
            let size = c.scale
                * match level {
                    1 => 24.,
                    2 => 20.,
                    3 => 18.,
                    _ => 16.,
                };
            paragraph(c, runs, size, true, tail, Vec::new())
        }
        Block::Code {
            language,
            text,
            spoiler,
            painted,
        } => code(c, language.as_deref(), text, *spoiler, painted),
        Block::Quote(inner) => row![
            container(iced::widget::Space::new())
                .width(4)
                .height(Fill)
                .style(|_| surface(pal().quote_bar, 4.)),
            blocks(c, inner, depth, Tail::NONE, None)
        ]
        .spacing(12)
        // The bar fills the quote's height; without this the row takes the
        // bar's Fill and collapses inside the scrolling timeline.
        .height(Length::Shrink)
        .into(),
        Block::List { start, items } => list(c, *start, items, depth),
        Block::Rule => container(line_rule(pal().border)).padding([6, 0]).into(),
    }
}

fn paragraph<'a>(
    c: &Context<'a>,
    runs: &'a [Run],
    size: f32,
    heading: bool,
    tail: Tail,
    lead: Vec<Span<'a, Msg, Font>>,
) -> El<'a> {
    let skip = lead.len();
    let mut spans = lead;
    spans.extend(runs.iter().map(|r| styled(c, r, heading)));
    // Custom emoji (ROADMAP M11): their span is an invisible em dash a bit
    // larger than the text, and the picture is drawn over it once it's here.
    let mut images = Vec::new();
    // What copying gives (ROADMAP M14): a custom emoji's `:shortcode:`, a
    // mention's `@name`, what a hidden spoiler hides, and no "(edited)".
    let mut swaps = Vec::new();
    for (i, r) in runs.iter().enumerate() {
        let i = i + skip;
        let hidden = r.style.spoiler.is_some_and(|id| !c.revealed(id));
        if let Some(url) = &r.style.emote {
            spans[i] = std::mem::replace(&mut spans[i], span(""))
                .size(size * 1.375)
                .color(Color::TRANSPARENT);
            if !hidden && let Some(picture) = c.app.emotes.picture(url) {
                images.push((i, picture.clone()));
            }
            if let Some(name) = &r.style.emote_name {
                swaps.push((i, Swap::Whole(name.clone())));
            }
        } else if matches!(r.style.link, Some(Link::User(_))) && !r.text.starts_with('@') {
            swaps.push((i, Swap::Whole(format!("@{}", r.text))));
        } else if hidden {
            swaps.push((i, Swap::Chars(r.text.clone())));
        }
    }
    tail.push(c, size, &mut spans, &mut swaps);
    super::selectable::rich(spans)
        .size(size)
        .line_height(LINE)
        .on_link_click(|m: Msg| m)
        .images(images)
        .swaps(swaps)
        .into()
}

fn styled<'a>(c: &Context<'a>, r: &'a Run, heading: bool) -> Span<'a, Msg, Font> {
    let s = &r.style;
    let rgb = |[r, g, b]: [u8; 3]| Color::from_rgb8(r, g, b);
    let font = if s.code {
        MONO
    } else {
        Font {
            weight: if s.bold || heading {
                font::Weight::Bold
            } else {
                font::Weight::Normal
            },
            style: if s.italic || c.italic {
                font::Style::Italic
            } else {
                font::Style::Normal
            },
            ..SANS
        }
    };
    let hidden = s.spoiler.is_some_and(|id| !c.revealed(id));
    let mut out = if hidden {
        // Colour emoji ignore the text colour: hide the characters too.
        span(
            r.text
                .chars()
                .map(|ch| if ch.is_whitespace() { ch } else { 'x' })
                .collect::<String>(),
        )
    } else {
        span(r.text.as_str())
    }
    .font(font)
    .color(s.color.map_or(
        if heading {
            pal().text_strong
        } else {
            pal().text_normal
        },
        rgb,
    ))
    .underline(s.underline)
    .strikethrough(s.strike);
    if let Some(back) = s.background {
        out = out.background(rgb(back));
    }
    if s.code {
        out = out
            .size(14. * c.scale)
            .background(pal().code_bg)
            .border(Border::default().rounded(3))
            .padding([0, 2]);
    }
    match &s.link {
        Some(Link::Web(url)) => out = out.color(pal().text_link).link(Msg::OpenLink(url.clone())),
        // Profiles come with M5; until then a mention only looks like one.
        Some(Link::User(_)) => {
            out = out
                .color(pal().mention_text)
                .background(pal().mention_bg)
                .border(Border::default().rounded(3))
                .padding([0, 2]);
        }
        None => {}
    }
    match s.spoiler {
        Some(id) if hidden => {
            out = out
                .color(pal().spoiler)
                .background(pal().spoiler)
                .border(Border::default().rounded(3))
                .link_maybe(c.reveal(id));
        }
        Some(_) => out = out.background(pal().spoiler_open),
        None => {}
    }
    out
}

fn code<'a>(
    c: &Context<'a>,
    language: Option<&'a str>,
    code: &'a str,
    spoiler: Option<u16>,
    painted: &'a [Painted],
) -> El<'a> {
    let frame = |_: &iced::Theme| container::Style {
        background: Some(pal().code_bg.into()),
        border: Border {
            color: pal().code_border,
            width: 1.,
            radius: 4.into(),
        },
        ..Default::default()
    };
    if let Some(id) = spoiler.filter(|id| !c.revealed(*id)) {
        return button(
            text("Spoiler: click to show")
                .size(14)
                .color(pal().text_secondary),
        )
        .padding([10, 12])
        .width(Fill)
        .style(|_, _| button::Style {
            background: Some(pal().spoiler.into()),
            border: Border::default().rounded(4),
            ..Default::default()
        })
        .on_press_maybe(c.reveal(id))
        .into();
    }
    let block = container(
        super::selectable::rich(colored(code, painted))
            .font(MONO)
            .size(14. * c.scale)
            .line_height(LINE)
            .color(pal().text_normal)
            .wrapping(text::Wrapping::WordOrGlyph)
            .on_link_click(|m: Msg| m),
    )
    .padding(Padding {
        top: 8.,
        bottom: 8.,
        left: 10.,
        right: 10.,
    })
    .width(Fill)
    .style(frame);
    let copied = c.app.copied_code.as_deref() == Some(code);
    let mut tools = row![].spacing(8).align_y(iced::Alignment::Center);
    if let Some(language) = language {
        tools = tools.push(text(language).size(12).color(pal().text_muted));
    }
    tools = tools.push(
        button(text(if copied { "Copied" } else { "Copy" }).size(12))
            .padding([2, 8])
            .style(move |theme, status| button::Style {
                background: Some(pal().code_border.into()),
                border: Border::default().rounded(3),
                ..plain(pal().text_secondary, pal().text_strong)(theme, status)
            })
            .on_press(Msg::CopyCode(code.to_owned())),
    );
    // Like Element, the Copy button shows while the pointer is on the block.
    // At the bottom: the message toolbar covers the top right of a message.
    hover(
        block,
        container(tools)
            .align_right(Fill)
            .align_bottom(Fill)
            .padding(4),
    )
}

/// The block's text as spans, in its syntax colours where it has them
/// (highlight.rs); the rest in the block's own colour.
fn colored<'a>(code: &'a str, painted: &'a [Painted]) -> Vec<Span<'a, Msg, Font>> {
    let mut spans = Vec::with_capacity(painted.len() * 2 + 1);
    let mut at = 0;
    for (range, [r, g, b]) in painted {
        // Ranges come in order and apart; anything else is skipped.
        let Some(text) = code.get(range.clone()).filter(|_| range.start >= at) else {
            continue;
        };
        if range.start > at {
            spans.push(span(&code[at..range.start]));
        }
        spans.push(span(text).color(pal().token([*r, *g, *b])));
        at = range.end;
    }
    if at < code.len() || spans.is_empty() {
        spans.push(span(&code[at..]));
    }
    spans
}

fn list<'a>(c: &Context<'a>, start: Option<u64>, items: &'a [Vec<Block>], depth: usize) -> El<'a> {
    let last = start.map(|n| n.saturating_add(items.len() as u64));
    // Room for the widest number.
    let width = last.map_or(14., |n| 10. + 9. * n.to_string().len() as f32);
    let mut column = Column::new().spacing(2);
    for (i, item) in items.iter().enumerate() {
        let marker = match start {
            Some(n) => format!("{}.", n.saturating_add(i as u64)),
            None => ["•", "◦", "▪"][depth % 3].to_owned(),
        };
        column = column.push(
            row![
                text(marker)
                    .size(16. * c.scale)
                    .line_height(LINE)
                    .color(pal().text_normal)
                    .width(width)
                    .align_x(text::Alignment::Right),
                blocks(c, item, depth + 1, Tail::NONE, None)
            ]
            .spacing(6),
        );
    }
    column.into()
}
