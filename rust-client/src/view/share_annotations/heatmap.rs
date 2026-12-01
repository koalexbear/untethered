//! A small, linearly filtered density image. Add weighted clicks first, then
//! blur the combined field: nearby clicks share a ridge instead of layering
//! translucent circles. Fixed colour levels keep a cooling hotspot cooling
//! even when it is the only one on screen.
use crate::desktop_call::annotations::{Click, History};
use iced::{
    Size,
    time::{Duration, Instant},
    widget::image::Handle,
};
use std::collections::VecDeque;

pub(super) const TICK: Duration = Duration::from_millis(120);
const LONG_EDGE: f32 = 160.;

struct Image {
    track: String,
    size: (usize, usize),
    window: History,
    made: Instant,
    handle: Handle,
}

#[derive(Default)]
pub(super) struct Cache(Option<Image>);

impl Cache {
    pub(super) fn image(
        &mut self,
        track: &str,
        source: Size,
        window: History,
        clicks: &VecDeque<Click>,
        now: Instant,
    ) -> Option<&Handle> {
        let duration = window.duration();
        if clicks
            .back()
            .is_none_or(|c| now.saturating_duration_since(c.at) >= duration)
        {
            self.0 = None;
            return None;
        }
        let scale = LONG_EDGE / source.width.max(source.height);
        let size = (
            (source.width * scale).round().max(2.) as usize,
            (source.height * scale).round().max(2.) as usize,
        );
        if self.0.as_ref().is_none_or(|i| {
            i.track != track
                || i.size != size
                || i.window != window
                || now.saturating_duration_since(i.made) >= TICK
        }) {
            let samples = clicks
                .iter()
                .rev()
                .take_while(|c| now.saturating_duration_since(c.at) < duration)
                .map(|c| {
                    (
                        c.point,
                        weight(now.saturating_duration_since(c.at), duration),
                    )
                });
            let field = density(size, samples);
            let rgba: Vec<u8> = field.into_iter().flat_map(colour).collect();
            self.0 = Some(Image {
                track: track.to_owned(),
                size,
                window,
                made: now,
                handle: Handle::from_rgba(size.0 as u32, size.1 as u32, rgba),
            });
        }
        self.0.as_ref().map(|i| &i.handle)
    }
}

fn weight(age: Duration, window: Duration) -> f32 {
    let remaining = (1. - age.as_secs_f32() / window.as_secs_f32()).clamp(0., 1.);
    remaining * remaining * (3. - 2. * remaining)
}

fn density(
    (width, height): (usize, usize),
    samples: impl Iterator<Item = ([u16; 2], f32)>,
) -> Vec<f32> {
    let mut bins = vec![0.; width * height];
    for ([x, y], weight) in samples {
        let x = f32::from(x) / 65535. * (width - 1) as f32;
        let y = f32::from(y) / 65535. * (height - 1) as f32;
        // Bilinear deposition avoids snapping to cell centres.
        for (dy, wy) in [(0, 1. - y.fract()), (1, y.fract())] {
            for (dx, wx) in [(0, 1. - x.fract()), (1, x.fract())] {
                let i =
                    (y as usize + dy).min(height - 1) * width + (x as usize + dx).min(width - 1);
                bins[i] += weight * wx * wy;
            }
        }
    }
    // Equal radius in both image axes, including on portrait shares.
    let sigma = (width.min(height) as f32 * 0.055).max(1.);
    let radius = (sigma * 3.).ceil() as usize;
    let kernel: Vec<f32> = (0..=radius)
        .map(|d| (-0.5 * (d as f32 / sigma).powi(2)).exp())
        .collect();
    let mut horizontal = vec![0.; bins.len()];
    for (i, &v) in bins.iter().enumerate().filter(|(_, v)| **v > 0.) {
        let x = i % width;
        let row = i - x;
        for tx in x.saturating_sub(radius)..=(x + radius).min(width - 1) {
            horizontal[row + tx] += v * kernel[x.abs_diff(tx)];
        }
    }
    bins.fill(0.);
    for (i, &v) in horizontal.iter().enumerate().filter(|(_, v)| **v > 0.) {
        let (x, y) = (i % width, i / width);
        for ty in y.saturating_sub(radius)..=(y + radius).min(height - 1) {
            bins[ty * width + x] += v * kernel[y.abs_diff(ty)];
        }
    }
    bins
}

fn colour(density: f32) -> [u8; 4] {
    // Interpolate cool blue → cyan → amber → red. Alpha also rises with
    // density, leaving quiet areas completely transparent.
    let ramp = [
        [55., 122., 250.],
        [53., 217., 219.],
        [255., 203., 71.],
        [252., 75., 49.],
    ];
    let level = 3. * density / (density + 1.8);
    let i = (level as usize).min(2);
    let t = level - i as f32;
    let channel = |k: usize| (ramp[i][k] + t * (ramp[i + 1][k] - ramp[i][k])) as u8;
    [
        channel(0),
        channel(1),
        channel(2),
        (225. * density / (density + 0.65)) as u8,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nearby_clicks_combine_between_peaks_and_cool_to_transparent() {
        let at = Duration::from_secs;
        assert_eq!(weight(at(0), at(10)), 1.);
        assert_eq!(weight(at(5), at(10)), 0.5);
        assert_eq!(weight(at(30), at(10)), 0.);
        let samples = [([29491, 32768], 1.), ([36044, 32768], 1.)];
        let field = density((81, 81), samples.into_iter());
        let mid = 40 * 81 + 40;
        assert!(field[mid] > field[mid - 4] && field[mid] > 1.);
        assert!(field[mid - 10] > field[mid - 11] && field[mid - 11] > field[mid - 12]);
        assert_eq!(colour(field[0])[3], 0);
        assert!(colour(4.)[0] > colour(1.)[0]);
    }
}
