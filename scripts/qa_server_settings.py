"""Server settings (ROADMAP C1), live against a disposable Synapse.

Build the debug client (it seeds the profile) and the release client (it
runs the UI). From the checkout:
  uv run --python 3.13 --with matrix-synapse --with requests --with websocket-client \
    --with playwright --with pillow python scripts/qa_server_settings.py

The test account owns a space, Workshop (topic "Making things"), with the
channels general (topic "Chatter"), random and crafts, and no image pack;
Enzo is a member, and Bo, a second Untethered account, is in general and
random. crafts has a yellow :duck: under the unstable name Cinny writes
(`im.ponies.room_emotes`) and is never opened. Enzo owns a second space,
Library, where the test account is an ordinary member; it has a pack with a
cyan :leaf:, and its channel reading-room a pink :book: of its own. The
release client in a private KWin session (as qa_kwin.py needs) opens Server
Settings from Workshop's server menu and must:
- save a new name and topic, an icon and a banner picked in KDE's file
  dialog: Enzo reads them over the client-server API (the banner under
  Untethered's own `io.github.koalexbear.untethered.banner`), the uploads
  byte for byte, and the banner shows over the channel list. The banner is
  wider than its boxes (8:3 in 16:9), so it's cropped to them: neither its
  preview nor the channel list's header spills past its box, on the
  tiny-skia renderer too (`--tiny-skia`);
- rename general and change its topic from the Channels tab;
- create the space's emoji pack, upload :blobwave: (green) into it, read its
  full name at normal and minimum window width, and find it in the emoji
  picker; offer it as a sticker too; rename it :wave: and check the picker
  tooltip and `:` autocomplete;
  delete it, and find the picker without it, each change read back from the
  pack's state event;
- count crafts' :duck: on its Channels card before crafts was ever opened
  (unstable packs are read at sync, not when a room's history opens);
- open general's (by then lobby's) own pack from its Channels card, create
  it and upload a purple :gear:, written to the channel's
  `m.room.image_pack`: the picker offers it in lobby and not in random, here
  and in Bo's client (a second KWin session);
- show Library's settings read-only: no upload buttons, no fields, its name
  unchanged after typing at it, and reading-room's pack without controls.
--shots DIR keeps the screenshots; UNTETHERED_QA_UI_CLIENT runs another
client build; --tiny-skia runs the client on Iced's software renderer
(ICED_BACKEND).
"""
import argparse
import contextlib
import io
import os
from pathlib import Path
import secrets
import shutil
import sys
import tempfile
import time
from urllib.parse import quote

from PIL import Image
import requests

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from qa_matrix_sdk import SERVER_NAME, http, register  # noqa: E402
from qa_media_previews import homeserver, interop, tap  # noqa: E402
from qa_ui import Ui, clean, read  # noqa: E402

WINDOW = (0, 0, 1180, 900)
TITLE_BAR = 28
SIDEBAR = (72, 40, 330, 840)
RAIL_X = 36
FIRST_SPACE = 186
RAIL_STEP = 56
# Server Settings: the tabs left of this, the page right of it.
NAV = (0, 40, 400, 900)
PAGE = (400, 40, 1180, 900)
ENTER, CONTROL, ESCAPE, BACKSPACE = "", "", "", ""
GREEN = (40, 220, 60)
ORANGE = (250, 140, 20)
BLUE = (30, 90, 230)
CYAN = (20, 220, 230)
YELLOW = (240, 220, 30)
PURPLE = (150, 50, 230)
PINK = (250, 110, 170)
ICON_GREY = (181, 186, 193)
BANNER_EVENT = "io.github.koalexbear.untethered.banner"


def near(pixel, colour, slack=40):
    return all(abs(a - b) < slack for a, b in zip(pixel[:3], colour))


def png(colour, w, h):
    out = io.BytesIO()
    Image.new("RGB", (w, h), colour).save(out, "PNG")
    return out.getvalue()


def main():
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("--shots", type=Path)
    args.add_argument("--tiny-skia", action="store_true", help="run the client on the tiny-skia renderer")
    args = args.parse_args()
    os.umask(0o077)
    tmp = Path(tempfile.mkdtemp(prefix="untethered-settings-"))
    synapse = None
    try:
        synapse, hs = homeserver(tmp)
        _, hdr = interop().seed(tmp, hs, encrypted=False)
        me = http("GET", hs + "/_matrix/client/v3/account/whoami", headers=hdr).json()["user_id"]
        enzo, _, enzo_hdr = register(hs, "enzo" + secrets.token_hex(3))
        # Bo: a second account on its own client profile.
        (tmp / "bo").mkdir()
        _, bo_hdr = interop().seed(tmp / "bo", hs, encrypted=False, room=False)
        bo = http("GET", hs + "/_matrix/client/v3/account/whoami", headers=bo_hdr).json()["user_id"]

        def create(headers, **body):
            return http("POST", hs + "/_matrix/client/v3/createRoom", headers=headers, json=body).json()["room_id"]

        def path(room):
            return f"{hs}/_matrix/client/v3/rooms/{quote(room, safe='')}"

        def put_state(headers, room, kind, key, content):
            http("PUT", f"{path(room)}/state/{kind}/{quote(key, safe='')}", headers=headers, json=content)

        def link(headers, space, child):
            put_state(headers, space, "m.space.child", child, {"via": [SERVER_NAME]})
            put_state(headers, child, "m.space.parent", space, {"via": [SERVER_NAME], "canonical": True})

        space = {"type": "m.space"}
        workshop = create(hdr, name="Workshop", topic="Making things", preset="private_chat",
                          invite=[enzo], creation_content=space)
        general = create(hdr, name="general", topic="Chatter", preset="private_chat", invite=[enzo, bo])
        random_ = create(hdr, name="random", preset="private_chat", invite=[bo])
        crafts = create(hdr, name="crafts", preset="private_chat")
        for child in (general, random_, crafts):
            link(hdr, workshop, child)
        for room in (workshop, general):
            http("POST", f"{path(room)}/join", headers=enzo_hdr, json={})
        http("POST", f"{path(workshop)}/invite", headers=hdr, json={"user_id": bo})
        for room in (workshop, general, random_):
            http("POST", f"{path(room)}/join", headers=bo_hdr, json={})
        duck = http("POST", f"{hs}/_matrix/media/v3/upload?filename=duck.png", data=png(YELLOW, 64, 64),
                    headers={**hdr, "Content-Type": "image/png"}).json()["content_uri"]
        put_state(hdr, crafts, "im.ponies.room_emotes", "", {
            "pack": {"display_name": "Crafts"}, "images": {"duck": {"url": duck}}})
        http("PUT", f"{path(general)}/send/m.room.message/hello", headers=hdr,
             json={"msgtype": "m.text", "body": "Welcome to the workshop"})

        library = create(enzo_hdr, name="Library", preset="private_chat", invite=[me], creation_content=space)
        reading = create(enzo_hdr, name="reading-room", preset="private_chat", invite=[me])
        link(enzo_hdr, library, reading)
        leaf = http("POST", f"{hs}/_matrix/media/v3/upload?filename=leaf.png", data=png(CYAN, 64, 64),
                    headers={**enzo_hdr, "Content-Type": "image/png"}).json()["content_uri"]
        put_state(enzo_hdr, library, "m.room.image_pack", "", {
            "pack": {"display_name": "Library emoji"}, "images": {"leaf": {"url": leaf}}})
        book = http("POST", f"{hs}/_matrix/media/v3/upload?filename=book.png", data=png(PINK, 64, 64),
                    headers={**enzo_hdr, "Content-Type": "image/png"}).json()["content_uri"]
        put_state(enzo_hdr, reading, "m.room.image_pack", "", {
            "pack": {"display_name": "Reading"}, "images": {"book": {"url": book}}})
        for room in (library, reading):
            http("POST", f"{path(room)}/join", headers=hdr, json={})

        def state(room, kind, key=""):
            """A state event's content as Enzo, another member, reads it."""
            r = requests.get(f"{path(room)}/state/{kind}/{quote(key, safe='')}",
                                           headers=enzo_hdr, timeout=10)
            return r.json() if r.status_code == 200 else None

        def media(mxc):
            server, media_id = mxc.removeprefix("mxc://").split("/", 1)
            return http("GET", f"{hs}/_matrix/client/v1/media/download/{server}/{media_id}",
                        headers=enzo_hdr).content

        files = tmp / "files"
        files.mkdir()
        pictures = {
            "icon": (files / "icon.png", png(ORANGE, 256, 256)),
            # Wider than the 16:9 boxes it covers.
            "banner": (files / "banner.png", png(BLUE, 960, 360)),
            "blobwave": (files / "blobwave.png", png(GREEN, 64, 64)),
            "gear": (files / "gear.png", png(PURPLE, 64, 64)),
        }
        for file, data in pictures.values():
            file.write_bytes(data)
        print(f"Synapse at {hs}: {me} owns Workshop (general, random, crafts with Cinny's :duck:; no pack) "
              f"with {enzo} and {bo}; {enzo}'s Library has :leaf:, its reading-room :book:", flush=True)
        rooms = dict(workshop=workshop, general=general, random=random_, crafts=crafts, library=library,
                     reading=reading)
        look(tmp, args.shots, rooms, state, media, pictures, args.tiny_skia)
        print("PASS: Server Settings changes a space's name, topic, icon and banner and a channel's name and "
              "topic as other members read them; makes, fills, renames and empties the emoji pack the "
              "pickers follow; edits a channel's own pack that only that channel's pickers offer, for "
              "another account too; counts a never-opened channel's Cinny pack; and shows a space this "
              "member can't change read-only", flush=True)
    finally:
        if synapse:
            synapse.terminate()
            synapse.wait(timeout=20)
        shutil.rmtree(tmp, ignore_errors=True)


def look(tmp, shots, rooms, state, media, pictures, tiny_skia=False):
    from qa_kwin import KWin
    from qa_layout import Layout
    from qa_native_paste import isolated_env, wait_for
    release = Path(os.environ.get("UNTETHERED_QA_UI_CLIENT") or ROOT / "rust-client/target/release/untethered-iced")
    assert release.is_file(), "cargo build --release first (debug builds panic under synthetic input)"
    os.environ["UNTETHERED_QA_CLIENT"] = str(release)
    ui = tmp / "ui"
    ui.mkdir()
    with contextlib.ExitStack() as stack:
        env = isolated_env(ui, None, "wayland")
        env.update(UNTETHERED_PROFILE=str(tmp / "seed"), UNTETHERED_KEYRING="off",
                   UNTETHERED_QA_LAYOUT=str(ui / "layout.json"))
        if tiny_skia:
            env.update(ICED_BACKEND="tiny-skia")
        kde = KWin(stack, ui, ROOT, None, env=env)
        client = wait_for("client window", lambda: kde.window("Untethered"), 60)
        kde.position(client, *WINDOW)
        layout = Layout(ui / "layout.json", origin=(0, TITLE_BAR))

        def grab():
            return kde.capture().crop(WINDOW).convert("RGB")

        def shot(name):
            im = grab()
            if shots:
                shots.mkdir(parents=True, exist_ok=True)
                im.save(shots / f"settings-{name}.png")
            return im

        def words(rect=WINDOW):
            """Cleaned words in `rect`, grey ones too (read at four times
            their size)."""
            x0, y0, x1, y1 = rect
            return [(clean(w), x, y) for w, x, y in read(grab(), sidebar=True, dialogs=False)
                    if x0 <= x < x1 and y0 <= y < y1]

        def exact(text, rect=WINDOW):
            return next(((x, y) for w, x, y in words(rect) if w == text), None)

        def phrase(*parts, rect=WINDOW, gap=200):
            """Where `parts` read in order on one line."""
            ws = words(rect)
            for w, x, y in ws:
                if w != parts[0]:
                    continue
                at, ok = x, True
                for part in parts[1:]:
                    nxt = [(vx, vy) for v, vx, vy in ws if v == part and abs(vy - y) < 9 and 0 < vx - at < gap]
                    if not nxt:
                        ok = False
                        break
                    at = min(nxt)[0]
                if ok:
                    return x, y
            return None

        def away():
            kde.actions("pointer", [{"type": "pointerMove", "x": 760, "y": 640}])
            time.sleep(0.4)

        def chord(*keys):
            kde.keys(*[("Down", k) for k in keys], *[("Up", k) for k in reversed(keys)])

        def blobs(colour, rect, minimum=40):
            """Centres of the patches of `colour` in `rect`, top to bottom."""
            px = grab().load()
            pts = [(x, y) for y in range(rect[1], rect[3], 2) for x in range(rect[0], rect[2], 2)
                   if near(px[x, y], colour)]
            groups = []
            for x, y in pts:
                for g in groups:
                    if abs(g[-1][0] - x) < 40 and abs(g[-1][1] - y) < 40:
                        g.append((x, y))
                        break
                else:
                    groups.append([(x, y)])
            out = [(sum(p[0] for p in g) // len(g), sum(p[1] for p in g) // len(g)) for g in groups
                   if len(g) * 4 >= minimum]
            return sorted(out, key=lambda p: p[1])

        def extent(colour, rect):
            """The box (left, top, right, bottom) the pixels of `colour` in
            `rect` take, or None."""
            px = grab().load()
            pts = [(x, y) for y in range(rect[1], rect[3]) for x in range(rect[0], rect[2]) if near(px[x, y], colour)]
            if not pts:
                return None
            xs, ys = [p[0] for p in pts], [p[1] for p in pts]
            return min(xs), min(ys), max(xs) + 1, max(ys) + 1

        def replace_text(at, value):
            """Click into a text field at `at`, select what's there, type."""
            tap(kde, *at)
            time.sleep(0.3)
            kde.select_all()
            kde.type(value)
            time.sleep(0.3)

        def open_space(*marks):
            """Tap the rail's spaces until the sidebar shows `marks`."""
            def showing():
                ws = {w for w, _, _ in words(SIDEBAR)}
                return all(m in ws for m in marks)
            for i in range(4):
                tap(kde, RAIL_X, FIRST_SPACE + i * RAIL_STEP)
                away()
                try:
                    return wait_for(f"the space with {', '.join(marks)}", showing, 8)
                except RuntimeError:
                    continue
            shot("no-space")
            raise RuntimeError(f"no space shows {marks}")

        def open_settings():
            """Server Settings from the server menu."""
            def item():
                return phrase("server", "settings", rect=(72, TITLE_BAR + 48, 330, TITLE_BAR + 320))
            if not item():
                tap(kde, 72 + 80, TITLE_BAR + 24)
            tap(kde, *wait_for("Server Settings in the server menu", item, 15))
            wait_for("the settings page", lambda: phrase("server", "overview", rect=PAGE), 15)
            away()

        def tab(name):
            tap(kde, *wait_for(f"the {name} tab", lambda: exact(name, NAV), 10))
            away()

        def close_settings():
            chord(ESCAPE)
            wait_for("the settings page closed", lambda: not exact("esc", PAGE), 10)

        def save():
            tap(kde, *wait_for("Save Changes", lambda: phrase("save", "changes", rect=PAGE), 10))
            away()

        def pick(button, title, file):
            """Press `button` (its words), pick `file` in KDE's dialog."""
            tap(kde, *wait_for(f"{' '.join(button)}", lambda: phrase(*button, rect=PAGE), 10))
            dialog = wait_for(f"the {title!r} dialog", lambda: kde.window(title), 30)
            kde.command("kdotool", "windowactivate", dialog)
            time.sleep(1)
            kde.select_all()
            kde.type(str(file))
            chord(ENTER)
            wait_for("the dialog closed", lambda: not kde.window(title), 15)
            tap(kde, *wait_for("Use original", lambda: phrase("use", "original"), 15))
            away()

        def pack():
            return (state(rooms["workshop"], "m.room.image_pack") or {}).get("images")

        open_space("general", "random")
        shot("workshop")
        toolbar = Ui(lambda: [(w, x, y) for w, x, y in words()], lambda p: kde.actions(
            "pointer", [{"type": "pointerMove", "x": p[0], "y": p[1]}]), grab,
            width=WINDOW[2], height=WINDOW[3] - TITLE_BAR, origin=(0, TITLE_BAR))

        # Overview: name, topic, icon, banner.
        open_settings()
        shot("overview")
        replace_text(wait_for("the name field", lambda: exact("workshop", PAGE), 10), "Makerspace")
        replace_text(wait_for("the topic field", lambda: exact("making", PAGE), 10), "Tools and projects")
        try:
            save()
            wait_for("the name and topic saved", lambda: (state(rooms["workshop"], "m.room.name") or {})
                     .get("name") == "Makerspace" and (state(rooms["workshop"], "m.room.topic") or {})
                     .get("topic") == "Tools and projects", 20)
        finally:
            shot("overview-saved")
        print("Matrix: Enzo reads the new name and topic from Workshop's m.room.name and m.room.topic", flush=True)

        icon_file, icon_bytes = pictures["icon"]
        pick(("upload", "image"), "Choose a server icon", icon_file)
        avatar = wait_for("the icon saved", lambda: (state(rooms["workshop"], "m.room.avatar") or {}).get("url"), 30)
        assert media(avatar) == icon_bytes, "the icon's upload differs from the picked file"
        banner_file, banner_bytes = pictures["banner"]
        pick(("upload", "banner"), "Choose a server banner", banner_file)
        banner = wait_for("the banner saved", lambda: (state(rooms["workshop"], BANNER_EVENT) or {}).get("url"), 30)
        assert media(banner) == banner_bytes, "the banner's upload differs from the picked file"
        info = state(rooms["workshop"], BANNER_EVENT)["info"]
        assert (info["w"], info["h"], info["mimetype"]) == (960, 360, "image/png"), info
        try:
            wait_for("the banner's preview", lambda: blobs(BLUE, PAGE, 400), 20)
            away()
            # Its 330 x 186 box, the picture cropped to it (it would be
            # 496 px wide uncropped).
            box = extent(BLUE, PAGE)
            assert box[2] - box[0] <= 332 and box[3] - box[1] <= 188, f"the banner's preview spills: {box}"
        finally:
            shot("overview-pictures")
        print("Matrix: the icon (m.room.avatar) and the banner (" + BANNER_EVENT + ", with its size) are "
              "the picked files byte for byte", flush=True)

        # Channels: crafts was never opened, yet its Cinny pack is known.
        tab("channels")
        try:
            wait_for("crafts' card", lambda: exact("crafts", PAGE), 10)
            wait_for("crafts' :duck: counted", lambda: phrase("emoji", "or", "sticker", rect=PAGE), 15)
        finally:
            shot("channels-crafts")
        print("UI: crafts' card counts its unstable-name :duck: before crafts was ever opened", flush=True)
        # general's name and topic.
        replace_text(wait_for("general's name field", lambda: exact("general", PAGE), 10), "lobby")
        replace_text(wait_for("general's topic field", lambda: exact("chatter", PAGE), 10), "Say hello here")
        shot("channels")
        save()
        wait_for("general renamed", lambda: (state(rooms["general"], "m.room.name") or {}).get("name") == "lobby"
                 and (state(rooms["general"], "m.room.topic") or {}).get("topic") == "Say hello here", 20)
        print("Matrix: general is now lobby, with the topic Say hello here", flush=True)
        close_settings()
        try:
            wait_for("the new names in the sidebar", lambda: exact("lobby", SIDEBAR) and exact("makerspace", WINDOW), 30)
            wait_for("the banner over the channel list", lambda: blobs(BLUE, (72, TITLE_BAR, 312, TITLE_BAR + 135), 400), 30)
            # Only the sidebar's width and the banner's height: uncropped
            # it would reach 60 px into the rail and the chat.
            box = extent(BLUE, (0, 0, 600, TITLE_BAR + 220))
            assert box[0] >= 72 and box[2] <= 314 and box[3] <= TITLE_BAR + 137, \
                f"the channel list's banner spills: {box}"
        finally:
            shot("sidebar")
        print("UI: the sidebar shows Makerspace over its blue banner, and lobby", flush=True)

        # Emoji: create the pack, upload, use as sticker, rename, delete.
        open_settings()
        tab("emoji")
        tap(kde, *wait_for("Create Emoji Pack", lambda: phrase("create", "emoji", rect=PAGE), 15))
        made = wait_for("the pack created", lambda: state(rooms["workshop"], "m.room.image_pack"), 20)
        assert made["pack"]["display_name"] == "Makerspace" and made["images"] == {}, made
        blob_file, _ = pictures["blobwave"]
        pick(("upload", "emoji"), "Upload an emoji", blob_file)
        image = wait_for(":blobwave: in the pack", lambda: (pack() or {}).get("blobwave"), 30)
        assert image["usage"] == ["emoticon"] and image["url"].startswith("mxc://"), image
        assert (image["info"]["w"], image["info"]["h"]) == (64, 64), image

        def blob_name(rect):
            # Read the name on the image's row, not the ":blobwave: added"
            # notice above it. Limit OCR to the NAME column: letters painted
            # underneath USE AS are not readable as part of the name.
            points = blobs(GREEN, rect)
            header = exact("use", rect)
            if not points or not header:
                return None
            x, y = points[0]
            return exact("blobwave", (x + 17, y - 15, header[0] - 20, y + 15))

        try:
            wait_for(":blobwave: listed", lambda: blob_name(PAGE), 20)
            kde.command("kdotool", "windowsize", client, "760", "900")
            wait_for("minimum width", lambda: "Geometry: 760x900" in
                     kde.command("kdotool", "getwindowgeometry", client).stdout, 10)
            try:
                wait_for("full :blobwave: at minimum width", lambda: blob_name((250, 40, 760, 900)), 10)
            finally:
                shot("emoji-narrow")
                kde.position(client, *WINDOW)
        finally:
            shot("emoji-uploaded")
        print("Matrix: Create Emoji Pack wrote m.room.image_pack; :blobwave: went into it as an emoticon",
              flush=True)

        def to_lobby():
            close_settings()
            tap(kde, *wait_for("lobby in the sidebar", lambda: exact("lobby", SIDEBAR), 15))
            wait_for("lobby open", lambda: exact("lobby", (330, TITLE_BAR, 900, TITLE_BAR + 48)), 15)
            time.sleep(1)

        to_lobby()
        send = toolbar.send()
        sticker_button, emoji_button = (send[0] - 46, send[1]), (send[0] - 92, send[1])
        tap(kde, *emoji_button)
        try:
            wait_for("Makerspace's emoji in the picker", lambda: exact("makerspace", (330, 200, 1180, 840))
                     and blobs(GREEN, (330, 200, 1180, 840)), 30)
        finally:
            shot("picker-blobwave")
        chord(ESCAPE)
        print("UI: the emoji picker offers :blobwave: under Makerspace", flush=True)

        open_settings()
        tab("emoji")
        row = wait_for(":blobwave:'s row", lambda: exact("blobwave", PAGE), 15)
        tap(kde, *wait_for("Both", lambda: next(((x, y) for w, x, y in words(PAGE)
                                                 if w == "both" and abs(y - row[1]) < 12), None), 10))
        wait_for(":blobwave: as both", lambda: (pack() or {}).get("blobwave", {}).get("usage")
                 == ["emoticon", "sticker"], 20)
        to_lobby()
        tap(kde, *sticker_button)
        try:
            wait_for(":blobwave: in the sticker picker", lambda: exact("stickers", WINDOW)
                     and blobs(GREEN, (330, 200, 1180, 840)), 30)
        finally:
            shot("stickers-blobwave")
        chord(ESCAPE)
        print("Matrix and UI: offered as both, :blobwave: is in the sticker picker too", flush=True)

        open_settings()
        tab("emoji")
        tap(kde, *wait_for(":blobwave:'s name", lambda: blob_name(PAGE), 15))
        time.sleep(0.5)
        kde.select_all()
        kde.type("wave")
        chord(ENTER)
        wait_for(":wave: renamed", lambda: set(pack() or {}) == {"wave"}, 20)
        assert pack()["wave"]["url"] == image["url"], pack()
        to_lobby()
        tap(kde, *emoji_button)
        x, y = wait_for("renamed emoji in picker", lambda: blobs(GREEN, (330, 200, 1180, 840)), 20)[0]
        kde.actions("pointer", [{"type": "pointerMove", "x": x, "y": y}])
        wait_for("renamed :wave: tooltip", lambda: exact("wave", WINDOW), 15)
        chord(ESCAPE)
        tap(kde, *toolbar.composer())
        kde.type(":wav")
        try:
            wait_for(":wave: in autocomplete", lambda: exact("wave", WINDOW) and blobs(GREEN, WINDOW), 20)
        finally:
            shot("autocomplete-wave")
        kde.select_all()
        chord(BACKSPACE)
        chord(ESCAPE)
        print("Matrix and UI: renamed :wave: (same picture), it completes from :wav", flush=True)

        open_settings()
        tab("emoji")
        row = wait_for(":wave:'s row", lambda: exact("wave", PAGE), 15)
        both = wait_for("its usage", lambda: next(((x, y) for w, x, y in words(PAGE)
                                                    if w == "both" and abs(y - row[1]) < 12), None), 10)
        # The Delete button: the grey cross right of the usage control.
        px = grab().load()
        cross = [(x, y) for x in range(both[0] + 30, PAGE[2] - 70) for y in range(row[1] - 10, row[1] + 10)
                 if near(px[x, y], ICON_GREY, 20)]
        assert cross, "no Delete button on :wave:'s row"
        tap(kde, sum(p[0] for p in cross) // len(cross), sum(p[1] for p in cross) // len(cross))
        wait_for(":wave: deleted", lambda: pack() == {}, 20)
        shot("emoji-deleted")
        to_lobby()
        tap(kde, *emoji_button)
        wait_for("the emoji picker", lambda: exact("emoji", (330, 200, 1180, 840)) or phrase("frequently", rect=WINDOW), 15)
        time.sleep(2)
        try:
            assert not exact("makerspace", (330, 200, 1180, 840)) and not blobs(GREEN, (330, 200, 1180, 840)), \
                "the deleted emoji is still offered"
        finally:
            shot("picker-empty")
        chord(ESCAPE)
        print("Matrix and UI: deleted, the pack is empty and the picker has no Makerspace emoji", flush=True)

        # lobby's own pack, from its card on the Channels tab.
        def channel_pack():
            return (state(rooms["general"], "m.room.image_pack") or {}).get("images")

        open_settings()
        tab("channels")
        tap(kde, *layout.wait(f"channel-emoji:{rooms['general']}"))
        away()
        tap(kde, *wait_for("Create Emoji Pack", lambda: phrase("create", "emoji", rect=PAGE), 15))
        made = wait_for("lobby's pack created", lambda: state(rooms["general"], "m.room.image_pack"), 20)
        assert made["pack"]["display_name"] == "lobby" and made["images"] == {}, made
        gear_file, _ = pictures["gear"]
        pick(("upload", "emoji"), "Upload an emoji", gear_file)
        gear = wait_for(":gear: in lobby's pack", lambda: (channel_pack() or {}).get("gear"), 30)
        assert gear["usage"] == ["emoticon"] and gear["url"].startswith("mxc://"), gear
        assert not pack(), "lobby's emoji went into the server's pack"
        try:
            wait_for(":gear: listed", lambda: exact("gear", PAGE) and blobs(PURPLE, PAGE), 20)
        finally:
            shot("channel-emoji")
        print("Matrix: lobby's card made its own m.room.image_pack and :gear: went into it", flush=True)
        # Escape goes back to the channel list first.
        chord(ESCAPE)
        try:
            wait_for("back to the channel list", lambda: exact("crafts", PAGE) and not exact("gear", PAGE), 10)
        finally:
            shot("channel-list-again")
        to_lobby()
        tap(kde, *emoji_button)
        picker = (330, 200, 1180, 840)
        try:
            wait_for("lobby's emoji in its picker", lambda: exact("lobby", picker) and blobs(PURPLE, picker), 30)
        finally:
            shot("picker-gear")
        chord(ESCAPE)
        tap(kde, *wait_for("random in the sidebar", lambda: exact("random", SIDEBAR), 15))
        wait_for("random open", lambda: exact("random", (330, TITLE_BAR, 900, TITLE_BAR + 48)), 15)
        time.sleep(1)
        tap(kde, *emoji_button)
        wait_for("the emoji picker", lambda: exact("emoji", picker) or phrase("frequently", rect=WINDOW), 15)
        time.sleep(2)
        try:
            assert not blobs(PURPLE, picker) and not exact("lobby", picker), "lobby's emoji offered in random"
        finally:
            shot("picker-random")
        chord(ESCAPE)
        print("UI: the picker offers :gear: in lobby, not in random", flush=True)
        second(stack, tmp, shots, rooms)

        # Library: Enzo's space, read-only here.
        open_space("reading-room")
        open_settings()
        try:
            wait_for("the read-only notice", lambda: phrase("you", "can", "view", rect=PAGE), 15)
            assert not phrase("upload", "image", rect=PAGE) and not phrase("upload", "banner", rect=PAGE)
            # Typing at the name changes nothing.
            tap(kde, *wait_for("Library's name", lambda: exact("library", PAGE), 10))
            kde.type("Hacked")
            time.sleep(1)
            assert not phrase("save", "changes", rect=PAGE), "a read-only page offered Save Changes"
        finally:
            shot("library-overview")
        tab("emoji")
        try:
            wait_for(":leaf: listed", lambda: exact("leaf", PAGE) and blobs(CYAN, PAGE), 20)
            assert not phrase("upload", "emoji", rect=PAGE) and not exact("both", PAGE), "Library's pack is editable"
        finally:
            shot("library-emoji")
        tab("channels")
        wait_for("reading-room listed", lambda: exact("reading-room", PAGE), 10)
        name = f"channel-emoji:{rooms['reading']}"
        layout.wait(name)
        assert layout.get(name)["tip"] == "View Emoji", layout.get(name)
        tap(kde, *layout.find(name))
        away()
        try:
            wait_for(":book: listed", lambda: exact("book", PAGE) and blobs(PINK, PAGE), 20)
            wait_for("the read-only notice", lambda: phrase("you", "can", "view", rect=PAGE), 10)
            assert not phrase("upload", "emoji", rect=PAGE) and not exact("both", PAGE), \
                "reading-room's pack is editable"
        finally:
            shot("library-channel-emoji")
        chord(ESCAPE)
        wait_for("back to the channel list", lambda: exact("reading-room", PAGE) and not exact("book", PAGE), 10)
        close_settings()
        assert state(rooms["library"], "m.room.name")["name"] == "Library"
        print("UI: Library's settings are read-only for a member: no uploads, fields or Save, its pack lists "
              ":leaf: and reading-room's :book: without controls", flush=True)


def second(stack, tmp, shots, rooms):
    """Bo's client, in a KWin session of its own: lobby's emoji in lobby's
    picker, not in random's."""
    from qa_kwin import KWin
    from qa_native_paste import isolated_env, wait_for
    ui = tmp / "bo-ui"
    ui.mkdir()
    env = isolated_env(ui, None, "wayland")
    env.update(UNTETHERED_PROFILE=str(tmp / "bo" / "seed"), UNTETHERED_KEYRING="off")
    kde = KWin(stack, ui, ROOT, None, env=env)
    kde.position(wait_for("Bo's client window", lambda: kde.window("Untethered"), 60), *WINDOW)
    picker = (330, 200, 1180, 840)

    def grab():
        return kde.capture().crop(WINDOW).convert("RGB")

    def shot(name):
        im = grab()
        if shots:
            shots.mkdir(parents=True, exist_ok=True)
            im.save(shots / f"settings-bo-{name}.png")

    def words(rect=WINDOW):
        x0, y0, x1, y1 = rect
        return [(clean(w), x, y) for w, x, y in read(grab(), sidebar=True, dialogs=False)
                if x0 <= x < x1 and y0 <= y < y1]

    def exact(text, rect=WINDOW):
        return next(((x, y) for w, x, y in words(rect) if w == text), None)

    def purple():
        px = grab().load()
        return sum(1 for y in range(picker[1], picker[3], 2) for x in range(picker[0], picker[2], 2)
                   if near(px[x, y], PURPLE)) >= 20

    def chord(*keys):
        kde.keys(*[("Down", k) for k in keys], *[("Up", k) for k in reversed(keys)])

    def open_room(name):
        chord(CONTROL, "k")
        time.sleep(0.6)
        kde.type(name)
        time.sleep(0.6)
        chord(ENTER)
        wait_for(f"{name} open in Bo's client", lambda: exact(name, (330, TITLE_BAR, 900, TITLE_BAR + 48)), 30)
        time.sleep(1)

    toolbar = Ui(lambda: words(), lambda p: kde.actions(
        "pointer", [{"type": "pointerMove", "x": p[0], "y": p[1]}]), grab,
        width=WINDOW[2], height=WINDOW[3] - TITLE_BAR, origin=(0, TITLE_BAR))
    open_room("lobby")
    send = toolbar.send()
    emoji_button = (send[0] - 92, send[1])
    tap(kde, *emoji_button)
    try:
        wait_for("lobby's emoji in Bo's picker", lambda: exact("lobby", picker) and purple(), 30)
    finally:
        shot("picker-lobby")
    chord(ESCAPE)
    open_room("random")
    tap(kde, *emoji_button)
    wait_for("Bo's emoji picker", lambda: exact("emoji", picker), 15)
    time.sleep(2)
    try:
        assert not purple() and not exact("lobby", picker), "lobby's emoji offered in random to Bo"
    finally:
        shot("picker-random")
    chord(ESCAPE)
    print("UI: Bo's picker offers lobby's :gear: in lobby, not in random", flush=True)


if __name__ == "__main__":
    main()
