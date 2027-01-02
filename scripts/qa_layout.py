"""The QA control map: Untethered's icon-only call controls by name.

A client started with `UNTETHERED_QA_LAYOUT=<file>` (any build) writes its
tagged controls to that file every 300 ms when they change
(rust-client/src/qa_layout.rs): each control's bounds in window coordinates,
a state ("on", "off", "live", "selected"…), its tooltip and the text inside
it. The call fixtures click through it instead of hovering icons and reading
their tooltips with OCR.

The call's controls (calls plan U1, U2, U3, U4, U6):
  user panel        mute (off/on/deafened), mute-menu, deafen (off/on), deafen-menu,
                    user-settings (the gear: User Settings)
  device menus      input-menu, input-device-N (text: the device, state
                    "selected"), input-refresh, input-settings (opens the
                    Voice & Video page); output-… alike
  Voice Connected   call-status (text; state "connected"), call-room,
                    voice-settings-open, disconnect, camera and screen
                    (off/starting/live; screen opens Go Live while off),
                    call-notes (text), share-sound-panel (Play shared audio,
                    while someone shares), stream-settings-panel (while
                    sharing: opens Stream settings)
  connection (C4)   connection (the signal: state good/fair/poor/unknown;
                    tip "Ping: 42 ms"; opens the popover), noise-suppression
                    (on/off); the popover connection-info (state the bucket),
                    connection-quality (tip Good/Fair/Poor), connection-ping,
                    connection-average (tip "42 ms"), connection-outbound-loss,
                    connection-inbound-loss (tip "0.0 %"), connection-server,
                    connection-route (tip "UDP", "TURN over TLS"…); "—" until
                    measured; connection-screen-encoder and
                    connection-camera-encoder (C1: state hardware/software,
                    tip "H.264: NVIDIA H264 Encoder"; "" while not sending)
  Voice Settings    voice-settings, voice-settings-page (opens the page),
                    share-sound
  Go Live (U4)      go-live (the sheet; state "live" while it's Stream
                    settings), go-live-close, go-live-pick-picker and
                    go-live-pick-last (Share last selection, once the desktop
                    gave a restore token), go-live-res-720p, -1080p, -source,
                    go-live-fps-15, -30, -60 (state "selected"),
                    go-live-fps-warning (60 FPS in software), go-live-codec-
                    auto, -h264, -vp9, -vp8 (C1; state "selected"),
                    go-live-codec-note (state hardware/software),
                    go-live-audio-none and go-live-audio-N
                    (text: the app; state "selected"), go-live-audio-system
                    (state "disabled"), go-live-apps-refresh, go-live-cancel,
                    go-live-confirm (text: Go Live or Apply), go-live-stop
  voice roster      voice-user:<user ID> (a row under the voice channel;
   (U3)             state "speaking"; text: the name), voice-avatar:<user ID>
                    (the avatar and its 2 px ring; state "speaking"), and
                    while shown voice-muted:, voice-deafened:, voice-video:
                    and voice-live: (the LIVE pill) with the same ID
  stage tiles       stage-tile:<user ID> (camera or picture; state
                    "speaking"), stage-screen:<user ID>; on the badge (U6)
                    stage-muted:<user ID> and stage-deafened:<user ID>; on an
                    unwatched share's tile (U4) watch-stream:<user ID>
  tile toolbar      (U6) on a big tile, shown while the pointer is over it
                    but always in the map: tools-<kind>:<user ID> (kind is
                    "tile" or "screen"), focus-<kind>: (state on: Unfocus),
                    fullscreen-<kind>: (state on in full screen),
                    volume-<kind>: (opens their menu); stop-watching:<user ID>
                    on a watched share; stream-settings and stream-stop on
                    your own; popout-<kind>: (Pop Out, on a tile playing
                    video; calls plan C5)
  popped out (C5)   on the stage, popped-<kind>:<user ID> (Popped out, in the
                    tile's place) and popped-return-<kind>: (Bring back);
                    stage-popout in the header (state "disabled" with no
                    stream shown big). The popout window's own controls, in
                    the same map but in that window's coordinates:
                    popout-view-<kind>:<user ID> (the whole window; state
                    "windowed" or "fullscreen"), popout-volume-<kind>: (tip
                    "User Volume 100%") with popout-volume-slider-<kind>:,
                    popout-fullscreen-<kind>: (on/off), popout-return-<kind>:
  room text chat    voice-chat:<room ID> opens a voice channel without joining;
                    chat-dock, dock-close, dock-expand (full chat)
  stage header      (U6) stage-chat (chat dock on/off; bar-chat in full screen), stage-hide-no-video (on/off),
                    stage-theater (on/off), stage-fullscreen; stage-grid (Back
                    to grid, in a voice room's focus view)
  control bar       (U6) stage-bar, under the tiles (over them in full
                    screen): bar-camera and bar-screen (off/starting/live;
                    screen opens Go Live while off), bar-game, bar-mute
                    (off/on/deafened), bar-deafen (off/on), bar-disconnect,
                    bar-fullscreen (off/on)
  colour game       bar-game (off; waiting while a game goes on unseen; on);
                    over the tiles game-invitation (text) with game-look and
                    game-not-now; in their place game-join, game-leave,
                    game-hide, game-player:<user ID> (text: sign, name and
                    points; state gives/placed/gained/next/away), game-join-in,
                    game-start-1 and -2, game-prompt (text: what happens
                    now), game-board (state "pick" while a click picks),
                    game-card-0 to -3 (tip: the colour's name; on/off),
                    game-clue, game-tell, game-aloud, game-place, game-skip,
                    game-next, game-standings, game-again, game-close
  right-click menu  context-menu (the open menu), each entry as menu-<label>
   (M4, U3)         ("menu-copy-user-id"; ticked ones state on/off); in a
                    call, menu-user-volume (text: "User Volume" and the
                    percent) with menu-user-volume-slider, menu-mute and
                    menu-disable-video (on/off)
  voice header      ptt-header (Push-to-talk beside Join voice)
  User Settings     settings-account, settings-privacy, settings-appearance,
                    settings-voice, settings-notifications, settings-keybinds
                    (the sidebar; state "selected"), settings-page (the
                    scrolling page), settings-close
  Appearance (S1)   display-cozy and display-compact (state "selected");
                    font-size (the slider; tip "16px")
  Notifications     desktop-notifications (on/off); notify-all and
   (S1)             notify-mentions (state "selected"); keyword-N (text: the
                    keyword; state "saving" while added), keyword-remove-N,
                    keyword-field, keyword-add; sound-messages,
                    sound-mentions, sound-join, sound-leave, sound-mute,
                    sound-deafen (on/off); dnd-link (state on/off: Do Not
                    Disturb; opens the status menu)
  Keybinds (S1)     ptt-key, ptt-key-record and the binding dialog as on
                    Voice & Video; keybinds-voice-link (while Voice Activity);
                    for every other shortcut (ids as in keybinds.json:
                    quick-switcher, global-mute…) kb-keys:<id> (state
                    set/unset; tip the keys, "Ctrl+K"), kb-record:<id>,
                    kb-reset:<id> (state "changed" while it differs from the
                    default), kb-clear:<id>; the binding dialog kb-dialog (tip
                    the id), kb-note (state "refused"; tip why), kb-cancel;
                    kb-page-note (text: a refused Reset, a failed save)
  shortcuts         switcher (Ctrl+K's quick switcher), shortcuts-dialog
                    (Ctrl+/'s list), emoji-picker (the composer's picker)
  Privacy (S1)      read-receipts, typing-notices, link-previews,
                    search-indexing (on/off)
  Voice & Video     settings-input (text: the device; state on while its list
                    is open), settings-input-menu, settings-input-N (state
                    "selected"), settings-input-refresh; settings-output-… alike;
                    input-volume and output-volume (tip "100%"), with
                    …-volume-slider; mic-test (on/off), mic-meter (state
                    "voice"; tip the level, "-42 dB"); input-mode-voice and
                    input-mode-ptt (state "selected"); voice-auto, voice-slider
                    (tip the threshold), voice-meter; ptt-key (text: the key),
                    ptt-key-record, ptt-key-default, ptt-key-dialog,
                    ptt-key-cancel, ptt-release (tip "100 ms") and
                    ptt-release-slider; voice-echo, voice-gain (on/off);
                    voice-noise-strong, voice-noise-standard, voice-noise-off
                    (state "selected"); camera-item-N (text: the camera; state
                    "selected"), cameras-refresh, camera-preview
                    (off/starting/live), camera-test (on/off)
  incoming call     incoming-card (state "voice" or "video"; text: the
   (U5)             caller's display name and the kind of call), over the
                    whole window; incoming-decline, incoming-accept and,
                    for video invites, incoming-video (Accept with video);
                    call-strip under a DM's header (state "ringing" or
                    "calling" while it rings, "handled" for "Call answered
                    on another device."; text), call-strip-dismiss
  emoji packs       settings-emoji (User Settings' Emoji page: your own
   (M11)            pack); channel-emoji:<room ID> (a channel's card on
                    Server Settings' Channels tab; tip "Edit Emoji", or
                    "View Emoji" without permission)
"""
import json
import time
from pathlib import Path

from qa_native_paste import wait_for

# Old tooltip and button words, as the fixtures name controls, and the
# control each means now, with the state it must be in to mean it.
WORDS = {
    "mute": ("mute", "off"), "unmute": ("mute", "on"),
    "deafen": ("deafen", "off"), "undeafen": ("deafen", "on"),
    "leave": ("disconnect", None), "hang": ("disconnect", None), "disconnect": ("disconnect", None),
    "start": ("camera", "off"), "camera": ("camera", None),
    "share": ("screen", "off"), "screen": ("screen", None),
    "settings": ("voice-settings-open", None), "mixer": ("voice-settings-open", None),
    "devices": ("voice-settings-open", None),
    "play": ("share-sound-panel", None),
    # The incoming call card (calls plan U5).
    "accept": ("incoming-accept", None), "decline": ("incoming-decline", None),
    "accept-video": ("incoming-video", None),
    # The call stage's header (calls plan U6): "Theater", "Exit theater",
    # "Open chat" and "Back to grid" were words once.
    "theater": ("stage-theater", "off"), "exit": ("stage-theater", "on"),
    "chat": ("stage-chat", None), "grid": ("stage-grid", None),
    "fullscreen": ("stage-fullscreen", None),
}


class Layout:
    """The map one client writes. `origin` is where its window content
    starts in the caller's coordinates (below a KWin title bar, say)."""

    def __init__(self, path, origin=(0, 0)):
        self.path = Path(path)
        self.ox, self.oy = origin

    def controls(self):
        try:
            return json.loads(self.path.read_text())["controls"]
        except (FileNotFoundError, ValueError, KeyError):
            return {}

    def get(self, name):
        return self.controls().get(name)

    def state(self, name):
        c = self.get(name)
        return c and c["state"]

    def text(self, name):
        c = self.get(name)
        return (c or {}).get("text", "")

    def box(self, c):
        """A control's (left, top, right, bottom) in the caller's coordinates."""
        return (self.ox + c["x"], self.oy + c["y"], self.ox + c["x"] + c["w"], self.oy + c["y"] + c["h"])

    def centre(self, c):
        left, top, right, bottom = self.box(c)
        return int((left + right) / 2), int((top + bottom) / 2)

    def find(self, name, state=None):
        """The centre of `name`, if it's shown (in `state`, if given)."""
        c = self.get(name)
        if not c or (state is not None and c["state"] != state):
            return None
        return self.centre(c)

    def wait(self, name, state=None, timeout=12):
        return wait_for(f"{name} in the control map" + (f" ({state})" if state else ""),
                        lambda: self.find(name, state), timeout)

    def item(self, prefix, word):
        """A menu item `prefix`-N whose text has `word`: its name."""
        word = word.lower()
        for name, c in self.controls().items():
            if name.startswith(prefix) and name[len(prefix):].isdecimal() and (
                    word == c["text"].lower() or word in c["text"].lower().split()):
                return name
        return None

    def items(self, prefix):
        """Every `prefix`-N, in order, as (name, control)."""
        found = [(n, c) for n, c in self.controls().items() if n.startswith(prefix) and n[len(prefix):].isdecimal()]
        return sorted(found, key=lambda nc: int(nc[0][len(prefix):]))

    def inside(self, name, area):
        """Whether `name` lies wholly inside the control `area` (a popup
        that may scroll it out of view)."""
        controls = self.controls()
        c, a = controls.get(name), controls.get(area)
        if not c or not a:
            return False
        l, t, r, b = self.box(c)
        al, at, ar, ab = self.box(a)
        return al <= l and at <= t and r <= ar and b <= ab

    def updated(self, since):
        """Whether the map was written after `since` (time.time())."""
        try:
            return self.path.stat().st_mtime > since
        except FileNotFoundError:
            return False

    def missing(self):
        """Why there's no map, for a failing fixture's report."""
        if not self.path.exists():
            return f"no control map at {self.path}: is the client older than the map (calls plan U1)?"
        return "control map: " + ", ".join(f"{n}={c['state'] or '-'}" for n, c in sorted(self.controls().items()))


def resolve(layout, label):
    """The control an old label means, now: its name, or None."""
    label = label.lower()
    if label in ("stop", "cancel", "sharing"):
        # Whichever of Screen and Camera is on or starting, Screen first;
        # the control bar's without the sidebar.
        for name in ("screen", "camera", "bar-screen", "bar-camera"):
            if layout.state(name) in ("live", "starting"):
                return name
        return None
    if label in WORDS:
        name, state = WORDS[label]
        if layout.find(name, state):
            return name
        # Theater and full screen have no sidebar: the stage's control bar
        # has Camera, Screen, Mute, Deafen and Disconnect (calls plan U6).
        if layout.find("bar-" + name, state):
            return "bar-" + name
    return None


def settle():
    """Long enough for the client to write the map again (every 300 ms)."""
    time.sleep(0.4)
