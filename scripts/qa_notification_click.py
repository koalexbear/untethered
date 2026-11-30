"""Click an actual Plasma popup for a Matrix message, with the main window
visible in a different room, then again with it closed to the tray. Build
the release client first; use the same dependencies as qa_voice_messages.py.
"""
from contextlib import ExitStack
import os
from pathlib import Path
import re
import secrets
import tempfile
from urllib.parse import quote

from qa_kwin import KWin
from qa_matrix_sdk import http, register
from qa_media_previews import homeserver, interop
from qa_native_paste import child, isolated_env, wait_for

ROOT = Path(__file__).resolve().parents[1]


def check(tmp, stack):
    synapse, hs = homeserver(tmp)
    stack.callback(synapse.wait, timeout=20)
    stack.callback(synapse.terminate)
    fixture, hdr = interop().seed(tmp, hs, encrypted=False)
    me = http("GET", hs + "/_matrix/client/v3/account/whoami", headers=hdr).json()["user_id"]
    _, _, sender = register(hs, "sender" + secrets.token_hex(3))
    room = http("POST", hs + "/_matrix/client/v3/createRoom", headers=sender,
                json={"name": "orchard", "invite": [me]}).json()["room_id"]
    api = hs + "/_matrix/client/v3/rooms/" + quote(room, safe="")
    env = isolated_env(tmp, None, "wayland")
    # As installed: Plasma uses the desktop-entry hint to identify its app.
    apps = Path(env["XDG_DATA_HOME"]) / "applications"
    apps.mkdir(parents=True, exist_ok=True)
    exe = ROOT / "rust-client/target/release/untethered-iced"
    desktop = "io.github.koalexbear.Untethered.desktop"
    (apps / desktop).write_text(re.sub(r"^Exec=.*$", f"Exec={exe}", (ROOT / desktop).read_text(), flags=re.M))
    os.environ["UNTETHERED_QA_UI_CLIENT"] = str(exe)
    kde = KWin(stack, tmp, ROOT, None, env=env, tray="plasma")
    win = wait_for("client in media-proof", lambda: kde.window("Untethered.*media-proof"), 90)
    kde.position(win, 0, 0, 1180, 880)
    http("POST", api + "/join", headers=hdr, json={})
    def word(rect, text):
        return next(((x, y) for w, x, y in kde.words(rect) if w.casefold() == text.casefold()), None)
    wait_for("orchard in sidebar", lambda: word((72, 40, 325, 780), "orchard"), 30)
    stack.enter_context(child(["zenity", "--info", "--title=Focus target", "--text=Another application"], kde.env))
    other = wait_for("another application", lambda: kde.window("^Focus target"), 15)
    kde.command("kdotool", "windowactivate", other)
    wait_for("other application focused", lambda: kde.command("kdotool", "getactivewindow").stdout.strip() == other)

    def send_and_click(body):
        http("PUT", api + "/send/m.room.message/" + secrets.token_hex(8), headers=sender,
             json={"msgtype": "m.text", "body": body, "m.mentions": {"user_ids": [me]}})
        # The Plasma notification is outside the client's window, on the right.
        at = wait_for("Plasma popup: " + body, lambda: word((1200, 0, 2100, 1000), body), 15)
        kde.click(*at)
        def active():
            target = kde.window("Untethered.*orchard")
            return target if target and kde.command("kdotool", "getactivewindow").stdout.strip() == target else None
        target = wait_for("notified room in the active window", active, 20)
        kde.position(target, 0, 0, 1180, 880)
        # The room's own timeline at the message, highlighted ("Original
        # message" above it).
        wait_for("target message highlighted", lambda: word((312, 40, 1180, 840), body)
                 and word((312, 40, 1180, 840), "original"), 20)
        return target

    win = send_and_click("Tangerine")
    kde.command("kdotool", "windowclose", win)
    wait_for("client in tray", lambda: not kde.window("Untethered.*orchard"), 15)
    send_and_click("Lemonade")
    print("PASS: clicking each Plasma notification scrolled its room's timeline to the message, including from the tray.")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="plasma-click-") as directory, ExitStack() as stack:
        check(Path(directory), stack)
