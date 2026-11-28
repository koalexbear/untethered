"""Dragging the timeline's scrollbar thumb, live against a disposable Synapse.

Build the debug client (it seeds the profile) and the release client (it
runs the UI). From the checkout:
  uv run -q --python 3.13 --with matrix-synapse --with requests --with websocket-client \\
    --with playwright --with pillow python scripts/qa_scrollbar_drag.py --shots DIR

The test account has a room with 300 numbered messages. The release client
in a private KWin session (as qa_kwin.py needs) must:
- after the thumb is dragged up the track (the pointer wandering off the
  bar onto the messages, as a hand's does) and let go, keep showing the old
  messages it was dragged to, the same one at the top also once three new
  messages arrive (a bottom-anchored timeline would move up by their height);
- after the thumb is dragged back down to the end of the track, show the
  newest message again and follow the next one that arrives;
- still scroll back with Page Up, keep the same message at the top there as
  two more arrive, and come back to them with Page Down.
--shots DIR keeps the screenshots; UNTETHERED_QA_UI_CLIENT runs another
client build.

The drags are shaped as kde.drag's (one relative move with a duration while
the button is down). --absolute-drag makes the first one an absolute
pointerMove instead, as the 2026-11-26 check that reported "the thumb snaps
back to the newest message" did: inputsynth's last step of such a move lands
off the window, below the track (the client saw (2099, 971) in a 1180x900
window), the thumb follows the pointer to the end of the track as it
should, and this fixture fails just as that check did.
"""
import argparse
import contextlib
import os
from pathlib import Path
import re
import secrets
import shutil
import sys
import tempfile
import time
from urllib.parse import quote

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from qa_matrix_sdk import http  # noqa: E402
from qa_media_previews import homeserver, interop, tap  # noqa: E402

WINDOW = (0, 0, 1180, 900)
SIDEBAR = (72, 40, 330, 840)
# The messages, left of the timeline's scrollbar.
FEED = (330, 80, 1150, 820)
# Where the timeline's scrollbar is looked for: its right edge.
EDGE = (1120, 60, 1180, 840)
PAGE_UP, PAGE_DOWN = "\ue00e", "\ue00f"
COUNT = 300
# The scrollbar's track and thumb (view.rs SIDE and RAIL).
TRACK, THUMB = (0x2B, 0x2D, 0x31), (0x1E, 0x1F, 0x22)


def main():
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("--shots", type=Path)
    args.add_argument("--absolute-drag", action="store_true",
                      help="drag up with an absolute pointerMove, which inputsynth misplaces")
    args = args.parse_args()
    os.umask(0o077)
    tmp = Path(tempfile.mkdtemp(prefix="untethered-scrollbar-"))
    synapse = None
    try:
        synapse, hs = homeserver(tmp)
        _, hdr = interop().seed(tmp, hs, encrypted=False, room=False)
        room = http("POST", hs + "/_matrix/client/v3/createRoom", headers=hdr,
                    json={"name": "history", "preset": "private_chat"}).json()["room_id"]

        def say(body):
            http("PUT", f"{hs}/_matrix/client/v3/rooms/{quote(room, safe='')}/send/m.room.message/"
                 f"{secrets.token_hex(8)}", headers=hdr, json={"msgtype": "m.text", "body": body})
        for n in range(1, COUNT + 1):
            say(f"Entry {n:03} of the long history")
        print(f"Synapse at {hs}", flush=True)
        look(tmp, say, args.shots, args.absolute_drag)
        print("PASS: a thumb dragged up the timeline's scrollbar stays there through new messages, dragged "
              "back down it follows them again, and Page Up/Down still scroll and stay put", flush=True)
    finally:
        if synapse:
            synapse.terminate()
            synapse.wait(timeout=20)
        shutil.rmtree(tmp, ignore_errors=True)


def runs(flags, origin):
    """The (start, end) stretches where `flags` is true, offset by `origin`."""
    found, start = [], None
    for i, on in enumerate([*flags, False]):
        if on and start is None:
            start = i
        elif not on and start is not None:
            found.append((origin + start, origin + i))
            start = None
    return found


def scrollbar(im):
    """The timeline scrollbar's column, its track (top, bottom) and its
    thumb (top, bottom), in window coordinates; None if it isn't there.
    The thumb's rounded ends blend into the track, so the track is every
    shade between the two, and the thumb the part nearer its own colour."""
    left, top, right, bottom = EDGE

    def bar(c):
        return all(lo - 3 <= v <= hi + 3 for v, lo, hi in zip(c, THUMB, TRACK))

    def dark(c):
        return sum(c) < (sum(THUMB) + sum(TRACK)) / 2
    best = None
    for x in range(left, right):
        column = [im.getpixel((x, y)) for y in range(top, bottom)]
        for t, b in runs([bar(c) for c in column], top):
            if b - t > 200 and (best is None or b - t > best[1][1] - best[1][0]):
                best = (x, (t, b))
    if best is None:
        return None
    x, (t, b) = best
    thumbs = runs([dark(im.getpixel((x, y))) for y in range(t, b)], t)
    if not thumbs:
        return None
    # Not the header's dark border line just above the track.
    return x, (t, b), max(thumbs, key=lambda r: r[1] - r[0])


def look(tmp, say, shots, absolute_drag=False):
    from qa_kwin import KWin
    from qa_native_paste import isolated_env, wait_for
    release = Path(os.environ.get("UNTETHERED_QA_UI_CLIENT") or ROOT / "rust-client/target/release/untethered-iced")
    assert release.is_file(), "cargo build --release first (debug builds panic under synthetic input)"
    os.environ["UNTETHERED_QA_CLIENT"] = str(release)
    ui = tmp / "ui"
    ui.mkdir()
    with contextlib.ExitStack() as stack:
        env = isolated_env(ui, None, "wayland")
        env.update(UNTETHERED_PROFILE=str(tmp / "seed"), UNTETHERED_KEYRING="off")
        kde = KWin(stack, ui, ROOT, None, env=env)
        kde.position(wait_for("client window", lambda: kde.window("Untethered"), 60), *WINDOW)

        def shot(name):
            im = kde.capture().crop(WINDOW)
            if shots:
                shots.mkdir(parents=True, exist_ok=True)
                im.save(shots / f"{name}.png")
            return im

        def words(rect):
            return [(w, x, y) for w, x, y in kde.words(rect)]

        def containing(rect, part):
            return next(((x, y) for w, x, y in words(rect) if part in w.lower()), None)

        def entries():
            """The numbered messages showing, top to bottom."""
            seen = [(y, int(m[1])) for w, _, y in words(FEED) if (m := re.fullmatch(r"(\d{3})", w.strip(".,:")))]
            return [n for _, n in sorted(seen) if 1 <= n <= COUNT]

        def settled(timeout=20):
            """What shows once two looks a moment apart agree (receipts and
            pictures still move the timeline a little after it opens)."""
            last = None

            def same():
                nonlocal last
                time.sleep(0.8)
                now = entries()
                agreed = now if now and now == last else None
                last = now
                return agreed
            return wait_for("the timeline to settle", same, timeout)

        def away():
            kde.actions("pointer", [{"type": "pointerMove", "x": 700, "y": 860}])

        def drag_thumb(to, name, dx=0, absolute=False):
            """Press the thumb's middle and move it so its middle ends at
            `to`, `dx` to the side, as kde.drag does: while a button is down,
            inputsynth moves the pointer reliably only by one relative move
            with a duration. `absolute` moves it as the old check did."""
            bar = wait_for("the timeline's scrollbar", lambda: scrollbar(kde.capture()), 20)
            x, (track_top, track_bottom), (thumb_top, thumb_bottom) = bar
            y = (thumb_top + thumb_bottom) // 2
            print(f"UI: {name}: thumb at {thumb_top}-{thumb_bottom} of the track at {track_top}-{track_bottom} "
                  f"(x {x}), dragged from {y} to {to}", flush=True)
            move = {"type": "pointerMove", "x": x + dx, "y": to, "duration": 600} if absolute else \
                {"type": "pointerMove", "origin": "pointer", "x": dx, "y": to - y, "duration": 900}
            kde.actions("pointer", [
                {"type": "pointerMove", "x": x, "y": y}, {"type": "pause", "duration": 300},
                {"type": "pointerDown", "button": 0}, {"type": "pause", "duration": 250},
                move, {"type": "pause", "duration": 400}, {"type": "pointerUp", "button": 0}])
            time.sleep(0.3)
            away()
            return bar

        tap(kde, *wait_for("history", lambda: containing(SIDEBAR, "history"), 60))
        away()
        try:
            wait_for("the newest message", lambda: COUNT in entries(), 60)
            newest = settled()
        finally:
            shot("opened")
        print(f"UI: the room opened at its newest messages ({newest[0]}-{newest[-1]})", flush=True)

        # Up the track to a third of the way down: older messages, well away
        # from both ends. The pointer ends over the messages.
        _, (track_top, track_bottom), _ = wait_for(
            "the timeline's scrollbar", lambda: scrollbar(kde.capture()), 20)
        drag_thumb(track_top + (track_bottom - track_top) // 3, "drag up", dx=-250, absolute=absolute_drag)
        time.sleep(1.5)
        try:
            held = settled()
        finally:
            shot("dragged-up")
        assert COUNT not in held and max(held) < COUNT - 20, \
            f"the timeline went back to its newest messages after the drag: {held}"
        print(f"UI: after the drag the timeline shows {held[0]}-{held[-1]}", flush=True)

        for n in (1, 2, 3):
            say(f"Fresh note {n} after the drag")
        time.sleep(4)
        try:
            later = settled()
        finally:
            shot("new-messages")
        assert not containing(FEED, "fresh"), "new messages pulled the timeline back to the newest"
        assert later and abs(later[0] - held[0]) <= 1, \
            f"the timeline moved from {held[0]}-{held[-1]} to {later[0]}-{later[-1]} as new messages arrived"
        print(f"UI: three new messages arrived and the timeline still shows {later[0]}-{later[-1]}", flush=True)

        # Back down past the end of the track: anchored at the newest again.
        _, (track_top, track_bottom), _ = wait_for(
            "the timeline's scrollbar", lambda: scrollbar(kde.capture()), 20)
        drag_thumb(track_bottom + 40, "drag down")
        try:
            wait_for("the newest message after dragging down", lambda: containing(FEED, "fresh"), 20)
        finally:
            shot("dragged-down")
        say("Latest word after the return")
        try:
            wait_for("the next message to show", lambda: containing(FEED, "latest"), 20)
        finally:
            shot("following")
        print("UI: dragged back to the end of the track, the timeline shows the newest message and follows "
              "the next one", flush=True)

        # Page Up/Down, from the newest message.
        bottom = settled()
        for _ in range(2):
            kde.keys(("Down", PAGE_UP), ("Up", PAGE_UP))
            time.sleep(0.8)
        try:
            up = settled()
        finally:
            shot("page-up")
        assert up and max(up) < (max(bottom) if bottom else COUNT) - 10 and not containing(FEED, "latest"), \
            f"Page Up didn't scroll back: {bottom} -> {up}"
        time.sleep(1.5)
        assert settled() == up, "the timeline moved on its own after Page Up"
        for n in (1, 2):
            say(f"Another note {n} after Page Up")
        time.sleep(4)
        try:
            still = settled()
        finally:
            shot("page-up-new-messages")
        assert still and abs(still[0] - up[0]) <= 1 and not containing(FEED, "another"), \
            f"the timeline moved from {up[0]}-{up[-1]} to {still[0]}-{still[-1]} as new messages arrived"
        for _ in range(4):
            kde.keys(("Down", PAGE_DOWN), ("Up", PAGE_DOWN))
            time.sleep(0.8)
        try:
            wait_for("the newest message after Page Down", lambda: containing(FEED, "another"), 20)
        finally:
            shot("page-down")
        print(f"UI: Page Up scrolled back to {up[0]}-{up[-1]} and stayed there as two messages arrived; Page Down "
              "returned to the newest", flush=True)


if __name__ == "__main__":
    main()
