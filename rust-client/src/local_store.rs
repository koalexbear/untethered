//! Small settings that stay on this device: a JSON file each beside the
//! profile, or in the browser an entry of `localStorage`.
use serde::{Serialize, de::DeserializeOwned};

/// The settings saved as `name`, if there are any that read.
#[cfg(not(target_arch = "wasm32"))]
pub fn load<T: DeserializeOwned>(name: &str) -> Option<T> {
    let path = crate::engine::profile_root()
        .ok()?
        .join(format!("{name}.json"));
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}
/// Save them, or say `failed`.
#[cfg(not(target_arch = "wasm32"))]
pub fn save(name: &str, value: &impl Serialize, failed: &'static str) -> Result<(), &'static str> {
    let write = || {
        let path = crate::engine::profile_root()
            .ok()?
            .join(format!("{name}.json"));
        std::fs::create_dir_all(path.parent()?).ok()?;
        // Replace the file whole, so a crash never leaves half a file.
        let next = path.with_extension("json.new");
        std::fs::write(&next, serde_json::to_vec_pretty(value).ok()?).ok()?;
        std::fs::rename(&next, &path).ok()
    };
    write().ok_or(failed)
}

#[cfg(target_arch = "wasm32")]
fn entry(name: &str) -> Option<(web_sys::Storage, String)> {
    let storage = web_sys::window()?.local_storage().ok()??;
    Some((storage, format!("untethered:{name}:v1")))
}
#[cfg(target_arch = "wasm32")]
pub fn load<T: DeserializeOwned>(name: &str) -> Option<T> {
    let (storage, key) = entry(name)?;
    serde_json::from_str(&storage.get_item(&key).ok()??).ok()
}
#[cfg(target_arch = "wasm32")]
pub fn save(name: &str, value: &impl Serialize, failed: &'static str) -> Result<(), &'static str> {
    let (storage, key) = entry(name).ok_or(failed)?;
    let value = serde_json::to_string(value).map_err(|_| failed)?;
    storage.set_item(&key, &value).map_err(|_| failed)
}
