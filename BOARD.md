# Work board

Written by `scripts/work.py`; see AGENTS.md. Don't edit by hand.

| ID | Title | Agent | Branch | Status | Updated | Paths |
|---|---|---|---|---|---|---|
| jump-highlight | Brief fading highlight without a label when jumping to a timeline message | jump-highlight | `jump-highlight` | working | 2026-12-01T09:09:11Z | `docs/messaging.md`, `rust-client/src/main.rs`, `rust-client/src/palette.rs`, `rust-client/src/replies.rs`, `rust-client/src/view.rs`, `rust-client/src/view/hover.rs`, `rust-client/src/view/jump.rs`, `scripts/qa_jump.py`, `scripts/qa_mentions_inbox.py`, `scripts/qa_notification_click.py`, `scripts/qa_replies.py`, `scripts/qa_room_search.py` |
| threads-timeline | Collapse threads in the chat timeline (#8) | codex-threads | `codex/threads-timeline` | review | 2026-12-01T08:04:41Z | `rust-client/src/composer.rs`, `rust-client/src/dms.rs`, `rust-client/src/engine/app.rs`, `rust-client/src/engine/live_test.rs`, `rust-client/src/engine/messaging.rs`, `rust-client/src/engine/mod.rs`, `rust-client/src/engine/session.rs`, `rust-client/src/engine/timeline.rs`, `rust-client/src/places.rs`, `rust-client/src/polls.rs`, `rust-client/src/replies.rs`, `rust-client/src/rooms.rs`, `rust-client/src/rooms/engine.rs`, `rust-client/src/view.rs`, `rust-client/src/viewer.rs` |
| video-playback-flicker | Keep decoded video visible while the next texture uploads in the inline player and viewer | video-playback-flicker | `video-playback-flicker` | review | 2026-12-01T08:57:43Z | `rust-client/src/player.rs`, `rust-client/src/view.rs`, `rust-client/src/view/players.rs`, `rust-client/src/view/video_frame.rs`, `rust-client/src/view/viewer.rs`, `scripts/qa_phase4.py` |

## Done

- 2026-11-30 **animated-crop** Play and trim animations in the crop editor with encoded upload size feedback (animated-crop): merged as 31d9c4a and pushed to main
- 2026-11-30 **visual-image-crop** Direct image crop selection with a live output preview (visual-image-crop): merged as 17613e4 and pushed to main
- 2026-11-30 **share-window-resize** Keep live window shares working across resize and window state changes (share-window-resize): merged as 99cec83 and pushed to main
- 2026-11-30 **camera-native-format** Capture fixed-format PipeWire cameras at their native size before scaling preview and call video (camera-native-format): merged as aca072c and pushed to main; requested mode first, tested fallback with real Cam Link and encrypted room-camera fixture
- 2026-11-30 **fix-nvenc-streaming** Use NVENC for high-resolution screen shares with negotiated H.264 support (fix-nvenc-streaming): merged as bc91621 and pushed to main
- 2026-11-30 **receipt-tip** Receipt pictures' Seen by hover clear of the message toolbar (main-session): merged as 512b970 and pushed to main
- 2026-11-30 **read-avatars** Read receipts as profile pictures (Element style), a choice beside Seen by (read-avatars): merged as 66eedf6 and pushed to main
- 2026-11-30 **fix-voice-roster-blink** Voice channel participants vanish and come back without anyone leaving (voice-roster-blink): merged as 006dfba and pushed to main
- 2026-11-30 **viewer-context-menu** Right-click menu for the media shown in the viewer (viewer-context-menu): merged as 006dfba and pushed to main
- 2026-11-30 **jump-in-timeline** Jump to a message in the live timeline instead of a focused view (jump-in-timeline): merged as 006dfba and pushed to main
- 2026-11-30 **fix-tray-focus** Tray click raises the open window in place instead of reopening it (tray-focus): merged as 006dfba and pushed to main
- 2026-11-30 **edit-focus** Up-to-edit puts the cursor at the end; closing the edit box refocuses the composer (edit-focus): merged as 006dfba and pushed to main
- 2026-11-30 **emoji-name-clip** Show full emoji shortcodes in the software-rendered pack editor (opencode/emoji-name-clip): merged as 558ca0d and pushed to main; reproduced :blobv clipping on tiny-skia, verified full :blobwave: at 1180 and 760 px and renamed :wave: in picker and autocomplete
- 2026-11-29 **readme-guide** Rewrite the README for new readers and move the detailed reference into topic guides (opencode/readme-guide): merged as 02a3368 and pushed to main; all 75 local links and heading anchors verified
- 2026-11-29 **upload-image-editor** Crop, zoom and rotate upload previews across profile, banner and attachment pickers (opencode/upload-image-editor): merged as 7492c59 and pushed to main; Chromium upload pixels and local staging verified, desktop server-image QA passed
- 2026-11-29 **s5-windows-updates** Package signed Windows builds with App Installer updates and upgrade QA (opencode/s5-windows-updates): merged as 654a069 and pushed to main; signed MSIX pairs and tamper detection checked, native Windows install/upgrade with session preservation still unverified
- 2026-11-29 **notification-targets** Open the notified message or call when a Linux desktop popup is clicked (opencode/notification-targets): merged as e413710 and pushed to main; message popup click focused the target message on Plasma 6.8.3, including from the tray
- 2026-11-29 **m10-windows-voice** M10: record and send voice messages on Windows (opencode/m10-windows-voice): merged as 2bf9a6f and pushed to main; Windows executable tested under Wine for cancellation, microphone release and encrypted Element playback; native Windows capture unverified
- 2026-11-29 **s5-web-push** S5: closed-tab Chromium notifications via Matrix WebPush (opencode/s5-web-push): merged as 97bfe6b and pushed to main; Synapse pusher registration/removal, Chromium closed-tab notification and click-through verified with local transport; public relay not verified
- 2026-11-29 **m10-web-voice** Record and send Ogg Opus voice messages in Chromium (opencode/m10-web-voice): merged as eb6290f and pushed to main; encrypted Chromium Ogg Opus recording played with waveform and duration in Element Web; cancellation released the mic and sent nothing
- 2026-11-29 **fix-sso-server-switch** Restore SSO discovery when switching homeservers (codex-j5): merged as 627b9dbc931a0ea31291f2bf95299b73568f8323; regression test and 462 Rust tests passed before rebase
- 2026-11-29 **web-animated-images** P1/M11 browser follow-up: animate GIFs and WebP emoji while visible (opencode/web-animated-images): merged as 11b007b and pushed to main; Chromium GIF and WebP play, pause off screen and resume
- 2026-11-29 **m9-moderator-end** M9 follow-up: recognize authorized moderator end events for stable-name polls (opencode/m9-moderator-end): merged as ba768ce and pushed to main; live Synapse poll fixture passed
- 2026-11-29 **m9-moderator-end** M9 follow-up: honor moderator endings for stable-name polls (opencode/sign-in-and-account): released: Withdrawn at user request; no code changes.
- 2026-11-29 **S2** Account: session verification, sign-out everywhere and recovery health (opencode/sign-in-and-account): released: Withdrawn at user request; no code changes.
- 2026-11-29 **J5** Sign-in everywhere: MAS sign-in and registration on desktop and Chromium (opencode/sign-in-and-account): released: Duplicate claim: J5 already has an owner. No code changes.
- 2026-11-29 **web-search-index** Browser test for encrypted search indexing (web-search-index): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **themes** App themes: Dark, Light, Ash, Onyx (themes): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **rnnoise** Strong noise suppression (RNNoise) (rnnoise): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **msc-drafts** MSC drafts for Untethered's own formats (msc-drafts): merged as d8ea716 (via branch overnight), pushed to main
