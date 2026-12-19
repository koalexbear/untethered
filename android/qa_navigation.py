"""Exercise the room list, spaces and composer against a disposable Synapse.

Start on the room list of a signed-in test.invalid account. Use its test token:
MATRIX_QA_ACCESS_TOKEN=... uv run --with requests --with uiautomator2 android/qa_navigation.py SERIAL http://127.0.0.1:8008
"""
import argparse
import os
import time
import uuid
from urllib.parse import quote, urlsplit

import requests
import uiautomator2


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("serial")
    parser.add_argument("homeserver")
    parser.add_argument("--package", default="chat.untethered.android")
    args = parser.parse_args()
    if urlsplit(args.homeserver).hostname not in ("127.0.0.1", "localhost", "::1"):
        parser.error("Use a disposable loopback homeserver.")
    api = args.homeserver.rstrip("/") + "/_matrix/client/v3"
    session = requests.Session()
    session.headers["Authorization"] = "Bearer " + os.environ["MATRIX_QA_ACCESS_TOKEN"]

    def request(method, path, body=None):
        response = session.request(method, api + path, json=body, timeout=15)
        response.raise_for_status()
        return response.json()

    user = request("GET", "/account/whoami")["user_id"]
    assert user.endswith(":test.invalid")
    device = uiautomator2.connect(args.serial)

    def text(label):
        return device(packageName=args.package, text=label)

    def icon(label):
        return device(packageName=args.package, description=label)

    def typing():
        return device(packageName=args.package, className="android.widget.EditText", focused=True)

    def message_action(label):
        text(message).click()
        action = text(label)
        assert action.wait(timeout=4)
        # Compose publishes the buttons while the sheet and IME are still moving.
        for _ in range(10):
            position = action.center()
            time.sleep(.15)
            if position == action.center():
                action.click()
                return
        raise AssertionError("Message actions did not settle")

    icon("Account").click(timeout=10)
    assert text(user).wait(timeout=5), "Wrong test account"
    text("Rooms").click()
    suffix = uuid.uuid4().hex[:6]
    space = "01 QA " + suffix
    channel = "test-" + suffix
    message = "Which train should we take?"
    created = []
    try:
        for name in (space, channel):
            body = {"name": name, "preset": "private_chat"}
            if name == space:
                body["creation_content"] = {"type": "m.space"}
            created.append("/rooms/" + quote(request("POST", "/createRoom", body)["room_id"], safe=""))
        parent, room = created
        request("PUT", parent + "/state/m.space.child/" + room.split("/")[-1], {"via": ["test.invalid"]})
        original = request("PUT", room + "/send/m.room.message/1", {"msgtype": "m.text", "body": message})
        icon(space).click(timeout=20)
        text(channel).click(timeout=10)
        assert text(message).wait(timeout=10)
        width, _ = device.window_size()
        y = text(message).center()[1]
        device.swipe(int(width * .78), y, int(width * .72), y, duration=.2)
        assert not icon("Cancel reply").exists
        device.swipe(int(width * .78), y, int(width * .30), y, duration=.3)
        assert icon("Cancel reply").wait(timeout=4) and typing().wait(timeout=4)
        typing().set_text("My draft")
        icon("Cancel reply").click()
        assert text("My draft").exists
        message_action("👍")
        assert text("👍 1").wait(timeout=6)
        message_action("Reply")
        assert typing().wait(timeout=4) and text("My draft").exists
        icon("Send").click()
        assert icon("Cancel reply").wait_gone(timeout=6)
        events = request("GET", room + "/messages?dir=b&limit=10")["chunk"]
        replies = [e["content"].get("m.relates_to", {}).get("m.in_reply_to", {}).get("event_id")
                   for e in events if e["type"] == "m.room.message"]
        assert original["event_id"] in replies
        icon("Back to rooms").click()
        icon("DMs").click()
        assert not text(channel).exists
        icon(space).click()
        assert text(channel).wait(timeout=6) and not icon("Back to rooms").exists
        icon("All rooms").click()
        icon("Search rooms").click()
        assert typing().wait(timeout=5)
        typing().set_text(channel)
        assert text(channel).wait(timeout=6)
        icon("Close search").click()
        print("Space browsing, swipe and menu replies, draft, reaction and focused search passed.")
    finally:
        for path in reversed(created):
            request("POST", path + "/leave", {})


if __name__ == "__main__":
    main()
