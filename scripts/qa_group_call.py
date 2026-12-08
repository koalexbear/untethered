"""Group DM calls (calls plan C3): three native Linux clients in an encrypted
group DM, which `m.direct` lists for each of them, created as J3's New
message creates one.

Alice starts a voice call from the DM's header. Bruno and Clara both ring:
the incoming call card, from one MatrixRTC ring that mentions the room, as
Element Web's does. Clara declines: only her ring stops, Alice's call still
rings Bruno. Bruno accepts, and Alice and Bruno hear each other's tones
while Clara hears nothing. All three sidebars list who's in the call under
the DM. Clara's header offers Join call; she joins without a second ring,
and all three hear the other two. Then everyone leaves.
"""
import json
import os
import subprocess as sp
import time
from contextlib import ExitStack
from pathlib import Path
from urllib.parse import quote

from qa_desktop_dm import sfu_participants
from qa_native_paste import child, isolated_env, start_display, wait_for
from qa_voice_room import MEMBER, TONES, Desktop, evidence

RING = "org.matrix.msc4075.rtc.notification"
DECLINE = "org.matrix.msc4310.rtc.decline"


def call_events(path):
    """The rings and declines a client's debug build logged (engine/calls.rs)."""
    try:
        return [json.loads(line) for line in Path(path).read_text().splitlines() if line.strip()]
    except FileNotFoundError:
        return []


def test_group_dm(tmp, hs, name, root, backend, seed, http, secret):
    dirs = [tmp/f"p{i}" for i in range(3)]
    for p in dirs:
        p.mkdir()
    credentials = [seed(p, hs, room=False) for p in dirs]
    users = ["@"+f["username"]+":"+name for f, _ in credentials]
    names = ("Alice", "Bruno", "Clara")
    for user, (_, hdr), label in zip(users, credentials, names):
        http("PUT", hs+"/_matrix/client/v3/profile/"+quote(user, safe="")+"/displayname",
             headers=hdr, json={"displayname": label})
    auth = credentials[0][1]
    # What J3's New message sends (engine/dms.rs), with a name the fixture
    # can find in each window's title.
    room = http("POST", hs+"/_matrix/client/v3/createRoom", headers=auth, json={
        "name": "Huddle", "preset": "trusted_private_chat", "is_direct": True, "invite": users[1:],
        "initial_state": [{"type": "m.room.encryption", "state_key": "",
                           "content": {"algorithm": "m.megolm.v1.aes-sha2"}}]}).json()["room_id"]
    api = hs+"/_matrix/client/v3/rooms/"+quote(room, safe="")
    for _, hdr in credentials[1:]:
        http("POST", api+"/join", headers=hdr, json={})
    # Each client lists it in m.direct under the other two, as Element and
    # the matrix-sdk engine do: a group DM, with no one peer.
    for me, (_, hdr) in zip(users, credentials):
        http("PUT", hs+"/_matrix/client/v3/user/"+quote(me, safe="")+"/account_data/m.direct",
             headers=hdr, json={u: [room] for u in users if u != me})

    def members():
        return sorted(e["sender"] for e in http("GET", api+"/state", headers=auth).json()
                      if e["type"] == MEMBER and e["content"].get("application") == "m.call")

    def publications(n):
        peers = sfu_participants(secret, allow_empty=True)
        if len(peers) != n:
            return None
        tracks = {}
        for p in peers:
            a = [t for t in p.get("tracks", []) if t.get("type", "AUDIO") == "AUDIO"]
            if len(a) != 1:
                return None
            assert a[0]["encryption"] == "GCM" and a[0]["source"] == "MICROPHONE"
            tracks[p["identity"].rsplit(":", 1)[0]] = (p["sid"], a[0]["sid"])
        return tracks

    events = [d/"call-events.jsonl" for d in dirs]
    desks = []
    with ExitStack() as stack:
        sock = tmp/"pulse"
        for i, d in enumerate(dirs):
            env = isolated_env(d, backend, "x11")
            env.update(TOKIO_WORKER_THREADS="2", RAYON_NUM_THREADS="2", GOMAXPROCS="2")
            start_display(stack, d, env, "x11")
            env.update(PULSE_SERVER="unix:"+str(sock), PULSE_SOURCE=f"Mic{i}.monitor", PULSE_SINK=f"Out{i}",
                       UNTETHERED_QA_CALL_EVENTS=str(events[i]))
            if i == 0:
                stack.enter_context(child(["pulseaudio", "-n", "--daemonize=no", "--exit-idle-time=-1", "--use-pid-file=no",
                    f"--load=module-native-protocol-unix socket={sock} auth-anonymous=1",
                    *(f"--load=module-null-sink sink_name={k}{j} channels=1 rate=48000" for j in range(3) for k in ("Mic", "Out"))], env))
                wait_for("private audio devices", lambda: sock.is_socket() and
                         "Out2" in sp.run(["pactl", "list", "short", "sinks"], env=env, capture_output=True, text=True).stdout)
            desks.append(Desktop(stack, root, env, i, room="Huddle"))
        alice, bruno, clara = desks
        try:
            def audio_counts():
                def devices(kind):
                    return {v["name"]: int(v["index"]) for v in json.loads(alice.cmd("pactl", "-f", "json", "list", kind))}
                def streams(kind, port):
                    return [int(v[port]) for v in json.loads(alice.cmd("pactl", "-f", "json", "list", kind))
                            if v["properties"].get("application.name") == "Untethered"
                            and v["properties"].get("media.name") != "Incoming call"]
                sources, sinks = devices("sources"), devices("sinks")
                inputs, outputs = streams("source-outputs", "source"), streams("sink-inputs", "sink")
                return [(inputs.count(sources[f"Mic{i}.monitor"]), outputs.count(sinks[f"Out{i}"])) for i in range(3)]

            def sidebar(peer, n):
                # Who's in the call, under the group DM (calls plan U3 rows).
                return all((names[i].lower() in peer.layout.text(f"voice-user:{u}").lower()) == (i < n)
                           for i, u in enumerate(users))

            def rings():
                return {e["event_id"]: e for log in events for e in call_events(log) if e["type"] == RING}

            # Alice starts a voice call from the group DM's header.
            alice.click("voice")
            wait_for("Alice's call membership", lambda: members() == [users[0]], 30)

            def ringing(peer):
                return peer.layout.state("incoming-card") == "voice" and peer.layout.find("incoming-decline")
            wait_for("Bruno and Clara ring", lambda: ringing(bruno) and ringing(clara), 25)
            for peer in (bruno, clara):
                card = peer.layout.text("incoming-card")
                assert "Alice" in card and "Huddle" in card, card
            wait_for("Alice's strip says Calling", lambda: alice.layout.state("call-strip") == "calling", 8)
            sent = wait_for("the ring in Bruno's and Clara's logs", lambda: (r := rings()) and all(
                any(e["type"] == RING for e in call_events(log)) for log in events[1:]) and r, 15)
            assert len(sent) == 1, sent
            (ring_id, ring), = sent.items()
            content = ring["content"]
            assert ring["sender"] == users[0], ring
            assert content["notification_type"] == "ring" and content["m.call.intent"] == "audio", content
            assert content["m.mentions"] == {"user_ids": [], "room": True}, content
            assert content["m.relates_to"]["rel_type"] == "m.reference", content
            evidence(desks, "group-dm-ringing")
            print("Ring: one MatrixRTC ring (notification_type ring, m.mentions.room, intent audio) rang both "
                  "Bruno and Clara with the incoming call card naming Alice and Huddle; Alice's strip said Calling.",
                  flush=True)

            # Clara declines: her ring stops, Bruno's doesn't, Alice still rings.
            clara.click("decline")
            wait_for("Clara's card gone", lambda: not clara.layout.get("incoming-card"), 8)
            wait_for("Clara's decline in her log", lambda: any(
                e["type"] == DECLINE and e["content"]["m.relates_to"]["event_id"] == ring_id
                for e in call_events(events[2])), 10)
            time.sleep(2)
            assert ringing(bruno), "Clara's decline stopped Bruno's ring"
            assert alice.layout.state("call-strip") == "calling", alice.layout.text("call-strip")
            assert members() == [users[0]]
            print("Decline: Clara's card closed and her decline went out; Bruno kept ringing and Alice's call "
                  "kept calling.", flush=True)

            # Bruno accepts; Alice and Bruno talk, Clara hears nothing.
            bruno.click("accept")
            wait_for("Alice and Bruno in the call", lambda: members() == sorted(users[:2]), 30)
            pair = wait_for("two encrypted microphones", lambda: publications(2), 30)
            assert set(pair) == set(users[:2]), pair
            wait_for("Alice and Bruno hear each other, Clara nothing",
                     lambda: alice.hears({TONES[1]}) and bruno.hears({TONES[0]}) and clara.hears(set()), 25)
            assert audio_counts() == [(1, 1), (1, 1), (0, 0)], audio_counts()
            wait_for("Alice's strip gone once answered", lambda: not alice.layout.get("call-strip"), 8)
            wait_for("Alice and Bruno under the DM on all three sidebars", lambda: all(sidebar(d, 2) for d in desks), 12)
            # Alice's stage: a tile for each of them, under GROUP CALL.
            alice.press(*alice.layout.wait("call-room"))
            wait_for("Alice's stage with both tiles", lambda: alice.layout.get(f"stage-tile:{users[0]}")
                     and alice.layout.get(f"stage-tile:{users[1]}")
                     and not alice.layout.get(f"stage-tile:{users[2]}"), 15)
            words = {w for w, _, _ in alice.words()}
            assert "group" in words and "call" in words, sorted(words)
            evidence(desks, "group-dm-pair")
            alice.click("chat")
            alice.layout.wait("stage-chat", "on")
            assert alice.layout.get(f"stage-tile:{users[1]}") and alice.layout.get("bar-disconnect")
            alice.cmd("xdotool", "windowfocus", alice.win, "type", "Greetings from the dock")
            alice.cmd("xdotool", "key", "Return")
            wait_for("Bruno reads Alice's docked message", lambda: "greetings" in {
                w for w, _, _ in bruno.words()}, 20)
            assert publications(2) == pair
            evidence(desks, "group-dm-chat-dock")
            alice.press(*alice.layout.wait("dock-expand"))
            wait_for("Alice back in the chat", lambda: alice.layout.find("call-room")
                     and not alice.layout.get(f"stage-tile:{users[1]}"), 12)
            print(f"Pair: Alice heard {TONES[1]} Hz and Bruno {TONES[0]} Hz (12 consecutive 100 ms windows), two GCM "
                  "microphones at the SFU, Clara's speaker silent with no call streams; every sidebar listed Alice "
                  "and Bruno under Huddle, and Alice's stage (GROUP CALL) had their two tiles.", flush=True)

            # Clara joins later from the header, without another ring.
            join = wait_for("Join call in Clara's header", lambda: clara.layout.find("join-call"), 12)
            assert not alice.layout.get("join-call") and not bruno.layout.get("join-call")
            clara.press(*join)
            wait_for("all three in the call", lambda: members() == sorted(users), 30)
            three = wait_for("three encrypted microphones", lambda: publications(3), 30)
            assert {u: three[u] for u in pair} == pair, "Clara's join replaced Alice's or Bruno's tracks"
            expected = [set(TONES[:3]) - {hz} for hz in TONES[:3]]
            wait_for("three-way decoded audio", lambda: all(d.hears(h) for d, h in zip(desks, expected)), 25)
            assert audio_counts() == [(1, 1)] * 3, audio_counts()
            wait_for("all three under the DM on every sidebar", lambda: all(sidebar(d, 3) for d in desks), 12)
            wait_for("no Join call while in it", lambda: not clara.layout.get("join-call"), 8)
            assert len(rings()) == 1, f"joining rang again: {list(rings())}"
            evidence(desks, "group-dm-three")
            for i, heard in enumerate(expected):
                print(f"Client {i+1}: input {TONES[i]} Hz; speaker received {sorted(heard)} Hz, no self tone.", flush=True)
            print("Join call: Clara joined from the header with no second ring; Alice's and Bruno's microphone "
                  "tracks were unchanged.", flush=True)

            # Clara leaves; the call carries on for the other two; then they leave.
            clara.click("leave")
            wait_for("Clara left MatrixRTC", lambda: members() == sorted(users[:2]), 20)
            assert wait_for("Clara left the SFU", lambda: publications(2), 20) == pair
            alice.tone, bruno.tone = 3, 4
            wait_for("fresh pair audio after Clara left",
                     lambda: alice.hears({TONES[4]}) and bruno.hears({TONES[3]}) and clara.hears(set()), 20)
            wait_for("Join call back in Clara's header", lambda: clara.layout.find("join-call"), 12)
            for d in (alice, bruno):
                d.click("leave")
            wait_for("no call memberships", lambda: not members(), 20)
            wait_for("all call audio released", lambda: audio_counts() == [(0, 0)] * 3, 15)
            wait_for("no Join call once it ended", lambda: not any(d.layout.get("join-call") for d in desks), 12)
            print("Leave: after Clara left, Alice and Bruno decoded fresh 830/530 Hz with unchanged tracks and her "
                  "header offered Join call again; once all left, 0 memberships, 0 call streams, no Join call.",
                  flush=True)
        except Exception:
            for d in desks:
                print("Desktop", d.i+1, "labels:", [w for w, _, _ in d.words()],
                      "PCM amplitudes:", [int(n) for n in d.windows[-1]] if d.windows else [])
                print("Desktop", d.i+1, d.layout.missing(), "· call status:", d.layout.text("call-status"), flush=True)
            for log in events:
                print(log.name, [(e["type"], e["sender"]) for e in call_events(log)], flush=True)
            print("Call members:", members(), flush=True)
            raise


def test_element_room_call(tmp, hs, name, jwt, root, backend, seed, http, service, *, text_room, element_service=None):
    """Two-way audio with Element: Alice rings the group DM, or Bob starts
    a voice chat in an ordinary text channel and Alice explicitly joins."""
    import array
    import base64
    import hashlib
    import math
    import re
    import secrets
    import shutil
    import threading
    import wave
    from urllib.parse import urlsplit

    from cryptography import x509
    from cryptography.hazmat.primitives import serialization
    from playwright.sync_api import sync_playwright
    from qa_desktop_dm import element_microphone
    from qa_kwin_element import element_server, login_element
    from qa_rtc_audio import call_services

    adir, bdir = tmp/"alice", tmp/"bob"
    for d in (adir, bdir):
        d.mkdir()
    (alice_f, ahdr), (bob_f, bhdr) = seed(adir, hs, room=False), seed(bdir, hs, room=False)
    carol_f = http("POST", hs+"/_matrix/client/v3/register", json={
        "auth": {"type": "m.login.dummy"}, "username": "media"+secrets.token_hex(4),
        "password": secrets.token_urlsafe(24)}).json()
    chdr = {"Authorization": "Bearer "+carol_f["access_token"]}
    alice, bob = ("@"+f["username"]+":"+name for f in (alice_f, bob_f))
    carol = carol_f["user_id"]
    users, headers = (alice, bob, carol), (ahdr, bhdr, chdr)
    for user, hdr, label in zip(users, headers, ("Alice", "Bob", "Carol")):
        http("PUT", hs+"/_matrix/client/v3/profile/"+quote(user, safe="")+"/displayname",
             headers=hdr, json={"displayname": label})
    room = http("POST", hs+"/_matrix/client/v3/createRoom", headers=ahdr, json={
        "name": "Huddle", "preset": "trusted_private_chat", "is_direct": not text_room, "invite": [bob, carol],
        "initial_state": [{"type": "m.room.encryption", "state_key": "",
                           "content": {"algorithm": "m.megolm.v1.aes-sha2"}}]}).json()["room_id"]
    api = hs+"/_matrix/client/v3/rooms/"+quote(room, safe="")
    for hdr in headers[1:]:
        http("POST", api+"/join", headers=hdr, json={})
    if not text_room:
        for me, hdr in zip(users, headers):
            http("PUT", hs+"/_matrix/client/v3/user/"+quote(me, safe="")+"/account_data/m.direct",
                 headers=hdr, json={u: [room] for u in users if u != me})

    def members():
        return sorted(e["sender"] for e in http("GET", api+"/state", headers=ahdr).json()
                      if e["type"] == MEMBER and e["content"].get("application") == "m.call")

    # Element's microphone: Bruno's tone in the native fixture, which the
    # desktop's speaker analysis knows.
    wav = tmp/"element-mic.wav"
    with wave.open(str(wav), "wb") as w:
        w.setparams((1, 2, 48000, 0, "NONE", "not compressed"))
        w.writeframes(array.array("h", (round(8500*math.sin(i*math.tau*TONES[1]/48000)) for i in range(48000))).tobytes())
    log = adir/"call-events.jsonl"
    with call_services(tmp, name, jwt, service) as secret, ExitStack() as stack:
        element_port, element_secret = 18820, secret
        if element_service:
            element_port = 18830
            element_secret = stack.enter_context(call_services(tmp, name, element_service, service, port=element_port))
        web = stack.enter_context(element_server(hs, server_name=name, rtc_service=element_service or jwt))
        pw = stack.enter_context(sync_playwright())
        leaf = x509.load_pem_x509_certificate((tmp/"tls.crt").read_bytes())
        spki = leaf.public_key().public_bytes(serialization.Encoding.DER, serialization.PublicFormat.SubjectPublicKeyInfo)
        pin = base64.b64encode(hashlib.sha256(spki).digest()).decode()
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM") or shutil.which("chromium"), args=[
            "--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream", "--mute-audio",
            "--ignore-certificate-errors-spki-list="+pin, "--use-file-for-fake-audio-capture="+str(wav),
            "--autoplay-policy=no-user-gesture-required"])
        stack.callback(browser.close)
        ctx = browser.new_context(permissions=["microphone", "camera"])
        if element_service:
            # Keep the Matrix room and its federation independent of the test
            # variable: only the service Element discovers differs.
            transports = [{"type":"livekit", "livekit_service_url":element_service}]
            ctx.route("**/.well-known/matrix/client*", lambda r: r.fulfill(json={
                "m.homeserver":{"base_url":hs}, "org.matrix.msc4143.rtc_foci":transports}))
            ctx.route("**/rtc/transports*", lambda r: r.fulfill(json={"rtc_transports":transports}))
        ctx.add_init_script(path=root/"scripts/qa_rtc_pcm.js")
        page = login_element(ctx, web, bob_f, room)
        ring_started = threading.Event()
        page.on("console", lambda m: ring_started.set()
                if "LegacyCallHandler.play(ringAudio): playing audio successfully" in m.text else None)
        # Element Call's key handling, for a failure report.
        keylog = []
        page.on("console", lambda m: keylog.append(f"{time.monotonic():.2f} {m.text[:300]}")
                if re.search(r"key|e2ee|crypt|decod|frame", m.text, re.I) else None)

        env = isolated_env(adir, backend, "x11")
        env.update(TOKIO_WORKER_THREADS="2", RAYON_NUM_THREADS="2", GOMAXPROCS="2")
        start_display(stack, adir, env, "x11")
        sock = adir/"pulse"
        env.update(PULSE_SERVER="unix:"+str(sock), PULSE_SOURCE="Mic0.monitor", PULSE_SINK="Out0",
                   UNTETHERED_QA_CALL_EVENTS=str(log), UNTETHERED_QA_RECOVERY="1")
        # The client's call trace (keys, rejoins), kept with KWIN_QA_DEBUG.
        trace = stack.enter_context((Path(os.environ.get("KWIN_QA_DEBUG") or adir)/"native.log").open("w"))
        stack.enter_context(child(["pulseaudio", "-n", "--daemonize=no", "--exit-idle-time=-1", "--use-pid-file=no",
            f"--load=module-native-protocol-unix socket={sock} auth-anonymous=1",
            *(f"--load=module-null-sink sink_name={k}0 channels=1 rate=48000" for k in ("Mic", "Out"))], env))
        wait_for("private audio devices", lambda: sock.is_socket() and
                 "Out0" in sp.run(["pactl", "list", "short", "sinks"], env=env, capture_output=True, text=True).stdout)
        desk = Desktop(stack, root, env, 0, room="Huddle", log=trace)

        def roster():
            return sorted(page.evaluate("""r=>{const c=window.mxMatrixClientPeg.get();return c.matrixRTC
                .getRoomSession(c.getRoom(r)).memberships.map(m=>m.userId)}""", room))

        def widget():
            return next((f for f in page.frames if urlsplit(f.url).path.startswith("/widgets/element-call/")), None)
        def join_group_dm():
            desk.click("voice")
            toast = page.locator(".mx_IncomingCallToast_content")
            toast.get_by_text("Incoming voice call", exact=True).wait_for(timeout=25000)
            assert "Huddle" in toast.inner_text(), toast.inner_text()
            wait_for("Element's ringtone", lambda: ring_started.is_set(), 8)
            wait_for("Alice's strip says Calling", lambda: desk.layout.state("call-strip") == "calling", 8)
            ring = page.evaluate("""r=>window.mxMatrixClientPeg.get().getRoom(r).getLiveTimeline().getEvents()
                .filter(e=>e.getType()==='org.matrix.msc4075.rtc.notification')
                .map(e=>[e.getSender(),e.getWireType(),e.getContent()])""", room)
            assert len(ring) == 1 and ring[0][:2] == [alice, "m.room.encrypted"], ring
            content = ring[0][2]
            assert content["notification_type"] == "ring" and content["m.mentions"] == {"user_ids": [], "room": True}, content
            evidence([desk], "group-dm-element-ringing")
            print("Element rang: our encrypted group DM ring (notification_type ring, m.mentions.room) showed Bob's "
                  "incoming voice call toast for Huddle and started Element's ringtone.", flush=True)

            toast.get_by_role("button", name="Join", exact=True).click()

        def open_text_call():
            # Element 1.12 labels its single call action in rooms with more
            # than two members "Video call". It's the same room-wide session.
            page.get_by_role("button", name="Video call", exact=True).click(timeout=15000)
            def started():
                w = widget()
                if w:
                    join = w.get_by_role("button", name=re.compile(r"^(Start call|Join call|Enter call|Join)$", re.I))
                    if join.count() and join.first.is_visible():
                        join.first.click(timeout=2000)
                return roster() == [bob]
            wait_for("Bob started the text channel's call in Element", started, 30)
            row = desk.layout.wait("text-voice:"+room)
            assert "Bob" in desk.layout.get("text-voice:"+room)["tip"]
            desk.press(*row)
            assert members() == [bob] and not desk.layout.get("incoming-card")
            join = desk.layout.wait("join-call")
            assert "1 in voice" in desk.layout.text("join-call")
            evidence([desk], "text-room-join")
            desk.press(*join)

        try:
            if text_room:
                open_text_call()
            else:
                join_group_dm()
            wait_for("Alice and Bob in the call", lambda: roster() == sorted([alice, bob]), 25)
            if element_microphone(page, bob, element_secret, port=element_port):
                print("Element Call had joined without publishing its microphone; switching it off and on published it.",
                      flush=True)
            w = wait_for("Element Call widget", widget, 10)
            try:
                # Every receiver's meter: Element can hold an idle receiver
                # besides the one that plays (qa_rtc_pcm.js).
                wait_for(f"Element decodes the desktop's {TONES[0]} Hz",
                         lambda: w.evaluate("(window.qaAudioMix?.() ?? []).some(m=>m.run410>=10)"), 30)
                wait_for(f"the desktop hears Element's {TONES[1]} Hz", lambda: desk.hears({TONES[1]}), 20)
            except RuntimeError:
                print("Element audio stats:", w.evaluate("window.qaAudioStats?.() ?? null"),
                      "meters:", w.evaluate("window.qaAudioMix?.() ?? null"),
                      "RTP:", w.evaluate("window.qaRtpAudio?.() ?? null"), flush=True)
                print("Desktop PCM windows:", [[int(a) for a in amps] for amps in list(desk.windows)[-4:]], flush=True)
                print("SFU identities:", [p["identity"] for p in sfu_participants(secret, allow_empty=True)], flush=True)
                print("Element key log:", *keylog[-120:], sep="\n  ", flush=True)
                raise
            def publishers(secret, port):
                return {p["identity"].rsplit(":", 1)[0]: tracks for p in sfu_participants(secret, port=port)
                        if (tracks := [t.get("encryption") for t in p.get("tracks", []) if t.get("source") == "MICROPHONE"])}
            tracks = publishers(secret, 18820)
            if element_service:
                assert tracks == {alice: ["GCM"]}, tracks
                assert publishers(element_secret, element_port) == {bob: ["GCM"]}
            else:
                assert tracks == {alice: ["GCM"], bob: ["GCM"]}, tracks
            wait_for("Alice's call answered", lambda: not desk.layout.get("call-strip"), 8)
            evidence([desk], "text-room-voice" if text_room else "group-dm-element-call")
            print(f"Element decoded the desktop's {TONES[0]} Hz and the desktop's "
                   f"speaker {TONES[1]} Hz from Element; both microphones GCM encrypted.", flush=True)
            if text_room:
                assert not desk.layout.get("stage-tile:"+bob)
                desk.press(650, 718)
                desk.cmd("xdotool", "windowfocus", desk.win, "type", "Still chatting in Huddle")
                desk.cmd("xdotool", "key", "Return")
                wait_for("Element decrypts the message sent while in voice", lambda: page.evaluate(
                    """r=>window.mxMatrixClientPeg.get().getRoom(r).getLiveTimeline().getEvents()
                    .some(e=>e.getContent().body==='Still chatting in Huddle')""", room), 20)

            w.get_by_role("button", name="End call", exact=True).click(timeout=8000)
            wait_for("Bob left", lambda: members() == [alice], 20)
            if element_service:
                wait_for("last subscriber left Element's SFU", lambda: not sfu_participants(
                    element_secret, allow_empty=True, port=element_port), 20)
            time.sleep(3)
            assert members() == [alice], "Alice's call ended when Bob hung up"
            desk.click("leave")
            wait_for("no call memberships", lambda: not members(), 20)
            print("Bob hung up in Element; Alice's call carried on, as a voice room's does, until she left.", flush=True)
            if text_room:
                wait_for("idle text channel", lambda: not desk.layout.get("text-voice:"+room)
                         and not desk.layout.get("join-call"), 12)
                x, y = next((x, y) for w, x, y in desk.words() if w == "huddle" and x < 310)
                desk.right_press(x, y)
                desk.press(*desk.layout.wait("menu-start-voice-chat"))
                wait_for("Element sees Alice's new voice chat", lambda: roster() == [alice], 25)
                desk.layout.wait("text-voice:"+room)
                assert not any(e["type"] == RING and e["sender"] == alice for e in call_events(log))
                assert not ring_started.is_set() and not page.locator(".mx_IncomingCallToast_content").is_visible()
                desk.click("leave")
                wait_for("Alice's quiet call ended", lambda: not roster() and not desk.layout.get("text-voice:"+room), 20)
                print("Text channel: joining left the composer open; Element received Alice's message. "
                      "Starting from the channel menu sent no ring, and leaving cleared the indicator.", flush=True)
        except Exception:
            print("Desktop labels:", [w for w, _, _ in desk.words()], desk.layout.missing(), flush=True)
            print("Element roster:", roster(), "toast:", page.locator(".mx_IncomingCallToast_content").all_text_contents(),
                  "memberships:", members(), "ring log:", [(e["type"], e["sender"]) for e in call_events(log)], flush=True)
            raise
