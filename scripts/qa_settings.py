"""User Settings' Appearance, Notifications, Keybinds and Privacy pages
(ROADMAP S1), live against a disposable Synapse.

Build the debug client (it seeds the profiles) and the release client (it
runs the UI). From the checkout:
  uv run -q --python 3.13 --with matrix-synapse --with requests --with websocket-client \
    --with playwright --with pillow python scripts/qa_settings.py --shots DIR

Quinn signs in on two devices, A and B: two Untethered profiles of the same
account, side by side in one private KWin session. Pippa and Theodore share
lounge, an unencrypted room of three (so Matrix's one-to-one rule doesn't
ring for it), with Quinn. Before the clients start, Quinn's account holds
the typing switch off under its old name (`com.untethered.typing_notices.v1`),
as an earlier Untethered saved it.

On A, through the QA control map:
- lounge shows Cozy at 16 px: one header for Pippa's group, "Today at";
- Privacy: typing notices show off, moved to
  `io.github.koalexbear.untethered.typing_notices` on the homeserver; read
  receipts on, the link preview default off (`org.matrix.preview_urls`) and
  background indexing off (search_index.json) save where they belong;
- Appearance: Compact (`io.github.koalexbear.untethered.appearance`) and a
  22 px font (settings.json);
- Notifications: Only @mentions and keywords (`.m.rule.message` and
  `.m.rule.encrypted` actions), the keyword "pineapple" (a content rule, read
  back over the push rules API), the Voice join sound off (sounds.json);
- Keybinds: push to talk rebound to F9 with the binding dialog (voice.json).
B shows every synced choice and none of A's device-only ones (16 px,
indexing on, Right Ctrl); B turns its desktop notifications off.
Pippa then writes in lounge: a plain message notifies nobody (the default
is mentions only: not in Quinn's /notifications, no desktop notification),
a message with "pineapple" is in /notifications as a highlight and A, alone,
shows a desktop notification for it. lounge on A is Compact at 22 px (a name
on every line, no "Today at", taller text); on B Compact at 16 px.
A turns its desktop notifications off and restarts: every page still shows
every choice.

--shots DIR keeps screenshots. UNTETHERED_QA_UI_CLIENT runs another client
build. From a worktree, point UNTETHERED_BACKEND at the main checkout's
`.dev/backends/…/gomuks` and KWIN_INPUTSYNTH at its inputsynth. DUNST (or
the main checkout's .dev/notify-qa) gives the session a notification server.
"""
import argparse
import contextlib
import io
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import subprocess as sp
import sys
import tempfile
import threading
import time
from urllib.parse import quote

import requests

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from qa_matrix_sdk import SERVER_NAME, http  # noqa: E402
from qa_media_previews import homeserver, interop, tap  # noqa: E402
from qa_ui import clean, read  # noqa: E402

TITLE_BAR = 28
# Quinn's two devices side by side on the 2100 px wide screen.
A_BOX = (0, 0, 1090, 960)
B_BOX = (1100, 0, 2100, 960)
RAIL, SIDE = 72, 258
ENTER, ESCAPE, UP, F9 = "", "", "", ""
PREFIX = "io.github.koalexbear.untethered."
LEGACY_TYPING = "com.untethered.typing_notices.v1"
# Pippa's group: her name shows once over it in Cozy, on every line in
# Compact (the lines never say it themselves).
PIPPA_LINES = ["Zephyr quartz jumps over fences", "Second note arrives here", "Third note follows soon"]
KEYWORD = "pineapple"


def tesseract_boxes(im, scale=2):
    """[(word, x, y, height)] for `im`: cleaned words, centres and heights in
    `im` pixels."""
    buf = io.BytesIO()
    im.resize((im.width * scale, im.height * scale)).save(buf, "PNG")
    tsv = sp.run(["tesseract", "stdin", "stdout", "--psm", "11", "tsv"], input=buf.getvalue(),
                 capture_output=True, check=True).stdout.decode()
    out = []
    for line in tsv.splitlines():
        s = line.split("\t")
        if len(s) == 12 and s[0] == "5" and s[11].strip() and clean(s[11]):
            out.append((clean(s[11]), (int(s[6]) + int(s[8]) // 2) / scale, (int(s[7]) + int(s[9]) // 2) / scale,
                        int(s[9]) / scale))
    return out


def main():
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("--shots", type=Path)
    args = args.parse_args()
    os.umask(0o077)
    tmp = Path(tempfile.mkdtemp(prefix="untethered-settings-"))
    synapse = None
    try:
        synapse, hs = homeserver(tmp, "rc_registration: {per_second: 1000, burst_count: 1000}\n")
        api = hs + "/_matrix/client/v3"
        fixture, hdr = interop().seed(tmp, hs, encrypted=False, room=False)
        me = http("GET", api + "/account/whoami", headers=hdr).json()["user_id"]
        # Device B: the same account signed in on a second profile, verified
        # with the recovery key, as seeding does (engine/qa.rs).
        seeder = os.environ.get("UNTETHERED_QA_CLIENT") or str(ROOT / "rust-client/target/debug/untethered-iced")
        second = tmp / "second"
        second.mkdir()
        sp.run([seeder], check=True, timeout=360, env={
            **os.environ, "UNTETHERED_PROFILE": str(second / "seed"), "UNTETHERED_QA_SEED": json.dumps(fixture),
            "UNTETHERED_KEYRING": "off"})

        def device(profile):
            return json.loads((profile / "matrix-sdk/session.json").read_text())["session"]["device_id"]
        devices = device(tmp / "seed"), device(second / "seed")
        assert devices[0] != devices[1], devices

        def register(name):
            auth = http("POST", api + "/register", json={
                "auth": {"type": "m.login.dummy"}, "username": name + secrets.token_hex(3),
                "password": secrets.token_urlsafe(18)}).json()
            return auth["user_id"], {"Authorization": "Bearer " + auth["access_token"]}

        pippa, pippa_hdr = register("pippa")
        theo, theo_hdr = register("theo")
        for user, headers, name in ((me, hdr, "Quinn"), (pippa, pippa_hdr, "Pippa"), (theo, theo_hdr, "Theodore")):
            http("PUT", f"{api}/profile/{quote(user, safe='')}/displayname", headers=headers,
                 json={"displayname": name})
        lounge = http("POST", api + "/createRoom", headers=pippa_hdr, json={
            "name": "lounge", "preset": "private_chat", "invite": [me, theo]}).json()["room_id"]
        room = f"{api}/rooms/{quote(lounge, safe='')}"
        for headers in (hdr, theo_hdr):
            http("POST", f"{room}/join", headers=headers, json={})

        def say(headers, body):
            return http("PUT", f"{room}/send/m.room.message/{secrets.token_hex(8)}", headers=headers,
                        json={"msgtype": "m.text", "body": body}).json()["event_id"]
        for line in PIPPA_LINES:
            say(pippa_hdr, line)
        say(theo_hdr, "Theodore checks in")

        def account_data(kind):
            r = requests.get(f"{api}/user/{quote(me, safe='')}/account_data/{kind}", headers=hdr, timeout=15)
            return r.json() if r.status_code == 200 else None

        def set_account_data(kind, content):
            http("PUT", f"{api}/user/{quote(me, safe='')}/account_data/{kind}", headers=hdr, json=content)

        # What an earlier Untethered saved: typing notices off, old name.
        set_account_data(LEGACY_TYPING, {"send": False})
        print(f"Synapse at {hs}: {me} (Quinn) on devices {devices[0]} (A) and {devices[1]} (B); lounge with "
              f"{pippa} (Pippa) and {theo} (Theodore); typing notices off under {LEGACY_TYPING}", flush=True)
        world = dict(tmp=tmp, me=me, hdr=hdr, api=api, lounge=lounge, pippa_hdr=pippa_hdr, say=say,
                     account_data=account_data, a_profile=tmp / "seed", b_profile=second / "seed")
        look(args.shots, world)
        print("PASS: Appearance, Notifications, Keybinds and Privacy save each setting where it belongs, synced "
              "ones reach the second device, device-only ones stay, old names move over, the keyword push "
              "rule notifies, compact mode and the font size change the timeline, and all of it survives a "
              "restart", flush=True)
    finally:
        if synapse:
            synapse.terminate()
            synapse.wait(timeout=20)
        shutil.rmtree(tmp, ignore_errors=True)


def look(shots, world):
    from qa_kwin import KWin
    from qa_layout import Layout
    from qa_native_paste import child, isolated_env, wait_for
    tmp, me, hdr, api = world["tmp"], world["me"], world["hdr"], world["api"]
    account_data, say, pippa_hdr = world["account_data"], world["say"], world["pippa_hdr"]
    a_profile, b_profile = world["a_profile"], world["b_profile"]
    release = Path(os.environ.get("UNTETHERED_QA_UI_CLIENT") or ROOT / "rust-client/target/release/untethered-iced")
    assert release.is_file(), "cargo build --release first (debug builds panic under synthetic input)"
    os.environ["UNTETHERED_QA_CLIENT"] = str(release)
    ui = tmp / "ui"
    ui.mkdir()
    maps = (tmp / "map-a.json", tmp / "map-b.json")
    with contextlib.ExitStack() as stack:
        env = isolated_env(ui, None, "wayland")
        env.update(UNTETHERED_PROFILE=str(a_profile), UNTETHERED_KEYRING="off", UNTETHERED_QA_LAYOUT=str(maps[0]))
        kde = KWin(stack, ui, ROOT, None, env=env)

        # Notifications: a notification server, and every Notify call on
        # each device's session bus. B gets a bus of its own (no service
        # activation), so each device's notifications are told apart.
        dunst = os.environ.get("DUNST") or shutil.which("dunst") or "/home/chris/untethered/.dev/notify-qa/usr/bin/dunst"
        if Path(dunst).is_file():
            stack.enter_context(child([dunst], kde.env))
        (tmp / "bb").mkdir()
        b_bus = "unix:path=" + str(tmp / "bb" / "bus")
        conf = tmp / "bb" / "bus.conf"
        conf.write_text('<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" '
                        '"http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">\n'
                        f'<busconfig><type>session</type><listen>{b_bus}</listen><auth>EXTERNAL</auth>'
                        '<policy context="default"><allow send_destination="*" eavesdrop="true"/>'
                        '<allow eavesdrop="true"/><allow own="*"/></policy></busconfig>\n')
        stack.enter_context(child(["dbus-daemon", "--config-file", str(conf), "--nofork", "--nopidfile"], kde.env))
        wait_for("device B's session bus", lambda: (tmp / "bb" / "bus").is_socket())

        def notifications(address):
            """Every Notify call on the bus at `address`, its arguments as
            dbus-monitor prints them, as they come."""
            seen = []
            out = stack.enter_context(child(["stdbuf", "-oL", "dbus-monitor", "--address", address,
                                             "type='method_call',interface='org.freedesktop.Notifications',"
                                             "member='Notify'"], kde.env, stdout=sp.PIPE, text=True)).stdout

            def watch():
                for line in out:
                    if "member=Notify" in line:
                        seen.append("")
                    elif seen:
                        seen[-1] += line
            threading.Thread(target=watch, daemon=True).start()
            return seen
        notices = {"A": notifications(kde.env["DBUS_SESSION_BUS_ADDRESS"]), "B": notifications(b_bus)}
        time.sleep(.5)

        a_win = wait_for("device A's window", lambda: kde.window("Untethered"), 60)
        kde.position(a_win, A_BOX[0], A_BOX[1], A_BOX[2] - A_BOX[0], A_BOX[3] - A_BOX[1])
        stack.enter_context(child([str(release)], {
            **kde.env, "UNTETHERED_PROFILE": str(b_profile), "UNTETHERED_QA_LAYOUT": str(maps[1]),
            "DBUS_SESSION_BUS_ADDRESS": b_bus}))

        def other():
            r = kde.command("kdotool", "search", "--title", "Untethered", check=False)
            return next((w for w in r.stdout.split() if w != a_win), None)
        b_win = wait_for("device B's window", other, 60)
        kde.position(b_win, B_BOX[0], B_BOX[1], B_BOX[2] - B_BOX[0], B_BOX[3] - B_BOX[1])

        def grab():
            return kde.capture().convert("RGB")

        def shot(name, im=None):
            if shots:
                shots.mkdir(parents=True, exist_ok=True)
                (im or grab()).save(shots / f"settings-{name}.png")

        class Device:
            """One of Quinn's clients: its window, control map and settings."""

            def __init__(self, name, box, map_file, profile):
                self.name, self.box, self.profile = name, box, profile
                self.layout = Layout(map_file, origin=(box[0], box[1] + TITLE_BAR))

            def words(self, rect=None):
                x0, y0, x1, y1 = rect or self.box
                return [(clean(w), x, y) for w, x, y in read(grab(), sidebar=True, dialogs=False)
                        if x0 <= x < x1 and y0 <= y < y1]

            def find(self, name, state=None, timeout=20):
                return self.layout.wait(name, state, timeout)

            def press(self, name, state=None, timeout=20):
                tap(kde, *self.reveal(name, timeout))
                if state:
                    wait_for(f"{self.name}: {name} {state}", lambda: self.layout.state(name) == state, 15)

            def reveal(self, name, timeout=20):
                """`name`'s centre once the settings page shows it whole (the
                wheel turns the page toward it, again until it gets there:
                inputsynth's wheel can lag or drop a turn)."""
                c = wait_for(f"{self.name}: {name} in the control map", lambda: self.layout.get(name), timeout)
                for _ in range(30):
                    if not self.layout.get("settings-page") or self.layout.inside(name, "settings-page"):
                        return self.layout.find(name)
                    c, area = self.layout.get(name), self.layout.get("settings-page")
                    x, y = self.layout.centre(area)
                    kde.actions("wheel", [{"type": "scroll", "x": x, "y": y, "deltaX": 0,
                                           "deltaY": 120 if c["y"] > area["y"] else -120}])
                    kde.actions("pointer", [{"type": "pointerMove", "x": x + 2, "y": y + 2}])
                    time.sleep(.5)
                raise RuntimeError(f"{self.name}: {name} never showed on the page; {self.layout.missing()}")

            def page(self, page, ready):
                """Open User Settings on `page` (the sidebar's settings-`page`)
                and wait for its control `ready`."""
                if not self.layout.get("settings-close"):
                    tap(kde, *self.find("user-settings", timeout=60))
                tap(kde, *self.find(f"settings-{page}"))
                wait_for(f"{self.name}: the {page} page", lambda: self.layout.state(f"settings-{page}") == "selected"
                         and self.layout.get(ready), 15)

            def close(self):
                if self.layout.get("settings-close"):
                    tap(kde, *self.find("settings-close"))
                    wait_for(f"{self.name}: User Settings closed", lambda: not self.layout.get("settings-close"), 10)

            def open_lounge(self):
                x0, y0, _, y1 = self.box
                side = (x0 + RAIL, y0 + TITLE_BAR, x0 + RAIL + SIDE, y1)
                at = wait_for(f"{self.name}: lounge in the sidebar",
                              lambda: next(((x, y) for w, x, y in self.words(side) if w == "lounge"), None), 90)
                tap(kde, *at)
                wait_for(f"{self.name}: lounge's messages",
                         lambda: "zephyr" in {w for w, _, _ in self.words(self.feed())}, 30)

            def feed(self):
                """The timeline's area."""
                x0, y0, x1, y1 = self.box
                return (x0 + RAIL + SIDE, y0 + TITLE_BAR + 50, x1, y1 - 80)

            def timeline(self, label):
                """What lounge's timeline shows: the words with their heights."""
                im = grab()
                shot(f"{self.name}-{label}", im)
                x0, y0, x1, y1 = self.feed()
                return tesseract_boxes(im.crop((x0, y0, x1, y1)))

            def local(self, file):
                try:
                    return json.loads((self.profile / file).read_text())
                except (FileNotFoundError, ValueError):
                    return None

        try:
            a = Device("A", A_BOX, maps[0], a_profile)
            b = Device("B", B_BOX, maps[1], b_profile)

            def timeline_facts(words):
                names = [w for w, _, _, _ in words if w == "pippa"]
                zephyr = [h for w, _, _, h in words if w == "zephyr"]
                assert zephyr, f"no Zephyr in the timeline: {[w for w, *_ in words]}"
                return dict(pippa=len(names), today="today" in {w for w, *_ in words}, height=max(zephyr))

            # --- lounge before: Cozy at 16 px ------------------------------------
            a.open_lounge()
            cozy = timeline_facts(a.timeline("cozy-16"))
            assert cozy["today"] and cozy["pippa"] == 1, f"Cozy: one header for Pippa's group, Today at: {cozy}"
            print(f"A, lounge: Cozy, one header for Pippa's three messages ('Today at'), Zephyr {cozy['height']:.1f} px "
                  "tall", flush=True)

            # --- Privacy ---------------------------------------------------------
            a.page("privacy", "read-receipts")
            wait_for("typing notices off, as the old name said", lambda: a.layout.state("typing-notices") == "off", 20)
            typing = wait_for("typing notices moved to our name", lambda: account_data(PREFIX + "typing_notices"), 20)
            assert typing == {"send": False}, typing
            assert a.layout.state("read-receipts") == "off", "read receipts start private"
            a.press("read-receipts", "on")
            wait_for("read receipts saved", lambda: account_data(PREFIX + "read_receipts") == {"public": True}, 15)
            assert account_data("com.untethered.read_receipts.v1") is None, "nothing written under the old name"
            a.press("link-previews", "off")
            wait_for("the link preview default saved", lambda: account_data("org.matrix.preview_urls") == {"disable": True},
                     15)
            a.press("search-indexing", "off")
            wait_for("indexing off in search_index.json", lambda: (a.local("search_index.json") or {}).get("on") is False,
                     10)
            shot("a-privacy")
            print("A, Privacy: typing notices off, moved from com.untethered.typing_notices.v1 to "
                  f"{PREFIX}typing_notices; read receipts public ({PREFIX}read_receipts), link previews off "
                  "(org.matrix.preview_urls), background indexing off (search_index.json)", flush=True)

            # --- Appearance ------------------------------------------------------
            a.page("appearance", "display-compact")
            assert a.layout.state("display-cozy") == "selected"
            a.press("display-compact", "selected")
            wait_for("Compact saved to the account",
                     lambda: account_data(PREFIX + "appearance") == {"message_display": "compact"}, 15)
            x, y = a.reveal("font-size")
            assert a.layout.get("font-size")["tip"] == "16px", a.layout.get("font-size")
            kde.actions("pointer", [{"type": "pointerMove", "x": x, "y": y}])
            time.sleep(.3)
            for _ in range(6):
                kde.keys(("Down", UP), ("Up", UP))
                time.sleep(.15)
            wait_for("22 px", lambda: a.layout.get("font-size")["tip"] == "22px", 10)
            wait_for("22 px in settings.json", lambda: (a.local("settings.json") or {}).get("font_size") == 22, 10)
            shot("a-appearance")
            print(f"A, Appearance: Compact ({PREFIX}appearance), font 22 px (settings.json)", flush=True)

            # --- Notifications ---------------------------------------------------
            def rules():
                return http("GET", api + "/pushrules/", headers=hdr).json()["global"]

            def underride(rule_id):
                return next(r for r in rules()["underride"] if r["rule_id"] == rule_id)

            a.page("notifications", "notify-all")
            assert a.layout.state("notify-all") == "selected", "all messages by default"
            assert a.layout.state("desktop-notifications") == "on"
            a.press("notify-mentions", "selected")
            wait_for("the message rules quiet", lambda: all(underride(r)["actions"] == [] and underride(r)["enabled"]
                                                             for r in (".m.rule.message", ".m.rule.encrypted")), 15)
            tap(kde, *a.reveal("keyword-field"))
            time.sleep(.3)
            kde.type(KEYWORD)
            kde.keys(("Down", ENTER), ("Up", ENTER))

            def keyword_rule():
                return next((r for r in rules().get("content", []) if r["rule_id"] == KEYWORD), None)
            rule = wait_for("the keyword's content rule", keyword_rule, 15)
            assert rule["pattern"] == KEYWORD and rule["enabled"] and "notify" in rule["actions"] and any(
                x.get("set_tweak") == "highlight" for x in rule["actions"] if isinstance(x, dict)), rule
            wait_for("the keyword listed", lambda: KEYWORD in a.layout.text("keyword-0").lower()
                     and a.layout.state("keyword-0") != "saving", 15)
            a.press("sound-join", "off")
            wait_for("Voice join off in sounds.json", lambda: (a.local("sounds.json") or {}).get("join") is False, 10)
            shot("a-notifications")
            print(f"A, Notifications: Only @mentions and keywords (.m.rule.message and .m.rule.encrypted actions []), "
                  f"keyword {KEYWORD!r} as a content rule over the push rules API ({rule['actions']}), Voice join sound "
                  "off (sounds.json)", flush=True)

            # --- Keybinds --------------------------------------------------------
            a.page("keybinds", "ptt-key")
            assert a.layout.text("ptt-key") == "Right Ctrl", a.layout.text("ptt-key")
            listed = {w for w, _, _ in a.words()}
            assert {"find", "conversation"} <= listed, f"the shortcut list: {sorted(listed)}"
            a.press("ptt-key-record", "on")
            wait_for("the binding dialog", lambda: a.layout.get("ptt-key-dialog"), 8)
            kde.keys(("Down", F9), ("Up", F9))
            wait_for("F9 bound", lambda: not a.layout.get("ptt-key-dialog") and a.layout.text("ptt-key") == "F9", 10)
            wait_for("F9 in voice.json", lambda: (a.local("voice.json") or {}).get("talk_key") == "F9", 10)
            shot("a-keybinds")
            print("A, Keybinds: every shortcut listed; push to talk rebound from Right Ctrl to F9 with the binding "
                  "dialog (voice.json)", flush=True)

            # --- Device B --------------------------------------------------------
            b.page("appearance", "display-compact")
            wait_for("B: Compact, synced", lambda: b.layout.state("display-compact") == "selected", 30)
            assert b.layout.get("font-size")["tip"] == "16px", "B keeps its own font size"
            b.page("privacy", "read-receipts")
            wait_for("B: receipts public, typing off, previews off", lambda: (
                b.layout.state("read-receipts"), b.layout.state("typing-notices"), b.layout.state("link-previews"))
                == ("on", "off", "off"), 30)
            assert b.layout.state("search-indexing") == "on", "B keeps its own indexing"
            b.page("notifications", "notify-all")
            wait_for("B: mentions only and the keyword", lambda: b.layout.state("notify-mentions") == "selected"
                     and KEYWORD in b.layout.text("keyword-0").lower(), 30)
            assert b.layout.state("sound-join") == "on", "B keeps its own sounds"
            b.press("desktop-notifications", "off")
            wait_for("B: desktop notifications off in its settings.json",
                     lambda: (b.local("settings.json") or {}).get("desktop_notifications") is False, 10)
            assert (a.local("settings.json") or {}).get("desktop_notifications") is True, "A's own stays on"
            b.page("keybinds", "ptt-key")
            assert b.layout.text("ptt-key") == "Right Ctrl", "B keeps its own push-to-talk key"
            shot("b-synced")
            print("B: Compact, public receipts, typing off, previews off, mentions only and the keyword arrived; "
                  "B's 16 px, indexing, sounds and Right Ctrl stayed; B turned its desktop notifications off", flush=True)

            # --- A notification for the keyword, from A alone ---------------------
            a.page("notifications", "notify-all")

            def notified(event):
                found = http("GET", api + "/notifications", headers=hdr).json()["notifications"]
                return next((n for n in found if n["event"]["event_id"] == event), None)
            before = {d: len(n) for d, n in notices.items()}

            def since(d):
                return notices[d][before[d]:]
            plain = say(pippa_hdr, "lunch soon everyone")
            time.sleep(6)
            assert notified(plain) is None, "a plain message notified with mentions only"
            assert not since("A") and not since("B"), f"a plain message showed a desktop notification: {notices}"
            keyword = say(pippa_hdr, f"who wants {KEYWORD} pizza tonight")
            n = wait_for("the keyword message in /notifications", lambda: notified(keyword), 15)
            assert any(isinstance(x, dict) and x.get("set_tweak") == "highlight" and x.get("value", True) for x in
                       n["actions"]), n
            wait_for("A's desktop notification for the keyword", lambda: any(KEYWORD in t for t in since("A")), 25)
            time.sleep(3)
            shown = [t for t in since("A") if KEYWORD in t]
            assert len(shown) == 1, f"A notified {len(shown)} times: {shown}"
            assert not since("B"), f"B, with desktop notifications off, notified: {since('B')}"
            print(f"Pippa in lounge: 'lunch soon everyone' notified nobody (not in /notifications, no desktop "
                  f"notification); '{KEYWORD}' was in /notifications as a highlight, A showed one desktop "
                  f"notification for it and B, switched off, none", flush=True)

            # --- lounge after: Compact, at each device's size ---------------------
            a.close()
            wait_for("A: lounge again", lambda: "zephyr" in {w for w, _, _ in a.words(a.feed())}, 20)
            time.sleep(1)
            compact = timeline_facts(a.timeline("compact-22"))
            b.close()
            b.open_lounge()
            compact_b = timeline_facts(b.timeline("compact-16"))
            ratio, ratio_b = compact["height"] / cozy["height"], compact_b["height"] / cozy["height"]
            assert not compact["today"] and compact["pippa"] >= len(PIPPA_LINES), f"Compact on A: {compact}"
            assert not compact_b["today"] and compact_b["pippa"] >= len(PIPPA_LINES), f"Compact on B: {compact_b}"
            assert ratio > 1.2, f"22 px text is only {ratio:.2f} times 16 px text"
            assert 0.85 < ratio_b < 1.15, f"B's 16 px text is {ratio_b:.2f} times A's 16 px text"
            print(f"lounge, Compact: Pippa's name on each of her lines ({compact['pippa']} on A, {compact_b['pippa']} on "
                  f"B), no 'Today at'; Zephyr {compact['height']:.1f} px on A at 22 px ({ratio:.2f}x) and "
                  f"{compact_b['height']:.1f} px on B at 16 px ({ratio_b:.2f}x)", flush=True)

            # --- Restart A: everything persists -----------------------------------
            a.page("notifications", "desktop-notifications")
            a.press("desktop-notifications", "off")
            wait_for("A: desktop notifications off in settings.json",
                     lambda: (a.local("settings.json") or {}).get("desktop_notifications") is False, 10)
            a.close()
            maps[0].unlink(missing_ok=True)
            kde.restart_native()
            a_win = wait_for("device A's window again", lambda: next(
                (w for w in kde.command("kdotool", "search", "--title", "Untethered", check=False).stdout.split()
                 if w != b_win), None), 60)
            kde.position(a_win, A_BOX[0], A_BOX[1], A_BOX[2] - A_BOX[0], A_BOX[3] - A_BOX[1])
            a.page("appearance", "display-compact")
            wait_for("A after restart: Compact at 22 px", lambda: a.layout.state("display-compact") == "selected"
                     and a.layout.get("font-size")["tip"] == "22px", 30)
            a.page("notifications", "notify-all")
            wait_for("A after restart: notifications", lambda: (
                a.layout.state("desktop-notifications"), a.layout.state("notify-mentions"),
                KEYWORD in a.layout.text("keyword-0").lower()) == ("off", "selected", True), 30)
            a.reveal("sound-join")
            assert a.layout.state("sound-join") == "off"
            a.page("privacy", "read-receipts")
            wait_for("A after restart: privacy", lambda: (
                a.layout.state("read-receipts"), a.layout.state("typing-notices"), a.layout.state("link-previews"),
                a.layout.state("search-indexing")) == ("on", "off", "off", "off"), 30)
            a.page("keybinds", "ptt-key")
            assert a.layout.text("ptt-key") == "F9"
            shot("a-restarted")
            print("A restarted: Compact, 22 px, desktop notifications off, mentions only, the keyword, Voice join off, "
                  "public receipts, typing off, previews off, indexing off and F9 all still there", flush=True)
        except Exception:
            # What both windows showed when it failed.
            shot("failure")
            raise


if __name__ == "__main__":
    main()
