//! The monochrome Yapwing swift, with unread and call marks in the corners.
//! Rendered at the requested size for Linux tray hosts and Windows.
use super::{Badge, Snapshot};

const LIME: [u8; 3] = [0xb9, 0xf3, 0x43];
const WHITE: [u8; 3] = [0xff, 0xff, 0xff];
const RED: [u8; 3] = [0xf2, 0x3f, 0x43];
const GREEN: [u8; 3] = [0x23, 0xa5, 0x5a];
const GREY: [u8; 3] = [0x80, 0x84, 0x8e];

/// Straight (not premultiplied) RGBA, row by row.
pub struct Image {
    pub size: u32,
    pub rgba: Vec<u8>,
}

/// A mark in a corner: its centre, radius and colour, and the clear gap
/// around it that keeps it apart from the swift.
struct Dot {
    x: f32,
    y: f32,
    r: f32,
    color: [u8; 3],
}
impl Dot {
    const GAP: f32 = 0.07;
    fn covers(&self, x: f32, y: f32, grow: f32) -> bool {
        let (dx, dy) = (x - self.x, y - self.y);
        dx * dx + dy * dy <= (self.r + grow) * (self.r + grow)
    }
}

fn marks(s: &Snapshot) -> (Option<Dot>, Option<Dot>) {
    let badge = match s.badge {
        Badge::Mentions(_) => Some(Dot {
            x: 0.78,
            y: 0.22,
            r: 0.2,
            color: RED,
        }),
        Badge::Unread => Some(Dot {
            x: 0.8,
            y: 0.2,
            r: 0.14,
            color: WHITE,
        }),
        Badge::None => None,
    };
    let call = if s.ringing.is_some() {
        Some(GREEN)
    } else {
        s.call
            .as_ref()
            .map(|c| if c.muted || c.deafened { GREY } else { GREEN })
    }
    .map(|color| Dot {
        x: 0.8,
        y: 0.8,
        r: 0.17,
        color,
    });
    (badge, call)
}

/// Inside a rounded rectangle from (x0, y0) to (x1, y1).
fn rounded(x: f32, y: f32, (x0, y0, x1, y1): (f32, f32, f32, f32), r: f32) -> bool {
    let dx = (x0 + r - x).max(x - (x1 - r)).max(0.);
    let dy = (y0 + r - y).max(y - (y1 - r)).max(0.);
    x >= x0 && x <= x1 && y >= y0 && y <= y1 && dx * dx + dy * dy <= r * r
}
/// Inside the triangle a, b, c.
fn triangle(p: (f32, f32), a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
    let side = |(ax, ay): (f32, f32), (bx, by): (f32, f32)| {
        (bx - ax) * (p.1 - ay) - (by - ay) * (p.0 - ax)
    };
    let (d1, d2, d3) = (side(a, b), side(b, c), side(c, a));
    let negative = d1 < 0. || d2 < 0. || d3 < 0.;
    let positive = d1 > 0. || d2 > 0. || d3 > 0.;
    !(negative && positive)
}

/// The colour at a point of the unit square, or None where it's clear.
fn sample(x: f32, y: f32, badge: Option<&Dot>, call: Option<&Dot>) -> Option<[u8; 3]> {
    for dot in [badge, call].into_iter().flatten() {
        if dot.covers(x, y, 0.) {
            return Some(dot.color);
        }
        if dot.covers(x, y, Dot::GAP) {
            return None;
        }
    }
    let point = (x, y);
    let wing = triangle(point, (0.13, 0.21), (0.66, 0.39), (0.62, 0.65));
    let tail = triangle(point, (0.04, 0.43), (0.53, 0.44), (0.59, 0.67))
        || triangle(point, (0.14, 0.76), (0.50, 0.48), (0.64, 0.66));
    let body = rounded(x, y, (0.38, 0.38, 0.84, 0.72), 0.15);
    let head = rounded(x, y, (0.66, 0.32, 0.87, 0.54), 0.10);
    let beak = triangle(point, (0.82, 0.37), (0.96, 0.43), (0.82, 0.48));

    // The speech bubble is cut out of the silhouette, leaving a single dot.
    let bubble = rounded(x, y, (0.50, 0.49, 0.75, 0.65), 0.07)
        || triangle(point, (0.55, 0.60), (0.64, 0.63), (0.54, 0.70));
    let speech_dot = rounded(x, y, (0.59, 0.53, 0.67, 0.61), 0.04);
    let eye = rounded(x, y, (0.76, 0.36, 0.82, 0.42), 0.03);
    ((wing || tail || body || head || beak) && (!bubble || speech_dot) && !eye).then_some(LIME)
}

/// Draw the icon `size` pixels square, smoothing edges with 4×4 samples.
pub fn draw(size: u32, s: &Snapshot) -> Image {
    const N: u32 = 4;
    let (badge, call) = marks(s);
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for px in 0..size {
            let (mut r, mut g, mut b, mut hits) = (0u32, 0u32, 0u32, 0u32);
            for sy in 0..N {
                for sx in 0..N {
                    let x = (px as f32 + (sx as f32 + 0.5) / N as f32) / size as f32;
                    let y = (py as f32 + (sy as f32 + 0.5) / N as f32) / size as f32;
                    if let Some(c) = sample(x, y, badge.as_ref(), call.as_ref()) {
                        r += c[0] as u32;
                        g += c[1] as u32;
                        b += c[2] as u32;
                        hits += 1;
                    }
                }
            }
            // Average the covered samples' colour; coverage is the alpha.
            let average = |sum: u32| sum.checked_div(hits).unwrap_or(0) as u8;
            rgba.extend([
                average(r),
                average(g),
                average(b),
                (hits * 255 / (N * N)) as u8,
            ]);
        }
    }
    Image { size, rgba }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tray::Call;

    fn pixel(img: &Image, x: f32, y: f32) -> [u8; 4] {
        let (px, py) = ((x * img.size as f32) as u32, (y * img.size as f32) as u32);
        let i = ((py * img.size + px) * 4) as usize;
        img.rgba[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn marks_follow_the_badge_and_the_call() {
        let plain = draw(32, &Snapshot::default());
        assert_eq!(pixel(&plain, 0.44, 0.44), [0xb9, 0xf3, 0x43, 255], "swift");
        assert_eq!(pixel(&plain, 0.55, 0.55)[3], 0, "speech bubble cutout");
        assert_eq!(
            pixel(&plain, 0.63, 0.57),
            [0xb9, 0xf3, 0x43, 255],
            "speech dot"
        );
        assert_eq!(pixel(&plain, 0.02, 0.98)[3], 0, "clear outside the swift");

        let busy = Snapshot {
            badge: Badge::Mentions(2),
            call: Some(Call {
                place: "general".into(),
                muted: false,
                deafened: false,
            }),
            ..Default::default()
        };
        let img = draw(32, &busy);
        assert_eq!(
            pixel(&img, 0.78, 0.22),
            [0xf2, 0x3f, 0x43, 255],
            "mention dot"
        );
        assert_eq!(pixel(&img, 0.8, 0.8), [0x23, 0xa5, 0x5a, 255], "call dot");

        let muted = Snapshot {
            badge: Badge::Unread,
            call: busy.call.clone().map(|c| Call { muted: true, ..c }),
            ..Default::default()
        };
        let img = draw(32, &muted);
        assert_eq!(pixel(&img, 0.8, 0.2), [0xff, 0xff, 0xff, 255], "unread dot");
        assert_eq!(pixel(&img, 0.8, 0.8), [0x80, 0x84, 0x8e, 255], "muted call");
    }

    #[test]
    fn draws_every_size_a_tray_asks_for() {
        for size in [16, 22, 24, 32, 48, 64] {
            assert_eq!(
                draw(size, &Snapshot::default()).rgba.len(),
                (size * size * 4) as usize
            );
        }
    }
}
