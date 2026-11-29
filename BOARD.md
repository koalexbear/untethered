# Work board

Written by `scripts/work.py`; see AGENTS.md. Don't edit by hand.

| ID | Title | Agent | Branch | Status | Updated | Paths |
|---|---|---|---|---|---|---|
| m10-windows-voice | M10: record and send voice messages on Windows | opencode/m10-windows-voice | `opencode/m10-windows-voice` | review | 2026-11-29T16:29:19Z | `README.md`, `ROADMAP.md`, `rust-client/Cargo.lock`, `rust-client/Cargo.toml`, `rust-client/src/engine/app.rs`, `rust-client/src/main.rs`, `rust-client/src/player.rs`, `rust-client/src/view/voice_message.rs`, `rust-client/src/voice_message`, `rust-client/src/voice_message.rs`, `scripts/qa_windows_voice_messages.py` |
| notification-targets | Open the notified message or call when a Linux desktop popup is clicked | opencode/notification-targets | `opencode/notification-targets` | working | 2026-11-29T16:31:28Z | `rust-client/Cargo.lock`, `rust-client/Cargo.toml`, `rust-client/src/incoming.rs`, `rust-client/src/main.rs`, `rust-client/src/notifications.rs`, `rust-client/src/notifications/activation.rs`, `rust-client/src/notifications/desktop.rs`, `scripts/qa_notification_click.py` |

## Done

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
- 2026-11-29 **U4** Go Live sheet and Watch Stream (u4-go-live): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **P4** Video playback on Windows (p4-windows): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **J5** Sign-in everywhere (codex-j5): merged as 35748ab; Chromium CAS sign-in and restore verified; manual MAS sign-in and matrix.org account creation passed
- 2026-11-28 **ringtone-egg** Secret incoming ringtone (one in ten calls) (ringtone-egg): merged as 30b7661 and pushed to origin/main
- 2026-11-28 **fix-context-menus-qa** --context-menus fixture fails on main (u3-call-roster): merged as 1a76af2
- 2026-11-28 **timeline-drift** Scrolled-up timeline stays put as messages arrive (fix-scrollbar-drag): merged as 267bf71 (main 1a76af2)
