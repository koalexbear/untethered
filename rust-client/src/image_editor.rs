//! Local upload framing. Editing a staged attachment never writes to its
//! original file. Pickers retain their request IDs until Apply or Cancel.
use crate::{App, Msg, media::LocalFile};
use iced::{
    Element, Fill, Rectangle, Size, Task,
    widget::{
        Space, button, column, container, image as picture, opaque, pick_list, responsive, row,
        scrollable, text,
    },
};
use image::{
    AnimationDecoder, DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, codecs,
};
use std::{
    borrow::Cow,
    io::{self, Cursor, Write},
    sync::Arc,
};
mod selection;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ratio {
    Free,
    Original,
    Square,
    Wide,
    Banner,
    Portrait,
}
impl std::fmt::Display for Ratio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Free => "Freeform",
            Self::Original => "Original ratio",
            Self::Square => "Square (1:1)",
            Self::Wide => "Wide (16:9)",
            Self::Banner => "Profile banner",
            Self::Portrait => "Portrait (4:5)",
        })
    }
}
impl Ratio {
    fn aspect(self, size: Size<u32>) -> Option<f32> {
        Some(match self {
            Self::Free => return None,
            Self::Original => size.width as f32 / size.height as f32,
            Self::Square => 1.,
            Self::Wide => 16. / 9.,
            Self::Banner => 392. / 120.,
            Self::Portrait => 4. / 5.,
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
    Select(Rectangle<u32>),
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
    size: Size<u32>,
}
#[derive(Clone, Copy)]
struct Frame {
    turns: u8,
    /// Pixels of the full-resolution image after rotating, not the thumbnail.
    region: Rectangle<u32>,
}
impl Frame {
    fn rotated(self, input: &DynamicImage) -> Cow<'_, DynamicImage> {
        match self.turns {
            1 => Cow::Owned(input.rotate90()),
            2 => Cow::Owned(input.rotate180()),
            3 => Cow::Owned(input.rotate270()),
            _ => Cow::Borrowed(input),
        }
    }
    fn size(self, source: &Source) -> Size<u32> {
        if self.turns % 2 == 1 {
            Size::new(source.size.height, source.size.width)
        } else {
            source.size
        }
    }
    fn render(self, input: &DynamicImage, max: u32) -> DynamicImage {
        let r = self.region;
        let crop = self.rotated(input).crop_imm(r.x, r.y, r.width, r.height);
        if crop.width().max(crop.height()) > max {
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
            Some((
                d.loop_count(),
                image::metadata::Orientation::NoTransforms,
                d.into_frames(),
            ))
        }
        ImageFormat::WebP => {
            let mut d =
                codecs::webp::WebPDecoder::new(Cursor::new(bytes)).map_err(|_| "Invalid WebP.")?;
            d.has_animation().then(|| {
                let orientation = d
                    .orientation()
                    .unwrap_or(image::metadata::Orientation::NoTransforms);
                (d.loop_count(), orientation, d.into_frames())
            })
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
    let ext = if let Some((repeat, orientation, frames)) = frames {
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
            let mut image = DynamicImage::ImageRgba8(f.into_buffer());
            image.apply_orientation(orientation);
            let crop = frame.render(&image, side).into_rgba8();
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
    ratio: Ratio,
    image: Option<picture::Handle>,
    side: u32,
    limit: u64,
    saving: bool,
    error: Option<&'static str>,
}
impl Editor {
    // Both panes share this texture; dragging updates only the selection.
    fn refresh_image(&mut self) {
        if let Some(s) = &self.source {
            let small = self.frame.rotated(&s.preview).to_rgba8();
            self.image = Some(picture::Handle::from_rgba(
                small.width(),
                small.height(),
                small.into_raw(),
            ));
        }
    }
    pub fn view(&self) -> Element<'_, Msg> {
        responsive(|available| self.panel(available)).into()
    }
    fn panel(&self, available: Size) -> Element<'_, Msg> {
        let pal = crate::palette::pal();
        let action = |i| Msg::ImageEdit(i);
        let mut content = column![
            text("Edit image").size(22),
            text(&self.file.name).size(14).color(pal.text_secondary)
        ]
        .spacing(8);
        if let (Some(source), Some(image)) = (&self.source, &self.image) {
            let narrow = available.width < 580.;
            let size = self.frame.size(source);
            let r = self.frame.region;
            let height = (available.height * if narrow { 0.32 } else { 0.45 }).clamp(128., 340.);
            let board = selection::CropView::new(image, size, r, self.ratio);
            let original = column![
                row![
                    text("Selection").size(14),
                    Space::new().width(Fill),
                    text(format!("{} × {} px", r.width, r.height))
                        .size(13)
                        .color(pal.text_secondary)
                ],
                board.selection(height, !self.saving),
            ]
            .spacing(6)
            .width(iced::Length::FillPortion(3));
            let result = column![
                text("Preview").size(14),
                board.preview(if narrow { 96. } else { height }),
            ]
            .spacing(6)
            .width(iced::Length::FillPortion(1));
            let panes: Element<'_, Msg> = if narrow {
                column![original, result].spacing(8).into()
            } else {
                row![original, result].spacing(14).into()
            };
            content = content.push(panes)
                .push(text("Drag to select. Drag inside the selection to move it, or drag a corner to resize.").size(13).color(pal.text_secondary))
                .push(row![
                    pick_list([Ratio::Free, Ratio::Original, Ratio::Square, Ratio::Wide, Ratio::Banner, Ratio::Portrait],
                        Some(self.ratio), |r| Msg::ImageEdit(Input::Ratio(r))),
                    button("Rotate 90°").style(button::background).on_press_maybe((!self.saving).then_some(action(Input::Rotate))),
                ].spacing(10));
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
                button("Cancel")
                    .style(button::text)
                    .on_press(action(Input::Cancel)),
                Space::new().width(Fill),
                button("Use original")
                    .style(button::background)
                    .on_press(action(Input::Original)),
                button("Apply crop").on_press_maybe(
                    (self.source.is_some() && !self.saving).then_some(action(Input::Apply))
                )
            ]
            .spacing(10),
        );
        opaque(
            container(
                container(scrollable(content.padding(16)))
                    .max_width(780)
                    .style(move |_| container::Style {
                        background: Some(pal.bg_primary.into()),
                        border: iced::Border::default()
                            .color(pal.border_card)
                            .width(1.)
                            .rounded(10.),
                        ..Default::default()
                    }),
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
            _ => (Ratio::Free, 16384),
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
            image: None,
            ratio,
            frame: Frame {
                turns: 0,
                region: Rectangle::with_size(Size::new(1, 1)),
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
                        size: Size::new(im.width(), im.height()),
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
                Ok(s) => {
                    e.frame.region =
                        selection::with_ratio(Rectangle::with_size(s.size), s.size, e.ratio);
                    e.source = Some(s);
                    e.refresh_image();
                }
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
            Input::Select(region) => e.frame.region = region,
            Input::Rotate => {
                let Some(s) = &e.source else {
                    return Task::none();
                };
                let height = e.frame.size(s).height;
                let r = e.frame.region;
                e.frame.turns = (e.frame.turns + 1) % 4;
                let rotated = Rectangle {
                    x: height - r.y - r.height,
                    y: r.x,
                    width: r.height,
                    height: r.width,
                };
                e.frame.region = selection::with_ratio(rotated, e.frame.size(s), e.ratio);
                e.refresh_image();
            }
            Input::Ratio(ratio) => {
                let Some(s) = &e.source else {
                    return Task::none();
                };
                e.ratio = ratio;
                e.frame.region = selection::with_ratio(e.frame.region, e.frame.size(s), ratio);
            }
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
            turns: 1,
            region: Rectangle {
                x: 1,
                y: 0,
                width: 2,
                height: 2,
            },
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
