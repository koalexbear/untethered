"""Click a real thread notification in Linux or open-tab Chromium.

Run after building the debug client. Pass --web DIST for the browser build.
Uses the disposable Synapse, Xvfb and Dunst fixtures from qa_room_alerts.
"""
import argparse
from contextlib import ExitStack, closing
from functools import partial
from http.server import ThreadingHTTPServer
import io
import os
from pathlib import Path
import secrets
import shutil
import sqlite3
import subprocess
import tempfile
from threading import Thread
from urllib.parse import quote

from PIL import Image
from qa_matrix_sdk import http, register
from qa_media_previews import homeserver, interop
from qa_native_paste import child, isolated_env, start_display, wait_for
from qa_room_alerts import NotificationDesktop
from qa_ui import read


def browser(stack, env, dist, fixture):
    from playwright.sync_api import sync_playwright
    from qa_matrix_sdk_web import Quiet, VIEWPORT
    from qa_web_login import login_client

    server = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", 0), partial(Quiet, directory=str(dist))))
    Thread(target=server.serve_forever, daemon=True).start()
    stack.callback(server.shutdown)
    origin = f"http://127.0.0.1:{server.server_port}"
    pw = stack.enter_context(sync_playwright())
    chrome = pw.chromium.launch(executable_path=shutil.which("chromium"), env=env, headless=False,
        args=["--ozone-platform=x11", "--enable-features=NativeNotifications", "--enable-unsafe-swiftshader"])
    stack.callback(chrome.close)
    ctx = chrome.new_context(viewport=VIEWPORT)
    ctx.grant_permissions(["notifications"], origin=origin)
    page = ctx.new_page()
    login_client(page, origin + "/", fixture)
    return page.screenshot


def native(stack, env, desk):
    default = Path(__file__).resolve().parents[1] / "rust-client/target/debug/untethered-iced"
    client = stack.enter_context(child([os.environ.get("UNTETHERED_QA_CLIENT", default)], env))

    def window():
        assert client.poll() is None
        return subprocess.run(["xdotool", "search", "--all", "--pid", str(client.pid),
                               "--onlyvisible", "--name", "Yapwing.*media-proof"],
                              capture_output=True, env=env, text=True).stdout.strip()

    win = wait_for("verified room", window, 45)
    desk.run("xdotool", "windowmove", win, "0", "0", "windowsize", win, "1180", "760")
    desk.focus(win)
    return lambda: subprocess.check_output(["import", "-window", win, "png:-"], env=env, timeout=10)


def check(tmp, stack, args):
    # Both counter checks are initial syncs on the same account. Synapse
    # normally caches that response for two minutes.
    synapse, hs = homeserver(tmp, extra="caches: {sync_response_cache_duration: 0s}\n")
    stack.callback(synapse.wait, timeout=20)
    stack.callback(synapse.terminate)
    fixture, hdr = interop().seed(tmp, hs, encrypted=False)
    api = hs + "/_matrix/client/v3"
    me = http("GET", api + "/account/whoami", headers=hdr).json()["user_id"]
    _, _, peer = register(hs, "sender" + secrets.token_hex(4))
    env = isolated_env(tmp, None, "x11")
    env["ICED_BACKEND"] = "tiny-skia"
    start_display(stack, tmp, env, "x11", 1520, 1050)
    desk = NotificationDesktop(stack, tmp, env)
    shot = browser(stack, env, args.web, fixture) if args.web else native(stack, env, desk)
    room = http("POST", api + "/createRoom", headers=peer,
                json={"name": "orchard", "invite": [me]}).json()["room_id"]
    path = api + "/rooms/" + quote(room, safe="")
    http("POST", path + "/join", headers=hdr, json={})
    root = http("PUT", path + "/send/m.room.message/root", headers=hdr,
                json={"msgtype": "m.text", "body": "Citrus"}).json()["event_id"]
    # A notification from before the room has synced is intentionally ignored.
    def sidebar():
        return any(w.lower() == "orchard" and x < 312
                   for w, x, _ in read(Image.open(io.BytesIO(shot())).convert("RGB")))

    wait_for("the joined room in the sidebar", sidebar)
    reply = http("PUT", path + "/send/m.room.message/reply", headers=peer, json={
        "msgtype": "m.text", "body": "Tangerine", "m.mentions": {"user_ids": [me]},
        "m.relates_to": {"rel_type": "m.thread", "event_id": root, "is_falling_back": True,
                         "m.in_reply_to": {"event_id": root}},
    }).json()["event_id"]

    def counts():
        sync = http("GET", api + "/sync?timeout=0", headers=hdr).json()
        counts = sync["rooms"]["join"][room]["unread_notifications"]
        return counts["notification_count"], counts["highlight_count"]

    def receipts():
        with closing(sqlite3.connect((tmp / "homeserver.db").as_uri() + "?mode=ro", uri=True)) as db:
            return db.execute("SELECT receipt_type, thread_id FROM receipts_linearized "
                              "WHERE room_id=? AND user_id=? AND event_id=?", (room, me, reply)).fetchall()

    wait_for("Tangerine notification", lambda: "Tangerine" in desk.log.read_text() and desk.displayed(), 20)
    assert counts() == (1, 1) and not receipts()
    desk.run(desk.ctl, "action")
    try:
        wait_for("thread-specific receipt", receipts, 15)
        assert receipts() == [("m.read.private", root)]
        wait_for("cleared thread count", lambda: counts() == (0, 0))
    finally:
        if args.shot:
            args.shot.write_bytes(shot())
    print("PASS: the popup opened the reply and a private receipt for its thread cleared the notification.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--web", type=Path)
    parser.add_argument("--shot", type=Path)
    with tempfile.TemporaryDirectory(prefix="thread-alert-") as directory, ExitStack() as stack:
        check(Path(directory), stack, parser.parse_args())
