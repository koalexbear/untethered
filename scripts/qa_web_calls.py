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

from PIL import Image
from playwright.sync_api import sync_playwright

from qa_matrix_sdk_web import Quiet, VIEWPORT, wait_for
from qa_media_previews import homeserver, interop
from qa_web_login import login_client

DIST = Path(__file__).resolve().parents[1] / "rust-client/web/dist"
# Before the client starts: ask for its control map, and watch what it opens
# and what reaches the speakers.
WATCH = """
window.untetheredQaLayout = "{}";
window.opened = [];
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
        window.heard = to.context.tap;
    }
    return connect.call(this, to, ...rest);
};
// The loudest pitch reaching the speakers and its level in dB.
window.hear = () => {
    // A closed graph keeps its last sound.
    if (window.heard?.context.state !== "running") return [0, -200];
    const bins = new Float32Array(heard.frequencyBinCount);
    heard.getFloatFrequencyData(bins);
    let best = 0;
    bins.forEach((v, i) => { if (v > bins[best]) best = i; });
    return [best * heard.context.sampleRate / heard.fftSize, Math.max(bins[best], -200)];
};
"""


class Client:
    """A Chromium page running the web client, driven by its control map."""
    def __init__(self, browser, url, **context):
        self.context = browser.new_context(viewport=VIEWPORT, **context)
        self.page = self.context.new_page()
        self.errors = []
        self.page.on("pageerror", lambda e: self.errors.append(str(e)))
        self.page.on("console", lambda m: m.type == "error" and self.errors.append(m.text))
        self.page.add_init_script(WATCH)
        self.url = url

    def sign_in(self, fixture):
        login_client(self.page, self.url, fixture)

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

    def shot(self, name):
        picture = Image.open(io.BytesIO(self.page.screenshot())).convert("RGB")
        if folder := os.getenv("QA_EVIDENCE"):
            picture.save(Path(folder) / f"web-calls-{name}.png")
        return picture

    def live(self, kind):
        return self.page.evaluate(
            "k => opened.filter(t => t.kind === k && t.readyState === 'live').length", kind)

    def hears(self, pitch=440):
        """Whether that tone is the loudest thing going to the speakers."""
        hz, level = self.page.evaluate("hear()")
        return level if abs(hz - pitch) < 12 and level > -70 else None


@contextlib.contextmanager
def chromium(tmp):
    tone = tmp / "mic.wav"
    subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000",
                    "-af", "volume=4", "-t", "10", str(tone)], check=True)
    with contextlib.ExitStack() as stack:
        server = stack.enter_context(
            ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=DIST)))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        stack.callback(server.shutdown)
        pw = stack.enter_context(sync_playwright())
        browser = pw.chromium.launch(
            executable_path=os.getenv("CHROMIUM") or shutil.which("chromium"),
            args=["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream",
                  f"--use-file-for-fake-audio-capture={tone}", "--mute-audio",
                  "--autoplay-policy=no-user-gesture-required"])
        stack.callback(browser.close)
        yield browser, f"http://127.0.0.1:{server.server_port}/"


def devices(tmp):
    with contextlib.ExitStack() as stack:
        synapse, hs = homeserver(tmp)
        stack.callback(synapse.wait, timeout=20)
        stack.callback(synapse.terminate)
        fixture, _ = interop().seed(tmp, hs)
        browser, url = stack.enter_context(chromium(tmp))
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
