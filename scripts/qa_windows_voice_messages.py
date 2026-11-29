"""Run the Windows composer under Wine with a private microphone playing
440 Hz. Cancel, then send to an encrypted room and play the result in
Element Web. Build `cargo build --target x86_64-pc-windows-gnu` first.
Same Python dependencies and ELEMENT_WEB_DIR as qa_web_voice_messages.py;
also needs Wine, Xvfb, xdotool and PulseAudio. Not a native Windows test.
"""
from contextlib import ExitStack
import os
from pathlib import Path
import secrets
import subprocess as sp
import tempfile
import time
from urllib.parse import quote

from qa_matrix_sdk import Gomuks, http, register
from qa_media_previews import homeserver, interop
from qa_native_paste import child, isolated_env, start_display, wait_for
from qa_voice_messages import check_content, check_file, element

ROOT = Path(__file__).resolve().parents[1]


def run(tmp, stack):
    synapse, hs = homeserver(tmp)
    stack.callback(synapse.wait, timeout=20)
    stack.callback(synapse.terminate)
    fixture, hdr = interop().seed(tmp, hs)
    room = fixture["room"]
    api = hs + "/_matrix/client/v3/rooms/" + quote(room, safe="")
    enzo, pwd, auth = register(hs, "enzo" + secrets.token_hex(3))
    http("POST", api + "/invite", headers=hdr, json={"user_id": enzo})
    http("POST", api + "/join", headers=auth, json={})
    peer = Gomuks(tmp / "peer", hs, enzo, pwd)
    stack.callback(peer.close)
    key = peer.recovery(pwd)
    peer.joined(room)

    env = isolated_env(tmp, None, "x11")
    start_display(stack, tmp, env, "x11", 1400, 960)
    sock = tmp / "pulse"
    env.update(WINEPREFIX=str(tmp / "wine"), WINEDEBUG="-all", WINEDLLOVERRIDES="mscoree,mshtml=",
               PULSE_SERVER=f"unix:{sock}", PULSE_SOURCE="Mic", PULSE_SINK="Speaker",
               UNTETHERED_KEYRING="off", ICED_BACKEND="tiny-skia",
               UNTETHERED_PROFILE="Z:" + str(tmp / "seed").replace("/", "\\"))

    def command(*args):
        return sp.run(args, env=env, text=True, capture_output=True, timeout=10).stdout.strip()

    stack.enter_context(child(["pulseaudio", "-n", "--daemonize=no", "--exit-idle-time=-1", "--use-pid-file=no",
        f"--load=module-native-protocol-unix socket={sock} auth-anonymous=1",
        "--load=module-null-sink sink_name=Tone rate=44100 channels=2",
        "--load=module-null-sink sink_name=Speaker",
        "--load=module-remap-source master=Tone.monitor source_name=Mic"], env))
    wait_for("private microphone", lambda: sock.exists() and "Mic" in command("pactl", "list", "short", "sources"))
    command("pactl", "set-default-source", "Mic")
    stack.enter_context(child(["gst-launch-1.0", "-q", "audiotestsrc", "is-live=true", "freq=440", "volume=0.5",
                               "!", "audioconvert", "!", "pulsesink", "device=Tone"], env))
    sp.run(["wineboot", "-i"], env=env, check=True, timeout=180, stdout=sp.DEVNULL, stderr=sp.DEVNULL)
    stack.callback(sp.run, ["wineserver", "-k"], env=env)
    exe = ROOT / "rust-client/target/x86_64-pc-windows-gnu/debug/untethered-iced.exe"
    log = stack.enter_context((tmp / "windows.log").open("w"))
    app = stack.enter_context(child(["wine", str(exe)], env, stderr=log))

    def window():
        if app.poll() is not None:
            raise RuntimeError((tmp / "windows.log").read_text()[-4000:])
        return command("xdotool", "search", "--onlyvisible", "--name", "media-proof").splitlines()

    win = wait_for("Windows client in media-proof", window, 90)[0]
    command("xdotool", "windowfocus", "--sync", win)
    geometry = dict(v.split("=", 1) for v in command("xdotool", "getwindowgeometry", "--shell", win).splitlines())
    width, height = int(geometry["WIDTH"]), int(geometry["HEIGHT"])
    mic = next(line.split()[0] for line in command("pactl", "list", "short", "sources").splitlines()
               if line.split()[1] == "Mic")

    def capturing():
        return any(line.split()[1] == mic for line in command("pactl", "list", "short", "source-outputs").splitlines())

    def record():
        command("xdotool", "mousemove", "--window", win, str(width - 40), str(height - 52), "click", "1")
        wait_for("Windows microphone opened", capturing, 15)

    def messages():
        events = http("GET", api + "/messages", headers=hdr, params={"dir": "b", "limit": 80}).json()["chunk"]
        return {e["event_id"] for e in events if e["type"] in ("m.room.encrypted", "m.room.message")}

    before = messages()
    record()
    time.sleep(1)
    command("xdotool", "key", "Escape")
    wait_for("microphone released on Cancel", lambda: not capturing(), 10)
    assert messages() == before, "Cancel sent a message"
    record()
    time.sleep(4.3)
    command("xdotool", "key", "Return")
    wait_for("microphone released on Send", lambda: not capturing(), 10)
    event = peer.decrypted("Voice message", timeout=45)
    assert event["type"] == "m.room.encrypted" and event["room_id"] == room
    info = check_content(event["decrypted"], encrypted=True, shown=4)
    check_file(tmp / "voice.ogg", peer.media(event["decrypted"]["file"]["url"], True), info)
    assert messages() - before == {event["event_id"]}
    element(dict(hs=hs, enzo=enzo, enzo_pwd=pwd, key=key), None, room,
            {"event_id": event["event_id"], "content": event["decrypted"]})
    print("PASS: the Windows composer under Wine cancels and releases the mic, then sends encrypted Ogg Opus.")


if __name__ == "__main__":
    assert os.getenv("ELEMENT_WEB_DIR"), "set ELEMENT_WEB_DIR to an extracted Element Web release"
    with tempfile.TemporaryDirectory(prefix="win-voice-") as directory, ExitStack() as stack:
        run(Path(directory), stack)
