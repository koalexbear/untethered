//! A call's own audio devices. A device's name, not its transient index or
//! display label, is what the call opens and the settings keep. None follows
//! the system default. The lists come from PulseAudio on Linux, WASAPI on
//! Windows and the browser itself on the web. So do the apps whose sound a
//! screen share can take, except in the browser.
use std::{collections::BTreeMap, fmt};

#[cfg(target_os = "linux")]
mod pulse;
#[cfg(target_os = "linux")]
pub use pulse::AppStream;
#[cfg(windows)]
mod wasapi;
#[cfg(windows)]
pub use wasapi::AppStream;

/// The browser names no apps: a share's sound is what its picker gives.
#[cfg(target_arch = "wasm32")]
#[derive(Clone, PartialEq, Eq)]
pub enum AppStream {}
#[cfg(target_arch = "wasm32")]
impl fmt::Display for AppStream {
    fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {}
    }
}
#[cfg(target_arch = "wasm32")]
impl AppStream {
    pub async fn present(&self) -> bool {
        match *self {}
    }
}
#[cfg(target_arch = "wasm32")]
impl Catalog {
    /// The browser's (kind, ID, label) of each device.
    pub fn named(devices: Vec<(String, String, String)>) -> Self {
        let of = |kind: &str| {
            let found = devices.iter().filter(|d| d.0 == kind);
            choices(found.map(|d| (d.1.clone(), d.2.clone())).collect())
        };
        Self {
            mics: of("audioinput"),
            speakers: of("audiooutput"),
            streams: vec![],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Port {
    Mic,
    Speaker,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Route {
    pub name: Option<String>,
    // Selecting the same endpoint again retries it after a device failure.
    pub revision: u64,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Choice {
    pub name: Option<String>,
    label: String,
}
impl fmt::Display for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}
impl Choice {
    fn system() -> Self {
        Self {
            name: None,
            label: "System default".into(),
        }
    }
    #[cfg(test)]
    pub fn for_test(name: &str, label: &str) -> Self {
        Self {
            name: Some(name.into()),
            label: label.into(),
        }
    }
}

#[derive(Clone)]
pub struct Catalog {
    pub mics: Vec<Choice>,
    pub speakers: Vec<Choice>,
    pub streams: Vec<AppStream>,
    /// What Go Live can share, where the desktop has no picker to ask.
    #[cfg(windows)]
    pub sources: Vec<crate::desktop_call::ShareSource>,
}
impl Default for Catalog {
    fn default() -> Self {
        Self {
            mics: vec![Choice::system()],
            speakers: vec![Choice::system()],
            streams: vec![],
            #[cfg(windows)]
            sources: vec![],
        }
    }
}
impl Catalog {
    pub fn list(&self, port: Port) -> &[Choice] {
        match port {
            Port::Mic => &self.mics,
            Port::Speaker => &self.speakers,
        }
    }
    pub fn selected(&self, port: Port, route: &Route) -> Choice {
        self.list(port)
            .iter()
            .find(|c| c.name == route.name)
            .cloned()
            .unwrap_or_else(|| Choice {
                name: route.name.clone(),
                label: format!(
                    "Unavailable: {}",
                    route.name.as_deref().unwrap_or("default")
                ),
            })
    }
}
/// The devices an endpoint list names, by label after the system default.
/// Two of the same label are told apart by their names.
fn choices(found: Vec<(String, String)>) -> Vec<Choice> {
    let mut choices: Vec<_> = found
        .into_iter()
        .map(|(name, label)| Choice {
            name: Some(name),
            label,
        })
        .collect();
    let mut counts = BTreeMap::new();
    for c in &choices {
        *counts.entry(c.label.clone()).or_insert(0) += 1;
    }
    for c in &mut choices {
        if counts[&c.label] > 1 {
            c.label = format!("{} ({})", c.label, c.name.as_deref().unwrap());
        }
    }
    choices.sort_by(|a, b| a.label.cmp(&b.label));
    choices.insert(0, Choice::system());
    choices
}
