use std::fmt;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(windows, target_arch = "wasm32"))]
pub(crate) use super::room_video::list_cameras;
#[cfg(target_os = "linux")]
pub(super) use linux::helper;
#[cfg(target_os = "linux")]
pub(crate) use linux::list_cameras;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum CameraChoice {
    #[default]
    Default,
    /// `target` is what the platform opens it by, saved in call_settings.rs.
    /// With PipeWire that's the node's name, which survives restarts, else
    /// its serial; with Media Foundation its symbolic link; the
    /// browser's own ID for it, which changes if you clear its site data.
    Source { target: String, label: String },
}
impl fmt::Display for CameraChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Default => f.write_str("System default"),
            Self::Source { label, .. } => f.write_str(label),
        }
    }
}
/// A target the platform can take as it is. gst-launch joins its arguments
/// into one pipeline description, so spaces or quotes would break it.
#[cfg(target_os = "linux")]
fn plain(target: &str) -> bool {
    !target.is_empty()
        && target
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-:".contains(c))
}
#[cfg(not(target_os = "linux"))]
fn plain(target: &str) -> bool {
    !target.is_empty()
}
impl CameraChoice {
    /// The camera the page saved, as a choice before any list is read.
    pub(crate) fn saved(camera: Option<&crate::call_settings::Camera>) -> Self {
        match camera {
            Some(c) if plain(&c.target) => Self::Source {
                target: c.target.clone(),
                label: c.label.clone(),
            },
            _ => Self::Default,
        }
    }
    /// What the platform opens; None for the system default.
    pub(crate) fn target(&self) -> Option<&str> {
        match self {
            Self::Default => None,
            Self::Source { target, .. } => Some(target),
        }
    }
    /// What the page saves for this choice.
    pub(crate) fn to_saved(&self) -> Option<crate::call_settings::Camera> {
        match self {
            Self::Default => None,
            Self::Source { target, label } => Some(crate::call_settings::Camera {
                target: target.clone(),
                label: label.clone(),
            }),
        }
    }
}
