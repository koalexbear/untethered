"""Checks of the Windows client's call code under Wine. Not a native Windows
test: Wine has its own sound system, screen capture and keyboard.

    qa_windows_calls.py --devices [--wine DIR] [--no-build]

--devices runs the Windows unit tests, then the ones that open devices: a
tone through the WASAPI output and back in through the microphone (wired
together in a private PulseAudio), recording shared sound, and the
desktop-wide shortcuts while another window has the focus.

LiveKit's libwebrtc for Windows needs Microsoft's compiler, so this build
(MinGW, `--features windows-calls-check`) stands in for it with a symbol that
crashes when it's used: the tests that need it are skipped, and it can't
make a call. --wine keeps the Wine prefix in DIR between runs.

Needs cargo with the x86_64-pc-windows-gnu target, MinGW, Wine, Xvfb,
xdotool, xdpyinfo and PulseAudio. Stops everything it starts.
"""
import argparse
from contextlib import ExitStack
import os
from pathlib import Path
import re
import subprocess as sp
import tempfile
import time

from qa_native_paste import child, isolated_env, start_display, wait_for

ROOT = Path(__file__).resolve().parents[1]
TARGET = "x86_64-pc-windows-gnu"
BUILD = ROOT / "rust-client/target/windows-calls"
# Unit tests that call into libwebrtc.
MEDIA = ["desktop_call::voice::tests::", "desktop_call::channel::tests::a_rejoined_devices_key",
         "desktop_call::tests::direct_call_installs_the_peer_key"]


def build():
    """The Windows unit tests, with libwebrtc's missing symbols stood in."""
    def cargo(*args):
        sp.run(["cargo", *args], cwd=ROOT / "rust-client", check=True)

    options = ["--target", TARGET, "--features", "windows-calls-check", "--target-dir", str(BUILD)]
    # The crates first, to read what libwebrtc's bindings lack; then the
    # tests, linked with a stand-in for it.
    cargo("build", "--lib", *options)
    library = max(BUILD.glob(f"{TARGET}/debug/**/libwebrtc_sys*.rlib"), key=lambda p: p.stat().st_mtime)
    listed = sp.run(["x86_64-w64-mingw32-nm", "-u", str(library)], capture_output=True, text=True).stdout
    missing = sorted({n for n in re.findall(r"\bU (\S+)", listed) if "livekit_ffi$" in n})
    assert missing, "no libwebrtc symbols found to stand in for"
    source = BUILD / "stubs.s"
    source.write_text(".text\n" + "".join(f'.globl "{n}"\n"{n}":\n' for n in missing) + "ud2\n")
    stubs = BUILD / "stubs.o"
    sp.run(["x86_64-w64-mingw32-as", str(source), "-o", str(stubs)], check=True)
    cargo("rustc", "--profile", "test", "--bin", "untethered-iced", *options, "--", "-C", f"link-arg={stubs}")


def devices(tmp, stack, prefix):
    exe = max(BUILD.glob(f"{TARGET}/debug/**/untethered_iced-*.exe"), key=lambda p: p.stat().st_mtime)
    env = isolated_env(tmp, None, "x11")
    start_display(stack, tmp, env, "x11", 800, 600)
    sock = tmp / "pulse"
    runtime = Path(sp.run(["x86_64-w64-mingw32-gcc", "-print-file-name=libstdc++-6.dll"],
                          capture_output=True, text=True).stdout.strip()).resolve().parent
    dlls = [runtime, Path("/usr/x86_64-w64-mingw32/bin")]
    env.update(WINEPREFIX=str(prefix), WINEDEBUG="-all", WINEDLLOVERRIDES="mscoree,mshtml,winedbg.exe=",
               WINEPATH=";".join("Z:" + str(d).replace("/", "\\") for d in dlls),
               PULSE_SERVER=f"unix:{sock}", PULSE_SOURCE="Mic", PULSE_SINK="Speaker")

    def command(*args):
        return sp.run(args, env=env, text=True, capture_output=True, timeout=10).stdout.strip()

    stack.enter_context(child(["pulseaudio", "-n", "--daemonize=no", "--exit-idle-time=-1", "--use-pid-file=no",
        f"--load=module-native-protocol-unix socket={sock} auth-anonymous=1",
        "--load=module-null-sink sink_name=Speaker rate=44100 channels=2",
        "--load=module-remap-source master=Speaker.monitor source_name=Mic"], env))
    wait_for("private sound", lambda: sock.exists() and "Mic" in command("pactl", "list", "short", "sources"))
    command("pactl", "set-default-source", "Mic")
    stack.callback(sp.run, ["wineserver", "-k"], env=env)
    sp.run(["wineboot", "-u" if (prefix / "system.reg").exists() else "-i"], env=env, check=True, timeout=180,
           stdout=sp.DEVNULL, stderr=sp.DEVNULL)

    def start(*args):
        return sp.Popen(["wine", str(exe), *args], env=env, text=True, stdout=sp.PIPE, stderr=sp.STDOUT)

    def finish(name, process, keep="QA "):
        try:
            out, _ = process.communicate(timeout=60)
        except sp.TimeoutExpired:
            process.kill()
            raise RuntimeError(f"{name} didn't end:\n{process.communicate()[0][-4000:]}") from None
        result = re.search(r"test result: (\w+)\. (\d+) passed; (\d+) failed", out)
        for line in out.splitlines():
            if line.startswith(keep):
                print("  " + line.strip())
        assert result and result[1] == "ok" and int(result[2]), f"{name}:\n{out[-4000:]}"
        print(f"PASS: {name} ({result[2]} passed)", flush=True)

    skip = [a for name in MEDIA for a in ("--skip", name)]
    finish("the Windows client's unit tests under Wine", start(*skip))
    live = ("--ignored", "--nocapture", "--exact")
    wasapi = "desktop_call::audio::wasapi::tests::"
    finish("WASAPI plays and records a whole tone", start(*live, wasapi + "a_tone_goes_out_and_comes_back"))
    finish("shared sound starts or ends cleanly", start(*live, wasapi + "shared_sound_works_or_says_why"))
    # Keys go to a window that isn't ours.
    other = stack.enter_context(child(["wine", "notepad"], env))
    window = wait_for("another window", lambda: command("xdotool", "search", "--onlyvisible", "--name", "Notepad"), 30)
    command("xdotool", "windowfocus", "--sync", window.splitlines()[0])
    keys = start(*live, "hotkeys::windows::tests::keys_are_heard_whatever_has_focus")
    time.sleep(3)
    command("xdotool", "keydown", "Control_R")
    time.sleep(0.5)
    command("xdotool", "keyup", "Control_R")
    # A toggle wants exactly its modifiers: this one does nothing.
    command("xdotool", "key", "--delay", "60", "ctrl+shift+alt+F9")
    time.sleep(0.3)
    for action in ("keydown ctrl", "keydown shift", "keydown F9", "keyup F9", "keyup shift", "keyup ctrl"):
        command("xdotool", *action.split())
        time.sleep(0.06)
    finish("desktop-wide shortcuts reach the client", keys)
    assert other.poll() is None


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--devices", action="store_true", required=True)
    parser.add_argument("--wine", type=Path)
    parser.add_argument("--no-build", action="store_true")
    args = parser.parse_args()
    if not args.no_build:
        build()
    with tempfile.TemporaryDirectory(prefix="win-calls-") as directory, ExitStack() as stack:
        tmp = Path(directory)
        devices(tmp, stack, args.wine.resolve() if args.wine else tmp / "wine")
