"""Read receipts as profile pictures, Element's way, a choice beside "Seen
by" on User Settings' Appearance page, live against a disposable Synapse.

Build the debug client (it seeds the profile) and the release client (it
runs the UI). From the checkout:
  uv run -q --python 3.13 --with matrix-synapse --with requests --with websocket-client \
    --with playwright --with pillow python scripts/qa_read_avatars.py --shots DIR

Pippa posts five lines in lounge, an unencrypted room Quinn shares with six
readers: Sam, Uma, Victor and Wren read the third line, then Theodore and
Rosa (teal and amber pictures; the rest show initials) the fifth. Quinn's
client, through the QA control map and OCR:
- starts with "Seen by" text under those two lines and no pictures;
- picks Profile pictures on Appearance: kept in settings.json; the text
  goes, and those rows show their readers' pictures at the chat's right
  beside the line (the third: two and "+2"), named latest first by the
  tooltip, never Quinn nor the line's author;
- as receipts arrive (Sam reads the fifth line; Pippa posts a sixth and
  Theodore reads it) the pictures move down, and no line of text moves;
- hovering the pictures names the readers under them, clear of the row's
  hover toolbar (a short one-name tip too); a click lists them all, latest
  first, with when they read; Escape closes the list;
- in Light, Ash and Onyx (screenshots), and after a restart, as saved;
- back on Seen by: the text returns and the pictures go.

--shots DIR keeps screenshots. UNTETHERED_QA_UI_CLIENT runs another client
build. From a worktree, point UNTETHERED_BACKEND at the main checkout's
`.dev/backends/…/gomuks` and KWIN_INPUTSYNTH at its inputsynth.
"""
import argparse
import io
import os
from pathlib import Path
import secrets
import shutil
import sys
import tempfile
import time
from urllib.parse import quote

from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from qa_matrix_sdk import http  # noqa: E402
from qa_media_previews import homeserver, interop, tap  # noqa: E402
from qa_themes import BOX, ESCAPE, TITLE_BAR, session  # noqa: E402

LINES = ["Zephyr quartz jumps over fences", "Second note arrives here", "Third note follows soon",
         "Fourth line stays unread", "Fifth line is the newest"]
SIXTH = "Sixth line arrives later"
# The first word of each line, as OCR reads it.
WORDS = ["zephyr", "second", "third", "fourth", "fifth"]
TEAL, AMBER = (26, 188, 156), (241, 196, 15)


def save(shots, name, im):
    if shots:
        shots.mkdir(parents=True, exist_ok=True)
        im.save(shots / f"read-avatars-{name}.png")


def main():
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("--shots", type=Path)
    args = args.parse_args()
    os.umask(0o077)
    tmp = Path(tempfile.mkdtemp(prefix="untethered-read-avatars-"))
    synapse = None
    try:
        synapse, hs = homeserver(tmp, "rc_registration: {per_second: 1000, burst_count: 1000}\n")
        api = hs + "/_matrix/client/v3"
        fixture, hdr = interop().seed(tmp, hs, encrypted=False, room=False)
        me = http("GET", api + "/account/whoami", headers=hdr).json()["user_id"]

        def register(name, color=None):
            auth = http("POST", api + "/register", json={
                "auth": {"type": "m.login.dummy"}, "username": name.lower() + secrets.token_hex(3),
                "password": secrets.token_urlsafe(18)}).json()
            user, headers = auth["user_id"], {"Authorization": "Bearer " + auth["access_token"]}
            http("PUT", f"{api}/profile/{quote(user, safe='')}/displayname", headers=headers,
                 json={"displayname": name})
            if color:
                buf = io.BytesIO()
                Image.new("RGB", (96, 96), color).save(buf, "PNG")
                mxc = http("POST", f"{hs}/_matrix/media/v3/upload?filename=face.png",
                           headers={**headers, "Content-Type": "image/png"}, data=buf.getvalue()).json()["content_uri"]
                http("PUT", f"{api}/profile/{quote(user, safe='')}/avatar_url", headers=headers,
                     json={"avatar_url": mxc})
            return user, headers

        http("PUT", f"{api}/profile/{quote(me, safe='')}/displayname", headers=hdr, json={"displayname": "Quinn"})
        people = {name: register(name, color) for name, color in (
            ("Pippa", None), ("Theodore", TEAL), ("Rosa", AMBER), ("Sam", None), ("Uma", None),
            ("Victor", None), ("Wren", None))}
        pippa = people["Pippa"][1]
        lounge = http("POST", api + "/createRoom", headers=pippa, json={
            "name": "lounge", "preset": "private_chat",
            "invite": [me] + [u for n, (u, _) in people.items() if n != "Pippa"]}).json()["room_id"]
        room = f"{api}/rooms/{quote(lounge, safe='')}"
        for headers in [hdr] + [h for n, (_, h) in people.items() if n != "Pippa"]:
            http("POST", f"{room}/join", headers=headers, json={})

        def send(body):
            return http("PUT", f"{room}/send/m.room.message/{secrets.token_hex(8)}", headers=pippa,
                        json={"msgtype": "m.text", "body": body}).json()["event_id"]

        def read(name, event):
            http("POST", f"{room}/receipt/m.read/{quote(event, safe='')}", headers=people[name][1], json={})
            # Receipts are timed by the homeserver: keep them apart.
            time.sleep(.05)

        events = [send(line) for line in LINES]
        for name in ("Sam", "Uma", "Victor", "Wren"):
            read(name, events[2])
        for name in ("Theodore", "Rosa"):
            read(name, events[4])
        print(f"Synapse at {hs}: Quinn in lounge with Pippa and six readers", flush=True)
        world = dict(tmp=tmp, profile=tmp / "seed", fixture=fixture, events=events, read=read, send=send)
        run(args.shots, world)
    finally:
        if synapse:
            synapse.terminate()
            synapse.wait(timeout=20)
        shutil.rmtree(tmp, ignore_errors=True)


def run(shots, world):
    release = Path(os.environ.get("UNTETHERED_QA_UI_CLIENT") or ROOT / "rust-client/target/release/untethered-iced")
    assert release.is_file(), "cargo build --release first (debug builds panic under synthetic input)"
    events, read = world["events"], world["read"]
    with session(world, release) as (kde, c):
        def receipts():
            """Each row's pictures in the control map: event -> control."""
            return {n[len("receipts-"):]: ctl for n, ctl in c.layout.controls().items() if n.startswith("receipts-")}

        def tips():
            return {event: ctl["tip"] for event, ctl in receipts().items()}

        def lines(dark=True):
            """Where each line's first word is: word -> (x, y)."""
            found = {}
            for w, x, y in c.words(c.feed(), dark):
                found.setdefault(w, (x, y))
            return {w: found.get(w) for w in WORDS + ["sixth"]}

        def seen_text(dark=True):
            return sum(1 for w, _, _ in c.words(c.feed(), dark) if w == "seen")

        def choose(style):
            c.page("appearance", f"receipts-{style}")
            tap(kde, *c.layout.wait(f"receipts-{style}"))
            c.wait_for(f"{style} chosen", lambda: c.layout.state(f"receipts-{style}") == "selected", 10)
            c.wait_for(f"{style} in settings.json", lambda: c.local().get("receipts") == style, 10)

        try:
            c.open_lounge()
            c.park()
            c.wait_for("Seen by under the third and fifth lines", lambda: seen_text() >= 2, 30)
            assert not receipts(), f"pictures while Seen by is chosen: {tips()}"
            save(shots, "text", c.grab())
            c.page("appearance", "receipts-text")
            assert c.layout.state("receipts-text") == "selected", c.layout.missing()
            assert "receipts" not in c.local(), "nothing saved before a choice"
            print("Default: Seen by text under the read lines, no pictures; Appearance shows Seen by chosen",
                  flush=True)

            choose("pictures")
            c.park()
            save(shots, "appearance", c.grab())
            c.close()
            c.park()
            want = {events[2]: "Seen by Wren, Victor, Uma and Sam", events[4]: "Seen by Rosa and Theodore"}
            c.wait_for("pictures on the third and fifth lines", lambda: tips() == want, 15)
            third = receipts()[events[2]]
            assert "+2" in third["text"], f"the third line's count: {third['text']!r}"
            assert "+" not in receipts()[events[4]]["text"]
            assert seen_text() == 0, "Seen by text beside the pictures"
            im = c.grab()
            save(shots, "pictures-dark", im)
            at = lines()
            for event, word in ((events[2], "third"), (events[4], "fifth")):
                left, top, right, bottom = c.layout.box(receipts()[event])
                assert right >= BOX[2] - 40, f"{word}: the pictures end at x={right}, not at the chat's right"
                assert top - 8 <= at[word][1] <= bottom + 8, \
                    f"{word}: pictures {top}-{bottom}, the line at y={at[word][1]}"
            print(f"Pictures: on the third line (two and +2, {want[events[2]]}) and the fifth ({want[events[4]]}), "
                  "at the chat's right beside each line; not Quinn, not Pippa; saved in settings.json", flush=True)

            # Sam reads on: the pictures move, the text stays put.
            before = lines()
            read("Sam", events[4])
            want = {events[2]: "Seen by Wren, Victor and Uma", events[4]: "Seen by Sam, Rosa and Theodore"}
            c.wait_for("Sam's picture on the fifth line", lambda: tips() == want, 15)
            assert "+" not in receipts()[events[2]]["text"], "three readers show three pictures"
            time.sleep(.5)
            after = lines()
            assert after == before, f"lines moved as Sam's receipt came: {before} -> {after}"
            # A new line, then Theodore reads it.
            sixth = world["send"](SIXTH)
            c.wait_for("the sixth line", lambda: lines()["sixth"], 15)
            time.sleep(1)
            before = lines()
            read("Theodore", sixth)
            want = {events[2]: "Seen by Wren, Victor and Uma", events[4]: "Seen by Sam and Rosa",
                    sixth: "Seen by Theodore"}
            c.wait_for("Theodore's picture on the sixth line", lambda: tips() == want, 15)
            time.sleep(.5)
            after = lines()
            assert after == before, f"lines moved as Theodore's receipt came: {before} -> {after}"
            save(shots, "moved", c.grab())
            print("Live: Sam's picture moved to the fifth line and Theodore's to the new sixth, "
                  "no line of text moved", flush=True)

            # Hover names them, under the pictures, where the row's toolbar
            # (which rises above the row, left of them) can't cover it: a
            # short "Seen by Theodore" too. A click lists them; Escape
            # closes the list.
            def hover_tip(event, name):
                at = c.layout.centre(receipts()[event])
                kde.actions("pointer", [{"type": "pointerMove", "x": at[0], "y": at[1]}])
                time.sleep(1.5)
                tip = {w for w, _, _ in c.words((BOX[2] - 420, at[1] + 8, BOX[2], at[1] + 60))}
                save(shots, f"tooltip-{name}", c.grab())
                return at, tip
            _, tip = hover_tip(sixth, "short")
            assert {"seen", "theodore"} <= tip, f"the short tooltip reads {sorted(tip)}"
            at, tip = hover_tip(events[2], "long")
            assert {"seen", "wren", "victor", "uma"} <= tip, f"the tooltip reads {sorted(tip)}"
            tap(kde, *at)
            c.wait_for("the readers' list", lambda: c.layout.get("readers"), 10)
            names = [ctl["text"] for _, ctl in sorted(
                (n, ctl) for n, ctl in c.layout.controls().items() if n.startswith("reader-"))]
            # Each row reads "W Wren Today at 15:28" (a picture without one
            # shows initials).
            who = [next((w for w in n.split() if w in ("Wren", "Victor", "Uma", "Sam")), None) for n in names]
            assert who == ["Wren", "Victor", "Uma"], names
            assert all("Today at" in n for n in names), names
            assert c.layout.state(f"receipts-{events[2]}") == "open"
            save(shots, "list", c.grab())
            kde.keys(("Down", ESCAPE), ("Up", ESCAPE))
            c.wait_for("the list closed", lambda: not c.layout.get("readers"), 10)
            print(f"Hover: the tooltip names Wren, Victor and Uma; a click lists {who}, each 'Today at …'; "
                  "Escape closes it",
                  flush=True)

            # Every theme.
            for name in ("light", "ash", "onyx", "dark"):
                c.page("appearance", f"theme-{name}")
                tap(kde, *c.layout.wait(f"theme-{name}"))
                c.wait_for(f"{name} chosen", lambda: c.layout.state(f"theme-{name}") == "selected", 10)
                c.close()
                c.park()
                save(shots, f"pictures-{name}", c.grab())
                assert tips() == want, f"{name}: {tips()}"
            print("Themes: the pictures show in Light, Ash, Onyx and Dark (screenshots)", flush=True)

            c.restart()
            c.open_lounge()
            c.park()
            c.wait_for("pictures after a restart", lambda: tips() == want, 30)
            assert seen_text() == 0
            print("Restarted: still pictures, as saved", flush=True)

            choose("text")
            c.close()
            c.park()
            c.wait_for("the pictures gone", lambda: not receipts(), 10)
            c.wait_for("Seen by text back", lambda: seen_text() >= 3, 10)
            save(shots, "text-again", c.grab())
            print("Back on Seen by: the text under the three read lines, no pictures", flush=True)
        except Exception:
            save(shots, "failure", c.grab())
            raise
    print("PASS: read receipts show as Seen by text or as profile pictures, switched live on Appearance and "
          "kept on this device; the pictures sit on each reader's newest read line, move as receipts arrive "
          "without moving text, name their readers and list them with times", flush=True)


if __name__ == "__main__":
    main()
