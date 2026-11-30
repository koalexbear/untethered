"""Editing with the keyboard, live against a disposable Synapse.

Build the debug client (it seeds the profile) and the release client (it
runs the UI). From the checkout:
  uv run --python 3.13 --with matrix-synapse --with requests --with websocket-client \
    --with playwright --with pillow python scripts/qa_edit_focus.py

The test account (shown as Quill) shares an unencrypted room, general, with
Enzo, so what the client sends can be read straight from Synapse. Quill's
newest message there has two lines. The release client in a private KWin
session (as qa_kwin.py needs) must:
- open that message for editing on ↑ in the empty composer with the cursor
  after its last character: words typed straight away end the second line;
- give the composer the keyboard back however the edit box closes: Enter
  (also with the text unchanged), Escape, the "cancel" and "save edit"
  links, and an Escape after clicking the messages. Each time, words typed
  at once and Enter send a new message, and the keyboard stays in the
  composer when an edit that was still saving lands.
The composer is clicked once, before the first ↑; nothing is clicked to
type after that. --shots DIR keeps the screenshots; UNTETHERED_QA_UI_CLIENT
runs another client build.
"""
import argparse
import contextlib
import os
from pathlib import Path
import secrets
import shutil
import sys
import tempfile
import time
from urllib.parse import quote

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from qa_matrix_sdk import http, register  # noqa: E402
from qa_media_previews import homeserver, interop, tap  # noqa: E402
from qa_ui import CHAT_X, Ui, clean  # noqa: E402

WINDOW = (0, 0, 1180, 900)
TITLE_BAR = 28
MAIN = (330, 40, 1180, 900)
COMPOSER = (CHAT_X, 820, 1180, 875)
# WebDriver keys, written as escapes (a pasted private-use character can go missing).
ENTER, ESCAPE, UP, CONTROL = "", "", "", ""
FIRST, SECOND = "alpha first line", "omega second line"
LINK = (0x00, 0xA8, 0xFC)  # Dark's text_link: "cancel" and "save edit" under the edit box


def near(pixel, colour, slack=50):
    return all(abs(a - b) < slack for a, b in zip(pixel[:3], colour))


def main():
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("--shots", type=Path)
    args = args.parse_args()
    os.umask(0o077)
    tmp = Path(tempfile.mkdtemp(prefix="untethered-edit-focus-"))
    synapse = None
    try:
        synapse, hs = homeserver(tmp)
        _, hdr = interop().seed(tmp, hs, encrypted=False)
        me = http("GET", hs + "/_matrix/client/v3/account/whoami", headers=hdr).json()["user_id"]
        enzo, _, enzo_hdr = register(hs, "enzo" + secrets.token_hex(3))
        for user, h, name in ((me, hdr, "Quill"), (enzo, enzo_hdr, "Enzo")):
            http("PUT", f"{hs}/_matrix/client/v3/profile/{quote(user, safe='')}/displayname",
                 headers=h, json={"displayname": name})
        general = http("POST", hs + "/_matrix/client/v3/createRoom", headers=hdr, json={
            "name": "general", "preset": "private_chat", "invite": [enzo]}).json()["room_id"]
        path = f"{hs}/_matrix/client/v3/rooms/{quote(general, safe='')}"
        http("POST", f"{path}/join", headers=enzo_hdr, json={})

        def say(body, h):
            txn = secrets.token_hex(8)
            return http("PUT", f"{path}/send/m.room.message/{txn}", headers=h,
                        json={"msgtype": "m.text", "body": body}).json()["event_id"]

        for n in range(1, 21):
            say(f"filler {n}", enzo_hdr)
        two_lines = say(f"{FIRST}\n{SECOND}", hdr)
        print(f"Synapse at {hs}: {me} (Quill) with {enzo} (Enzo) in general", flush=True)
        look(tmp, args.shots, hs, hdr, me, general, two_lines)
        print("PASS: ↑ opens the last message with the cursor after its last character, and Enter, "
              "Enter unchanged, Escape, the cancel and save links and Escape after a click away all "
              "give the composer the keyboard back", flush=True)
    finally:
        if synapse:
            synapse.terminate()
            synapse.wait(timeout=20)
        shutil.rmtree(tmp, ignore_errors=True)


def look(tmp, shots, hs, hdr, me, general, two_lines):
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
            im = kde.capture().crop(WINDOW).convert("RGB")
            if shots:
                shots.mkdir(parents=True, exist_ok=True)
                im.save(shots / f"{name}.png")
            return im

        def words(rect=MAIN):
            return [(clean(w), x, y) for w, x, y in kde.words(rect)]

        def exact(text, rect=MAIN):
            return next(((x, y) for w, x, y in words(rect) if w == text), None)

        def press(*keys):
            kde.keys(*[("Down", k) for k in keys], *[("Up", k) for k in reversed(keys)])

        def mine(check, label, timeout=30):
            """Our newest message event in general whose content passes `check`."""
            def found():
                chunk = http("GET", f"{hs}/_matrix/client/v3/rooms/{quote(general, safe='')}/messages"
                             "?dir=b&limit=30", headers=hdr).json()["chunk"]
                return next((e for e in chunk if e["sender"] == me and e["type"] == "m.room.message"
                             and check(e["content"])), None)
            return wait_for(label, found, timeout)

        def sent(body, label):
            return mine(lambda c: c.get("body") == body and "m.relates_to" not in c, label)

        def edits():
            chunk = http("GET", f"{hs}/_matrix/client/v3/rooms/{quote(general, safe='')}/messages"
                         "?dir=b&limit=30", headers=hdr).json()["chunk"]
            return [(e["content"]["m.relates_to"]["event_id"], e["content"]["m.new_content"]["body"])
                    for e in chunk if e["sender"] == me
                    and (e["content"].get("m.relates_to") or {}).get("rel_type") == "m.replace"]

        def editor_open():
            # The hint under the edit box: "Escape to cancel · Enter to save edit".
            return exact("cancel") or exact("save")

        def cancel_link():
            """The hint's first link, in the link colour (OCR misses "cancel")."""
            save = exact("save")
            if not save:
                return None
            px = kde.capture().convert("RGB").load()
            xs = sorted({x for x in range(CHAT_X, save[0]) for y in range(save[1] - 6, save[1] + 7)
                         if near(px[x, y], LINK)})
            runs = []
            for x in xs:
                if runs and x - runs[-1][-1] <= 6:
                    runs[-1].append(x)
                else:
                    runs.append([x])
            return ((runs[0][0] + runs[0][-1]) // 2, save[1]) if len(runs) >= 2 else None

        def open_edit(label):
            press(UP)
            try:
                wait_for(f"the edit box ({label})", editor_open, 15)
            except RuntimeError:
                shot(f"no-edit-box-{len(label)}")
                print(f"OCR without the edit box: {[w for w, _, _ in words()]}", flush=True)
                raise
            time.sleep(0.4)

        def closed(label):
            try:
                wait_for(f"the edit box closed ({label})", lambda: not editor_open(), 15)
            except RuntimeError:
                shot("edit-box-still-open")
                print(f"OCR with the edit box still open: {[w for w, _, _ in words()]}", flush=True)
                raise

        def type_and_send(body):
            """Type at once, without clicking anything, and send."""
            kde.type(body)
            press(ENTER)
            return sent(body, f"'{body}' sent from the composer")

        toolbar = Ui(lambda: words(WINDOW), lambda pos: None, lambda: kde.capture().convert("RGB"),
                     width=WINDOW[2], height=WINDOW[3] - TITLE_BAR, origin=(0, TITLE_BAR))
        composer = toolbar.composer()

        # The quick switcher opens general.
        press(CONTROL, "k")
        time.sleep(0.6)
        kde.type("general")
        time.sleep(0.6)
        press(ENTER)
        wait_for("our two-line message", lambda: exact("omega"), 60)
        time.sleep(1.5)
        shot("edit-room")
        # (Not this fixture's test: whether the switcher's focus outlived the
        # timeline loading.)
        kde.type("probe")
        time.sleep(1)
        print(f"after the switcher, typing reached the composer: {bool(exact('probe', COMPOSER))}",
              flush=True)
        tap(kde, *composer)
        kde.select_all()
        press("")  # Backspace
        time.sleep(0.5)
        assert not exact("probe", COMPOSER), "the composer isn't empty"

        # ↑: the cursor after "second line", so typing goes on from there.
        open_edit("↑")
        shot("edit-open")
        kde.type(" tail")
        press(ENTER)
        # Typed while the edit is still saving: the composer has the keyboard.
        kde.type("after enter")
        edit = mine(lambda c: (c.get("m.relates_to") or {}).get("rel_type") == "m.replace", "the edit")
        assert edit["content"]["m.relates_to"]["event_id"] == two_lines, edit
        assert edit["content"]["m.new_content"]["body"] == f"{FIRST}\n{SECOND} tail", edit
        closed("Enter")
        wait_for("the edited text", lambda: exact("tail"), 15)
        # The edit box went away when the edit landed; the keyboard stayed.
        kde.type(" still")
        press(ENTER)
        sent("after enter still", "the composer message typed across the edit landing")
        print("UI: ↑ put the cursor after the last line ('omega second line tail' reached Synapse), "
              "and after Enter typing went on in the composer, also once the edit landed", flush=True)

        # Escape in the edit box.
        open_edit("Escape")
        press(ESCAPE)
        closed("Escape")
        type_and_send("after escape")
        print("UI: Escape closed the edit box and typing went on in the composer", flush=True)

        # Its "cancel" link.
        open_edit("cancel link")
        tap(kde, *wait_for("the cancel link", cancel_link, 10))
        closed("cancel link")
        # (Messages never say "cancel" or "save": the edit box is found by those words.)
        type_and_send("after first link")
        print("UI: the cancel link closed the edit box and typing went on in the composer", flush=True)

        # Its "save edit" link.
        open_edit("save link")
        kde.type(" amended")
        save = wait_for("the save link", lambda: exact("save"), 10)
        tap(kde, *save)
        mine(lambda c: (c.get("m.new_content") or {}).get("body") == "after first link amended",
             "the edit saved by its link")
        closed("save link")
        type_and_send("after second link")
        print("UI: the save edit link saved, and typing went on in the composer", flush=True)

        # Enter with nothing changed closes it, as on Discord, and sends nothing.
        before = edits()
        open_edit("Enter unchanged")
        press(ENTER)
        closed("Enter unchanged")
        type_and_send("after unchanged enter")
        assert edits() == before, f"an unchanged edit was sent: {edits()} after {before}"
        print("UI: Enter with the text unchanged closed the edit box without an edit", flush=True)

        # A click on the messages takes the keyboard from the edit box; the
        # next Escape closes it.
        open_edit("click away")
        row = wait_for("the two-line message", lambda: exact("omega"), 10)
        tap(kde, 820, row[1])
        time.sleep(0.6)
        press(ESCAPE)
        closed("click away and Escape")
        type_and_send("after click away")
        shot("edit-done")
        print("UI: after a click on the messages, Escape closed the edit box and typing went on in "
              "the composer", flush=True)


if __name__ == "__main__":
    main()
