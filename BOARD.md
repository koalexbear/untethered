# Work board

Written by `scripts/work.py`; see AGENTS.md. Don't edit by hand.

| ID | Title | Agent | Branch | Status | Updated | Paths |
|---|---|---|---|---|---|---|
| arch-linux-ci | Build the Arch Linux package in GitHub Actions | codex | `codex/arch-linux-ci` | working | 2026-12-08T20:14:26Z | `.github/workflows/arch-linux.yml` |
| browser-docker | Package the browser client for Docker | codex-web-docker | `codex/browser-docker` | review | 2026-12-04T17:25:36Z | `.dockerignore`, `Dockerfile`, `docs/getting-started.md`, `packaging/web/nginx.conf` |
| close-window-playback | Release native video playback and in-flight media when closing the window | close-window-playback | `close-window-playback` | review | 2026-12-01T10:07:36Z | `rust-client/src/backend/mod.rs`, `rust-client/src/engine/mod.rs`, `rust-client/src/inline_player.rs`, `rust-client/src/main.rs`, `rust-client/src/player.rs`, `rust-client/src/tray.rs`, `rust-client/src/viewer.rs`, `scripts/qa_phase4.py` |
| rtc-subscriber-retry | Diagnose and recover remote voice subscriber failures | rtc-subscriber-retry | `rtc-subscriber-retry` | working | 2026-12-08T20:16:09Z | `rust-client/src/desktop_call.rs`, `rust-client/src/desktop_call/channel.rs`, `rust-client/src/desktop_call/remote_focus.rs` |

## Done

- 2026-12-08 **element-rtc-fix** Two-way Element audio across MatrixRTC call servers (element-rtc-fix): Merged and verified on origin/main as bd54c40; includes b500930.
- 2026-12-08 **rtc-interop** Join federated desktop voice calls on a shared MatrixRTC focus (rtc-interop): released: Traced desktop warning and silent-room behavior to single-focus selection and key-recipient filtering. No implementation changes; peer client not yet identified.
- 2026-12-08 **webm-sticker-import** Import WebM videos as animated WebP stickers (webm-sticker-import): Merged and pushed to origin/main as 6ba1c22; verified Linux picker upload/send and Chromium picker upload with transparent animated WebP.
- 2026-12-07 **text-edit-menu** Right-click editing actions in chat and other text fields (text-edit-menu): Merged and verified on origin/main as b759398 (feature commit 46df305).
- 2026-12-07 **sticker-scrub-preview** Browse sticker previews outside the picker during one mouse hold (sticker-scrub-preview): Merged and verified on origin/main as f9dbb81.
- 2026-12-07 **sticker-hold-preview** Preview a sticker on left-click hold in the composer picker (sticker-hold-preview): Merged and verified on origin/main as a102d21.
- 2026-12-05 **fix-reaction-popover** Fix reaction picker overlay layout crash (fix-reaction-popover): Merged and verified on origin/main as 82128c7.
- 2026-12-05 **pixel-call-qa** Verify physical Pixel call routes, camera, lock screen and network recovery (pixel-call-qa): Merged into origin/main as 8ddda32; physical Pixel call QA results in docs/android-roadmap.md.
- 2026-12-04 **android-parity-finish** Complete Android call, messaging, media, community and annotation follow-ups; exercise release upgrade (android-parity-finish): Merged into origin/main as b45a44d; Android preview 0.1-dev.14.
- 2026-12-04 **android-share-marks** Android interoperable touch annotations on screen shares (AND-16 follow-up) (android-share-marks): Merged into origin/main as e6a2506; Android preview 0.1-dev.13.
- 2026-12-04 **AND-16** Android consent-based screen sharing and stream viewing (android-chat-prototype): Merged into origin/main as 5aea778 (Android preview 0.1-dev.12); verified scope and remaining checks are recorded in docs/android-roadmap.md.
- 2026-12-04 **AND-15** Android group calls, quiet room voice and participants (android-chat-prototype): Merged into origin/main as 5aea778 (Android preview 0.1-dev.12); verified scope and remaining checks are recorded in docs/android-roadmap.md.
- 2026-12-04 **AND-14** Android encrypted MatrixRTC calls and native media (android-chat-prototype): Merged into origin/main as 5aea778 (Android preview 0.1-dev.12); verified scope and remaining checks are recorded in docs/android-roadmap.md.
- 2026-12-04 **AND-13** Android image packs, stickers and community appearance (android-chat-prototype): Merged into origin/main as 5aea778 (Android preview 0.1-dev.12); verified scope and remaining checks are recorded in docs/android-roadmap.md.
- 2026-12-04 **AND-12** Manage Android rooms, channel permissions and moderation (android-chat-prototype): Merged into origin/main as 5aea778 (Android preview 0.1-dev.12); verified scope and remaining checks are recorded in docs/android-roadmap.md.
- 2026-12-04 **AND-11** Android account registration, recovery and sessions (android-chat-prototype): Merged into origin/main as 5aea778 (Android preview 0.1-dev.12); verified scope and remaining checks are recorded in docs/android-roadmap.md.
- 2026-12-04 **AND-10** Android appearance, profiles, privacy and alert settings (android-chat-prototype): Merged into origin/main as 5aea778 (Android preview 0.1-dev.12); verified scope and remaining checks are recorded in docs/android-roadmap.md.
- 2026-12-04 **AND-09** Android media transfers, photo editing, playback and voice messages (android-chat-prototype): Merged into origin/main as 5aea778 (Android preview 0.1-dev.12); verified scope and remaining checks are recorded in docs/android-roadmap.md.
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
