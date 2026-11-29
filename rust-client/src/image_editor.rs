//! Local upload framing. Editing a staged attachment never writes to its
//! original file. Pickers retain their request IDs until Apply or Cancel.
use crate::{App, Msg, media::LocalFile};
use iced::{
    Element, Fill, Task,
    widget::{button, column, container, image as picture, opaque, pick_list, row, slider, text},
};
use image::{
    AnimationDecoder, DynamicImage, GenericImageView, ImageDecoder, ImageEncoder, ImageFormat,
    ImageReader, codecs,
};
use std::{
    io::{self, Cursor, Write},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ratio {
    Original,
    Square,
    Wide,
    Banner,
    Portrait,
}
impl std::fmt::Display for Ratio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Original => "Original ratio",
            Self::Square => "Square (1:1)",
            Self::Wide => "Wide (16:9)",
            Self::Banner => "Profile banner",
            Self::Portrait => "Portrait (4:5)",
        })
    }
}
pub enum Target {
    Avatar(i64),
    Profile(bool, i64),
    Server(i64),
    Thread(i64),
    Attachment(String, u64),
}
impl Target {
    pub fn picker(token: &str) -> Option<Self> {
        let id = |prefix| token.strip_prefix(prefix)?.parse::<i64>().ok();
        if let Some(id) = id(crate::engine::profile::AVATAR_PICKER) {
            return Some(Self::Avatar(id));
        }
        if let Some((banner, id)) = crate::profile_fields::picker(token) {
            return Some(Self::Profile(banner, id));
        }
        if let Some(id) = id(crate::server_settings::PICKER) {
            return Some(Self::Server(id));
        }
        id("thread-image:").map(Self::Thread)
    }
    fn complete(self, app: &mut App, file: Option<LocalFile>) -> Task<Msg> {
        match self {
            Self::Avatar(id) => app.profile_picked(id, file),
            Self::Profile(b, id) => app.picture_picked(b, id, file),
            Self::Server(id) => app.server_settings_picked(id, file),
            Self::Thread(id) => {
                app.thread_image_picked(id, file);
                iced::widget::operation::focus("thread-composer")
            }
            Self::Attachment(room, id) => {
                if let Some(file) = file
                    && app.batch.is_none()
                    && let Some(a) = app.outbox.get_mut(&room, id)
                    && !a.busy
                    && a.descriptor.is_none()
                {
                    a.source = file.clone();
                    a.error = None;
                    a.cancelled = false;
                    return Task::perform(crate::preview::load(file), move |h| {
                        Msg::Thumbnail(room.clone(), id, h)
                    });
                }
                Task::none()
            }
        }
    }
}

#[derive(Clone)]
pub enum Input {
    Attachment(String, u64),
    Loaded(i64, Result<Arc<Source>, &'static str>),
    Zoom(f32),
    X(f32),
    Y(f32),
    Rotate,
    Ratio(Ratio),
    Original,
    Apply,
    Cancel,
    Saved(i64, Result<LocalFile, &'static str>),
}
pub struct Source {
    bytes: Vec<u8>,
    preview: DynamicImage,
}
#[derive(Clone, Copy)]
struct Frame {
    ratio: Ratio,
    turns: u8,
    zoom: f32,
    x: f32,
    y: f32,
}
impl Frame {
    fn render(self, input: &DynamicImage, max: u32) -> DynamicImage {
        let rotated;
        let image = match self.turns {
            1 => {
                rotated = input.rotate90();
                &rotated
            }
            2 => {
                rotated = input.rotate180();
                &rotated
            }
            3 => {
                rotated = input.rotate270();
                &rotated
            }
            _ => input,
        };
        let (w, h) = image.dimensions();
        let ratio = match self.ratio {
            Ratio::Original => w as f64 / h as f64,
            Ratio::Square => 1.,
            Ratio::Wide => 16. / 9.,
            Ratio::Banner => 392. / 120.,
            Ratio::Portrait => 4. / 5.,
        };
        let cw = ((w as f64).min(h as f64 * ratio) / self.zoom as f64)
            .round()
            .clamp(1., w as f64) as u32;
        let ch = ((h as f64).min(w as f64 / ratio) / self.zoom as f64)
            .round()
            .clamp(1., h as f64) as u32;
        let x = ((w - cw) as f32 * self.x).round() as u32;
        let y = ((h - ch) as f32 * self.y).round() as u32;
        let crop = image.crop_imm(x, y, cw, ch);
        if cw.max(ch) > max {
            crop.thumbnail(max, max)
        } else {
            crop
        }
    }
}
fn decode(bytes: &[u8]) -> Result<DynamicImage, &'static str> {
    let mut r = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| "Unknown image type.")?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(96 << 20);
    r.limits(limits);
    let mut d = r
        .into_decoder()
        .map_err(|_| "This image cannot be edited.")?;
    let (w, h) = d.dimensions();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 24_000_000 || d.total_bytes() > 96 << 20 {
        return Err("Image is too large to edit.");
    }
    let orientation = d.orientation().ok();
    let mut img = DynamicImage::from_decoder(d).map_err(|_| "Cannot decode image.")?;
    if let Some(o) = orientation {
        img.apply_orientation(o);
    }
    Ok(img)
}
fn encode(
    bytes: &[u8],
    frame: Frame,
    side: u32,
    limit: u64,
) -> Result<(Vec<u8>, &'static str), &'static str> {
    let format = image::guess_format(bytes).map_err(|_| "Unsupported image type.")?;
    let frames = match format {
        ImageFormat::Gif => {
            let d = codecs::gif::GifDecoder::new(Cursor::new(bytes)).map_err(|_| "Invalid GIF.")?;
            Some((d.loop_count(), d.into_frames()))
        }
        ImageFormat::WebP => {
            let d =
                codecs::webp::WebPDecoder::new(Cursor::new(bytes)).map_err(|_| "Invalid WebP.")?;
            d.has_animation().then(|| (d.loop_count(), d.into_frames()))
        }
        _ => None,
    };
    // Enforce the destination's byte limit while encoding: an animated
    // source can expand greatly when converted to a GIF.
    let mut out = Output {
        bytes: Vec::new(),
        limit,
        exceeded: false,
    };
    let ext = if let Some((repeat, frames)) = frames {
        // Frame delays and composited pixels survive editing animated emoji.
        // Bound total decode work as well as the encoded size.
        let mut pixels = 0u64;
        let mut encoder = codecs::gif::GifEncoder::new_with_speed(&mut out, 10);
        encoder
            .set_repeat(match repeat {
                image::metadata::LoopCount::Infinite => codecs::gif::Repeat::Infinite,
                image::metadata::LoopCount::Finite(n) => {
                    codecs::gif::Repeat::Finite(n.get().min(u16::MAX.into()) as u16)
                }
            })
            .map_err(|_| "Couldn't encode animation.")?;
        for (i, f) in frames.enumerate() {
            let f = f.map_err(|_| "Cannot decode animation.")?;
            pixels += u64::from(f.buffer().width()) * u64::from(f.buffer().height());
            if i >= 300 || pixels > 100_000_000 {
                return Err("Animation is too large to edit. You can still use the original.");
            }
            let delay = f.delay();
            let crop = frame
                .render(&DynamicImage::ImageRgba8(f.into_buffer()), side)
                .into_rgba8();
            encoder
                .encode_frame(image::Frame::from_parts(crop, 0, 0, delay))
                .map_err(|_| "Couldn't encode the animation within the upload limit.")?;
        }
        "gif"
    } else {
        let crop = frame.render(&decode(bytes)?, side).into_rgba8();
        codecs::png::PngEncoder::new(&mut out)
            .write_image(
                &crop,
                crop.width(),
                crop.height(),
                image::ExtendedColorType::Rgba8,
            )
            .map_err(|_| "Edited image exceeds the upload limit or couldn't be encoded.")?;
        "png"
    };
    if out.exceeded {
        return Err("Edited image exceeds the upload limit.");
    }
    Ok((out.bytes, ext))
}

struct Output {
    bytes: Vec<u8>,
    limit: u64,
    exceeded: bool,
}
impl Write for Output {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() as u64 > self.limit - self.bytes.len() as u64 {
            self.exceeded = true;
            return Err(io::Error::other("Upload limit exceeded"));
        }
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub struct Editor {
    id: i64,
    owner: String,
    target: Target,
    file: LocalFile,
    source: Option<Arc<Source>>,
    frame: Frame,
    preview: Option<picture::Handle>,
    side: u32,
    limit: u64,
    saving: bool,
    error: Option<&'static str>,
}
impl Editor {
    fn redraw(&mut self) {
        if let Some(s) = &self.source {
            let small = self.frame.render(&s.preview, 480).into_rgba8();
            self.preview = Some(picture::Handle::from_rgba(
                small.width(),
                small.height(),
                small.into_raw(),
            ));
        }
    }
    pub fn view(&self) -> Element<'_, Msg> {
        let action = |i| Msg::ImageEdit(i);
        let mut content =
            column![text("Edit image").size(22), text(&self.file.name).size(14)].spacing(8);
        if let Some(h) = &self.preview {
            content = content
                .push(
                    container(
                        picture(h)
                            .width(Fill)
                            .height(180)
                            .content_fit(iced::ContentFit::Contain),
                    )
                    .width(Fill),
                )
                .push(
                    row![
                        pick_list(
                            [
                                Ratio::Original,
                                Ratio::Square,
                                Ratio::Wide,
                                Ratio::Banner,
                                Ratio::Portrait
                            ],
                            Some(self.frame.ratio),
                            |r| Msg::ImageEdit(Input::Ratio(r))
                        ),
                        button("Rotate 90°").on_press(action(Input::Rotate))
                    ]
                    .spacing(8),
                )
                .push(row![
                    text("Zoom").width(95),
                    slider(1.0..=8.0, self.frame.zoom, |v| Msg::ImageEdit(Input::Zoom(
                        v
                    )))
                    .step(0.05_f32)
                ])
                .push(row![
                    text("Horizontal").width(95),
                    slider(0.0..=1.0, self.frame.x, |v| Msg::ImageEdit(Input::X(v))).step(0.01_f32)
                ])
                .push(row![
                    text("Vertical").width(95),
                    slider(0.0..=1.0, self.frame.y, |v| Msg::ImageEdit(Input::Y(v))).step(0.01_f32)
                ]);
        }
        if let Some(note) = self.error {
            content = content.push(text(note));
        } else if self.saving || self.source.is_none() {
            content = content.push(text(if self.saving {
                "Preparing image…"
            } else {
                "Opening image…"
            }));
        }
        content = content.push(
            row![
                button("Cancel").on_press(action(Input::Cancel)),
                button("Use original").on_press(action(Input::Original)),
                button("Apply crop").on_press_maybe(
                    (self.source.is_some() && !self.saving).then_some(action(Input::Apply))
                )
            ]
            .spacing(10),
        );
        opaque(
            container(
                container(content)
                    .max_width(510)
                    .padding(16)
                    .style(container::rounded_box),
            )
            .center(Fill)
            .style(|_| container::Style {
                background: Some(crate::palette::pal().backdrop.into()),
                ..Default::default()
            }),
        )
    }
}

impl App {
    pub fn edit_pick(&mut self, target: Target, file: Option<LocalFile>) -> Task<Msg> {
        let Some(file) = file else {
            return target.complete(self, None);
        };
        let (ratio, side) = match target {
            Target::Avatar(_) | Target::Profile(false, _) => (Ratio::Square, 4096),
            Target::Profile(true, _) => (Ratio::Banner, 4096),
            Target::Server(id) => match self.server_crop(id) {
                Some(v) => v,
                None => return Task::none(),
            },
            _ => (Ratio::Original, 16384),
        };
        self.seq += 1;
        let id = self.seq;
        let limit = match target {
            Target::Avatar(_) | Target::Profile(..) | Target::Server(_) => self
                .media_limit
                .min(if side == 1024 { 1 << 20 } else { 8 << 20 }),
            _ => self.media_limit,
        };
        self.image_editor = Some(Editor {
            id,
            owner: self.matrix_id.clone(),
            file: file.clone(),
            target,
            source: None,
            preview: None,
            frame: Frame {
                ratio,
                turns: 0,
                zoom: 1.,
                x: 0.5,
                y: 0.5,
            },
            side,
            limit,
            saving: false,
            error: None,
        });
        Task::perform(
            async move {
                let bytes = file.read_bytes(crate::media::MAX_BYTES).await?;
                crate::engine::rt::blocking(move || {
                    let im = decode(&bytes)?;
                    Ok(Arc::new(Source {
                        bytes,
                        preview: im.thumbnail(640, 640),
                    }))
                })
                .await
                .ok_or("Image decoding failed.")?
            },
            move |r| Msg::ImageEdit(Input::Loaded(id, r)),
        )
    }
    pub fn edit_image(&mut self, input: Input) -> Task<Msg> {
        if let Input::Attachment(room, id) = input {
            if self.image_editor.is_none()
                && self.batch.is_none()
                && let Some(a) = self.outbox.get_mut(&room, id)
                && !a.busy
                && a.descriptor.is_none()
            {
                let file = a.source.clone();
                return self.edit_pick(Target::Attachment(room, id), Some(file));
            }
            return Task::none();
        }
        let Some(e) = self.image_editor.as_mut() else {
            return Task::none();
        };
        if e.owner != self.matrix_id {
            self.image_editor = None;
            return Task::none();
        }
        match input {
            Input::Original | Input::Cancel => {
                let e = self.image_editor.take().unwrap();
                let original =
                    matches!(input, Input::Original) && !matches!(e.target, Target::Attachment(..));
                return e.target.complete(self, original.then_some(e.file));
            }
            Input::Loaded(id, result) if e.id == id => match result {
                Ok(s) => e.source = Some(s),
                Err(why) => e.error = Some(why),
            },
            Input::Saved(id, result) if e.id == id => match result {
                Ok(file) => {
                    let target = self.image_editor.take().unwrap().target;
                    return target.complete(self, Some(file));
                }
                Err(why) => {
                    e.saving = false;
                    e.error = Some(why);
                }
            },
            _ if e.saving => return Task::none(),
            Input::Zoom(v) => e.frame.zoom = v,
            Input::X(v) => e.frame.x = v,
            Input::Y(v) => e.frame.y = v,
            Input::Rotate => e.frame.turns = (e.frame.turns + 1) % 4,
            Input::Ratio(v) => e.frame.ratio = v,
            Input::Apply => {
                let Some(source) = e.source.clone() else {
                    return Task::none();
                };
                let (id, frame, side, limit) = (e.id, e.frame, e.side, e.limit);
                let name = e.file.name.clone();
                e.saving = true;
                e.error = None;
                return Task::perform(
                    async move {
                        let (bytes, ext) = crate::engine::rt::blocking(move || {
                            encode(&source.bytes, frame, side, limit)
                        })
                        .await
                        .ok_or("Image encoding failed.")??;
                        let name = format!(
                            "{}.{}",
                            std::path::Path::new(&name)
                                .file_stem()
                                .and_then(|n| n.to_str())
                                .unwrap_or("image"),
                            ext
                        );
                        Ok(LocalFile {
                            size: bytes.len() as u64,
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
                    },
                    move |r| Msg::ImageEdit(Input::Saved(id, r)),
                );
            }
            _ => return Task::none(),
        }
        e.redraw();
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transformed_animation_keeps_frames_and_delays() {
        use image::{Delay, Frame as GifFrame, Rgba, RgbaImage};
        let mut input = Vec::new();
        {
            let mut gif = codecs::gif::GifEncoder::new(&mut input);
            for (red, ms) in [(100, 80), (200, 160)] {
                let pixels =
                    RgbaImage::from_fn(8, 4, |x, _| Rgba([if x < 4 { red } else { 0 }, 0, 0, 255]));
                gif.encode_frame(GifFrame::from_parts(
                    pixels,
                    0,
                    0,
                    Delay::from_numer_denom_ms(ms, 1),
                ))
                .unwrap();
            }
        }
        let crop = Frame {
            ratio: Ratio::Square,
            turns: 1,
            zoom: 2.,
            x: 0.5,
            y: 0.,
        };
        let (bytes, ext) = encode(&input, crop, 128, 4096).unwrap();
        assert_eq!(ext, "gif");
        let frames = codecs::gif::GifDecoder::new(Cursor::new(bytes))
            .unwrap()
            .into_frames()
            .collect_frames()
            .unwrap();
        assert_eq!(frames.len(), 2);
        for (frame, (red, ms)) in frames.iter().zip([(100, 80), (200, 160)]) {
            assert_eq!(frame.buffer().dimensions(), (2, 2));
            assert!(frame.buffer().pixels().all(|p| p[0] == red));
            assert_eq!(frame.delay().numer_denom_ms(), (ms, 1));
        }
        assert!(encode(&input, crop, 128, 4).is_err());
    }
}
