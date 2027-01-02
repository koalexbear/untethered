"""Checks of the browser client's calls in Chromium or Firefox, with their
simulated microphones (a tone each), cameras and screens.

    qa_web_calls.py --devices

--devices makes no call: signed in to a disposable local Synapse, on the
Voice & Video page it runs the mic test (the meter must follow the tone, and
the tone must come out of the speakers' end of the audio graph, and stop
when the test does) and the camera preview, and checks that both devices are
let go of afterwards.

    experiments/rtc-audio/run_element.sh --web-calls room|dm|group|stage|reconnect|element

makes real calls through a private LiveKit server, which must report every
track encrypted (test-media-interop.py):

- room: Alice's Linux client and two browsers in a voice channel. Everyone
  hears the other two; mute, deafen, push to talk, camera, screen sharing and
  leaving.
- dm: a Linux client and a browser ring each other; declining, answering with
  video, and watching a window shared from Linux.
- group: a browser rings a group DM; one answers, one joins later.
- stage: a share's sound, drawing on it, full screen and the colour game.
- reconnect: a browser loses its call server, then its whole network, and
  the call comes back.
- element: a browser and Element Web ring each other, with cameras; with
  --split-call-servers each sends through a LiveKit server of its own.

Build with scripts/rust-web.sh first; needs what qa_matrix_sdk_web.py needs.
CHROMIUM picks another Chromium. QA_FIREFOX=1 makes the first browser
Playwright's Firefox, and a path that one; its screen picker can't be
answered, so stage needs Chromium. Firefox is slow with a debug build.
QA_EVIDENCE is a folder for screenshots. Stops everything it starts.
"""
import argparse
import contextlib
import functools
from http.server import ThreadingHTTPServer
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import threading
import time
from types import SimpleNamespace
from urllib.parse import quote, urlsplit

from PIL import Image
from playwright.sync_api import Error as PlaywrightError, sync_playwright

from qa_matrix_sdk_web import Quiet, VIEWPORT, wait_for, words
from qa_media_previews import homeserver, interop
from qa_web_login import login_client

# Each client's microphone in a call (qa_voice_room.py's).
TONES = (410, 670, 1030)
# The first browser is then Firefox: Playwright's, or the one at this path.
FIREFOX = os.getenv("QA_FIREFOX")
WEB = "Firefox" if FIREFOX else "Chromium"
DIST = Path(__file__).resolve().parents[1] / "rust-client/web/dist"
# Before the client starts: ask for its control map, and watch what it opens
# and what reaches the speakers.
WATCH = """
Error.stackTraceLimit = 40;
window.untetheredQaLayout = "{}";
window.opened = [];
const taps = new Set();
// The page's connections, and what they send and get, for a failure.
const connections = new Set(), Connection = window.RTCPeerConnection;
window.RTCPeerConnection = class extends Connection {
    constructor(...args) { super(...args); connections.add(this); }
};
window.traffic = async () => (await Promise.all([...connections].map(async c => {
    const senders = c.getSenders().map(s => s.track && `${s.track.kind} ${s.track.readyState}` +
        `${s.track.muted ? " muted" : ""}${s.track.enabled ? "" : " off"}`).filter(Boolean);
    return [c.connectionState, ...senders, ...[...(await c.getStats()).values()].flatMap(r =>
        r.type === "media-source" ? [`source energy ${r.totalAudioEnergy}`] :
        r.type === "outbound-rtp" ? [`sent ${r.kind} ${r.packetsSent} packets ${r.bytesSent} bytes`] :
        r.type === "inbound-rtp" ? [`got ${r.kind} ${r.packetsReceived} packets`] : [])].join(", ");
}))).concat([...taps].map(t => "graph " + t.context.state));
for (const name of ["getUserMedia", "getDisplayMedia"]) {
    const open = navigator.mediaDevices?.[name]?.bind(navigator.mediaDevices);
    if (open) navigator.mediaDevices[name] = async constraints => {
        // The tone is steady, which noise suppression would take away.
        if (constraints.audio) Object.assign(constraints.audio,
            {noiseSuppression: false, autoGainControl: false, echoCancellation: false});
        const stream = await open(constraints);
        window.opened.push(...stream.getTracks());
        return stream;
    };
}
const connect = AudioNode.prototype.connect;
AudioNode.prototype.connect = function (to, ...rest) {
    if (to instanceof AudioDestinationNode) {
        to.context.tap ??= new AnalyserNode(to.context, {fftSize: 8192, smoothingTimeConstant: 0});
        connect.call(this, to.context.tap);
        taps.add(to.context.tap);
    }
    return connect.call(this, to, ...rest);
};
// What the page's audio graphs play together (the client's own sounds have
// one of their own): the level in dB at each frequency. A closed graph keeps
// its last sound.
const playing = use => [...taps].filter(t => t.context.state === "running").map(tap => {
    const bins = new Float32Array(tap.frequencyBinCount);
    tap.getFloatFrequencyData(bins);
    return use(bins, tap.context.sampleRate / tap.fftSize);
});
// The level of each of these pitches.
window.pitches = all => {
    const levels = playing((bins, step) => all.map(hz => {
        const at = Math.round(hz / step);
        return Math.max(...bins.slice(at - 2, at + 3));
    }));
    return all.map((_, i) => Math.max(-200, ...levels.map(l => l[i])));
};
// The loudest pitch and its level.
window.hear = () => playing((bins, step) => {
    let best = 0;
    bins.forEach((v, i) => { if (v > bins[best]) best = i; });
    return [best * step, Math.max(bins[best], -200)];
}).reduce((a, b) => b[1] > a[1] ? b : a, [0, -200]);
"""


# A tone that never stops is background noise to the automatic sensitivity,
# and to noise suppression: in a call both are off, as in the Linux fixtures.
PLAIN = """try {
    localStorage["untethered:voice:v1"] ??= JSON.stringify({echo_cancellation: false, noise_suppression: false,
        gain_control: false, auto_sensitivity: false, threshold: -100});
} catch {}"""


class Client:
    """A Chromium page running the web client, driven by its control map."""
    def __init__(self, browser, url, plain=True, **context):
        self.context = browser.new_context(viewport=VIEWPORT, **context)
        self.page = self.context.new_page()
        self.errors = []
        self.page.on("pageerror", lambda e: self.errors.append(f"{e}\n{e.stack or ''}"[:9000]))
        self.page.on("console", lambda m: m.type == "error" and self.errors.append(m.text))
        # Everything it says, LiveKit's library included, for a failure.
        self.said = []
        self.page.on("console", lambda m: self.said.append(f"{time.monotonic():.2f} {m.type} {m.text[:600]}"))
        self.page.add_init_script(WATCH)
        if plain:
            self.page.add_init_script(PLAIN)
        self.url = url

    def sign_in(self, fixture, room="media-proof"):
        login_client(self.page, self.url, fixture, room=room)
        self.page.evaluate("""import(new URL("livekit-client.js", document.baseURI))
            .then(library => library.setLogLevel("debug"))""")

    def controls(self):
        text = self.page.evaluate("window.untetheredQaLayout")
        return json.loads(text or "{}").get("controls", {})

    def get(self, name, state=None):
        found = self.controls().get(name)
        return found if found and state in (None, found["state"]) else None

    def wait(self, name, state=None, timeout=20):
        try:
            return wait_for(f"{name} {state or ''}", lambda: self.get(name, state), timeout)
        except RuntimeError as e:
            self.shot("failed")
            raise RuntimeError(f"{e}; there are {sorted(self.controls())}; page errors {self.errors}") from None

    def click(self, name, state=None, timeout=20):
        c = self.wait(name, state, timeout)
        # A settings page scrolls.
        for _ in range(40):
            if c["y"] + c["h"] < VIEWPORT["height"] - 4:
                break
            self.page.mouse.move(c["x"] + c["w"] / 2, VIEWPORT["height"] - 30)
            self.page.mouse.wheel(0, 120)
            # The map follows within 300 ms; wait for it to rest.
            before = None
            while before != c["y"]:
                before = c["y"]
                time.sleep(.7)
                c = self.get(name) or c
        self.page.mouse.click(c["x"] + c["w"] / 2, c["y"] + c["h"] / 2)

    def press(self, word, where=lambda x, y: True):
        """Click a button the control map hasn't, by its text."""
        self.page.mouse.click(*wait_for(f"“{word}”", lambda: next(
            ((x, y) for w, x, y in words(self.page) if w == word and where(x, y)), None), 20))

    def shot(self, name):
        picture = Image.open(io.BytesIO(self.page.screenshot())).convert("RGB")
        if folder := os.getenv("QA_EVIDENCE"):
            picture.save(Path(folder) / f"web-calls-{name}.png")
        return picture

    def live(self, kind):
        return self.page.evaluate(
            "k => opened.filter(t => t.kind === k && t.readyState === 'live').length", kind)

    def hears_only(self, *expected):
        """Whether the speakers get these of the call's tones and no others."""
        levels = self.page.evaluate("pitches", list(TONES))
        return all(level > -60 if hz in expected else level < -75 for hz, level in zip(TONES, levels))

    def loud(self):
        """Whether the page plays anything."""
        return self.page.evaluate("hear()")[1] > -65

    def hears(self, pitch=440):
        """Whether that tone is the loudest thing going to the speakers."""
        hz, level = self.page.evaluate("hear()")
        return level if abs(hz - pitch) < 12 and level > -70 else None


@contextlib.contextmanager
def chromium(tmp, tones=(440,), flags=(), wrap=lambda chromium, port: chromium):
    """A Chromium for each tone, which is its microphone (and its pretend
    screen's sound), and the client's address. `wrap` may run it some other
    way, told the port that serves the client."""
    with contextlib.ExitStack() as stack:
        server = stack.enter_context(
            ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=DIST)))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        stack.callback(server.shutdown)
        pw = stack.enter_context(sync_playwright())
        browsers = []
        for hz in tones:
            tone = tmp / f"mic-{hz}.wav"
            subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i",
                            f"sine=frequency={hz}:sample_rate=48000", "-af", "volume=4", "-t", "10", str(tone)],
                           check=True)
            if FIREFOX and not browsers:
                # Firefox offers the address its default route uses. The calls'
                # private network has none; this one's leads nowhere.
                if subprocess.run(["ip", "link", "show", "rtc-test"], capture_output=True).returncode == 0:
                    subprocess.run(["ip", "route", "add", "default", "dev", "rtc-test"], check=True)
                browsers.append(pw.firefox.launch(
                    executable_path=None if FIREFOX == "1" else FIREFOX, firefox_user_prefs={
                        "media.navigator.streams.fake": True, "media.navigator.permission.disabled": True,
                        "media.navigator.audio.fake_frequency": hz, "media.autoplay.default": 0,
                        # The fixture's network has only loopback and dummy addresses.
                        "media.peerconnection.ice.loopback": True,
                        "media.peerconnection.ice.obfuscate_host_addresses": False}))
                stack.callback(browsers[-1].close)
                continue
            browsers.append(pw.chromium.launch(
                executable_path=wrap(os.getenv("CHROMIUM") or shutil.which("chromium"), server.server_port),
                args=["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream",
                      f"--use-file-for-fake-audio-capture={tone}", "--mute-audio",
                      "--autoplay-policy=no-user-gesture-required", *flags]))
            stack.callback(browsers[-1].close)
        yield browsers, f"http://127.0.0.1:{server.server_port}/"


NAMES = ("Alice", "Bruno", "Clara")


def people(tmp, hs, name, seed, http, kind, count, room="Atrium", named=True):
    """That many accounts in an encrypted `kind` of room: "voice" (a voice
    channel) or "dm" (for two, or a group's)."""
    from qa_voice_room import MEMBER

    dirs = [tmp / n.lower() for n in NAMES[:count]]
    for d in dirs:
        d.mkdir()
    accounts = [seed(d, hs, room=False) for d in dirs]
    users = [f"@{f['username']}:{name}" for f, _ in accounts]
    if named:
        for user, (_, auth), label in zip(users, accounts, NAMES):
            http("PUT", f"{hs}/_matrix/client/v3/profile/{quote(user, safe='')}/displayname", headers=auth,
                 json={"displayname": label})
    auth = accounts[0][1]
    events = {e: 0 for e in (MEMBER, "org.matrix.msc4143.rtc.slot", "org.matrix.msc4075.rtc.notification")}
    room_id = http("POST", hs + "/_matrix/client/v3/createRoom", headers=auth, json={
        "name": room, "preset": "private_chat", "invite": users[1:], "is_direct": kind == "dm",
        **({"creation_content": {"type": "org.matrix.msc3417.call"}} if kind == "voice" else {}),
        "power_level_content_override": {"events": events, "notifications": {"room": 0}},
        "initial_state": [{"type": "m.room.encryption", "state_key": "",
                           "content": {"algorithm": "m.megolm.v1.aes-sha2"}}]}).json()["room_id"]
    api = f"{hs}/_matrix/client/v3/rooms/{quote(room_id, safe='')}"
    for _, hdr in accounts[1:]:
        http("POST", api + "/join", headers=hdr, json={})
    if kind == "dm":
        for me, (_, hdr) in zip(users, accounts):
            http("PUT", f"{hs}/_matrix/client/v3/user/{quote(me, safe='')}/account_data/m.direct", headers=hdr,
                 json={u: [room_id] for u in users if u != me})

    def members():
        return sorted(e["sender"] for e in http("GET", api + "/state", headers=auth).json()
                      if e["type"] == MEMBER and e["content"].get("application") == "m.call")

    return SimpleNamespace(dirs=dirs, fixtures=[f for f, _ in accounts], users=users, id=room_id, room=room,
                           members=members)


def encrypted_tracks(secret, port=18820):
    """Everyone's tracks at the SFU, which must all be encrypted."""
    from qa_desktop_dm import sfu_participants

    found = {}
    for p in sfu_participants(secret, allow_empty=True, port=port):
        for t in p.get("tracks", []):
            assert t.get("encryption") == "GCM", t
            found[p["identity"].rsplit(":", 1)[0], t["source"]] = t
    return found


def linux_client(stack, tmp, folder, root, backend, room, screens=False, player=False):
    """A native client with a private display and sound; with `screens`, in
    KWin, whose portals lend it a camera and windows."""
    from qa_native_paste import child, isolated_env, start_display
    from qa_voice_room import Desktop

    env = isolated_env(folder, backend, "wayland" if screens else "x11")
    if not screens:
        start_display(stack, folder, env, "x11")
    pulse = tmp / "pulse"
    env.update(PULSE_SERVER=f"unix:{pulse}", PULSE_SOURCE="Mic0.monitor", PULSE_SINK="Out0",
               RAYON_NUM_THREADS="2", TOKIO_WORKER_THREADS="2")
    if FIREFOX:
        # A graphics card makes Linux send H.264, and Playwright's Firefox lacks
        # the decoder an installed one fetches.
        env["UNTETHERED_VIDEO_ENCODER"] = "software"
    stack.enter_context(child(
        ["pulseaudio", "-n", "--daemonize=no", "--exit-idle-time=-1", "--use-pid-file=no",
         f"--load=module-native-protocol-unix socket={pulse} auth-anonymous=1",
         *(f"--load=module-null-sink sink_name={k}0 channels=1 rate=48000" for k in ("Mic", "Out"))], env))
    wait_for("private audio devices", lambda: pulse.is_socket() and "Out0" in subprocess.run(
        ["pactl", "list", "short", "sinks"], env=env, capture_output=True, text=True).stdout)
    kde = None
    if screens:
        from qa_kwin import KWin
        kde = KWin(stack, folder, root, backend, env=env, screencast=True)
    if player:
        from qa_colour_game import Player
        return Player(stack, root, env, 0, kde, room=room)
    return Desktop(stack, root, env, 0, kde, room=room)


@contextlib.contextmanager
def reported(people, web, tracks, alice=None):
    """On a failure, say what each client showed."""
    try:
        yield
    except BaseException:
        for n, client in web.items():
            client.shot(n + "-failed")
            if folder := os.getenv("QA_EVIDENCE"):
                Path(folder, f"web-calls-{n}.log").write_text("\n".join(client.said))
            print(n, "controls:", {k: c["state"] for k, c in client.controls().items()},
                  "errors:", client.errors[-8:], "levels:", client.page.evaluate("pitches", list(TONES)), flush=True)
            for _ in range(2):
                print(n, "traffic:", client.page.evaluate("traffic()"), flush=True)
                time.sleep(1)
        if alice:
            if folder := os.getenv("QA_EVIDENCE"):
                alice.image().save(Path(folder) / "web-calls-alice-failed.png")
            print("alice controls:", {k: c["state"] for k, c in alice.layout.controls().items()},
                  "hears:", [[int(a) for a in amps] for amps in list(alice.windows)[-4:]], flush=True)
        print("In the call:", people.members(), "tracks:", sorted(tracks()), flush=True)
        raise


def voice_room(tmp, hs, name, root, backend, seed, http, secret):
    """Alice's Linux client and two browsers, Bruno's and Clara's, in an
    encrypted voice channel: everyone must hear the other two."""
    room = people(tmp, hs, name, seed, http, "voice", 3)
    users, members, tracks = room.users, room.members, lambda: encrypted_tracks(secret)
    with contextlib.ExitStack() as stack:
        alice = linux_client(stack, tmp, room.dirs[0], root, backend, room.room)
        browsers, url = stack.enter_context(chromium(tmp, TONES[1:]))
        bruno, clara = (Client(b, url) for b in browsers)
        with reported(room, {"bruno": bruno, "clara": clara}, tracks, alice):
            for client, fixture in zip((bruno, clara), room.fixtures[1:]):
                client.sign_in(fixture, room.room)
            alice.click("join")
            wait_for("Alice in the call", lambda: members() == users[:1], 20)
            bruno.press("join")
            wait_for("Bruno in the call", lambda: members() == sorted(users[:2]), 20)
            wait_for("Linux hears Chromium", lambda: alice.hears({TONES[1]}), 25)
            wait_for("Chromium hears Linux", lambda: bruno.hears_only(TONES[0]), 25)
            print(f"PASS: Linux and {WEB} hear each other in an encrypted voice channel", flush=True)
            clara.press("join")
            wait_for("Clara in the call", lambda: members() == sorted(users), 20)
            wait_for("everyone hears the other two", lambda: alice.hears({TONES[1], TONES[2]})
                     and bruno.hears_only(TONES[0], TONES[2]) and clara.hears_only(TONES[0], TONES[1]), 25)
            assert set(tracks()) == {(u, "MICROPHONE") for u in users}, tracks()
            bruno.shot("bruno-joined")
            print("PASS: with Chromium as a third, all three hear the other two; the SFU has three encrypted "
                  "microphones", flush=True)
            bruno.click("mute")
            wait_for("Bruno muted", lambda: alice.hears({TONES[2]}) and clara.hears_only(TONES[0]), 10)
            bruno.click("mute")
            wait_for("Bruno unmuted", lambda: alice.hears({TONES[1], TONES[2]})
                     and clara.hears_only(TONES[0], TONES[1]), 10)
            clara.click("deafen")
            wait_for("Clara deafened", lambda: clara.hears_only() and alice.hears({TONES[1]}), 10)
            clara.click("deafen")
            wait_for("Clara undeafened", lambda: clara.hears_only(TONES[0], TONES[1]), 10)
            print(f"PASS: mute in {WEB} and deafen in Chromium", flush=True)
            video(alice, bruno, clara, users, tracks)
            clara.click("disconnect")
            wait_for("Clara gone", lambda: members() == sorted(users[:2]) and clara.live("audio") == 0
                     and alice.hears({TONES[1]}), 15)
            clara.click("ptt-header", "off")
            clara.press("join")
            wait_for("Clara back, with push to talk", lambda: members() == sorted(users)
                     and clara.hears_only(TONES[0], TONES[1]), 25)
            time.sleep(1.5)  # Joining plays a sound, then it's quiet.
            wait_for("Clara silent without her key", lambda: alice.hears({TONES[1]}) and bruno.hears_only(TONES[0]), 8)
            clara.page.keyboard.down("ControlRight")
            wait_for("Clara heard while she holds her key", lambda: alice.hears({TONES[1], TONES[2]}), 8)
            clara.page.keyboard.up("ControlRight")
            wait_for("Clara silent again", lambda: alice.hears({TONES[1]}) and bruno.hears_only(TONES[0]), 8)
            print("PASS: push to talk in Chromium", flush=True)
            for client in (clara, bruno):
                client.click("disconnect")
            wait_for("both gone", lambda: members() == users[:1] and not bruno.live("audio")
                     and not clara.live("audio"), 15)
            print("PASS: leaving ends the membership and lets go of the microphone", flush=True)


def shown(client, name):
    """What `client` shows in that part of its window."""
    if isinstance(client, Client):
        c = client.get(name)
        return c and client.shot("tile").crop((c["x"], c["y"], c["x"] + c["w"], c["y"] + c["h"]))
    c = client.layout.get(name)
    return c and client.image().crop(client.layout.box(c))


def shows_green(client, name):
    """The same, if it's the green of Chromium's pretend camera or screen."""
    picture = shown(client, name)
    return picture and green(picture) > .5 and picture


def green(picture):
    """How much of it is the green of Chromium's pretend camera and screen."""
    small = picture.resize((120, 68))
    return sum(n for n, (r, g, b) in small.getcolors(1 << 14) if g > 90 and g > 2 * max(r, b)) / (120 * 68)


def shows_camera(client, name, firefox=False):
    """Chromium's pretend camera there, or Firefox's: one colour, changing."""
    if not firefox:
        return shows_green(client, name)
    seen = []
    for _ in range(2):
        if not (picture := shown(client, name)):
            return None
        w, h = picture.size
        seen.append(picture.crop((w // 3, h // 3, w * 2 // 3, h * 2 // 3)).resize((8, 8)).getdata())
        time.sleep(1)
    flat = all(max(max(p[i] for p in d) - min(p[i] for p in d) for i in range(3)) < 24 for d in seen)
    return flat and max(abs(a - b) for a, b in zip(seen[0][0], seen[1][0])) > 4


def video(alice, bruno, clara, users, tracks):
    """Clara's camera, then Bruno's screen, on the other two's tiles."""
    clara.click("camera")
    wait_for("Clara's camera at the SFU", lambda: (users[2], "CAMERA") in tracks(), 20)
    alice.open_stage()
    bruno.click("call-room")
    clara.click("call-room")
    for who, client in (("Alice's Linux client", alice), ("Bruno's browser", bruno), ("Clara's own tile", clara)):
        first = wait_for(f"Clara's camera on {who}", lambda: shows_green(client, f"stage-tile:{users[2]}"), 25)
        wait_for(f"it moving on {who}",
                 lambda: (now := shows_green(client, f"stage-tile:{users[2]}")) and now.tobytes() != first.tobytes(), 8)
    bruno.shot("camera-in-chromium")
    print(f"PASS: Chromium's camera moves on Linux, in another browser ({WEB}) and on its own tile", flush=True)
    clara.click("bar-camera", "live")
    wait_for("Clara's camera gone", lambda: (users[2], "CAMERA") not in tracks() and clara.live("video") == 0, 10)

    if FIREFOX:
        bruno.click("bar-camera", "off")
        for who, client in (("Alice's Linux client", alice), ("Clara's browser", clara)):
            wait_for(f"Firefox's camera on {who}",
                     lambda: shows_camera(client, f"stage-tile:{users[1]}", True), 25)
        bruno.click("bar-camera", "live")
        print("PASS: Firefox's camera on Linux and on Chromium", flush=True)
    # Nobody can answer Firefox's picker here, so Clara shares and it watches.
    sharer, watcher, user = (clara, bruno, users[2]) if FIREFOX else (bruno, clara, users[1])
    sharer.click("bar-screen")
    sharer.click("go-live-confirm")
    wait_for("the screen at the SFU", lambda: (user, "SCREEN_SHARE") in tracks(), 20)
    sharer.shot("sharing-in-chromium")
    alice.press(*alice.layout.wait(f"watch-stream:{user}", timeout=20))
    watcher.click(f"watch-stream:{user}")
    for who, client in (("Alice's Linux client", alice), ("the other browser", watcher)):
        wait_for(f"the screen on {who}", lambda: shows_green(client, f"stage-screen:{user}"), 25)
    watcher.shot("screen-in-browser")
    print(f"PASS: Chromium's screen share shows on Linux and in the other browser ({WEB})", flush=True)
    sharer.click("bar-screen", "live")
    wait_for("the share gone", lambda: (user, "SCREEN_SHARE") not in tracks() and sharer.live("video") == 0, 10)


def dm(tmp, hs, name, root, backend, seed, http, secret):
    """Alice's Linux client and Bruno's browser ring each other in a DM."""
    from qa_room_camera import camera_source, grant_camera
    from qa_room_layout import pattern_box
    from qa_window_share import FIRST, choose_window, pattern_window

    room = people(tmp, hs, name, seed, http, "dm", 2)
    users, members, tracks = room.users, room.members, lambda: encrypted_tracks(secret)
    camera = (31, 215, 123), (220, 40, 178)
    with contextlib.ExitStack() as stack:
        alice = linux_client(stack, tmp, room.dirs[0], root, backend, room.room, screens=True)
        camera_source(stack, alice.kde, [camera, camera])
        browsers, url = stack.enter_context(chromium(tmp, TONES[1:2]))
        bruno = Client(browsers[0], url)
        with reported(room, {"bruno": bruno}, tracks, alice):
            bruno.sign_in(room.fixtures[1], room.room)
            idle = lambda: (not members() and not bruno.get("call-status") and not bruno.get("incoming-card")
                            and not alice.layout.get("call-status") and not bruno.live("audio")
                            and not bruno.live("video"))

            def both_hear():
                wait_for("Linux hears Chromium", lambda: alice.hears({TONES[1]}), 25)
                wait_for("Chromium hears Linux", lambda: bruno.hears_only(TONES[0]), 25)

            alice.click("voice")
            bruno.wait("incoming-card", "voice")
            wait_for("Chromium's ringtone", bruno.loud, 8)
            assert not bruno.live("audio"), "the microphone opened before the answer"
            time.sleep(1)  # The card has faded in.
            bruno.shot("ringing-in-chromium")
            bruno.click("incoming-decline")
            wait_for("the call declined", idle, 15)
            wait_for("the ringtone stopped", lambda: not bruno.loud(), 8)
            print(f"PASS: Linux rings {WEB}, which declines", flush=True)

            alice.click("video")
            grant_camera(alice.kde, lambda: (users[0], "CAMERA") in tracks() or bruno.get("incoming-card"))
            bruno.click("incoming-video")
            grant_camera(alice.kde, lambda: {(u, k) for u in users for k in ("CAMERA", "MICROPHONE")} <= set(tracks()))
            both_hear()
            alice.open_stage()
            if not bruno.get("stage-theater"):
                bruno.click("call-room")
            wait_for("Linux's camera in Chromium", lambda: (p := shown(bruno, f"stage-tile:{users[0]}"))
                     and pattern_box(p, camera), 25)
            wait_for("Chromium's camera on Linux", lambda: shows_camera(alice, f"stage-tile:{users[1]}", bool(FIREFOX)),
                     25)
            bruno.shot("dm-video-in-chromium")
            print(f"PASS: Linux calls with video, {WEB} answers with video, and each sees and hears the other",
                  flush=True)
            pattern_window(stack, alice)
            choose_window(alice)
            wait_for("Linux's window at the SFU", lambda: (users[0], "SCREEN_SHARE") in tracks(), 20)
            screen, watch = f"stage-screen:{users[0]}", f"watch-stream:{users[0]}"
            wait_for("the share's tile in Chromium", lambda: bruno.get(screen) or bruno.get(watch), 15)
            if bruno.get(watch):
                bruno.click(watch)
            wait_for("Linux's window in Chromium", lambda: (p := shown(bruno, screen)) and pattern_box(p, FIRST), 25)
            bruno.shot("linux-window-in-chromium")
            print(f"PASS: {WEB} watches a window shared from Linux", flush=True)
            bruno.click("disconnect")
            wait_for("the call over for both", idle, 20)

            bruno.click("dial-voice")
            wait_for("Linux's card", lambda: alice.layout.find("incoming-accept"), 20)
            wait_for("Chromium says Calling", lambda: bruno.get("call-strip", "calling"), 8)
            alice.press(*alice.layout.find("incoming-accept"))
            both_hear()
            assert set(tracks()) == {(u, "MICROPHONE") for u in users}, tracks()
            alice.press(*alice.layout.wait("disconnect"))
            wait_for("the call over for both", idle, 20)
            print(f"PASS: {WEB} rings Linux, which answers and hangs up", flush=True)


def group(tmp, hs, name, root, backend, seed, http, secret):
    """Bruno's browser rings a group DM: Clara's browser declines and joins
    later, Alice's Linux client answers."""
    room = people(tmp, hs, name, seed, http, "dm", 3)
    users, members, tracks = room.users, room.members, lambda: encrypted_tracks(secret)
    with contextlib.ExitStack() as stack:
        alice = linux_client(stack, tmp, room.dirs[0], root, backend, room.room)
        browsers, url = stack.enter_context(chromium(tmp, TONES[1:]))
        bruno, clara = (Client(b, url) for b in browsers)
        with reported(room, {"bruno": bruno, "clara": clara}, tracks, alice):
            for client, fixture in zip((bruno, clara), room.fixtures[1:]):
                client.sign_in(fixture, room.room)
            bruno.click("dial-voice")
            clara.wait("incoming-card", "voice")
            wait_for("Linux's card", lambda: alice.layout.find("incoming-accept"), 20)
            clara.click("incoming-decline")
            wait_for("Clara's card gone", lambda: not clara.get("incoming-card") and not clara.live("audio"), 8)
            alice.press(*alice.layout.find("incoming-accept"))
            wait_for("Linux hears Chromium", lambda: alice.hears({TONES[1]}), 25)
            wait_for("Chromium hears Linux", lambda: bruno.hears_only(TONES[0]), 25)
            clara.click("join-call")
            wait_for("everyone hears the other two", lambda: alice.hears({TONES[1], TONES[2]})
                     and bruno.hears_only(TONES[0], TONES[2]) and clara.hears_only(TONES[0], TONES[1]), 25)
            assert set(tracks()) == {(u, "MICROPHONE") for u in users}, tracks()
            for client in (bruno, clara):
                client.click("disconnect")
            wait_for("Alice left alone", lambda: members() == users[:1], 15)
            print(f"PASS: {WEB} rings a group DM: Linux answers, Chromium declines and joins later", flush=True)


def stage(tmp, hs, name, root, backend, seed, http, secret):
    """What a call's view does beside its pictures, between Alice's Linux
    client and Bruno's browser: a share's sound, drawing on it, full screen
    and the colour game."""
    from qa_colour_game import Player, cell, moved

    class Board(Player):
        """Bruno's side of the game, by the same rules as a native client's."""
        def __init__(self, client):
            self.client = client
            self.layout = SimpleNamespace(
                get=client.get, wait=lambda name, state=None: client.wait(name, state) and name,
                box=lambda c: (c["x"], c["y"], c["x"] + c["w"], c["y"] + c["h"]),
                text=lambda name: (client.get(name) or {}).get("text") or "",
                state=lambda name: (client.get(name) or {}).get("state"))

        def press(self, *at):
            self.client.click(*at) if isinstance(at[0], str) else self.client.page.mouse.click(*at)

        def press_on(self, name, state=None):
            self.client.click(name, state)

        def shot(self):
            return self.client.shot("board")

        def say(self, words, enter=False):
            self.client.click("game-clue")
            self.client.page.keyboard.type(words, delay=20)
            self.client.page.keyboard.press("Enter")

    room = people(tmp, hs, name, seed, http, "voice", 2)
    users, members, tracks = room.users, room.members, lambda: encrypted_tracks(secret)
    share = f"stage-screen:{users[1]}"
    with contextlib.ExitStack() as stack:
        alice = linux_client(stack, tmp, room.dirs[0], root, backend, room.room, player=True)
        browsers, url = stack.enter_context(chromium(tmp, TONES[1:2]))
        bruno = Client(browsers[0], url)
        with reported(room, {"bruno": bruno}, tracks, alice):
            bruno.sign_in(room.fixtures[1], room.room)
            alice.click("join")
            bruno.press("join")
            wait_for("both in the call", lambda: members() == sorted(users), 20)
            alice.open_stage()
            bruno.click("call-room")
            bruno.click("bar-screen")
            bruno.click("go-live-audio-system")
            bruno.click("go-live-confirm")
            wait_for("Bruno's screen and its sound at the SFU", lambda: {
                (users[1], "SCREEN_SHARE"), (users[1], "SCREEN_SHARE_AUDIO")} <= set(tracks()), 20)
            alice.press(*alice.layout.wait(f"watch-stream:{users[1]}", timeout=20))
            wait_for("Bruno's screen on Linux", lambda: shows_green(alice, share), 25)
            # Chromium's pretend screen hums the microphone's tone: with that
            # muted, what Linux hears is the screen's.
            bruno.click("mute")
            wait_for("the microphone muted", lambda: tracks()[users[1], "MICROPHONE"].get("muted"), 8)
            alice.windows.clear()
            wait_for("the screen's sound on Linux", lambda: alice.hears({TONES[1]}), 15)
            print("PASS: Chromium shares its screen with sound", flush=True)

            def at(client, x, y):
                left, top, right, bottom = (client.layout.box(client.layout.get(share)) if client is alice
                                            else Board(bruno).layout.box(bruno.get(share)))
                return int(left + (right - left) * x), int(top + (bottom - top) * y)

            def marked(client, x, y):
                """Whether something not green was drawn there."""
                px, py = at(client, x, y)
                picture = client.image() if client is alice else client.shot("marked")
                near = picture.crop((px - 8, py - 8, px + 8, py + 8)).getdata()
                return sum(r > 90 or b > 90 for r, g, b in near) > 20

            tools = f"annotations:{users[1]}"
            alice.press(*alice.layout.wait(tools))
            alice.press(*alice.layout.wait("annotation-draw"))
            wait_for("the pen in hand", lambda: not alice.layout.get("annotation-panel"), 6)
            a, b = at(alice, .15, .75), at(alice, .35, .75)
            assert not marked(bruno, .25, .75)
            alice.cmd("xdotool", "mousemove", *map(str, a), "mousedown", "1", "sleep", "0.12",
                      "mousemove", *map(str, b), "sleep", "0.12", "mouseup", "1")
            wait_for("Chromium shows what Linux drew", lambda: marked(bruno, .25, .75), 8)
            bruno.click(tools)
            bruno.wait("annotation-draw")
            bruno.shot("palette-in-chromium")
            bruno.click("annotation-draw")
            wait_for("the pen in hand", lambda: not bruno.get("annotation-panel"), 6)
            mouse = bruno.page.mouse
            mouse.move(*at(bruno, .15, .3))
            mouse.down()
            mouse.move(*at(bruno, .35, .3), steps=6)
            mouse.up()
            wait_for("Linux shows what Chromium drew", lambda: marked(alice, .25, .3), 8)
            bruno.shot("drawings-in-chromium")
            print("PASS: each sees what the other draws on the share", flush=True)

            bruno.click("bar-fullscreen", "off")
            bruno.wait("bar-fullscreen", "on")
            full = bruno.page.evaluate("!!document.fullscreenElement")
            bruno.click("bar-fullscreen", "on")
            bruno.wait("bar-fullscreen", "off")
            wait_for("the page windowed again", lambda: not bruno.page.evaluate("!!document.fullscreenElement"), 6)
            assert full, "the page never went full screen"
            print("PASS: full screen in Chromium", flush=True)
            bruno.click("bar-screen", "live")
            wait_for("the share and its sound gone", lambda: {k for _, k in tracks()} == {"MICROPHONE"}
                     and alice.hears(set()), 10)

            board = Board(bruno)
            alice.press_on("bar-game")
            board.press_on("game-look")
            board.press_on("game-join-in")
            wait_for("both players on both boards", lambda: all(
                p.layout.get(f"game-player:{u}") for p in (alice, board) for u in users), 12)
            for teller, guesser in ((alice, board), (board, alice)):
                if teller is alice:
                    alice.press_on("game-start-1")
                else:
                    alice.press_on("game-next")
                teller.layout.wait("game-card-3")
                teller.press_on("game-card-0")
                teller.layout.wait("game-clue")
                target = cell(teller.layout.get("game-card-0")["tip"])
                for clue, guess in (("ocean", target), ("deep water", moved(target, 0, 2))):
                    teller.say(clue, enter=True)
                    wait_for("the clue", lambda: f"“{clue}”" in guesser.prompt(), 12)
                    guesser.guess(guess)
                    wait_for("the guess on both boards", lambda: all(p.marked(guess) for p in (alice, board)), 12)
                wait_for("the same colour shown to both", lambda: all(
                    "It was" in p.prompt() and cell(p.prompt().split()[2].strip(".")) == target
                    for p in (alice, board)), 12)
                bruno.shot("game-in-chromium")
            print("PASS: the colour game, each giving the other clues", flush=True)


def reconnect(tmp, hs, name, root, backend, seed, http, secret, jwt):
    """Bruno's browser loses its network in a call with Alice's Linux client,
    first only the call server for 7 s, then everything for 25 s."""
    import shlex

    from qa_rtc_link import client_link, outage, sfu_block

    room = people(tmp, hs, name, seed, http, "voice", 2)
    users, members, tracks = room.users, room.members, lambda: encrypted_tracks(secret)
    with contextlib.ExitStack() as stack:
        alice = linux_client(stack, tmp, room.dirs[0], root, backend, room.room)
        links = []

        def apart(chromium, port):
            """Chromium in a network of its own, which reaches only the test's servers."""
            links.append(client_link(stack, [urlsplit(hs).port, urlsplit("https://" + name).port,
                                             urlsplit(jwt).port, port, 18820], "room"))
            script = tmp / "chromium-apart"
            script.write_text("#!/bin/sh\nexec " + shlex.join([*links[0].prefix, chromium]) + ' "$@"\n')
            script.chmod(0o700)
            return str(script)

        browsers, url = stack.enter_context(chromium(tmp, TONES[1:2], wrap=apart))
        bruno = Client(browsers[0], url)
        with reported(room, {"bruno": bruno}, tracks, alice):
            bruno.sign_in(room.fixtures[1], room.room)
            alice.click("join")
            bruno.press("join")

            def both_hear(timeout):
                wait_for("both hear each other", lambda: members() == sorted(users)
                         and alice.hears({TONES[1]}) and bruno.hears_only(TONES[0]), timeout)

            both_hear(30)
            for what, cut, seconds in (("the call server", sfu_block, 7), ("everything", outage, 25)):
                bruno.said.append(f"{time.monotonic():.2f} test: without {what}")
                with cut(links[0]):
                    wait_for("Linux no longer hears Chromium", lambda: alice.hears(set()), 10)
                    time.sleep(seconds)
                start = time.monotonic()
                bruno.said.append(f"{start:.2f} test: {what} is back")
                both_hear(60)
                print(f"PASS: after {seconds} s without {what}, both hear each other again within "
                      f"{time.monotonic() - start:.0f} s", flush=True)
            bruno.click("disconnect")
            wait_for("Bruno gone", lambda: members() == users[:1] and not bruno.live("audio"), 15)


def element(tmp, hs, name, root, seed, http, secret, jwt, service, element_service=None, native=None):
    """Alice's browser and Bruno's Element Web ring each other in a DM; with
    `element_service`, Element sends through a LiveKit service of its own.
    `native(stack, room)` makes another client for Alice, without a camera
    (qa_windows_calls.py)."""
    import base64
    import hashlib
    import re

    from cryptography import x509
    from cryptography.hazmat.primitives import serialization
    from qa_desktop_dm import element_microphone
    from qa_kwin_element import element_server, login_element
    from qa_rtc_audio import call_services

    room = people(tmp, hs, name, seed, http, "dm", 2)
    users, members = room.users, room.members
    leaf = x509.load_pem_x509_certificate((tmp / "tls.crt").read_bytes())
    pin = base64.b64encode(hashlib.sha256(leaf.public_key().public_bytes(
        serialization.Encoding.DER, serialization.PublicFormat.SubjectPublicKeyInfo)).digest()).decode()
    with contextlib.ExitStack() as stack:
        port, element_secret = 18820, secret
        if element_service:
            port = 18830
            element_secret = stack.enter_context(call_services(tmp, name, element_service, service, port=port))
        web = stack.enter_context(element_server(hs, server_name=name, rtc_service=element_service or jwt))
        browsers, url = stack.enter_context(chromium(
            tmp, TONES[:2], ["--ignore-certificate-errors-spki-list=" + pin]))
        alice = native(stack, room) if native else Client(browsers[0], url)
        client = "Windows, under Wine," if native else WEB

        def tracks():
            return encrypted_tracks(secret) | (encrypted_tracks(element_secret, port) if element_service else {})

        context = browsers[1].new_context(permissions=["microphone", "camera"])
        if element_service:
            transports = [{"type": "livekit", "livekit_service_url": element_service}]
            context.route("**/.well-known/matrix/client*", lambda route: route.fulfill(json={
                "m.homeserver": {"base_url": hs}, "org.matrix.msc4143.rtc_foci": transports}))
            context.route("**/rtc/transports*", lambda route: route.fulfill(json={"rtc_transports": transports}))
        context.add_init_script(path=root / "scripts/qa_rtc_pcm.js")
        page = login_element(context, web, room.fixtures[1], room.id)

        def widget():
            page.title()  # Playwright learns of new frames only while it's asked something.
            return next((f for f in page.frames if urlsplit(f.url).path.startswith("/widgets/element-call/")), None)

        def both_hear():
            wait_for("both in the call", lambda: members() == sorted(users), 25)
            w = wait_for("Element Call", widget, 10)
            element_microphone(page, users[1], element_secret, port=port)
            wait_for("Element hears Alice", lambda: w.evaluate(
                "(window.qaAudioMix?.() ?? []).some(m => m.run410 >= 10)"), 30)
            wait_for("Alice hears Element", lambda: alice.hears_only(TONES[1]), 25)
            return w

        idle = lambda: not members() and not alice.get("call-status") and not alice.live("audio")
        with reported(room, {} if native else {"alice": alice}, tracks, native and alice):
            if not native:
                alice.sign_in(room.fixtures[0], room.room)
            alice.click("dial-voice")
            toast = page.locator(".mx_IncomingCallToast_content")
            toast.get_by_text("Incoming voice call", exact=True).wait_for(timeout=25000)
            toast.get_by_role("button", name="Join", exact=True).click()
            w = both_hear()
            print(f"PASS: {client} rings Element, which answers; each hears the other", flush=True)
            if not native:
                alice.click("camera")
            wait_for("Chromium's camera in Element", lambda: native or w.evaluate("""() => [...document.querySelectorAll("video")]
                .some(v => {
                    if (!v.videoWidth) return false;
                    const c = new OffscreenCanvas(1, 1).getContext("2d");
                    c.drawImage(v, v.videoWidth / 4, v.videoHeight / 2, 8, 8, 0, 0, 1, 1);
                    const [r, g, b] = c.getImageData(0, 0, 1, 1).data;
                    return g > 90 && g > 2 * Math.max(r, b);
                })"""), 25)
            w.get_by_test_id("incall_videomute").click()
            alice.click("call-room")
            wait_for("Element's camera at Alice's", lambda: shows_green(alice, f"stage-tile:{users[1]}"), 25)
            alice.shot("element-camera-in-chromium")
            print(f"PASS: {client} shows Element's camera" if native else "PASS: each sees the other's camera", flush=True)
            if element_service:
                assert {u for u, _ in encrypted_tracks(secret)} == {users[0]}
                assert {u for u, _ in encrypted_tracks(element_secret, port)} == {users[1]}
                print("PASS: each sends through its own LiveKit server", flush=True)
            alice.click("disconnect")
            # Alone in a DM's call, Element may hang up before it's asked to.
            with contextlib.suppress(PlaywrightError):
                w.get_by_role("button", name="End call", exact=True).click(timeout=8000)
            wait_for("the call over for both", idle, 20)

            page.get_by_role("button", name="Voice call", exact=True).click(timeout=15000)

            def ringing():
                w = widget()
                join = w and w.get_by_role("button", name=re.compile(r"^(Start call|Join call|Join)$", re.I))
                if join and join.count() and join.first.is_visible():
                    join.first.click(timeout=2000)
                return alice.get("incoming-card")

            wait_for("Element ringing Alice", ringing, 30)
            alice.click("incoming-accept")
            both_hear()
            print(f"PASS: Element rings {client}{'' if native else ','} which answers; each hears the other", flush=True)
            widget().get_by_role("button", name="End call", exact=True).click(timeout=8000)
            wait_for("Element gone", lambda: users[1] not in members(), 15)
            if alice.get("disconnect"):
                alice.click("disconnect")
            wait_for("the call over for both", idle, 20)


def devices(tmp):
    with contextlib.ExitStack() as stack:
        synapse, hs = homeserver(tmp)
        stack.callback(synapse.wait, timeout=20)
        stack.callback(synapse.terminate)
        fixture, _ = interop().seed(tmp, hs)
        (browser,), url = stack.enter_context(chromium(tmp))
        c = Client(browser, url, plain=False)
        c.sign_in(fixture)
        c.click("mute-menu")
        c.wait("input-device-1")
        c.click("input-settings")
        c.wait("mic-test", "off")
        assert c.live("audio") == c.live("video") == 0, "a device was open before it was asked for"
        c.click("mic-test", "off")
        c.wait("mic-test", "on")
        level = wait_for("the tone in the mic test", c.hears, 20)
        assert c.live("audio") == 1
        c.shot("mic-test")
        c.click("mic-test", "on")
        c.wait("mic-test", "off")
        wait_for("silence", lambda: not c.hears(), 10)
        wait_for("the microphone to be let go", lambda: c.live("audio") == 0, 10)
        print(f"PASS: the mic test played the 440 Hz microphone back at {level:.0f} dB and let go of it")
        c.click("camera-test", "off")
        picture = c.wait("camera-preview", "live")
        box = [picture["x"], picture["y"], picture["x"] + picture["w"], picture["y"] + picture["h"]]
        # Chromium's pretend camera: a wedge turning on green.
        look = lambda: c.shot("camera").crop(box)
        green = lambda p: sum(n for n, (r, g, b) in p.getcolors(1 << 20) if g > 2 * max(r, b, 20))
        first = wait_for("the camera's picture", lambda: (p := look()) and green(p) > p.width * p.height * .8 and p, 10)
        wait_for("the picture to move", lambda: look().tobytes() != first.tobytes(), 5)
        c.click("camera-test", "on")
        c.wait("camera-preview", "off")
        wait_for("the camera to be let go", lambda: c.live("video") == 0, 10)
        print("PASS: the camera preview showed the camera and let go of it")
        assert not c.errors, c.errors


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--devices", action="store_true", required=True)
    parser.parse_args()
    assert (DIST / "index.html").is_file(), "build the web client first (scripts/rust-web.sh)"
    started = time.monotonic()
    with tempfile.TemporaryDirectory(prefix="web-calls-") as directory:
        devices(Path(directory))
    print(f"Done in {time.monotonic() - started:.0f} s")


if __name__ == "__main__":
    main()
