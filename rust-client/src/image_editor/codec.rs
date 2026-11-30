//! Decode bounded preview textures, then measure an edit with the same encoder
//! that produces the upload. A too-large edit counts bytes without keeping them.
use super::{Frame, Source};
use crate::{engine::rt, media::LocalFile};
use iced::Size;
use image::{
    AnimationDecoder, DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, codecs,
    metadata::Orientation,
};
use std::{
    future::Future,
    io::{self, Cursor, Write},
    ops::Range,
    sync::Weak,
    time::Duration,
};

// Texture handles can take another copy of this much while playing.
const PREVIEW_BUDGET: usize = 16 << 20;
const MAX_FRAMES: usize = 300;
const MAX_FRAME_PIXELS: u64 = 100_000_000;

type Result<T> = std::result::Result<T, &'static str>;

// Frames contains a non-Send iterator. Create it inside the blocking thread.
#[cfg(not(target_arch = "wasm32"))]
pub(super) async fn run<T: Send + 'static, F: Future<Output = Result<T>>>(
    work: impl FnOnce() -> F + Send + 'static,
) -> Result<T> {
    // At most one preview decode/export allocates full-size frames at once,
    // even if an earlier edit is still finishing when the user starts another.
    static CPU: async_lock::Semaphore = async_lock::Semaphore::new(1);
    let _slot = CPU.acquire().await;
    rt::blocking(move || tokio::runtime::Handle::current().block_on(work()))
        .await
        .ok_or("Image processing failed.")?
}
#[cfg(target_arch = "wasm32")]
pub(super) async fn run<T, F: Future<Output = Result<T>>>(work: impl FnOnce() -> F) -> Result<T> {
    work().await
}

// Browser tasks share the UI event loop. Let drags, playback and cancellation
// run between animation frames even for an expensive GIF encode.
async fn yield_if_needed(last: &mut rt::Instant) {
    if cfg!(target_arch = "wasm32") && last.elapsed() >= Duration::from_millis(12) {
        rt::sleep(Duration::from_millis(1)).await;
        *last = rt::Instant::now();
    }
}

fn limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(96 << 20);
    limits
}
fn still(bytes: &[u8]) -> Result<DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| "Unknown image type.")?;
    reader.limits(limits());
    let mut d = reader
        .into_decoder()
        .map_err(|_| "This image cannot be edited.")?;
    check_dimensions(d.dimensions())?;
    if d.total_bytes() > 96 << 20 {
        return Err("Image is too large to edit.");
    }
    let orientation = d.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(d).map_err(|_| "Cannot decode image.")?;
    image.apply_orientation(orientation);
    Ok(image)
}
fn check_dimensions((w, h): (u32, u32)) -> Result<()> {
    if w == 0 || h == 0 || w > 16384 || h > 16384 || u64::from(w) * u64::from(h) > 24_000_000 {
        Err("Image is too large to edit.")
    } else {
        Ok(())
    }
}
struct Animation<'a> {
    repeat: image::metadata::LoopCount,
    orientation: Orientation,
    frames: image::Frames<'a>,
}
fn animation(bytes: &[u8]) -> Result<Option<Animation<'_>>> {
    match image::guess_format(bytes).map_err(|_| "Unsupported image type.")? {
        ImageFormat::Gif => {
            let mut d =
                codecs::gif::GifDecoder::new(Cursor::new(bytes)).map_err(|_| "Invalid GIF.")?;
            check_dimensions(d.dimensions())?;
            d.set_limits(limits())
                .map_err(|_| "GIF is too large to edit.")?;
            Ok(Some(Animation {
                repeat: d.loop_count(),
                orientation: Orientation::NoTransforms,
                frames: d.into_frames(),
            }))
        }
        ImageFormat::WebP => {
            let mut d =
                codecs::webp::WebPDecoder::new(Cursor::new(bytes)).map_err(|_| "Invalid WebP.")?;
            check_dimensions(d.dimensions())?;
            d.set_limits(limits())
                .map_err(|_| "WebP is too large to edit.")?;
            Ok(d.has_animation().then(|| Animation {
                repeat: d.loop_count(),
                orientation: d.orientation().unwrap_or(Orientation::NoTransforms),
                frames: d.into_frames(),
            }))
        }
        ImageFormat::Png => {
            let mut d = codecs::png::PngDecoder::with_limits(Cursor::new(bytes), limits())
                .map_err(|_| "Invalid PNG.")?;
            if !d.is_apng().map_err(|_| "Invalid PNG.")? {
                return Ok(None);
            }
            check_dimensions(d.dimensions())?;
            let orientation = d.orientation().unwrap_or(Orientation::NoTransforms);
            let d = d.apng().map_err(|_| "Invalid animated PNG.")?;
            Ok(Some(Animation {
                repeat: d.loop_count(),
                orientation,
                frames: d.into_frames(),
            }))
        }
        _ => Ok(None),
    }
}
fn thumbnail(image: DynamicImage, side: u32) -> DynamicImage {
    if image.width().max(image.height()) > side {
        image.thumbnail(side, side)
    } else {
        image
    }
}
fn oriented(frame: image::Frame, orientation: Orientation) -> DynamicImage {
    let mut image = DynamicImage::ImageRgba8(frame.into_buffer());
    image.apply_orientation(orientation);
    image
}
impl Source {
    pub(super) async fn load(bytes: Vec<u8>) -> Result<Self> {
        let mut size = Size::new(0, 0);
        let mut previews = Vec::new();
        let mut times = vec![0];
        if let Some(anim) = animation(&bytes)? {
            let mut pixels = 0;
            let mut side = 640;
            let mut last = rt::Instant::now();
            for frame in anim.frames {
                let frame = frame.map_err(|_| "Cannot decode animation.")?;
                let (w, h) = frame.buffer().dimensions();
                pixels += u64::from(w) * u64::from(h);
                if previews.len() >= MAX_FRAMES || pixels > MAX_FRAME_PIXELS {
                    return Err(
                        "This animation exceeds the editor’s frame or decoded-pixel budget.",
                    );
                }
                let delay = Duration::from(frame.delay()).as_millis() as u64;
                // Like the viewer, give very short delays the browser's
                // conventional 100 ms fallback. Export retains the source delay.
                times.push(times.last().copied().unwrap() + if delay < 20 { 100 } else { delay });
                let image = oriented(frame, anim.orientation);
                size = Size::new(image.width(), image.height());
                previews.push(thumbnail(image, side).into_rgba8());
                if previews.len() * previews.last().unwrap().len() > PREVIEW_BUDGET {
                    side /= 2;
                    for img in &mut previews {
                        *img = thumbnail(DynamicImage::ImageRgba8(std::mem::take(img)), side)
                            .into_rgba8();
                    }
                }
                yield_if_needed(&mut last).await;
            }
        } else {
            let im = still(&bytes)?;
            size = Size::new(im.width(), im.height());
            previews.push(thumbnail(im, 640).into_rgba8());
        }
        if previews.is_empty() {
            return Err("Animation has no frames.");
        }
        Ok(Source {
            bytes,
            previews: previews.into_iter().map(DynamicImage::ImageRgba8).collect(),
            times,
            size,
        })
    }
}

pub struct Measured {
    pub(super) size: u64,
    pub(super) file: Option<LocalFile>,
}
struct Output {
    bytes: Option<Vec<u8>>,
    size: u64,
    limit: u64,
}
impl Write for Output {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.size += buf.len() as u64;
        if self.size > self.limit {
            self.bytes = None
        } else if let Some(data) = &mut self.bytes {
            data.extend_from_slice(buf)
        }
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) async fn measure(
    source: &Source,
    frame: Frame,
    range: Range<usize>,
    side: u32,
    limit: u64,
    name: &str,
    current: Weak<()>,
) -> Result<Measured> {
    let mut out = Output {
        bytes: Some(Vec::new()),
        size: 0,
        limit,
    };
    let ext = if let Some(anim) = animation(&source.bytes)? {
        let mut encoder = codecs::gif::GifEncoder::new_with_speed(&mut out, 10);
        encoder
            .set_repeat(match anim.repeat {
                image::metadata::LoopCount::Infinite => codecs::gif::Repeat::Infinite,
                image::metadata::LoopCount::Finite(n) => {
                    codecs::gif::Repeat::Finite(n.get().min(u16::MAX.into()) as u16)
                }
            })
            .map_err(|_| "Couldn't encode animation.")?;
        let mut last = rt::Instant::now();
        // Decode from the beginning even when trimming: GIF disposal and WebP
        // blending can depend on frames before the first retained one.
        for (i, f) in anim.frames.take(range.end).enumerate() {
            if current.strong_count() == 0 {
                return Err("Edit changed.");
            }
            let f = f.map_err(|_| "Cannot decode animation.")?;
            if i >= range.start {
                let delay = f.delay();
                let crop = frame
                    .render(&oriented(f, anim.orientation), side)
                    .into_rgba8();
                encoder
                    .encode_frame(image::Frame::from_parts(crop, 0, 0, delay))
                    .map_err(|_| "Couldn't encode animation.")?;
            }
            yield_if_needed(&mut last).await;
        }
        "gif"
    } else {
        let crop = frame.render(&still(&source.bytes)?, side).into_rgba8();
        codecs::png::PngEncoder::new(&mut out)
            .write_image(
                &crop,
                crop.width(),
                crop.height(),
                image::ExtendedColorType::Rgba8,
            )
            .map_err(|_| "Couldn't encode image.")?;
        "png"
    };
    let file = if let Some(bytes) = out.bytes {
        let stem = std::path::Path::new(name)
            .file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or("image");
        let name = format!("{stem}.{ext}");
        Some(LocalFile {
            size: out.size,
            #[cfg(target_arch = "wasm32")]
            file: web_sys::File::new_with_u8_array_sequence(
                &js_sys::Array::of1(&js_sys::Uint8Array::from(bytes.as_slice())),
                &name,
            )
            .map_err(|_| "Cannot prepare upload.")?,
            #[cfg(not(target_arch = "wasm32"))]
            origin: crate::media::NativeSource::Clipboard(bytes.into()),
            name,
        })
    } else {
        None
    };
    Ok(Measured {
        size: out.size,
        file,
    })
}
