//! WASAPI's devices, and the apps playing sound through them.
use super::{Catalog, Choice, choices};
use crate::desktop_call::wasapi::{Com, endpoint_id};
use std::{collections::BTreeMap, fmt, path::Path};
use windows::{
    Win32::{
        Foundation::{CloseHandle, FILETIME, HANDLE, WAIT_TIMEOUT},
        Media::Audio::*,
        Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW},
        System::{Com::*, Threading::*},
        UI::Shell::PropertiesSystem::PROPERTYKEY,
    },
    core::{GUID, HSTRING, Interface, PWSTR, Result},
};

/// PKEY_Device_FriendlyName: "Microphone (USB Audio)".
const NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

/// An app playing sound. Its sound is recorded by process, so all of its
/// streams belong to one entry.
#[derive(Clone, PartialEq, Eq)]
pub struct AppStream {
    pub process: u32,
    /// When the process started: its number can be used again.
    started: u64,
    label: String,
}
impl fmt::Display for AppStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}
impl AppStream {
    #[cfg(test)]
    pub fn for_test(process: u32, label: &str) -> Self {
        Self {
            process,
            started: 0,
            label: label.into(),
        }
    }
    pub async fn present(&self) -> bool {
        Process::open(self.process).is_some_and(|p| p.running() && p.started() == self.started)
    }
}

impl Catalog {
    pub async fn read() -> std::result::Result<Self, &'static str> {
        tokio::task::spawn_blocking(|| {
            let _com = Com::start()?;
            // SAFETY: COM runs on this thread until the objects are gone.
            unsafe {
                let all: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                Ok(Self {
                    mics: devices(&all, eCapture)?,
                    speakers: devices(&all, eRender)?,
                    // No list of apps is no reason to have no devices.
                    streams: apps(&all).unwrap_or_default(),
                    ..Catalog::default()
                })
            }
        })
        .await
        .map_err(|_| "Audio device query failed.")?
        .map_err(|_: windows::core::Error| "Cannot list audio devices. Refresh to try again.")
    }
}

unsafe fn endpoints(all: &IMMDeviceEnumerator, flow: EDataFlow) -> Result<Vec<IMMDevice>> {
    unsafe {
        let list = all.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
        (0..list.GetCount()?).map(|i| list.Item(i)).collect()
    }
}
unsafe fn devices(all: &IMMDeviceEnumerator, flow: EDataFlow) -> Result<Vec<Choice>> {
    let mut found = vec![];
    for device in unsafe { endpoints(all, flow) }? {
        let Ok(id) = endpoint_id(&device) else {
            continue;
        };
        let name = unsafe { device.OpenPropertyStore(STGM_READ) }
            .and_then(|p| unsafe { p.GetValue(&NAME) })
            .map(|v| v.to_string())
            .ok()
            .filter(|n| !n.trim().is_empty());
        let name = name.unwrap_or_else(|| "Unnamed device".into());
        found.push((id, name));
    }
    Ok(choices(found))
}
unsafe fn apps(all: &IMMDeviceEnumerator) -> Result<Vec<AppStream>> {
    let mut found = BTreeMap::new();
    for device in unsafe { endpoints(all, eRender) }? {
        let sessions = unsafe {
            device
                .Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)
                .and_then(|m| m.GetSessionEnumerator())
        };
        let Ok(sessions) = sessions else {
            continue;
        };
        for i in 0..unsafe { sessions.GetCount() }? {
            let Ok(session) =
                unsafe { sessions.GetSession(i) }.and_then(|s| s.cast::<IAudioSessionControl2>())
            else {
                continue;
            };
            let playing = unsafe { session.GetState() } == Ok(AudioSessionStateActive);
            // S_OK for the system's own beeps, S_FALSE for an app.
            let beeps = unsafe { session.IsSystemSoundsSession() }.0 == 0;
            let Ok(id) = (unsafe { session.GetProcessId() }) else {
                continue;
            };
            if !playing || beeps || id == 0 || id == std::process::id() {
                continue;
            }
            if let Some(process) = Process::open(id) {
                found.entry(id).or_insert_with(|| AppStream {
                    process: id,
                    started: process.started(),
                    label: process.name().unwrap_or_else(|| format!("Process {id}")),
                });
            }
        }
    }
    let mut apps: Vec<_> = found.into_values().collect();
    let mut counts = BTreeMap::new();
    for app in &apps {
        *counts.entry(app.label.clone()).or_insert(0) += 1;
    }
    for app in &mut apps {
        if counts[&app.label] > 1 {
            app.label = format!("{} (#{})", app.label, app.process);
        }
    }
    apps.sort_by(|a, b| a.label.cmp(&b.label));
    Ok(apps)
}

struct Process(HANDLE);
impl Process {
    fn open(id: u32) -> Option<Self> {
        // SAFETY: closed on drop.
        unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                id,
            )
        }
        .ok()
        .map(Self)
    }
    fn running(&self) -> bool {
        // SAFETY: the handle lives as long as `self`.
        unsafe { WaitForSingleObject(self.0, 0) == WAIT_TIMEOUT }
    }
    fn started(&self) -> u64 {
        let mut times = [FILETIME::default(); 4];
        let [created, exited, kernel, user] = &mut times;
        // SAFETY: the out pointers are valid for the call.
        let _ = unsafe { GetProcessTimes(self.0, created, exited, kernel, user) };
        u64::from(times[0].dwHighDateTime) << 32 | u64::from(times[0].dwLowDateTime)
    }
    /// What the program calls itself ("Google Chrome"), else its file's name.
    fn name(&self) -> Option<String> {
        let mut path = [0u16; 1024];
        let mut length = path.len() as u32;
        // SAFETY: the buffer and its length match.
        unsafe {
            QueryFullProcessImageNameW(
                self.0,
                PROCESS_NAME_WIN32,
                PWSTR(path.as_mut_ptr()),
                &mut length,
            )
        }
        .ok()?;
        let path = String::from_utf16_lossy(&path[..length as usize]);
        let clean = |s: String| {
            let s: String = s.chars().filter(|c| !c.is_control()).take(60).collect();
            Some(s.trim().to_owned()).filter(|s| !s.is_empty())
        };
        description(&path)
            .and_then(clean)
            .or_else(|| clean(Path::new(&path).file_stem()?.to_str()?.to_owned()))
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: made by `open`.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The FileDescription in a program's version information.
fn description(path: &str) -> Option<String> {
    let path = HSTRING::from(path);
    // SAFETY: VerQueryValueW points into `info`, which outlives the reads.
    unsafe {
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 {
            return None;
        }
        let mut info = vec![0u8; size as usize];
        GetFileVersionInfoW(&path, 0, size, info.as_mut_ptr().cast()).ok()?;
        let query = |key: &str| {
            let (mut value, mut length) = (std::ptr::null_mut(), 0);
            VerQueryValueW(
                info.as_ptr().cast(),
                &HSTRING::from(key),
                &mut value,
                &mut length,
            )
            .as_bool()
            .then_some((value.cast::<u16>(), length as usize))
            .filter(|(v, n)| !v.is_null() && *n > 0)
        };
        // The first language it has, as (language, code page).
        let (languages, bytes) = query(r"\VarFileInfo\Translation")?;
        if bytes < 4 {
            return None;
        }
        let (language, page) = (*languages, *languages.add(1));
        let (text, length) = query(&format!(
            r"\StringFileInfo\{language:04x}{page:04x}\FileDescription"
        ))?;
        let text = std::slice::from_raw_parts(text, length);
        Some(String::from_utf16_lossy(
            text.split(|&c| c == 0).next().unwrap_or_default(),
        ))
    }
}
