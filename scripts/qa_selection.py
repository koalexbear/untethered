"""Selection across messages (ROADMAP M14), live against a disposable Synapse.

Build the debug client (it seeds the profile) and the release client (it
runs the UI). From the checkout:
  uv run -q --python 3.13 --with matrix-synapse --with requests --with websocket-client \\
    --with playwright --with pillow python scripts/qa_selection.py --shots DIR

The test account's room has an old message ("oldest marker kiwi"), a screen
and more of filler under it, then three messages to select: one of its own,
one from a second account (under its own name, after the NEW divider) and
one of its own again. The release client in a private KWin session (as
qa_kwin.py needs) must:
- drag from left of the first message's text to right of the third's: the
  selection shows in all three, and Ctrl+C puts their three texts on the
  clipboard, in order, a line each (wl-paste reads it as another app does);
- keep selecting within one paragraph as before: a double click copies a
  word, a triple click the paragraph, a short drag part of it, and a click
  without a drag ends the selection;
- scroll while a drag is held above the timeline's top, as a browser does,
  and pick up the old message that was a screen and more out of sight.
--shots DIR keeps the screenshots; UNTETHERED_QA_UI_CLIENT runs another
client build.
"""
import argparse
import contextlib
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import sys
import tempfile
import time
from urllib.parse import quote

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from qa_matrix_sdk import http  # noqa: E402
from qa_media_previews import homeserver, interop, tap  # noqa: E402

WINDOW = (0, 0, 1180, 900)
CTRL = ""
OLD = "oldest marker kiwi"
FIRST, SECOND, THIRD = "alpha first message", "bravo second message", "charlie third message"
FILLER = 36


def main():
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("--shots", type=Path)
    args = args.parse_args()
    os.umask(0o077)
    tmp = Path(tempfile.mkdtemp(prefix="untethered-selection-"))
    synapse = None
    try:
        synapse, hs = homeserver(tmp)
        fixture, hdr = interop().seed(tmp, hs, encrypted=False)
        room = fixture["room"]
        api = f"{hs}/_matrix/client/v3/rooms/{quote(room, safe='')}"
        # Someone else writes the middle message, under their own name.
        peer_name = "peer" + "".join(secrets.choice("acdefhkmnprtuvwxyz") for _ in range(5))
        auth = http("POST", hs + "/_matrix/client/v3/register", json={
            "auth": {"type": "m.login.dummy"}, "username": peer_name,
            "password": secrets.token_urlsafe(24)}).json()
        ph = {"Authorization": "Bearer " + auth["access_token"]}
        http("POST", api + "/invite", headers=hdr, json={"user_id": auth["user_id"]})
        http("POST", api + "/join", headers=ph, json={})

        def send(headers, body):
            http("PUT", f"{api}/send/m.room.message/{secrets.token_hex(8)}", headers=headers,
                 json={"msgtype": "m.text", "body": body})

        send(hdr, OLD)
        for n in range(FILLER):
            send(hdr, f"padding row {n + 1}")
        send(hdr, "delta opens the group")
        send(hdr, FIRST)
        send(ph, SECOND)
        send(hdr, THIRD)
        # Lines under the third keep it clear of the timeline's bottom edge.
        send(ph, "echo after the three")
        send(ph, "foxtrot closes the room")
        print(f"Synapse at {hs}", flush=True)
        look(tmp, args.shots)
        print("PASS: a drag across three messages copies their three texts in order, selection within a "
              "paragraph is as before, and a drag held above the timeline scrolls it to an older message",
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

        def words():
            return [(w.strip(".,:;|?!·\"'").lower(), x, y) for w, x, y in kde.words(WINDOW)]

        def where(word):
            """The centre of `word` in the timeline, lowest first."""
            hits = [(x, y) for w, x, y in words() if w == word and x > 330]
            return max(hits, key=lambda p: p[1]) if hits else None

        def settled(*names):
            """Where each word is, once two looks a second apart agree: the
            timeline moves as receipts and the unread banner come and go."""
            def look_twice():
                first = [where(n) for n in names]
                if not all(first):
                    return None
                time.sleep(1)
                again = [where(n) for n in names]
                close = all(abs(a[0] - b[0]) <= 3 and abs(a[1] - b[1]) <= 3 for a, b in zip(first, again))
                return again if close else None
            return wait_for(" and ".join(names), look_twice, 90)

        def clipboard():
            return subprocess.run(["wl-paste", "--no-newline"], env=kde.env, capture_output=True, text=True,
                                  timeout=5).stdout

        def forget_clipboard():
            subprocess.run(["wl-copy", "--clear"], env=kde.env, timeout=10)

        def copy():
            forget_clipboard()
            time.sleep(0.2)
            kde.keys(("Down", CTRL), ("Down", "c"), ("Up", "c"), ("Up", CTRL))
            time.sleep(0.8)
            return clipboard()

        def drag(x, y, tx, ty, hold=400):
            """Press at (x, y) and let go at (tx, ty): inputsynth moves the
            pointer reliably while a button is down only by one relative
            move with a duration (as kde.drag)."""
            kde.actions("pointer", [
                {"type": "pointerMove", "x": x, "y": y}, {"type": "pause", "duration": 300},
                {"type": "pointerDown", "button": 0}, {"type": "pause", "duration": 250},
                {"type": "pointerMove", "origin": "pointer", "x": tx - x, "y": ty - y, "duration": 800},
                {"type": "pause", "duration": hold}, {"type": "pointerUp", "button": 0}])
            time.sleep(0.5)

        def clicks(x, y, n):
            steps = [{"type": "pointerMove", "x": x, "y": y}, {"type": "pause", "duration": 250}]
            for _ in range(n):
                steps += [{"type": "pointerDown", "button": 0}, {"type": "pause", "duration": 40},
                          {"type": "pointerUp", "button": 0}, {"type": "pause", "duration": 60}]
            kde.actions("pointer", steps)
            time.sleep(0.4)

        def away():
            kde.actions("pointer", [{"type": "pointerMove", "x": 1150, "y": 450}])

        def highlighted(im, y):
            """Pixels of the selection's blue in the timeline row around `y`."""
            px = im.load()
            n = 0
            for yy in range(y - 8, y + 9):
                for x in range(330, 1100):
                    r, g, b = px[x, yy][:3]
                    if b > 110 and b - r > 45 and b - g > 35:
                        n += 1
            return n

        (ax, ay), (bx, by), (cx, cy) = settled("alpha", "bravo", "charlie")
        assert where("kiwi") is None, "the old message should start out of sight"
        shot("start")

        # Across three messages: from left of the first's text (level with
        # it) to right of the third's.
        drag(ax - 45, ay, cx + 330, cy)
        im = shot("three-selected")
        lit = [highlighted(im, y) for y in (ay, by, cy)]
        assert all(n > 150 for n in lit), f"the selection should show in each of the three: {lit}"
        got = copy()
        assert got == "\n".join([FIRST, SECOND, THIRD]), repr(got)
        print(f"UI: a drag across three messages showed in each ({lit} px) and Ctrl+C copied {got!r}",
              flush=True)

        # Within one paragraph, as before.
        sx, sy = settled("second")[0]
        clicks(sx, sy, 2)
        got = copy()
        assert got == "second", repr(got)
        fx, fy = settled("first")[0]
        clicks(fx, fy, 3)
        got = copy()
        assert got == FIRST, repr(got)
        # From left of the first message's text (its row has no picture
        # there; the second's has its author's) to just past its first word.
        ax, ay = settled("alpha")[0]
        drag(ax - 45, ay, ax + 30, ay)
        got = copy()
        assert got and len(got) < len(FIRST) and FIRST.startswith(got), repr(got)
        shot("part-selected")
        clicks(ax, ay, 1)
        away()
        got = copy()
        assert got == "", f"a click should end the selection: {got!r}"
        print(f"UI: within one paragraph a double click copied 'second', a triple click {FIRST!r}, a short "
              "drag the start of the first, and a click ended the selection", flush=True)

        # Held above the timeline's top, a drag scrolls it up to older messages.
        cx, cy = settled("charlie")[0]
        top = min((y for w, x, y in words() if w == "media-proof" and x > 330), default=20)
        drag(cx + 330, cy, cx + 330, top, hold=4000)
        try:
            wait_for("the old message in sight", lambda: where("kiwi"), 10)
        finally:
            shot("scrolled")
        got = copy()
        lines = got.split("\n")
        assert OLD in lines and lines[-1] == THIRD, repr(got[:200])
        order = [lines.index(t) for t in (OLD, FIRST, SECOND, THIRD)]
        assert order == sorted(order), order
        assert "padding row 1" in lines and f"padding row {FILLER}" in lines, repr(got[:200])
        print(f"UI: a drag held above the timeline scrolled it to the old message; Ctrl+C copied {len(lines)} "
              f"lines from {lines[0]!r} to {lines[-1]!r}", flush=True)


if __name__ == "__main__":
    main()
