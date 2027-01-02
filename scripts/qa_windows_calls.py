"""Checks of the Windows client's call code under Wine. Not a native Windows
test: Wine has its own sound system, screen capture and keyboard.

    qa_windows_calls.py --devices [--wine DIR] [--no-build]

The calls themselves need a build made with Microsoft's toolchain, such as the
one GitHub's Windows workflow uploads. Name it in QA_WINDOWS_CLIENT and run
`experiments/rtc-audio/run_element.sh --windows-call room|dm|element`, with the
same programs as the browser's calls (qa_web_calls.py) and Wine. QA_WINE_PREFIX
keeps the Wine prefix between runs; two runs at once need one each.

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
import signal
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


def wine_path(path):
    return "Z:" + str(path).replace("/", "\\")


def windows_client(tmp, stack, folder, root, backend, room, i=1):
    """The Windows build QA_WINDOWS_CLIENT names, under Wine, with a display
    and sound of its own. Wine offers it the computer's real cameras, so
    these tests never turn its camera on."""
    from qa_colour_game import Player

    exe = Path(os.environ["QA_WINDOWS_CLIENT"]).resolve(strict=True)
    env = isolated_env(folder, backend, "x11")
    start_display(stack, folder, env, "x11")
    sock = folder / "pulse"
    env.update(WINEPREFIX=os.environ.get("QA_WINE_PREFIX") or str(tmp / "wine"), WINEDEBUG="-all",
               WINEDLLOVERRIDES="mscoree,mshtml,winedbg.exe=", ICED_BACKEND="tiny-skia", UNTETHERED_KEYRING="off",
               PULSE_SERVER=f"unix:{sock}", PULSE_SOURCE=f"Voice{i}", PULSE_SINK=f"Out{i}")
    stack.enter_context(child(["pulseaudio", "-n", "--daemonize=no", "--exit-idle-time=-1", "--use-pid-file=no",
        f"--load=module-native-protocol-unix socket={sock} auth-anonymous=1",
        *(f"--load=module-null-sink sink_name={k}{i} channels=1 rate=48000" for k in ("Mic", "Out")),
        # Wine offers no monitors as microphones.
        f"--load=module-remap-source master=Mic{i}.monitor source_name=Voice{i}"], env))
    wait_for("private sound", lambda: sock.exists() and f"Voice{i}" in sp.run(
        ["pactl", "list", "short", "sources"], env=env, text=True, capture_output=True).stdout)
    for kind, name in (("source", f"Voice{i}"), ("sink", f"Out{i}")):
        sp.run(["pactl", f"set-default-{kind}", name], env=env, check=True)
    stack.callback(sp.run, ["wineserver", "-k"], env=env)
    sp.run(["wineboot", "-u" if Path(env["WINEPREFIX"], "system.reg").exists() else "-i"], env=env, check=True,
           timeout=180, stdout=sp.DEVNULL, stderr=sp.DEVNULL)
    log = stack.enter_context(open(Path(os.environ.get("QA_EVIDENCE") or folder) / "windows-client.log", "w"))
    paths = (f"{k}={wine_path(env[k])}" for k in
             ("UNTETHERED_PROFILE", "UNTETHERED_QA_EVENTS", "UNTETHERED_QA_LAYOUT"))
    return Player(stack, root, env, i, room=room, log=log, command=["env", *paths, "wine", str(exe)])


class Page:
    """The Windows client with the methods of a browser's (qa_web_calls.Client)."""
    def __init__(self, desk):
        self.desk, self.layout, self.windows, self.image = desk, desk.layout, desk.windows, desk.image

    def get(self, name, state=None):
        c = self.layout.get(name)
        return c if c and state in (None, c["state"]) else None

    def wait(self, name, state=None, timeout=20):
        return wait_for(f"{name} {state or ''}", lambda: self.get(name, state), timeout)

    def click(self, name, state=None, timeout=20):
        self.desk.press(*self.layout.wait(name, state, timeout))

    def hears_only(self, *tones):
        return self.desk.hears(set(tones))

    def live(self, kind):
        """How many times it has the microphone open."""
        rows = lambda what: [line.split() for line in
                             self.desk.cmd("pactl", "list", "short", what).splitlines()]
        voice = next(r[0] for r in rows("sources") if r[1] == f"Voice{self.desk.i}")
        return sum(r[1] == voice for r in rows("source-outputs")) if kind == "audio" else 0

    def loud(self):
        """Whether it has played anything in the last moment."""
        self.desk.capture = capture = []
        time.sleep(.5)
        self.desk.capture = None
        return any(abs(v) > 300 for _, samples in capture for v in samples)

    def shot(self, name):
        picture = self.image()
        if folder := os.environ.get("QA_EVIDENCE"):
            picture.save(Path(folder) / f"windows-calls-{name}.png")
        return picture


def voice_room(tmp, hs, name, root, backend, seed, http, secret):
    """Bruno's Windows client in an encrypted voice channel with Alice's Linux
    client, then Clara's Chromium."""
    from qa_colour_game import Player, cell, moved
    from qa_voice_room import TONES
    from qa_web_calls import Client, chromium, encrypted_tracks, linux_client, people, reported, shown, shows_green

    room = people(tmp, hs, name, seed, http, "voice", 3)
    users, members, tracks = room.users, room.members, lambda: encrypted_tracks(secret)
    linux, windows, web = TONES[:3]
    with ExitStack() as stack:
        alice = linux_client(stack, tmp, room.dirs[0], root, backend, room.room, player=True)
        bruno = windows_client(tmp, stack, room.dirs[1], root, backend, room.room)
        page = Page(bruno)
        browsers, url = stack.enter_context(chromium(tmp, (web,)))
        clara = Client(browsers[0], url)

        def join():
            bruno.press(*wait_for("the Join voice button", lambda: next(
                ((x, y) for w, x, y in bruno.words() if w == "join"), None), 15))

        with reported(room, {"clara": clara}, tracks, page):
            alice.click("join")
            wait_for("Alice in the call", lambda: members() == users[:1], 20)
            join()
            wait_for("Bruno in the call", lambda: members() == sorted(users[:2]), 30)
            both = lambda: alice.hears({windows}) and bruno.hears({linux})
            wait_for("Linux and Windows hear each other", both, 30)
            assert set(tracks()) == {(u, "MICROPHONE") for u in users[:2]}, tracks()
            print("PASS: the Windows client and the Linux client hear each other, encrypted", flush=True)
            bruno.click("mute")
            wait_for("Bruno muted", lambda: alice.hears(set()) and bruno.hears({linux}), 10)
            bruno.click("unmute")
            wait_for("Bruno unmuted", both, 10)
            bruno.click("deafen")
            wait_for("Bruno deafened", lambda: bruno.hears(set()) and alice.hears(set()), 10)
            bruno.click("undeafen")
            wait_for("Bruno undeafened", both, 10)
            print("PASS: mute and deafen on Windows", flush=True)

            share = f"stage-screen:{users[1]}"
            bruno.press(*bruno.layout.wait("screen"))
            bruno.press(*bruno.layout.wait("go-live-source-0", "selected"))
            bruno.press(*bruno.layout.wait("go-live-confirm", "start"))
            wait_for("Bruno's screen at the SFU", lambda: (users[1], "SCREEN_SHARE") in tracks(), 20)
            alice.open_stage()
            bruno.open_stage()
            wait_for("Bruno's screen on Linux", lambda: alice.layout.get(share)
                     or alice.layout.find(f"watch-stream:{users[1]}"), 15)
            if spot := alice.layout.find(f"watch-stream:{users[1]}"):
                alice.press(*spot)

            def blurple(picture):
                return sum(n for n, (r, g, b) in picture.getcolors(1 << 22)
                           if abs(r - 88) < 14 and abs(g - 101) < 14 and abs(b - 242) < 20)
            # The private screen shows Bruno's own window, with its blue button.
            wait_for("its picture", lambda: (p := shown(alice, share)) and blurple(p) > 40, 15)
            print("PASS: Windows shares its screen and Linux shows it", flush=True)

            def drawn(desk, x, y):
                """Whether a pen's line is there: a bright colour, unlike the client's."""
                left, top, right, bottom = desk.layout.box(desk.layout.get(share))
                px, py = int(left + (right - left) * x), int(top + (bottom - top) * y)
                near = desk.image().crop((px - 12, py - 3, px + 12, py + 4)).getdata()
                return sum(max(p) > 190 and max(p) - min(p) > 110 for p in near) > 30

            def draw(desk, y):
                desk.press(*desk.layout.wait(f"annotations:{users[1]}"))
                desk.press(*desk.layout.wait("annotation-draw"))
                wait_for("the pen in hand", lambda: not desk.layout.get("annotation-panel"), 6)
                left, top, right, bottom = desk.layout.box(desk.layout.get(share))
                at = lambda x: map(str, (int(left + (right - left) * x), int(top + (bottom - top) * y)))
                desk.cmd("xdotool", "mousemove", "--window", desk.win, *at(.15), "mousedown", "1", "sleep", "0.15",
                         "mousemove", "--window", desk.win, *at(.4), "sleep", "0.15", "mouseup", "1")

            for who, other, y in ((alice, bruno, .5), (bruno, alice, .3)):
                assert not drawn(other, .3, y)
                draw(who, y)
                wait_for("the line on the other's screen", lambda: drawn(other, .3, y), 8)
            page.shot("drawings")
            print("PASS: each sees what the other draws on the share", flush=True)
            bruno.press(*bruno.layout.wait("bar-screen"))
            wait_for("the share gone", lambda: (users[1], "SCREEN_SHARE") not in tracks(), 10)

            clara.sign_in(room.fixtures[2], room.room)
            clara.press("join")
            wait_for("all three hear the other two", lambda: alice.hears({windows, web}) and bruno.hears({linux, web})
                     and clara.hears_only(linux, windows), 35)
            clara.click("camera")
            first = wait_for("Clara's camera on Windows", lambda: shows_green(page, f"stage-tile:{users[2]}"), 25)
            wait_for("it moving", lambda: (now := shows_green(page, f"stage-tile:{users[2]}"))
                     and now.tobytes() != first.tobytes(), 8)
            page.shot("camera")
            clara.click("camera", "live")
            clara.click("screen")
            clara.click("go-live-confirm")
            watch = f"watch-stream:{users[2]}"
            wait_for("Clara's share on Windows", lambda: page.get(f"stage-screen:{users[2]}") or page.get(watch), 20)
            if page.get(watch):
                page.click(watch)
            wait_for("its picture", lambda: shows_green(page, f"stage-screen:{users[2]}"), 20)
            print("PASS: with Chromium as a third, all hear each other, and Windows shows its camera and its screen",
                  flush=True)
            clara.click("disconnect")
            wait_for("Clara gone", lambda: members() == sorted(users[:2]) and both(), 15)

            alice.press_on("bar-game")
            bruno.press_on("game-look")
            bruno.press_on("game-join-in")
            wait_for("both players on both boards", lambda: all(
                p.layout.get(f"game-player:{u}") for p in (alice, bruno) for u in users[:2]), 12)
            for teller, guesser in ((alice, bruno), (bruno, alice)):
                alice.press_on("game-start-1" if teller is alice else "game-next")
                teller.layout.wait("game-card-3")
                teller.press_on("game-card-0")
                teller.layout.wait("game-clue")
                target = cell(teller.layout.get("game-card-0")["tip"])
                for clue, guess in (("ocean", target), ("deep water", moved(target, 0, 2))):
                    teller.say(clue, enter=True)
                    wait_for("the clue", lambda: f"“{clue}”" in guesser.prompt(), 12)
                    guesser.guess(guess)
                    wait_for("the guess on both boards", lambda: all(p.marked(guess) for p in (alice, bruno)), 12)
                wait_for("the same colour shown to both", lambda: all(
                    "It was" in p.prompt() and cell(p.prompt().split()[2].strip(".")) == target
                    for p in (alice, bruno)), 12)
            page.shot("game")
            print("PASS: the colour game, each giving the other clues", flush=True)

            # The SFU stops answering for a while.
            server = [int(p) for p in sp.run(["pgrep", "-f", str(tmp / "lk.yaml")], capture_output=True,
                                             text=True).stdout.split()]
            assert server, "no call server to hold up"
            try:
                for p in server:
                    os.kill(p, signal.SIGSTOP)
                time.sleep(9)
            finally:
                for p in server:
                    os.kill(p, signal.SIGCONT)
            start = time.monotonic()
            bruno.windows.clear()
            alice.windows.clear()
            wait_for("sound again", both, 30)
            print(f"PASS: sound came back {time.monotonic() - start:.0f} s after the call server stood still for 9 s",
                  flush=True)

            bruno.press(*bruno.layout.wait("disconnect"))
            wait_for("Bruno gone", lambda: members() == users[:1] and not page.live("audio"), 15)
            bruno.press(*bruno.layout.wait("ptt-header"))
            bruno.layout.wait("ptt-header", "on")
            join()
            wait_for("Bruno back, with push to talk", lambda: members() == sorted(users[:2])
                     and bruno.hears({linux}), 25)
            time.sleep(1.5)  # Joining plays a sound, then it's quiet.
            stack.enter_context(child(["wine", "notepad"], bruno.env))
            other = wait_for("another window", lambda: bruno.cmd(
                "xdotool", "search", "--onlyvisible", "--name", "Notepad", check=False).split(), 30)[0]
            for where, window in (("Yapwing", bruno.win), ("another window", other)):
                bruno.cmd("xdotool", "windowfocus", "--sync", window)
                wait_for("Bruno silent without his key", lambda: alice.hears(set()), 8)
                bruno.cmd("xdotool", "keydown", "Control_R")
                wait_for(f"Bruno heard with his key, in {where}", lambda: alice.hears({windows}), 8)
                bruno.cmd("xdotool", "keyup", "Control_R")
            wait_for("Bruno silent again", lambda: alice.hears(set()), 8)
            print("PASS: push to talk, in Yapwing and while another window has the focus", flush=True)


def dm(tmp, hs, name, root, backend, seed, http, secret):
    """Alice's Linux client and Bruno's Windows one ring each other in a DM."""
    from qa_voice_room import TONES
    from qa_web_calls import encrypted_tracks, linux_client, people, reported

    room = people(tmp, hs, name, seed, http, "dm", 2)
    users, members, tracks = room.users, room.members, lambda: encrypted_tracks(secret)
    with ExitStack() as stack:
        alice = linux_client(stack, tmp, room.dirs[0], root, backend, room.room)
        bruno = Page(windows_client(tmp, stack, room.dirs[1], root, backend, room.room))
        idle = lambda: (not members() and not bruno.get("call-status") and not bruno.get("incoming-card")
                        and not alice.layout.get("call-status") and not bruno.live("audio"))

        def both_hear():
            wait_for("each hears the other", lambda: alice.hears({TONES[1]}) and bruno.hears_only(TONES[0]), 30)
            assert set(tracks()) == {(u, "MICROPHONE") for u in users}, tracks()

        with reported(room, {}, tracks, bruno):
            alice.click("voice")
            bruno.wait("incoming-card", "voice", 25)
            wait_for("the ringtone", bruno.loud, 8)
            assert not bruno.live("audio"), "the microphone opened before the answer"
            time.sleep(1)  # The card has faded in.
            bruno.shot("ringing")
            bruno.click("incoming-decline")
            wait_for("the call declined", idle, 15)
            wait_for("the ringtone stopped", lambda: not bruno.loud(), 8)
            print("PASS: Linux rings Windows, which declines", flush=True)
            alice.click("voice")
            bruno.click("incoming-accept", timeout=25)
            both_hear()
            bruno.click("disconnect")
            wait_for("the call over for both", idle, 20)
            print("PASS: Linux rings Windows, which answers and hangs up", flush=True)
            bruno.click("dial-voice")
            wait_for("Windows says Calling", lambda: bruno.get("call-strip", "calling"), 8)
            alice.press(*alice.layout.wait("incoming-accept", timeout=25))
            both_hear()
            alice.press(*alice.layout.wait("disconnect"))
            wait_for("the call over for both", idle, 20)
            print("PASS: Windows rings Linux, which answers and hangs up", flush=True)


def element(tmp, hs, name, root, backend, seed, http, secret, jwt, service, element_service=None):
    """The Windows client and Element Web ring each other in a DM."""
    import qa_web_calls

    def windows(stack, room):
        return Page(windows_client(tmp, stack, room.dirs[0], root, backend, room.room, 0))

    qa_web_calls.element(tmp, hs, name, root, seed, http, secret, jwt, service, element_service, windows)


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
