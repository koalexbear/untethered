# Work board

Written by `scripts/work.py`; see AGENTS.md. Don't edit by hand.

| ID | Title | Agent | Branch | Status | Updated | Paths |
|---|---|---|---|---|---|---|
| s5-windows-updates | Package signed Windows builds with App Installer updates and upgrade QA | opencode/s5-windows-updates | `opencode/s5-windows-updates` | review | 2026-11-29T19:56:37Z | `README.md`, `ROADMAP.md`, `packaging/windows`, `rust-client/Cargo.lock`, `rust-client/Cargo.toml`, `rust-client/src/engine/session.rs`, `rust-client/src/tray/autostart.rs`, `scripts/package-windows.ps1`, `scripts/qa_windows_updates.ps1` |
| upload-image-editor | Crop, zoom and rotate upload previews across profile, banner and attachment pickers | opencode/upload-image-editor | `opencode/upload-image-editor` | working | 2026-11-29T20:04:35Z | `rust-client/src/account.rs`, `rust-client/src/engine/profile.rs`, `rust-client/src/image_editor.rs`, `rust-client/src/main.rs`, `rust-client/src/media.rs`, `rust-client/src/names.rs`, `rust-client/src/profile_fields.rs`, `rust-client/src/server_settings.rs`, `rust-client/src/view.rs`, `rust-client/src/view/discussions.rs`, `scripts/qa_emotes.py`, `scripts/qa_image_editor.py`, `scripts/qa_profiles.py`, `scripts/qa_server_settings.py` |

## Done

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
- 2026-11-29 **U4** Go Live sheet and Watch Stream (u4-go-live): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **P4** Video playback on Windows (p4-windows): merged as d8ea716 (via branch overnight), pushed to main
- 2026-11-29 **J5** Sign-in everywhere (codex-j5): merged as 35748ab; Chromium CAS sign-in and restore verified; manual MAS sign-in and matrix.org account creation passed
- 2026-11-28 **ringtone-egg** Secret incoming ringtone (one in ten calls) (ringtone-egg): merged as 30b7661 and pushed to origin/main
