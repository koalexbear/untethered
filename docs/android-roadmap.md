# Android roadmap: parity with desktop Untethered

**Daily chat first:** received media and HTTPS UnifiedPush have passed on the Pixel. Next are message actions, starting conversations, and navigation to a specific event.

**Baseline, 2026-12-04:** Android preview `0.1-dev.6` (`62e9a30`) against desktop `main` at `4411dfa`. Use Linux as the reference where desktop platforms differ, especially for calls. The target is the same things a person can do with the same Matrix account, with Untethered’s desktop look and a layout built for touch. The [desktop roadmap](../ROADMAP.md) remains the reference for desktop work; this one tracks Android.

## What works today

- **Accounts and trust:** Password and browser SSO sign-in, Keystore-protected session restoration, recovery-key verification, and seven-emoji verification in both directions. Pixel tests covered rejection as well as a match. The real matrix.org OAuth form opened; discovery and callback routing passed. A complete hosted MAS login and account creation are still open checks.
- **Everyday chat:** Existing joined rooms and DMs, room-name search, unread filters and previews, avatars, encrypted text, replies, and sending one file with a caption. A peer downloaded the original bytes. Android has a reply preview, but no jump to the quoted event; room-name search is not message search.
- **Reading:** Older history loads near the top. On the Pixel, a delayed page and a live message preserved the reading position, failure offered Retry, switching rooms discarded the pending result, and reaching the beginning stopped further requests. Restoring that exact message after a cold restart is separate work.
- **Alerts:** UnifiedPush woke a killed app process and opened the right room on an emulator with a local ntfy gateway. On the Pixel, the installed distributor supplied a non-loopback HTTP endpoint and registration was rejected. Physical-phone background delivery remains **unverified**.
- **Performance:** The optimized Pixel preview measured 7–8 ms at the 95th percentile in controlled room-list and conversation scrolls. A history test recorded zero missed deadlines across 1,055 frames. Keep these as comparison runs, not a promise for every account or phone. See the [Android guide and QA commands](android.md).

## Milestones

The `AND-` IDs below are work-board tasks. Unless a row records a verified preview, its acceptance check is open.

### 1. Make Android a daily chat client

| ID | Deliverable | Done when |
|---|---|---|
| **AND-01 · Receive media** · verified in `0.1-dev.7` | Inline thumbnails, pinch/pan viewer, Android document save and share sheet. Matrix SDK downloads and decrypts the original locally. | Pixel 10a ↔ Element Web, encrypted photo + PDF: an injected 403 offered Retry; after retry, both color samples and the row bounds matched. Pinch enlarged the photo; Back restored the same row. Both saved files matched the sender byte-for-byte; sharing opened the system chooser. |
| **AND-02 · Alerts on a real phone** · verified on the Android branch | Distributor selection, registration diagnostics, durable duplicate suppression, private notification text and room navigation. Exact-event navigation depends on AND-05. | Pixel 10a, isolated ntfy 1.25.2 distributor with `https://ntfy.sh`, Synapse and disposable sessions: a mention woke the killed app on the locked phone; replay did not update the notification. Disable/re-register retired the old endpoint. Tapping a new notification reopened the right room and displayed the mention. Revoking the device removed its pusher; the next mention produced no alert. Permission denial showed how to enable alerts. The user's existing non-HTTPS distributor was not changed. |
| **AND-03 · Message actions and composition** · core flows verified in `0.1-dev.8` | Edit, redact, react, copy text/link, contiguous message selection, mark unread and single-room forwarding. Rich text, spoilers, code, member/channel/common emoji completion, typing and `/me`, `/shrug`, `/spoiler`. Local encrypted room drafts. | Android emulator ↔ Element Web: edited an encrypted reply while preserving its parent and a separate draft, toggled a reaction, copied a three-message selection, confirmed a forward to a plain room, and restored the draft after process death. Element saw `m.mentions` only for the picked user. Spoiler reveal and confirmed deletion passed. Full emoji catalog and desktop's multi-destination forward remain follow-ups. |
| **AND-04 · Get people into conversations** | Accept/decline room, DM and space invites; start encrypted one-to-one and group DMs; join by alias or Matrix link, browse the public directory, leave, block and unblock. | Starting from accounts with no shared rooms, one starts a DM on Android, the other accepts in Element, and both exchange encrypted text. An unknown room link previews before joining; declining an invite doesn’t join it. |
| **AND-05 · Return to a message** | One event-jump path for quotes, links, search, pins and notifications. Add a fading highlight, Jump to present, new-message divider, last room/event restoration, and continuity through room upgrades. | Tap an unloaded quote and land on the exact event. Back restores the reading spot, including after process death. An inaccessible or deleted target explains why it can’t open. An upgraded room reads as one history without permitting edits in the predecessor. |

AND-01 and AND-02 can proceed independently. **Daily-chat checkpoint:** from a locked phone, open a mention, read its photo, reply, and see the reply on desktop. Keep the existing emoji-verification and history tests green.

### 2. Bring communities and conversations across

| ID | Deliverable | Done when |
|---|---|---|
| **AND-06 · Spaces and channels** | Add a space picker, ordered channels and collapsible categories, a quick switcher, space folders and last channel per space. Keep **Text** and **Voice** distinct. Offer touch controls for reorder/move. | A nested space created on desktop opens in the same order on Android. A permitted move is reflected on desktop. Opening a text channel always opens its chat. |
| **AND-07 · Threads, pins and polls** | Room pins and a thread list leading to a dedicated thread screen. Support creating, voting, changing/removing a vote and closing polls. Depends on AND-03/05. | Reply in a desktop-created thread from the phone without duplicating it in the main timeline. A pin opens the correct event. An undisclosed poll keeps results hidden until its creator ends it. |
| **AND-08 · Search and mentions** | Search messages by room, space or account with sender, channel, date and media filters. Search encrypted history locally; show coverage and indexing controls. Add a persistent direct-mentions inbox. | Find an edited encrypted message after restart without sending its search text to the homeserver. A mention opens the exact event; Back returns to the results. Indexing yields while scrolling or in a call. |
| **AND-09 · Media beyond the first file** | Multi-file staging, previews, progress, cancel/retry; Android share-in; visible crop selection and live result, including animated trim. Galleries, animation, video posters, inline audio/video and voice-note recording with waveform. | Rotate or switch rooms mid-transfer: the caption and unsent items stay with the original room; retry doesn’t resend completed items. Element plays an encrypted voice note and shows a video poster. Off-screen animation stops; leaving stops playback. |
| **AND-10 · People, settings and privacy** | Member list/cards, roles, profile editing and per-space names/pictures; presence where supported. Add themes, density and font scale, read/typing privacy, opt-in link previews for encrypted rooms, room/space alert inheritance, keywords, sounds and DND. | A desktop account preference appears on the phone; device-local settings stay local. A muted room, a mention and account DND each produce the expected result. With encrypted link previews off, displaying the message makes no preview request. |

### 3. Manage the same account and community

| ID | Deliverable | Done when |
|---|---|---|
| **AND-11 · Account lifecycle** | Complete hosted MAS sign-in and supported registration, show sessions and backup health, set up/change/reset recovery, revoke a device and sign out everywhere. Keep destructive actions explicit. | On a disposable MAS account, create and verify a new session, restore encrypted history on a second device, then revoke just that device. Separately test cancelling and confirming sign-out everywhere. |
| **AND-12 · Rooms, permissions and moderation** | Create spaces and text/voice channels; edit name, topic, artwork, hierarchy and aliases. Support roles, channel overrides, read-only rooms, invite/revoke, kick/ban/unban, reports and audit history. | An admin creates a read-only channel and a moderator changes one permission without overwriting another admin’s change. An ordinary member can read but cannot post or moderate. Element sees the changes; reporting encrypted content sends the reason, not the decrypted body. |
| **AND-13 · Expression and customization** | Personal, room and space emoji/sticker packs, animated avatars, role colors, profile banners/bios and server banners. Reuse desktop’s Matrix event names, fallback text and capability checks. | A pack edited on desktop is usable on Android in the correct rooms; an Android edit preserves other pack entries. A client without image-pack support still gets readable text. |

### 4. Calls and sharing — use Linux as the interoperability target

This track needs a verified Matrix device, a call-enabled homeserver and LiveKit. Start foreground audio once those exist; incoming calls after process death also depend on AND-02. Treat calling as experimental until the phone passes these checks.

| ID | Deliverable | Done when |
|---|---|---|
| **AND-14 · Voice calls** | Encrypted DM calls, answer/decline/hang up, mute/deafen, speaker/earpiece/Bluetooth routing, audio focus, foreground call notification and network recovery. | Call Android ↔ Linux and Android ↔ Element in both directions, including a TURN-only run. Lock the phone, switch audio route, interrupt the network and reconnect. Decline never opens the mic; hang-up releases it. |
| **AND-15 · Voice channels and quiet text-room calls** | Group-DM ringing, dedicated voice channels, speaking indicators and participant controls. A text room with active MatrixRTC shows **Join**; starting voice there is quiet. A compact call bar keeps chat usable. | In a three-device room, reading text never joins or rings anyone. Participants can explicitly join, chat and leave independently. Test a separate ringing group DM, including decline on one device and answer on another. |
| **AND-16 · Camera, streams and annotations** | Camera switching, participant tiles, local volume/video controls, opt-in Watch Stream, screen sharing via Android’s consent UI, supported playback audio, stream quality and connection diagnostics. Add touch pings, drawing and personal annotation controls. | Watch a Linux share, then share from the phone to desktop. Rotate, background, stop capture from Android, and lose/rejoin the network. Test annotations on the intended stream; confirm no capture survives stop. Show unsupported audio/quality options as unavailable. |

### 5. Release and maintain parity

**AND-17 · Publish an upgradable Android build.** Choose the distribution channel and signing-key owner; today’s sideloadable preview uses the local debug key. Decide how preview users migrate **before** distributing an APK with a different signature: a different key alone cannot update the existing install. Test a signed release-to-release upgrade with an existing verified encrypted session, archived history and push registration. Include a clean install and a low-storage failure. A successful Gradle build alone does not close this item.

## What parity means on a phone

- **Same product, different controls.** Use desktop colors, grouping and hierarchy. A picker replaces the permanent server rail; threads and details get their own screens; long-press and accessible buttons replace hover/right-click. Use system Back, the photo/document pickers, notification channels and large touch targets. Keep drafts and reading position when moving between screens.
- **Translate desktop-only behavior explicitly.** Tray → notifications and ongoing-call controls; pop-out video → picture-in-picture where available; global push-to-talk → an in-call hold control. Linux portals, arbitrary per-app audio capture, global keyboard hooks and the [Linux local-control API](local-control.md) are not Android parity requirements. Use the platform’s supported capture scope and permissions.
- **Keep a measurable release bar.** For each row, record the preview version, device/OS, peer client and a reproducible pass/fail check. Use disposable accounts and the optimized build. Re-run [scrolling](../android/qa_scroll.py), [history](../android/qa_history.py) and [emoji verification](../android/qa_emoji.py) when affected. Compare frame times and missed deadlines on the same Pixel workload, including encrypted catch-up; check TalkBack, large text, rotation, process death and denied permissions on changed screens. Add a lower-end supported handset before declaring release parity.

**Desktop references:** [Messaging and search](messaging.md) · [Files and media](files-and-media.md) · [Rooms and spaces](rooms-and-spaces.md) · [Settings and alerts](settings-and-alerts.md) · [Linux calls at the reference revision](https://github.com/koalexbear/untethered/blob/4411dfa/docs/calls.md).
