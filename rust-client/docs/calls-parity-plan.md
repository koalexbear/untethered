# Calls, streaming and screen sharing: Discord parity plan

**2026-11-25 · reviewed at `main` `70d5d0a` · research and planning only, no code changed**

This compares Untethered's Linux MatrixRTC calls with Discord's voice, video and
Go Live features. It ranks the gaps, then lays out a delivery order of small,
shippable steps. Each step lists the files involved, the approach and how to
verify it with the existing harnesses. The non-call UI restyle (canvas icon set in
`view/icons.rs`, hover toolbar in `view/hover.rs`, Discord palette in `view.rs`,
Discord-style user panel) is still uncommitted in the main checkout. Every UI
step below builds on it and waits until it lands.

## Summary: what to do first

1. **Fix video quality.** Today a screen share is captured at 960×540 and at most
   12 fps. LiveKit then *encodes it at 5 fps and 400 kbps*, because we never set an
   encoding and its screen-share preset table picks `H720_FPS5` for a 960-px source.
   Receivers redraw every 100 ms (10 fps). Explicit encodings, source-size capture
   and a faster render path are mostly in `desktop_call/room_video.rs`. This is the
   cheapest large visible win. (Step V1.)
2. **Add voice processing.** No echo cancellation, noise suppression or gain
   control runs on the microphone (`AudioSourceOptions::default()` is all `false`),
   and there is no input-sensitivity gate. `libwebrtc` 0.4.2, already linked, ships
   an `AudioProcessingModule` with AEC, AGC, HPF and NS. It needs the far-end mix as
   its reference signal, so first mix playback in-process into one output stream.
   (Steps A1 and A2.)
3. **Make voice rooms survive a network blip.** DMs already recover from short
   outages, but a voice room treats `RoomEvent::Reconnecting` as fatal
   (`channel.rs:371`). Neither path rejoins after the 16 s delayed leave fires.
   (Step R1.)
4. **Adopt Discord's call layout once the restyle lands:** a compact Voice
   Connected panel above the user panel, with Mute/Deafen moving into the user
   panel and a persisted Voice & Video settings page replacing the per-call
   Devices/Mixer drawer. (Steps U1 and U2.)
5. **Build a real Go Live flow and a global push-to-talk key.** Add *Screen* as well
   as *Window*, quality/fps choice, inline audio choice and an opt-in **Watch
   stream**. Use the XDG GlobalShortcuts portal for push-to-talk while another app
   has focus. Discord itself only shipped that on Wayland this month. (Steps U4
   and K1.)

Windows and web calls are large, separate projects (P1, P2). The engine move to
matrix-rust-sdk affects how call signaling is written, not what the user sees
(see [Engine boundary](#engine-boundary-gomuks-today-matrix-rust-sdk-next)).

---

## 1. Where Untethered is today

Verified on Linux with Element Web 1.12.35 and between native clients (see
`ROADMAP.md` milestone 3 and `experiments/rtc-audio/README.md`):

- **Lifecycle.** Encrypted DM voice/video, ringing, decline, cancel, no answer,
  answered on another device, TURN-only, and short-outage DM recovery (6.5 s link
  loss, no redial).
- **Voice rooms.** Join without ringing. The roster appears under the channel with a
  text **Speaking** label. Per-user mixer (0–200 %), push-to-talk on Right Ctrl while
  the window is focused, key rotation on every roster change.
- **Video.** Portal camera with live switching, grid/focus stage, theater view, a
  dock preview while browsing.
- **Sharing.** Portal **window** share. One selected app's playback stream is sent as
  an encrypted `ScreenshareAudio` track. Incoming tab audio is playable separately.

How the media path is built, with the facts that matter for parity:

| Area | Implementation | Consequence |
|---|---|---|
| Video capture | `gst-launch-1.0 pipewiresrc … videorate max-rate=12 … video/x-raw,format=I420,width=960,height=540` piped raw to the app ([room_video.rs:342-377](../rust-client/src/desktop_call/room_video.rs)) | Every source is letterboxed to 960×540 at ≤12 fps |
| Video encode | `TrackPublishOptions { simulcast: false, ..Default::default() }` with no `video_encoding` ([room_video.rs:619-628](../rust-client/src/desktop_call/room_video.rs)). LiveKit 0.12 `compute_appropriate_encoding` chooses `screenshare::H720_FPS5` (400 kbps, 5 fps) for a 960-px share and `video::H720` (1.7 Mbps, 30 fps) for a 960-px camera | **Screen share: 5 fps.** Camera: 12 fps capture. VP8 software encoder |
| Video render | One decode task per track. Every 100 ms it scales to ≤960×540, converts to RGBA on the CPU and creates a new `image::Handle` ([room_video.rs:147-193](../rust-client/src/desktop_call/room_video.rs)) | ≤10 fps on screen. A new texture per frame per tile |
| Subscription | All admitted camera/screen tracks are subscribed at full quality. `adaptive_stream` and `dynacast` are off (SDK defaults) | Bandwidth and CPU grow with every camera, even when the stage is hidden |
| Mic | `pacat --record` mono s16le 48 kHz, 40 ms latency, into `NativeAudioSource(AudioSourceOptions::default())` ([desktop_call.rs:1040](../rust-client/src/desktop_call.rs), [:1217-1241](../rust-client/src/desktop_call.rs)) | No AEC/NS/AGC, no VAD gate. PulseAudio/PipeWire-Pulse only |
| Playback | One `pacat --playback` child **per remote audio track** with gain applied in Rust ([desktop_call.rs:1284-1346](../rust-client/src/desktop_call.rs)). DM playback passes `user: None` ([desktop_call.rs:786-793](../rust-client/src/desktop_call.rs)) | N processes for N speakers. No far-end mix for AEC. **No per-user volume in DMs** |
| Recovery | DM: keeps the membership, waits for SDK `Reconnected` and rebinds tracks, up to 60 s. Fails once the 16 s delayed leave lapses (`LEASE`, `RECOVERY_LIMIT` at [desktop_call.rs:60-61](../rust-client/src/desktop_call.rs)). Voice room: returns "Voice room connection lost." on the first `Reconnecting` ([channel.rs:370-371](../rust-client/src/desktop_call/channel.rs)) | Voice channels drop on any SFU hiccup |
| Push-to-talk | Iced window keyboard events for `ControlRight` only ([main.rs:2132-2149](../rust-client/src/main.rs)). The setting lives in memory (`room_ptt`) | Fixed key, focused window only, forgotten on quit |
| Share source | `SourceType::Window` only, `CursorMode::Hidden`, `PersistMode::DoNot` ([room_video.rs:302-327](../rust-client/src/desktop_call/room_video.rs)) | No full-monitor share, no cursor, picker every time |
| Platforms | `livekit` is a `cfg(target_os = "linux")` dependency ([Cargo.toml](../rust-client/Cargo.toml)). The call stage and controls modules are Linux-only | No calls on Windows or web |

The [evidence screenshots](../experiments/rtc-audio/evidence/) predate commit
`76d6e43`, which moved the controls from a bottom pill bar into the sidebar dock
(`call_bar` in `view.rs`). In theater view that 211-px dock now floats over the
bottom-left of the stage.

---

## 2. Gap analysis

### 2.1 UX and UI against Discord

| Area | Discord | Untethered today | Gap |
|---|---|---|---|
| **Voice Connected panel** | A compact block above the user panel. Green "Voice Connected" with a signal icon (click for ping and packet loss), "#channel / Server" link, Disconnect, noise-suppression toggle. Then Camera / Screen (/Activity / Soundboard) buttons | `call_bar` stacks status, room name, Mic/Camera/Screen/Hang-up icons, text buttons Deafen/Devices/Mixer, the PTT checkbox and a scrolling drawer of pick-lists and sliders ([view.rs:246-560](../rust-client/src/view.rs)) | Too tall and settings-heavy. Mute sits in the call block. No connection quality. No link back to the channel. **Done:** layout, link and Disconnect (U1); signal colour, ping popover and noise-suppression toggle (C4) |
| **Mute / Deafen** | In the user panel next to Settings, always visible, each with a chevron menu for input/output device. Also used outside calls (pre-mute before joining) | In the call block only. Deafen is a text button | Move into the restyled user panel. Allow muting before joining |
| **Voice channel rows** | 24-px avatar, green speaking ring, red slashed mic/headphones icons, camera icon, red **LIVE** pill. Click LIVE to watch | Indented name. Bold green "Speaking" text ([view.rs:740-757](../rust-client/src/view.rs)) | Avatars, ring, state icons, LIVE, click-to-watch |
| **Per-user volume** | Right-click a user → **User Volume** 0–200 %, Mute, Disable Video, Profile/Message | **Mixer** drawer in the call bar, voice rooms only | Context menu on rows and tiles. Local mute. DMs too |
| **Call stage** | Grid or focus, speaking border, name + mute badge, hover controls on each tile (pin/focus, fullscreen, popout for streams, volume). Bottom bar (camera, screen, mute, deafen, disconnect). Chat toggle, "hide non-video members", full screen, popout window | Grid/focus, green border while speaking, name + LIVE badge, click to focus, **Theater**, **Open chat** ([call_stage.rs](../rust-client/src/view/call_stage.rs)) | Tile hover actions, mute badges, stage control bar, fullscreen, popout, hide-non-video |
| **Go Live** | Screen button → sheet with **Screens / Applications** thumbnails, resolution (720p / 1080p / Source) and fps (15 / 30 / 60). Then Go Live. Own preview tile, viewer count and avatars, Stream settings / Stop. Viewers opt in with **Watch Stream** | **Share window** goes straight to the portal picker. App audio is a pick-list in the call drawer after sharing starts. Everyone auto-subscribes | Screen source, quality/fps, inline audio choice, opt-in watching, viewer list |
| **Incoming call** | A ringing card with a large avatar and pulse, **Join Call** (with or without video) / Decline. Ringing header in the DM. OS notification when unfocused | A one-line banner, "Incoming voice call · @raw:mxid", Decline / Accept ([view.rs:577-637](../rust-client/src/view.rs)). Foreground only | Display name/avatar, accept-with-video, ring card, desktop notification |
| **Voice & Video settings** | Persistent input/output device and volume, mic test, **Voice Activity vs Push-to-Talk**, input sensitivity (auto or slider with a live meter), PTT keybind and release delay, echo cancellation, noise suppression (Krisp/standard/off), AGC, attenuation, camera preview, hardware acceleration | Per-call pick-lists, lost after the call. PTT checkbox kept until quit | A whole settings page plus persistence. **Done:** U2; noise suppression Off / Standard / Strong (A2b) |
| **Keybinds** | Global PTT, toggle mute, toggle deafen. Wayland support via the GlobalShortcuts portal landed in November 2026 | Right Ctrl, focused window only | Configurable global bindings. **Done:** global push to talk (K1); on User Settings' Keybinds page every shortcut can be recorded, reset or cleared (a combination in use is refused, naming its shortcut), Ctrl+Shift+M and D toggle mute and deafen in the window, and **Toggle mute / Toggle deafen, in any app** (unset by default, as on Discord) go through the GlobalShortcuts portal or XInput2 with push to talk, pre-muting before a call (`keybinds.rs`, `hotkeys.rs`; `--room-ptt --global` x11 and wayland) |

### 2.2 Technical capability

| Capability | Discord | Untethered | What exists to build on |
|---|---|---|---|
| Screen-share quality | Free 720p30. Nitro 1080p60 up to 4K60. H.264/AV1 with hardware encoders | 960×540, 5 fps encoded, VP8 software | LiveKit presets up to `H1080_FPS30`, explicit `VideoEncoding`, `VideoEncoderBackend::{Hardware,Vaapi,Nvenc}`, VP9/AV1/H264, `DegradationPreference` |
| Camera quality | 720p30 typical, simulcast | 960×540 at ≤12 fps, no simulcast | Simulcast with custom layers, `set_video_quality` on remote publications |
| Adaptive bitrate | Simulcast plus per-viewer layer choice. Streams are opt-in | None. Full-quality auto-subscribe | `RoomOptions { dynacast, adaptive_stream }`, `RemoteTrackPublication::{set_video_quality, set_enabled, set_subscribed}`. Server-side congestion control |
| Full-monitor capture | Yes | No | Portal `SourceType::Monitor` and restore tokens (ashpd 0.11.1). libwebrtc `DesktopCapturer` (Screen/Window, Generic = portal on Linux) |
| Stream audio | Windows per-app. Linux Wayland: **whole system or nothing**; per-app is waiting on upstream portal work | **Per-app** sink-input capture (ahead of Discord on Linux). No whole-system option | `parec --monitor-stream`. A PipeWire graph helper process (same pattern as `untethered-cameras`) for "everything except the call" |
| Voice processing | AEC, Krisp NS, AGC, VAD sensitivity | AEC, NS, AGC and the sensitivity gate since A2 (libwebrtc's APM); Strong NS with RNNoise since A2b | `libwebrtc::native::apm::AudioProcessingModule` (AEC/AGC/HPF/NS, `process_reverse_stream`), `audio_mixer`, `audio_resampler`. RNNoise in pure Rust (`nnnoiseless`) as a stronger NS option |
| Global PTT | Windows/X11/Wayland portal | Focused window | ashpd 0.11.1 `desktop::global_shortcuts` (`bind_shortcuts`, `receive_activated`/`receive_deactivated`). X11 key grab fallback |
| Reconnection | Automatic with visible RTC states and rejoin | DM short outages only. Voice rooms none | DM `LeaseWatch` / `encrypted_tracks` logic, SDK `Reconnecting`/`Reconnected` events |
| Windows | Native | Cross-builds without calls | LiveKit Rust SDK supports Windows. libwebrtc `DesktopCapturer` (WGC/DXGI). WASAPI process loopback for app audio |
| Web | Browser client (no stream quality control) | No calls | livekit-client JS with insertable-streams E2EE, `getDisplayMedia`. gomuks's own web UI embeds Element Call |

### 2.3 What the engine and media stack already give us

**gomuks (v0.2611.1, today's engine)** covers everything the call layer needs
from Matrix: `get_rtc_transports`, `request_openid_token`, `set_state` (including
`delay_ms`), `update_delayed_event` (`cancel` / `restart` / `send`),
`send_to_device` (Olm-encrypted), `listen_to_device`, `get_room_state`,
`send_event`, and `sync_complete` / `events_decrypted` frames. No parity item
needs a new gomuks feature. Ring, decline, membership and key handling are
already ours (`rtc_membership.rs`, `rtc_keys.rs`, `incoming.rs`).

**LiveKit Rust SDK 0.12.0 / libwebrtc 0.4.2** already provides simulcast (custom
layers), SVC, the codecs and encoder backends above, degradation preference,
dynacast/adaptive-stream flags, per-publication quality and enable controls, GCM
frame encryption with key indices, stats, `AudioProcessingModule`, `AudioMixer`,
resampler and `DesktopCapturer`. **We still own** mic/speaker/camera device I/O
(pacat and GStreamer subprocesses today), video rendering, VAD, hotkeys, and any
"who is watching" signal.

**LiveKit server** provides active-speaker detection (used for **Speaking**),
simulcast layer forwarding, dynacast and TURN (verified with coturn).

### Engine boundary: gomuks today, matrix-rust-sdk next

> **Update 2026-11-26:** the typed `CallSignal` seam landed (`a54f6f8`), call
> signaling runs on matrix-sdk (`dc68935`), matrix-sdk is the default engine and
> gomuks has been removed from the client (`02367e4`). The paragraph below is the
> plan as written.

On 2026-11-25 the project decided to replace gomuks with matrix-rust-sdk, and a
spike is under way. The call layer talks to gomuks through `Wire`
(`desktop_call.rs`) and the `rtc_membership::Signal` trait using `serde_json::Value`
commands. To avoid deepening that coupling, step R1 introduces a typed
`CallSignal` trait covering the nine operations above. The gomuks adapter wraps
`Wire`. A later matrix-rust-sdk adapter must provide delayed events (MSC4140),
encrypted to-device send and receive, OpenID tokens and RTC transport discovery
(MSC4143). Check these in the spike before porting. Media, UI and every other
step below are independent of the engine.

---

## 3. (a) Gaps ranked by user impact against effort

Impact: **H** = users notice in their first session / blocks a core Discord
workflow. **M** = noticeable regularly. **L** = polish. Effort: **S** ≤ a few days,
**M** ≈ 1–2 weeks, **L** = multi-week project.

| Rank | Gap | Impact | Effort | Blocked by |
|---|---|---|---|---|
| 1 | Screen-share/camera quality: 5 fps share, 960×540, 12 fps capture, 10 fps render | H | S→M | — |
| 2 | No echo cancellation / noise suppression / AGC / input sensitivity | H | M | A1 mixer |
| 3 | Voice rooms drop on any SFU reconnect. No rejoin after lease expiry | H | M | — |
| 4 | Discord call layout: Voice Connected panel, Mute/Deafen in user panel, persisted Voice & Video settings | H | M | restyle merge |
| 5 | Go Live flow: no screen source, quality/fps, inline audio, opt-in watching | H | M | V1, restyle |
| 6 | Push-to-talk only in the focused window, fixed key | H (gamers) | M | — |
| 7 | Voice channel rows (avatar, ring, mute/LIVE icons). Right-click user menu. DM volume | M-H | S-M | restyle |
| 8 | No simulcast or adaptive quality. Hidden video still downloaded | M | S-M | V1 |
| 9 | Incoming call: raw MXID, no ring card, no notification when unfocused | M | S | restyle |
| 10 | Stage: tile hover actions, mute badges, fullscreen, stage control bar | M | M | restyle |
| 11 | Hardware encode / codec choice (CPU at 1080p) | M | M | V1 |
| 12 | One pacat process per remote track. 40 ms buffers. Pulse-only I/O | M | M | — (enables 2, P1) |
| 13 | Group DM calls (DMs must have exactly two members) | M | M | R1 |
| 14 | Whole-system stream audio (excluding the call) | M | M-L | U4 |
| 15 | Connection quality indicator and stats | L-M | S | U1 |
| 16 | Stream popout window | M | L | C5 |
| 17 | Windows calls | H | L | A1, K1 seams |
| 18 | Web calls | M-H | L | engine decision |
| — | Soundboard, activities, viewer counts (Krisp-grade NS: A2b's Strong) | L | — | later, by demand |

---

## 4. (b) Recommended delivery order

Each step ships on its own, keeps the existing acceptance tests green and adds
one new assertion. **Phase 1 touches no `view.rs`/`view/` files** and can start
now. Keep its `main.rs` edits to a few lines, because the uncommitted restyle also
modifies `main.rs`. **Phase 2** starts after the restyle is committed to `main`.

| Phase | Step | Ships | Rank |
|---|---|---|---|
| 1 | **V1** Video quality and full-screen sharing | Share at up to 1080p, 15/30 fps, monitor or window, cursor. Receivers render at ≥24 fps | 1, 5 (part) |
| 1 | **R1** Voice-room recovery and rejoin (+ `CallSignal` seam) | Voice channels ride out blips. Both call kinds rejoin after expiry | 3 |
| 1 | **A1** In-process mixer, one output stream | One playback stream per call. Per-user volume in DMs | 12, 7 (part) |
| 1 | **A2** Voice processing and input sensitivity | AEC/NS/AGC on by default. VAD gate | 2 |
| 1 | **V2** Simulcast, per-tile quality, pause hidden video | Camera simulcast. Thumbnails use the low layer | 8 |
| 1 | **K1** Global push-to-talk backend | Portal/X11 global key with a release delay | 6 |
| 2 | **U1** Voice Connected panel and user-panel Mute/Deafen · done | Discord sidebar layout | 4 |
| 2 | **U2** Voice & Video settings page (persisted) · done | Devices, volume, VAD/PTT, keybind, processing toggles, mic test, camera preview | 4, 6 |
| 2 | **U3** Participant rows and right-click user menu · done | Avatars, speaking ring, state icons, LIVE, User Volume | 7 |
| 2 | **U4** Go Live sheet and Watch Stream · done | Source/quality/fps/audio sheet, opt-in viewing, restore token | 5 |
| 2 | **U5** Incoming call card and desktop notification · done | Name/avatar, accept with video, ring when unfocused | 9 |
| 2 | **U6** Stage polish · done | Tile hover actions, badges, fullscreen, stage control bar | 10 |
| 3 | **C1** Hardware encoding and codec selection · partly done | VAAPI/NVENC, 1080p60 option | 11 |
| 3 | **C2** Whole-system stream audio · done | "Everything except this call" | 14 |
| 3 | **C3** Group DM calls · done | Ring several people | 13 |
| 3 | **C4** Connection info · done | Ping/packet loss in the panel | 15 |
| 3 | **C5** Popout stream window · done | Separate OS window per stream | 16 |
| 4 | **P1** Windows calls | | 17 |
| 4 | **P2** Web calls | | 18 |

V1 goes first: it is small, isolated and fixes the most visible problem. R1, A1/A2,
V2 and K1 are independent of one another and could run in parallel (A2 needs A1).

---

## 5. (c) Step details, with (e) verification

Verification builds on the harnesses that already exist:
`experiments/rtc-audio/run_element.sh` (modes `--voice-room`, `--room-ptt`,
`--window-share`, `--room-camera`, `--room-layout`, `--dm-video`, `--dm-window`,
`--native-dm`, plus the `scripts/test-media-interop.py` modes it forwards such as
`--desktop-dm`, `--incoming-dm`, `--element-video`, `--call-controls`,
`--call-devices`, `--call-reconnect`, `--call-turn`, `--multi-device-ring`), the
`scripts/qa_*.py` fixtures, LiveKit's Twirp `RoomService` (already queried in
`qa_desktop_dm.py`), and the isolated virtual KWin in `scripts/qa_kwin.py` driven by
KDE `selenium-webdriver-at-spi-inputsynth` from `.dev/portal-qa/prefix/bin/`.

**Cross-cutting harness additions** (do these alongside V1):

- **`UNTETHERED_QA_VIDEO_STATS=1`**, debug builds only, alongside the existing
  `UNTETHERED_QA_ICE_STATS`. Every few seconds, print per-track direction, source,
  `frameWidth`/`frameHeight`, `framesPerSecond`, the active simulcast RID, and bytes
  from `Room::get_stats()`. No addresses, keys or SDP. Most video assertions read it.
- **A render-rate probe.** In debug builds, count `video_redraw` frames actually
  presented per tile and report them the same way. Pixel checks prove content, not
  frame rate.
- **A QA control map for icon-only buttons** (needed by Phase 2). Today
  `qa_voice_room.py` finds controls by OCR of their text (`tesseract --psm 7`).
  Icon-only Discord controls have no text. Add a debug-only `UNTETHERED_QA_LAYOUT`
  dump of control id → bounds, or have the fixtures hover and OCR the tooltip.
  Decide before U1. Otherwise every call fixture breaks at once.
  **Decided and built with U1:** the dump. `qa_layout::tag` wraps a control in
  a container with an id (always, so the widget tree is the same either way);
  with `UNTETHERED_QA_LAYOUT=<file>`, a widget operation walks
  the tree every 300 ms, overlays and scrolled content included, and writes
  each tagged control's bounds, state, tooltip and inner text as JSON when it
  changes. `scripts/qa_layout.py` reads it and lists the names. It started
  debug-only; the KWin fixtures drive release builds (debug ones panic under
  KDE's input synthesizer), so like `UNTETHERED_QA_EVENTS` it now works in any
  build, and costs nothing without the variable.

### V1 — Video quality and full-screen sharing (Phase 1, S→M)

> **Shipped** in [koalexbear/yapwing#4](https://github.com/koalexbear/yapwing/pull/4)
> (merged as `a5bd692`, 2026-11-25). Shares go out at source size: 1600×928 at
> 29–30 fps in `--window-share`, decoded at 30 fps by both receivers.
> `--switch-camera` and the app-audio step of `--dm-window` still fail, because
> their fixtures look for the Devices panel where it was before the call dock moved
> it. Fix those fixtures before or with U1.

**Files:** `rust-client/src/desktop_call/room_video.rs` (capture, publish, display).
`VideoInput::control` labels live in the same file. No view changes.

**Approach**

1. **Explicit encodings.** Screen: `VideoEncoding { max_bitrate: 2_500_000,
   max_framerate: 30.0 }` at up to 1920×1080. Camera: 1280×720, 1.7 Mbps, 30 fps.
   Keep `DegradationPreference` at the SDK defaults (MaintainResolution for
   screen, MaintainFramerate for camera). Take quality and fps as parameters, which
   U4 will set. Default to 1080p/30 for screens and 720p/30 for cameras.
2. **Capture at source size.** Read the portal stream's `size()` (ashpd) and fit it
   into the chosen cap with even dimensions. Pass that to the GStreamer caps and to
   `NativeVideoSource::new`. Replace the `W`/`H`/`FRAME` constants with per-capture
   fields. Raise `videorate max-rate` to the requested fps. Keep `add-borders=true`
   so a window resize letterboxes instead of breaking the frame size. Cameras
   request 1280×720 and let `videoscale` adapt.
3. **Monitor sources and cursor.** Use `SourceType::Window | SourceType::Monitor`
   (the KDE picker shows both) and accept either in the response check. Use
   `CursorMode::Embedded` when the portal offers it. Relabel "Share window" as
   "Share screen".
4. **Faster receive path.** Lower the display tick to the publisher's frame rate
   (≤33 ms). Scale to the largest tile actually shown (≤1920×1080 for focus and
   theater, ~320×180 for thumbnails) instead of a fixed 960×540. If profiling shows
   per-frame `image::Handle` allocation is the bottleneck, move it to a follow-up
   **V1b**: an `iced::widget::shader` program that keeps one Y/U/V texture set per
   feed and converts on the GPU. Only the wgpu renderer can do this; tiny-skia
   keeps the CPU path.

**Verify**

- `run_element.sh --window-share`: enlarge the `qa_window_pattern.py` window to
  1600×900, add a moving bar and a 12-px text block. Assert that the sender's
  outbound screen track reports ≥1280 px wide and ≥24 fps, that both receivers'
  inbound fps is ≥24, that the render-rate probe shows ≥24 presented frames/s on the
  focused tile, and that Tesseract reads the 12-px text from a receiver screenshot.
  Keep the existing assertions (cancel creates no track, stop releases the portal
  and PipeWire nodes).
- **Monitor share:** in the same KWin fixture, choose the screen entry in the KDE
  picker with inputsynth. Receivers must see both the pattern window and the decoy
  window. Today only the selected window is visible.
- `run_element.sh --element-video --dm-window`: Element's received width is
  measured at 924 px today. Add a Playwright `getStats()` check that Element decodes
  the native share at ≥24 fps.
- Camera: `--room-camera` and `--switch-camera` stay green with 1280×720 outbound.

### R1 — Voice-room recovery and rejoin (Phase 1, M)

> **Shipped** on main as `b268b35` (2026-11-26): `desktop_call/recovery.rs`,
> with fixtures `--call-reconnect` and `--room-reconnect`.

**Files:** `desktop_call/channel.rs`, `desktop_call.rs` (move `LeaseWatch`,
`encrypted_tracks`, recovery state into a new `desktop_call/recovery.rs`),
`rtc_membership.rs`. Add a typed `CallSignal` trait next to `Signal`.

**Approach**

- On `Reconnecting`: stop playback jobs, keep the `Room`, the key provider, the
  membership and the mic publication (the DM path already does this). Show
  "Reconnecting…". On `Reconnected`, rerun `Subscriptions::sync` and
  `GroupKeys::reconcile`. If track SIDs changed, rebind them. Re-send the current
  outbound key to the roster, because peers may have rotated while we were away.
- **Rejoin after expiry**, for both call kinds. If the delayed leave fired (lease
  lost for more than 16 s) but the user never pressed Leave, publish a *new*
  membership with a fresh `created_ts` and a fresh sender key, then reconnect to the
  SFU with a new JWT. Never revive the expired membership; the DM code's
  "never replace an expired membership" rule still holds. Give up after a bounded
  window (Discord keeps retrying while showing "RTC Connecting"). Proposal: retry
  with backoff for 5 minutes. A DM rejoins only if the peer's original session is
  still active.
- **`CallSignal`:** typed methods for identity, room state, set state (with an
  optional delay), delayed-event update, encrypted to-device send, the to-device
  stream, OpenID token, RTC transports and send event. Port `Wire` to implement it.
  Keep it in its own commit so the matrix-rust-sdk spike can implement the same
  trait.

**Verify**

- New `run_element.sh --room-reconnect`. It combines `qa_voice_room.py` (three
  clients) with the network-namespace/veth/`ss`/`nft` setup from `--call-reconnect`.
  (a) Take Bruno's link down for 6.5 s. Alice and Clara must keep hearing each other
  in every 100 ms window. After link-up, all six paths carry fresh tones on Bruno's
  *original* membership, and his microphone track ID may change. (b) Block only the
  SFU ports with `nft` so Matrix stays up. Same outcome. (c) A 25 s outage. Bruno
  must rejoin with a new membership event, everyone's key index advances, all six
  paths recover, and the room shows no duplicate Bruno.
- `--call-reconnect` and `--native-dm` (both DM directions) stay green. Add a 25 s
  variant to `--call-reconnect`: rejoin without a new ring event in the DM timeline.

### A1 — In-process audio mixer and one output stream (Phase 1, M)

> **Shipped** on main as `3727ed3` (2026-11-26): one mixed playback stream per
> client, and the DM Mixer's volume is checked at the desktop speaker.

**Files:** new `desktop_call/audio.rs`, plus `desktop_call.rs` (`play`,
`playback_pcm`, `controlled_capture`), `channel.rs` (`Subscriptions`),
`share_audio.rs` (unchanged API).

**Approach:** Each remote `NativeAudioStream` writes 10 ms frames into a per-source
ring buffer. One mixer task applies per-user gain, deafen and share-silent, then
sums with a clipping limiter (reuse `playback_pcm`'s clamp). It writes to a
**single** pacat playback child per call: on a speaker change, restart that one
child. The DM path passes the peer's user ID, so the mixer volume works in DMs. The
mixed frame is the far-end reference for A2. Hide the device I/O behind a small
`AudioIo` trait (open input, open output, list devices) with the pacat backend as
the Linux implementation. P1 then adds WASAPI without touching the mixer.

Keep subprocesses on Linux. In-process PipeWire clashes with libwebrtc's embedded
PipeWire symbols (see the comment in `cameras.rs`). In-process `libpulse` could
come later if latency measurements justify it.

**Verify:** `--voice-room` (all mixer assertions at 25 %, 150 %, 0 % and Reset),
`--call-devices`, `--call-controls` and `--dm-window` (share-audio unchecked and
deafen) must pass unchanged. New assertions: `pactl list sink-inputs` shows exactly
**one** Untethered playback stream per client in a three-person room, and in a DM
during an Element tab share. A DM run sets Element's volume to 25 % and checks the
960 Hz level drop at the desktop speaker, as the voice-room mixer test does.

### A2 — Voice processing and input sensitivity (Phase 1, M)

> **Done** on branch `claude/a2-voice-a94df8` (2026-11-27), not merged yet.
> `desktop_call/voice.rs`: one libwebrtc `AudioProcessingModule` per call
> session (AEC3, NS, AGC2, HPF), fed the mixer's played frames as the
> reference; every 10 ms mic frame is processed, metered and gated before
> `capture_frame`. A module's settings are fixed when built, so a switch
> builds a new one. The gate: **Auto** follows a noise floor that falls
> within frames and rises 5 dB/s, opening 12 dB above it (no ceiling: any
> steady sound is learned in seconds); **manual** is a threshold, −100 dB
> sending everything. 200 ms hangover, a one-frame ramp at each edge,
> silence below it with the publication unmuted; push-to-talk replaces it
> while armed. The gate's verdict is the local Speaking state (voice rooms)
> and, with the level, a `watch` for the meter. Settings live in
> `call_settings.rs`, saved per computer as `voice.json` in the profile
> (Discord's defaults: everything on, sensitivity automatic), and apply to
> the call at once. The controls (`view/voice_settings.rs`: Input
> sensitivity with the meter under the threshold slider, and the three
> Voice processing switches) sit in the dock's Devices panel until U2.
> Found on the way: the timer-paced mixer could leave up to 680 ms queued
> in the pipe to `pacat`, which kept AEC3 from converging for 20 s or more;
> that pipe is now one page (≈43 ms), so `pacat` paces the mixer. With all
> three modules on, AGC2 lifts steady noise back up for the first ≈10 s of
> a module, which is why the automatic gate has no ceiling.
> `--voice-processing` (release builds) measures, switching Alice's
> settings in her Devices panel: echo 26–29 dB down with Alice's talker at
> a median within 3 dB (ducked up to 10 dB under Bruno's syllables); noise
> 13–14 dB down with syllables within 1 dB; quiet noise below a −40 dB
> threshold decoded as silence at both peers, no ring, microphone unmuted
> at the SFU; the gate adds 10 ms to a loud onset; steady noise learned and
> silenced under the defaults while syllables over it pass. All call
> fixtures now start from unprocessed settings (`qa_events.RAW_VOICE`):
> steady tones are what the processing removes (NS holds one 13 dB down; a
> loud steady far-end tone makes AEC3 suppress the near end even without an
> echo path, and keep suppressing it for 20 s or more after it stops).

**Files:** `desktop_call/audio.rs` (APM and VAD), `desktop_call.rs`
(`controlled_capture`, `AudioMode` gains `processing: {aec, ns, agc}` and
`input_gate: Auto | Threshold(dBFS)`).

**Approach:** Create one `AudioProcessingModule::new(aec, agc, hpf=true, ns)` per
call. Feed each mixed output frame to `process_reverse_stream`. Run each 10 ms mic
frame through `process_stream` before `capture_frame`. Defaults match Discord: AEC
on, NS on, AGC on. Until U2 there is no UI, so add a debug env override to switch
processing off for A/B tests.

The VAD gate computes per-frame RMS dBFS after processing. **Auto** uses an
adaptive noise floor plus margin. **Manual** uses a fixed threshold. A 200 ms
hangover avoids clipping word ends. Below the gate, send silence (DTX is already on
by default) without muting the publication, so the remote **Speaking** and mute
icons stay truthful. Publish a local input level (`watch` channel) for U2's meter
and drive the local **Speaking** state from it instead of the SFU's round trip.

Optional **A2b**: an RNNoise-based "Strong" noise suppression via the pure-Rust
`nnnoiseless`, at 48 kHz on 480-sample frames, which match our frame size.

> **Done** on branch `claude/rnnoise` (2026-11-29), not merged yet. Noise
> suppression is **Off / Standard / Strong** (`call_settings::Noise`): the
> page shows three choices with a line each, saved as A2's
> `noise_suppression` switch plus `noise_suppressor` ("standard" or
> "strong"), so A2's and U2's files load as Standard or Off and older builds
> still read the switch. The voice panel's toggle (C4) flips the switch, so
> it comes back to the last choice. Strong splits the chain
> (`desktop_call/voice.rs`): libwebrtc's echo canceller and high-pass
> filter, then RNNoise, then a second module with libwebrtc's suppressor and
> gain control, then the gate. Echo cancellation comes first because
> RNNoise's gains, changing every frame, would keep changing the echo path
> AEC3 models (RNNoise alone keeps an echo: it sounds like a voice), and
> RNNoise is trained on raw noisy speech, so it comes before any other
> suppressor. libwebrtc's suppressor after it, as Mumble's "both", takes
> the steady residue RNNoise leaves: with RNNoise alone the fixture's pauses
> were only 3-5 dB below Standard. Gain control then levels the voice that
> is sent rather than noise about to be removed. RNNoise's output is one
> frame (10 ms) late and its first frame is silenced. Strong leaves steady
> noise near digital silence (−95 dBFS within seconds), so the automatic
> gate now never opens below −60 dBFS: an inaudible flicker lit the ring.
> Cost: RNNoise takes 30 µs a frame (0.30 % of a core on a Ryzen 9 9950X3D),
> the Strong chain 81 µs against Standard's 42; unoptimized RNNoise takes 26
> times that, so debug builds optimize `nnnoiseless` and its FFT crates.
> During the fixture's call that is below what can be told apart: Alice's
> tokio workers, where capture runs, used 2.5, 4.1, 3.5 and 3.1 % of a core
> with Off, Standard, Strong and Off again (the whole debug client 37–47 %,
> its settings page open). `--voice-processing` now measures those four
> under pink noise with voiced syllables: Standard 11–12 dB down, Strong
> 24–30 dB (13–18 dB below Standard, three runs) with the syllables within
> 0.6 dB, Off back within 0.1 dB; under the defaults' automatic gate Strong
> still gates the steady noise and passes the syllables, lighting every
> ring. `--call-quality` chooses Strong on the page and turns it off and
> back on from the panel. `--voice-room` and `--call-controls` pass. The
> licence (BSD-3-Clause) is installed by the PKGBUILD.

**Verify:** add a `qa_voice_processing.py` mode to the private PulseAudio fixture
behind `--voice-room`:

- **Echo:** load `module-loopback` from Alice's speaker monitor into her virtual
  mic, with 60 ms latency and −6 dB, to simulate speakers next to a mic. Bruno talks
  at 670 Hz. With processing off (env override), Bruno must hear his own 670 Hz back
  above a set level, proving the fixture works. With AEC on, the returned 670 Hz at
  Bruno's speaker must drop by ≥25 dB for 12 consecutive windows after a 2 s
  convergence, while Alice's 410 Hz still reaches Bruno.
- **Noise:** mix pink noise into Alice's mic with a 410 Hz tone. The broadband noise
  floor measured at Bruno must drop by ≥10 dB with NS on, and the tone must stay
  within 3 dB.
- **Gate:** feed noise only, below the threshold. Bruno and Clara must decode
  silence, and the SFU must report Alice as not speaking. Raise the level and audio
  must pass within 100 ms. Alice's mic publication stays unmuted throughout.
- Element interop: `--desktop-dm` and `--incoming-dm` stay green. Element still
  measures 480 Hz. AGC must not drift a steady test tone by more than ±3 dB, or the
  fixtures need a speech-like signal instead of a pure tone.

### V2 — Simulcast, per-tile quality, pause hidden video (Phase 1, S-M)

> **Done** on branch `claude/v2-simulcast-9158cf` (2026-11-27), not merged yet.
> Cameras publish 320×180 / 640×360 / 1280×720, all at 30 fps, with dynacast.
> While the window's view is built, each call tile notes the feed it draws and
> the layer it needs (`Previews::draws`): the focused tile the top layer, a grid
> of up to six the middle one, thumbnails, larger grids and the dock preview the
> low one. Feeds it doesn't draw are hidden: the stage collapsed with the preview
> off, tiles scrolled out of the strip or grid (`sensor` and `on_scroll`), the
> media viewer open, the window closed to the tray. The call loops pause hidden
> remote tracks with `set_enabled(false)` and pick layers by **dimension**
> (`update_video_dimensions`), not `set_video_quality`: every ask replaces the
> track's subscriber settings at the SFU, `set_video_quality` sends
> `disabled: false` (unpausing) and `set_enabled` sends the publication's full
> size (the top layer); only a dimension ask carries both. The SDK sends each ask
> from its own task, so they can arrive out of order; one complete ask 300 ms
> after the last change has the last word (`room_video::Viewer`).
> `--room-camera` checks it with the debug build's stats: grid tiles receive
> 640×360 and the sender stops its unwatched top layer (dynacast, after about
> 8 s); a focused tile receives 1280×720 and the layer resumes while the other
> peer keeps 640×360; the dock preview receives 320×180; hiding it stops inbound
> bytes within 2 s; the reopened stage shows a pattern changed meanwhile in a
> screenshot started 0.10 s after the click began. Release builds check the SFU's
> three layers and the reopened stage. `--room-layout` (fixed: it never opened
> Alice's stage once calls started docked) asserts three GCM layers per camera
> and passes its grid and focus checks; `--element-video` passes, so Element
> decodes the encrypted simulcast camera. Untethered rendering Element's own
> simulcast camera isn't covered: the fixture's browser camera is 320×180, too
> small for livekit-client to add layers. `--voice-room` and `--window-share`
> (debug and release) still pass; shares hold 1596×928 at 30 fps.

**Files:** `room_video.rs` (publish options), `channel.rs` and `desktop_call.rs`
(`publish_mic` sets `RoomOptions { dynacast: true, .. }`, subscription quality),
`Previews` (feeds report their display size class).

**Approach:** Camera publishes simulcast with layers 320×180 / 640×360 / 1280×720.
Screen shares stay single-layer at first (MaintainResolution). Optionally add a
720p15 low layer later for thumbnails. `Previews` records which feeds are focused,
in the grid or in thumbnails. The call loops call `set_video_quality(Low | Medium |
High)` to match. When the stage is closed and the dock preview hidden, call
`set_enabled(false)` on all remote video, and re-enable on open. Turn on dynacast so
publishers stop encoding layers nobody watches. Leave `adaptive_stream` off and
drive quality explicitly; its automatic behavior relies on browser element sizes.

**Verify:** `--room-layout` (three clients) plus the new stats hook. Twirp
`ListParticipants` must show each camera track with three layers and GCM
encryption. Alice's inbound width for an unfocused thumbnail must be ≤640, and
≥1280 once focused, while both patterns still change in one screenshot per
observation, as today. Collapsing the stage must stop inbound video bytes within
2 s and restore pixels within 1 s of reopening. `--element-video` both directions:
Element must decode Untethered's simulcast camera with E2EE, and Untethered must
still render Element's simulcast camera.

### K1 — Global push-to-talk backend (Phase 1, M)

> **Shipped** on main as `40e3b8e` (2026-11-26): push-to-talk holds while another
> app has focus (`--room-ptt --global`); the Linux app ID is now
> `io.github.koalexbear.Untethered`.

**Files:** new `rust-client/src/hotkeys.rs` (portal plus X11 backends), a
subscription line in `main.rs`, and `desktop_call.rs` (`AudioMode::hold` gains a
release delay). Keep the current in-window handling as a fallback.

**Approach:** On Wayland, use ashpd `GlobalShortcuts`: `create_session`, then
`bind_shortcuts` for `push-to-talk`, `toggle-mute` and `toggle-deafen`, with
preferred triggers. The compositor shows its own binding dialog. `Activated` and
`Deactivated` become `TalkKey(true/false)`. On X11, grab a configurable key with
x11rb. Add a release delay, adjustable in U2 as Discord's is. Keep today's rule that manual mute or deafen overrides the key, and that a
focus change never reopens capture.

**Verify:**

- X11: a `--room-ptt` variant, `--global`, moves focus to the `xmessage` window
  *before* the hold and keeps it there. Both peers must decode Alice's tone only
  while the key is held. Today's focus-change assertions invert for global mode.
- Wayland: a `qa_kwin.py` variant without `--no-global-shortcuts` that starts
  `kglobalaccel` and `xdg-desktop-portal-kde` in the private session. Accept the
  binding dialog with inputsynth, focus a PySide decoy window, then send key
  press and release with inputsynth. Measure the peers with the 100 ms windows and
  ≤800 ms edge timing from `--room-ptt`. Also check that the bound key no longer
  types into the decoy window, and document that in the README.

### U1 — Voice Connected panel and user-panel Mute/Deafen (Phase 2, M)

> **Shipped** on branch `claude/u1-voice-panel-678cab` (2026-11-28):
> `view/voice_panel.rs` replaces `call_bar`, `call_dock` and
> `view/call_controls.rs`. The panel has the status with a `Signal` glyph, the
> room / space link to the stage, a gear for Voice Settings, `PhoneOff`
> Disconnect, and Camera and Screen (grey, lighter while starting, green while
> live); status lines (push-to-talk, camera and share errors, device failures,
> app audio, **Play shared audio** while someone shares) sit under it. Theater
> keeps the panel and the user panel in its corner. Mute and Deafen live in the
> user panel with chevron menus of inputs and outputs (`FLOAT`, ticked choice,
> Refresh devices, Voice Settings); mute, deafen and the chosen devices are
> app state (`desktop_call::LocalAudio`), so they work before joining, start
> the call that way and carry to the next call. Joining muted publishes the
> microphone muted (`AddTrackRequest.muted`), so the SFU never sees it open.
> **Changed from the plan:** Devices, Mixer and the push-to-talk checkbox
> could not wait for U2/U3, so a **Voice Settings** popup (from the panel's gear
> or either device menu, beside the sidebar so the roster stays in sight)
> keeps push-to-talk, A2's sensitivity and processing, the camera list, shared
> audio and per-user volume reachable; U2's page takes it over. The fixtures
> click through the QA control map (§5).
>
> Verified 2026-11-28 with debug builds: `--call-controls` (Mute and Deafen
> at both ends, from Sidechat too; DM User volume at 25 %), `--call-devices`
> (every switch through the chevron menus, the removed spare mic not falling
> back), `--room-ptt` and `--room-ptt --global` (push-to-talk armed beside
> Join voice, disarmed in Voice Settings), `--voice-processing` (every switch
> in Voice Settings; echo 27.1 dB down, noise 13.4 dB) and `--voice-room`,
> which now has Clara mute before joining: the SFU reported her microphone
> muted in all 58 samples from its first appearance, nobody heard her and her
> client opened no capture stream until she unmuted. It also opens the stage
> from the panel's room link and mutes and unmutes Alice from Theater's
> corner. Follow-up the same day (`fix-u1-fixtures`): Voice Settings lists
> cameras and the apps playing as tagged items instead of pick lists, the map
> works in release builds, and `--switch-camera` and `--element-video
> --dm-window` (camera switching, app audio, Stop app audio) pass on a release
> client through it, as do `--window-share`, `--room-camera` and
> `--room-layout`. `--window-share` also needed back the media-proof room it
> browses mid-share, which cc7c62c stopped seeding; it's now created once
> the sharer is in the call.

**Files:** `view.rs` (`call_bar`, `call_dock`, the restyle's `user_panel`),
`view/icons.rs` (new glyphs: `Mic`, `MicOff`, `Headphones`, `HeadphonesOff`,
`ScreenShare`, `PhoneOff`, `Signal`). Replace `view/call_controls.rs` with the
icon set. Also `main.rs` (mute/deafen allowed before joining).

**Approach:**

- **Voice Connected panel** above the user panel on `TRAY`: `GREEN` "Voice
  Connected" with a `Signal` glyph (C4 adds the ping), "♪ Room / Space" as a
  `LINK` that opens the stage, and a `PhoneOff` disconnect icon on the right. Below
  it, two equal buttons: **Camera** (`Video`) and **Screen** (`ScreenShare`), green
  while live. Theater gets the same compact panel.
- **User panel:** add **Mute** (`Mic`/`MicOff` in `RED` when muted) and **Deafen**
  (`Headphones`/`HeadphonesOff`) before the existing `Gear`. Each has a hover
  chevron menu with Input or Output device lists, drawn on the restyle's `FLOAT`
  surface. Pre-join mute and deafen set the initial `AudioMode`.
- Remove Devices, Mixer, the PTT checkbox and the drawer from the call block. They
  move to U2 and U3. Keep status lines such as "Reconnecting…" and camera errors as
  one muted line under the header.

**Verify:** `--call-controls` (mute and deafen at both ends, including from another
room), `--call-devices` (selection through the chevron menus) and `--room-ptt`,
retargeted to the new controls through the QA control map. Before/after
screenshots go to `experiments/rtc-audio/evidence/` through `RTC_QA_SCREENSHOTS`.
Pre-join mute: join `--voice-room` muted. Peers must hear silence and the SFU must
report the mic muted from the first sample.

### U2 — Voice & Video settings page, persisted (Phase 2, M)

> **Done** on branch `claude/u2-voice-settings-44a6d7` (2026-11-28), not
> merged yet. User Settings became an area with a sidebar of pages
> (`view/user_settings.rs`: My Account, Voice & Video; S1 adds the rest),
> opened from the user panel's gear; the device menus' **Voice Settings**
> opens the Voice & Video page. It has input and output device dropdowns,
> input and output volume (0–200 %: the microphone scaled before processing,
> the whole mix after each participant's volume), a **mic test** (Discord's
> "Let's Check": the microphone through the call's processing and gate into
> an A1 mixer to the chosen speaker, with the A2 meter; a subscription, so
> leaving the page stops it), **Input mode** (Voice Activity / Push to Talk,
> now for DM calls too), A2's sensitivity, the push-to-talk key with a
> binding dialog (an ordinary key with its modifiers, or a modifier alone on
> release; the in-window listener and the X11 backend both use it, the
> portal gets it as the preferred trigger) and its release delay
> (0–2000 ms, replacing K1's fixed 100 ms), the processing switches, and a
> camera list with **Test Video**: a preview through the same portal and
> GStreamer reader as a call's camera, without LiveKit. `call_settings.rs`
> saves all of it in `voice.json` (one flat object, so A2's files still
> load); the camera by its PipeWire node name, which survives restarts
> (the camera helper now prints it). Mute and deafen stay per session, as
> on Discord. U1's popup keeps only shared audio (until U4) and each
> participant's volume (until U3), with a link to the page. Noise
> suppression stays on/off: A2b didn't ship.
>
> Verified 2026-11-28: `--call-devices` picks Cobalt and Grove on the page
> before calling and the call starts on them (Element measured 730 Hz, Grove
> played 960 Hz), then switches through the menus as before; afterwards it
> sets both devices, input 150 %, output 60 %, a −42 dB threshold, echo
> cancellation, Push to Talk on F9 through the binding dialog and a 300 ms
> release delay, closes the window with `WM_DELETE_WINDOW` (exit 0), starts
> the client on the same profile and finds every choice on the page.
> `--voice-processing` clicks every switch on the page (echo 28.6 dB down,
> noise 12.8 dB) and sweeps the threshold slider through the control map
> across Alice's −16 dBFS tone: at −70, −40 and −24 dB Bruno and Clara hear
> her and her meter reports voice, at −10 and 0 dB neither. `--room-camera`
> (release, KWin) ends with Test Video showing the virtual camera's two
> patterns through one reader while Twirp `ListParticipants` stays empty in
> every sample. `--call-controls`, `--room-ptt` (disarmed through the page),
> `--room-ptt --global`, `--voice-room` and `--switch-camera` (cameras listed
> and switched on the page) pass.

**Files:** a new `view/voice_settings.rs` opened from the user panel `Gear` (beside
the existing Account view), a new `rust-client/src/call_settings.rs` saved as JSON
in the profile directory (`$XDG_DATA_HOME/untethered-iced`, from
`backend/native.rs`), plus `call_devices.rs` and `main.rs`.

**Content:** Input and output device; input and output volume; **Mic test** (a
local loopback through A1's mixer with a level meter); **Input mode**: Voice
Activity / Push to Talk; sensitivity (Auto toggle, or a slider over the live A2
meter); PTT keybind (K1 binding dialog) and release delay; echo cancellation,
noise suppression (Off / Standard / Strong if A2b ships) and AGC toggles; a camera
picker with a live preview (an existing portal camera reader without publishing).
Settings apply to the next call and to the current one.

**Verify:** `--call-devices` chooses devices on the settings page before joining,
then checks routes and tones as today. Quit and relaunch on the same disposable
profile, as `qa_linux_upgrade.py` does across an upgrade, to confirm the choices
persist. A sensitivity
sweep reuses A2's gate fixture with the slider driven through the control map. The
camera preview must show the virtual camera pattern without any SFU publication
(Twirp `ListParticipants` stays empty).

### U3 — Participant rows and right-click user menu (Phase 2, S-M)

> **Done** on branch `claude/u3-call-roster-12d945` (2026-11-28), on main
> 0a09e1c, not merged yet. A voice room's call publishes a per-participant
> snapshot, `desktop_call/roster.rs`'s `Roster` (speaking, microphone
> muted, camera on, the screen share's track, deafened), in place of the
> speaker set: mute, camera and screen from the SFU's view of each
> member's publications (a user's devices merged: muted only if no device
> sends an unmuted microphone), so only while we're in the call. Your own
> row uses the window's state, which knows first. **Deafen** isn't in
> MatrixRTC, Element or LiveKit, and participant attributes need the
> `canUpdateOwnMetadata` grant, which lk-jwt-service leaves off by default
> (`LIVEKIT_CAN_UPDATE_OWN_METADATA`). So Untethered peers tell one another
> in a reliable LiveKit data packet on the topic **`io.untethered.call.state`**,
> payload `{"deafened": bool}`: sent when it changes (and with the next two
> 4 s heartbeats), to each newcomer and with every heartbeat while deafened,
> and again after a reconnect; accepted only from admitted members'
> devices, at most 256 bytes. LiveKit encrypts data packets with the call's
> keys, but under the index its key provider was given last, which can be a
> peer's: the sender sets its own current key again first
> (`GroupKeys::seal_with_ours`), or a member who joined after that index
> can't read it. Element users show no deafen icon. `view/voice_roster.rs` draws the rows under each voice
> channel: a 24 px avatar with a 2 px green ring a pixel off it while they
> speak, the name, then right-aligned red `MicOff`, red `HeadphonesOff`,
> `Video` and a red **LIVE** pill that opens the stage focused on their
> share (`Previews::focus_soon`, which also waits for a share's first
> frame). Outside the call, rows have names and avatars only.
>
> The menu is M4's: in a running call, every user menu of another
> participant (their row, their stage tiles, their name or picture on a
> message, the member list) gains a group with **User Volume** (a slider,
> 0–200 %, the existing `PeerVolume`; it doesn't close the menu; Left and
> Right move it in 5 % steps, ctrl-click gives back 100 %),
> **Mute** (a tick box: volume to 0, unticking gives back the volume it
> had, `ActiveCall::unmute_to`) and **Disable Video** (a tick box:
> `AudioMode::cameras_off`, so the voice room stops subscribing to their
> camera and a DM call unsubscribes from it). `context_menu::Item` gained
> `check` and `slider`; the open menu tracks a held button so a dragged
> slider follows the pointer across other rows. Stage tiles take a menu
> wrapper (`call_stage::view(.., menu)`). U1's Voice Settings popup lost
> its User Volume section and says where it went; shared audio stays
> until U4. Tagged for the QA control map: `voice-user:<user ID>`,
> `voice-avatar:`, `voice-muted:`, `voice-deafened:`, `voice-video:`,
> `voice-live:`, `stage-tile:`, `stage-screen:`, `context-menu`, every
> entry as `menu-<label>`, and `menu-user-volume(-slider)`.
>
> Verified 2026-11-28: `--voice-room` (debug clients) sets Bruno and Clara
> through Alice's menus, opened from their rows: 25 %, 150 %, Mute (0 %)
> and unticking it (back to 25 %), the slider to 0 % and ctrl-click to
> 100 %, each measured exactly at all six paths; checks speaking by the
> pixels in the ring band around each avatar (found through the map) for
> every step, the overlap and the mute case on all three rosters; finds
> Clara's MicOff on all three rosters 0.18 s after her click, and on all
> three while she joins muted; and Bruno's HeadphonesOff and MicOff on all
> three while he's deafened. Its first deafen run found Clara's client
> couldn't read Bruno's packet (the key index above), fixed since.
> `--call-controls` sets Element's User Volume from its stage tile's menu
> (896 → 223, ctrl-click back). `--room-camera` and `--room-layout`
> (release clients under KWin) pass.

**Files:** `view.rs` (voice rows under channels), `view/call_stage.rs` (tiles share
the menu), `desktop_call.rs` and `channel.rs` (publish a per-participant snapshot:
mic muted, camera on, sharing, speaking), `main.rs` (messages).

**Approach:** Rows get an avatar with a 2 px `GREEN` ring while speaking, the name,
then right-aligned `MicOff` / `HeadphonesOff` in `RED`, `Video`, and a red
**LIVE** pill. Clicking **LIVE** opens the stage focused on that stream (U4 makes it
"Watch"). Right-click opens a `FLOAT` menu: **User Volume** slider (0–200 %, the
existing `PeerVolume`), **Mute** (local, which sets volume to 0 and restores the
previous value), **Disable Video** (unsubscribe that user's camera), and **Copy
user ID**. Iced 0.14 has no context-menu widget: use `mouse_area(..).on_right_press`
and an overlay anchored at the cursor, reusing the restyle's hover-toolbar
positioning.

**Limits:** remote mute is known from the LiveKit publication's mute flag, only
while we are in the call. MatrixRTC and Element do not signal deafen, so the deafen
icon appears only for Untethered peers if we add a participant attribute (see
Risks). Outside the call, rows show names and avatars only.

**Verify:** `qa_room_volume.py` / `--voice-room` drives the context-menu slider
instead of the Mixer, with the same 25 % / 150 % / 0 % / Reset level assertions.
The speaking-label sequence in `--voice-room` changes from OCR'd "Speaking" text to
sampling ring pixels around each avatar (green present or absent), keeping the
overlapping-speaker and mute cases. When Clara mutes, all three sidebars show her
`MicOff` icon within 1 s.

### U4 — Go Live sheet and Watch Stream (Phase 2, M)

> **Done** on branch `claude/u4-go-live-5fc653` (2026-11-28), not merged
> yet. The panel's **Screen** button opens the Go Live sheet
> (`view/go_live.rs`; its state and actions are `desktop_call/go_live.rs`),
> floating beside the sidebar's foot like Voice Settings, on the device
> menus' surface: **Source** (*Screen or window*, which hands off to the
> portal picker, and *Share last selection* once the portal gave a restore
> token: shares now ask for `PersistMode::ExplicitlyRevoked`, and KDE's
> picker ticks "Allow … without asking next time" by default),
> **Resolution** 720p / 1080p / Source (cap 2560×1440), **Frame rate**
> 15 / 30 / 60 (60 shows a note: software encoding, heavy CPU), and
> **Audio**: no audio or one of the apps playing (read when the sheet
> opens, Refresh apps), with *Entire system* shown disabled (C2, since done). Each
> resolution and rate pair has its own bitrate cap (`ShareSettings::quality`:
> 720p15 1 Mbps … 1080p30 2.5 Mbps, the default … Source60 6 Mbps).
> While sharing, your own tile has **Stream settings** and **Stop
> streaming**, and the panel a *Stream settings* link: the same sheet,
> with Apply. A new size or rate reads the **same portal session** again
> (`Capture::reopen`: a fresh PipeWire remote from the open session, so no
> prompt and KWin's node stays), and the share's sound keeps going (its
> lifetime follows the portal session, not the reader). App audio moved
> here from Voice Settings, which keeps only *Play shared audio*.
> **Changed from the plan:** LiveKit 0.12 keeps the `RtpSender` private, so
> a new bitrate cap can't be set on a published track: Stream settings
> publishes a new track with the new encoding *before* unpublishing the
> old one. Watching is a choice per person, not per track, so viewers keep
> watching across it. Receivers redraw a share at up to 60 fps (cameras 30).
>
> **Watch Stream:** a voice room subscribes to nobody's screen share or its
> sound until you watch it (`Watching` in `AudioMode`: a default per call
> plus choices per user; `channel.rs` and the DM loop gate `Screenshare`
> and `ScreenshareAudio` on it). The share's tile shows the sharer's
> picture, LIVE and **Watch Stream** (a thumbnail watches on click); a
> watched stream's tile has **Stop watching**. U3's LIVE pill watches too.
> DMs watch at once, as Discord does; the 1:1 DM loop now publishes the
> other person's state to the roster, so a DM share you stopped watching
> still has its tile. A choice lasts while that person shares: when the
> roster shows their share gone (`App::roster_changed`, on `voice_redraw`),
> it's forgotten, so their next share asks again (a DM's is watched again);
> an empty roster (reconnecting) changes nothing. Viewer counts stay
> deferred (Risks); quality is free, no tiers. Tagged for the QA control
> map: `go-live` and its controls (`go-live-pick-…`, `-res-…`, `-fps-…`,
> `-audio-…`, `-confirm`, `-stop`…), `stream-settings-panel`,
> `watch-stream:`, `stop-watching:`, `stream-settings`, `stream-stop`.
>
> Verified 2026-11-28 (debug clients, load 6–31): `--window-share` passes
> end to end, twice. Cancelling the picker from the sheet leaves nothing behind;
> after Go Live (1080p30) both peers' tiles offered Watch Stream and for
> 5 s neither showed Prism nor logged an inbound screen track; after
> Bruno's Watch Stream only he received it (1596×928 at 30.0 fps, the
> sender encoding 1596×928 at 30.0 fps) while Clara still logged nothing;
> Stream settings 1080p30 → 720p15 kept the portal session and KWin's
> node (only the reader node changed) and opened no picker, and Bruno's
> inbound went to 1236×720 at 15.0–17.0 fps on the new track; Clara's LIVE
> pill watched and showed the share while the sharer browsed another
> room (all six tones on the original microphones); Bruno's Stop watching
> took his tile back to Watch Stream; Stop streaming removed the session,
> the nodes and both tiles; and **Share last selection** reshared Prism
> with no picker, which Clara watched again (her choice had gone with the
> earlier share). `--element-video --dm-window` passes with the app's
> sound chosen in Stream settings (Element hears Prism's 730 → 830 Hz with
> the voice, never Decoy's 1030 Hz; No audio stops only the sound track)
> and Element decoding our share; `--dm-window`, `--dm-video`,
> `--voice-room` and `--room-layout` pass unchanged.
> Screenshots: [Go Live](../../experiments/rtc-audio/evidence/u4-go-live-sheet.png),
> [Stream settings](../../experiments/rtc-audio/evidence/u4-stream-settings.png),
> [Watch Stream](../../experiments/rtc-audio/evidence/u4-watch-stream.png),
> [watching](../../experiments/rtc-audio/evidence/u4-watching.png).

**Files:** a new `view/go_live.rs`, plus `room_video.rs` (quality/fps parameters
from V1, `PersistMode::ExplicitlyRevoked` restore token), `share_audio.rs`, and
`call_stage.rs` (own preview, viewers, watch state).

**Approach:**

- **Screen** opens a sheet: source (*Screen or window*, which hands off to the
  portal picker, plus a *Share last selection* button when a restore token exists),
  **Resolution** 720p / 1080p / Source (cap 1440p) and **Frame rate** 15 / 30 / 60
  (60 requires C1 or warns about CPU), and **Audio**: None / an application stream
  (today's `AppStream` list, refreshed when the sheet opens) / Entire system (C2).
  Then **Go Live**.
- Live state: own preview tile with **Stop streaming** and **Stream settings**,
  which reopens the sheet and applies changes without a new portal prompt when
  possible.
- **Watch Stream:** remote screen shares are *not* subscribed by default. Tiles show
  the sharer's avatar with a **Watch Stream** button and the LIVE pill. Clicking it
  calls `set_subscribed(true)`. **Stop watching** reverses it. Screen-share audio
  follows the same choice. DMs auto-watch, matching Discord.
- **Viewer count is deferred.** Neither MatrixRTC nor LiveKit tells a publisher who
  subscribes. See Risks for the options.

**Verify:** extend `--window-share`: (1) Before anyone clicks Watch, Bruno's and
Clara's stats show no inbound screen track, and no pixels from the pattern appear.
(2) Bruno clicks Watch Stream. Only Bruno receives frames at the chosen
resolution and fps; Clara still receives nothing. (3) Stream settings switches
1080p30 → 720p15 without a new portal session: the same PipeWire node stays alive
and Bruno's inbound size and fps change. (4) Re-sharing with the restore token opens
no picker in KWin. The app-audio path from `--element-video --dm-window` is
re-driven through the sheet with the same tone assertions (730→830 Hz present,
1030 Hz absent).

### U5 — Incoming call card and desktop notification (Phase 2, S)

> **Done** on branch `claude/u5-incoming-call-bece3a` (2026-11-28), on main
> 1c45a60, not merged yet. `view/incoming.rs` replaces `incoming_banner`
> with a card in its own top layer of `view`'s stack, so it shows over
> whatever is open (chat, the stage, mentions, User Settings) and no longer
> shifts the timeline: the caller's avatar (their member picture, else the
> DM's) in a pulse ring (a small widget that asks for its own frames, about
> 30 a second, only while it's on screen), the display name taken from the
> DM's state when the ring is checked (`Offer::name`; the tray uses it too),
> "Incoming voice/video call", and **Decline** (`RED`, `PhoneOff`),
> **Accept** (`GREEN`, `Phone`) and, for video invites, **Accept with video**
> (`Answer::AcceptVideo`: the call starts with the camera requested, as the
> panel's Camera button would). The chat header got a fixed strip slot:
> "Calling…" while the DM rings either way (incoming, or our call's
> "Ringing"), then "Call answered/declined on another device." with
> Dismiss. While the window is unfocused (or closed to the tray) one
> `org.freedesktop.Notifications` notification per ring offers Decline,
> Accept and Accept with video (`notifications/desktop.rs::call`, category
> `call.incoming`, no sound: Untethered rings itself); clicking it opens the
> window, and an Accept from it opens the window as the tray's Answer does.
> It isn't sent under Do Not Disturb, DND turning on takes it down, and it
> closes with the ring however that ends (answered or declined here or on
> another device, cancelled, expired). Controls are tagged `incoming-card`,
> `incoming-decline`, `incoming-accept`, `incoming-video`, `call-strip`,
> `call-strip-dismiss`; `qa_layout.WORDS` maps accept/decline/accept-video
> to them, so the fixtures' old labels keep working.
>
> Verified 2026-11-28 (debug client on X11 unless noted): `--incoming-dm`
> passes (32 s): Element, named *Marlow Quill*, rings twice; the card names
> it by the control map and by OCR of the card, never the MXID, and the
> header strip reads "Calling… Marlow Quill · incoming voice call";
> **Decline** sends the encrypted decline with 0 microphone streams created,
> **Accept** opens one. `--ring-notification` passes (27 s): with focus on
> another window each ring shows one Dunst notification (*Marlow Quill*,
> *Incoming voice call*); its **Decline** action (Dunst's context menu)
> sends the encrypted decline with 0 microphone streams and the
> notification closes; its **Accept** answers and reopens the window.
> `--ring-notification --dnd-ring` passes (32 s): DND during the first ring
> takes its notification down, and the second ring, under DND, sends no
> `Notify` while its card answers. `--multi-device-ring` passes (35 s): the
> second device declines from its card and the first shows "Call declined
> on another device." in the strip; the answer on the first leaves the
> second with "Call answered on another device." and no microphone.
> `--element-video --incoming-dm` (release client under KWin) passes
> (63 s, twice): **Accept with video** publishes the desktop camera with the
> answer and both clients render each other's patterns; a first run timed
> out when Element Call joined without publishing anything (its
> device-list race). `--call-controls` passes (47 s).
> [Screenshot](../../experiments/rtc-audio/evidence/u5-incoming-video-card.png).

**Files:** `view.rs` (`incoming_banner` becomes a centered card), `incoming.rs` (a
display name from room state, `accept_video`), `notifications.rs` (a call
notification with actions when the window is unfocused, respecting DND).

**Approach:** The card shows the avatar with a pulse ring, the display name,
"Incoming voice/video call", and buttons **Decline** (`RED`, `PhoneOff`),
**Accept** (`GREEN`, `Phone`) and, for video invites, **Accept with video**. While
ringing, the DM header shows a "Calling…" strip, as Discord does. When the window is
unfocused, send a desktop notification with Accept/Decline actions. It closes when
the call is answered elsewhere, matching today's in-app behavior.

**Verify:** `--incoming-dm` (decline opens no microphone stream; accept opens one)
and `--multi-device-ring` use the new buttons. OCR finds the caller's *display
name*, not the MXID. Notification actions: reuse the private
`org.freedesktop.Notifications` server from `qa_room_alerts.py` on the fixture's
session bus. Invoke
**Decline** from the notification and assert the encrypted decline reaches Element,
with zero microphone streams.

### U6 — Stage polish (Phase 2, M)

> **Done** on branch `claude/u6-stage-polish-d9765f` (2026-11-29), on the
> overnight branch (main 1a76af2 with U4, C3 and M9), not merged yet.
> **Badges:** a tile's name badge shows a red `MicOff` while that person's
> microphone is muted (yours from the window, theirs from U3's roster) and
> `HeadphonesOff` while an Untethered peer is deafened (with `MicOff`, as
> the roster shows); never on a screen share's tile. **Hover toolbar:**
> each big tile (grid tiles and the focused one; thumbnails still click to
> focus) has Iced's `hover` layer at its top-right: Stream settings and
> Stop streaming on your own share (moved there from U4's tile buttons),
> Stop watching on a watched share, the person's volume (it opens their
> right-click menu at the toolbar, whose first entry is U3's User Volume
> slider), Focus or Unfocus (tiles with a track; the auto-picked big tile
> of a DM has nothing to unfocus) and Full Screen. **Watch Stream** stays
> a visible button under an unwatched share's picture. The toolbar's
> buttons are in the widget tree, and so the QA map, whether or not the
> pointer is over the tile. **Control bar:** under the tiles at the bottom
> centre, Camera, Screen (Go Live while off), Mute, Deafen, Disconnect and
> Full Screen, all icons, in the Voice Connected panel's colours. Theater
> is now the stage and its bar alone: the 240-px dock no longer overlays
> its corner, and without the sidebar the Go Live sheet opens above the
> bar. **Header:** Open Chat (today's *Open chat*), Hide Members Without
> Video (only tiles with a camera or a share; it lasts across calls),
> Theater and Full Screen, all icons. **Full screen** (`stage.rs`) reads
> the window's size, position and maximised state, then sets the Iced
> window to `Fullscreen` and shows only the stage: the focused tile alone
> (or the grid) with the control bar floating over its foot, and the
> incoming-call card and menus over it as ever. Escape leaves it (a new
> step at the end of `main.rs`'s Escape chain, after the dialogs and
> M13's composer steps), as do the bar's and toolbar's Exit Full Screen;
> the window goes back to `Windowed` and its earlier size (and position
> where the desktop gives one: not on Wayland, where KWin restores it), or
> maximised. Full screen also ends with the stage it showed: the runtime's
> update (`App::step`) leaves it after any message that took the stage
> away (Open Chat, another room, the call ending), and closing the window
> forgets it. QA tags: `stage-muted:`, `stage-deafened:`, `tools-<kind>:`,
> `focus-<kind>:`, `fullscreen-<kind>:`, `volume-<kind>:` (kind `tile` or
> `screen`, then the user ID), `stage-chat`, `stage-hide-no-video`,
> `stage-theater`, `stage-fullscreen`, `stage-grid`, `stage-bar` and
> `bar-camera`, `bar-screen`, `bar-mute`, `bar-deafen`, `bar-disconnect`,
> `bar-fullscreen`; `qa_layout.WORDS` maps the old "theater", "exit",
> "chat" and "grid" words to them, and `resolve` falls back to the bar's
> controls when the sidebar's are gone.
>
> Verified 2026-11-29 (debug client, 1-minute load 4.7–9.8): `--room-layout`
> passes (39 s), driven through the control map: clicking Bruno's
> `stage-tile:` focuses him (820 px wide, Clara's thumbnail 156 px) and his
> toolbar's `focus-tile:` turns to Unfocus; Clara's thumbnail switches;
> `stage-grid` returns to the grid; Clara's hover-toolbar **Focus** focuses
> her again, and her leaving falls back to the grid; all three speakers
> heard both peers in 16/16 windows throughout. `--dm-window` passes (82 s):
> Theater widens the own share past the stage's, and **Full Screen** from
> the share tile's toolbar makes KWin report the window at 0,0 and the
> whole 3300×1000 output (the screencast fixtures' KWin is 3300 wide, for
> the pattern windows, not the plan's 2100), the share's tile covers 100 %
> of the screenshot and shows Prism 835 px tall, then its board, then the
> pattern again; Escape restores 1180×850 at 0,0. `--element-video
> --dm-window` passes the same full-screen check (88 s). `--voice-room`
> (73 s) checks the new Theater: no sidebar panel over the stage, the bar
> centred at the bottom, Mute and Unmute from the bar silencing and
> restoring Alice at both peers, and MicOff on Alice's and Bruno's badges
> while each is muted. `--window-share` (81 s; Stop watching, Stream
> settings and Stop streaming clicked in the toolbar, receiver CPU as
> before), `--room-camera` (64 s), `--dm-video` (58 s) and `--group-dm`
> (33 s) pass. [Stage](../../experiments/rtc-audio/evidence/own-share-stage.png),
> [Theater](../../experiments/rtc-audio/evidence/own-share-theater.png),
> [full screen](../../experiments/rtc-audio/evidence/u6-fullscreen.png).

**Files:** `view/call_stage.rs`, `view.rs` (stage header and theater), and `main.rs`
(`window::set_mode` for fullscreen).

**Approach:** Tile name badges gain `MicOff`. Hovering a tile shows the restyle's
hover toolbar: Focus/Unfocus, Fullscreen, a volume shortcut and Stop watching. Add
a **stage control bar** at the bottom center (Camera, Screen, Mute, Deafen,
Disconnect, all icons) so theater no longer overlays the 211-px dock. Header
buttons: **Chat** (today's *Open chat*), **Hide members without video**,
**Fullscreen**. Fullscreen sets the Iced window to `Fullscreen` and shows only the
stage; Esc exits.

**Verify:** `--room-layout` (focus by clicking a tile, then back to the grid) and
`--dm-window` (theater, own share selection), retargeted through the control map.
Fullscreen: the KWin window geometry equals the virtual output (2100×1000) and the
focused tile covers ≥90 % of the screenshot while the pattern changes. Esc
restores the earlier geometry.

### Phase 3 — capability

- **C1 Hardware encoding and codec · partly done** (`desktop_call/encoding.rs`,
  `room_video.rs`, `connection.rs`, `view/go_live.rs`, `view/voice_panel.rs`).
  The codec choice, the encoder plumbing with its software fallback and the
  stats line are done. NVENC supports 1080p60; VA-API still needs testing
  on hardware.
  webrtc-sys 0.3.55 compiles NVENC (CUDA headers at build time: `CUDA_HOME`
  or `/usr/local/cuda`) and VA-API (libva's pkg-config) into the client and
  loads libcuda, libnvidia-encode and libva at run time; both encode H.264
  only as far as Element can use it (NVENC's H.265 and AV1 are no use:
  Chromium's WebRTC doesn't decode H.265, and Element Call's livekit-client
  2.23 refuses AV1 under E2EE). `VideoEncoderBackend::list_available()`
  says which exist (here `Auto, Software, PreEncoded, Nvenc, Hardware`; the
  software set is VP8, H.264 by OpenH264, AV1, VP9), probed once when a call
  starts. Cameras, and shares on **Auto**, go out in H.264 where a hardware
  encoder takes the track and in VP8 otherwise (the safest with Element:
  what Element Call sends, and every browser decodes it). Go Live's new
  **Codec** row offers Auto, H.264, VP9 and VP8, with a line saying what
  will encode it (while live, what does, from the stats); 60 FPS warns
  about CPU only when software will encode it. A codec change in Stream
  settings republishes on the same portal session, as a size change does.
  The backend stays `Auto` (libwebrtc tries NVENC, then VA-API, then
  software for H.264): a named backend that fails to start is retried
  forever and sends nothing. `UNTETHERED_VIDEO_ENCODER=software` turns
  hardware off, `nvenc` or `vaapi` allows only that one (at any size).
  **HD shares on NVIDIA:** `rust-client/vendor/webrtc-sys` patches 0.3.55.
  The working FFmpeg decoder advertises constrained baseline, packetization
  mode 1 through level 5.1 in the offer. LiveKit 1.13.11 accepts `42e033`;
  the upstream offer negotiated `42e01f` (level 3.1, enough for 720p30).
  NVENC gets an explicit baseline profile instead of an uninitialized GUID.
  The driver picks the bitstream level for each layer; the wrapper checks
  its SPS against the negotiated profile and ceiling before sending. This
  keeps small camera layers usable without labeling them level 5.1. A
  two-client test on an RTX 5090 reported `NVIDIA H264 Encoder` at
  1920×1080/60 on all six fresh starts with different `MALLOC_PERTURB_`
  values; the viewer decoded at 59–60 fps. 2560×1440/60 also passed. With
  the original 3.1 receive offer, 720p30 still used NVENC and 1080p60 fell
  back to OpenH264. The encrypted `--window-share` fixture at the 1080p60
  preset sent its 1596×928 window on Auto/NVENC at 59–60 fps, verified the
  viewer's pixels and the encoder popover, then switched to 720p15 live.
  Element Web also rendered both patterns from the encrypted share in
  `--element-video --dm-window --incoming-dm` with the 60 fps preset.
  **AMD on Linux:** VA-API maps the H.264 profile explicitly, so it does not
  have the NVENC startup bug or the old app cap. Its upstream encoder writes
  `level_idc = 41` in the sequence header even when the requested rate would
  need a higher level (1080p60 needs 4.2). AMD hardware is untested here.
  **Decoding:** webrtc-sys's NVDEC H.264 decoder corrupted a receiving
  client's heap when a simulcast camera switched layers (`malloc(): invalid
  size (unsorted)`, `--room-camera`); the client sets `LK_DISABLE_NVDEC`
  before any thread starts, and FFmpeg decodes H.264 (an older client on an
  NVIDIA machine still has that decoder).
  **E2EE:** LiveKit's frame cryptor matches Element Call's on each codec
  offered: VP8 keeps its payload header clear, VP9 nothing, H.264 each
  slice's NAL header.
  The connection popover has **Screen encoder** and **Camera encoder**
  ("H.264 · NVENC (GPU)", "VP8 · libvpx (CPU)", from `encoderImplementation`
  and `powerEfficientEncoder`; QA tags `connection-screen-encoder`,
  `connection-camera-encoder`, state hardware or software); debug builds log
  each change to the QA event log (`video_encoder`), and the video stats
  trace prints `codec=`, `hw=` and `decoder=`.
  *Before the NVENC fix* (RTX 5090, driver 620.73, debug client, load 2–8):
  `--window-share` asserts the policy (Auto at 1080p sends VP8, at 720p
  H.264 on NVENC, OpenH264 accepted as libwebrtc's fallback and said so) and
  that the stats, the QA event log and the popover agree;
  `--element-video --dm-window` with Element decoding our NVENC H.264
  simulcast camera and a VP8, VP9 and H.264 (OpenH264) share, all GCM;
  `--room-camera` (H.264 simulcast on NVENC, FFmpeg decoding, layer
  switches and the reopened stage), `--dm-video`, `--room-layout`. CPU over
  60 s of `--window-share` (100 % = one core; Prism is mostly still, so
  encoding is cheap):

  | Share | Encoder | Sender client | Encoder thread |
  |---|---|---|---|
  | 1596×928 at 30 fps | libvpx VP8 | 29 % | 7 % |
  | 1596×928 at 30 fps | OpenH264 (NVENC didn't start) | 31–32 % | 8–9 % |
  | 1596×928 at 30 fps | NVENC (8 s, the one run it started) | 25 % | 2 % |
  | 1236×720 at 30 fps | libvpx VP8 | 22 % | 4 % |
  | 1236×720 at 30 fps | NVENC | 22 % | 1 % |

  The UI thread (12–13 %) and the GStreamer reader (7–9 %) don't change;
  receivers decode at 30 fps either way.
- **C2 Whole-system stream audio · done** (`src/bin/untethered-system-audio.rs`,
  `desktop_call/share_audio.rs` `ShareSound`, `desktop_call/go_live.rs`,
  `view/go_live.rs`). Go Live's and Stream settings' **Audio** offers
  **Entire system** second, after No audio (a stable slot however many apps
  play); switching between No audio, an app and Entire system while live
  swaps only the sound track, on the same portal session, as U4 does for apps.
  Go Live starts with Entire system again when the last stream had it.
  The `untethered-system-audio` helper (installed beside `untethered-cameras`
  in `/usr/lib/untethered`; libwebrtc's own PipeWire symbols keep system
  libpipewire out of the client) is the venmic approach: it creates a
  `support.null-audio-sink` of its own, links every `Stream/Output/Audio`
  node's output ports to it (FL/FR by channel, mono and centre to both) as
  well as to wherever they already play, links apps that start while live
  and forgets those that stop, and records the sink's monitor (a stream with
  `target.object` and `stream.capture.sink`, `node.dont-fallback` so it can
  never get the microphone instead), writing s16le 48 kHz mono to stdout,
  which the client publishes as `ScreenshareAudio` like an app's sound.
  **Untethered's own sounds never reach it:** the call, ringing and
  notification sounds all play through `pacat --client-name=Untethered…`,
  and a stream is left out if its application name starts with
  "Untethered" or its `application.process.id` is the client or descends
  from it (in-process GStreamer playback too). Exclusion is sticky: a node
  info event without properties (a state change) once flipped our own
  stream back to linked, so only property updates count, and a stream once
  found to be ours is never linked. **Changed from the plan:** the sink's
  media class is `Audio/Sink/Internal`, not `Audio/Sink`. As an output device,
  WirePlumber made it the default sink when the real sinks went away and
  moved every stream into it, Untethered's call too, so participants would
  hear themselves; an internal sink is never a default, and sound settings
  and `pactl` don't list it (so it can't be picked as the call's speaker
  either). **Tidy-up:** nothing is created to linger, so the sink, links and
  recorder belong to the helper's PipeWire connection and go when it exits.
  The client kills it when the sound or the share stops or the call ends
  (`kill_on_drop`); its stdin is a pipe from the client, so it also exits
  when the client dies, and when its parent changes or stdout closes. Exit
  status 2 (no PipeWire), 3 (sink or recorder failed) or 4 (PipeWire or the
  sink went away) becomes the panel's note. `UNTETHERED_SYSTEM_AUDIO_REMOTE`
  points it at another PipeWire (the fixtures' private audio server; the
  client reaches KWin's only through the portal).
  *Verify:* extend the `--dm-window` two-app fixture. Element must hear both apps'
  tones (730 Hz and 1030 Hz) on the screen-share audio track and **not** its own
  echoed back from the native speaker (670 Hz in `--element-video`; 960 Hz is
  `qa_desktop_dm`'s tone).
  *Verified* 2026-11-29 (debug client; `--element-video --dm-window` now runs
  PipeWire 1.6.12 and WirePlumber 0.5.19 as its private audio server,
  `scripts/qa_system_audio.py` after `qa_app_sound`): passed three times
  (load 4–10), the last with the final thresholds. Stream settings → Entire system republished the sound track
  (new SID) on the same screen track and portal session. `pw-dump` showed one
  `untethered-system-audio-<pid>` (`Audio/Sink/Internal`, not among `pactl`'s
  sinks) linked to Prism, Decoy and the microphone feeder, never to
  Untethered's call stream (the helper logged leaving it out). Element heard
  730 and 1030 Hz at −27 to −33 dB and its own 670 Hz never above −59 dB while
  our speaker played it; a third app (1230 Hz) started mid-share was linked
  and heard, then unlinked and gone; a control app playing 670 Hz at the
  speaker's level (~900 PCM peak, as an echo would) registered at −48 to
  −45 dB, so the absence check (below −55 dB) would catch an echo. Switching
  to Prism removed the sink and back re-created it, with no portal prompt;
  stopping the share left no sink, link or recorder. One earlier run failed
  only because the first draft's absence line (−62 dB) sat inside Opus's
  noise with four tones playing. The helper alone, on a private PipeWire: a
  SIGKILLed parent → it exits and the graph is empty; a stream from the
  parent's own child process is left out; destroying the sink → exit 4; no
  PipeWire → exit 2. `--window-share` and
  `RTC_QA_AUDIO_SERVER=pulseaudio … --element-video --dm-window` (app sound
  only; Entire system skipped) pass.
  [Screenshot](../../experiments/rtc-audio/evidence/c2-entire-system.png).
- **C3 Group DM calls · done** (`desktop_call.rs` `Target::Group`,
  `check_group_dm`, `ring_targets`; `desktop_call/channel.rs` `GroupDm`,
  `Ringing`; `incoming.rs`; `view.rs`; `view/incoming.rs`). A group DM is a
  DM that `m.direct` lists under more than one person, as J3's **New
  message** creates (`Room::group_dm`). Its header has the voice and video
  call buttons, and its call runs on the voice-room media path: per-member
  keys, the roster from the SFU, a fresh key on every roster change.
  Starting a call sends what Element Web sends for a call in any DM, checked
  in Element Web 1.12.35 with Element Call 0.28.1 (its `start_call_dm`
  intent): `notification_type` "ring", `m.mentions`
  `{"user_ids": [], "room": true}`, `m.call.intent` audio or video, a
  reference to our membership, and a 45 s lifetime. Receivers apply the
  room-mention power check (`Offer::valid_state`); `trusted_private_chat`
  gives every member enough. Until the first member joins, the call says
  **Ringing** and the DM's strip **Calling… Ringing <group>**; it ends with
  "No answer." when the ring runs out, or "Call declined." once everyone it
  rang has declined. After someone joins it's a voice room's call: each
  person stays until they leave. A ring goes out only when no call is
  running; starting a call while one runs joins it, which is what the
  header's **Join call** does for members who aren't in it. The others ring
  with U5's card and desktop notification, naming the caller and the group.
  Declining sends the MSC4310 decline and stops only your own ring; another
  member answering leaves your ring alone, and the caller leaving ends it.
  Accepting joins over the voice-room path. The sidebar lists who's in the
  call under the DM (U3's rows), and the stage header says **GROUP CALL**.
  **Above ten members** the call starts without ringing and members join
  from the header, as in a voice room (`GROUP_RING_LIMIT`; Discord's group
  DMs hold ten). 1:1 DMs keep their own path unchanged; a DM `m.direct`
  still lists under one person is refused once a third person joins, as
  before. Interop note: Element Call's caller treats any DM call as a 1:1
  phone call. It watches only the first other member for pickup or decline
  (`CallNotificationLifecycle.ts`), so an Element caller in a group DM hangs
  up when that member declines, even while others could still answer.
  *Verify:* `--group-dm` (`scripts/qa_group_call.py`): three debug clients
  in an encrypted group DM. Both recipients show the card from one ring with
  Element's content, Clara declines while Bruno keeps ringing, Bruno
  accepts and the two hear each other's tones (Clara silent, no call
  streams), every sidebar lists them, Alice's stage has their tiles, Clara
  joins from **Join call** with no second ring and all three hear the other
  two, and leaving releases everything (33–36 s at load 11–24).
  `--group-dm element`: Alice's desktop calls a group DM with Bob in Element
  Web and an idle third member; Bob's Element shows its incoming call toast
  and ringtone from our ring, joins, and each side decodes the other's tone;
  Alice's call carries on when Bob hangs up. Element logs one MissingKey as
  it joins (our first frames arrive before our rotated key) and decodes from
  then on. The other direction (Element calling a group DM) isn't tested.
- **C4 Connection info · done** (`desktop_call/connection.rs`,
  `view/voice_panel.rs`): RTT and packet loss from the selected candidate
  pair, colored by thresholds, with a popover graph. Both call loops (DMs and
  voice rooms, all on LiveKit) read libwebrtc's stats every 2 s, only while
  the call's room is up, into a watched one-minute window. Ping is the
  selected candidate pair's current round trip (publisher first, then
  subscriber, then the SFU's receiver reports); loss is counted per RTP
  stream between samples, outbound from the SFU's receiver reports against
  packets sent, inbound from packets received against those expected. The
  signal beside "Voice Connected" is green, amber from an average ping of
  250 ms or 5 % loss either way over the last 10 s, red from 500 ms or 15 %
  (Discord publishes no cut-offs; these are our choice), and keeps the
  status colour until the first ping. Hovering shows "Ping: N ms"; clicking
  opens a popover with the minute's ping graph (coloured by bucket, the
  thresholds drawn), ping, average, outbound and inbound loss, the server
  (the SFU URL's host; LiveKit's SDK exposes no region) and the route (UDP,
  TCP or TURN over UDP/TCP/TLS). A reconnect leaves a gap. Beside the room's
  name, Discord's noise suppression toggle switches A2's setting, which
  applies to the call at once and saves as the Voice & Video page does; the
  two stay in sync.
  *Verified:* `--call-quality` adds delay and loss with `tc netem` on the
  `--call-reconnect` namespace's veth (the run's user namespace owns both
  ends; no extra privileges). Debug client, load 3.6-7.6 (2026-11-29):
  clean link green, "Ping: 1 ms", server 127.0.0.1:18820, route UDP;
  300 ms toward the desktop amber after 9.9 s (popover 300 ms); 650 ms red
  after 8.2 s (650 ms); back to green in 11.4 s; 25 % loss toward the
  desktop red after 8.4 s, inbound loss 26.2 % once settled; 10 % amber
  after 9.1 s, 8.6 % settled; 25 % loss from the desktop red after 6.0 s,
  outbound loss 23.0 % settled; green again in 9.0 s. The panel's noise
  toggle changed `voice.json` and the page's switch, and the page's switch
  the panel. `--voice-room` sees all three panels green with a ping;
  `--call-reconnect`, `--call-controls` and `--native-dm` still pass.
  Screenshots: `experiments/rtc-audio/evidence/c4-connection-*.png`.
- **C5 Popout stream window · done** (`popout.rs`, `view/popout.rs`,
  `view/video_frame.rs`): the app already ran as an `iced::daemon` for the
  tray (N6), so a popout is one more window. **Pop Out** in a big tile's
  hover toolbar (`popout-<kind>:<user ID>`, on any tile playing a camera or
  screen share, your own too) or the stage header's (`stage-popout`, for the
  tile shown big) opens that stream in its own resizable window, titled
  "Alice’s screen", "Alice’s camera" or "Your screen" (· Untethered); Pop
  Out on a stream already out raises its window. The stage shows **Popped
  out** with **Bring back** in its place (`popped-<kind>:`,
  `popped-return-<kind>:`), and the dock previews another feed. The window
  has its own hover controls: whose it is, the person's volume (a slider,
  someone else's stream only), Full Screen (its geometry measured and given
  back as the stage's; Escape in the window leaves it) and Return to stage.
  The daemon's `view` and `title` take the window's ID: the main window's
  view as before, a popout's view, or nothing for a window that's closing
  (so a closing window's view never counts the main view's video as shown);
  close requests, focus, Escape and dropped files carry their window, so a
  popout's close button returns its tile and its focus doesn't mark the open
  room read. The stage's full screen now takes the main window by ID, not
  the latest window opened.
  While a feed is popped out, `Previews` keeps it on screen at the large
  layer whatever the main window shows (another channel, the media viewer
  over it, or closed to the tray), so the call keeps it subscribed and
  decoded. Decoding happens once, as before: the popout draws the call's
  newest decoded frame. Uploading it differs: iced keeps one image cache per
  window and `image::allocate` uploads to the first window only, so the
  popout uploads to its own renderer, one frame at a time, drawing the last
  one it has meanwhile, and reads the newest frame at each redraw (60 Hz for
  a share, 30 for a camera) without an app update; the call neither uploads
  a popped feed nor wakes the UI for its frames, so a popout costs no main
  view rebuilds. The stage's tiles draw through the same widget, which shows
  a frame already on the window's GPU at once and uploads it itself where
  it isn't (the main window reopened from the tray after a popout, so no
  longer the first). A popout follows the person and the kind of stream,
  not one track: it stays open while a share starts over on a new track
  (Stream settings), and closes, returning its tile, when the window's close
  button or Return to stage is pressed, the call ends or you leave it, the
  share or camera stops, or you stop watching it. Quitting from the tray
  closes every window.
  *Verified:* `--window-share` pops Alice's own share out from its tile's
  toolbar (debug client, load 4.4-9.8, 2026-11-29): a second KWin window
  "Your screen · Untethered" shows Prism 468×227 px in its 480×300 frame,
  its sweeping bar moving between captures, the client logging 15.2 new
  frames/s shown at 60 redraws/s (the share is at 15 fps after Stream
  settings) while the stage shows Popped out with Bring back; Alice then
  opens media-proof, a text channel, and the popout follows Prism to its
  blue/orange pattern and keeps moving; its Full Screen covers the
  3300×1000 output with the share 836 px tall, Escape gives back 480×300;
  KWin's close (`kdotool windowclose`) returns the tile to the stage,
  playing; popped out again, Stop streaming closes the window.
  `--room-layout`, `--dm-window` (the stage's full screen on the main
  window), `--voice-room` and `--tray` still pass (the tray fixture now
  scrolls My Account to its switches, below the fold since S1). Not run
  live: closing the main window to the tray, and reopening it, while a
  popout plays (the window-share KWin has no tray host); unit tests cover
  the feed staying on screen.

### Phase 4 — platforms

**P1 Windows (L).** *Status 2027-01-02: calls work under Wine, not tried on Windows.* The
shared call code builds wherever `cfg(calls)` is set (`rust-client/build.rs`): Linux,
and Windows with Microsoft's toolchain, since LiveKit's libwebrtc is built for it.
What a platform does its own way sits in a file named for it:

- sound: WASAPI in `desktop_call/audio/wasapi.rs`, following the default device
- shared sound: process loopback in `desktop_call/share_audio/windows.rs`
- cameras: Media Foundation in `desktop_call/room_video/windows/camera.rs`
- screens and windows: libwebrtc's `DesktopCapturer` in `windows/screen.rs`, chosen
  from a list in the Go Live sheet
- shortcuts: `hotkeys/windows.rs` reads only the bound keys' state; no keyboard hook

`scripts/qa_windows_calls.py --devices` checks sound in and out, the shortcuts and the
unit tests under Wine, with a stand-in for libwebrtc. Wine can't record shared sound.
GitHub's Windows workflow builds the client with Microsoft's toolchain; it runs no
tests. `experiments/rtc-audio/run_element.sh --windows-call room|dm|element` makes calls
with that build (`QA_WINDOWS_CLIENT`) under Wine: with Linux and Chromium, with Linux in a
DM, and with Element (`--split-call-servers` too). Not tested: its camera, which would be
the computer's real one under Wine; shared sound; a single window, black under Wine; and
anything on a real Windows computer. Video is encoded in software there. Windows also has no desktop notifications
yet, so a ring shows in the window and flashes the taskbar button, and Do Not Disturb
isn't offered.

The plan it follows: make `livekit` a dependency on Windows too; the SDK ships
Windows builds of libwebrtc. Behind the A1 `AudioIo` trait, use WASAPI (via `cpal`
or the `wasapi` crate) for mic and speaker. Cameras: Media Foundation (`nokhwa` or a
small `windows`-crate reader). Screens: libwebrtc `DesktopCapturer` (WGC/DXGI) or
`windows-capture`, with a custom picker since there is no portal. App audio: WASAPI
process loopback (Windows 10 2004+), which is how Discord does per-app audio.
Hotkeys: a low-level keyboard hook behind K1's interface. Signaling and membership
code is already platform-neutral apart from `cfg(target_os = "linux")` gates. Split
`desktop_call` into `media/linux` and `media/windows` adapters. *Verify:* there is
no Windows harness yet. Start with `scripts/rust-client.ps1` on a Windows VM
against a Linux-hosted Synapse+LiveKit, the `--desktop-dm` tone checks with a
virtual audio cable, and Element on Linux as the far end. This is the roadmap's
existing "Windows runtime testing is still open" item.

**P2 Web (L).** *Status 2027-01-02: works in Chromium and Firefox, tried only with
local test servers.* It's option 2 below, with the desktop's call code:

- `livekit-web/` gives livekit-client the Rust SDK's names, so `desktop_call`'s
  membership, keys, recovery and other servers' connections are the same code.
  The library itself is in `vendor/livekit-client`
- sound stays in the browser's audio graph: `desktop_call/web_audio.rs`,
  `web/call-audio.js` and the voice-activity gate as an AudioWorklet, `web/call-gate.js`
- cameras, screens and a share's sound: `desktop_call/room_video/web.rs` and
  `web/call-video.js`. Tiles are drawn by the client, not `<video>` overlays
- the engine runs in a worker and WebRTC only on the page, so the call's Matrix
  requests cross over in `engine/worker/calls.rs`
- a wait in shared call code goes through `desktop_call/rt.rs`'s `time`: tokio's own
  timers compile for the browser but panic there

`scripts/qa_web_calls.py --devices` checks the mic test and camera preview.
`experiments/rtc-audio/run_element.sh --web-calls MODE` makes real calls between
browsers, the Linux client and Element Web: `room`, `dm`, `group`, `stage`, `reconnect`
and `element`, the last also with `--split-call-servers`. `QA_FIREFOX=1` makes the first
browser Firefox. A call each way with the Android client in an emulator was checked
once, without sound. Not tested: Safari, phones' browsers, and a Windows client at the
other end.

The plan it follows: Two options. (1) Embed **Element Call** in an iframe positioned over
the Iced canvas, as gomuks's web UI does. Interop comes for free, but it is not our
UI. (2) Use **livekit-client** through `wasm-bindgen` with its E2EE worker
(insertable streams, or `RTCRtpScriptTransform` on Firefox), `getDisplayMedia`
for screens and tab audio, DOM `<video>` overlays for tiles, and the same Rust
membership/key logic over the engine's RPCs. Recommendation: (2), because it keeps
one call state model and the Discord UI. Use (1) as a stopgap only if web calls are
needed before P2 can be staffed. *Verify:* Playwright Chromium (as in
`scripts/qa_web_login.py` and `qa_browser_alerts.py`) with fake media devices, in
both directions against Element and the Linux desktop, using the existing tone and
pattern checks.

---

## 6. (d) Risks and unknowns

| Risk / unknown | Affects | Mitigation or first check |
|---|---|---|
| **Raw frames through a pipe at 1080p** (≈93 MB/s at 30 fps, 186 MB/s at 60, plus copies into `I420Buffer`) | V1, C1 | Measure CPU first. Alternatives: GStreamer `shmsink`, or libwebrtc's `DesktopCapturer` (its own portal and PipeWire, so no symbol clash, but a second picker flow and unknown DMA-BUF support). In-process gstreamer-rs would load system libpipewire next to libwebrtc's copy, the same clash `cameras.rs` works around |
| **Iced image path at 30 fps per tile** (new texture per frame) | V1 | Profile with the render-rate probe. V1b moves to a wgpu `shader` widget. tiny-skia keeps the CPU fallback |
| **AEC quality with pacat buffering**: the reference and actual output are offset by an unknown 40–80 ms | A2 | Found in A2: the timer-paced mixer could leave up to 680 ms queued in the 64 KiB pipe to `pacat` (whatever it wrote while `pacat` started or after a stall), and AEC3 then needed 20 s or more to converge. The playback pipe is now one page (≈43 ms), so `pacat` paces the mixer; the echo fixture measures real suppression. In-process libpulse could follow if needed |
| **AGC/NS distort the tone fixtures** | A2, all audio tests | Confirmed in A2: NS holds a steady tone ≈13 dB down, and a loud steady far-end tone makes AEC3 suppress the near end even with no echo path, and keep it suppressed long after (speech-like far ends don't). The voice-room fixtures save processing off (`qa_voice_room.RAW`); `--voice-processing` measures processing with syllables |
| **GlobalShortcuts portal UX**: a compositor dialog, binding may swallow the key (one user report about Discord), GNOME support only since 48 | K1 | X11 grab fallback. In-window fallback. README note. Test KDE in the private KWin with kglobalaccel; it currently runs with `--no-global-shortcuts` |
| **Simulcast + E2EE + Element** | V2 | livekit-client supports E2EE simulcast. `--element-video` must pass before shipping. If it fails, keep simulcast between native peers only and gate by peer |
| **Hardware encoders in the prebuilt webrtc-sys** (VAAPI/NVENC may not be compiled in; H.264 with E2EE needs NAL-aware encryption) | C1 | Read the backend from stats. Fall back to software. H.264 E2EE works with Element; our webrtc-sys patch fixes NVENC's level negotiation and unset profile. Its NVDEC decoder corrupts the heap on a size change (off: `LK_DISABLE_NVDEC`). See C1 |
| **Viewer counts / who is watching**: no MatrixRTC or LiveKit primitive. Participant attributes need `canUpdateOwnMetadata`, which lk-jwt-service may not grant. Data packets would need their own encryption | U4 | Still deferred after U4. lk-jwt-service leaves `canUpdateOwnMetadata` off (U3). U3's encrypted `io.untethered.call.state` data packet could carry a "watching" flag between Untethered peers; Element viewers would stay uncounted |
| **Remote deafen state** is not part of MatrixRTC | U3 | Done in U3: mute from LiveKit; deafen between Untethered peers in a LiveKit data packet on `io.untethered.call.state` (attributes need a grant lk-jwt-service leaves off). Element users show mute only |
| **Rejoin after expiry** could duplicate a user or race the delayed leave | R1 | Always a fresh `created_ts` and fresh key. Assert no duplicate roster entries in `--room-reconnect` (c) |
| **Engine migration mid-plan** | R1 onwards | The `CallSignal` trait isolates signaling. Confirm matrix-rust-sdk delayed events, encrypted raw to-device and OpenID in the spike before porting |
| **UI conflicts with the uncommitted restyle** (`view.rs`, `view/*`, `main.rs`) | Phase 2, K1 | Phase 1 avoids view files and keeps `main.rs` edits to a few lines. Rebase after the restyle commit |
| **OCR-driven fixtures can't find icon-only controls** | Phase 2 | QA control map or tooltip-OCR before U1 |
| **Discord's free tier is 720p30**, while our default would be 1080p30 | V1, U4 | Bandwidth is the real limit on self-hosted SFUs. Default to 1080p30 with a 2.5 Mbps cap and let users pick 720p. Watch server egress in multi-viewer tests |
| **Windows has no automated call harness** (the browser's is `--web-calls`) | P1 | Budget harness work into the project. It shouldn't claim parity from Linux results |

---

## 7. Out of scope for this plan

Soundboard, Activities, Krisp-licensed noise suppression, stage channels, Discord
connectivity and Nitro tiers. `ROADMAP.md` lists these under "Later, by demand".
Viewer counts wait for the U4 spike.

## Sources

Discord behavior was checked against current public material on 2026-11-25:

- [Discord Support: Go Live and Screen Share](https://support.discord.com/hc/hi-in/articles/360040816151-Go-Live-and-Screen-Share). Nitro up to 4K/60; browser streams can't change quality.
- [Discord blog: How it all goes live](https://discord.com/blog/how-it-all-goes-live-an-overview-of-discords-streaming-technology)
- [OnStream: How to stream on Discord in 2026](https://onestream.live/blog/how-to-stream-on-discord-most-easy-steps/). Free tier 720p/30 fps (third-party).
- [OMG! Ubuntu, Nov 2026: Discord Linux app Wayland updates](https://www.omgubuntu.co.uk/2026/11/discord-linux-app-wayland-updates). Push-to-talk through the GlobalShortcuts portal.
- [GamingOnLinux, Nov 2026: Discord's Linux upgrades](https://www.gamingonlinux.com/2026/11/discord-go-into-more-detail-on-their-linux-upgrades-with-more-to-come/). Per-app audio still waiting on xdg-desktop-portal.
- [GamingOnLinux, Jan 2025: Wayland screen sharing with audio](https://gamingonlinux.com/2025/01/discord-screen-sharing-with-audio-on-linux-wayland-is-officially-here). Whole-system audio only.

Media-stack claims come from the pinned crate sources: `livekit` 0.12.0
(`room/options.rs`: `TrackPublishOptions`, `compute_appropriate_encoding`,
`screenshare::PRESETS`, `RoomOptions` defaults), `libwebrtc` 0.4.2
(`native/apm.rs`, `desktop_capturer.rs`, `rtp_sender.rs` `VideoEncoderBackend`),
and `ashpd` 0.11.1 (`desktop/global_shortcuts.rs`, `desktop/screencast.rs`).
