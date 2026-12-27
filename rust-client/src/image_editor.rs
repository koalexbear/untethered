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
use image::DynamicImage;
use std::{borrow::Cow, sync::Arc, time::Duration};
mod codec;
mod selection;
mod timeline;
use codec::Measured;
use timeline::{Change, Timeline};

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
                // It moved if the room was upgraded meanwhile (drafts.rs).
                let room = app.rooms().newest(&room).to_owned();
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
    Timeline(Change),
    Tick(i64, u64),
    Estimate(i64, u64),
    Measured(i64, u64, Result<Arc<Measured>, &'static str>),
}
pub struct Source {
    bytes: Vec<u8>,
    previews: Vec<DynamicImage>,
    /// Cumulative frame boundaries in milliseconds for playback and trimming.
    times: Vec<u64>,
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
pub struct Editor {
    id: i64,
    owner: String,
    target: Target,
    file: LocalFile,
    source: Option<Arc<Source>>,
    frame: Frame,
    ratio: Ratio,
    timeline: Timeline,
    /// Each frame is uploaded on first display and reused until rotation.
    textures: Vec<Option<picture::Handle>>,
    revision: u64,
    current: Arc<()>,
    measured: Option<Arc<Measured>>,
    side: u32,
    limit: u64,
    error: Option<&'static str>,
}
impl Editor {
    fn refresh_texture(&mut self) {
        let Some(source) = &self.source else { return };
        let i = self.timeline.current;
        if self.textures[i].is_none() {
            let p = self.frame.rotated(&source.previews[i]).to_rgba8();
            self.textures[i] = Some(picture::Handle::from_rgba(
                p.width(),
                p.height(),
                p.into_raw(),
            ));
        }
    }
    fn tick(&mut self) -> Task<Msg> {
        let task = self
            .timeline
            .tick(self.id, &self.source.as_ref().unwrap().times);
        self.refresh_texture();
        task
    }
    fn changed(&mut self) -> Task<Msg> {
        self.revision += 1;
        self.current = Arc::new(());
        self.measured = None;
        self.error = None;
        let (id, revision) = (self.id, self.revision);
        Task::perform(
            crate::engine::rt::sleep(Duration::from_millis(220)),
            move |_| Msg::ImageEdit(Input::Estimate(id, revision)),
        )
    }
    pub fn view(&self, media_limit: u64) -> Element<'_, Msg> {
        responsive(move |available| self.panel(available, self.limit.min(media_limit))).into()
    }
    fn panel(&self, available: Size, limit: u64) -> Element<'_, Msg> {
        let pal = crate::palette::pal();
        let action = |i| Msg::ImageEdit(i);
        let mut content = column![
            text("Edit image").size(22),
            text(&self.file.name).size(14).color(pal.text_secondary)
        ]
        .spacing(8);
        if let Some(source) = &self.source
            && let Some(image) = &self.textures[self.timeline.current]
        {
            let narrow = available.width < 580.;
            let size = self.frame.size(source);
            let r = self.frame.region;
            let height = (available.height * if narrow { 0.32 } else { 0.45 }).clamp(128., 340.);
            let board =
                selection::CropView::new(image, (self.id, self.frame.turns), size, r, self.ratio);
            let original = column![
                row![
                    text("Selection").size(14),
                    Space::new().width(Fill),
                    text(format!("{} × {} px", r.width, r.height))
                        .size(13)
                        .color(pal.text_secondary)
                ],
                board.selection(height),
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
                    button("Rotate 90°").style(button::background).on_press(action(Input::Rotate)),
                ].spacing(10));
            if source.previews.len() > 1 {
                content = content.push(self.timeline.view(&source.times));
            }
        }
        let (status, color) = match &self.measured {
            Some(m) if m.size > limit => (
                format!(
                    "Edited size: {} ({} bytes)  ·  {} over the {} limit",
                    crate::media::size(m.size),
                    m.size,
                    crate::media::size(m.size - limit),
                    crate::media::size(limit)
                ),
                pal.text_warning,
            ),
            Some(m) => (
                format!(
                    "Edited size: {} ({} bytes)  ·  Within the {} limit",
                    crate::media::size(m.size),
                    m.size,
                    crate::media::size(limit)
                ),
                pal.text_positive,
            ),
            None if self.source.is_some() && self.error.is_none() => (
                format!(
                    "Measuring edited size…  ·  Limit: {}",
                    crate::media::size(limit)
                ),
                pal.text_secondary,
            ),
            None => (
                format!("Upload limit: {}", crate::media::size(limit)),
                pal.text_secondary,
            ),
        };
        content = content.push(text(status).size(14).color(color));
        if let Some(note) = self.error {
            content = content.push(text(note));
        } else if self.source.is_none() {
            content = content.push(text("Opening image…"));
        }
        content = content.push(
            row![
                button("Cancel")
                    .style(button::text)
                    .on_press(action(Input::Cancel)),
                Space::new().width(Fill),
                button("Use original")
                    .style(button::background)
                    .on_press_maybe((self.file.size <= limit).then_some(action(Input::Original))),
                button("Apply crop").on_press_maybe(
                    self.measured
                        .as_ref()
                        .is_some_and(|m| m.size <= limit && m.file.is_some())
                        .then_some(action(Input::Apply))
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
        let (ratio, side, limit) = match target {
            Target::Avatar(_) | Target::Profile(false, _) => {
                (Ratio::Square, 4096, crate::engine::profile::AVATAR_LIMIT)
            }
            Target::Profile(true, _) => (Ratio::Banner, 4096, crate::engine::profile::AVATAR_LIMIT),
            Target::Server(id) if crate::server_settings::webm::candidate(&file) => {
                return self.server_settings_picked(id, Some(file));
            }
            Target::Server(id) => match self.server_crop(id) {
                Some(v) => v,
                None => return Task::none(),
            },
            _ => (Ratio::Free, 16384, crate::media::MAX_BYTES),
        };
        self.seq += 1;
        let id = self.seq;
        self.image_editor = Some(Editor {
            id,
            owner: self.matrix_id.clone(),
            file: file.clone(),
            target,
            source: None,
            timeline: Timeline::new(1),
            textures: Vec::new(),
            revision: 0,
            current: Arc::new(()),
            measured: None,
            ratio,
            frame: Frame {
                turns: 0,
                region: Rectangle::with_size(Size::new(1, 1)),
            },
            side,
            limit,
            error: None,
        });
        Task::perform(
            async move {
                let bytes = file.read_bytes(crate::media::MAX_EDIT_BYTES).await?;
                codec::run(move || Source::load(bytes)).await.map(Arc::new)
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
                if matches!(input, Input::Original) && e.file.size > e.limit.min(self.media_limit) {
                    return Task::none();
                }
                let e = self.image_editor.take().unwrap();
                let original =
                    matches!(input, Input::Original) && !matches!(e.target, Target::Attachment(..));
                return e.target.complete(self, original.then_some(e.file));
            }
            Input::Loaded(id, result) if e.id == id => match result {
                Ok(s) => {
                    e.frame.region =
                        selection::with_ratio(Rectangle::with_size(s.size), s.size, e.ratio);
                    e.timeline = Timeline::new(s.previews.len());
                    e.textures = vec![None; s.previews.len()];
                    e.source = Some(s);
                    return Task::batch([e.tick(), e.changed()]);
                }
                Err(why) => {
                    e.error = Some(why);
                    return Task::none();
                }
            },
            Input::Tick(id, generation) if id == e.id && e.timeline.accepts(generation) => {
                return e.tick();
            }
            Input::Timeline(change) => {
                let Some(s) = &e.source else {
                    return Task::none();
                };
                if s.previews.len() < 2 {
                    return Task::none();
                }
                let old = e.timeline.range.clone();
                e.timeline.change(change, s.previews.len());
                let tick = e.tick();
                return if old != e.timeline.range {
                    Task::batch([tick, e.changed()])
                } else {
                    tick
                };
            }
            Input::Estimate(id, rev) if id == e.id && rev == e.revision => {
                let Some(source) = e.source.clone() else {
                    return Task::none();
                };
                let (frame, side, limit, name) = (e.frame, e.side, e.limit, e.file.name.clone());
                let range = e.timeline.range.clone();
                let current = Arc::downgrade(&e.current);
                return Task::perform(
                    codec::run(move || async move {
                        if current.strong_count() == 0 {
                            return Err("Edit changed.");
                        }
                        codec::measure(&source, frame, range, side, limit, &name, current)
                            .await
                            .map(Arc::new)
                    }),
                    move |result| Msg::ImageEdit(Input::Measured(id, rev, result)),
                );
            }
            Input::Measured(id, rev, result) if id == e.id && rev == e.revision => {
                match result {
                    Ok(m) => e.measured = Some(m),
                    Err(why) => e.error = Some(why),
                }
                return Task::none();
            }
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
                e.textures.fill(None);
                e.refresh_texture();
            }
            Input::Ratio(ratio) => {
                let Some(s) = &e.source else {
                    return Task::none();
                };
                e.ratio = ratio;
                e.frame.region = selection::with_ratio(e.frame.region, e.frame.size(s), ratio);
            }
            Input::Apply => {
                let Some(file) = e
                    .measured
                    .as_ref()
                    .filter(|m| m.size <= e.limit.min(self.media_limit))
                    .and_then(|m| m.file.clone())
                else {
                    return Task::none();
                };
                return self
                    .image_editor
                    .take()
                    .unwrap()
                    .target
                    .complete(self, Some(file));
            }
            _ => return Task::none(),
        }
        e.changed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_arch = "wasm32"))]
    #[tokio::test]
    async fn transformed_animation_keeps_frames_and_delays() {
        use image::{AnimationDecoder, Delay, Frame as GifFrame, Rgba, RgbaImage, codecs};
        use std::io::Cursor;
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
        let source = Source::load(input).await.unwrap();
        let live = Arc::new(());
        let measure = |range, limit| {
            codec::measure(
                &source,
                crop,
                range,
                128,
                limit,
                "a.webp",
                Arc::downgrade(&live),
            )
        };
        let full = measure(0..2, 4096).await.unwrap();
        let file = full.file.unwrap();
        assert_eq!(file.name, "a.gif");
        let bytes = file.read_bytes(4096).await.unwrap();
        assert_eq!(bytes.len() as u64, full.size);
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
        let over = measure(0..2, 4).await.unwrap();
        assert_eq!(over.size, full.size);
        assert!(over.file.is_none());
        let trim = measure(1..2, full.size - 1).await.unwrap();
        let bytes = trim.file.unwrap().read_bytes(4096).await.unwrap();
        let kept = codecs::gif::GifDecoder::new(Cursor::new(bytes))
            .unwrap()
            .into_frames()
            .collect_frames()
            .unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].delay().numer_denom_ms(), (160, 1));
        assert!(kept[0].buffer().pixels().all(|p| p[0] == 200));
    }
}
