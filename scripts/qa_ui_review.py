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
import re
import secrets
import shutil
import tempfile
from threading import Thread
import time
from urllib.parse import quote

from nacl.signing import SigningKey
from PIL import Image
from playwright.sync_api import sync_playwright
from signedjson.sign import sign_json
from unpaddedbase64 import encode_base64

from qa_matrix_sdk import http
from qa_matrix_sdk_web import Quiet, VIEWPORT, words, wait_for
from qa_media_previews import homeserver, interop
from qa_ui import CHAT_X


# Browser sign-in only has to be offered: nothing here follows its link.
# Discover needs rooms in the directory, which Synapse keeps closed by default.
CONFIG = """cas_config:
  enabled: true
  server_url: "http://127.0.0.1:9/cas"
room_list_publication_rules:
  - action: allow
"""


def ask_to_verify(hs, fixture):
    """A new device of the account asks its other devices to verify it."""
    client = hs + "/_matrix/client/v3"
    user = "@" + fixture["username"] + ":test.invalid"
    login = http("POST", client + "/login", json={
        "type": "m.login.password", "password": fixture["password"],
        "identifier": {"type": "m.id.user", "user": fixture["username"]},
        "initial_device_display_name": "Kitchen tablet"}).json()
    assert login["user_id"] == user
    headers = {"Authorization": "Bearer " + login["access_token"]}
    device, key = login["device_id"], SigningKey.generate()
    key.alg, key.version = "ed25519", device
    http("POST", client + "/keys/upload", headers=headers, json={"device_keys": sign_json({
        "user_id": user, "device_id": device,
        "algorithms": ["m.olm.v1.curve25519-aes-sha2", "m.megolm.v1.aes-sha2"],
        "keys": {"ed25519:" + device: encode_base64(key.verify_key.encode()),
                 "curve25519:" + device: encode_base64(SigningKey.generate().verify_key.to_curve25519_public_key().encode())},
    }, user, key)})
    http("PUT", client + "/sendToDevice/m.key.verification.request/" + secrets.token_hex(4), headers=headers,
         json={"messages": {user: {"*": {
             "from_device": device, "methods": ["m.sas.v1"], "timestamp": int(time.time() * 1000),
             "transaction_id": secrets.token_hex(8)}}}})


def reader_view(page, button, hs, fixture, headers, endpoint, post):
    """What only the keyboard and screen reader view has to get right."""
    log = page.get_by_role("log", name="Messages")
    box = page.get_by_role("textbox", name="Reply in thread")

    # A changed message is announced alone, and focus further down stays.
    early = post("early", "Bring a map")
    post("late", "Pack lunch")
    log.get_by_text("Pack lunch").wait_for()
    plans = log.get_by_role("listitem").filter(has_text="Saturday plans").get_by_role("button")
    plans.focus()
    page.evaluate("""() => {
        window.added = [];
        new MutationObserver(all => all.forEach(m => m.addedNodes.forEach(n => added.push(n.textContent))))
            .observe(document.getElementById("reader-messages"), {childList: true});
    }""")
    post("early-reply", "And a compass", **{"m.relates_to": {
        "rel_type": "m.thread", "event_id": early, "is_falling_back": True,
        "m.in_reply_to": {"event_id": early}}})
    log.get_by_role("listitem").filter(has_text="Bring a map").get_by_role("button").wait_for()
    added = page.evaluate("added")
    assert added and all("Bring a map" in text for text in added), added
    # Focus a row below the one that changed next.
    first = log.get_by_role("listitem").filter(has_text="Bring a map").get_by_role("button")
    first.focus()
    root = page.evaluate("document.activeElement.closest('li').dataset.key")
    post("reply-2", "Or the ridge", **{"m.relates_to": {
        "rel_type": "m.thread", "event_id": fixture["root"], "is_falling_back": True,
        "m.in_reply_to": {"event_id": fixture["root"]}}})
    log.get_by_text("Open thread · 2 replies").wait_for()
    assert page.evaluate("document.activeElement.closest('li')?.dataset.key") == root, "lost focus"

    # A removed message starts with the notice; the same words sent by someone
    # come after their name.
    post("typed", "Message removed")
    log.get_by_role("listitem").filter(has_text=re.compile("(?<!^)Message removed$")).wait_for()
    gone = post("gone", "Never mind")
    log.get_by_text("Never mind").wait_for()
    http("PUT", f"{endpoint}/redact/{quote(gone, safe='')}/remove", headers=headers, json={})
    log.get_by_role("listitem").filter(has_text=re.compile("^Message removed · ")).wait_for()

    # The box takes nothing while a reply sends, then everything again, even
    # with the replies still loading.
    plans.click()
    log.get_by_text("Or the ridge").wait_for()
    held = []
    page.context.route(lambda url: "/send/m.room.message/" in url or "/relations/" in url, held.append)

    def release():
        while not held:
            page.wait_for_timeout(50)
        held.pop(0).continue_()

    box.fill("I can drive")
    button("Send message").click()
    page.wait_for_function("document.getElementById('reader-body').readOnly")
    box.focus()
    page.keyboard.type("lost?")
    assert box.input_value() == "I can drive"
    release()
    page.wait_for_function("!document.getElementById('reader-body').readOnly")
    assert box.input_value() == ""
    page.keyboard.type("Room for three")
    assert button("Send message").is_disabled(), "the replies are still loading"
    page.get_by_label("Find a room or person").focus()
    release()
    page.context.unroute_all()
    for route in held:
        route.continue_()
    log.get_by_text("I can drive").wait_for()
    assert box.input_value() == "Room for three"
    button("Send message").click()
    log.get_by_text("Room for three").wait_for()

    # Another device's request leaves the draft and its box alone.
    box.fill("Half a thou")
    ask_to_verify(hs, fixture)
    prompt = page.get_by_role("alert")
    prompt.get_by_text("Verify a new device?").wait_for()
    assert "Kitchen tablet" in prompt.inner_text()
    assert box.is_visible() and box.input_value() == "Half a thou"
    box.press_sequentially("ght")
    button("Send message").click()
    log.get_by_text("Half a thought").wait_for()
    button("Decline").focus()
    page.keyboard.press("Enter")
    prompt.get_by_text("Verification stopped").wait_for()
    assert page.evaluate("document.activeElement.id") == "reader-verify-title"
    button("Close").click()
    prompt.wait_for(state="hidden")
    ask_to_verify(hs, fixture)
    button("Accept").click()
    prompt.get_by_text("Connecting to Kitchen tablet").wait_for()
    button("Cancel").click()
    prompt.get_by_text("Verification stopped").wait_for()
    button("Close").click()
    prompt.wait_for(state="hidden")
    button("Back to room").click()


def drawn_after_reader(page, button, shot):
    """The canvas repaints only what changed since its last frame. Back from
    the reader, everything that changed meanwhile has to be on it."""
    def drawn(name, *expected):
        button("Return to visual view").click()

        def there():
            shot(name)
            found = [word for word, x, _ in words(page) if x > CHAT_X]
            return all(any(part in word for word in found) for part in expected)

        wait_for(f"{expected} on the canvas", there, 8)

    # The room was opened in the reader: its heading and the day.
    drawn("room-from-reader", "welcome", "media-proof!", time.strftime("%B").lower())
    page.keyboard.press("F6")
    page.keyboard.press("Enter")
    # A message shows while it's still being sent.
    held = []
    page.context.route("**/send/m.room.message/**", held.append)
    page.get_by_label("Message #media-proof", exact=True).fill("Sent from the keyboard")
    button("Send message").click()
    page.get_by_role("log", name="Messages").get_by_text("Sent from the keyboard").wait_for()
    drawn("sending-from-reader", "keyboard")
    assert len(held) == 1, "the message was still being sent"
    held[0].continue_()
    page.context.unroute("**/send/m.room.message/**")
    page.keyboard.press("F6")
    page.keyboard.press("Enter")


def back_to_reader(page, button):
    """The canvas takes Tab for itself; F6 still leads back."""
    button("Return to visual view").click()
    page.mouse.click(700, 400)
    page.keyboard.press("Tab")
    assert page.evaluate("document.activeElement.tagName") == "CANVAS"
    page.keyboard.press("F6")
    assert page.evaluate("document.activeElement.id") == "reader-open"
    assert page.locator("#reader-open").bounding_box()["width"] > 100, "the button shows"
    page.keyboard.press("Enter")
    assert page.evaluate("document.getElementById('reader').classList.contains('active')")
    button("Return to visual view").click()


def new_space(hs, headers, user):
    """Someone's public space, joined by the test account, with a channel it
    hasn't joined, and an invite from them to another room."""
    client = hs + "/_matrix/client/v3"
    owner = http("POST", client + "/register", json={
        "auth": {"type": "m.login.dummy"}, "username": "owner" + secrets.token_hex(4),
        "password": secrets.token_urlsafe(24)}).json()
    owner = {"Authorization": "Bearer " + owner["access_token"]}

    def room(name, **more):
        return http("POST", client + "/createRoom", headers=owner, json={
            "name": name, "preset": "public_chat", "visibility": "public", **more}).json()["room_id"]

    space, channel = room("Trails", creation_content={"type": "m.space"}), room("workshop")
    http("PUT", f"{client}/rooms/{quote(space, safe='')}/state/m.space.child/{quote(channel, safe='')}",
         headers=owner, json={"via": ["test.invalid"]})
    http("POST", f"{client}/join/{quote(space, safe='')}", headers=headers, json={})
    room("Lantern", topic="Planning the walk along the river on Saturday.", invite=[user])


def narrow_window(page, shot, hs, fixture, headers, endpoint, post):
    """At 390 px one thing shows at a time: the rooms, a panel or the chat."""
    def at(word, *, x=(0, 390), y=(0, 844)):
        shot("latest")
        return next(((a, b) for w, a, b in words(page)
                     if word in w and x[0] <= a <= x[1] and y[0] <= b <= y[1]), None)

    def tap(label, word, **where):
        page.mouse.click(*wait_for(label, lambda: at(word, **where), 20))

    # The rooms list is open. A sync leaves it, also with nothing joined.
    def rail():
        return shot("rail").crop((14, 176, 58, 216))

    add = rail()
    new_space(hs, headers, "@" + fixture["username"] + ":test.invalid")
    wait_for("the space on the rail", lambda: rail() != add, 20)
    page.mouse.click(36, 196)
    page.mouse.move(230, 500)  # Its tooltip covers the channels.
    wait_for("the unjoined channel", lambda: at("workshop"), 20)
    post("while-browsing", "Still there?")
    time.sleep(3)
    assert at("conversation", y=(0, 50)) and at("workshop"), "the rooms list closed by itself"
    # Its preview gets the whole window.
    tap("the unjoined channel", "workshop")
    wait_for("the channel's preview", lambda: at("join", y=(300, 844)) and at("close"), 20)
    shot("preview")
    tap("Close", "close")
    wait_for("the chat", lambda: at("rooms", y=(0, 50)), 20)
    page.mouse.click(40, 26)
    wait_for("the rooms list", lambda: at("conversation", y=(0, 50)), 12)
    page.mouse.click(36, 131)
    page.mouse.move(230, 500)
    # So do Mentions and an invite, with a way back to the rooms.
    for name, y, words_there in [("mentions", (90, 130), ("inbox", "readable")),
                                 ("lantern", (130, 260), ("lantern", "river", "decline", "accept"))]:
        tap(name, name, x=(80, 390), y=y)
        wait_for(f"the page for {name}", lambda: all(at(w) for w in words_there), 20)
        shot(name)
        assert not at("channels"), "the sidebar is hidden"
        tap("Rooms", "rooms", y=(0, 50))
        wait_for("the rooms list", lambda: at("back", y=(0, 50)) and at("channels"), 12)
    # And Discover, which has the kinds to list on its page.
    def a_room():  # Either may be the one above the fold.
        return at("lantern") or at("workshop")

    page.mouse.click(36, 310)
    page.mouse.move(230, 835)
    wait_for("Discover", lambda: at("discover", y=(0, 50)) and at("everything") and a_room(), 20)
    shot("discover")
    tap("Spaces", "spaces", y=(50, 110))
    wait_for("only spaces", lambda: at("trails") and not a_room(), 20)
    tap("Back to rooms", "back", y=(0, 50))
    wait_for("the rooms list", lambda: at("conversation", y=(0, 50)) and at("channels"), 12)
    tap("the room", "media", x=(80, 390), y=(150, 360))
    wait_for("the chat", lambda: at("rooms", y=(0, 50)), 20)

    # A panel takes the timeline's place, which is there again afterwards.
    pinned = post("pinned", "Lighthouse")
    for n in range(30):
        post(f"filler-{n}", f"Filler number {n}")
    http("PUT", endpoint + "/state/m.room.pinned_events/", headers=headers, json={"pinned": [pinned]})
    wait_for("the newest message", lambda: at("29", y=(90, 760)), 20)
    page.mouse.move(200, 400)
    page.mouse.wheel(0, -500)
    time.sleep(1)
    middle = (60, 430, 370, 740)  # Below the tooltips and the message toolbar.
    before = shot("scrolled").crop(middle)
    assert not at("29", y=(90, 760))
    page.mouse.click(188, 66)
    wait_for("the member list", lambda: shot("members").crop(middle) != before, 12)
    # The composer under it gets no keys, also once the switcher is closed:
    # Up there would edit the newest message.
    page.keyboard.press("Control+k")
    wait_for("the quick switcher", lambda: at("where") and at("go"), 12)
    shot("switcher")
    page.keyboard.press("Control+k")
    wait_for("the member list again", lambda: not at("where") and at("online"), 12)
    page.keyboard.press("ArrowUp")
    page.keyboard.type("unseen")
    page.keyboard.press("Enter")
    time.sleep(2)
    newest = http("GET", endpoint + "/messages?dir=b&limit=10", headers=headers).json()["chunk"]
    assert "unseen" not in str(newest), "typed under the member list"
    page.mouse.click(188, 66)
    wait_for("the timeline where it was", lambda: shot("back").crop(middle) == before, 12)
    page.mouse.click(108, 66)
    tap("Jump to message", "jump", y=(90, 844))
    wait_for("the pinned message", lambda: at("lighthouse", y=(90, 760)) and at("filler", y=(90, 760)), 20)
    shot("jumped")

    # An upgrade opens the new room, with what was typed and attached in the
    # old one, and Enter sends both there.
    picture = io.BytesIO()
    Image.new("RGB", (64, 48), (40, 120, 200)).save(picture, "PNG")
    page.mouse.click(36, 792)
    with page.expect_file_chooser() as chooser:
        tap("Upload a File", "upload", y=(600, 844))
    chooser.value.set_files({"name": "map.png", "mimeType": "image/png", "buffer": picture.getvalue()})
    wait_for("the attached picture", lambda: at("map.png", y=(500, 844)), 12)
    page.mouse.click(150, 792)
    page.keyboard.type("Halfway")
    wait_for("the typed text", lambda: at("way", y=(760, 844)), 12)
    new = http("POST", endpoint + "/upgrade", headers=headers, json={"new_version": "12"}).json()["replacement_room"]
    http("PUT", f"{hs}/_matrix/client/v3/rooms/{quote(new, safe='')}/state/m.room.name/", headers=headers,
         json={"name": "harbour"})
    wait_for("the new room with the text", lambda: at("harbour", y=(0, 50)) and at("way", y=(760, 844)), 30)
    shot("upgraded")
    assert at("map.png", y=(500, 844)), "the picture stayed behind"
    saved = page.evaluate("JSON.stringify(Object.entries(localStorage).filter(([k]) => k.startsWith('untethered:drafts')))")
    assert new in saved and fixture["room"] not in saved, saved
    page.mouse.click(150, 792)
    page.keyboard.press("Enter")

    def delivered():
        room = f"{hs}/_matrix/client/v3/rooms/{quote(new, safe='')}/messages?dir=b&limit=10"
        sent = [e["content"] for e in http("GET", room, headers=headers).json()["chunk"]
                if e["type"] == "m.room.message"]
        assert not any(c["msgtype"] == "m.text" for c in sent), sent
        return any(c["msgtype"] == "m.image" and c["body"].strip() == "Halfway"
                   and c["filename"] == "map.png" for c in sent)

    wait_for("the picture with its caption", delivered, 30)
    shot("sent")


def check(tmp, stack, dist, shots):
    synapse, hs = homeserver(tmp, CONFIG)
    stack.callback(synapse.wait, timeout=20)
    stack.callback(synapse.terminate)
    fixture, headers = interop().seed(tmp, hs, encrypted=False)
    endpoint = hs + "/_matrix/client/v3/rooms/" + quote(fixture["room"], safe="")

    def post(key, body, **other):
        return http("PUT", endpoint + "/send/m.room.message/" + key, headers=headers,
                    json={"msgtype": "m.text", "body": body, **other}).json()["event_id"]

    root = fixture["root"] = post("root", "Saturday plans")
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
    page = browser.new_context(viewport=VIEWPORT, locale="en-US").new_page()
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
    page.get_by_label("Homeserver", exact=True).fill(hs)
    button("Continue in browser").click(timeout=20000)
    link = page.get_by_role("link", name="Open homeserver sign-in")
    link.wait_for()
    assert link.evaluate("""a => {
        const at = a.getBoundingClientRect();
        return document.elementFromPoint(at.x + at.width / 2, at.y + at.height / 2) === a;
    }"""), "the sign-in link is under the reader"
    shot("sign-in-link")
    button("Cancel browser sign-in").click()
    link.wait_for(state="hidden")
    for label, key in [("Homeserver", "server"), ("Matrix username", "username"), ("Password", "password")]:
        page.get_by_label(label, exact=True).fill(fixture[key])
    button("Sign in").click()
    secret = page.get_by_label("Recovery key or passphrase")
    secret.fill(fixture["key"], timeout=60000)
    secret.press("Enter")
    button("#media-proof · Room").click(timeout=60000)
    log = page.get_by_role("log", name="Messages")
    log.get_by_text("Saturday plans", exact=False).wait_for()
    drawn_after_reader(page, button, shot)
    log.get_by_text("Sent from the keyboard", exact=False).wait_for()
    page.get_by_role("button", name="Open thread").first.click()
    log.get_by_text("The river trail", exact=False).wait_for()
    page.get_by_label("Reply in thread").fill("Thread draft")
    button("Back to room").click()
    page.get_by_role("button", name="Open thread").first.click()
    log.get_by_text("The river trail", exact=False).wait_for()
    assert page.get_by_label("Reply in thread").input_value() == "Thread draft"
    button("Back to room").click()
    reader_view(page, button, hs, fixture, headers, endpoint, post)
    back_to_reader(page, button)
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
    narrow_window(page, shot, hs, fixture, headers, endpoint, post)
    assert not errors, errors
    print("PASS: accessible sign-in, room, send, thread draft, live updates, device request and way "
          "back; canvas after the reader; toolbar; 390px navigation, preview, mentions, invite, Discover, "
          "panels and jump; room upgrade")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", type=Path, default=Path(__file__).resolve().parents[1] / "rust-client/web/dist")
    parser.add_argument("--shots", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="ui-review-") as directory, ExitStack() as stack:
        check(Path(directory), stack, args.dist, args.shots)
