# Work board

Written by `scripts/work.py`; see AGENTS.md. Don't edit by hand.

| ID | Title | Agent | Branch | Status | Updated | Paths |
|---|---|---|---|---|---|---|
| calls-c5 | Popout stream window | c5-popout | `claude/calls-c5-popout` | review | 2026-11-29T01:30:18Z | `README.md`, `ROADMAP.md`, `experiments/rtc-audio/README.md`, `rust-client/docs/calls-parity-plan.md`, `rust-client/src/desktop_call/room_video.rs`, `rust-client/src/main.rs`, `rust-client/src/popout.rs`, `rust-client/src/qa_layout.rs`, `rust-client/src/stage.rs`, `rust-client/src/tray.rs`, `rust-client/src/view.rs`, `rust-client/src/view/call_stage.rs`, `rust-client/src/view/icons.rs`, `rust-client/src/view/popout.rs`, `rust-client/src/view/video_frame.rs`, `scripts/qa_layout.py`, `scripts/qa_tray.py`, `scripts/qa_window_share.py` |
| fix-read-state-qa | qa_read_state.py waits for a name S1 retired | fix-read-state-qa | `claude/fix-read-state-qa` | review | 2026-11-29T02:00:30Z | `rust-client/docs/matrix-sdk-migration.md`, `scripts/qa_read_state.py`, `scripts/replies-element.md` |
| fixture-sweep | Fixtures that rotted under N4, N7 and S1 | fixture-sweep | `claude/fixture-sweep` | review | 2026-11-29T02:58:47Z | `rust-client/src/engine/app.rs`, `rust-client/src/engine/mod.rs`, `rust-client/src/engine/search.rs`, `rust-client/src/mentions.rs`, `rust-client/src/view/presence.rs`, `scripts/mentions-inbox.md`, `scripts/qa_account_dnd.py`, `scripts/qa_mentions_inbox.py`, `scripts/qa_replies.py`, `scripts/qa_room_search.py`, `scripts/qa_typing.py`, `scripts/qa_ui.py`, `scripts/room-alerts.md`, `scripts/room-search.md` |
| keybinds | Rebindable shortcuts, global mute and deafen | keybinds | `claude/keybinds` | review | 2026-11-29T01:19:14Z | `README.md`, `ROADMAP.md`, `experiments/rtc-audio/README.md`, `experiments/rtc-audio/run_element.sh`, `rust-client/docs/calls-parity-plan.md`, `rust-client/src/call_settings.rs`, `rust-client/src/hotkeys`, `rust-client/src/hotkeys.rs`, `rust-client/src/keybinds.rs`, `rust-client/src/main.rs`, `rust-client/src/qa_layout.rs`, `rust-client/src/settings.rs`, `rust-client/src/shortcuts.rs`, `rust-client/src/view/autocomplete.rs`, `rust-client/src/view/settings_pages.rs`, `rust-client/src/view/shortcuts.rs`, `rust-client/src/view/switcher.rs`, `rust-client/src/view/user_settings.rs`, `scripts/qa_keybinds.py`, `scripts/qa_layout.py`, `scripts/qa_ptt_decoy.py`, `scripts/qa_room_ptt.py`, `scripts/qa_settings.py`, `scripts/qa_voice_room.py` |
| known-gaps | Known gaps: rail folders, viewer line, member pictures, old room keys | gaps-sweep | `claude/known-gaps-sweep-9d52e0` | review | 2026-11-29T00:21:46Z | `README.md`, `ROADMAP.md`, `rust-client/src/avatars.rs`, `rust-client/src/engine/live_test.rs`, `rust-client/src/engine/mod.rs`, `rust-client/src/engine/names.rs`, `rust-client/src/engine/rooms.rs`, `rust-client/src/engine/timeline.rs`, `rust-client/src/engine/upgrades.rs`, `rust-client/src/places.rs`, `rust-client/src/rail_order.rs`, `rust-client/src/rooms/engine.rs`, `rust-client/src/view/gallery.rs`, `rust-client/src/view/profile_fields.rs`, `rust-client/src/view/room_people.rs`, `rust-client/src/view/server_rail.rs`, `rust-client/src/view/viewer.rs`, `rust-client/src/view/zoom.rs`, `rust-client/src/viewer.rs`, `scripts/qa_names.py`, `scripts/qa_profiles.py`, `scripts/qa_room_upgrades.py`, `scripts/qa_server_rail.py`, `scripts/qa_viewer_polish.py` |
| m11-packs | Emoji packs: channel and personal packs, animation | packs-m11 | `claude/m11-packs-206511` | review | 2026-11-28T23:35:30Z | `README.md`, `ROADMAP.md`, `rust-client/src/emotes.rs`, `rust-client/src/engine/app.rs`, `rust-client/src/engine/mod.rs`, `rust-client/src/engine/packs.rs`, `rust-client/src/engine/space_settings.rs`, `rust-client/src/main.rs`, `rust-client/src/roles.rs`, `rust-client/src/server_settings.rs`, `rust-client/src/settings.rs`, `rust-client/src/view/animated.rs`, `rust-client/src/view/autocomplete.rs`, `rust-client/src/view/emoji_picker.rs`, `rust-client/src/view/emotes.rs`, `rust-client/src/view/reaction_bar.rs`, `rust-client/src/view/rich.rs`, `rust-client/src/view/selectable.rs`, `rust-client/src/view/server_settings.rs`, `rust-client/src/view/settings_pages.rs`, `rust-client/src/view/user_settings.rs`, `scripts/qa_emotes.py`, `scripts/qa_layout.py`, `scripts/qa_server_settings.py` |
| m9-polls | Polls: stable names and editing | polls-m9 | `claude/m9-polls-ad0a7f` | review | 2026-11-28T22:57:28Z | `ROADMAP.md`, `rust-client/src/context_menu.rs`, `rust-client/src/engine/mod.rs`, `rust-client/src/engine/polls.rs`, `rust-client/src/engine/timeline.rs`, `rust-client/src/polls.rs`, `rust-client/src/view.rs`, `rust-client/src/view/context_menu.rs`, `rust-client/src/view/hover.rs`, `rust-client/src/view/polls.rs`, `scripts/qa_polls.py` |
| msc-drafts | MSC drafts for Untethered's own formats | msc-drafts | `claude/msc-drafts` | review | 2026-11-29T01:49:30Z | `ROADMAP.md`, `rust-client/docs/msc` |
| rnnoise | Strong noise suppression (RNNoise) | rnnoise | `claude/rnnoise` | review | 2026-11-29T01:21:50Z | `PKGBUILD`, `README.md`, `ROADMAP.md`, `experiments/rtc-audio/README.md`, `rust-client/Cargo.lock`, `rust-client/Cargo.toml`, `rust-client/docs/calls-parity-plan.md`, `rust-client/licenses/nnnoiseless`, `rust-client/src/call_settings.rs`, `rust-client/src/desktop_call/audio.rs`, `rust-client/src/desktop_call/voice.rs`, `rust-client/src/view/settings_pages.rs`, `rust-client/src/view/user_settings.rs`, `rust-client/src/view/voice_panel.rs`, `rust-client/src/view/voice_settings.rs`, `scripts/qa_call_quality.py`, `scripts/qa_layout.py`, `scripts/qa_voice_processing.py` |
| themes | App themes: Dark, Light, Ash, Onyx | themes | `claude/themes` | review | 2026-11-29T02:52:08Z | `README.md`, `ROADMAP.md`, `rust-client/src/highlight.rs`, `rust-client/src/lib.rs`, `rust-client/src/main.rs`, `rust-client/src/palette.rs`, `rust-client/src/settings.rs`, `rust-client/src/view`, `rust-client/src/view.rs`, `scripts/qa_server_settings.py`, `scripts/qa_themes.py` |
| web-search-index | Browser test for encrypted search indexing | web-search-index | `claude/web-search-index` | review | 2026-11-29T02:07:20Z | `README.md`, `ROADMAP.md`, `rust-client/src/engine/search_index*`, `scripts/qa_search_index.py`, `scripts/qa_search_index_web.py` |

## Done

- 2026-11-29 **calls-c4** Call connection info (c4-connection): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **calls-c3** Group DM calls (c3-group-calls): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **calls-c2** Whole-system stream audio (c2-system-audio): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **calls-c1** Hardware video encoding and codec (c1-encoding): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **U6** Call stage polish (u6-stage): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **U4** Go Live sheet and Watch Stream (u4-go-live): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **P4** Video playback on Windows (p4-windows): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **J5** Sign-in everywhere (codex-j5): merged as 35748ab; Chromium CAS sign-in and restore verified; manual MAS sign-in and matrix.org account creation passed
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
