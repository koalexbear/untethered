"""Exercise Android direct alerts against a disposable loopback Synapse.

Start at All rooms with Direct alerts on. Set MATRIX_QA_ACCESS_TOKEN for this
test.invalid account and MATRIX_QA_PEER_TOKEN for a second test.invalid user.
uv run --with requests --with uiautomator2 android/qa_alerts.py SERIAL http://127.0.0.1:8008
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
    me = os.environ["MATRIX_QA_ACCESS_TOKEN"]
    peer = os.environ["MATRIX_QA_PEER_TOKEN"]

    def request(method, path, body=None, token=me):
        response = requests.request(method, api + path, json=body, timeout=15,
                                    headers={"Authorization": "Bearer " + token})
        response.raise_for_status()
        return response.json()

    user, sender = [request("GET", "/account/whoami", token=t)["user_id"] for t in (me, peer)]
    assert user != sender and all(u.endswith(":test.invalid") for u in (user, sender))
    d = uiautomator2.connect(args.serial)

    def text(label):
        return d(packageName=args.package, text=label)

    def icon(label):
        return d(packageName=args.package, description=label)

    def wait_for(check, reason):
        for _ in range(40):
            if check():
                return
            time.sleep(.15)
        raise AssertionError(reason)

    icon("Account").click(timeout=5)
    assert text(user).wait(timeout=5) and text("Direct alerts on").exists
    text("Rooms").click()
    suffix = uuid.uuid4().hex[:6]
    space, channel, room = "01 QA " + suffix, "In " + suffix, "Outside " + suffix
    created = []
    peer_room = None

    def create(name, **options):
        rid = request("POST", "/createRoom", {"name": name, "preset": "private_chat", **options})["room_id"]
        path = "/rooms/" + quote(rid, safe="")
        created.append(path)
        return rid, path

    def send(message, token=peer, **options):
        content = {"msgtype": "m.text", "body": message, "m.mentions": {"user_ids": [user]}, **options}
        return request("PUT", path + "/send/m.room.message/" + uuid.uuid4().hex, content, token)["event_id"]

    receipts = set()

    def read(event, thread=None):
        nonlocal since
        sync = request("GET", "/sync?timeout=300&since=" + since)
        since = sync["next_batch"]
        joined = sync.get("rooms", {}).get("join", {}).get(rid, {})
        for update in joined.get("ephemeral", {}).get("events", []):
            if update["type"] == "m.receipt":
                for eid, kinds in update["content"].items():
                    for readers in kinds.values():
                        if user in readers:
                            receipts.add((eid, readers[user].get("thread_id", "main")))
        return (event, thread or "main") in receipts

    def alert():
        return any("NotificationRecord(" in line and f"pkg={args.package} " in line and
                   f"id=1 tag={rid} " in line for line in d.shell("dumpsys notification").output.splitlines())

    def tap(message):
        wait_for(alert, "No message notification")
        d.open_notification()
        d(textContains=message).click(timeout=5)
        assert text(message).wait(timeout=8), "Notification did not reveal " + message

    def home():
        d.press("home")
        assert d(packageName=args.package).wait_gone(timeout=5)

    def resume():
        d.shell(f"am start -a android.intent.action.MAIN -c android.intent.category.LAUNCHER "
                f"-f 0x10200000 -n {args.package}/.MainActivity")

    def row_color():
        # Sample the padding immediately before the channel name.
        bounds = text(channel).info["bounds"]
        return d.screenshot().getpixel((bounds["left"] - 4, (bounds["top"] + bounds["bottom"]) // 2))

    try:
        _, parent = create(space, creation_content={"type": "m.space"})
        child, _ = create(channel)
        request("PUT", parent + "/state/m.space.child/" + quote(child, safe=""), {"via": ["test.invalid"]})
        rid, path = create(room, invite=[sender])
        request("POST", path + "/join", {}, peer)
        peer_room = path
        root = send("Original topic", me)
        icon(space).click(timeout=15)
        assert text(channel).wait(timeout=10)
        original = row_color()
        text(channel).click(timeout=10)
        icon("Back to rooms").click(timeout=6)
        assert text(channel).wait(timeout=6)
        wait_for(lambda: row_color() != original, "Missing last-channel highlight")
        selected = row_color()
        home()
        send("Outside the space")
        tap("Outside the space")
        icon("Back to rooms").click(timeout=6)
        assert text(channel).wait(timeout=5)
        wait_for(lambda: row_color() == selected, "Lost the space's last channel")
        icon("All rooms").click()
        text(room).click(timeout=6)
        assert text("Original topic").wait(timeout=8)
        since = request("GET", "/sync?timeout=0")["next_batch"]
        icon("Search messages").click()
        assert text("Mentions").wait(timeout=5)
        covered = send("Hidden by search")
        time.sleep(1.5)
        assert not read(covered), "Read receipt sent behind search"
        home()
        tapped = send("Dismiss search")
        tap("Dismiss search")
        assert not text("Mentions").exists
        wait_for(lambda: read(tapped), "No receipt after opening the alert")
        home()
        resumed = send("Read on resume")
        wait_for(alert, "Missing alert before resume")
        resume()
        assert text("Read on resume").wait(timeout=6)
        wait_for(lambda: read(resumed) and not alert(), "Alert left behind after reading")
        send("Secret plot twist", format="org.matrix.custom.html",
             formatted_body="<span data-mx-spoiler>Secret plot twist</span>")
        assert text("[Spoiler]").wait(timeout=5)
        width, _ = d.window_size()
        y = text("[Spoiler]").center()[1]
        d.swipe(int(width * .78), y, int(width * .30), y, duration=.3)
        assert icon("Cancel reply").wait(timeout=5)
        assert text("[Spoiler]").count == 2 and not text("Secret plot twist").exists
        icon("Cancel reply").click()
        icon("Search messages").click()
        assert text("Mentions").wait(timeout=5)
        field = d(packageName=args.package, className="android.widget.EditText", focused=True)
        field.set_text("twist", timeout=5)
        assert text("[Spoiler]").wait(timeout=8) and not text("Secret plot twist").exists
        # Close must remain reachable with the software keyboard open.
        assert text("Close").info["bounds"]["bottom"] <= field.info["bounds"]["top"]
        text("Send query to homeserver for full room history").click(timeout=5)
        assert d(textContains="Searching this unencrypted room").wait(timeout=5)
        assert text("[Spoiler]").wait(timeout=8) and not text("Secret plot twist").exists
        text("Close").click(timeout=5)
        text("Original topic").click()
        assert text("Open thread").wait(timeout=5)
        time.sleep(.6)
        text("Open thread").click()
        assert text("Thread").wait(timeout=6)
        assert text("Reply in thread").wait(timeout=5)
        d(packageName=args.package, className="android.widget.EditText").set_text("Following this topic")
        icon("Send").click(timeout=5)
        assert text("Following this topic").wait(timeout=6)
        icon("Back to conversation").click()
        assert text("Read on resume").wait(timeout=6)
        home()
        reply = "A thread reply " + suffix
        thread_event = send(reply, **{"m.relates_to": {"rel_type": "m.thread", "event_id": root,
             "is_falling_back": True, "m.in_reply_to": {"event_id": root}}})
        wait_for(alert, "Missing thread alert")
        resume()
        assert text("Read on resume").wait(timeout=6)
        later = send("Main timeline only")
        assert text("Main timeline only").wait(timeout=6)
        wait_for(lambda: read(later), "Missing main-timeline receipt")
        assert alert(), "Reading the main timeline dismissed a hidden thread reply"
        home()
        tap(reply)
        assert icon("Back to conversation").exists, "Opened the main timeline instead of the thread"
        wait_for(lambda: read(thread_event, root), "Missing thread-specific read receipt")
        assert not read(thread_event), "Thread reply advanced the main receipt"
        icon("Back to conversation").click()
        assert text("Main timeline only").wait(timeout=6)
        icon("Search messages").click()
        assert text("Mentions").wait(timeout=5)
        field.set_text(suffix, timeout=5)
        text(reply).click(timeout=10)
        assert icon("Back to conversation").wait(timeout=6) and text(reply).wait(timeout=6)
        icon("Back to conversation").click()
        icon("Back to rooms").click(timeout=5)
        print("Space highlight, dialog receipts, alert taps, resume, spoiler, thread receipts and search passed.")
    finally:
        for target in reversed(created):
            request("POST", target + "/leave", {})
        if peer_room:
            request("POST", peer_room + "/leave", {}, peer)


if __name__ == "__main__":
    main()
