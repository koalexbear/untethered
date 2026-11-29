//! What the Windows player (media_foundation.rs) does to decoded media
//! outside Media Foundation, kept free of Windows types so it's tested on
//! every platform: decoded pictures to RGBA, sound to the output's channels,
//! rate and sample format, keeping the sound in step with the clock, and
//! naming a file's container from its first bytes.
#![cfg_attr(not(windows), allow(dead_code))]
use std::time::Duration;

/// Media Foundation's times are in 100-nanosecond units.
pub fn from_hns(t: i64) -> Duration {
    Duration::from_nanos(u64::try_from(t).unwrap_or(0).saturating_mul(100))
}

pub fn to_hns(t: Duration) -> i64 {
    i64::try_from(t.as_nanos() / 100).unwrap_or(i64::MAX)
}

/// A decoded picture's sample layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pixels {
    /// Blue, green, red and an unused byte (MFVideoFormat_RGB32).
    Rgb32,
    /// A luma plane, then one of interleaved U and V at half size.
    Nv12,
    /// Luma, then U, then V planes at half size (I420 and IYUV).
    I420,
    /// Luma, then V, then U.
    Yv12,
    /// Packed Y0 U Y1 V, chroma halved across.
    Yuy2,
}

/// Which colours a YUV picture's numbers mean (MF_MT_YUV_MATRIX).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Matrix {
    Bt601,
    Bt709,
    Bt2020,
    Smpte240m,
}

impl Matrix {
    /// Media Foundation's MFVideoTransferMatrix; unknown is BT.709 for HD
    /// and BT.601 below, as players guess.
    pub fn from_mf(value: Option<u32>, height: u32) -> Self {
        match value {
            Some(1) => Self::Bt709,
            Some(2) => Self::Bt601,
            Some(3) => Self::Smpte240m,
            Some(4 | 5) => Self::Bt2020,
            _ if height >= 720 => Self::Bt709,
            _ => Self::Bt601,
        }
    }

    /// The red and blue weights of luma.
    fn weights(self) -> (f64, f64) {
        match self {
            Self::Bt601 => (0.299, 0.114),
            Self::Bt709 => (0.2126, 0.0722),
            Self::Bt2020 => (0.2627, 0.0593),
            Self::Smpte240m => (0.212, 0.087),
        }
    }
}

/// YUV to RGB in 16.16 fixed point, for one matrix and range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Yuv {
    y: i32,
    offset: i32,
    rv: i32,
    gu: i32,
    gv: i32,
    bu: i32,
}

impl Yuv {
    /// `full_range`: 0 to 255 (MFNominalRange_0_255) rather than video's
    /// 16 to 235.
    pub fn new(matrix: Matrix, full_range: bool) -> Self {
        let (kr, kb) = matrix.weights();
        let kg = 1. - kr - kb;
        let (luma, chroma, offset) = if full_range {
            (1., 1., 0)
        } else {
            (255. / 219., 255. / 224., 16)
        };
        let fixed = |v: f64| (v * 65536.).round() as i32;
        Self {
            y: fixed(luma),
            offset,
            rv: fixed(chroma * 2. * (1. - kr)),
            gu: fixed(chroma * 2. * (1. - kb) * kb / kg),
            gv: fixed(chroma * 2. * (1. - kr) * kr / kg),
            bu: fixed(chroma * 2. * (1. - kb)),
        }
    }

    #[inline]
    fn rgba(&self, y: u8, u: u8, v: u8) -> [u8; 4] {
        let l = (i32::from(y) - self.offset) * self.y + 32768;
        let (d, e) = (i32::from(u) - 128, i32::from(v) - 128);
        let c = |x: i32| (x >> 16).clamp(0, 255) as u8;
        [
            c(l + self.rv * e),
            c(l - self.gu * d - self.gv * e),
            c(l + self.bu * d),
            255,
        ]
    }
}

/// The part of a decoded picture to show (MF_MT_MINIMUM_DISPLAY_APERTURE).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// How a decoded picture lies in its buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub pixels: Pixels,
    /// The buffer's picture size, padding included (MF_MT_FRAME_SIZE): the
    /// chroma planes start below `height` luma rows.
    pub width: u32,
    pub height: u32,
    pub visible: Area,
    pub yuv: Yuv,
}

impl Layout {
    /// A layout showing all of a `width` × `height` picture, unless
    /// `visible` is a part that fits in it.
    pub fn new(pixels: Pixels, width: u32, height: u32, visible: Option<Area>, yuv: Yuv) -> Self {
        let visible = visible
            .filter(|a| {
                a.width > 0
                    && a.height > 0
                    && a.x.saturating_add(a.width) <= width
                    && a.y.saturating_add(a.height) <= height
            })
            .unwrap_or(Area {
                x: 0,
                y: 0,
                width,
                height,
            });
        Self {
            pixels,
            width,
            height,
            visible,
            yuv,
        }
    }

    /// The bytes from one row to the next when the decoder doesn't say.
    pub fn default_stride(&self) -> usize {
        let width = self.width as usize;
        match self.pixels {
            Pixels::Rgb32 => width * 4,
            Pixels::Yuy2 => width.div_ceil(2) * 4,
            Pixels::Nv12 | Pixels::I420 | Pixels::Yv12 => width,
        }
    }

    /// The bytes a buffer of this layout spans at a stride.
    pub fn span(&self, stride: usize) -> usize {
        let rows = self.height as usize;
        match self.pixels {
            Pixels::Rgb32 | Pixels::Yuy2 => stride * rows,
            Pixels::Nv12 => stride * rows + stride * rows.div_ceil(2),
            Pixels::I420 | Pixels::Yv12 => stride * rows + 2 * (stride / 2) * rows.div_ceil(2),
        }
    }

    /// The visible picture as tightly packed RGBA. `data` starts at the
    /// buffer's lowest address; `stride` is the bytes from one (luma) row to
    /// the next; `bottom_up` (RGB32 only) puts the top row last. None if the
    /// buffer is too short for the layout.
    pub fn rgba(&self, data: &[u8], stride: usize, bottom_up: bool) -> Option<Vec<u8>> {
        let a = self.visible;
        let (w, h) = (a.width as usize, a.height as usize);
        let (x0, y0) = (a.x as usize, a.y as usize);
        let rows = self.height as usize;
        let mut out = vec![0u8; w * h * 4];
        for (row, dst) in out.chunks_exact_mut(w * 4).enumerate() {
            let y = y0 + row;
            match self.pixels {
                Pixels::Rgb32 => {
                    let line = if bottom_up {
                        rows.checked_sub(1 + y)?
                    } else {
                        y
                    };
                    let src = data.get(line * stride + x0 * 4..line * stride + (x0 + w) * 4)?;
                    for (px, bgrx) in dst
                        .as_chunks_mut::<4>()
                        .0
                        .iter_mut()
                        .zip(src.as_chunks::<4>().0)
                    {
                        *px = [bgrx[2], bgrx[1], bgrx[0], 255];
                    }
                }
                Pixels::Nv12 => {
                    let luma = data.get(y * stride..y * stride + x0 + w)?;
                    let start = stride * rows + (y / 2) * stride;
                    let chroma = data.get(start..start + ((x0 + w - 1) / 2) * 2 + 2)?;
                    for (i, px) in dst.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                        let x = x0 + i;
                        let c = (x / 2) * 2;
                        *px = self.yuv.rgba(luma[x], chroma[c], chroma[c + 1]);
                    }
                }
                Pixels::I420 | Pixels::Yv12 => {
                    let luma = data.get(y * stride..y * stride + x0 + w)?;
                    let half = stride / 2;
                    let plane = half * rows.div_ceil(2);
                    let first = stride * rows + (y / 2) * half;
                    let second = first + plane;
                    let span = (x0 + w - 1) / 2 + 1;
                    let (u, v) = (
                        data.get(first..first + span)?,
                        data.get(second..second + span)?,
                    );
                    let (u, v) = if self.pixels == Pixels::Yv12 {
                        (v, u)
                    } else {
                        (u, v)
                    };
                    for (i, px) in dst.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                        let x = x0 + i;
                        *px = self.yuv.rgba(luma[x], u[x / 2], v[x / 2]);
                    }
                }
                Pixels::Yuy2 => {
                    let line = data.get(y * stride..y * stride + ((x0 + w - 1) / 2 + 1) * 4)?;
                    for (i, px) in dst.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                        let x = x0 + i;
                        let pair = (x / 2) * 4;
                        let luma = line[pair + (x % 2) * 2];
                        *px = self.yuv.rgba(luma, line[pair + 1], line[pair + 3]);
                    }
                }
            }
        }
        Some(out)
    }
}

/// Interleaved 16-bit little-endian samples as floats.
pub fn pcm16(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|s| f32::from(i16::from_le_bytes(*s)) / 32768.)
        .collect()
}

/// Interleaved float samples from `from` channels to `to`: mono to the
/// front pair, 5.1 and more down to stereo or mono, otherwise the channels
/// both have (WAVEFORMATEXTENSIBLE's order: front left, right, centre, LFE,
/// back or side left, right).
pub fn remix(input: &[f32], from: usize, to: usize) -> Vec<f32> {
    if from == to || from == 0 || to == 0 {
        return input.to_vec();
    }
    let frames = input.len() / from;
    let mut out = vec![0.; frames * to];
    for (src, dst) in input.chunks_exact(from).zip(out.chunks_exact_mut(to)) {
        match (from, to) {
            (1, _) => {
                dst[0] = src[0];
                dst[1.min(to - 1)] = src[0];
            }
            (_, 1) if from >= 6 => {
                let (l, r) = stereo(src);
                dst[0] = (l + r) / 2.;
            }
            (_, 1) => dst[0] = (src[0] + src[1]) / 2.,
            (6.., 2) => (dst[0], dst[1]) = stereo(src),
            _ => {
                let n = from.min(to);
                dst[..n].copy_from_slice(&src[..n]);
            }
        }
    }
    out
}

/// 5.1 (or more) down to stereo, ITU style, scaled so it doesn't clip.
fn stereo(src: &[f32]) -> (f32, f32) {
    const HALF: f32 = std::f32::consts::FRAC_1_SQRT_2;
    let scale = 1. / (1. + 2. * HALF);
    let centre = src[2] * HALF;
    (
        (src[0] + centre + src[4] * HALF) * scale,
        (src[1] + centre + src[5] * HALF) * scale,
    )
}

/// Linear resampling of interleaved frames, carried across chunks.
pub struct Resampler {
    channels: usize,
    step: f64,
    /// The next output frame's place, in input frames from the start of
    /// the next chunk (-1 is the previous chunk's last frame).
    pos: f64,
    last: Vec<f32>,
}

impl Resampler {
    pub fn new(from: u32, to: u32, channels: usize) -> Self {
        Self {
            channels: channels.max(1),
            step: f64::from(from) / f64::from(to.max(1)),
            pos: 0.,
            last: Vec::new(),
        }
    }

    pub fn identity(&self) -> bool {
        self.step == 1.
    }

    pub fn process(&mut self, input: &[f32]) -> Vec<f32> {
        if self.identity() {
            return input.to_vec();
        }
        let ch = self.channels;
        let n = input.len() / ch;
        let mut out = Vec::with_capacity(((n as f64 / self.step) as usize + 1) * ch);
        let frame = |i: isize| -> Option<&[f32]> {
            if i < 0 {
                (!self.last.is_empty()).then_some(self.last.as_slice())
            } else {
                input.get(i as usize * ch..(i as usize + 1) * ch)
            }
        };
        let mut pos = self.pos;
        loop {
            let i = pos.floor() as isize;
            let t = (pos - i as f64) as f32;
            match (frame(i), frame(i + 1)) {
                (Some(a), _) if t < 1e-6 => out.extend_from_slice(a),
                (Some(a), Some(b)) => out.extend(a.iter().zip(b).map(|(a, b)| a + (b - a) * t)),
                _ => break,
            }
            pos += self.step;
        }
        if n > 0 {
            self.pos = pos - n as f64;
            self.last = input[(n - 1) * ch..n * ch].to_vec();
        }
        out
    }
}

/// Floats as little-endian samples of the output's format: 32-bit float,
/// or 16-bit integers.
pub fn write_samples(samples: &[f32], float: bool, out: &mut [u8]) {
    if float {
        for (s, o) in samples.iter().zip(out.as_chunks_mut::<4>().0) {
            *o = s.to_le_bytes();
        }
    } else {
        for (s, o) in samples.iter().zip(out.as_chunks_mut::<2>().0) {
            let v = (s.clamp(-1., 1.) * 32767.).round() as i16;
            *o = v.to_le_bytes();
        }
    }
}

/// A sound output's format: rate, channels, and 32-bit float samples
/// rather than 16-bit integers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Output {
    pub rate: u32,
    pub channels: usize,
    pub float: bool,
}

const WAVE_FORMAT_PCM: u16 = 1;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xfffe;
/// KSDATAFORMAT_SUBTYPE_PCM's and _IEEE_FLOAT's bytes after the first two.
const SUBTYPE_TAIL: [u8; 12] = [0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38];
const SUBTYPE_END: [u8; 2] = [0x9b, 0x71];

/// The output format a WAVEFORMATEX (or WAVEFORMATEXTENSIBLE) describes,
/// if it's one we write: 32-bit float or 16-bit integer samples.
pub fn wave_format(bytes: &[u8]) -> Option<Output> {
    let u16_at = |i: usize| Some(u16::from_le_bytes(bytes.get(i..i + 2)?.try_into().ok()?));
    let u32_at = |i: usize| Some(u32::from_le_bytes(bytes.get(i..i + 4)?.try_into().ok()?));
    let mut tag = u16_at(0)?;
    let channels = usize::from(u16_at(2)?);
    let rate = u32_at(4)?;
    let bits = u16_at(14)?;
    if tag == WAVE_FORMAT_EXTENSIBLE {
        let sub = bytes.get(24..40)?;
        if sub[2..14] != SUBTYPE_TAIL || sub[14..] != SUBTYPE_END || sub[1] != 0 {
            return None;
        }
        tag = u16::from(sub[0]);
    }
    let float = match (tag, bits) {
        (WAVE_FORMAT_IEEE_FLOAT, 32) => true,
        (WAVE_FORMAT_PCM, 16) => false,
        _ => return None,
    };
    (channels > 0 && rate > 0).then_some(Output {
        rate,
        channels,
        float,
    })
}

/// The usual speakers for a channel count (dwChannelMask).
pub fn channel_mask(channels: usize) -> u32 {
    match channels {
        1 => 0x4,
        2 => 0x3,
        3 => 0x7,
        4 => 0x33,
        5 => 0x37,
        6 => 0x3f,
        7 => 0x13f,
        8 => 0x63f,
        _ => 0,
    }
}

/// A WAVEFORMATEXTENSIBLE for 32-bit float samples.
pub fn float_format(rate: u32, channels: usize) -> [u8; 40] {
    let channels = channels.clamp(1, 32) as u16;
    let block = channels * 4;
    let mut f = [0u8; 40];
    f[0..2].copy_from_slice(&WAVE_FORMAT_EXTENSIBLE.to_le_bytes());
    f[2..4].copy_from_slice(&channels.to_le_bytes());
    f[4..8].copy_from_slice(&rate.to_le_bytes());
    f[8..12].copy_from_slice(&(rate * u32::from(block)).to_le_bytes());
    f[12..14].copy_from_slice(&block.to_le_bytes());
    f[14..16].copy_from_slice(&32u16.to_le_bytes());
    f[16..18].copy_from_slice(&22u16.to_le_bytes());
    f[18..20].copy_from_slice(&32u16.to_le_bytes());
    f[20..24].copy_from_slice(&channel_mask(usize::from(channels)).to_le_bytes());
    f[24] = WAVE_FORMAT_IEEE_FLOAT as u8;
    f[26..38].copy_from_slice(&SUBTYPE_TAIL);
    f[38..40].copy_from_slice(&SUBTYPE_END);
    f
}

/// Where the sound being heard is in the file, and the gap so far: the
/// output has played `heard` of the `written` sound that starts at
/// `origin`. Whatever it played beyond what was written (running dry, if
/// its clock counts that) is a gap that doesn't move the sound on.
pub fn sound_position(
    origin: Duration,
    heard: Duration,
    written: Duration,
    gap: Duration,
) -> (Duration, Duration) {
    let gap = gap.max(heard.saturating_sub(written));
    (origin + heard.saturating_sub(gap), gap)
}

/// Frames in a duration at a rate, rounded down.
pub fn frames(t: Duration, rate: u32) -> usize {
    (t.as_secs_f64() * f64::from(rate)) as usize
}

pub fn frames_time(frames: usize, rate: u32) -> Duration {
    Duration::from_secs_f64(frames as f64 / f64::from(rate.max(1)))
}

/// A media file's container from its first bytes, as a MIME type and the
/// extension Media Foundation's handlers are registered for. Unknown is
/// MP4, the usual container of a video sent from a phone.
pub fn sniff(head: &[u8]) -> (&'static str, &'static str) {
    let at = |range: std::ops::Range<usize>| head.get(range).unwrap_or_default();
    if at(4..8) == b"ftyp" {
        return match at(8..12) {
            b"qt  " => ("video/quicktime", ".mov"),
            b"M4A " | b"M4B " => ("audio/mp4", ".m4a"),
            brand if brand.starts_with(b"3g") => ("video/3gpp", ".3gp"),
            _ => ("video/mp4", ".mp4"),
        };
    }
    if matches!(at(4..8), b"moov" | b"mdat" | b"wide" | b"free") {
        return ("video/quicktime", ".mov");
    }
    if head.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
        let doc = &head[..head.len().min(64)];
        return if doc.windows(4).any(|w| w == b"webm") {
            ("video/webm", ".webm")
        } else {
            ("video/x-matroska", ".mkv")
        };
    }
    if head.starts_with(b"RIFF") {
        match at(8..12) {
            b"AVI " => return ("video/avi", ".avi"),
            b"WAVE" => return ("audio/wav", ".wav"),
            _ => {}
        }
    }
    if head.starts_with(b"OggS") {
        return ("audio/ogg", ".ogg");
    }
    if head.starts_with(&[0x30, 0x26, 0xb2, 0x75, 0x8e, 0x66, 0xcf, 0x11]) {
        return ("video/x-ms-asf", ".asf");
    }
    if head.starts_with(b"fLaC") {
        return ("audio/flac", ".flac");
    }
    if head.starts_with(b"ID3") {
        return ("audio/mpeg", ".mp3");
    }
    if let [0xff, second, ..] = head
        && second & 0xe0 == 0xe0
    {
        // MPEG audio frames; ADTS (AAC) has layer bits of zero.
        return if second & 0x06 == 0 {
            ("audio/aac", ".aac")
        } else {
            ("audio/mpeg", ".mp3")
        };
    }
    ("video/mp4", ".mp4")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [u8; 4], b: [u8; 4]) -> bool {
        a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2)
    }

    #[test]
    fn hundred_nanosecond_units() {
        assert_eq!(from_hns(10_000_000), Duration::from_secs(1));
        assert_eq!(from_hns(-5), Duration::ZERO);
        assert_eq!(to_hns(Duration::from_millis(1500)), 15_000_000);
        assert_eq!(
            from_hns(to_hns(Duration::from_micros(123_400))),
            Duration::from_micros(123_400)
        );
    }

    #[test]
    fn video_range_yuv_reaches_black_white_and_primaries() {
        let bt601 = Yuv::new(Matrix::Bt601, false);
        assert_eq!(bt601.rgba(16, 128, 128), [0, 0, 0, 255]);
        assert_eq!(bt601.rgba(235, 128, 128), [255, 255, 255, 255]);
        // BT.601 red, green and blue in video range.
        assert!(close(bt601.rgba(81, 90, 240), [255, 0, 0, 255]));
        assert!(close(bt601.rgba(145, 54, 34), [0, 255, 0, 255]));
        assert!(close(bt601.rgba(41, 240, 110), [0, 0, 255, 255]));
        let bt709 = Yuv::new(Matrix::Bt709, false);
        assert!(close(bt709.rgba(63, 102, 240), [255, 0, 0, 255]));
        assert!(close(bt709.rgba(173, 42, 26), [0, 255, 0, 255]));
        assert!(close(bt709.rgba(32, 240, 118), [0, 0, 255, 255]));
        // Out of range clamps.
        assert_eq!(bt709.rgba(0, 128, 128), [0, 0, 0, 255]);
        assert_eq!(bt709.rgba(255, 128, 128), [255, 255, 255, 255]);
    }

    #[test]
    fn full_range_yuv_keeps_luma() {
        let jpeg = Yuv::new(Matrix::Bt601, true);
        assert_eq!(jpeg.rgba(0, 128, 128), [0, 0, 0, 255]);
        assert_eq!(jpeg.rgba(255, 128, 128), [255, 255, 255, 255]);
        assert_eq!(jpeg.rgba(100, 128, 128), [100, 100, 100, 255]);
        assert!(close(jpeg.rgba(76, 85, 255), [254, 0, 0, 255]));
    }

    #[test]
    fn unknown_matrix_goes_by_height() {
        assert_eq!(Matrix::from_mf(None, 1080), Matrix::Bt709);
        assert_eq!(Matrix::from_mf(Some(0), 480), Matrix::Bt601);
        assert_eq!(Matrix::from_mf(Some(2), 1080), Matrix::Bt601);
        assert_eq!(Matrix::from_mf(Some(4), 480), Matrix::Bt2020);
    }

    /// A 4 × 2 NV12 picture in a buffer 6 wide (stride 8) and 4 tall:
    /// left half red, right half blue, the padding grey.
    fn nv12_frame() -> (Layout, Vec<u8>) {
        let yuv = Yuv::new(Matrix::Bt601, false);
        let stride = 8;
        let mut data = vec![128u8; stride * 4 + stride * 2];
        for y in 0..4 {
            for x in 0..6 {
                data[y * stride + x] = if x < 2 { 81 } else { 41 };
            }
        }
        for y in 0..2 {
            for pair in 0..3 {
                let at = stride * 4 + y * stride + pair * 2;
                let (u, v) = if pair < 1 { (90, 240) } else { (240, 110) };
                data[at] = u;
                data[at + 1] = v;
            }
        }
        let visible = Area {
            x: 0,
            y: 0,
            width: 4,
            height: 2,
        };
        (Layout::new(Pixels::Nv12, 6, 4, Some(visible), yuv), data)
    }

    #[test]
    fn nv12_converts_with_stride_padding_and_crop() {
        let (layout, data) = nv12_frame();
        let rgba = layout.rgba(&data, 8, false).unwrap();
        assert_eq!(rgba.len(), 4 * 2 * 4);
        let px = |x: usize, y: usize| -> [u8; 4] {
            rgba[(y * 4 + x) * 4..(y * 4 + x) * 4 + 4]
                .try_into()
                .unwrap()
        };
        for y in 0..2 {
            assert!(close(px(0, y), [255, 0, 0, 255]));
            assert!(close(px(1, y), [255, 0, 0, 255]));
            assert!(close(px(2, y), [0, 0, 255, 255]));
            assert!(close(px(3, y), [0, 0, 255, 255]));
        }
        // Too short a buffer is refused, not read past.
        assert!(layout.rgba(&data[..34], 8, false).is_none());
    }

    #[test]
    fn visible_area_offset_and_bad_apertures() {
        let (layout, data) = nv12_frame();
        let right = Layout {
            visible: Area {
                x: 2,
                y: 1,
                width: 2,
                height: 1,
            },
            ..layout
        };
        let rgba = right.rgba(&data, 8, false).unwrap();
        assert_eq!(rgba.len(), 2 * 4);
        assert!(close(rgba[..4].try_into().unwrap(), [0, 0, 255, 255]));
        // An aperture outside the picture shows all of it.
        let yuv = Yuv::new(Matrix::Bt601, false);
        let bad = Area {
            x: 4,
            y: 0,
            width: 4,
            height: 4,
        };
        assert_eq!(
            Layout::new(Pixels::Nv12, 6, 4, Some(bad), yuv)
                .visible
                .width,
            6
        );
    }

    #[test]
    fn planar_and_packed_yuv() {
        let yuv = Yuv::new(Matrix::Bt601, false);
        // 2 × 2, all red: Y plane, then U, then V (I420); YV12 swaps them.
        let i420 = [81, 81, 81, 81, 90, 240];
        let yv12 = [81, 81, 81, 81, 240, 90];
        for (pixels, data) in [(Pixels::I420, i420), (Pixels::Yv12, yv12)] {
            let layout = Layout::new(pixels, 2, 2, None, yuv);
            let rgba = layout.rgba(&data, 2, false).unwrap();
            for px in rgba.as_chunks::<4>().0 {
                assert!(close(*px, [255, 0, 0, 255]), "{pixels:?}");
            }
        }
        // YUY2: red, then blue.
        let yuy2 = [81, 90, 81, 240, 41, 240, 41, 110];
        let layout = Layout::new(Pixels::Yuy2, 4, 1, None, yuv);
        assert_eq!(layout.default_stride(), 8);
        let rgba = layout.rgba(&yuy2, 8, false).unwrap();
        assert!(close(rgba[4..8].try_into().unwrap(), [255, 0, 0, 255]));
        assert!(close(rgba[8..12].try_into().unwrap(), [0, 0, 255, 255]));
    }

    #[test]
    fn rgb32_swaps_to_rgba_opaque_either_way_up() {
        let yuv = Yuv::new(Matrix::Bt601, false);
        // Two rows of one pixel, stride 8 (padding): top red, bottom blue,
        // with the unused byte zero.
        let top_down = [0, 0, 255, 0, 9, 9, 9, 9, 255, 0, 0, 0, 9, 9, 9, 9];
        let layout = Layout::new(Pixels::Rgb32, 1, 2, None, yuv);
        assert_eq!(
            layout.rgba(&top_down, 8, false).unwrap(),
            [255, 0, 0, 255, 0, 0, 255, 255]
        );
        assert_eq!(
            layout.rgba(&top_down, 8, true).unwrap(),
            [0, 0, 255, 255, 255, 0, 0, 255]
        );
    }

    #[test]
    fn remixing_channels() {
        assert_eq!(remix(&[0.5, -0.5], 1, 2), [0.5, 0.5, -0.5, -0.5]);
        assert_eq!(remix(&[0.5], 1, 1), [0.5]);
        assert_eq!(remix(&[1., 0., 0.5, 0.5], 2, 1), [0.5, 0.5]);
        assert_eq!(remix(&[0.1, 0.2], 2, 4), [0.1, 0.2, 0., 0.]);
        // 5.1 to stereo: the centre goes to both sides, LFE is dropped.
        let five = [0., 0., 1., 1., 0., 0.];
        let two = remix(&five, 6, 2);
        assert!(two[0] > 0.2 && (two[0] - two[1]).abs() < 1e-6);
        // Full scale on every channel doesn't clip.
        let loud = remix(&[1.; 6], 6, 2);
        assert!(loud.iter().all(|s| *s <= 1.0001));
    }

    #[test]
    fn resampling_rates_across_chunks() {
        let mut same = Resampler::new(48000, 48000, 2);
        assert!(same.identity());
        assert_eq!(same.process(&[0.1, 0.2]), [0.1, 0.2]);
        // Doubling interpolates halfway.
        let mut up = Resampler::new(24000, 48000, 1);
        assert_eq!(up.process(&[0., 1., 2.]), [0., 0.5, 1., 1.5, 2.]);
        // The next chunk carries on from the last frame.
        assert_eq!(up.process(&[3.]), [2.5, 3.]);
        // Halving takes every other frame.
        let mut down = Resampler::new(48000, 24000, 1);
        assert_eq!(down.process(&[0., 1., 2., 3., 4.]), [0., 2., 4.]);
        // In chunks or at once, the same length (within a frame).
        let ramp: Vec<f32> = (0..44100).map(|i| i as f32).collect();
        let mut whole = Resampler::new(44100, 48000, 1);
        let at_once = whole.process(&ramp).len();
        let mut parts = Resampler::new(44100, 48000, 1);
        let chunked: usize = ramp.chunks(1000).map(|c| parts.process(c).len()).sum();
        assert!(at_once.abs_diff(chunked) <= 1, "{at_once} {chunked}");
        assert!(at_once.abs_diff(48000) <= 2);
    }

    #[test]
    fn sample_formats() {
        let mut float = [0u8; 8];
        write_samples(&[0.5, -1.], true, &mut float);
        assert_eq!(f32::from_le_bytes(float[4..].try_into().unwrap()), -1.);
        let mut short = [0u8; 6];
        write_samples(&[1.5, -1., 0.], false, &mut short);
        assert_eq!(short, [0xff, 0x7f, 0x01, 0x80, 0, 0]);
        assert_eq!(pcm16(&[0x00, 0x40, 0x00, 0xc0]), [0.5, -0.5]);
    }

    #[test]
    fn the_clock_follows_what_is_heard() {
        let ms = Duration::from_millis;
        // Sound written from 3 s on (after a seek); 400 ms heard of 600.
        assert_eq!(
            sound_position(ms(3000), ms(400), ms(600), ms(0)),
            (ms(3400), ms(0))
        );
        // A late output (Wine's PulseAudio) holds the clock back with it.
        assert_eq!(sound_position(ms(0), ms(0), ms(200), ms(0)), (ms(0), ms(0)));
        // It ran dry and counted 300 ms past what was written: the sound
        // stops there, and after more is written goes on from it.
        let (at, gap) = sound_position(ms(0), ms(1300), ms(1000), ms(0));
        assert_eq!((at, gap), (ms(1000), ms(300)));
        assert_eq!(
            sound_position(ms(0), ms(1500), ms(1400), gap),
            (ms(1200), ms(300))
        );
        assert_eq!(frames(ms(500), 48000), 24000);
        assert_eq!(frames_time(24000, 48000), ms(500));
    }

    #[test]
    fn spans_of_layouts() {
        let yuv = Yuv::new(Matrix::Bt601, false);
        assert_eq!(Layout::new(Pixels::Nv12, 6, 4, None, yuv).span(8), 48);
        assert_eq!(Layout::new(Pixels::Nv12, 6, 5, None, yuv).span(8), 64);
        assert_eq!(Layout::new(Pixels::I420, 2, 2, None, yuv).span(2), 6);
        assert_eq!(Layout::new(Pixels::Rgb32, 1, 2, None, yuv).span(8), 16);
    }

    #[test]
    fn wave_formats_both_ways() {
        let float = float_format(44100, 2);
        assert_eq!(
            wave_format(&float),
            Some(Output {
                rate: 44100,
                channels: 2,
                float: true
            })
        );
        // KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, as Windows lays the GUID out.
        assert_eq!(
            float[24..40],
            [
                3, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71
            ]
        );
        assert_eq!(u16::from_le_bytes([float[12], float[13]]), 8);
        assert_eq!(u32::from_le_bytes(float[20..24].try_into().unwrap()), 3);
        // A plain 16-bit PCM WAVEFORMATEX.
        let mut pcm = [0u8; 18];
        pcm[0] = 1;
        pcm[2] = 1;
        pcm[4..8].copy_from_slice(&48000u32.to_le_bytes());
        pcm[14] = 16;
        assert_eq!(
            wave_format(&pcm),
            Some(Output {
                rate: 48000,
                channels: 1,
                float: false
            })
        );
        // 24-bit integers aren't written.
        pcm[14] = 24;
        assert_eq!(wave_format(&pcm), None);
        // Extensible PCM 16-bit.
        let mut ext = float_format(48000, 6);
        ext[14] = 16;
        ext[24] = 1;
        assert_eq!(
            wave_format(&ext).map(|o| (o.channels, o.float)),
            Some((6, false))
        );
        ext[30] = 9;
        assert_eq!(wave_format(&ext), None);
    }

    #[test]
    fn containers_from_their_first_bytes() {
        let mp4 = b"\0\0\0\x20ftypisom\0\0\x02\0";
        assert_eq!(sniff(mp4), ("video/mp4", ".mp4"));
        assert_eq!(sniff(b"\0\0\0\x14ftypqt  "), ("video/quicktime", ".mov"));
        assert_eq!(sniff(b"\0\0\0\x14ftyp3gp4"), ("video/3gpp", ".3gp"));
        assert_eq!(sniff(b"\0\0\0\x14ftypM4A "), ("audio/mp4", ".m4a"));
        let webm = b"\x1a\x45\xdf\xa3\x9f\x42\x86\x81\x01\x42\x82\x84webm";
        assert_eq!(sniff(webm), ("video/webm", ".webm"));
        assert_eq!(
            sniff(b"\x1a\x45\xdf\xa3\x42\x82\x88matroska"),
            ("video/x-matroska", ".mkv")
        );
        assert_eq!(sniff(b"RIFF\0\0\0\0AVI LIST"), ("video/avi", ".avi"));
        assert_eq!(sniff(b"OggS\0\x02"), ("audio/ogg", ".ogg"));
        assert_eq!(sniff(b"ID3\x04"), ("audio/mpeg", ".mp3"));
        assert_eq!(sniff(&[0xff, 0xfb, 0x90]), ("audio/mpeg", ".mp3"));
        assert_eq!(sniff(&[0xff, 0xf1, 0x50]), ("audio/aac", ".aac"));
        assert_eq!(sniff(b""), ("video/mp4", ".mp4"));
    }
}
