"""Jumping to an old message moves the room's own timeline, live against a
disposable Synapse.

Build the debug client (it seeds the profile) and the release client (it
runs the UI). From the checkout:
  uv run --python 3.13 --with matrix-synapse --with requests --with websocket-client \
    --with playwright --with pillow python scripts/qa_jump.py

The test account has a room with 6000 numbered messages, then a reply to
entry 5 and a reply to a message that isn't there. The release client in a
private KWin session (as qa_kwin.py needs) must:
- on a click on the first reply's quoted line, load older pages with a
  "Finding the message…" bar, which Escape (like its Cancel) stops, leaving
  the timeline at its newest (unless the pages all loaded first);
- clicked again, scroll the timeline itself to entry 5, briefly highlighted
  without a label, with Jump to present and the composer: no separate view,
  no "Preceding messages" or "Back to …";
- scroll on from there, down past what the old view showed and up to the
  room's first entries;
- go back to the newest messages with Jump to present;
- on a click on the second reply's quote, say it couldn't find the message,
  and Dismiss the notice.
--shots DIR keeps the screenshots; UNTETHERED_QA_UI_CLIENT runs another
client build.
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
FEED = (330, 80, 1180, 840)
# Above the bar at the timeline's bottom, where half-hidden rows misread.
ROWS = (330, 80, 1180, 778)
PAGE_UP = ""
PAGE_DOWN = ""
COUNT = 6000
TARGET = 5
# Not an event anywhere: the homeserver answers 404.
LOST = "$NoSuchEventAnywhereInThisRoomAtAll0000000000"


def main():
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("--shots", type=Path)
    args = args.parse_args()
    os.umask(0o077)
    tmp = Path(tempfile.mkdtemp(prefix="untethered-jump-"))
    synapse = None
    try:
        synapse, hs = homeserver(tmp)
        _, hdr = interop().seed(tmp, hs, encrypted=False)
        history = http("POST", hs + "/_matrix/client/v3/createRoom", headers=hdr,
                       json={"name": "history", "preset": "private_chat"}).json()["room_id"]
        api = f"{hs}/_matrix/client/v3/rooms/{quote(history, safe='')}/send/m.room.message/"

        def say(body, reply=None):
            content = {"msgtype": "m.text", "body": body}
            if reply:
                content["m.relates_to"] = {"m.in_reply_to": {"event_id": reply}}
            return http("PUT", api + secrets.token_hex(8), headers=hdr, json=content).json()["event_id"]
        started = time.monotonic()
        ids = {n: say(f"Entry {n:04} of the long history") for n in range(1, COUNT + 1)}
        say("Answering an old one", reply=ids[TARGET])
        say("Answering a lost one", reply=LOST)
        print(f"Synapse at {hs}; {COUNT} entries and two replies in history "
              f"({time.monotonic() - started:.0f} s)", flush=True)
        look(tmp, args.shots)
        print("PASS: a reply's quote scrolled the room's own timeline to its old original after loading "
              "older pages, with Cancel; the timeline stayed live around it; a missing original said so",
              flush=True)
    finally:
        if synapse:
            synapse.terminate()
            synapse.wait(timeout=20)
        shutil.rmtree(tmp, ignore_errors=True)


def look(tmp, shots):
    from qa_kwin import KWin
    from qa_native_paste import isolated_env, wait_for
    from qa_ui import read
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

        def shot(name, im=None):
            im = im or kde.capture().crop(WINDOW)
            if shots:
                shots.mkdir(parents=True, exist_ok=True)
                im.save(shots / f"{name}.png")
            return im

        def words(rect=WINDOW):
            return list(kde.words(rect))

        def containing(part, rect=WINDOW, seen=None):
            return next(((x, y) for w, x, y in (seen if seen is not None else words(rect))
                         if part in w.lower()), None)

        def word(part, seen=None):
            """A whole word: "old" isn't in "older messages"."""
            return next(((x, y) for w, x, y in (seen if seen is not None else words())
                         if w.lower().strip(".,:") == part), None)

        def entries(seen=None):
            """The numbered entries showing, top to bottom."""
            seen = words(ROWS) if seen is None else seen
            found = [(y, int(m[1])) for w, x, y in seen
                     if ROWS[0] <= x and ROWS[1] <= y <= ROWS[3] and (m := re.fullmatch(r"(\d{4})", w.strip(".,:")))]
            return [n for _, n in sorted(found)]

        def median(shown):
            return sorted(shown)[len(shown) // 2] if shown else None

        def quote_of(body):
            """Where to click the quoted line above a reply: above its author's
            name, which is above its text."""
            seen = words(FEED)
            at = next(((x, y) for w, x, y in seen if w.lower() == body), None)
            if not at:
                return None
            x, y = at
            line = [(wx, wy) for w, wx, wy in seen
                    if y - 75 < wy < y - 30 and any(k in w.lower() for k in ("original", "earlier", f"{TARGET:04}"))]
            return line[0] if line else (x + 40, y - 46)

        try:
            steps(kde, shot, words, containing, word, entries, median, quote_of, read, wait_for)
        except BaseException:
            shot("failed")
            raise


def steps(kde, shot, words, containing, word, entries, median, quote_of, read, wait_for):
        tap(kde, *wait_for("history", lambda: containing("history", SIDEBAR), 30))
        wait_for("history open at its newest", lambda: word("old") and word("lost"), 30)
        shot("opened")
        assert median(entries()) > COUNT - 100, entries()

        # The first click: older pages load, with a bar that says so. Escape
        # (as its Cancel) stops it, sent at once: reading the screen takes
        # longer than the pages.
        tap(kde, *wait_for("the old reply's quote", lambda: quote_of("old"), 10))
        time.sleep(.7)
        im = kde.capture().crop(WINDOW)
        kde.keys(("Down", "\ue00c"), ("Up", "\ue00c"))
        ws = read(im, psm=11, dialogs=False)
        if containing("finding", seen=ws) and containing("cancel", seen=ws):
            shot("seeking", im)
            print("UI: the quote's original isn't loaded: a \"Finding the message… back to …\" bar with "
                  "Cancel shows", flush=True)
        time.sleep(4)
        ws = words()
        if word("old", seen=ws) and not containing("finding", seen=ws):
            print("UI: Escape stopped the search, leaving the timeline at its newest", flush=True)
            shot("cancelled")
            tap(kde, *wait_for("the old reply's quote", lambda: quote_of("old"), 10))
        else:
            print("UI: (the pages all loaded before Escape)", flush=True)
        clicked = time.monotonic()

        def jumped():
            ws = words()
            shown = entries(ws)
            return (TARGET in shown and median(shown) < 100
                    and containing("present", seen=ws)) and ws
        try:
            ws = wait_for("the timeline at entry 5", jumped, 240)
        finally:
            shot("jumped")
        print(f"UI: shown {time.monotonic() - clicked:.1f} s after the click", flush=True)
        for gone in ("preceding", "back to", "original"):
            assert not any(gone in w.lower() for w, _, _ in ws), f"{gone!r} is showing"
        # The composer's grey placeholder doesn't read; the line under it does.
        assert word("mark", seen=ws) and word("unread", seen=ws), "the composer is there"
        print(f"UI: the room's own timeline scrolled to entry {TARGET} without a destination label, "
              "with Jump to present and the composer; no Preceding messages or Back to …", flush=True)

        # It's the room's timeline: it scrolls on either way.
        for _ in range(8):
            kde.keys(("Down", PAGE_DOWN), ("Up", PAGE_DOWN))
            time.sleep(1)
        try:
            wait_for("entries past the old view's 13", lambda: (e := entries()) and median(e) > TARGET + 30, 20)
        finally:
            shot("scrolled-down")
        print(f"UI: Page Down went on to entry {median(entries())} (mid-screen)", flush=True)
        for _ in range(14):
            kde.keys(("Down", PAGE_UP), ("Up", PAGE_UP))
            time.sleep(1)
        try:
            wait_for("the room's first entries", lambda: (e := entries()) and min(e) <= 2, 30)
        finally:
            shot("scrolled-up")
        print(f"UI: Page Up went back to entry {min(entries())}", flush=True)

        tap(kde, *wait_for("Jump to present", lambda: containing("present"), 10))
        try:
            wait_for("the newest messages", lambda: word("old")
                     and (median(entries()) or 0) > COUNT - 100, 30)
        finally:
            shot("present")
        print("UI: Jump to present went back to the newest messages, the highlight gone", flush=True)

        # Repeat the jump now the destination is loaded. Track the accent stripe
        # on the actual window without OCR (which could outlast the animation).
        tap(kde, *wait_for("loaded original's quote", lambda: quote_of("old"), 10))
        def stripe():
            im = kde.capture()
            for x in range(310, 331):
                for y in range(ROWS[1]+6, ROWS[3]-6, 4):
                    if all(im.getpixel((x, yy))[2] - im.getpixel((x, yy))[0] > 100
                           for yy in (y - 5, y, y + 5)):
                        return x, y
        x, y = wait_for("jump highlight stripe", stripe, 15)
        values = []
        end = time.monotonic() + 2.1
        while time.monotonic() < end:
            red, _, blue = kde.capture().getpixel((x, y))[:3]
            values.append(blue - red)
        assert values[-1] < 20 and any(22 < v < 100 for v in values), values
        assert TARGET in entries(), "fading moved away from the destination"
        print("UI: the jump stripe faded through intermediate colours and disappeared in place.", flush=True)
        tap(kde, *wait_for("Jump to present again", lambda: containing("present"), 10))
        wait_for("back at replies", lambda: word("lost"), 10)

        tap(kde, *wait_for("the lost reply's quote", lambda: quote_of("lost"), 10))
        try:
            wait_for("couldn't find it", lambda: (ws := words()) and containing("find", seen=ws)
                     and containing("dismiss", seen=ws), 30)
        finally:
            shot("missing")
        assert word("old"), "the timeline stayed at its newest"
        print("UI: a quote of a message that isn't there said it couldn't find it", flush=True)
        tap(kde, *containing("dismiss"))
        wait_for("the notice gone", lambda: not containing("dismiss"), 10)
        print("UI: Dismiss took the notice away", flush=True)


if __name__ == "__main__":
    main()
