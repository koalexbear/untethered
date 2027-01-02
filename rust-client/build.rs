//! Sets `cfg(calls)`: this build has voice and video calls (desktop_call.rs
//! and what belongs to it). One name for the platforms with calls, so the
//! call code doesn't spell them out at every use.
//!
//! - Linux.
//! - The browser, on LiveKit's own library for it (`livekit-web/`).
//! - Windows, built with Microsoft's toolchain: LiveKit's WebRTC library for
//!   Windows only links there. A MinGW build (`x86_64-pc-windows-gnu`, used
//!   for quick checks from Linux) leaves calls out, unless the
//!   `windows-calls-check` feature asks for them: that build type-checks
//!   the Windows call code but can't be linked.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-check-cfg=cfg(calls)");
    let target = |name: &str| std::env::var(format!("CARGO_CFG_{name}")).unwrap_or_default();
    let calls = match target("TARGET_OS").as_str() {
        "linux" => true,
        "windows" => {
            target("TARGET_ENV") == "msvc"
                || std::env::var_os("CARGO_FEATURE_WINDOWS_CALLS_CHECK").is_some()
        }
        _ => target("TARGET_ARCH") == "wasm32",
    };
    if calls {
        println!("cargo:rustc-cfg=calls");
    }
}
