# Work board

Written by `scripts/work.py`; see AGENTS.md. Don't edit by hand.

| ID | Title | Agent | Branch | Status | Updated | Paths |
|---|---|---|---|---|---|---|
| AND-09 | Android media transfers, photo editing, playback and voice messages | android-chat-prototype | `android-chat-prototype` | review | 2026-12-04T15:12:54Z | `android/build.gradle.kts`, `android/src/main/AndroidManifest.xml`, `android/src/main/java/chat/untethered/android` |
| AND-10 | Android appearance, profiles, privacy and alert settings | android-chat-prototype | `android-chat-prototype` | review | 2026-12-04T15:12:56Z | `android/build.gradle.kts`, `android/src/main/java/chat/untethered/android`, `docs/android-roadmap.md`, `docs/android.md` |
| AND-11 | Android account registration, recovery and sessions | android-chat-prototype | `android-chat-prototype` | review | 2026-12-04T15:12:58Z | `android/src/main/java/chat/untethered/android`, `docs/android-roadmap.md`, `docs/android.md` |
| AND-12 | Manage Android rooms, channel permissions and moderation | android-chat-prototype | `android-chat-prototype` | review | 2026-12-04T15:13:00Z | `android/src/main/java/chat/untethered/android`, `docs/android-roadmap.md`, `docs/android.md` |
| AND-13 | Android image packs, stickers and community appearance | android-chat-prototype | `android-chat-prototype` | review | 2026-12-04T15:13:03Z | `android/src/main/java/chat/untethered/android`, `docs/android-roadmap.md`, `docs/android.md` |
| AND-14 | Android encrypted MatrixRTC calls and native media | android-chat-prototype | `android-chat-prototype` | review | 2026-12-04T16:26:51Z | `android`, `docs/android-roadmap.md`, `docs/android.md` |
| AND-15 | Android group calls, quiet room voice and participants | android-chat-prototype | `android-chat-prototype` | review | 2026-12-04T16:26:53Z | `android`, `docs/android-roadmap.md`, `docs/android.md` |
| AND-16 | Android consent-based screen sharing and stream viewing | android-chat-prototype | `android-chat-prototype` | review | 2026-12-04T16:26:56Z | `android`, `docs/android-roadmap.md`, `docs/android.md` |
| close-window-playback | Release native video playback and in-flight media when closing the window | close-window-playback | `close-window-playback` | review | 2026-12-01T10:07:36Z | `rust-client/src/backend/mod.rs`, `rust-client/src/engine/mod.rs`, `rust-client/src/inline_player.rs`, `rust-client/src/main.rs`, `rust-client/src/player.rs`, `rust-client/src/tray.rs`, `rust-client/src/viewer.rs`, `scripts/qa_phase4.py` |

## Done

- 2026-12-04 **AND-08** Android private message search and mentions (android-chat-prototype): Merged into origin/main as 5aea778 (Android preview 0.1-dev.12); verified scope and remaining checks are recorded in docs/android-roadmap.md.
- 2026-12-04 **AND-07** Android threads, pins and polls (android-chat-prototype): Merged into origin/main as 5aea778 (Android preview 0.1-dev.12); verified scope and remaining checks are recorded in docs/android-roadmap.md.
- 2026-12-04 **AND-06** Android spaces and ordered channel navigation (android-chat-prototype): Merged into origin/main as 5aea778 (Android preview 0.1-dev.12); verified scope and remaining checks are recorded in docs/android-roadmap.md.
- 2026-12-04 **AND-05** Android event navigation and reading position (android-chat-prototype): Merged into origin/main as 5aea778 (Android preview 0.1-dev.12); verified scope and remaining checks are recorded in docs/android-roadmap.md.
- 2026-12-04 **AND-04** Android invites, joins, direct conversations and blocking (android-chat-prototype): Merged into origin/main as 5aea778 (Android preview 0.1-dev.12); verified scope and remaining checks are recorded in docs/android-roadmap.md.
- 2026-12-04 **AND-03** Android message actions and composition (android-chat-prototype): Merged into origin/main as 5aea778 (Android preview 0.1-dev.12); verified scope and remaining checks are recorded in docs/android-roadmap.md.
- 2026-12-04 **AND-02** Android push diagnostics, delivery deduplication and handset QA (android-chat-prototype): Merged into origin/main as 5aea778 (Android preview 0.1-dev.12); verified scope and remaining checks are recorded in docs/android-roadmap.md.
- 2026-12-04 **AND-01** Open and save received Matrix media on Android (android-chat-prototype): Merged into origin/main as 5aea778 (Android preview 0.1-dev.12); verified scope and remaining checks are recorded in docs/android-roadmap.md.
- 2026-12-04 **android-chat-prototype** Native Android chat and session prototype (android-chat-prototype): Merged into origin/main as 5aea778 (Android preview 0.1-dev.12); verified scope and remaining checks are recorded in docs/android-roadmap.md.
- 2026-12-04 **text-room-voice** Quiet MatrixRTC voice chats inside text channels (text-room-voice): Fast-forwarded and verified on origin/main as 4411dfa; 602 Rust tests, Linux build, formatting, Clippy, Windows/Wasm checks and live Element text-channel, group-DM and three-person voice-channel QA passed.
- 2026-12-04 **desktop-panic-backtraces** Log symbolized Linux desktop panic backtraces by default (desktop-panic-backtraces): Merged as 798bd3b and verified on origin/main. The Arch package retains chat drawing symbols and a packaged test panic produced a named stack in the journal. Formatting, Clippy, 601 tests and both cross-target checks passed.
- 2026-12-04 **vaapi-share-frames** Correct VA-API frame uploads and keyframe reporting for screen shares (vaapi-share-frames): Merged as 2642626 and verified on origin/main. Frame layout, picture order and keyframe tests passed, as did 601 Rust tests, formatting, Clippy, Windows and WebAssembly. AMD hardware playback remains unverified.
- 2026-12-03 **voice-chat-dock** Explicit voice-room text chat and docked chat alongside calls (voice-chat-dock): Merged as 10586ff and verified on origin/main. Voice-room, group-DM and direct-video QA passed; 601 Rust tests passed, with formatting, Clippy, Windows and WebAssembly checks clean.
- 2026-12-01 **annotation-comfort** Time-windowed density heatmap, annotation palette and cleanup controls (annotation-comfort): Merged as 3288a64 and verified on origin/main. Three-client annotation QA passed; 600 Rust tests passed, with formatting, Clippy, Windows and WebAssembly checks clean.
- 2026-12-01 **share-annotations** Screen share click pings, heatmaps and fading drawing tools with a personal opt-out (share-annotations): Fast-forwarded main to aaec614 and verified on origin/main. Three-client and direct-call annotation QA, Rust tests, formatting, Clippy, Windows and WebAssembly checks passed.
- 2026-12-01 **S2** Account management: sign out everywhere (codex-account): Landed as 3ce474380718f40f8458f540b4e442f813ea49c6. Alex verified sign-out everywhere with SSO and laptop verification from phone. Synapse, desktop confirmation and cancel, Rust tests, Clippy, Windows and WebAssembly passed.
- 2026-12-01 **dm-peer-audio** Expose the other caller’s audio controls in direct-call settings and the DM sidebar (dm-peer-audio): merged as 46e5490 and verified on origin/main
- 2026-12-01 **peer-voice-processing** Per-participant listener-side noise suppression and automatic gain for Linux calls (peer-voice-processing): merged as a548d45 and verified on origin/main
- 2026-12-01 **threads-timeline** Collapse threads in the chat timeline (#8) (codex-threads): Landed as 82a3630e59dc686173d5be1eb963f537dea67ea1; issue #8 and roadmap updated. Rust tests, Clippy, Windows, WebAssembly, Synapse, and desktop QA passed.
- 2026-12-01 **jump-highlight** Brief fading highlight without a label when jumping to a timeline message (jump-highlight): merged as 182ee7f and pushed to main
- 2026-12-01 **video-playback-flicker** Keep decoded video visible while the next texture uploads in the inline player and viewer (video-playback-flicker): merged as 5ec27c3 and pushed to main
- 2026-11-30 **animated-crop** Play and trim animations in the crop editor with encoded upload size feedback (animated-crop): merged as 31d9c4a and pushed to main
- 2026-11-30 **visual-image-crop** Direct image crop selection with a live output preview (visual-image-crop): merged as 17613e4 and pushed to main
- 2026-11-30 **share-window-resize** Keep live window shares working across resize and window state changes (share-window-resize): merged as 99cec83 and pushed to main
- 2026-11-30 **camera-native-format** Capture fixed-format PipeWire cameras at their native size before scaling preview and call video (camera-native-format): merged as aca072c and pushed to main; requested mode first, tested fallback with real Cam Link and encrypted room-camera fixture
- 2026-11-30 **fix-nvenc-streaming** Use NVENC for high-resolution screen shares with negotiated H.264 support (fix-nvenc-streaming): merged as bc91621 and pushed to main
- 2026-11-30 **receipt-tip** Receipt pictures' Seen by hover clear of the message toolbar (main-session): merged as 512b970 and pushed to main
- 2026-11-30 **read-avatars** Read receipts as profile pictures (Element style), a choice beside Seen by (read-avatars): merged as 66eedf6 and pushed to main
- 2026-11-30 **fix-voice-roster-blink** Voice channel participants vanish and come back without anyone leaving (voice-roster-blink): merged as 006dfba and pushed to main
- 2026-11-30 **viewer-context-menu** Right-click menu for the media shown in the viewer (viewer-context-menu): merged as 006dfba and pushed to main
