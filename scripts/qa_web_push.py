"""Closed-tab push: real Synapse pusher, Chromium subscription, service worker,
Dunst notification and click. A local gateway receives the Matrix push;
CDP delivers its Sygnal-shaped payload instead of using Google's network.
Run after scripts/rust-web.sh --release, with qa_browser_alerts dependencies.
"""
from base64 import urlsafe_b64encode
from contextlib import ExitStack
from http.server import ThreadingHTTPServer
import json
import os
from pathlib import Path
from queue import Queue, Empty
import secrets
import shutil
import struct
import tempfile
import threading
from urllib.parse import quote

from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat
from playwright.sync_api import sync_playwright
from qa_matrix_sdk import http, register
from qa_matrix_sdk_web import Quiet, VIEWPORT, wait_for, words
from qa_media_previews import homeserver, interop
from qa_native_paste import isolated_env, start_display
from qa_room_alerts import NotificationDesktop
from qa_web_login import login_client

DIST = Path(__file__).resolve().parents[1] / "rust-client/web/dist"
APP = "io.github.koalexbear.untethered.web"


def serve(stack, pushes):
    public = ec.generate_private_key(ec.SECP256R1()).public_key()
    key = urlsafe_b64encode(public.public_bytes(Encoding.X962, PublicFormat.UncompressedPoint)).decode().rstrip("=")

    class Handler(Quiet):
        def __init__(self, *args, **kwargs):
            super().__init__(*args, directory=DIST, **kwargs)

        def reply(self, body, mime):
            self.send_response(200)
            self.send_header("Content-Type", mime)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):
            if self.path == "/":
                html = (DIST / "index.html").read_text()
                for field, value in [("url", origin + "/_matrix/push/v1/notify"), ("key", key)]:
                    html = html.replace(f'name="untethered-push-{field}" content=""',
                                        f'name="untethered-push-{field}" content="{value}"')
                self.reply(html.encode(), "text/html")
            elif self.path == "/control":
                self.reply(b"<title>Test control</title>", "text/html")
            else:
                super().do_GET()

        def do_POST(self):
            body = self.rfile.read(int(self.headers["Content-Length"]))
            if self.path == "/checkin":
                # Chromium's check-in protobuf: stats_ok, android_id, security_token.
                self.reply(b"\x08\x01\x39" + struct.pack("<Q", 111) + b"\x41" + struct.pack("<Q", 222),
                           "application/x-protobuf")
            elif self.path == "/register":
                self.reply(b"token=local-test-token", "text/plain")
            elif self.path == "/_matrix/push/v1/notify":
                notice = json.loads(body)["notification"]
                if notice.get("event_id"):
                    pushes.put(notice)
                self.reply(b'{"rejected":[]}', "application/json")
            else:
                self.send_error(404)

    srv = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", 0), Handler))
    origin = f"http://127.0.0.1:{srv.server_port}"
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    stack.callback(srv.shutdown)
    return origin


def toggle(page, enabled):
    page.mouse.click(288, VIEWPORT["height"] - 29)
    def click(word, predicate):
        pos = wait_for(word, lambda: next(((x, y) for w, x, y in words(page) if w == word and predicate(x)), None))
        page.mouse.click(*pos)
    click("notifications", lambda x: x < 400)
    click("disable" if enabled else "enable", lambda x: x > 750)


def main():
    with tempfile.TemporaryDirectory(prefix="closed-tab-push-") as directory, ExitStack() as stack:
        tmp = Path(directory)
        pushes = Queue()
        web = serve(stack, pushes)
        synapse, hs = homeserver(tmp, extra="ip_range_whitelist: ['127.0.0.1']\n")
        stack.callback(synapse.wait, timeout=20)
        stack.callback(synapse.terminate)
        fixture, hdr = interop().seed(tmp, hs, encrypted=False)
        user = http("GET", hs + "/_matrix/client/v3/account/whoami", headers=hdr).json()["user_id"]
        _, _, other = register(hs, "sender" + secrets.token_hex(4))
        room = http("POST", hs + "/_matrix/client/v3/createRoom", headers=other,
                    json={"name": "push-target", "invite": [user]}).json()["room_id"]
        api = hs + "/_matrix/client/v3/rooms/" + quote(room, safe="")

        def mention():
            return http("PUT", api + "/send/m.room.message/" + secrets.token_hex(8), headers=other,
                        json={"body": "Tangerine", "msgtype": "m.text",
                              "m.relates_to": {"rel_type": "m.thread", "event_id": root,
                                               "is_falling_back": True, "m.in_reply_to": {"event_id": root}},
                              "m.mentions": {"user_ids": [user]}}).json()["event_id"]

        def pushers():
            return [p for p in http("GET", hs + "/_matrix/client/v3/pushers", headers=hdr).json()["pushers"]
                    if p["app_id"] == APP]

        env = isolated_env(tmp, None, "x11")
        start_display(stack, tmp, env, "x11", 1520, 1050)
        desk = NotificationDesktop(stack, tmp, env)
        pw = stack.enter_context(sync_playwright())
        ctx = pw.chromium.launch_persistent_context(tmp / "chromium", executable_path=shutil.which("chromium"),
            env=env, headless=False, viewport=VIEWPORT, ignore_default_args=["--disable-background-networking"],
            args=["--ozone-platform=x11", "--enable-features=NativeNotifications", "--enable-unsafe-swiftshader",
                  "--gcm-checkin-url=" + web + "/checkin", "--gcm-registration-url=" + web + "/register"])
        stack.callback(ctx.close)
        ctx.grant_permissions(["notifications"], origin=web)
        control = ctx.pages[0]
        control.goto(web + "/control")
        cdp = ctx.new_cdp_session(control)
        regs = {}
        cdp.on("ServiceWorker.workerRegistrationUpdated", lambda e: regs.update(
            (r["scopeURL"], r["registrationId"]) for r in e["registrations"] if not r["isDeleted"]))
        cdp.send("ServiceWorker.enable")
        page = ctx.new_page()
        login_client(page, web + "/", fixture)
        http("POST", api + "/join", headers=hdr, json={})
        root = http("PUT", api + "/send/m.room.message/root", headers=hdr,
                    json={"body": "Citrus", "msgtype": "m.text"}).json()["event_id"]
        toggle(page, False)
        pusher = wait_for("Matrix HTTP pusher", pushers)[0]
        sub = page.evaluate("async () => (await (await navigator.serviceWorker.ready).pushManager.getSubscription()).toJSON()")
        assert pusher["pushkey"] == sub["keys"]["p256dh"]
        assert pusher["data"]["endpoint"] == sub["endpoint"] and pusher["data"]["auth"] == sub["keys"]["auth"]
        page.wait_for_function("k => JSON.parse(localStorage.getItem(k))?.enabled", arg="untethered-push:" + web + "/")
        page.close()
        assert ctx.pages == [control]
        eid = mention()
        notice = pushes.get(timeout=45)
        assert (notice["room_id"], notice["event_id"]) == (room, eid) and "content" not in notice
        device = next(d for d in notice["devices"] if d["app_id"] == APP)
        payload = dict(device["data"]["default_payload"], room_id=room, event_id=eid)
        cdp.send("ServiceWorker.deliverPushMessage", {
            "origin": web, "registrationId": regs[web + "/"], "data": json.dumps(payload)})
        with ctx.expect_page(timeout=30000) as opened:
            desk.popup("New activity in a room", appname="Chromium", activate=True)
        page = opened.value
        page.wait_for_function("document.title.includes('push-target')", timeout=60000)
        wait_for("the notified reply in the thread panel",
                 lambda: any(w == "tangerine" and x > 860 for w, x, _ in words(page)))
        assert page.evaluate("!location.hash")
        assert desk.count() == 1, desk.log.read_text()
        toggle(page, True)
        wait_for("pusher removal", lambda: not pushers())
        assert page.evaluate("async () => !(await (await navigator.serviceWorker.ready).pushManager.getSubscription())")
        page.close()
        mention()
        try:
            pushes.get(timeout=5)
        except Empty:
            pass
        else:
            raise AssertionError("disabled pusher received a mention")
        assert desk.count() == 1, desk.log.read_text()
        print("PASS: Synapse sent a mention to the configured gateway after the app closed; Chromium "
              "displayed one popup, its click opened the exact thread reply, and disabling removed the subscription and pusher.")


if __name__ == "__main__":
    main()
