"""Exercise the browser's semantic controls and canvas in a disposable profile.

Build the native debug client to seed a session, then scripts/rust-web.sh.
Run with the same Python environment as qa_web_video.py. Pass --dist for
a build outside rust-client/web/dist and --shots for visual inspection.
"""
import argparse
from contextlib import ExitStack
from functools import partial
from http.server import ThreadingHTTPServer
import io
from pathlib import Path
import shutil
import tempfile
from threading import Thread
from urllib.parse import quote

from PIL import Image
from playwright.sync_api import sync_playwright

from qa_matrix_sdk import http
from qa_matrix_sdk_web import Quiet, VIEWPORT, words, wait_for
from qa_media_previews import homeserver, interop


def check(tmp, stack, dist, shots):
    synapse, hs = homeserver(tmp)
    stack.callback(synapse.wait, timeout=20)
    stack.callback(synapse.terminate)
    fixture, headers = interop().seed(tmp, hs, encrypted=False)
    endpoint = hs + "/_matrix/client/v3/rooms/" + quote(fixture["room"], safe="")

    def post(key, body, **other):
        return http("PUT", endpoint + "/send/m.room.message/" + key, headers=headers,
                    json={"msgtype": "m.text", "body": body, **other}).json()["event_id"]

    root = post("root", "Saturday plans")
    post("reply", "The river trail", **{"m.relates_to": {
        "rel_type": "m.thread", "event_id": root, "is_falling_back": True,
        "m.in_reply_to": {"event_id": root},
    }})
    post("fonts", "نلتقي في العاشرة · 十時に会いましょう。· 我们十点见。· हम दस बजे मिलेंगे। · 📷 🦊 🧡")
    server = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", 0), partial(Quiet, directory=str(dist))))
    Thread(target=server.serve_forever, daemon=True).start()
    stack.callback(server.shutdown)
    pw = stack.enter_context(sync_playwright())
    browser = pw.chromium.launch(executable_path=shutil.which("chromium"))
    stack.callback(browser.close)
    page = browser.new_page(viewport=VIEWPORT)
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(f"http://127.0.0.1:{server.server_port}/")
    page.wait_for_function("document.title.includes('Preview')", timeout=60000)

    def button(name):
        return page.get_by_role("button", name=name, exact=True)

    def shot(name):
        image = Image.open(io.BytesIO(page.screenshot())).convert("RGB")
        if shots:
            shots.mkdir(parents=True, exist_ok=True)
            image.save(shots / (name + ".png"))
        return image

    page.keyboard.press("Tab")
    assert page.evaluate("document.activeElement.id") == "reader-open"
    page.keyboard.press("Enter")
    button("Sign in to Matrix").click()
    for label, key in [("Homeserver", "server"), ("Matrix username", "username"), ("Password", "password")]:
        page.get_by_label(label, exact=True).fill(fixture[key])
    button("Sign in").click()
    secret = page.get_by_label("Recovery key or passphrase")
    secret.fill(fixture["key"], timeout=60000)
    secret.press("Enter")
    button("#media-proof · Room").click(timeout=60000)
    log = page.get_by_role("log", name="Messages")
    log.get_by_text("Saturday plans", exact=False).wait_for()
    page.get_by_label("Message #media-proof", exact=True).fill("Sent from the keyboard")
    button("Send message").click()
    log.get_by_text("Sent from the keyboard", exact=False).wait_for()
    page.get_by_role("button", name="Open thread").first.click()
    log.get_by_text("The river trail", exact=False).wait_for()
    page.get_by_label("Reply in thread").fill("Thread draft")
    button("Back to room").click()
    page.get_by_role("button", name="Open thread").first.click()
    log.get_by_text("The river trail", exact=False).wait_for()
    assert page.get_by_label("Reply in thread").input_value() == "Thread draft"
    button("Back to room").click()
    button("Return to visual view").click()
    page.mouse.move(5, 720)

    def controls():
        image = shot("toolbar")
        # All six 32px buttons must have visible strokes, not just hit boxes.
        return all(len(image.crop((x - 13, 10, x + 13, 38)).getcolors(1024)) > 2
                   for x in range(790, 991, 40))

    wait_for("the six room action icons", controls, 12)
    page.set_viewport_size({"width": 390, "height": 844})
    wait_for("narrow window room navigation", lambda: any(
        word == "rooms" and x < 90 and y < 50 for word, x, y in words(page)), 12)
    shot("narrow")
    page.mouse.click(40, 26)
    wait_for("room list", lambda: any(word == "conversation" and y < 50 for word, _, y in words(page)), 12)
    shot("rooms")
    assert not errors, errors
    print("PASS: accessible sign-in, room, send, thread draft, toolbar and 390px navigation")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", type=Path, default=Path(__file__).resolve().parents[1] / "rust-client/web/dist")
    parser.add_argument("--shots", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="ui-review-") as directory, ExitStack() as stack:
        check(Path(directory), stack, args.dist, args.shots)
