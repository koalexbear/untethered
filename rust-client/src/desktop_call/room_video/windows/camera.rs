//! Cameras through Media Foundation: a source reader on the camera's mode
//! closest to what the call sends, decoded to NV12.
use super::*;
use ::windows::{
    Win32::{
        Foundation::{E_ACCESSDENIED, E_FAIL},
        Media::MediaFoundation::*,
        System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize},
    },
    core::{GUID, PWSTR},
};
use livekit::webrtc::native::yuv_helper;

type Win<T> = ::windows::core::Result<T>;
const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

/// COM and Media Foundation on this thread.
struct Platform;
impl Platform {
    fn start() -> Win<Self> {
        // SAFETY: both are undone by the drop, on the same thread.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) {
                CoUninitialize();
                return Err(e);
            }
        }
        Ok(Self)
    }
}
impl Drop for Platform {
    fn drop(&mut self) {
        // SAFETY: `start` succeeded on this thread.
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

/// A connected camera, not yet open.
struct Found {
    /// Its device path, which stays the same while it's in that port.
    link: String,
    name: String,
    device: IMFActivate,
}
fn cameras() -> Win<Vec<Found>> {
    // SAFETY: the list and its strings are ours to free once read.
    unsafe {
        let mut wanted = None;
        MFCreateAttributes(&mut wanted, 1)?;
        let wanted = wanted.ok_or(E_FAIL)?;
        wanted.SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )?;
        let (mut list, mut count) = (std::ptr::null_mut(), 0);
        MFEnumDeviceSources(&wanted, &mut list, &mut count)?;
        let devices: Vec<_> = (0..count as usize)
            .filter_map(|i| list.add(i).read())
            .collect();
        CoTaskMemFree(Some(list.cast()));
        let text = |device: &IMFActivate, key: &GUID| {
            let (mut text, mut length) = (PWSTR::null(), 0);
            device
                .GetAllocatedString(key, &mut text, &mut length)
                .ok()?;
            let found = text.to_string().ok();
            CoTaskMemFree(Some(text.0.cast()));
            found.filter(|t| !t.is_empty())
        };
        Ok(devices
            .into_iter()
            .filter_map(|device| {
                Some(Found {
                    link: text(
                        &device,
                        &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
                    )?,
                    name: text(&device, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)
                        .unwrap_or_else(|| "Camera".into()),
                    device,
                })
            })
            .collect())
    }
}

/// The cameras connected, after the system default (the first).
pub(crate) async fn list_cameras() -> Result<Vec<CameraChoice>> {
    let found = tokio::task::spawn_blocking(|| {
        let _platform = Platform::start()?;
        Ok(cameras()?
            .into_iter()
            .map(|c| (c.link, c.name))
            .collect::<Vec<_>>())
    })
    .await
    .map_err(|_| "Camera list unavailable.")?
    .map_err(|_: ::windows::core::Error| "Could not list cameras.")?;
    let several = |name: &str| found.iter().filter(|(_, n)| n == name).count() > 1;
    let named = found
        .iter()
        .enumerate()
        .map(|(i, (link, name))| CameraChoice::Source {
            target: link.clone(),
            label: if several(name) {
                format!("{name} ({})", i + 1)
            } else {
                name.clone()
            },
        });
    Ok(std::iter::once(CameraChoice::Default)
        .chain(named)
        .collect())
}

pub(super) fn capture(
    target: Option<&str>,
    quality: Quality,
    opened: &dyn Fn((u32, u32)) -> Out,
) -> std::result::Result<(), &'static str> {
    const FAILED: &str = "Could not open the camera. Another app may be using it.";
    let _platform = Platform::start().map_err(|_| "Media Foundation isn't available.")?;
    let camera = cameras()
        .map_err(|_| "Could not list cameras.")?
        .into_iter()
        .find(|c| target.is_none_or(|t| c.link == t))
        .ok_or(if target.is_some() {
            "The chosen camera isn't connected."
        } else {
            "No camera available."
        })?;
    // SAFETY: COM runs on this thread until everything below is gone.
    let device = unsafe { camera.device.ActivateObject::<IMFMediaSource>() }.map_err(explain)?;
    let device = Camera(device);
    let reader = open(&device.0, quality).map_err(|_| FAILED)?;
    let out = opened((quality.width, quality.height));
    let mut picture = Picture::of(&reader).map_err(|_| FAILED)?;
    // Keep the rate asked for from a camera that only has faster ones.
    let period = SECOND / quality.fps.max(1);
    let mut due = std::time::Instant::now();
    while !out.closed() {
        let (mut flags, mut sample) = (0, None);
        // SAFETY: the out pointers are valid for the call.
        unsafe { reader.ReadSample(VIDEO, 0, None, Some(&mut flags), None, Some(&mut sample)) }
            .map_err(|_| "The camera stopped.")?;
        let has = |flag: MF_SOURCE_READER_FLAG| flags & flag.0 as u32 != 0;
        if has(MF_SOURCE_READERF_ERROR) || has(MF_SOURCE_READERF_ENDOFSTREAM) {
            return Err("The camera stopped.");
        }
        if has(MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED) {
            picture = Picture::of(&reader).map_err(|_| FAILED)?;
        }
        let Some(sample) = sample else {
            continue;
        };
        let now = std::time::Instant::now();
        // A little early counts as on time: cameras jitter.
        if now + period / 4 < due {
            continue;
        }
        due = (due + period).max(now);
        if let Ok(frame) = picture.read(&sample) {
            out.picture(frame);
        }
    }
    Ok(())
}
fn explain(e: ::windows::core::Error) -> &'static str {
    if e.code() == E_ACCESSDENIED {
        "Windows blocked the camera. Allow camera access for desktop apps in Settings → Privacy & security → Camera."
    } else {
        "Could not open the camera. Another app may be using it."
    }
}
/// The open camera; its light goes out when this is dropped.
struct Camera(IMFMediaSource);
impl Drop for Camera {
    fn drop(&mut self) {
        // SAFETY: a plain call; the source isn't used after it.
        let _ = unsafe { self.0.Shutdown() };
    }
}

/// A reader giving NV12 in the camera's mode nearest to `quality`.
fn open(camera: &IMFMediaSource, quality: Quality) -> Win<IMFSourceReader> {
    // SAFETY: COM runs on this thread for as long as the reader.
    unsafe {
        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 1)?;
        let attributes = attributes.ok_or(E_FAIL)?;
        // Decode and convert whatever the camera gives (MJPEG, YUY2…).
        attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
        let reader = MFCreateSourceReaderFromMediaSource(camera, &attributes)?;
        let mut best: Option<(u64, IMFMediaType)> = None;
        for i in 0.. {
            let Ok(native) = reader.GetNativeMediaType(VIDEO, i) else {
                break;
            };
            let (Ok(size), Ok(rate)) = (
                native.GetUINT64(&MF_MT_FRAME_SIZE),
                native.GetUINT64(&MF_MT_FRAME_RATE),
            ) else {
                continue;
            };
            let (w, h) = ((size >> 32) as u32, size as u32);
            let fps = (rate >> 32) as f64 / f64::from((rate as u32).max(1));
            let penalty = mode_penalty((w, h), fps, quality);
            if best.as_ref().is_none_or(|(least, _)| penalty < *least) {
                best = Some((penalty, native));
            }
        }
        if let Some((_, native)) = best {
            reader.SetCurrentMediaType(VIDEO, None, &native)?;
        }
        let wanted = MFCreateMediaType()?;
        wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        wanted.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        reader.SetCurrentMediaType(VIDEO, None, &wanted)?;
        Ok(reader)
    }
}
/// How far a camera's mode is from what the call sends; less is nearer. A
/// mode that's too small or too slow is worse than one with pixels to drop.
fn mode_penalty((w, h): (u32, u32), fps: f64, quality: Quality) -> u64 {
    let side = |have: u32, want: u32| {
        if have < want {
            u64::from(want - have) * 4
        } else {
            u64::from(have - want)
        }
    };
    let slow = (f64::from(quality.fps) - fps).max(0.);
    side(w, quality.width) + side(h, quality.height) + (slow * 200.) as u64
}

/// The reader's NV12 pictures.
struct Picture {
    width: u32,
    height: u32,
    stride: u32,
}
impl Picture {
    fn of(reader: &IMFSourceReader) -> Win<Self> {
        // SAFETY: plain calls on a live reader.
        unsafe {
            let format = reader.GetCurrentMediaType(VIDEO)?;
            let size = format.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (width, height) = ((size >> 32) as u32, size as u32);
            if width < 2 || height < 2 {
                return Err(E_FAIL.into());
            }
            let stride = format
                .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                .ok()
                .filter(|s| (width..=width * 2).contains(s))
                .unwrap_or(width);
            Ok(Self {
                width,
                height,
                stride,
            })
        }
    }
    fn read(&self, sample: &IMFSample) -> Win<I420Buffer> {
        // SAFETY: the buffer stays locked while it's read, and its length is
        // checked before it's cut into planes.
        unsafe {
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut data, mut length) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut data, None, Some(&mut length))?;
            let picture = self.convert(std::slice::from_raw_parts(data, length as usize));
            buffer.Unlock()?;
            picture.ok_or_else(|| E_FAIL.into())
        }
    }
    fn convert(&self, bytes: &[u8]) -> Option<I420Buffer> {
        // Contiguous planes are as tall as the picture, or padded to 16
        // lines by a decoder: the length tells.
        let lines = bytes.len() as u32 * 2 / 3 / self.stride;
        if lines < self.height {
            return None;
        }
        let (y, uv) = bytes.split_at((self.stride * lines) as usize);
        let mut out = I420Buffer::new(self.width, self.height);
        let (sy, su, sv) = out.strides();
        let (dy, du, dv) = out.data_mut();
        yuv_helper::nv12_to_i420(
            y,
            self.stride,
            uv,
            self.stride,
            dy,
            sy,
            du,
            su,
            dv,
            sv,
            self.width as i32,
            self.height as i32,
        );
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cameras_open_in_the_nearest_mode() {
        let best = |modes: &[((u32, u32), f64)]| {
            *modes
                .iter()
                .min_by_key(|(size, fps)| mode_penalty(*size, *fps, Quality::CAMERA))
                .unwrap()
        };
        let hd = ((1280, 720), 30.);
        assert_eq!(best(&[((640, 480), 30.), hd, ((1920, 1080), 30.)]), hd);
        // 720p at 10 fps loses to 1080p at full speed.
        let full = ((1920, 1080), 30.);
        assert_eq!(best(&[((1280, 720), 10.), full]), full);
        // Too small loses to too large.
        assert_eq!(best(&[((640, 360), 30.), full]), full);
    }
}
