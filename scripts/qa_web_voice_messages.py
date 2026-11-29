"""Record with Chromium's simulated 440 Hz microphone, cancel, then send to
an encrypted Matrix room. An independent device decrypts and checks the
file, and Element Web plays it. Build with scripts/rust-web.sh --release;
use the dependencies of qa_voice_messages.py and set ELEMENT_WEB_DIR.
"""
import contextlib
import functools
from http.server import ThreadingHTTPServer
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import tempfile
import threading
from urllib.parse import quote

from playwright.sync_api import sync_playwright
from qa_matrix_sdk import Gomuks, http, register
from qa_matrix_sdk_web import Quiet, VIEWPORT
from qa_media_previews import homeserver, interop
from qa_voice_messages import check_content, check_file, element
from qa_web_login import login_client

DIST = Path(__file__).resolve().parents[1] / "rust-client/web/dist"
TRACKS = """
const gum = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
window.voiceTracks = [];
navigator.mediaDevices.getUserMedia = async constraints => {
    // The fixture mic is a steady sine wave, which Chromium's speech
    // processing would suppress as background noise.
    Object.assign(constraints.audio, {noiseSuppression:false, autoGainControl:false, echoCancellation:false});
    const stream = await gum(constraints);
    window.voiceTracks.push(...stream.getAudioTracks());
    return stream;
};
"""


def main():
    assert os.getenv("ELEMENT_WEB_DIR"), "set ELEMENT_WEB_DIR to an extracted Element Web release"
    assert (DIST / "index.html").is_file(), "build the web client first"
    with tempfile.TemporaryDirectory(prefix="web-voice-") as directory, contextlib.ExitStack() as stack:
        tmp = Path(directory)
        synapse, hs = homeserver(tmp)
        stack.callback(synapse.wait, timeout=20)
        stack.callback(synapse.terminate)
        fixture, hdr = interop().seed(tmp, hs)
        room = fixture["room"]
        enzo, pwd, auth = register(hs, "enzo" + secrets.token_hex(3))
        path = f"{hs}/_matrix/client/v3/rooms/{quote(room, safe='')}"
        http("POST", path + "/invite", headers=hdr, json={"user_id": enzo})
        http("POST", path + "/join", headers=auth, json={})
        peer = Gomuks(tmp / "peer", hs, enzo, pwd)
        stack.callback(peer.close)
        key = peer.recovery(pwd)
        peer.joined(room)
        tone = tmp / "mic.wav"
        subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000",
                        "-af", "volume=4", "-t", "8", str(tone)], check=True)
        server = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=DIST)))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        stack.callback(server.shutdown)
        recording_browser = stack.enter_context(contextlib.ExitStack())
        pw = recording_browser.enter_context(sync_playwright())
        browser = pw.chromium.launch(executable_path=os.getenv("CHROMIUM") or shutil.which("chromium"),
                                     args=["--enable-unsafe-swiftshader", "--use-fake-device-for-media-stream",
                                           "--use-fake-ui-for-media-stream", f"--use-file-for-fake-audio-capture={tone}"])
        recording_browser.callback(browser.close)
        page = browser.new_page(viewport=VIEWPORT)
        page.add_init_script(TRACKS)
        login_client(page, f"http://127.0.0.1:{server.server_port}/", fixture)

        def messages():
            chunk = http("GET", path + "/messages", headers=hdr, params={"dir": "b", "limit": 100}).json()["chunk"]
            return {e["event_id"] for e in chunk if e["type"] in ("m.room.encrypted", "m.room.message")}

        def record(n):
            page.mouse.click(VIEWPORT["width"] - 40, VIEWPORT["height"] - 52)
            page.wait_for_function("n => voiceTracks.length === n && voiceTracks.at(-1).readyState === 'live'", arg=n)

        before = messages()
        record(1)
        page.wait_for_timeout(1000)
        page.keyboard.press("Escape")
        page.wait_for_function("voiceTracks.every(t => t.readyState === 'ended')")
        assert messages() == before, "cancel sent a message"
        record(2)
        page.wait_for_timeout(4200)
        page.keyboard.press("Enter")
        page.wait_for_function("voiceTracks.every(t => t.readyState === 'ended')")
        event = peer.decrypted("Voice message", timeout=45)
        assert event["type"] == "m.room.encrypted" and event["room_id"] == room
        info = check_content(event["decrypted"], encrypted=True, shown=4)
        check_file(tmp / "recorded.ogg", peer.media(event["decrypted"]["file"]["url"], True), info)
        assert messages() - before == {event["event_id"]}, "expected exactly one sent recording"
        # Use a new Playwright instance for the receiving client.
        recording_browser.close()
        world = dict(hs=hs, enzo=enzo, enzo_pwd=pwd, key=key)
        element(world, None, room, {"event_id": event["event_id"], "content": event["decrypted"]})
        print("PASS: Chromium cancelled and released its microphone, then sent an encrypted Ogg Opus voice "
              "message with a waveform and duration that Element Web played.")


if __name__ == "__main__":
    main()
