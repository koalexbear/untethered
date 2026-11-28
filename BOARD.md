# Work board

Written by `scripts/work.py`; see AGENTS.md. Don't edit by hand.

| ID | Title | Agent | Branch | Status | Updated | Paths |
|---|---|---|---|---|---|---|
| J5 | Sign-in everywhere | codex-j5 | `main` | working | 2026-11-27T22:26:13Z | `rust-client/src/engine/browser.rs`, `rust-client/src/engine/session.rs`, `rust-client/src/engine/worker.rs`, `rust-client/src/view/sdk_account.rs`, `rust-client/web/auth.js`, `rust-client/web/engine.js`, `rust-client/web/index.html`, `scripts/qa_matrix_sdk.py`, `scripts/qa_web_login.py` |
| U4 | Go Live sheet and Watch Stream | u4-go-live | `claude/u4-go-live-5fc653` | review | 2026-11-28T23:04:00Z | `README.md`, `ROADMAP.md`, `experiments/rtc-audio/README.md`, `experiments/rtc-audio/evidence/u4-*.png`, `rust-client/docs/calls-parity-plan.md`, `rust-client/src/call_devices.rs`, `rust-client/src/desktop_call.rs`, `rust-client/src/desktop_call/channel.rs`, `rust-client/src/desktop_call/go_live.rs`, `rust-client/src/desktop_call/room_video.rs`, `rust-client/src/desktop_call/roster.rs`, `rust-client/src/desktop_call/share_audio.rs`, `rust-client/src/main.rs`, `rust-client/src/qa_layout.rs`, `rust-client/src/view.rs`, `rust-client/src/view/call_stage.rs`, `rust-client/src/view/go_live.rs`, `rust-client/src/view/voice_panel.rs`, `rust-client/src/view/voice_roster.rs`, `scripts/qa_app_sound.py`, `scripts/qa_dm_video.py`, `scripts/qa_element_video.py`, `scripts/qa_layout.py`, `scripts/qa_voice_room.py`, `scripts/qa_window_share.py` |
| U6 | Call stage polish | u6-stage | `claude/u6-stage-polish-d9765f` | working | 2026-11-28T23:55:49Z | `README.md`, `ROADMAP.md`, `experiments/rtc-audio/README.md`, `experiments/rtc-audio/evidence/own-share-stage.png`, `experiments/rtc-audio/evidence/own-share-theater.png`, `experiments/rtc-audio/evidence/u6-*.png`, `rust-client/docs/calls-parity-plan.md`, `rust-client/src/main.rs`, `rust-client/src/qa_layout.rs`, `rust-client/src/stage.rs`, `rust-client/src/view.rs`, `rust-client/src/view/call_stage.rs`, `rust-client/src/view/icons.rs`, `scripts/qa_dm_video.py`, `scripts/qa_layout.py`, `scripts/qa_room_camera.py`, `scripts/qa_room_layout.py`, `scripts/qa_voice_room.py`, `scripts/qa_window_share.py` |
| calls-c2 | Whole-system stream audio | c2-system-audio | `claude/calls-c2-system-audio-a522f8` | working | 2026-11-28T23:53:00Z | `PKGBUILD`, `README.md`, `ROADMAP.md`, `experiments/rtc-audio/README.md`, `rust-client/Cargo.toml`, `rust-client/docs/calls-parity-plan.md`, `rust-client/src/bin/untethered-system-audio.rs`, `rust-client/src/desktop_call.rs`, `rust-client/src/desktop_call/cameras.rs`, `rust-client/src/desktop_call/go_live.rs`, `rust-client/src/desktop_call/share_audio.rs`, `rust-client/src/view/go_live.rs`, `scripts/qa_element_video.py`, `scripts/qa_rtc_pcm.js`, `scripts/qa_system_audio.py` |
| calls-c3 | Group DM calls | c3-group-calls | `claude/calls-c3-group-dm-0745b2` | review | 2026-11-28T23:23:22Z | `README.md`, `ROADMAP.md`, `experiments/rtc-audio/README.md`, `experiments/rtc-audio/run_element.sh`, `rust-client/docs/calls-parity-plan.md`, `rust-client/src/desktop_call.rs`, `rust-client/src/desktop_call/channel.rs`, `rust-client/src/engine/rooms.rs`, `rust-client/src/incoming.rs`, `rust-client/src/main.rs`, `rust-client/src/rooms.rs`, `rust-client/src/view.rs`, `rust-client/src/view/incoming.rs`, `scripts/qa_group_call.py`, `scripts/test-media-interop.py` |
| calls-c4 | Call connection info | c4-connection | `claude/calls-c4-connection-e7783a` | working | 2026-11-28T23:56:18Z | `ROADMAP.md`, `experiments/rtc-audio/README.md`, `experiments/rtc-audio/evidence/c4-*.png`, `experiments/rtc-audio/run_element.sh`, `rust-client/docs/calls-parity-plan.md`, `rust-client/src/desktop_call.rs`, `rust-client/src/desktop_call/channel.rs`, `rust-client/src/desktop_call/connection.rs`, `rust-client/src/desktop_call/link.rs`, `rust-client/src/main.rs`, `rust-client/src/qa_layout.rs`, `rust-client/src/view/icons.rs`, `rust-client/src/view/voice_panel.rs`, `scripts/qa_call_quality.py`, `scripts/qa_desktop_dm.py`, `scripts/qa_layout.py`, `scripts/qa_rtc_audio.py`, `scripts/qa_rtc_link.py`, `scripts/qa_voice_room.py`, `scripts/test-media-interop.py` |
| known-gaps | Known gaps: rail folders, viewer line, member pictures, old room keys | gaps-sweep | `claude/known-gaps-sweep-9d52e0` | working | 2026-11-28T23:50:04Z | `README.md`, `ROADMAP.md`, `rust-client/src/avatars.rs`, `rust-client/src/engine/names.rs`, `rust-client/src/engine/rooms.rs`, `rust-client/src/engine/timeline.rs`, `rust-client/src/engine/upgrades.rs`, `rust-client/src/places.rs`, `rust-client/src/rail_order.rs`, `rust-client/src/view/room_people.rs`, `rust-client/src/view/server_rail.rs`, `rust-client/src/view/viewer.rs`, `rust-client/src/view/zoom.rs`, `rust-client/src/viewer.rs`, `scripts/qa_names.py`, `scripts/qa_profiles.py`, `scripts/qa_room_upgrades.py`, `scripts/qa_server_rail.py`, `scripts/qa_viewer_polish.py` |
| m11-packs | Emoji packs: channel and personal packs, animation | packs-m11 | `claude/m11-packs-206511` | review | 2026-11-28T23:35:30Z | `README.md`, `ROADMAP.md`, `rust-client/src/emotes.rs`, `rust-client/src/engine/app.rs`, `rust-client/src/engine/mod.rs`, `rust-client/src/engine/packs.rs`, `rust-client/src/engine/space_settings.rs`, `rust-client/src/main.rs`, `rust-client/src/roles.rs`, `rust-client/src/server_settings.rs`, `rust-client/src/settings.rs`, `rust-client/src/view/animated.rs`, `rust-client/src/view/autocomplete.rs`, `rust-client/src/view/emoji_picker.rs`, `rust-client/src/view/emotes.rs`, `rust-client/src/view/reaction_bar.rs`, `rust-client/src/view/rich.rs`, `rust-client/src/view/selectable.rs`, `rust-client/src/view/server_settings.rs`, `rust-client/src/view/settings_pages.rs`, `rust-client/src/view/user_settings.rs`, `scripts/qa_emotes.py`, `scripts/qa_layout.py`, `scripts/qa_server_settings.py` |
| m9-polls | Polls: stable names and editing | polls-m9 | `claude/m9-polls-ad0a7f` | review | 2026-11-28T22:57:28Z | `ROADMAP.md`, `rust-client/src/context_menu.rs`, `rust-client/src/engine/mod.rs`, `rust-client/src/engine/polls.rs`, `rust-client/src/engine/timeline.rs`, `rust-client/src/polls.rs`, `rust-client/src/view.rs`, `rust-client/src/view/context_menu.rs`, `rust-client/src/view/hover.rs`, `rust-client/src/view/polls.rs`, `scripts/qa_polls.py` |

## Done

- 2026-11-28 **ringtone-egg** Secret incoming ringtone (one in ten calls) (ringtone-egg): merged as 30b7661 and pushed to origin/main
- 2026-11-28 **fix-context-menus-qa** --context-menus fixture fails on main (u3-call-roster): merged as 1a76af2
- 2026-11-28 **timeline-drift** Scrolled-up timeline stays put as messages arrive (fix-scrollbar-drag): merged as 267bf71 (main 1a76af2)
- 2026-11-28 **fix-scrollbar-drag** Timeline scrollbar drag snaps back (fix-scrollbar-drag): merged as 267bf71 (main 1a76af2): no client bug, fixture added
- 2026-11-28 **S1** Settings pages (s1-settings): merged as d7765bf (main 1a76af2)
- 2026-11-28 **C3** Moderation history and join links (c3-moderation): merged as c0e4a6e (main 1a76af2)
- 2026-11-28 **U3** Call participant rows and user menu (u3-call-roster): merged as 19bc876 (main 1a76af2)
- 2026-11-28 **fix-dm-video** --dm-video: clear error with a release client, longer expand wait (main-session): merged as 0a09e1c
- 2026-11-28 **n7-index** Index encrypted rooms in the background for search (n7-index): merged as e49f710
- 2026-11-28 **S6** Performance budgets (s6-perf-budgets): merged as 32f1656 (main e49f710)
- 2026-11-28 **M14** Selection across messages (m14-selection): merged as ae5d0d3 (main e49f710)
- 2026-11-28 **U5** Incoming call card and desktop notification (u5-incoming-call): merged as 399ad50 (main e49f710)
- 2026-11-28 **U2** Voice & Video settings page (u2-voice-settings): merged as 1c45a60
- 2026-11-28 **M15** Profile customization (m15-profiles): merged as 8e2c625 (main 1c45a60)
- 2026-11-28 **M10** Voice messages (m10-voice-messages): merged as 07ab79e (main 1c45a60); recorder's voice_subscription renamed recorder_subscription in the U2 merge
- 2026-11-28 **C2** Roles and channel permissions (c2-roles): merged as 8efc57c (main 1c45a60)
- 2026-11-28 **fix-u1-fixtures** Retarget switch-camera and app-sound fixtures to U1's controls (u1-voice-panel): merged as 4532e28
- 2026-11-28 **N8** Server rail order and folders (n8-server-rail): merged as de46d8d
- 2026-11-28 **M13** Composer details (m13-composer): merged as cafc355 (main de46d8d)
- 2026-11-28 **C1** Server settings (c1-server-settings): merged as d0f34f4 (main de46d8d)
- 2026-11-28 **U1** Voice Connected panel and user-panel Mute/Deafen (u1-voice-panel): merged as 0d278da (main de46d8d)
- 2026-11-28 **fix-left-rooms** Rooms left elsewhere while closed stay listed (fix-room-ptt): merged as b6f46ea
- 2026-11-28 **fix-room-ptt** Fix --room-ptt: open Atrium without joining (fix-room-ptt): merged as b6f46ea
- 2026-11-28 **A2** Voice processing and input sensitivity (a2-voice): merged as f785f79 (main b6f46ea)
- 2026-11-27 **M12** Per-server nicknames and role badges (m12-names): merged as cfffeab
- 2026-11-27 **N5** Drag to reorder channels and categories (n5-order): merged as b5422a0
- 2026-11-27 **M11** Custom emoji and stickers (image packs) (main-session): merged as b6fa2b1
- 2026-11-27 **N3** Pinned messages and Matrix threads (codex-n3): merged as 3d219fe7b1b10c69e84aa7c77720d7fcbac1bec5
- 2026-11-27 **V2** Simulcast, per-tile quality, pause hidden video (v2-simulcast): merged as 7b99e29
- 2026-11-27 **N4** Presence and custom status (n4-presence): merged as 2e2da02
