# Work board

Written by `scripts/work.py`; see AGENTS.md. Don't edit by hand.

| ID | Title | Agent | Branch | Status | Updated | Paths |
|---|---|---|---|---|---|---|
| edit-focus | Up-to-edit puts the cursor at the end; closing the edit box refocuses the composer | edit-focus | `claude/edit-focus` | working | 2026-11-30T12:10:52Z | `docs/messaging.md`, `rust-client/src/composer.rs`, `rust-client/src/edits.rs`, `rust-client/src/engine/live_test.rs`, `rust-client/src/main.rs`, `scripts/qa_edit_focus*.py` |
| fix-tray-focus | Tray click raises the open window in place instead of reopening it | tray-focus | `claude/tray-focus` | working | 2026-11-30T12:00:03Z | `docs/settings-and-alerts.md`, `rust-client/src/activation.rs`, `rust-client/src/lib.rs`, `rust-client/src/main.rs`, `rust-client/src/notifications.rs`, `rust-client/src/notifications/activation.rs`, `rust-client/src/tray.rs`, `rust-client/src/tray/*`, `scripts/qa_tray.py`, `scripts/tray.md` |
| fix-voice-roster-blink | Voice channel participants vanish and come back without anyone leaving | voice-roster-blink | `claude/voice-roster-blink` | review | 2026-11-30T12:06:59Z | `experiments/rtc-audio/README.md`, `experiments/rtc-audio/run_element.sh`, `rust-client/src/desktop_call/recovery.rs`, `rust-client/src/engine/rooms.rs`, `rust-client/src/rooms.rs`, `rust-client/src/rooms/engine.rs`, `rust-client/src/rtc_membership.rs`, `rust-client/src/view/voice_roster.rs`, `scripts/qa_desktop_dm.py`, `scripts/qa_voice_roster.py`, `scripts/test-media-interop.py` |
| jump-in-timeline | Jump to a message in the live timeline instead of a focused view | jump-in-timeline | `claude/jump-in-timeline` | working | 2026-11-30T12:13:25Z | `docs/messaging.md`, `rust-client/docs/matrix-sdk-migration.md`, `rust-client/src/account.rs`, `rust-client/src/community.rs`, `rust-client/src/context_menu.rs`, `rust-client/src/edits.rs`, `rust-client/src/engine/app.rs`, `rust-client/src/engine/live_test.rs`, `rust-client/src/engine/messaging.rs`, `rust-client/src/engine/mod.rs`, `rust-client/src/inline.rs`, `rust-client/src/invites.rs`, `rust-client/src/link_previews.rs`, `rust-client/src/main.rs`, `rust-client/src/mentions.rs`, `rust-client/src/notifications.rs`, `rust-client/src/paging.rs`, `rust-client/src/palette.rs`, `rust-client/src/places.rs`, `rust-client/src/reading.rs`, `rust-client/src/replies.rs`, `rust-client/src/search.rs`, `rust-client/src/search/bookmark.rs`, `rust-client/src/tray.rs`, `rust-client/src/upgrades.rs`, `rust-client/src/view.rs`, `rust-client/src/view/jump.rs`, `rust-client/src/view/room_search.rs`, `scripts/qa_jump*.py`, `scripts/qa_notification_click.py`, `scripts/qa_replies.py`, `scripts/qa_room_search.py`, `scripts/qa_space_search.py`, `scripts/replies-element.md`, `scripts/room-search.md` |
| viewer-context-menu | Right-click menu for the media shown in the viewer | viewer-context-menu | `claude/viewer-context-menu` | review | 2026-11-30T11:44:24Z | `docs/files-and-media.md`, `docs/messaging.md`, `rust-client/src/context_menu.rs`, `rust-client/src/view/context_menu.rs`, `rust-client/src/view/viewer.rs`, `rust-client/src/viewer.rs`, `scripts/qa_context_menus.py` |

## Done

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
- 2026-11-29 **m9-polls** Polls: stable names and editing (polls-m9): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **m11-packs** Emoji packs: channel and personal packs, animation (packs-m11): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **known-gaps** Known gaps: rail folders, viewer line, member pictures, old room keys (gaps-sweep): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **keybinds** Rebindable shortcuts, global mute and deafen (keybinds): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **fixture-sweep** Fixtures that rotted under N4, N7 and S1 (fixture-sweep): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **fix-read-state-qa** qa_read_state.py waits for a name S1 retired (fix-read-state-qa): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **calls-c5** Popout stream window (c5-popout): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **calls-c4** Call connection info (c4-connection): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **calls-c3** Group DM calls (c3-group-calls): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **calls-c2** Whole-system stream audio (c2-system-audio): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **calls-c1** Hardware video encoding and codec (c1-encoding): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **U6** Call stage polish (u6-stage): merged as d8ea716 (via branch overnight), pushed to main
