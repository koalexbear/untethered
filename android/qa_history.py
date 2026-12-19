"""Exercise Android history paging with a disposable local Synapse account.

Start on the room list, signed in to the same test.invalid account as the token.
Allow 300 messages in the fixture's rate limit. Only the newly created rooms are used.
MATRIX_QA_ACCESS_TOKEN=... uv run --with requests --with uiautomator2 android/qa_history.py SERIAL http://127.0.0.1:8008
"""
import argparse
import os
import re
import time
import uuid
from urllib.parse import quote, urlsplit
from xml.etree import ElementTree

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

    def request(method, path, **kwargs):
        response = session.request(method, api + path, timeout=15, **kwargs)
        response.raise_for_status()
        return response.json()

    user = request("GET", "/account/whoami")["user_id"]
    assert user.endswith(":test.invalid"), "Use a disposable test.invalid account."
    device = uiautomator2.connect(args.serial)
    def text(value):
        return device(text=value, packageName=args.package)

    def icon(label):
        return device(description=label, packageName=args.package)

    icon("Account").click(timeout=10)
    assert text(user).wait(timeout=5), "The phone and fixture must use the same test account."
    text("Rooms").click()
    name = "History QA " + uuid.uuid4().hex[:6]
    room = request("POST", "/createRoom", json={"name": name, "preset": "private_chat"})["room_id"]
    path = "/rooms/" + quote(room, safe="")

    def send(number):
        return request("PUT", f"{path}/send/m.room.message/{number}", json={
            "msgtype": "m.text", "body": f"History row {number:03d} — a message for the paging test."
        })["event_id"]

    def viewport():
        nodes = list(ElementTree.fromstring(device.dump_hierarchy()).iter("node"))
        positions = {
            int(match[1]): node.get("bounds") for node in nodes
            if node.get("package") == args.package
            and (match := re.match(r"^History row (\d+) —", node.get("text", "")))
        }
        start = any(n.get("text") == "Beginning of available history" for n in nodes)
        return positions, start

    try:
        for i in range(150):
            send(i)
        text(name).click(timeout=20)
        assert device(textStartsWith="History row 149", packageName=args.package).wait(timeout=15)
        # A burst can deliver several snapshots before Compose measures the list.
        # At the live edge it must follow the newest row rather than its old key.
        for i in range(150, 158):
            send(i)
        assert device(textStartsWith="History row 157", packageName=args.package).wait(timeout=10)
        assert not text("Jump to present").exists
        width, height = device.window_size()
        checked_anchor = False
        requested_start = False
        for _ in range(90):
            visible, start = viewport()
            if visible and min(visible) < 70 and not checked_anchor:
                # This row is several pages back. A live insert at the opposite end
                # must not take us to the newest message or shift the reading anchor.
                time.sleep(0.5)
                before, _ = viewport()
                anchor = sorted(before)[len(before) // 2]
                send(158)
                time.sleep(1.5)
                after, _ = viewport()
                assert after.get(anchor) == before[anchor], "Live insert shifted the reading position."
                checked_anchor = True
            if 0 in visible and start:
                break
            if 0 in visible and not requested_start and text("Load older messages").exists:
                # The SDK may have delivered the oldest text before it has
                # exhausted overlapping sync pages containing only state.
                text("Load older messages").click()
                requested_start = True
                continue
            device.swipe(width // 2, int(height * .30), width // 2, int(height * .70), duration=.5)
        else:
            raise AssertionError("Did not reach the first message and the history-start marker.")
        assert checked_anchor
        icon("Back to rooms").click()
        assert device(textContains="You: History row 158", packageName=args.package).wait(timeout=15)
        print("Followed a live burst, preserved a scrolled anchor on arrival and paged to the beginning.")
    finally:
        request("POST", path + "/leave", json={})

    # A fresh room has no saved reading position or cached open timeline.
    # The last 110 events are all omitted by the live parent timeline.
    name = "Busy thread " + uuid.uuid4().hex[:6]
    room = request("POST", "/createRoom", json={"name": name, "preset": "private_chat"})["room_id"]
    path = "/rooms/" + quote(room, safe="")
    try:
        root = send(0)
        for i in range(110):
            request("PUT", f"{path}/send/m.room.message/reply{i}", json={
                "msgtype": "m.text", "body": f"Thread only {i}",
                "m.relates_to": {"rel_type": "m.thread", "event_id": root,
                                 "is_falling_back": True, "m.in_reply_to": {"event_id": root}},
            })
        text(name).click(timeout=15)
        assert device(textStartsWith="History row 000", packageName=args.package).wait(timeout=15), \
            "The main timeline stopped on pages of thread replies"
        assert not text("Thread only 109").exists
        # The SDK's summary count can lag a burst. Check the actual last
        # reply in the thread, then return to the same parent.
        device(textStartsWith="Thread · ", packageName=args.package).click(timeout=8)
        assert text("Thread only 109").wait(timeout=10)
        icon("Back to conversation").click()
        assert device(textStartsWith="History row 000", packageName=args.package).wait(timeout=15)
        icon("Back to rooms").click()
        print("Found the parent automatically behind 110 consecutive thread replies.")
    finally:
        request("POST", path + "/leave", json={})


if __name__ == "__main__":
    main()
