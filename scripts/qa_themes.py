"""App themes (ROADMAP S1): Dark, Light, Ash and Onyx, live against a
disposable Synapse.

Build the debug client (it seeds the profile) and the release client (it
runs the UI). From the checkout:
  uv run -q --python 3.13 --with matrix-synapse --with requests --with websocket-client \
    --with playwright --with pillow python scripts/qa_themes.py --shots DIR

Quinn shares lounge, an unencrypted room of three, with Pippa and Theodore:
a few lines, a message mentioning Quinn (highlighted), a Rust code block, a
link and a reaction. Quinn's client, through the QA control map:
- starts in Dark, Iced's own widgets too: lounge's rail, sidebar and chat
  are Dark's colours;
- picks Light, Ash and Onyx on User Settings' Appearance page: each applies
  at once (the window's backgrounds become that theme's), is saved in
  settings.json, and lounge stays readable (OCR finds its lines). In Light,
  body text and muted text measure at least 4.5:1 against the chat, and a
  message's context menu and the status menu read;
- restarts in Light, as saved;
- goes back to Dark, which draws lounge exactly as at the start.

--compare BASE NEW proves a change draws Dark unchanged: it runs BASE, NEW
and BASE again on one profile and screenshots lounge (with a hovered
message, its context menu, a tooltip and the status menu) and User
Settings' Notifications, Privacy and Keybinds pages in each, then compares
NEW's screenshots with the second BASE run's pixel for pixel (the first run
only reads the room, so both start alike).

--web checks the browser build (`bash scripts/rust-web.sh` first) in
Chromium (CHROMIUM, or chromium on the PATH): Quinn signs in, starts in
Dark, picks Light on Appearance, which applies at once and lands in the
page's localStorage, and is still Light after a reload.

--shots DIR keeps screenshots. UNTETHERED_QA_UI_CLIENT runs another client
build. From a worktree, point UNTETHERED_BACKEND at the main checkout's
`.dev/backends/…/gomuks` and KWIN_INPUTSYNTH at its inputsynth.
"""
import argparse
import contextlib
import json
import os
from pathlib import Path
import secrets
import shutil
import sys
import tempfile
import time
from urllib.parse import quote

from PIL import Image, ImageChops

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from qa_matrix_sdk import http  # noqa: E402
from qa_media_previews import homeserver, interop, tap  # noqa: E402
from qa_ui import clean, read, tesseract  # noqa: E402

TITLE_BAR = 28
BOX = (0, 0, 1090, 960)
RAIL, SIDE = 72, 258
ESCAPE = "\ue00c"  # WebDriver's Escape key
LINES = ["Zephyr quartz jumps over fences", "Second note arrives here", "Third note follows soon"]
# Each theme's rail, sidebar and chat backgrounds (palette.rs).
THEMES = {
    "dark": (0x1e1f22, 0x2b2d31, 0x313338),
    "light": (0xe3e5e8, 0xf2f3f5, 0xffffff),
    "ash": (0x2a2b30, 0x323338, 0x393a40),
    "onyx": (0x000000, 0x0a0a0c, 0x111214),
}


def rgb(hex_):
    return (hex_ >> 16) & 255, (hex_ >> 8) & 255, hex_ & 255


def luminance(c):
    def channel(v):
        v /= 255
        return v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4
    r, g, b = (channel(v) for v in c[:3])
    return 0.2126 * r + 0.7152 * g + 0.0722 * b


def contrast(a, b):
    la, lb = sorted((luminance(a), luminance(b)), reverse=True)
    return (la + 0.05) / (lb + 0.05)


def main():
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("--shots", type=Path)
    args.add_argument("--compare", nargs=2, type=Path, metavar=("BASE", "NEW"))
    args.add_argument("--web", action="store_true", help="the browser build (rust-client/web/dist) in Chromium")
    args = args.parse_args()
    os.umask(0o077)
    tmp = Path(tempfile.mkdtemp(prefix="untethered-themes-"))
    synapse = None
    try:
        synapse, hs = homeserver(tmp, "rc_registration: {per_second: 1000, burst_count: 1000}\n")
        api = hs + "/_matrix/client/v3"
        fixture, hdr = interop().seed(tmp, hs, encrypted=False, room=False)
        me = http("GET", api + "/account/whoami", headers=hdr).json()["user_id"]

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

        def send(headers, content, kind="m.room.message"):
            return http("PUT", f"{room}/send/{kind}/{secrets.token_hex(8)}", headers=headers,
                        json=content).json()["event_id"]
        for line in LINES:
            first = send(pippa_hdr, {"msgtype": "m.text", "body": line})
        send(theo_hdr, {"msgtype": "m.text", "body": "Quinn: are you around later?",
                        "format": "org.matrix.custom.html",
                        "formatted_body": f'<a href="https://matrix.to/#/{me}">Quinn</a>: are you around later?',
                        "m.mentions": {"user_ids": [me]}})
        send(pippa_hdr, {"msgtype": "m.text", "body": "```rust\nfn main() {\n    println!(\"hi\");\n}\n```",
                         "format": "org.matrix.custom.html",
                         "formatted_body": '<pre><code class="language-rust">fn main() {\n    println!("hi");\n}\n'
                                           '</code></pre>'})
        send(theo_hdr, {"msgtype": "m.text", "body": "Docs at https://example.org/docs and `inline code`",
                        "format": "org.matrix.custom.html",
                        "formatted_body": 'Docs at <a href="https://example.org/docs">https://example.org/docs</a> '
                                          'and <code>inline code</code>'})
        send(theo_hdr, {"m.relates_to": {"rel_type": "m.annotation", "event_id": first, "key": "👍"}},
             "m.reaction")
        print(f"Synapse at {hs}: {me} (Quinn) in lounge with {pippa} (Pippa) and {theo} (Theodore)", flush=True)
        world = dict(tmp=tmp, profile=tmp / "seed", fixture=fixture)
        if args.compare:
            compare(args.shots, world, *args.compare)
        elif args.web:
            web(args.shots, world)
        else:
            themes(args.shots, world)
    finally:
        if synapse:
            synapse.terminate()
            synapse.wait(timeout=20)
        shutil.rmtree(tmp, ignore_errors=True)


@contextlib.contextmanager
def session(world, binary):
    """A private KWin with the client `binary` on Quinn's profile, its window
    at BOX: (kde, client) where client has the helpers below."""
    from qa_kwin import KWin
    from qa_layout import Layout
    from qa_native_paste import isolated_env, wait_for
    tmp = world["tmp"]
    ui = tmp / "ui"
    ui.mkdir(exist_ok=True)
    layout_file = tmp / "map.json"
    os.environ["UNTETHERED_QA_UI_CLIENT"] = str(binary)
    with contextlib.ExitStack() as stack:
        env = isolated_env(ui, None, "wayland")
        env.update(UNTETHERED_PROFILE=str(world["profile"]), UNTETHERED_KEYRING="off",
                   UNTETHERED_QA_LAYOUT=str(layout_file))
        kde = KWin(stack, ui, ROOT, None, env=env)
        client = Client(kde, Layout(layout_file, origin=(BOX[0], BOX[1] + TITLE_BAR)), layout_file, world, wait_for)
        client.place()
        yield kde, client


class Client:
    def __init__(self, kde, layout, layout_file, world, wait_for):
        self.kde, self.layout, self.layout_file, self.world, self.wait_for = kde, layout, layout_file, world, wait_for

    def place(self):
        win = self.wait_for("the client's window", lambda: self.kde.window("Untethered"), 60)
        self.kde.position(win, BOX[0], BOX[1], BOX[2] - BOX[0], BOX[3] - BOX[1])

    def restart(self, binary=None):
        if binary:
            args, env, stderr = self.kde.native_args
            self.kde.native_args = ([str(binary)], env, stderr)
        self.close()
        self.layout_file.unlink(missing_ok=True)
        self.kde.restart_native()
        self.place()

    def grab(self):
        return self.kde.capture().convert("RGB").crop(BOX)

    def park(self):
        """The pointer on the window's title bar, over nothing of the client's."""
        self.kde.actions("pointer", [{"type": "pointerMove", "x": 700, "y": 10}])
        time.sleep(1.2)

    def words(self, rect, dark=True):
        im = self.grab().crop(rect)
        found = read(im, sidebar=True, dialogs=False) if dark else tesseract(im)
        return [(clean(w), rect[0] + x, rect[1] + y) for w, x, y in found if clean(w)]

    def sidebar(self):
        return (RAIL, TITLE_BAR, RAIL + SIDE, BOX[3] - 60)

    def feed(self):
        return (RAIL + SIDE, TITLE_BAR + 50, BOX[2], BOX[3] - 80)

    def open_lounge(self, dark=True):
        at = self.wait_for("lounge in the sidebar", lambda: next(
            ((x, y) for w, x, y in self.words(self.sidebar(), dark) if w == "lounge"), None), 90)
        tap(self.kde, *at)
        self.wait_for("lounge's messages", lambda: "zephyr" in {w for w, _, _ in self.words(self.feed(), dark)}, 30)
        # The user panel says Online once presence has come (your ID until
        # then), so screenshots to compare wait for it.
        self.wait_for("Quinn online in the user panel", lambda: "online" in {
            w for w, _, _ in self.words((RAIL, BOX[3] - 60, RAIL + SIDE, BOX[3]), dark)}, 30)

    def page(self, page, ready):
        if not self.layout.get("settings-close"):
            tap(self.kde, *self.layout.wait("user-settings", timeout=60))
        tap(self.kde, *self.layout.wait(f"settings-{page}"))
        self.wait_for(f"the {page} page", lambda: self.layout.state(f"settings-{page}") == "selected"
                      and self.layout.get(ready), 15)

    def close(self):
        if self.layout.get("settings-close"):
            tap(self.kde, *self.layout.wait("settings-close"))
            self.wait_for("User Settings closed", lambda: not self.layout.get("settings-close"), 10)

    def local(self):
        try:
            return json.loads((self.world["profile"] / "settings.json").read_text())
        except (FileNotFoundError, ValueError):
            return {}

    def backgrounds(self, im=None):
        """The rail's, sidebar's and chat's colours: the commonest colour of a
        strip of each that holds no text."""
        im = im or self.grab()

        def common(rect):
            colors = im.crop(rect).getcolors(1 << 16)
            return max(colors)[1]
        return (common((4, 700, 68, 760)), common((RAIL + 20, 600, RAIL + SIDE - 20, 640)),
                common((BOX[2] - 140, 140, BOX[2] - 30, 200)))


def save(shots, name, im):
    if shots:
        shots.mkdir(parents=True, exist_ok=True)
        im.save(shots / f"themes-{name}.png")


def themes(shots, world):
    release = Path(os.environ.get("UNTETHERED_QA_UI_CLIENT") or ROOT / "rust-client/target/release/untethered-iced")
    assert release.is_file(), "cargo build --release first (debug builds panic under synthetic input)"
    with session(world, release) as (kde, c):
        try:
            c.open_lounge()
            c.park()
            start = c.grab()
            save(shots, "dark-lounge", start)
            assert c.backgrounds(start) == tuple(map(rgb, THEMES["dark"])), c.backgrounds(start)
            c.page("appearance", "theme-dark")
            assert c.layout.state("theme-dark") == "selected", c.layout.missing()
            print("Dark at start: lounge's rail, sidebar and chat in Dark's colours; Appearance shows Dark chosen",
                  flush=True)
            for name in ("light", "ash", "onyx"):
                c.page("appearance", f"theme-{name}")
                tap(kde, *c.layout.wait(f"theme-{name}"))
                c.wait_for(f"{name} chosen", lambda: c.layout.state(f"theme-{name}") == "selected", 10)
                c.wait_for(f"{name} in settings.json", lambda: c.local().get("theme") == name, 10)
                c.park()
                save(shots, f"{name}-appearance", c.grab())
                c.close()
                c.park()
                im = c.grab()
                save(shots, f"{name}-lounge", im)
                got = c.backgrounds(im)
                assert got == tuple(map(rgb, THEMES[name])), f"{name}: backgrounds {got}"
                dark = name != "light"
                seen = {w for w, _, _ in c.words(c.feed(), dark)}
                assert {"zephyr", "quartz", "second", "third"} <= seen, f"{name}: lounge reads {sorted(seen)}"
                if name == "light":
                    check_contrast(c, im)
                    menus(kde, c, shots)
                print(f"{name.title()}: applied at once (rail, sidebar, chat {' '.join('#%02x%02x%02x' % x for x in got)}),"
                      f" saved in settings.json, lounge readable", flush=True)

            # Light again, then a restart: it comes back.
            c.page("appearance", "theme-light")
            tap(kde, *c.layout.wait("theme-light"))
            c.wait_for("light chosen", lambda: c.layout.state("theme-light") == "selected", 10)
            c.restart()
            c.open_lounge(dark=False)
            c.park()
            im = c.grab()
            save(shots, "light-restarted", im)
            assert c.backgrounds(im) == tuple(map(rgb, THEMES["light"])), c.backgrounds(im)
            c.page("appearance", "theme-light")
            assert c.layout.state("theme-light") == "selected"
            print("Restarted: Light, as saved in settings.json", flush=True)

            # Back to Dark: exactly as at the start.
            tap(kde, *c.layout.wait("theme-dark"))
            c.wait_for("dark chosen", lambda: c.layout.state("theme-dark") == "selected", 10)
            c.close()
            c.park()
            end = c.grab()
            save(shots, "dark-again", end)
            diff = ImageChops.difference(start, end).getbbox()
            assert diff is None, f"Dark after switching back differs from Dark at start in {diff}"
            print("Dark again: lounge draws pixel for pixel as at the start", flush=True)
        except Exception:
            save(shots, "failure", c.grab())
            raise
    print("PASS: Dark, Light, Ash and Onyx apply at once from Appearance, are kept on this device across a restart, "
          "Light's text is readable, and Dark draws as before", flush=True)


def menus(kde, c, shots):
    """Light's floating surfaces: a hovered message's toolbar, its context
    menu and the status menu read (OCR finds their entries)."""
    at = next(((x, y) for w, x, y in c.words(c.feed(), dark=False) if w == "second"), None)
    assert at, "Light: no 'Second' in lounge"
    kde.actions("pointer", [{"type": "pointerMove", "x": at[0], "y": at[1]}])
    time.sleep(1.2)
    save(shots, "light-hover", c.grab())
    kde.actions("pointer", [{"type": "pointerMove", "x": at[0], "y": at[1]}, {"type": "pause", "duration": 200},
                            {"type": "pointerDown", "button": 2}, {"type": "pause", "duration": 80},
                            {"type": "pointerUp", "button": 2}])
    entries = c.wait_for("Light: the message's context menu", lambda: (lambda seen: seen if {"reply", "copy"} <= seen
                         else None)({w for w, _, _ in c.words((RAIL + SIDE, TITLE_BAR, BOX[2], BOX[3]), dark=False)}),
                         10)
    save(shots, "light-menu", c.grab())
    kde.keys(("Down", ESCAPE), ("Up", ESCAPE))
    c.wait_for("the menu closed", lambda: "reply" not in {
        w for w, _, _ in c.words((RAIL + SIDE, TITLE_BAR, BOX[2], BOX[3]), dark=False)}, 10)
    # The status menu, over the user panel.
    tap(kde, 140, BOX[3] - 30)
    c.wait_for("Light: the status menu", lambda: {"idle", "invisible"} <= {
        w for w, _, _ in c.words((0, BOX[3] - 520, RAIL + SIDE + 120, BOX[3] - 60), dark=False)}, 10)
    save(shots, "light-status", c.grab())
    kde.keys(("Down", ESCAPE), ("Up", ESCAPE))
    time.sleep(.6)
    c.park()
    menu = [w for w in ("reply", "forward", "copy", "unread", "report") if w in entries]
    print(f"Light: the hover toolbar, the context menu ({', '.join(menu)}, …) and the status menu "
          "read", flush=True)


def check_contrast(c, im):
    """Light's message text and muted text against the chat: the darkest
    pixel of an OCR'd word is its text colour."""
    bg = rgb(THEMES["light"][2])
    boxes = {}
    x0, y0, x1, y1 = c.feed()
    import io
    import subprocess as sp
    crop = im.crop((x0, y0, x1, y1))
    buf = io.BytesIO()
    crop.resize((crop.width * 2, crop.height * 2)).save(buf, "PNG")
    tsv = sp.run(["tesseract", "stdin", "stdout", "--psm", "11", "tsv"], input=buf.getvalue(),
                 capture_output=True, check=True).stdout.decode()
    for line in tsv.splitlines():
        s = line.split("\t")
        if len(s) == 12 and s[0] == "5" and clean(s[11]):
            left, top, w, h = (int(v) // 2 for v in s[6:10])
            boxes.setdefault(clean(s[11]), (x0 + left, y0 + top, x0 + left + w, y0 + top + h))
    for word, what in (("zephyr", "body text"), ("today", "muted text (timestamp)")):
        assert word in boxes, f"Light: no {word!r} in lounge: {sorted(boxes)}"
        pixels = list(im.crop(boxes[word]).get_flattened_data())
        text = min(pixels, key=luminance)
        ratio = contrast(text, bg)
        assert ratio >= 4.5, f"Light {what}: #{'%02x%02x%02x' % text} on white is {ratio:.2f}:1"
        print(f"Light {what}: #{'%02x%02x%02x' % text} on the chat's white, {ratio:.1f}:1", flush=True)


def compare(shots, world, base, new):
    """Dark unchanged: NEW's screenshots against BASE's, pixel for pixel."""
    for binary in (base, new):
        assert binary.is_file(), binary
    taken = {}

    def run(label):
        c.open_lounge()
        c.park()
        out = {"lounge": c.grab()}
        # A hovered message: its row and its toolbar.
        at = next(((x, y) for w, x, y in c.words(c.feed()) if w == "second"), None)
        assert at, "no 'Second' in lounge"
        kde.actions("pointer", [{"type": "pointerMove", "x": at[0], "y": at[1]}])
        time.sleep(1.2)
        out["hover"] = c.grab()
        # Its context menu.
        kde.actions("pointer", [{"type": "pointerDown", "button": 2}, {"type": "pause", "duration": 80},
                                {"type": "pointerUp", "button": 2}])
        time.sleep(1.2)
        out["menu"] = c.grab()
        kde.keys(("Down", ESCAPE), ("Up", ESCAPE))
        # A header control's tooltip.
        c.park()
        kde.actions("pointer", [{"type": "pointerMove", "x": 700, "y": TITLE_BAR + 23}])
        time.sleep(1.5)
        out["tooltip"] = c.grab()
        # The status menu, over the user panel.
        tap(kde, 140, BOX[3] - 30)
        time.sleep(1.2)
        c.park()
        out["status"] = c.grab()
        kde.keys(("Down", ESCAPE), ("Up", ESCAPE))
        time.sleep(.6)
        # Settings pages (Appearance gained the theme picker).
        for page, ready in (("notifications", "notify-all"), ("privacy", "read-receipts"),
                            ("keybinds", "ptt-key")):
            c.page(page, ready)
            c.park()
            out[page] = c.grab()
        c.close()
        c.park()
        for name, im in out.items():
            save(shots, f"compare-{label}-{name}", im)
        return out

    with session(world, base) as (kde, c):
        run("warmup")
        c.restart(new)
        taken["new"] = run("new")
        c.restart(base)
        taken["base"] = run("base")
    same = []
    for name, im in taken["new"].items():
        diff = ImageChops.difference(im, taken["base"][name])
        box = diff.getbbox()
        if box:
            n = sum(1 for p in diff.get_flattened_data() if p != (0, 0, 0))
            save(shots, f"compare-diff-{name}", diff.point(lambda v: 255 if v else 0))
            raise AssertionError(f"{name}: {n} pixels differ, within {box}")
        same.append(name)
    print(f"PASS: {new} draws {', '.join(same)} pixel for pixel as {base}", flush=True)


def web(shots, world):
    """The browser build: Light picked on Appearance applies at once, is kept
    in the page's localStorage, and comes back after a reload."""
    import functools
    import io
    import threading
    from http.server import ThreadingHTTPServer
    from playwright.sync_api import sync_playwright
    from qa_matrix_sdk_web import NOTIFICATIONS, VIEWPORT, Quiet, field, title, wait_for, words
    dist = ROOT / "rust-client/web/dist"
    assert (dist / "index.html").is_file(), "bash scripts/rust-web.sh first"
    chromium = os.environ.get("CHROMIUM") or shutil.which("chromium")
    assert chromium, "Set CHROMIUM or install chromium"
    fixture = world["fixture"]
    w, h = VIEWPORT["width"], VIEWPORT["height"]

    def grab(page):
        return Image.open(io.BytesIO(page.screenshot())).convert("RGB")

    def backgrounds(page):
        im = grab(page)

        def common(rect):
            return max(im.crop(rect).getcolors(1 << 16))[1]
        return (common((4, h - 200, 68, h - 140)), common((RAIL + 20, h - 200, RAIL + SIDE - 20, h - 160)),
                common((w - 140, 120, w - 30, 180)))

    def tap_word(page, word, rect=(0, 0, w, h)):
        at = wait_for(f"{word!r} on the page", lambda: next(
            ((x, y) for t, x, y in words(page) if t == word and rect[0] <= x < rect[2] and rect[1] <= y < rect[3]),
            None))
        page.mouse.click(*at)

    with contextlib.ExitStack() as stack:
        server = ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=str(dist)))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        stack.callback(server.shutdown)
        pw = stack.enter_context(sync_playwright())
        browser = pw.chromium.launch(executable_path=chromium, args=["--disable-dev-shm-usage"])
        stack.callback(browser.close)
        context = browser.new_context(viewport=VIEWPORT)
        context.add_init_script(NOTIFICATIONS)
        page = context.new_page()
        page.goto(f"http://127.0.0.1:{server.server_address[1]}/", wait_until="commit")
        try:
            title(page, "Preview", 90)
            page.mouse.click(1095, 73)  # Account
            title(page, "Account")
            for caption, value in [("HOMESERVER", "server"), ("USERNAME", "username"), ("PASSWORD", "password")]:
                page.mouse.click(*field(page, caption))
                page.keyboard.type(fixture[value], delay=6)
            page.keyboard.press("Enter")
            secret = page.get_by_label("Recovery key or passphrase")
            secret.fill(fixture["key"], timeout=90000)
            secret.press("Enter")
            page.wait_for_function("!document.title.includes('Account')", timeout=90000)
            wait_for("lounge in the sidebar", lambda: any(t == "lounge" for t, x, _ in words(page) if x < RAIL + SIDE),
                     60)
            dark = backgrounds(page)
            assert dark == tuple(map(rgb, THEMES["dark"])), f"the browser starts in {dark}"
            save(shots, "web-dark", grab(page))
            page.mouse.click(288, h - 29)  # User Settings: the gear at the user panel's end
            tap_word(page, "appearance", (0, 0, 400, h))
            tap_word(page, "light", (400, 0, w, 400))
            wait_for("Light in localStorage", lambda: '"theme":"light"' in (page.evaluate(
                "localStorage.getItem('untethered:settings:v1')") or "").replace(" ", ""), 10)
            save(shots, "web-light-appearance", grab(page))
            page.keyboard.press("Escape")
            light = wait_for("the room list in Light", lambda: (lambda got: got if got == tuple(
                map(rgb, THEMES["light"])) else None)(backgrounds(page)), 10)
            save(shots, "web-light", grab(page))
            print(f"Browser: Light picked on Appearance applied at once (rail, sidebar, chat "
                  f"{' '.join('#%02x%02x%02x' % x for x in light)}) and is in localStorage", flush=True)
            page.reload(wait_until="commit")
            page.wait_for_function("document.title.includes('Untethered') && !document.title.includes('Account')",
                                   timeout=90000)
            wait_for("lounge after the reload", lambda: any(t == "lounge" for t, x, _ in words(page) if x < RAIL + SIDE),
                     60)
            again = backgrounds(page)
            assert again == tuple(map(rgb, THEMES["light"])), f"after a reload: {again}"
            save(shots, "web-reloaded", grab(page))
            print("Browser: reloaded, still Light", flush=True)
        except Exception:
            save(shots, "web-failure", grab(page))
            raise
    print("PASS: the browser build applies a theme from Appearance at once and keeps it in localStorage across a "
          "reload", flush=True)


if __name__ == "__main__":
    main()
