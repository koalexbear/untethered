//! Selection across messages (ROADMAP M14), as on Discord: a selection runs
//! from where a drag started to where it is now, through every paragraph in
//! between, and copies their text in order, a line each. This is the text
//! side of it; `view/selection.rs` follows the pointer and
//! `view/selectable.rs` draws each paragraph's share.
use std::ops::Range;

/// What copying part of a paragraph gives in place of what it shows.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Swap {
    /// Something that stands for this, copied whole once any of it is
    /// selected: a custom emoji's `:shortcode:` for the dash drawn under its
    /// picture, a mention's `@name`. Empty for what copying leaves out, such
    /// as "(edited)".
    Whole(String),
    /// Text shown character for character as something else: a hidden
    /// spoiler, drawn as x's, copies as what it hides.
    Chars(String),
}

/// A paragraph's text as copying sees it: the lines its layout has, and
/// stretches that copy as something else.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Text {
    text: String,
    /// Each line's bytes, without its line ending.
    lines: Vec<Range<usize>>,
    /// In order and apart.
    swaps: Vec<(Range<usize>, Swap)>,
}

impl Text {
    /// `lines` must split `text` as the paragraph's layout does; `swaps`
    /// come in order and apart (others are left out).
    pub fn new(text: String, lines: Vec<Range<usize>>, swaps: Vec<(Range<usize>, Swap)>) -> Self {
        let mut kept: Vec<(Range<usize>, Swap)> = Vec::with_capacity(swaps.len());
        for (range, swap) in swaps {
            let after = kept.last().is_none_or(|(r, _)| r.end <= range.start);
            if after && range.start < range.end && text.get(range.clone()).is_some() {
                kept.push((range, swap));
            }
        }
        let lines = if lines.is_empty() {
            std::iter::once(0..0).collect()
        } else {
            lines
        };
        Self {
            text,
            lines,
            swaps: kept,
        }
    }

    /// Lines split at line breaks, as the layout splits them for text
    /// with only `\n` in it (tests).
    #[cfg(test)]
    pub fn plain(text: &str) -> Self {
        let mut lines = Vec::new();
        let mut start = 0;
        for (i, c) in text.char_indices() {
            if c == '\n' {
                lines.push(start..i);
                start = i + 1;
            }
        }
        lines.push(start..text.len());
        Self::new(text.to_owned(), lines, Vec::new())
    }

    #[cfg(test)]
    fn with(mut self, range: Range<usize>, swap: Swap) -> Self {
        self.swaps.push((range, swap));
        self.swaps.sort_by_key(|(r, _)| r.start);
        self
    }

    /// The offset of byte `index` of line `line`, held to the text.
    pub fn offset(&self, line: usize, index: usize) -> usize {
        match self.lines.get(line) {
            Some(r) => r.start + index.min(r.len()),
            None => self.text.len(),
        }
    }

    /// The end of the last line.
    #[cfg(test)]
    pub fn end(&self) -> usize {
        self.lines.last().map_or(0, |r| r.end)
    }

    /// The text from `from` to `to` as copying gives it: its lines joined
    /// by `\n`, with what's swapped in place of what's shown.
    pub fn copy(&self, from: usize, to: usize) -> String {
        let (from, to) = (from.min(to), to.max(from));
        let mut out = String::new();
        let mut first = true;
        for line in &self.lines {
            if line.end < from || line.start > to || (line.start == to && from < to) {
                continue;
            }
            if !first {
                out.push('\n');
            }
            first = false;
            let (a, b) = (from.max(line.start), to.min(line.end));
            if a < b {
                self.swapped(a, b, &mut out);
            }
        }
        out
    }

    fn swapped(&self, from: usize, to: usize, out: &mut String) {
        let mut at = from;
        for (range, swap) in &self.swaps {
            if range.end <= from || range.start >= to {
                continue;
            }
            let (a, b) = (range.start.max(from), range.end.min(to));
            out.push_str(self.text.get(at..a).unwrap_or_default());
            match swap {
                Swap::Whole(with) => out.push_str(with),
                Swap::Chars(with) => {
                    let skip = self
                        .text
                        .get(range.start..a)
                        .map_or(0, |s| s.chars().count());
                    let take = self.text.get(a..b).map_or(0, |s| s.chars().count());
                    out.extend(with.chars().skip(skip).take(take));
                }
            }
            at = b;
        }
        out.push_str(self.text.get(at..to).unwrap_or_default());
    }
}

/// What of part `i`, which runs from `first` to `last`, a selection from
/// `start` to `end` covers. Places are (part, position in it), in order.
pub fn covered<P: Copy + Ord>(
    i: usize,
    (start, end): ((usize, P), (usize, P)),
    first: P,
    last: P,
) -> Option<(P, P)> {
    let (from, to) = if start <= end {
        (start, end)
    } else {
        (end, start)
    };
    if i < from.0 || i > to.0 {
        return None;
    }
    let a = if i == from.0 { from.1 } else { first };
    let b = if i == to.0 { to.1 } else { last };
    (a < b).then_some((a, b))
}

/// The text a selection copies: each part's share ([`Text::copy`]), in
/// order, a line each; nothing when that's empty.
pub fn copied(shares: impl IntoIterator<Item = String>) -> Option<String> {
    let text = shares.into_iter().collect::<Vec<_>>().join("\n");
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_copies_its_lines() {
        let t = Text::plain("hello brave world\nsecond line\nthird");
        assert_eq!(t.copy(6, 11), "brave");
        assert_eq!(t.copy(11, 6), "brave", "either way round");
        assert_eq!(t.copy(6, t.offset(1, 6)), "brave world\nsecond");
        assert_eq!(t.copy(0, t.end()), "hello brave world\nsecond line\nthird");
        // From the very end of a line: only the break.
        assert_eq!(t.copy(t.offset(0, 99), t.offset(1, 3)), "\nsec");
        assert_eq!(t.copy(3, 3), "");
        assert_eq!(t.offset(7, 0), t.end(), "past the last line");
    }

    #[test]
    fn swaps_copy_what_they_stand_for() {
        // "hi — @x Bob (edited)": a custom emoji, a mention and the marker.
        let t = Text::plain("hi \u{2014} Bob (edited)")
            .with(3..6, Swap::Whole(":blob:".into()))
            .with(7..10, Swap::Whole("@Bob".into()))
            .with(10..19, Swap::Whole(String::new()));
        assert_eq!(t.copy(0, t.end()), "hi :blob: @Bob");
        // Any of a whole swap brings all of it.
        assert_eq!(t.copy(8, 9), "@Bob");
        assert_eq!(t.copy(0, 2), "hi");
    }

    #[test]
    fn a_hidden_spoiler_copies_what_it_hides() {
        // x's for "hé end", its space kept (a no-break one: two bytes, as
        // é is, to check the counting).
        let t = Text::plain("see xx\u{a0}xxx!").with(4..11, Swap::Chars("hé\u{a0}end".into()));
        assert_eq!(t.copy(0, t.end()), "see hé\u{a0}end!");
        // Part of it: the same characters of what it hides.
        assert_eq!(t.copy(5, 9), "é\u{a0}e");
    }

    #[test]
    fn swaps_out_of_order_or_outside_the_text_are_dropped() {
        let t = Text::new(
            "abcdef".into(),
            std::iter::once(0..6).collect(),
            vec![
                (2..4, Swap::Whole("X".into())),
                (1..3, Swap::Whole("Y".into())),
                (5..9, Swap::Whole("Z".into())),
            ],
        );
        assert_eq!(t.copy(0, 6), "abXef");
        assert_eq!(
            Text::new(String::new(), Vec::new(), Vec::new()).copy(0, 0),
            ""
        );
    }

    #[test]
    fn a_selection_covers_each_part_between_its_ends() {
        let ends = ((1, 4), (3, 2));
        assert_eq!(covered(0, ends, 0, 9), None);
        assert_eq!(covered(1, ends, 0, 9), Some((4, 9)), "from the start on");
        assert_eq!(covered(2, ends, 0, 7), Some((0, 7)), "all of a middle part");
        assert_eq!(covered(3, ends, 0, 5), Some((0, 2)), "up to the end");
        assert_eq!(covered(4, ends, 0, 5), None);
        // Dragged upward: the same.
        assert_eq!(covered(1, ((3, 2), (1, 4)), 0, 9), Some((4, 9)));
        // Within one part, and nothing at all.
        assert_eq!(covered(2, ((2, 5), (2, 1)), 0, 9), Some((1, 5)));
        assert_eq!(covered(2, ((2, 5), (2, 5)), 0, 9), None);
        // Starting at a part's very end covers none of it.
        assert_eq!(covered(1, ((1, 9), (2, 3)), 0, 9), None);
    }

    #[test]
    fn three_messages_copy_in_order_a_line_each() {
        let one = Text::plain("first message");
        let two = Text::plain("second message\nwith two lines");
        let three = Text::plain("third message");
        let ends = ((0, 6), (2, 5));
        let parts = [&one, &two, &three];
        let copy = |ends| {
            copied(
                parts
                    .iter()
                    .enumerate()
                    .filter_map(|(i, t)| covered(i, ends, 0, t.end()).map(|(a, b)| t.copy(a, b))),
            )
        };
        assert_eq!(
            copy(ends).as_deref(),
            Some("message\nsecond message\nwith two lines\nthird")
        );
        // Up from the third into the first: the same order.
        assert_eq!(copy(((2, 5), (0, 6))), copy(ends));
        // From the end of one message to the start of the next: nothing.
        assert_eq!(copy(((0, one.end()), (1, 0))), None);
    }
}
