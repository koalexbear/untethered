# CALL-01: native encrypted audio probe

This standalone crate tests the media path alongside the Linux desktop client.
The interoperability tests use **one Rust participant and one
unmodified Element Call widget**. The older two-Rust-peer test remains useful
for diagnosing transport problems independently of Matrix.

## Replay the Linux desktop DM call

Build the actual Iced app with `cargo build --locked -j2 --manifest-path
rust-client/Cargo.toml`, then run `sh experiments/rtc-audio/run_element.sh
--desktop-dm` with the environment variables shown below. In addition to
the common requirements, install Xvfb, xdpyinfo, xdotool, ImageMagick,
Tesseract, and PulseAudio (`pulseaudio`, `pacat`, and `pactl`). The test starts
a private X display and a private audio server with two null sinks. It clicks
**Voice call** in a live encrypted DM in Untethered, waits for Element's
incoming-call toast and ringtone, then accepts. It checks the 480 Hz desktop
mic at Element and the 960 Hz Element mic at the desktop speaker monitor,
checks both GCM publications at the SFU, waits for the desktop to renew its
membership (every 36-40 s, moving its expiry five minutes past the renewal),
confirms continuing audio, then clicks the desktop **Disconnect**.
It requires an empty remote call roster and no remaining desktop audio
streams. Neither test client needs physical audio hardware.

For the reverse direction, use `sh experiments/rtc-audio/run_element.sh
--incoming-dm` with the same setup. Element originates two distinct calls.
On the first, the desktop speaker monitor must detect the 440/620 Hz ringtone;
**Decline** must reach Element as an encrypted event referencing that exact
invite. A PulseAudio event subscription checks that no microphone stream
was created, even transiently. On the second, Iced **Accept** must open one
microphone; both distinct tones and both GCM publications are checked again.
Hanging up from Element must empty its roster and release both desktop streams.
Before the first call Element sets its display name to *Marlow Quill*: each
ring's card (`incoming-card` in the control map) must name the caller by it,
not by MXID, and OCR of the card must read it too, while the DM's header strip
says **Calling…** (`call-strip`, state `ringing`).

Before the desktop answers the second call, the fixture waits for Element's
microphone at LiveKit. Element Call (Element Web 1.12.35) sometimes joins
without publishing it: when its call view starts before the browser lists the
devices, it disables the microphone and never publishes it, although its switch
reads on. The fixture then switches it off and on and says so.

### Verify a caller without a microphone

`sh experiments/rtc-audio/run_element.sh --muted-peer` runs the same flow, but
Element's second call starts without a microphone (the fixture hides its audio
inputs), so Element joins without an audio track. After **Accept** the desktop's
Voice Connected panel must read **Voice Connected**, not **Connecting**, with a silent speaker
while Element still decodes the desktop's 480 Hz. Once Element gets a
microphone and switches it on, the desktop must play its 960 Hz; muting and
unmuting Element mid-call must neither leave **Voice Connected** nor reopen the
desktop's microphone stream.

### Verify answering on another device

Run `sh experiments/rtc-audio/run_element.sh --multi-device-ring` with the
same environment as `--incoming-dm`. The recipient has two independent
Linux devices on the same Matrix account. The second signs in and verifies
in its own Iced window. Each uses a separate X display, gomuks profile and
PulseAudio server. Element makes two encrypted DM calls.

* Both desktops must show **Accept**/**Decline** and play the 440/620 Hz
  ringtone. Decline the first call on the second desktop. Element must
  receive exactly one encrypted decline referencing that invite; the first
  desktop must stop ringing and show **Call declined on another device**.
* Accept the second call on the first desktop. Its partner must show
  **Call answered on another device**, remove the controls, close the
  ringtone stream and produce at least 600 ms of silence before the
  invite expires. An audio-server event subscription checks that it never
  opened a microphone, even briefly. Element’s membership list and the
  LiveKit GCM publication identities must include only the caller and the
  answering device; the test also measures decrypted 480/960 Hz audio and
  checks that hangup releases the streams.

Recorded Linux run: `DETZYHHXKF` and `MDHRJJGYTA` were distinct verified
devices of one recipient. The second device declined the first invite;
the first answered the next. Silence, closed playback and the outcome on
the non-answering device were verified 1.5 s after the click, with 87.3 s
remaining on the invite. No second decline appeared when that call ended.

### Verify the call notification

`sh experiments/rtc-audio/run_element.sh --ring-notification` (plus
`DUNST`, the QA Dunst executable) runs `--incoming-dm` with a private Dunst
owning `org.freedesktop.Notifications` on the desktop's session bus, and
gives focus to another window before each ring. Each ring must show one
notification reading *Marlow Quill* and *Incoming voice call*. The first is
declined from Dunst's context menu (its `decline` action): Element must
receive the encrypted decline for that invite with no microphone stream
created, and the notification must close. The second is accepted from it,
which opens the window anew (as the tray's Answer does) and the call
connects as above. Add `--dnd-ring`: turning Do Not Disturb on during the
first ring takes its notification down, and the second ring, under DND,
sends none (no `Notify` call) while its card still answers.

### Verify DM video

With the Linux portal camera test prerequisites below, run
`sh experiments/rtc-audio/run_element.sh --dm-video`. Two independent KWin
desktops, PipeWire camera portals, synthetic cameras and verified Matrix users
exercise an encrypted DM. Neither desktop opens a camera before answer.
The caller requests video, the callee accepts with their camera off, and
then starts their own camera separately.

The test checks four GCM tracks at LiveKit, observes changing and distinct
camera pixels on both screens, and measures the decoded 410/670 Hz audio.
It swaps the self-preview and remote tile, then opens a second encrypted
room during the call. Remote video changes in the sidebar dock;
hiding and restoring it preserves both camera readers and all four track IDs.
The test types a draft in the second room, returns to the full DM stage, then
sends the preserved draft. The peer's gomuks database confirms it decrypted
in the second room only. With that room still open, stopping the peer camera
clears the picture while audio continues; hanging up releases both capture
processes and all tracks. This test
covers native Linux peers with portal cameras, not a physical webcam or
Element video interoperability.

### Verify video with Element

See also [the call-stage test](#verify-the-call-stage) for screen sharing
in both directions during a video call.

Use the Linux DM video test environment plus the extracted Element Web
distribution (`ELEMENT_WEB_DIR`). Run each direction with fresh devices:

```sh
sh experiments/rtc-audio/run_element.sh --element-video
sh experiments/rtc-audio/run_element.sh --element-video --incoming-dm
```

Untethered uses a Camera-portal-authorized PipeWire source on a private KWin
desktop. Element Web 1.12.35 runs its bundled Element Call widget in Chromium
with a different Y4M camera pattern. Each test checks the rendered remote
image on **both** screens, not a local preview or a published-track flag.
In both directions, two source patterns appeared at 982 pixels wide in
Element and 498 pixels wide in Untethered. LiveKit reported GCM on both
cameras and both microphones. Element measured the native 410 Hz mic on its
inbound audio track and Linux measured the 670 Hz return tone at its speaker.

With `--incoming-dm` the desktop answers Element's video call with the
card's **Accept with video**, which publishes its camera with the answer;
only the Camera portal's grant follows.

Turning off the Element camera must remove its stale picture in Untethered
and show **No incoming video** while the native camera stays on. Turning it
back on must deliver fresh video with the original microphones. Stopping the
native camera must release its capture process, and hangup must empty the
MatrixRTC roster and release the media tracks.

### Verify the call stage

```sh
sh experiments/rtc-audio/run_element.sh --dm-window
sh experiments/rtc-audio/run_element.sh --element-video --dm-window
```

Use the DM video environment above. For Element, put `Xvfb` on `PATH`:
Chromium runs on its own private display and captures a fixture tab through
Element's **Share screen** button. Neither client captures the host desktop.

Both cameras and both microphones start first. Cancelling the KDE chooser
must leave them alone; selecting **Prism** adds a fifth GCM track. Both the
sharer and the recipient must render the selected content. The sharer clicks
a different participant, changes Prism, reselects **Your screen** and enters
**Theater**, then **Full Screen** from the share tile's hover toolbar (calls
plan U6): KWin must report the window covering the whole virtual output, the
tile must cover at least 90 % of the screenshot and follow Prism as it
changes to the board and back, and **Esc** must give the window its earlier
geometry back. The recipient continues to see Prism, and fresh audio travels in
both directions. Stopping the share closes its portal grant and reader,
while the call keeps its original four camera and microphone publications.
During the Element run, the native side sends two independent apps through
one private output sink. Selecting **Prism** under **Audio** in **Stream
settings** must deliver its 730→830 Hz
signal on an additional GCM screen-share audio track. Element separately
decodes the 410 Hz microphone and checks for the unselected app’s 1030 Hz
signal on all inbound audio tracks. The test stops app audio, restarts it,
exits the selected app, and deliberately selects its replacement. Neither
source disappearance nor window stop may fall back to recording the sink.

Then **Entire system** in Stream settings (calls plan C2,
`scripts/qa_system_audio.py`) replaces Prism's track with the whole
system's sound. Element must hear Prism's 730 Hz and Decoy's 1030 Hz together
on one GCM track and never its own 670 Hz microphone, which the desktop is
playing on its call stream meanwhile (the speaker check runs alongside).
`pw-dump` in the private audio PipeWire must show one
`untethered-system-audio-<pid>` virtual sink (`Audio/Sink/Internal`, absent
from `pactl`'s sinks) linked to both apps and to the microphone feeder, but
not to Untethered's stream. A third app (1230 Hz) started mid-share must be
linked and heard, then unlinked and silent once it stops. As a control, an
app playing 670 Hz at the level Element's voice has in our speaker (~900 PCM
peak) must register on the track, so an echo of the call would have been
caught: present means above −50 dB in ten consecutive 100 ms windows, absent
below −55 dB (measured: tones −27 to −33 dB, Opus's noise at 670 Hz up to
−59 dB, the control −48 to −45 dB). Switching to Prism
and back keeps the window share and its portal session, and the switch to
Prism removes the virtual sink; stopping the share leaves no virtual sink,
link or recorder. Entire system needs PipeWire, so this run uses
PipeWire-Pulse unless told otherwise, and the client's helper reaches it
through `UNTETHERED_SYSTEM_AUDIO_REMOTE`. Check directly with either native
audio server (PulseAudio skips the Entire system steps):

```sh
sh experiments/rtc-audio/run_element.sh --element-video --dm-window
RTC_QA_AUDIO_SERVER=pulseaudio sh experiments/rtc-audio/run_element.sh --element-video --dm-window --incoming-dm
```

Build `untethered-system-audio` beside the tested client (`cargo build`
builds both) or Entire system reports the helper missing.
[Stream settings with Entire system](evidence/c2-entire-system.png).

Element also shares a changing browser tab with audio back to Untethered.
The tab plays 1030 Hz independently of the 670 Hz Element microphone. The
native speaker must reproduce both through its one playback stream, then only
the microphone when **Play shared audio** is unchecked. With the tab changed to 830 Hz, **Deafen** and
**Undeafen** must preserve that choice. Re-enabling share playback must recover
the new tab tone. Stopping the share must keep that playback stream for the
microphone and return the stage to the peer's camera without replacing the microphone tracks.
Chromium and Untethered use separate private PulseAudio servers; sound cannot
reach the listener through a local desktop loopback.

The [normal stage](evidence/own-share-stage.png) and [theater view](evidence/own-share-theater.png)
are screenshots of the running client. Set `RTC_QA_SCREENSHOTS` to an output
directory to save new screenshots of the shared test board.

### Verify live camera switching


Build both Linux binaries (`cargo build --locked --manifest-path rust-client/Cargo.toml`)
and run the following in the Element video test environment:

```sh
sh experiments/rtc-audio/run_element.sh --switch-camera
sh experiments/rtc-audio/run_element.sh --switch-camera --incoming-dm
```

The desktop enumerates camera nodes using a
small companion process with a portal-granted FD, independently of
libwebrtc’s private PipeWire symbols. The packaged helper lives alongside
gomuks under `/usr/lib/untethered`; the dev launcher builds it automatically.

The fixture adds a second virtual camera after the first has begun
publishing. During one encrypted call, it selects **Cobalt**, then **Amber**
in the camera list of the **Voice & Video** settings page. At both selections the private PipeWire graph
must show only the selected camera linked, Element's remote tile and
Untethered's self-preview must both show the new changing pattern, and the
same four GCM camera/microphone publication IDs must remain active. Withdrawing
the selected Cobalt source must remove only that camera publication and leave
no capture link. Selecting Amber while off must not start capture until
the camera button (**Start camera**); the same call then resumes video with both microphones
still carrying audio. These are virtual-camera measurements, not hardware QA.

### Verify three-person voice rooms

Build the Linux desktop and use the same desktop test requirements above:

```sh
LIVEKIT_SERVER=/path/to/livekit-server LK_JWT_SERVICE=/path/to/lk-jwt-service \
  PYTHON=/path/to/qa/venv/bin/python sh experiments/rtc-audio/run_element.sh --voice-room
```

This test starts three Untethered processes with different verified accounts,
separate displays and dedicated virtual microphones/speaker monitors. It
clicks **Join voice** in the encrypted *Atrium* call room. The first two must
exchange audio before the third joins. With all three present, every speaker
must contain the other two frequencies and exclude its own for twelve
consecutive 100 ms windows. The test checks one mixed playback stream per
client, three GCM microphone publications, the names under the channel, and
the room history (no non-state timeline messages, including encrypted rings).
Clara mutes in her user panel before she joins: the SFU must report her
microphone muted in every sample from the first one that shows it, Alice and
Bruno must hear only each other, and her client must open no capture stream
until she unmutes, while all three rosters show her red MicOff. With all
three mics active, the test right-clicks Bruno and Clara in Alice’s roster
and drives **User Volume** in their menus. It measures each sender’s frequency at every receiver’s
speaker monitor for twelve fresh 100 ms windows per setting. At 25%, only
Bruno’s tone at Alice should drop to one quarter of baseline. Boosting Clara
to 150% on Alice must leave Bruno there at 25% and both other listeners
unchanged. **Mute** in Bruno's menu must silence only him for Alice, and
unticking it must give back his 25%. Setting Bruno to zero must silence only
him for Alice; ctrl-click on the slider must restore the baseline mix. The
three GCM microphone track IDs must survive.

It then feeds one microphone at a time, with silence between speakers. On
each of the three rendered sidebars, the green speaking ring must surround the
correct person’s avatar in the voice roster and disappear during silence (the
test samples the pixels around each avatar, found through the control map),
while the participants and microphone track IDs stay the same. An overlapping
pair must show two rings; when only one falls silent the other ring must
remain. Muting the remaining speaker while her test input is still loud must
show her red MicOff on all three rosters within a second and clear the last
ring, and unmuting must restore it. When Bruno deafens, all three rosters must show his red
HeadphonesOff (told between Untethered clients in a LiveKit data packet) and
MicOff, both gone when he undeafens. Each step checks the tones
received by all three clients.
After one leaves, the remaining two must exchange newly injected tones on
their original participant and track IDs. Final leave must clear call
memberships and release all capture/playback streams.

Every call fixture starts its clients from a saved `voice.json` with voice
processing off and the gate at −70 dB, below the test tones
(`scripts/qa_events.py`, `RAW_VOICE`; set `QA_VOICE` to a JSON object to run
with other settings, `'{}'` for the defaults). The fixtures measure routes
with steady tones, which is what processing removes: noise suppression holds
a steady tone about 13 dB down, a loud steady tone from the far end makes the
echo canceller suppress the near end even with no echo path between them, and
the automatic gate learns any steady sound as noise.

### Verify group DM calls

```sh
LIVEKIT_SERVER=/path/to/livekit-server LK_JWT_SERVICE=/path/to/lk-jwt-service \
  PYTHON=/path/to/qa/venv/bin/python sh experiments/rtc-audio/run_element.sh --group-dm
```

Three debug Linux clients (`UNTETHERED_QA_CLIENT`: the test reads each
client's log of decrypted rings and declines) share an encrypted group DM,
*Huddle*, created as **New message** creates one and listed in each account's
`m.direct` under the other two (`scripts/qa_group_call.py`). Alice clicks
**Start Voice Call** in its header. Bruno and Clara must both show the
incoming call card naming Alice and Huddle, from a single ring whose content
is what Element Web sends for a DM call: `notification_type` "ring",
`m.mentions` `{"user_ids": [], "room": true}`, `m.call.intent` "audio".
Alice's strip says **Calling…** and her panel **Ringing**. Clara declines:
her card closes and her MSC4310 decline goes out, while Bruno keeps ringing
and Alice keeps calling. Bruno accepts. Alice and Bruno must hear each
other's tone for twelve consecutive 100 ms windows, with two GCM microphones
at the SFU, while Clara's speaker stays silent and her client holds no call
streams. Every sidebar lists Alice and Bruno under Huddle, and Alice's stage
(**GROUP CALL**) has their two tiles. Clara's header offers **Join call**;
she joins without a second ring, Alice's and Bruno's tracks stay the same,
and each client must hear the other two tones. When Clara leaves, the other
two keep talking (fresh tones) and her header offers **Join call** again;
once everyone has left, no memberships, call streams or **Join call**
remain.

`--group-dm element` checks the same ring with Element Web (set
`ELEMENT_WEB_DIR`): Alice's Linux desktop calls a group DM of Alice, Bob in
Element and Carol, an account that never answers. Bob's Element must show its
incoming voice call toast for Huddle and play its ringtone, from our
encrypted ring alone (`m.mentions.room`, with Alice's room-mention power).
Bob joins from the toast; Element must decode the desktop's 410 Hz on one of
its receivers (`qaAudioMix`) and the desktop's speaker Element's 670 Hz, with
two GCM microphones at the SFU. When Bob hangs up, Alice's call carries on,
as a voice room's does, until she leaves. On failure the test prints Element
Call's key log and the desktop's call trace (`native.log` under
`KWIN_QA_DEBUG`).

### Verify voice channel rosters

```sh
LIVEKIT_SERVER=/path/to/livekit-server LK_JWT_SERVICE=/path/to/lk-jwt-service \
  PYTHON=/path/to/qa/venv/bin/python sh experiments/rtc-audio/run_element.sh --voice-roster [MINUTES]
```

Alice watches the voice channel Atrium, in the space Guild, from outside its
call (`scripts/qa_voice_roster.py`). Bruno is in the call on his own Linux
client; Clara is in it as Element Call leaves a membership (no `created_ts`,
a four-hour expiry). Alice's wall clock runs 30 s ahead of Bruno's
(`QA_ROSTER_SKEW_MS`, an `LD_PRELOAD` shim the test compiles with `cc`),
which is how Bruno's renewals look to her when they reach her half a minute
late, over federation or from a slow homeserver. For MINUTES (4 by default)
her room list switches between Direct Messages, All Rooms, Guild and a second
space with Ctrl+Alt+Down, holding each view 4 to 11 s, and the test samples
the control map's `voice-user:` rows every 150 ms. Whenever Atrium is listed,
Bruno and Clara must both be under it; the test prints every gap (who, when,
for how long) and fails on any. Then Bruno leaves, and his row must go within
15 s while Clara's stays.

### Verify voice processing

Run `sh experiments/rtc-audio/run_element.sh --voice-processing`. It runs the
three-client voice room above, then switches Alice's processing on one switch
at a time on her **Voice & Video** settings page, checks that her `voice.json`
follows each click, and measures the result at the other clients' speakers
with speech-like signals (tone syllables, voiced ones with harmonics):

- **Echo:** PulseAudio's `module-loopback` plays Alice's speaker into her
  microphone (60 ms, −6 dB) while Bruno talks in voiced 670 Hz syllables.
  With processing off Bruno hears himself come back; with **Echo
  cancellation** on, his returned 670 Hz must drop by at least 25 dB for
  twelve consecutive 100 ms windows while Alice's 410 Hz still reaches him:
  at half its level or more in the median window and never more than 26 dB
  down, since the canceller ducks the near end while the far end talks.
- **Noise:** pink noise under voiced 410 Hz syllables, with **Noise
  suppression** chosen Off, Standard, Strong and Off again. Standard must
  lower the noise between syllables at Bruno by 10 dB or more, Strong
  (RNNoise, then WebRTC's suppressor) at least 6 dB more than Standard, both
  keeping the syllables within 3 dB, and Off must bring the noise back
  within 3 dB. Alice's client's CPU use (the process and its tokio workers)
  is printed for each.
- **Gate:** the threshold slider is moved to −40 dB with the arrow keys.
  Quiet noise must reach Bruno and Clara as silence, their rosters must not
  show Alice speaking, the SFU must still list her microphone unmuted, and
  her meter must stay below the threshold. A loud tone must pass and light
  her ring; its onset may arrive at most 100 ms later than through an open
  gate (medians of five onsets each).
- **Gain control:** with all three switches on and the gate open, a steady
  tone must hold within 3 dB over 10 s.
- **Defaults:** with automatic sensitivity on as well, steady noise must be
  learned and gated, and syllables over it must pass and light Alice's ring on
  all three rosters (hers from her own gate). The same with Strong noise
  suppression. Every switch then goes back off from the page, and
  `voice.json` must match the fixtures' settings again.
- **Sensitivity sweep:** with processing off, the threshold slider is driven
  through the control map from −70 dB up to 0 dB and back across Alice's
  steady 410 Hz (about −16 dBFS). Below it, Bruno and Clara must hear her and
  her meter must report voice; at −10 and 0 dB they must hear only each other
  and the meter must not.

### Verify push-to-talk

Run `sh experiments/rtc-audio/run_element.sh --room-ptt` with the three-client
environment above and `xmessage` available. Alice enables **Push-to-talk**
before joining. The fixture drives physical Right Ctrl press/release events
on her isolated X display. Both peers’ speaker monitors must decode her
410 Hz tone while held, then a fresh 530 Hz tone during the same hold.
Key-up must silence just Alice and remove her capture stream while her
input tone keeps playing. Each measured key edge must settle at both
receivers within 800 ms (includes 100 ms speaker-analysis windows).

Plain `--room-ptt` covers the in-window fallback: Alice runs with
`UNTETHERED_GLOBAL_SHORTCUTS=0`. The test moves focus to another window
(an `xmessage` below the client, clear of the call panel's tooltips) mid-hold,
returns focus with the key still held, and separately delivers key-up to the
other window. Neither case may reopen capture. Manual mute and deafen
override the key and require a new press afterwards. Every consecutive
100 ms window across the exercise is checked for Bruno’s tone at Clara and
Clara’s at Bruno. Their original GCM tracks must remain in place. The edge
timings include the 100 ms release delay.

`--room-ptt --global` repeats it desktop-wide on X11 (XInput2 raw key
events). Focus moves to the `xmessage` window before the first press and
stays there for every hold; clicking Alice's Mute and Deafen must not move
it. Both peers must decode Alice's tone only while Right Ctrl is held, within
the same 800 ms edges. The focus assertions invert: moving focus to
Untethered and back during a hold keeps her talking, and key-up in the other
window ends it. Refocusing Untethered afterwards still doesn't reopen capture.
With push-to-talk off again, Alice records **Toggle mute, in any app** as F7
on the Keybinds page (it starts unset, as on Discord) and presses it with the
`xmessage` window focused: the SFU must show her microphone muted, both peers
must stop hearing her and her capture stream must close; F7 again must
unmute her.

`--room-ptt --global wayland` runs Alice on the private KWin from the
[isolated KWin prerequisites](../../scripts/kwin-element.md), with KWin's
kglobalaccel left on (no `--no-global-shortcuts`) and the fixture's own
`xdg-desktop-portal-kde`, plus PySide6 (`/usr/bin/python`). Alice's data
directory gets `io.github.koalexbear.Untethered.desktop` with `Exec` set to
the tested binary, as the package installs it, so the portal accepts the
client's app ID registration. Arming push-to-talk must open KDE's *Global
Shortcuts Requested* dialog naming Untethered and listing Push to talk
(Pause) alone (the toggles in any app are unset until the Keybinds page binds
them); the fixture accepts it with KDE's input synthesizer. A PySide decoy window then keeps focus while
the synthesizer holds Pause (one helper process per hold, because KWin
releases a fake input device's keys when its client exits), with the same
measurements and inverted focus checks as on X11. At the end the decoy must
have received an ordinary typed key and no Pause events: **a key bound
through the portal no longer reaches the focused application**, which the
main README tells users when they choose one. The Toggle mute step from the
X11 variant follows, with a second dialog confirming Toggle mute (F7) and no
F7 reaching the decoy. After the final leave,
KWin's `kglobalshortcutsrc` must hold an `[io.github.koalexbear.Untethered]`
group with `push-to-talk=Pause`. Alice's client then restarts on the same
profile, arms push-to-talk and rejoins: no second dialog may appear, the
Voice Connected panel must show *Hold Pause to talk.*, and a Pause hold in the decoy must
show *Pause held* until release.

Measured on 2026-11-26 with the host at a load of about 100 on 32 cores,
key edge to stable windows at both peers: in-window 72–197 ms down and
282–390 ms up; X11 desktop-wide 121–146 ms down and 335–426 ms up; KWin
portal 243–335 ms down (including the input helper's start-up) and
296–351 ms up.

### Verify portal window sharing

Use the three-client setup above, plus `pipewire`, `wireplumber`, `pw-dump`,
`busctl`, GStreamer's PipeWire and base video plugins, PySide6 for the two
test windows (`/usr/bin/python`), and the [isolated KWin prerequisites](../../scripts/kwin-element.md).
Run `sh experiments/rtc-audio/run_element.sh --window-share` with
`KWIN_INPUTSYNTH` pointing to the installed KDE test input helper. No Element
Web archive is needed. Only the sharer runs on KWin; the receivers each have
a private X display. The virtual compositor, PipeWire server and session bus
are local to the fixture.

The test opens the picker from the **Go Live** sheet (calls plan U4), cancels
it, then selects **Prism** from a fresh picker
that lists the virtual screen and every window, with both Prism and a decoy
window visible. Prism is 1600×900 with a bar sweeping its bottom band at 60 Hz,
because KWin only sends frames when the window changes. The receivers open
**Open call view**; both screenshots must contain the selected window's adjacent
pink/teal fields at video-tile scale.

Debug builds started with `UNTETHERED_QA_VIDEO_STATS=1` print one line per video
track (and per simulcast layer) every second in voice rooms and on every 4 s
heartbeat in DMs, from `Room::get_stats()`: direction, source, frame size,
frame rate and bytes. They contain no addresses, keys or SDP. The test requires
the sender's outbound screen share to be at least 1280 px wide at 24 fps or more,
and both receivers' inbound tracks to reach 24 fps. Each client gets its own four cores, as if
on separate machines. Measured on 2026-11-25 (KWin 6.8.3, libvpx VP8,
software GL on the receivers' Xvfb displays):

| Measurement | Result |
|---|---|
| Portal window size | Not reported by KDE; probed from PipeWire caps: 1600×928 (with title bar) |
| Sender capture / encode | 30.0 fps / 1600×928 at 29.0–30.0 fps, no quality limitation |
| Receivers decode | 1600×928 at 30.0 fps on both |
| Receive conversion (I420 → RGBA + `image::Handle`) | 30.0 fps at 0.5–1.2 ms per frame |
| Sender CPU (100% = one core) | Client 18–22% (encoder 9–12%), GStreamer 7–8%, KWin 14–15% |
| Receiver CPU, idle stage → 30 fps share | 2–5% → 102–117%, of which the UI thread is 93–103% |

Two runs, both passing. Before this change the same path captured 960×540 at
up to 12 fps and LiveKit encoded it at 5 fps. A 60 Hz source now reaches
GStreamer at 60 fps and is cut to 30 there.

The per-frame `image::Handle` itself is cheap. The receiving UI thread is the
bottleneck: each new frame is a new image to upload and redraw, and it
saturates one core under software GL. Persistent YUV textures converted on
the GPU (plan step V1b) are the next step for the receive side.
After the sharer navigates to a text channel, the test changes the source
to blue/orange and injects new mic tones. It checks the new pixels at both
receivers, all six decoded audio paths, the original microphone IDs and a GCM
`SCREEN_SHARE` publication. **Stop sharing** must remove the portal session,
restore the PipeWire video graph to baseline, unpublish the video and clear
both receiver tiles while the voice room stays connected.

Watch Stream and Stream settings (U4) run in the same test. A voice room
receives a share only when asked: until Bruno clicks **Watch Stream**, both
receivers' tiles must offer it and for 5 s show no Prism pixels and log no
inbound screen track; after it, only Bruno receives the share (at 1080p30)
while Clara still logs none. **Stream settings** on Alice's own tile then
switches to 720p at 15 fps: no picker opens, the portal session and KWin's
screencast node stay (only the GStreamer reader is new), a new GCM track
replaces the old one and Bruno's inbound drops to at most 1280×720 at 10–18
fps. Clara then watches from her **LIVE** pill under the voice room, Bruno
clicks **Stop watching** (his tile must offer Watch Stream again while Clara
keeps the picture), and after **Stop sharing** Alice goes live again with
**Share last selection**: the portal's restore token reshares Prism without
any picker, and Clara must click Watch Stream again to see it.

`--window-share` also shrinks and grows the **source window** and opens and
closes an attached popup. The viewer must receive the changed pixels on
the original track and portal session. To run the Firefox variant instead,
set `RTC_QA_FIREFOX` to the Firefox binary (with Split View support) and
put `geckodriver` on `PATH`. It starts a disposable Firefox profile on the
fixture compositor and checks resize, fullscreen, minimize/restore, Split
View, moving a tab to a new window and opening a separate popup window.

The share's encoder (calls plan C1) is checked in the same run: on Go
Live's Auto codec, a share a hardware encoder takes goes out in H.264 on it
and any other in VP8, and libwebrtc's OpenH264 fallback for an
NVENC that didn't start is accepted and printed. The video stats line
(`codec=`, `hw=`, `encoder=`), the client's QA event log (`video_encoder`)
and the connection popover's **Screen encoder** line must agree.
`RTC_QA_SHARE_CODEC=h264|vp9|vp8` picks the codec in the sheet (also for
`--element-video --dm-window`, where Element must decode it under E2EE),
`RTC_QA_SHARE_FPS=60 RTC_QA_EXPECT_ENCODER=NVIDIA` tests the 1080p preset
at 60 fps on NVENC and fails on a software fallback.
`RTC_QA_SHARE_RES=720p` shares at 720p, `RTC_QA_CPU_SECONDS=60` samples CPU
for a minute, and `UNTETHERED_VIDEO_ENCODER=software` (or `nvenc`) is
passed to the clients. The figures are in the calls plan's C1 step.

The popout window (calls plan C5) runs in the same test, on Alice's own
share after Stream settings. **Pop Out** in her share tile's hover toolbar
must open a second KWin window titled "Your screen · Untethered", which the
test places at 2810,290 (480×300, beside Decoy, clear of Prism and the main
window); it must show Prism's fields across most of its width with the
sweeping bar moving between two captures, a debug client must log at least
10 new frames shown per second (`RTC video popout … fps=`), and the stage
must show **Popped out** with **Bring back**. While Alice then reads
media-proof and Prism turns blue/orange, the popout must follow and keep
moving. Its own **Full Screen** must make KWin report the popout covering
the whole output with the share at least 60 % of its height, and **Esc** in
it must give back 480×300. KWin's close (`kdotool windowclose`) must close
the window and return the tile to the stage, playing; popped out again,
**Stop sharing** must close it. `RTC_QA_SCREENSHOTS` keeps `c5-popout.png`
and `c5-popout-fullscreen.png` (the whole output).

### Verify voice-room camera video

Use `sh experiments/rtc-audio/run_element.sh --room-camera` with the same
three-client and [private KWin setup](../../scripts/kwin-element.md). The fixture
provides a virtual camera using GStreamer's `rawvideoparse` and `pipewiresink`
on its own PipeWire server; it does not open a physical webcam. The sender can
reach the camera only through the real Camera portal's file descriptor.

The test starts with no camera, then cancels a pending permission request and
checks that no capture process, PipeWire link or SFU video track exists. On a
fresh grant it verifies an active link to the virtual camera and a GCM
`CAMERA` publication. Screenshots of both peers must show the green/magenta
test fields.

Then simulcast and paused video (V2). The SFU must list the camera track with
320×180, 640×360 and 1280×720 layers. With debug builds' video stats, both
peers' grid tiles (three tiles) must receive 640×360, and the sender must stop
encoding the 1280×720 layer nobody watches (dynacast). Bruno clicks Alice's
tile: his focused tile must receive 1280×720 and the sender must resume that
layer, while Clara keeps 640×360. Back in the grid, Bruno clicks **Open chat**:
the dock's preview must receive 320×180. **Hide video preview** must stop
Bruno's inbound camera bytes within 2 s (a stats sample printed after 2 s, then
no new bytes for 3 s) while Clara's keep flowing. The camera then changes to
orange/blue; Clara must render it while Bruno's bytes stay unchanged, and
Bruno's reopened stage must show the new fields in a screenshot started within
1 s of the click. Release builds print no stats, so they check only the SFU's
layers and the reopened stage. Both peers end on the orange/blue fields on the
same video track. **Stop
camera** must remove the capture process, camera links, SFU video track and
both remote tiles while leaving the virtual camera available. Changing mic
tones verifies all six audio paths both during video and after stopping it.

Once everyone has left, Alice opens the **Voice & Video** settings page and
clicks **Test Video** (U2): the preview must show the green/magenta fields,
then the orange/blue ones after the camera changes, through one capture
process, while LiveKit's Twirp `ListParticipants` stays empty in every sample.
**Stop Video** must end the capture.

### Verify multi-camera grid and focus

Run `sh experiments/rtc-audio/run_element.sh --room-layout` with the same
KWin camera prerequisites. Bruno and Clara each have a private compositor,
session bus, Camera portal and virtual PipeWire camera. Alice views both feeds
on a third native desktop. The fixture reads Alice's Iced captions, clicks
the tiles through the control map (a tile to focus it, a thumbnail to switch,
**Back to grid**, then a tile's hover-toolbar **Focus**) and measures two
adjacent color fields per camera in **one screenshot per observation**. Both patterns change in the grid and again in
each focus view. The selected feed must be visibly larger and the thumbnail
must show the other camera's fresh pixels. Both GCM camera track IDs and all
three original microphone IDs must survive switching, and the SFU must list
both camera tracks with three simulcast layers.

All three speaker monitors are checked in consecutive 100 ms windows for the
whole layout-switch sequence. Clara then leaves with her camera still focused.
Her capture link and reader must disappear; Alice must return to the grid,
see a new pattern from Bruno on his original video track, and hear his new
mic tone while Clara's speaker stays silent.

### Finding the call controls

The call's controls are icons, as on Discord. Clients started with
`UNTETHERED_QA_LAYOUT=<file>`, release builds too, write a map of them there whenever it changes
(`rust-client/src/qa_layout.rs`): each control's name, bounds, state, tooltip
and text. `scripts/qa_layout.py` lists the names; `qa_events.use_profile`
turns the map on for every fixture client. The fixtures click through it
instead of hovering icons and reading their tooltips.

The call controls [before](evidence/u1-before-voice-room.png) and
[after](evidence/u1-after-voice-room.png) step U1, at the same moment of
`--voice-room`; also [Mute's device menu](evidence/u1-device-menu.png),
[Voice Settings](evidence/u1-voice-settings.png), [muted and deafened in
another room](evidence/u1-deafened.png) and [Theater](evidence/u1-theater.png);
from step U2, the [Voice & Video page](evidence/u2-voice-video-page.png), its
[push-to-talk settings](evidence/u2-push-to-talk.png) and [binding
dialog](evidence/u2-binding-dialog.png).
With `RTC_QA_SCREENSHOTS` set, `--voice-room`, `--call-controls` and
`--call-devices` save these screenshots there.

### Verify mute and deafen

Use `sh experiments/rtc-audio/run_element.sh --call-controls` with the same
setup. The test clicks **Mute** in the user panel, switches to another room,
and keeps using Mute and Deafen there. It tests deafen/undeafen both with and without a prior
manual mute. Each transition requires 12 fresh 100 ms samples at **both**
ends: a through-tone or silence (Element FFT peak below −65 dB; desktop peak
below 32 in signed 16-bit PCM). It also checks the actual capture-stream
count and the SFU mute flags. Throughout the test the browser receiver, track,
SSRC and signaling sockets stay the same, and both participants keep their
original GCM publications on the SFU. Last, it opens the stage, right-clicks
Element's tile and sets **User Volume** to 25%: Element's 960 Hz at the desktop speaker must drop to a
quarter of a steady reference for 12 fresh 100 ms windows, still in one
playback stream, and ctrl-click on the slider must restore it.

### Verify microphone and speaker selection

Run `sh experiments/rtc-audio/run_element.sh --call-devices` with the same
setup. Two virtual microphones continuously supply **480 Hz** and **730 Hz**,
and both virtual speaker outputs are monitored for Element's **960 Hz**.
Before calling, the test chooses **Cobalt** and **Grove** on the **Voice &
Video** settings page (U2), and the call must start on them. It then chooses
each device in the menus beside **Mute** (microphones) and **Deafen**
(speakers). After each switch it requires
12 fresh 100 ms windows at Element and at each speaker: the chosen mic tone,
the return tone at the chosen output, and silence at the other. It checks
PulseAudio stream routes, unchanged server defaults, the original two GCM
publication IDs and participant IDs, and browser media/signaling continuity.

It also selects a spare mic while muted and removes it before unmuting.
There must be no fallback capture: Element stays silent, playback continues,
and explicitly choosing a working mic restores audio on the same track.

After the call it sets one of everything on the page: both devices, input
volume 150 %, output volume 60 %, a −42 dB threshold, echo cancellation,
Push to Talk with **F9** recorded in the binding dialog and a 300 ms release
delay. `voice.json` must follow each. The client is then closed as a window
manager closes it (`WM_DELETE_WINDOW`) and must exit cleanly; started again on
the same disposable profile (as `qa_linux_upgrade.py` does across an upgrade),
its page must show every choice.

### Verify recovery after a network interruption

For the desktop network recovery test, run
`sh experiments/rtc-audio/run_element.sh --call-reconnect` with the desktop
prerequisites, plus `nsenter`, `ss` with socket-destroy support and `nft`.
The runner gives Untethered and its gomuks child their own network namespace
and veth; Element, Synapse and LiveKit stay online in the outer test namespace.
It takes the link down for at least 6.5 s and discards the desktop's established
SFU signaling socket. The test observes **Reconnecting**, no arriving RTP,
silence and closed desktop audio devices. It changes the test mic from 480 Hz
to 730 Hz while disconnected. After link-up it requires 12 fresh samples of
the new tone at Element and 12 of the 960 Hz return tone at the desktop, both
GCM tracks, unchanged MatrixRTC membership and exactly one ring event. These
are short-outage checks; they do not exercise TURN.

`--call-reconnect 25` keeps the link down past the 16 s delayed leave. The
desktop's membership expires while it is away. Element's DM calls leave once
everyone else has (`autoLeaveWhenOthersLeft`), so Element hangs up then. When
the link returns the desktop must end the call: no new membership, no second
ring, and both audio devices released. If Element kept its session, the test
instead requires a rejoin with a newer membership, two-way audio and still one
ring. `--native-dm` covers the rejoin between two Linux desktops.

### Verify connection info

`sh experiments/rtc-audio/run_element.sh --call-quality` (calls plan C4) runs
the `--call-reconnect` setup, the desktop on its own namespace and veth, and
shapes that veth with `tc netem` during the call with Element, which also
needs `tc`. The run's user namespace owns both ends, so no privileges beyond
`unshare -Urn` are needed. Delay and loss on the gateway's end reach what the
desktop receives and its STUN answers; loss inside the namespace reaches what
it sends. Through the control map (`connection`, `connection-ping`, …) the
Voice Connected panel's signal must turn amber at 300 ms of added delay, red
at 650 ms, red at 25 % loss either way and amber at 10 %, then green again,
and the open popover's ping and loss figures must follow (loss again once its
ten-second window holds only the new conditions). Last, with Strong chosen
on the Voice & Video page, the panel's noise suppression toggle must turn it
off (`voice.json` and the page follow) and back to Strong, and the page's
choice must reach the panel. With `RTC_QA_SCREENSHOTS` it saves
`c4-connection-fair.png` and `c4-connection-poor.png`. `--voice-room` checks
that each panel's signal measured its link too.

### Verify voice-room recovery

`sh experiments/rtc-audio/run_element.sh --room-reconnect` runs the three-client
voice room with Bruno, client 2, on his own network namespace and veth (as in
`--call-reconnect`). The debug clients log lost sessions, rejoins and sender
key indices (`UNTETHERED_QA_RECOVERY=1`).

* (a) Bruno's link goes down for 6.5 s. Alice and Clara must hear each other in
  every 100 ms window. Afterwards all six paths carry fresh tones on Bruno's
  original membership, and no client logged a lost session.
* (b) Only the SFU's ports are blocked with `nft` for 6.5 s (Matrix stays up),
  and his SFU socket is reset. Same outcome.
* (c) A 25 s outage. Bruno's membership must expire while he is away. He must
  then rejoin with a new membership event (newer `created_ts`) and log
  `lost=Lease` and `rejoined fresh=true`. Every client's sender key index must
  advance, all six paths must carry fresh tones, and Bruno must appear once in
  the room state, at the SFU and in Alice's and Clara's rosters.

Clara then leaves, and the usual departure and final-leave checks run.

### Verify TURN-only calls

#### Two native Linux desktops

Build `rust-client` in debug mode so that selected ICE statistics are available.
With `PYTHON`, `LIVEKIT_SERVER` and `LK_JWT_SERVICE` as below, run:

```sh
sh experiments/rtc-audio/run_element.sh --native-dm
sh experiments/rtc-audio/run_element.sh --unsupported-dm
```

The first fixture uses two disposable accounts, one Iced window per private
X display, and a different network namespace for each client and its gomuks
engine. Only Matrix/SFU signaling and coturn UDP are reachable. Independent
virtual speaker monitors distinguish the two injected microphone tones from
one another and from silence in successive 100 ms windows.

* Cancel before answer, decline on the other device, and let a third ring
  expire unattended. The recipient must decrypt each ring referencing the
  caller’s actual membership event. All three attempts together must open
  zero microphone streams and leave no active membership.
* Call and accept in both directions. Require the two expected GCM microphone
  publications, decoded speech tones at both speakers, and selected relay/UDP
  pairs on the actual inbound and outbound audio transports of **both** clients.
* Switch rooms, mute and deafen during the first call. Cut just the relay
  flow: both outputs must fall silent. Restore it: both must receive *new*
  tones without changing track IDs. For the reverse call, interrupt the
  caller’s entire network link. Check **Reconnecting**, automatic return
  of fresh audio, and no second invitation. Then cut it for 25 s: the
  caller's membership must expire while the callee keeps its own, and the
  caller must rejoin with a newer membership, without a ring, and fresh tones
  both ways. Each hangup must release the devices, dismiss the call controls
  and clear both Matrix memberships.

`--unsupported-dm` runs against Synapse without an advertised MatrixRTC
transport or a running SFU. Clicking **Voice call** must report the
unsupported server and return the caller to the DM, without an invitation,
slot, membership, capture or playback. It does not require LiveKit or Element.

Recorded run, 2026-11-25: the two native devices were `TOQYBQFIQH` and
`OWWFXUYZKU`. The canceled, declined and unanswered attempts had **zero
microphone starts**; the caller displayed **No answer** 45.3 s after
the encrypted invitation’s sender timestamp (advertised lifetime 45 s).
On the first answered call each firewall blocked direct SFU media packets
(22 and 217); both speakers recovered fresh 830/530 Hz on the original GCM
tracks after TURN was restored. On the reverse call, after the caller's
6.5-second link outage, both speakers reproduced those fresh tones within
7.6 s of link restoration, without redial. Matrix history on both devices
contained five distinct encrypted invitations and one matching decline.

#### Linux desktop and Element

With the debug Linux desktop build and desktop test environment above, install
`coturn`, `nftables`, iproute2 and `nsenter`. Run the GUI tests one at a time:

```sh
sh experiments/rtc-audio/run_element.sh --call-turn
sh experiments/rtc-audio/run_element.sh --call-turn --incoming-dm
```

The real desktop/gomuks and Chromium/Element clients run on separate private
subnets. Before dialing, each client gets default-deny IPv4/IPv6 firewall
rules: only local IPC, the test services' TCP signaling ports and authenticated
UDP TURN at `192.0.2.3:3478` are reachable. LiveKit advertises a disposable
coturn 4.19.2 instance; each firewall counts drops to the SFU's direct media
ports. The runner does not force either client's ICE policy.

At both clients, active inbound/outbound RTP stats are traced through their
transport's `selectedCandidatePairId` to the **local relay candidate**. The
Rust debug build's opt-in `UNTETHERED_QA_ICE_STATS=1` diagnostic reports only
direction, candidate type, relay protocol and packet count. The assertion
requires `relay/udp` in all four cases, with live traffic at both firewalls.
Element must decode 480 Hz and the Linux speaker must render 960 Hz. Blocking
only TURN on the desktop must silence **both** while the call stays joined.
After unblocking, the runner verifies a newly injected 730 Hz at Element and
960 Hz at the desktop for 12 fresh 100 ms windows, with GCM on both microphone
publications. This covers TURN/UDP, not TURN/TCP or TURN/TLS.

## Replay the Element ↔ Rust encrypted audio test

From the checkout, with Chromium, OpenSSL, iproute2, the pinned gomuks backend,
and the Python dependencies used by the membership check below:

```sh
cargo build --locked -j2 --manifest-path experiments/rtc-audio/Cargo.toml
ELEMENT_WEB_DIR=/path/to/element-v1.12.35 \
  LIVEKIT_SERVER=/path/to/livekit-server \
  LK_JWT_SERVICE=/path/to/lk-jwt-service_linux_amd64 \
  PYTHON=/path/to/qa/venv/bin/python \
  sh experiments/rtc-audio/run_element.sh
```

Verified with LiveKit 1.13.11 and `element-hq/lk-jwt-service` 0.10.0. The
runner starts a private network namespace, Synapse, the SFU, its authorization
service, and two disposable accounts. Element's **Voice call** button opens
the bundled widget with a 960 Hz WAV as its test microphone. On Linux the
Rust peer joins the same MatrixRTC slot, requests an OpenID token from gomuks
and exchanges it at the advertised `/sfu/get` endpoint. The authorization
service verifies the token against Synapse over TLS and issues the SFU JWT.
Neither peer is provisioned with the other's media key.

Both peers publish GCM-encrypted audio using per-participant keys and HKDF.
The Rust peer accepts Element's key only from an encrypted to-device event
matching the room, sender and participating device/member. The test requires:

- Rust decodes Element's **960 Hz** tone across 20 consecutive PCM frames.
- With Rust's key withheld, the widget receives at least **60 RTP packets**,
  with no sustained **480 Hz** tone in its inbound audio.
- After gomuks sends the key to that Element device, the widget measures
  **480 Hz** for ten consecutive spectra of its received WebRTC track.
- During that same call, Rust installs a fresh sender key at index **1**,
  selects it on the existing frame cryptor, and submits **730 Hz** on the same
  microphone publication. With key 1 withheld, the test requires at least
  **80 additional RTP packets** and **18 additional spectra** with no 730 Hz
  detection. After gomuks delivers key 1 over Olm, Element must detect the new
  tone for ten consecutive spectra. The browser checks the same receiver,
  track, SSRC and open SFU signaling socket throughout; Rust checks the same
  GCM publication and no reconnect or republish events.

This is a synthetic microphone on a local ICE network. It does not exercise
real capture/playback hardware, TURN, incoming DM ringing, or a rotation
initiated by Element.

## Replay the two-Rust-peer test

Install the build prerequisites for the LiveKit Rust SDK (including Clang, CMake,
and a C++ toolchain for the underlying WebRTC library). Put a `livekit-server`
binary on disk. The verified test used server 1.13.11.

```sh
cd experiments/rtc-audio
cargo build --locked -j2
unshare -Urn sh -ec '
  ip link set lo up
  ip link add rtc-test type dummy
  ip addr add 192.0.2.2/24 dev rtc-test
  ip link set rtc-test up
  RTC_PROBE_ICE_IP=192.0.2.2 python3 run_local.py "$1"
' probe /absolute/path/to/livekit-server
```

The isolated namespace needs an ICE interface other than bare loopback. The
runner starts the test SFU, creates short-lived test tokens for a unique room,
then stops the server. It does not use the homeserver or its credentials.

## Replay the MatrixRTC membership check

With the Python and extracted Element Web prerequisites from the
[Element test setup](../../scripts/kwin-element.md), run from the checkout:

```sh
ELEMENT_WEB_DIR=/path/to/element-v1.12.35 \
  uv run --python 3.13 --with matrix-synapse --with requests --with websocket-client \
    --with playwright --with pillow --with cryptography \
    python scripts/test-media-interop.py --rtc-membership
```

This test uses two disposable accounts in an encrypted room and no compositor
or SFU. The Rust client uses its native backend and authenticated gomuks RPCs.
A Chromium instance running Element reads **its own MatrixRTC participant
list**. It checks the native user, device, member ID, room-wide voice slot and
advertised transport. Synapse's eight-second delayed leave is renewed; the
observer verifies the member survives the original deadline and disappears
on explicit leave. A second join ends by disconnecting the native backend:
Element sees the roster empty and Synapse confirms the empty state event.

The probe implements the MSC3401 session membership that this Element release
accepts in numbered room versions. Its absolute expiry lies five minutes past
each renewal, a bound even if the client dies before arming the delayed leave.
The desktop renews it every 36-40 s, and everyone else judges it by their own
clock when a renewal reaches them: the margin covers a renewal that arrives
late over federation or a slow homeserver, and clocks minutes apart. (At one
minute, a renewal 20 s late dropped the member from others' voice channel
lists until it arrived.) The advertised transport in this membership-only
check is a sentinel, so a roster entry does not demonstrate a media
connection.

## What comes next

Element and Untethered can each initiate DM calls while both apps are open.
The isolated relay test covers both caller directions. Physical hot-unplug
behavior and Windows runtime testing are not covered by the virtual-device tests.
