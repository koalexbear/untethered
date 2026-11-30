"""Jumping to an old message moves the room's own timeline, live against a
disposable Synapse.

Build the debug client (it seeds the profile) and the release client (it
runs the UI). From the checkout:
  uv run --python 3.13 --with matrix-synapse --with requests --with websocket-client \
    --with playwright --with pillow python scripts/qa_jump.py

The test account has a room with 1200 numbered messages, then a reply to
entry 5 and a reply to a message that isn't there. The release client in a
private KWin session (as qa_kwin.py needs) must:
- on a click on the first reply's quoted line, load older pages with a
  "Finding the message…" bar whose Cancel stops it (when the bar shows long
  enough to click);
- clicked again, scroll the timeline itself to entry 5, highlighted as the
  original message, with Jump to present and the composer: no separate view,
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
PAGE_UP = ""
PAGE_DOWN = ""
COUNT = 1200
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
        ids = {n: say(f"Entry {n:04} of the long history") for n in range(1, COUNT + 1)}
        say("Answering an old one", reply=ids[TARGET])
        say("Answering a lost one", reply=LOST)
        print(f"Synapse at {hs}; {COUNT} entries and two replies in history", flush=True)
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

        def words(rect=WINDOW):
            return list(kde.words(rect))

        def containing(part, rect=WINDOW, seen=None):
            return next(((x, y) for w, x, y in (seen if seen is not None else words(rect))
                         if part in w.lower()), None)

        def entries(seen=None):
            """The numbered entries showing, top to bottom."""
            found = [(y, int(m[1])) for w, _, y in (seen if seen is not None else words(FEED))
                     if (m := re.fullmatch(r"(\d{4})", w.strip(".,:")))]
            return [n for _, n in sorted(found)]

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

        tap(kde, *wait_for("history", lambda: containing("history", SIDEBAR), 30))
        wait_for("history open at its newest", lambda: containing("old") and containing("lost"), 30)
        shot("opened")
        assert all(n > COUNT - 100 for n in entries()), entries()

        # The first click: older pages load, with a bar to cancel.
        tap(kde, *wait_for("the old reply's quote", lambda: quote_of("old"), 10))
        seen = None
        end = time.monotonic() + 6
        while time.monotonic() < end and not seen:
            ws = words()
            seen = containing("finding", seen=ws) and containing("cancel", seen=ws)
        if seen:
            shot("seeking")
            print("UI: the quote's original isn't loaded: a \"Finding the message…\" bar shows", flush=True)
            tap(kde, *seen)
            wait_for("the bar gone", lambda: not containing("finding"), 10)
            assert containing("old"), "Cancel left the timeline at its newest"
            print("UI: Cancel stopped the search, leaving the timeline where it was", flush=True)
            tap(kde, *wait_for("the old reply's quote", lambda: quote_of("old"), 10))
        else:
            print("UI: (the pages loaded too fast to click Cancel)", flush=True)

        def jumped():
            ws = words()
            shown = entries([w for w in ws if FEED[1] <= w[2] <= FEED[3] and w[1] >= FEED[0]])
            return (TARGET in shown and max(shown) < 100 and containing("original", seen=ws)
                    and containing("present", seen=ws)) and ws
        try:
            ws = wait_for("the timeline at entry 5, highlighted", jumped, 90)
        finally:
            shot("jumped")
        for gone in ("preceding", "back to"):
            assert not any(gone in w.lower() for w, _, _ in ws), f"{gone!r} is showing"
        assert containing("message", seen=ws) and containing("#history", seen=ws), "the composer is there"
        print(f"UI: the room's own timeline scrolled to entry {TARGET}, highlighted as the original message, "
              "with Jump to present and the composer; no Preceding messages or Back to …", flush=True)

        # It's the room's timeline: it scrolls on either way.
        for _ in range(8):
            kde.keys(("Down", PAGE_DOWN), ("Up", PAGE_DOWN))
            time.sleep(1)
        try:
            wait_for("entries past the old view's 13", lambda: (e := entries()) and max(e) > TARGET + 30, 20)
        finally:
            shot("scrolled-down")
        print(f"UI: Page Down went on to entry {max(entries())}", flush=True)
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
            wait_for("the newest messages", lambda: containing("old") and not containing("original")
                     and all(n > COUNT - 100 for n in entries()), 30)
        finally:
            shot("present")
        print("UI: Jump to present went back to the newest messages, the highlight gone", flush=True)

        tap(kde, *wait_for("the lost reply's quote", lambda: quote_of("lost"), 10))
        try:
            notice = wait_for("couldn't find it", lambda: (ws := words()) and containing("find", seen=ws)
                              and containing("dismiss", seen=ws), 30)
        finally:
            shot("missing")
        assert containing("lost"), "the timeline stayed at its newest"
        print("UI: a quote of a message that isn't there said it couldn't find it", flush=True)
        tap(kde, *containing("dismiss"))
        wait_for("the notice gone", lambda: not containing("dismiss"), 10)
        print("UI: Dismiss took the notice away", flush=True)


if __name__ == "__main__":
    main()
