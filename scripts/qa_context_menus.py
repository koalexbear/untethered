"""Right-click menus (ROADMAP M4) in the native client on a private KWin output.

A second account writes in the room over the client-server API, so the menus
are checked on someone else's message as well as your own. The fixture checks
which entries each menu offers by sender and by power level, that Copy
Message Link and Copy Text reach the clipboard, that Mark as Read and Leave
reach the homeserver (Leave only after its confirmation), and that Shift+F10,
the arrow keys, Enter, Escape and a click outside the menu work.
The composer must also paste copied text and cut its selection through its own menu.

Then the media viewer: two pictures and a video in the room, whose menus over
the viewer offer the media entries (Forward, Copy Image, Save, Copy Message
Link) about the shown item only: on the picture itself, not beside it; Escape
and a click outside close the menu and leave the viewer up; Copy Message
Link and Copy Image reach the clipboard for the item shown at the time; the
video keeps playing under its menu; Forward closes the viewer and opens its
picker.

    uv run --python 3.13 --with matrix-synapse --with requests --with websocket-client \\
      --with playwright --with pillow python scripts/test-media-interop.py --context-menus

Needs the debug client (it seeds the account), KWin, KDE inputsynth
(KWIN_INPUTSYNTH), Spectacle, kdotool, wl-paste and Tesseract. The menus are
driven in a release build when one exists, since winit panics under inputsynth
in debug builds; UNTETHERED_QA_UI_CLIENT picks another binary.
"""
import io
import os
import secrets
import subprocess as sp
import time
from contextlib import ExitStack
from pathlib import Path
from urllib.parse import quote

from PIL import Image, ImageChops

from qa_kwin import KWin
from qa_native_paste import wait_for
from qa_ui import CHAT_X, clean, read

TITLE_BAR = 28  # KWin's decoration above the 1180×960 window's content.
WIDTH, HEIGHT = 1180, 960
SHIFT, F10, DOWN, ENTER, ESCAPE = "", "", "", "", ""
LEFT, RIGHT = "\ue012", "\ue014"
# The viewer's pictures, in colours the dark viewer and the client never have.
MAGENTA, TEAL, LIME = (225, 30, 190), (30, 200, 180), (170, 230, 40)
# The viewer's stage: between its arrows, below its header, above the strip.
STAGE = (80, TITLE_BAR + 70, WIDTH - 80, HEIGHT - 120)
# The middle of the viewer's header: its backdrop, where a click closes it.
BACKDROP = (WIDTH // 2, TITLE_BAR + 32)


def test(tmp, hs, root, backend, seed, http):
    native, hdr = seed(tmp, hs, encrypted=False)
    me = http("GET", hs + "/_matrix/client/v3/account/whoami", headers=hdr).json()["user_id"]
    # The other person only writes plain messages, so needs no client of its own.
    # Letters OCR can't confuse with digits (1/l/i, 0/o, 5/s).
    peer_name = "peer" + "".join(secrets.choice("acdefhkmnprtuvwxyz") for _ in range(5))
    auth = http("POST", hs + "/_matrix/client/v3/register", json={
        "auth": {"type": "m.login.dummy"}, "username": peer_name,
        "password": secrets.token_urlsafe(24)}).json()
    ph = {"Authorization": "Bearer " + auth["access_token"]}
    peer = auth["user_id"]

    def api(room):
        return hs + "/_matrix/client/v3/rooms/" + quote(room, safe="")

    def send(headers, room, body):
        return http("PUT", api(room) + "/send/m.room.message/" + secrets.token_hex(8), headers=headers,
                    json={"msgtype": "m.text", "body": body}).json()["event_id"]

    room = native["room"]
    side = http("POST", hs + "/_matrix/client/v3/createRoom", headers=hdr,
                json={"name": "side-room", "preset": "private_chat"}).json()["room_id"]
    for r in (room, side):
        http("POST", api(r) + "/invite", headers=hdr, json={"user_id": peer})
        http("POST", api(r) + "/join", headers=ph, json={})
    send(hdr, side, "Side room opened")
    send(hdr, room, "Sunflower from me")
    theirs = send(ph, room, "Orchid from peer")

    release = root / "rust-client/target/release/untethered-iced"
    ui_client = os.environ.get("UNTETHERED_QA_UI_CLIENT") or (str(release) if release.is_file() else None)
    if ui_client:
        os.environ["UNTETHERED_QA_CLIENT"] = ui_client
    with ExitStack() as stack:
        kde = KWin(stack, tmp, root, backend)
        win = wait_for("client window", lambda: kde.window("Untethered"), 45)
        kde.position(win, 0, 0, WIDTH, HEIGHT)

        def words():
            im = kde.capture().crop((0, 0, WIDTH, HEIGHT))
            return [(clean(w), x, y) for w, x, y in read(im, origin=(0, TITLE_BAR), sidebar=True)]

        def find(label, where=lambda x, y: x > CHAT_X, timeout=25):
            def hit():
                return next(((x, y) for w, x, y in words() if w == label and where(x, y)), None)
            try:
                return wait_for(label, hit, timeout)
            except RuntimeError:
                print("Visible words:", [w for w, _, _ in words()], flush=True)
                raise

        def sidebar(x, y):
            return 72 < x < CHAT_X

        def steady(label):
            """Where `label` is once two readings in a row agree: the menus
            are opened where words were, so they mustn't still be moving."""
            last = []

            def same():
                now = find(label)
                hit = now if last and last[-1] == now else None
                last.append(now)
                return hit
            return wait_for(label + " in one place", same, 20)

        def marker(r):
            try:
                return http("GET", hs + f"/_matrix/client/v3/user/{quote(me)}/rooms/{quote(r, safe='')}"
                            "/account_data/m.fully_read", headers=hdr).json().get("event_id")
            except Exception:  # Not set yet: the fixture's http raises on 404.
                return None

        def press(button, x, y):
            kde.actions("pointer", [{"type": "pointerMove", "x": x, "y": y}, {"type": "pause", "duration": 120},
                                    {"type": "pointerDown", "button": button}, {"type": "pause", "duration": 80},
                                    {"type": "pointerUp", "button": button}])

        def hover(x, y):
            kde.actions("pointer", [{"type": "pointerMove", "x": x, "y": y}])
            time.sleep(.4)

        def near(pos):
            # A menu opens at the pointer (to its left near the right edge) and
            # moves up to fit: its words are in a 230 px column around there.
            x, y = pos
            left = x - 232 if x > WIDTH - 240 else x - 4
            return {w: (wx, wy) for w, wx, wy in words() if left <= wx <= left + 236 and y - 340 <= wy <= y + 340}

        def menu(pos, want, absent=(), what="menu"):
            # inputsynth sometimes drops an event (see the live-testing notes),
            # so a right click that shows nothing is tried again; a menu that
            # never opens still fails.
            for attempt in range(3):
                press(2, *pos)
                try:
                    shown = wait_for(what, lambda: (ws := near(pos)) and set(want) <= set(ws) and ws, 6)
                    break
                except RuntimeError:
                    if attempt == 2:
                        print("Words near", pos, sorted(near(pos)), flush=True)
                        raise
                    print(f"No {what} after a right click; trying again.", flush=True)
            unexpected = set(absent) & set(shown)
            assert not unexpected, f"{what} offers {unexpected}"
            return shown

        def closed(pos, word):
            wait_for("menu closed", lambda: word not in near(pos), 10)

        def author(line):
            """Where the author's name is on the header above message `line`:
            the header's first word, left of any role badge and its time (OCR
            misreads the small grey "Today at" too often to look for it)."""
            def hit():
                header = [(x, y) for w, x, y in words()
                          if CHAT_X + 64 < x < line[0] + 400 and line[1] - 40 <= y <= line[1] - 12]
                return min(header) if header else None
            return wait_for("author above " + str(line), hit, 15)

        def clipboard():
            return sp.run(["wl-paste", "--no-newline"], env=kde.env, capture_output=True, text=True,
                          timeout=5).stdout

        if not kde.window("media-proof"):
            press(0, *find("media-proof", sidebar))
        wait_for("media-proof open", lambda: kde.window("media-proof"), 20)
        # The peer's message is unread, under a "new messages" divider until
        # the client marks the room read, which moves m.fully_read and takes
        # the divider away: the message moves up then. Take the positions
        # after that, once they hold still.
        wait_for("media-proof marked read", lambda: marker(room) == theirs, 30)
        orchid = steady("orchid")
        sunflower = steady("sunflower")
        # Unread from here on: the client has the side room open neither now nor later.
        tulip = send(ph, side, "Tulip waiting")

        # Someone else's message: everything the toolbar offers but Edit, plus Report.
        other = ("reaction", "reply", "text", "unread", "link", "report")
        shown = menu(orchid, other, ("edit",), "menu on the peer's message")
        press(0, *shown["link"])
        closed(orchid, "report")
        link = wait_for("message link on the clipboard", lambda: "matrix.to" in (c := clipboard()) and c, 10)
        assert link == f"https://matrix.to/#/{room}/{theirs}?via=test.invalid", link
        print("Copy Message Link:", link, flush=True)

        # Your own message: Edit, no Report; Copy Text copies the plain body.
        shown = menu(sunflower, ("reaction", "reply", "edit", "text", "link"), ("report",),
                     "menu on your own message")
        press(0, *shown["text"])
        wait_for("message text on the clipboard", lambda: clipboard() == "Sunflower from me", 10)

        field = (CHAT_X + 200, HEIGHT - 52)

        def edit(command):
            shown = menu(field, (command,), what="composer edit menu")
            press(0, *shown[command])
            closed(field, "paste")

        edit("paste")
        find("sunflower", lambda x, y: x > CHAT_X and y > HEIGHT - 85)
        edit("select")
        sp.run(["wl-copy", "--clear"], env=kde.env, check=True, timeout=5)
        edit("cut")
        wait_for("cut draft on the clipboard", lambda: clipboard() == "Sunflower from me", 10)
        assert not any(w == "sunflower" and y > HEIGHT - 85 for w, _, y in words())

        kde.keys(("Down", "\ue009"), ("Down", "k"), ("Up", "k"), ("Up", "\ue009"))
        search = (WIDTH // 2, TITLE_BAR + 160)
        shown = menu(search, ("paste",), what="switcher field menu")
        press(0, *shown["paste"])
        find("sunflower", lambda x, y: abs(y - search[1]) < 22)
        menu(search, ("paste",))
        kde.keys(("Down", ESCAPE), ("Up", ESCAPE))
        closed(search, "paste")
        find("sunflower", lambda x, y: abs(y - search[1]) < 22)
        kde.keys(("Down", ESCAPE), ("Up", ESCAPE))

        # Escape and an outside click close the menu without doing anything else.
        menu(orchid, other)
        kde.keys(("Down", ESCAPE), ("Up", ESCAPE))
        closed(orchid, "report")
        menu(orchid, other)
        press(0, WIDTH // 2, TITLE_BAR + 200)
        closed(orchid, "report")
        assert "replying" not in {w for w, _, _ in words()}

        # People: Kick and Ban only over someone with less power, never yourself.
        shown = menu(author(orchid), ("profile", "mention", "kick", "ban", "copy", "id"), (),
                     "menu on the peer's name")
        press(0, *shown["mention"])
        # The composer was empty. OCR drops the @ and misreads some letters
        # of the random name, so its start is enough.
        wait_for("mention in the composer", lambda: any(
            w.startswith("pee") and len(w) >= 7 and x > CHAT_X and y > HEIGHT - 140 for w, x, y in words()), 10)
        # Your own picture, left of your name.
        name = author(sunflower)
        menu((CHAT_X + 36, name[1] + 12), ("profile", "mention", "copy"), ("kick", "ban"),
             "menu on your own picture")
        kde.keys(("Down", ESCAPE), ("Up", ESCAPE))
        print("Peer's menu offers Kick and Ban to the room's creator; your own menu doesn't.", flush=True)

        # The keyboard: Shift+F10 over a message, then Down and Enter on Reply.
        hover(*orchid)
        kde.keys(("Down", SHIFT), ("Down", F10), ("Up", F10), ("Up", SHIFT))
        wait_for("keyboard-opened menu", lambda: {"reaction", "reply"} <= set(near(orchid)), 10)
        kde.keys(("Down", DOWN), ("Up", DOWN), ("Down", ENTER), ("Up", ENTER))
        find("replying", lambda x, y: x > CHAT_X and y > HEIGHT - 200)
        print("Shift+F10, Down and Enter chose Reply.", flush=True)

        # A channel in the sidebar: Mark as Read reaches the homeserver.
        channel = find("side-room", sidebar)
        shown = menu(channel, ("mark", "read", "copy", "link", "leave"), (), "menu on a channel")
        press(0, *shown["mark"])

        try:
            wait_for("side room marked read on the homeserver", lambda: marker(side) == tulip, 15)
        except RuntimeError:
            raise RuntimeError("Mark as Read did not move m.fully_read to the newest event")
        print("Mark as Read moved m.fully_read in an unopened room to", tulip, flush=True)

        # Leave asks first: Cancel keeps the membership, Leave ends it.
        def membership():
            try:
                return http("GET", api(side) + f"/state/m.room.member/{quote(me)}", headers=hdr).json()["membership"]
            except Exception as e:  # The fixture's http raises on any error status.
                if getattr(getattr(e, "response", None), "status_code", None) == 403:
                    return "leave"
                raise

        def button(label):
            # The dialog's title also says Leave; its buttons are lowest.
            hits = [(x, y) for w, x, y in words() if w == label and x > CHAT_X]
            return max(hits, key=lambda p: p[1]) if hits else None
        for choice in ("cancel", "leave"):
            shown = menu(channel, ("leave",), (), "menu on a channel")
            press(0, *shown["leave"])
            find("rejoining", lambda x, y: True)
            press(0, *wait_for(choice + " button", lambda: button(choice), 10))
            wait_for("dialog closed", lambda: "rejoining" not in {w for w, _, _ in words()}, 10)
            if choice == "cancel":
                time.sleep(1.5)
                assert membership() == "join", "Cancel left the room"
        wait_for("left on the homeserver", lambda: membership() == "leave", 15)
        wait_for("side room gone from the sidebar",
                 lambda: not any(w == "side-room" and sidebar(x, y) for w, x, y in words()), 15)
        print("Leave Channel: Cancel kept the membership; Leave ended it and the room left the sidebar.",
              flush=True)

        # The media viewer: the media entries of the same menu, over it, about
        # what it shows. Sent after everything above, which they'd move.
        def upload(data, name, mime):
            return http("POST", hs + f"/_matrix/media/v3/upload?filename={name}",
                        headers={**hdr, "Content-Type": mime}, data=data).json()["content_uri"]

        def send_media(kind, name, data, mime, info):
            return http("PUT", api(room) + "/send/m.room.message/" + secrets.token_hex(8), headers=hdr, json={
                "msgtype": kind, "body": name, "url": upload(data, name, mime),
                "info": {"mimetype": mime, "size": len(data), **info}}).json()["event_id"]

        def png(im):
            buf = io.BytesIO()
            im.save(buf, "PNG")
            return buf.getvalue()
        split = Image.new("RGB", (1200, 800), MAGENTA)
        split.paste(TEAL, (600, 0, 1200, 800))
        send_media("m.image", "split.png", png(split), "image/png", {"w": 1200, "h": 800})
        plain = send_media("m.image", "plain.png", png(Image.new("RGB", (1200, 800), LIME)), "image/png",
                           {"w": 1200, "h": 800})
        # Twenty seconds of scrolling colour bars: still playing throughout.
        clip = Path(tmp) / "clip.mp4"
        sp.run(["gst-launch-1.0", "-q", "videotestsrc", "num-buffers=600", "pattern=smpte", "horizontal-speed=8",
                "!", "video/x-raw,width=640,height=360,framerate=30/1", "!", "videoconvert", "!", "openh264enc",
                "!", "h264parse", "!", "mp4mux", "!", "filesink", f"location={clip}"],
               check=True, capture_output=True, timeout=120)
        poster = io.BytesIO()
        Image.new("RGB", (640, 360), (40, 80, 220)).save(poster, "JPEG")
        send_media("m.video", "clip.mp4", clip.read_bytes(), "video/mp4", {
            "w": 640, "h": 360, "duration": 20000,
            "thumbnail_url": upload(poster.getvalue(), "poster.jpg", "image/jpeg"),
            "thumbnail_info": {"w": 640, "h": 360, "mimetype": "image/jpeg", "size": len(poster.getvalue())}})

        def box(colour, area):
            """The bounding box of `colour` within `area` of the screen, if much of it shows."""
            im = kde.capture().crop(area).convert("RGB")
            px, xs, ys = im.load(), [], []
            for y in range(0, im.height, 4):
                for x in range(0, im.width, 4):
                    if all(abs(a - b) < 40 for a, b in zip(px[x, y], colour)):
                        xs.append(x)
                        ys.append(y)
            if len(xs) < 50:
                return None
            return area[0] + min(xs), area[1] + min(ys), area[0] + max(xs), area[1] + max(ys)

        def middle(b):
            return (b[0] + b[2]) // 2, (b[1] + b[3]) // 2

        def shot(name):
            """Keep a screenshot with KWin's when KWIN_QA_DEBUG names a directory."""
            if os.environ.get("KWIN_QA_DEBUG"):
                kde.capture().crop((0, 0, WIDTH, HEIGHT)).save(Path(os.environ["KWIN_QA_DEBUG"]) / f"{name}.png")

        def caption():
            """The viewer's caption along the bottom: the item's name, "N of M", a note."""
            return {w for w, _, y in words() if y > HEIGHT - 80}

        def showing(name):
            return name in caption()

        def row(pos, first, second):
            """Where the menu row reading `first second` (as "copy image") starts."""
            x, y = pos
            left = x - 232 if x > WIDTH - 240 else x - 4
            ws = [(w, wx, wy) for w, wx, wy in words() if left <= wx <= left + 236 and y - 340 <= wy <= y + 340]
            return next(((wx, wy) for w, wx, wy in ws if w == first and any(
                v == second and abs(vy - wy) <= 6 and vx > wx for v, vx, vy in ws)), None)

        def moving(area):
            """Where `area` changes within half a second (a video playing), if it does."""
            a = kde.capture().crop(area).convert("RGB")
            time.sleep(.5)
            b = kde.capture().crop(area).convert("RGB")
            hit = ImageChops.difference(a, b).convert("L").point(lambda v: 255 if v > 40 else 0).getbbox()
            return hit and (area[0] + hit[0], area[1] + hit[1], area[0] + hit[2], area[1] + hit[3])

        def copied_split():
            """split.png's original on the clipboard, as another app reads it."""
            out = sp.run(["wl-paste", "--no-newline", "--type", "image/png"], env=kde.env, capture_output=True,
                         timeout=10)
            if out.returncode != 0 or not out.stdout:
                return False
            got = Image.open(io.BytesIO(out.stdout)).convert("RGB")
            return got.size == (1200, 800) and all(
                all(abs(a - b) < 40 for a, b in zip(got.getpixel(p), c)) for p, c in (((100, 400), MAGENTA),
                                                                                    ((1100, 400), TEAL)))

        media = ("forward", "copy", "save", "message", "link")
        timeline_only = ("reply", "reaction", "edit", "report", "delete", "unread", "thread")

        # The chat's own menu on a picture saves it too, as the viewer does.
        lime = wait_for("plain.png in the chat", lambda: box(LIME, (CHAT_X, TITLE_BAR, WIDTH, HEIGHT)), 60)
        menu(middle(lime), ("copy", "image", "save", "forward", "link", "reply"), (), "menu on a picture")
        kde.keys(("Down", ESCAPE), ("Up", ESCAPE))
        closed(middle(lime), "save")
        lime = wait_for("plain.png in the chat", lambda: box(LIME, (CHAT_X, TITLE_BAR, WIDTH, HEIGHT)), 10)
        press(0, *middle(lime))
        wait_for("the viewer on plain.png", lambda: showing("plain.png"), 20)
        # Without a menu, a click on the header's middle closes the viewer.
        press(0, *BACKDROP)
        wait_for("the viewer closed by its backdrop", lambda: not showing("plain.png"), 10)
        press(0, *middle(lime))
        wait_for("the viewer on plain.png", lambda: showing("plain.png"), 20)
        picture = wait_for("plain.png in the viewer", lambda: box(LIME, STAGE), 20)
        time.sleep(1)  # the original replaces the preview, at the same size
        picture = wait_for("plain.png in the viewer", lambda: box(LIME, STAGE), 10)

        # Only the picture is the item: a right click beside it opens nothing.
        beside = (middle(picture)[0], picture[1] - 14)
        assert beside[1] > STAGE[1], f"no stage above the picture at {picture}"
        press(2, *beside)
        time.sleep(1.5)
        assert "forward" not in near(beside), "a right click beside the picture opened its menu"

        shown = menu(middle(picture), media + ("image",), timeline_only, "menu on plain.png in the viewer")
        shot("viewer-picture-menu")
        press(0, *shown["link"])
        closed(middle(picture), "forward")
        link = wait_for("plain.png's link on the clipboard", lambda: plain in (c := clipboard()) and c, 10)
        assert link == f"https://matrix.to/#/{room}/{plain}?via=test.invalid", link
        assert showing("plain.png"), "Copy Message Link closed the viewer"
        print("Viewer: the picture's menu has the media entries only; Copy Message Link copied", link, flush=True)

        # Escape, and a click on the backdrop, close the menu only.
        menu(middle(picture), media)
        kde.keys(("Down", ESCAPE), ("Up", ESCAPE))
        closed(middle(picture), "forward")
        time.sleep(.5)
        assert showing("plain.png"), "Escape closed the viewer with its menu"
        menu(middle(picture), media)
        press(0, *BACKDROP)
        closed(middle(picture), "forward")
        time.sleep(.5)
        assert showing("plain.png"), "a click outside the menu closed the viewer too"
        print("Viewer: Escape and a click outside closed the menu and left the viewer up", flush=True)

        # The picture before: Copy Image copies that one, and the viewer says so.
        kde.keys(("Down", LEFT), ("Up", LEFT))
        wait_for("the viewer on split.png", lambda: showing("split.png"), 20)
        at = middle(wait_for("split.png in the viewer", lambda: box(MAGENTA, STAGE), 20))
        menu(at, media + ("image",), timeline_only, "menu on split.png in the viewer")
        sp.run(["wl-copy", "--clear"], env=kde.env, timeout=10)
        press(0, *wait_for("Copy Image in the menu", lambda: row(at, "copy", "image"), 5))
        wait_for("split.png's original on the clipboard", copied_split, 30)
        wait_for("the viewer saying it copied", lambda: "copied" in caption(), 15)
        print("Viewer: Copy Image copied the 1200×800 original of the picture shown", flush=True)

        # The video, playing: its menu (Save Video, no Copy Image) over it.
        kde.keys(("Down", RIGHT), ("Up", RIGHT))
        wait_for("the viewer on plain.png", lambda: showing("plain.png"), 20)
        kde.keys(("Down", RIGHT), ("Up", RIGHT))
        wait_for("the viewer on clip.mp4", lambda: showing("clip.mp4"), 20)
        frame = wait_for("the video playing", lambda: (b := moving(STAGE)) and b[2] - b[0] > 300 and b, 60)
        at = (frame[0] + 60, frame[1] + 40)
        menu(at, ("forward", "save", "video", "message", "link"), ("image",) + timeline_only,
             "menu on the playing video")
        shot("viewer-video-menu")
        beside_menu = (frame[0] + 330, frame[1] + 10, frame[0] + 630, frame[1] + 300)
        assert moving(beside_menu), "the video stopped under its menu"
        kde.keys(("Down", ESCAPE), ("Up", ESCAPE))
        closed(at, "forward")
        time.sleep(.5)
        assert showing("clip.mp4"), "Escape closed the viewer with the video's menu"
        assert moving(beside_menu), "the video stopped when its menu closed"
        print("Viewer: the playing video's menu offers Save Video; the video played on under it", flush=True)

        # Forward: the viewer closes and the picker opens over the room.
        shown = menu(at, ("forward",), (), "menu on the playing video")
        press(0, *shown["forward"])
        find("select", lambda x, y: True)  # "Select where you want to share this message."
        shot("viewer-forward")
        assert not showing("clip.mp4"), "the viewer is still up over the forward picker"
        kde.keys(("Down", ESCAPE), ("Up", ESCAPE))
        wait_for("forward picker closed", lambda: "select" not in {w for w, _, _ in words()}, 10)
        print("Viewer: Forward closed the viewer and opened its picker", flush=True)
    print("PASS right-click menus", flush=True)


if __name__ == "__main__":
    raise SystemExit("Run through scripts/test-media-interop.py --context-menus")
