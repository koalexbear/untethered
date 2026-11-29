"""Rebindable shortcuts and Discord's other defaults (ROADMAP S1, calls
plan Keybinds), live against a disposable Synapse.

Build the debug client (it seeds the profile) and the release client (it
runs the UI). From the checkout:
  uv run -q --python 3.13 --with matrix-synapse --with requests --with websocket-client \
    --with playwright --with pillow python scripts/qa_keybinds.py --shots DIR

The account has media-proof and a space, Zephyr Hall, with alder-den and
quartz-lab (in that order). The release client in a private KWin session,
driven by the keyboard and the QA control map, must:
- open media-proof with Ctrl+K;
- move with Alt+Down and Alt+Up through the channel list, around at the ends,
  and with Ctrl+Alt+Down and Up through the rail (direct messages, every
  room, Zephyr Hall), each showing its room in the window title;
- open and close the mentions inbox with Ctrl+I, the emoji picker with
  Ctrl+E and Ctrl+/'s list; toggle mute and deafen with Ctrl+Shift+M and D;
- on User Settings' Keybinds page, rebind Find or start a conversation to
  Ctrl+J with the binding dialog (keybinds.json), and refuse Ctrl+J for
  Emoji picker, naming the shortcut that has it;
- after a restart, open the quick switcher with Ctrl+J and not with Ctrl+K;
  Reset brings Ctrl+K back.
--shots DIR keeps screenshots; UNTETHERED_QA_UI_CLIENT runs another client
build. From a worktree, point UNTETHERED_BACKEND at the main checkout's
`.dev/backends/…/gomuks` and KWIN_INPUTSYNTH at its inputsynth.
"""
import argparse
import contextlib
import json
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
from qa_matrix_sdk import SERVER_NAME, http  # noqa: E402
from qa_media_previews import homeserver, interop, tap  # noqa: E402

WINDOW = (0, 0, 1180, 900)
TITLE_BAR = 28
# WebDriver key values, as escapes (a pasted private-use character can
# silently become nothing).
CONTROL, SHIFT, ALT = "", "", ""
ENTER, ESCAPE, UP, DOWN = "", "", "", ""


def main():
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("--shots", type=Path)
    args = args.parse_args()
    os.umask(0o077)
    tmp = Path(tempfile.mkdtemp(prefix="untethered-keybinds-"))
    synapse = None
    try:
        synapse, hs = homeserver(tmp)
        api = hs + "/_matrix/client/v3"
        _, hdr = interop().seed(tmp, hs, encrypted=False)

        def room(name, **extra):
            return http("POST", api + "/createRoom", headers=hdr,
                        json={"name": name, "preset": "private_chat", **extra}).json()["room_id"]
        space = room("Zephyr Hall", creation_content={"type": "m.space"})
        for order, name in (("01", "alder-den"), ("02", "quartz-lab")):
            child = room(name)
            http("PUT", f"{api}/rooms/{quote(space, safe='')}/state/m.space.child/{quote(child, safe='')}",
                 headers=hdr, json={"via": [SERVER_NAME], "order": order})
            http("PUT", f"{api}/rooms/{quote(child, safe='')}/send/m.room.message/{secrets.token_hex(8)}",
                 headers=hdr, json={"msgtype": "m.text", "body": f"Hello from {name}"})
        print(f"Synapse at {hs}: media-proof, and Zephyr Hall with alder-den and quartz-lab", flush=True)
        look(tmp, args.shots)
        print("PASS: Discord's shortcuts work by default, a shortcut rebinds on the Keybinds page, a clash is "
              "refused naming its shortcut, and the new combination (not the old) works after a restart", flush=True)
    finally:
        if synapse:
            synapse.terminate()
            synapse.wait(timeout=20)
        shutil.rmtree(tmp, ignore_errors=True)


def look(tmp, shots):
    from qa_kwin import KWin
    from qa_layout import Layout
    from qa_native_paste import isolated_env, wait_for
    release = Path(os.environ.get("UNTETHERED_QA_UI_CLIENT") or ROOT / "rust-client/target/release/untethered-iced")
    assert release.is_file(), "cargo build --release first (debug builds panic under synthetic input)"
    os.environ["UNTETHERED_QA_CLIENT"] = str(release)
    ui = tmp / "ui"
    ui.mkdir()
    profile = tmp / "seed"
    layout_file = tmp / "map.json"
    with contextlib.ExitStack() as stack:
        env = isolated_env(ui, None, "wayland")
        env.update(UNTETHERED_PROFILE=str(profile), UNTETHERED_KEYRING="off", UNTETHERED_QA_LAYOUT=str(layout_file))
        kde = KWin(stack, ui, ROOT, None, env=env)
        layout = Layout(layout_file, origin=(WINDOW[0], WINDOW[1] + TITLE_BAR))
        win = None

        def place():
            nonlocal win
            win = wait_for("client window", lambda: kde.window("Untethered"), 60)
            kde.position(win, *WINDOW)
            wait_for("the user panel", lambda: layout.get("user-settings"), 90)
            # A new KWin window takes keys only after a click into it: the
            # composer's line.
            wait_for("a room open", lambda: "·" in title() and not title().endswith("Rooms"), 60)
            tap(kde, 700, 847)
            time.sleep(.5)

        def title():
            return kde.command("kdotool", "getwindowname", win, check=False).stdout.strip()

        def room():
            """The open room, as the window title names it."""
            return title().split("·")[-1].strip()

        def shot(name):
            if shots:
                shots.mkdir(parents=True, exist_ok=True)
                kde.capture().crop(WINDOW).save(shots / f"keybinds-{name}.png")

        def combo(*keys):
            """Press `keys` together, the last one last."""
            kde.keys(*[("Down", k) for k in keys], *[("Up", k) for k in reversed(keys)])
            time.sleep(.35)

        def opens(what, name, *keys):
            combo(*keys)
            wait_for(what, lambda: room() == name, 10)

        def press(name, timeout=20):
            tap(kde, *wait_for(f"{name} in the control map", lambda: layout.find(name), timeout))

        def reveal(name):
            """`name`'s centre once the settings page shows it whole (the
            wheel turns the page toward it)."""
            wait_for(f"{name} in the control map", lambda: layout.get(name), 20)
            for _ in range(30):
                if layout.inside(name, "settings-page"):
                    return layout.find(name)
                c, area = layout.get(name), layout.get("settings-page")
                x, y = layout.centre(area)
                kde.actions("wheel", [{"type": "scroll", "x": x, "y": y, "deltaX": 0,
                                       "deltaY": 120 if c["y"] > area["y"] else -120}])
                kde.actions("pointer", [{"type": "pointerMove", "x": x + 2, "y": y + 2}])
                time.sleep(.5)
            raise RuntimeError(f"{name} never showed on the page; {layout.missing()}")

        def keybinds_page():
            if not layout.get("settings-close"):
                press("user-settings")
            press("settings-keybinds")
            wait_for("the Keybinds page", lambda: layout.state("settings-keybinds") == "selected"
                     and layout.get("kb-keys:quick-switcher"), 15)

        def keys_of(action):
            return (layout.get(f"kb-keys:{action}") or {}).get("tip")

        def record(action, *keys):
            tap(kde, *reveal(f"kb-record:{action}"))
            wait_for(f"the binding dialog for {action}", lambda: (layout.get("kb-dialog") or {}).get("tip") == action, 8)
            combo(*keys)

        def saved():
            try:
                return json.loads((profile / "keybinds.json").read_text())
            except (FileNotFoundError, ValueError):
                return None

        try:
            place()
            # --- Discord's defaults ----------------------------------------------
            combo(CONTROL, "k")
            wait_for("the quick switcher", lambda: layout.get("switcher"), 10)
            kde.type("media")
            time.sleep(.6)
            kde.keys(("Down", ENTER), ("Up", ENTER))
            wait_for("media-proof open", lambda: room() == "media-proof" and not layout.get("switcher"), 15)
            print("Ctrl+K: the quick switcher opened media-proof", flush=True)
            # Every room's list, by name: alder-den, media-proof, quartz-lab.
            opens("Alt+Down: the next channel", "quartz-lab", ALT, DOWN)
            opens("Alt+Down at the end: around to the first", "alder-den", ALT, DOWN)
            opens("Alt+Up at the start: around to the last", "quartz-lab", ALT, UP)
            opens("Alt+Up: the previous channel", "media-proof", ALT, UP)
            print("Alt+Down and Alt+Up moved through the channel list and around: quartz-lab, alder-den, "
                  "quartz-lab, media-proof", flush=True)
            # The rail: direct messages (none here), every room, Zephyr Hall.
            opens("Ctrl+Alt+Down: Zephyr Hall's first channel", "alder-den", CONTROL, ALT, DOWN)
            combo(CONTROL, ALT, DOWN)
            wait_for("Ctrl+Alt+Down: around to direct messages, none here", lambda: room() == "Rooms", 10)
            opens("Ctrl+Alt+Down: every room, where media-proof was open", "media-proof", CONTROL, ALT, DOWN)
            combo(CONTROL, ALT, UP)
            wait_for("Ctrl+Alt+Up: direct messages", lambda: room() == "Rooms", 10)
            opens("Ctrl+Alt+Up: Zephyr Hall again", "alder-den", CONTROL, ALT, UP)
            opens("Ctrl+Alt+Up: every room", "media-proof", CONTROL, ALT, UP)
            print("Ctrl+Alt+Down and Up moved through the rail: Zephyr Hall (alder-den), direct messages, every "
                  "room (media-proof), and back", flush=True)
            tap(kde, 700, 847)
            combo(CONTROL, "i")
            wait_for("Ctrl+I: the mentions inbox", lambda: room() == "Mentions", 10)
            combo(CONTROL, "i")
            wait_for("Ctrl+I again: back to media-proof", lambda: room() == "media-proof", 10)
            combo(CONTROL, "e")
            wait_for("Ctrl+E: the emoji picker", lambda: layout.get("emoji-picker"), 10)
            shot("emoji-picker")
            combo(CONTROL, "e")
            wait_for("Ctrl+E again: closed", lambda: not layout.get("emoji-picker"), 10)
            combo(CONTROL, "/")
            wait_for("Ctrl+/: the shortcut list", lambda: layout.get("shortcuts-dialog"), 10)
            shot("shortcut-list")
            combo(ESCAPE)
            wait_for("Escape closing the list", lambda: not layout.get("shortcuts-dialog"), 10)
            print("Ctrl+I opened and closed the mentions inbox, Ctrl+E the emoji picker, Ctrl+/ the shortcut list",
                  flush=True)
            assert layout.state("mute") == "off" and layout.state("deafen") == "off", layout.missing()
            combo(CONTROL, SHIFT, "m")
            wait_for("Ctrl+Shift+M: muted", lambda: layout.state("mute") == "on", 10)
            combo(CONTROL, SHIFT, "m")
            wait_for("Ctrl+Shift+M again: unmuted", lambda: layout.state("mute") == "off", 10)
            combo(CONTROL, SHIFT, "d")
            wait_for("Ctrl+Shift+D: deafened", lambda: layout.state("deafen") == "on", 10)
            combo(CONTROL, SHIFT, "d")
            wait_for("Ctrl+Shift+D again: undeafened", lambda: layout.state("deafen") == "off", 10)
            print("Ctrl+Shift+M and Ctrl+Shift+D toggled mute and deafen in the user panel, before any call",
                  flush=True)

            # --- Rebinding --------------------------------------------------------
            keybinds_page()
            assert keys_of("quick-switcher") == "Ctrl+K", keys_of("quick-switcher")
            assert keys_of("next-channel") == "Alt+↓", keys_of("next-channel")
            assert layout.state("kb-keys:global-mute") == "unset", "Toggle mute in any app starts unset"
            assert layout.state("kb-reset:quick-switcher") == "", "nothing to reset yet"
            record("quick-switcher", CONTROL, "j")
            wait_for("Ctrl+J bound", lambda: not layout.get("kb-dialog") and keys_of("quick-switcher") == "Ctrl+J", 10)
            wait_for("Ctrl+J in keybinds.json", lambda: saved() == {"quick-switcher": "CTRL+j"}, 10)
            assert layout.state("kb-reset:quick-switcher") == "changed"
            shot("rebound")
            print("Keybinds: Find or start a conversation recorded as Ctrl+J; keybinds.json holds only that change",
                  flush=True)
            record("emoji-picker", CONTROL, "j")
            note = wait_for("the clash refused", lambda: layout.state("kb-note") == "refused"
                            and layout.get("kb-note")["tip"], 10)
            assert "Find or start a conversation" in note and "Ctrl+J" in note, note
            assert layout.get("kb-dialog"), "the dialog listens on"
            shot("clash")
            combo(ESCAPE)
            wait_for("Escape closing the dialog only", lambda: not layout.get("kb-dialog"), 10)
            assert layout.get("settings-close"), "Escape closed User Settings too"
            assert keys_of("emoji-picker") == "Ctrl+E", keys_of("emoji-picker")
            assert saved() == {"quick-switcher": "CTRL+j"}, saved()
            print(f"Ctrl+J for Emoji picker was refused ({note!r}); Escape closed the dialog, not User Settings, "
                  "and Emoji picker kept Ctrl+E", flush=True)
            press("settings-close")
            wait_for("User Settings closed", lambda: not layout.get("settings-close"), 10)

            # --- Restart: the new combination works, the old doesn't ---------------
            layout_file.unlink(missing_ok=True)
            kde.restart_native()
            place()
            combo(CONTROL, "k")
            time.sleep(2)
            assert not layout.get("switcher"), "Ctrl+K still opened the quick switcher"
            combo(CONTROL, "j")
            wait_for("Ctrl+J: the quick switcher", lambda: layout.get("switcher"), 10)
            shot("restarted-switcher")
            combo(ESCAPE)
            wait_for("Escape closing it", lambda: not layout.get("switcher"), 10)
            print("Restarted: Ctrl+K did nothing and Ctrl+J opened the quick switcher", flush=True)
            keybinds_page()
            assert keys_of("quick-switcher") == "Ctrl+J", keys_of("quick-switcher")
            tap(kde, *reveal("kb-reset:quick-switcher"))
            wait_for("Reset: Ctrl+K again", lambda: keys_of("quick-switcher") == "Ctrl+K", 10)
            wait_for("keybinds.json without the change", lambda: saved() == {}, 10)
            press("settings-close")
            wait_for("User Settings closed", lambda: not layout.get("settings-close"), 10)
            combo(CONTROL, "k")
            wait_for("Ctrl+K: the quick switcher again", lambda: layout.get("switcher"), 10)
            combo(ESCAPE)
            print("Reset brought Ctrl+K back (keybinds.json now empty) and it opened the quick switcher", flush=True)
        except Exception:
            shot("failure")
            print("Window title:", title() if win else None, "·", layout.missing(), flush=True)
            raise


if __name__ == "__main__":
    main()
