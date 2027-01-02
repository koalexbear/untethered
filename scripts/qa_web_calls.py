"""Checks of the browser client's calls in Chromium, with its simulated
microphone (a 440 Hz tone), camera and screen.

    qa_web_calls.py --devices

--devices makes no call: signed in to a disposable local Synapse, on the
Voice & Video page it runs the mic test (the meter must follow the tone, and
the tone must come out of the speakers' end of the audio graph, and stop
when the test does) and the camera preview, and checks that both devices are
let go of afterwards.

Build with scripts/rust-web.sh first; needs what qa_matrix_sdk_web.py needs.
CHROMIUM picks another Chromium, QA_EVIDENCE a folder for screenshots.
Stops everything it starts.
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
from urllib.parse import quote

from PIL import Image
from playwright.sync_api import sync_playwright

from qa_matrix_sdk_web import Quiet, VIEWPORT, wait_for, words
from qa_media_previews import homeserver, interop
from qa_web_login import login_client

# Each client's microphone in a call (qa_voice_room.py's).
TONES = (410, 670, 1030)
DIST = Path(__file__).resolve().parents[1] / "rust-client/web/dist"
# Before the client starts: ask for its control map, and watch what it opens
# and what reaches the speakers.
WATCH = """
Error.stackTraceLimit = 40;
window.untetheredQaLayout = "{}";
window.opened = [];
const taps = new Set();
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
        to.context.tap ??= new AnalyserNode(to.context, {fftSize: 8192});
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


class Client:
    """A Chromium page running the web client, driven by its control map."""
    def __init__(self, browser, url, **context):
        self.context = browser.new_context(viewport=VIEWPORT, **context)
        self.page = self.context.new_page()
        self.errors = []
        self.page.on("pageerror", lambda e: self.errors.append(f"{e}\n{e.stack or ''}"[:9000]))
        self.page.on("console", lambda m: m.type == "error" and self.errors.append(m.text))
        self.page.add_init_script(WATCH)
        self.url = url

    def sign_in(self, fixture, room="media-proof"):
        login_client(self.page, self.url, fixture, room=room)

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

    def hears(self, pitch=440):
        """Whether that tone is the loudest thing going to the speakers."""
        hz, level = self.page.evaluate("hear()")
        return level if abs(hz - pitch) < 12 and level > -70 else None


@contextlib.contextmanager
def chromium(tmp, tones=(440,), flags=()):
    """A Chromium for each tone, which is its microphone, and the client's address."""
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
            browsers.append(pw.chromium.launch(
                executable_path=os.getenv("CHROMIUM") or shutil.which("chromium"),
                args=["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream",
                      f"--use-file-for-fake-audio-capture={tone}", "--mute-audio",
                      "--autoplay-policy=no-user-gesture-required", *flags]))
            stack.callback(browsers[-1].close)
        yield browsers, f"http://127.0.0.1:{server.server_port}/"


def voice_room(tmp, hs, name, root, backend, seed, http, secret):
    """Alice's Linux client and two browsers, Bruno's and Clara's, in an
    encrypted voice channel: everyone must hear the other two."""
    from qa_desktop_dm import sfu_participants
    from qa_native_paste import child, isolated_env, start_display
    from qa_voice_room import MEMBER, Desktop

    names = ("Alice", "Bruno", "Clara")
    dirs = [tmp / n.lower() for n in names]
    for d in dirs:
        d.mkdir()
    accounts = [seed(d, hs, room=False) for d in dirs]
    users = [f"@{f['username']}:{name}" for f, _ in accounts]
    for user, (_, auth), label in zip(users, accounts, names):
        http("PUT", f"{hs}/_matrix/client/v3/profile/{quote(user, safe='')}/displayname", headers=auth,
             json={"displayname": label})
    auth = accounts[0][1]
    room = http("POST", hs + "/_matrix/client/v3/createRoom", headers=auth, json={
        "name": "Atrium", "preset": "private_chat", "invite": users[1:],
        "creation_content": {"type": "org.matrix.msc3417.call"},
        "power_level_content_override": {"events": {MEMBER: 0, "org.matrix.msc4143.rtc.slot": 0}},
        "initial_state": [{"type": "m.room.encryption", "state_key": "",
                           "content": {"algorithm": "m.megolm.v1.aes-sha2"}}]}).json()["room_id"]
    api = f"{hs}/_matrix/client/v3/rooms/{quote(room, safe='')}"
    for _, hdr in accounts[1:]:
        http("POST", api + "/join", headers=hdr, json={})

    def members():
        return sorted(e["sender"] for e in http("GET", api + "/state", headers=auth).json()
                      if e["type"] == MEMBER and e["content"].get("application") == "m.call")

    def tracks():
        """Everyone's tracks at the SFU, which must all be encrypted."""
        found = {}
        for p in sfu_participants(secret, allow_empty=True):
            for t in p.get("tracks", []):
                assert t.get("encryption") == "GCM", t
                found[p["identity"].rsplit(":", 1)[0], t["source"]] = t
        return found

    with contextlib.ExitStack() as stack:
        env = isolated_env(dirs[0], backend, "x11")
        start_display(stack, dirs[0], env, "x11")
        pulse = tmp / "pulse"
        env.update(PULSE_SERVER=f"unix:{pulse}", PULSE_SOURCE="Mic0.monitor", PULSE_SINK="Out0")
        stack.enter_context(child(
            ["pulseaudio", "-n", "--daemonize=no", "--exit-idle-time=-1", "--use-pid-file=no",
             f"--load=module-native-protocol-unix socket={pulse} auth-anonymous=1",
             *(f"--load=module-null-sink sink_name={k}0 channels=1 rate=48000" for k in ("Mic", "Out"))], env))
        wait_for("private audio devices", lambda: pulse.is_socket() and "Out0" in subprocess.run(
            ["pactl", "list", "short", "sinks"], env=env, capture_output=True, text=True).stdout)
        alice = Desktop(stack, root, env, 0)
        browsers, url = stack.enter_context(chromium(tmp, TONES[1:]))
        web = [Client(b, url) for b in browsers]
        try:
            for client, (fixture, _) in zip(web, accounts[1:]):
                client.sign_in(fixture, "Atrium")
            bruno, clara = web
            alice.click("join")
            wait_for("Alice in the call", lambda: members() == users[:1], 20)
            bruno.press("join")
            wait_for("Bruno in the call", lambda: members() == sorted(users[:2]), 20)
            wait_for("Linux hears Chromium", lambda: alice.hears({TONES[1]}), 25)
            wait_for("Chromium hears Linux", lambda: bruno.hears_only(TONES[0]), 25)
            print("PASS: Linux and Chromium hear each other in an encrypted voice channel", flush=True)
            clara.press("join")
            wait_for("Clara in the call", lambda: members() == sorted(users), 20)
            wait_for("everyone hears the other two", lambda: alice.hears({TONES[1], TONES[2]})
                     and bruno.hears_only(TONES[0], TONES[2]) and clara.hears_only(TONES[0], TONES[1]), 25)
            assert set(tracks()) == {(u, "MICROPHONE") for u in users}, tracks()
            bruno.shot("bruno-joined")
            print("PASS: with a second Chromium, all three hear the other two; the SFU has three encrypted "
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
            print("PASS: mute and deafen in Chromium", flush=True)
            video(alice, bruno, clara, users, tracks)
            clara.click("disconnect")
            wait_for("Clara gone", lambda: members() == sorted(users[:2]) and clara.live("audio") == 0
                     and alice.hears({TONES[1]}), 15)
            bruno.click("disconnect")
            wait_for("Bruno gone", lambda: members() == users[:1] and bruno.live("audio") == 0, 15)
            print("PASS: leaving ends the membership and lets go of the microphone", flush=True)
        except BaseException:
            for n, client in zip(names[1:], web):
                client.shot(n.lower() + "-failed")
                print(n, "controls:", {k: c["state"] for k, c in client.controls().items()},
                      "errors:", client.errors[-8:], "levels:", client.page.evaluate("pitches", list(TONES)), flush=True)
            if folder := os.getenv("QA_EVIDENCE"):
                alice.image().save(Path(folder) / "web-calls-alice-failed.png")
            print("In the call:", members(), "tracks:", sorted(tracks()), flush=True)
            raise


def green(picture):
    """How much of it is the green of Chromium's pretend camera and screen."""
    small = picture.resize((120, 68))
    return sum(n for n, (r, g, b) in small.getcolors(1 << 14) if g > 90 and g > 2 * max(r, b)) / (120 * 68)


def video(alice, bruno, clara, users, tracks):
    """Clara's camera, then Bruno's screen, on the other two's tiles."""
    def tile(client, name):
        """What `client` shows in that tile."""
        if isinstance(client, Client):
            c = client.get(name)
            return c and client.shot("tile").crop((c["x"], c["y"], c["x"] + c["w"], c["y"] + c["h"]))
        c = client.layout.get(name)
        return c and client.image().crop(client.layout.box(c))

    def shows(client, name):
        picture = tile(client, name)
        return picture and green(picture) > .5 and picture

    clara.click("camera")
    wait_for("Clara's camera at the SFU", lambda: (users[2], "CAMERA") in tracks(), 20)
    alice.open_stage()
    bruno.click("call-room")
    clara.click("call-room")
    for who, client in (("Alice's Linux client", alice), ("Bruno's browser", bruno), ("Clara's own tile", clara)):
        first = wait_for(f"Clara's camera on {who}", lambda: shows(client, f"stage-tile:{users[2]}"), 25)
        wait_for(f"it moving on {who}",
                 lambda: (now := shows(client, f"stage-tile:{users[2]}")) and now.tobytes() != first.tobytes(), 8)
    bruno.shot("camera-in-chromium")
    print("PASS: Chromium's camera moves on Linux, on another Chromium and on its own tile", flush=True)
    clara.click("bar-camera", "live")
    wait_for("Clara's camera gone", lambda: (users[2], "CAMERA") not in tracks() and clara.live("video") == 0, 10)

    bruno.click("bar-screen")
    bruno.click("go-live-confirm")
    wait_for("Bruno's screen at the SFU", lambda: (users[1], "SCREEN_SHARE") in tracks(), 20)
    bruno.shot("sharing-in-chromium")
    for client in (alice, clara):
        name = f"watch-stream:{users[1]}"
        if client is alice:
            alice.press(*alice.layout.wait(name, timeout=20))
        else:
            clara.click(name)
    for who, client in (("Alice's Linux client", alice), ("Clara's browser", clara)):
        wait_for(f"Bruno's screen on {who}", lambda: shows(client, f"stage-screen:{users[1]}"), 25)
    clara.shot("screen-in-chromium")
    print("PASS: Chromium's screen share shows on Linux and on another Chromium", flush=True)
    bruno.click("bar-screen", "live")
    wait_for("Bruno's share gone", lambda: (users[1], "SCREEN_SHARE") not in tracks() and bruno.live("video") == 0, 10)


def devices(tmp):
    with contextlib.ExitStack() as stack:
        synapse, hs = homeserver(tmp)
        stack.callback(synapse.wait, timeout=20)
        stack.callback(synapse.terminate)
        fixture, _ = interop().seed(tmp, hs)
        (browser,), url = stack.enter_context(chromium(tmp))
        c = Client(browser, url)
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
