"""Upload framing in Chromium against a disposable Synapse. Build with
scripts/rust-web.sh --release; use qa_web_video.py's Python dependencies.
"""
from contextlib import ExitStack
from functools import partial
from http.server import ThreadingHTTPServer
import io
import base64
import os
from pathlib import Path
import shutil
import tempfile
from threading import Thread
from urllib.parse import quote

from PIL import Image, ImageChops
from playwright.sync_api import sync_playwright
from qa_matrix_sdk import http
from qa_matrix_sdk_web import Quiet, VIEWPORT, wait_for, words
from qa_media_previews import homeserver, interop
from qa_web_login import login_client

DIST = Path(__file__).resolve().parents[1] / "rust-client/web/dist"


def run(tmp, stack):
    synapse, hs = homeserver(tmp)
    stack.callback(synapse.wait, timeout=20)
    stack.callback(synapse.terminate)
    fixture, hdr = interop().seed(tmp, hs, encrypted=False)
    user = http("GET", hs + "/_matrix/client/v3/account/whoami", headers=hdr).json()["user_id"]
    profile = hs + "/_matrix/client/v3/profile/" + quote(user, safe="")

    server = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", 0), partial(Quiet, directory=DIST)))
    Thread(target=server.serve_forever, daemon=True).start()
    stack.callback(server.shutdown)
    pw = stack.enter_context(sync_playwright())
    browser = pw.chromium.launch(executable_path=os.getenv("CHROMIUM") or shutil.which("chromium"),
                                 args=["--enable-unsafe-swiftshader"])
    stack.callback(browser.close)
    page = browser.new_page(viewport=VIEWPORT)
    login_client(page, f"http://127.0.0.1:{server.server_port}/", fixture)
    def label(name):
        try:
            return wait_for(name, lambda: next(((x, y) for w, x, y in words(page) if w == name), None), 20)
        except RuntimeError:
            print("Visible words:", words(page), flush=True)
            raise
    def click(name):
        page.mouse.click(*label(name))
    def screenshot():
        return Image.open(io.BytesIO(page.screenshot())).convert("RGB")
    def stripe_box(image):
        red, green, blue = image.split()
        # Both the bright selected pixels and the dimmed excluded pixels.
        colored = ImageChops.subtract(ImageChops.lighter(red, blue), green)
        return colored.point(lambda v: 255 if v > 75 else 0).getbbox()
    def panels():
        sx, top = label("selection")
        px, py = label("preview")
        assert abs(top - py) < 8, "wide viewport should show both panes side by side"
        bottom = label("rotate")[1] - 48
        shot = screenshot()
        region = (sx - 38, top + 16, px - 38, bottom)
        left, upper, right, lower = stripe_box(shot.crop(region))
        board = (region[0] + left, region[1] + upper, right - left, lower - upper)
        preview = (px - 30, py + 16, px + 152, bottom)
        return board, preview
    def preview_is_solid(rect, color):
        im = screenshot().crop(rect)
        box = stripe_box(im)
        if not box:
            return False
        # Check the whole interior, not an incidental pixel of the right colour.
        a,b,c,d = box
        if min(c-a, d-b) < 30:
            return False
        ranges = im.crop((a+3,b+3,c-3,d-3)).getextrema()
        return all(target-8 <= low <= high <= target+8 for (low, high), target in zip(ranges, color))
    def drag(start, end):
        page.mouse.move(*start)
        page.mouse.down()
        page.mouse.move(*end, steps=8)
        page.mouse.up()
    photo = tmp / "stripes.png"
    im = Image.new("RGB", (240, 120), "red")
    im.paste("blue", (120, 0, 240, 120))
    im.save(photo)
    before = photo.read_bytes()
    def choose():
        with page.expect_file_chooser() as chooser:
            click("change")
        chooser.value.set_files(str(photo))
        label("rotate")
    page.mouse.click(288, VIEWPORT["height"] - 29)
    choose()
    click("cancel")
    assert not http("GET", profile, headers=hdr).json().get("avatar_url")
    choose()
    click("rotate")
    (x,y,w,h), preview = panels()
    # Rotated stripes run top/bottom. Resize the centered square using its
    # bottom-right handle, then move it into the red stripe without releasing.
    drag((x+w, y+h*.75), (x+w*.59, y+h*.25+w*.59))
    page.mouse.move(x+w*.29, y+h*.25+w*.29)
    page.mouse.down()
    page.mouse.move(x+w*.29, y+h*.06+w*.29, steps=8)
    wait_for("live preview turned red during drag", lambda: preview_is_solid(preview,(255,0,0)), 6)
    frame = screenshot()
    selected = frame.getpixel((round(x+w*.29), round(y+h*.18)))
    excluded = frame.getpixel((round(x+w*.85), round(y+h*.36)))
    assert selected[0] > 245 and excluded[0] < selected[0]-40, (selected, excluded)
    page.mouse.up()
    click("apply")
    mxc = wait_for("cropped avatar saved", lambda: http("GET", profile, headers=hdr).json().get("avatar_url"), 30)
    data = http("GET", hs + "/_matrix/client/v1/media/download/" + mxc.removeprefix("mxc://"), headers=hdr).content
    image = Image.open(io.BytesIO(data)).convert("RGB")
    assert 0 < image.width == image.height < 120, image.size
    assert image.getcolors() == [(image.width * image.height, (255, 0, 0))], image.getcolors()
    assert photo.read_bytes() == before
    print(f"PASS: the live preview and uploaded {image.width}px square both show only the selected red stripe.")
    page.keyboard.press("Escape")
    page.wait_for_function("document.title.includes('media-proof')")
    page.evaluate("""b64 => {
        const data = new DataTransfer();
        data.items.add(new File([Uint8Array.fromBase64(b64)], 'stripes.png', {type:'image/png'}));
        window.dispatchEvent(new DragEvent('drop', {bubbles:true, dataTransfer:data}));
    }""", base64.b64encode(before).decode())
    click("edit")
    click("rotate")
    (x,y,w,h), _ = panels()
    drag((x+w*.1, y+h*.25),(x+w*.85, y+h*.9))
    click("apply")
    def staged_again():
        labels = {w for w, _, _ in words(page)}
        return "edit" in labels and "apply" not in labels
    wait_for("edited attachment staged again", staged_again)
    room = quote(fixture["room"], safe="")
    def sent_image():
        events = http("GET", f"{hs}/_matrix/client/v3/rooms/{room}/messages", headers=hdr,
                      params={"dir": "b", "limit": 20}).json()["chunk"]
        return next((e["content"] for e in events if e["content"].get("msgtype") == "m.image"), None)
    assert not sent_image()
    page.mouse.click(1140, 708)
    attachment = wait_for("rotated attachment sent", sent_image, 40)
    uri = attachment["url"].removeprefix("mxc://")
    raw = http("GET", hs + "/_matrix/client/v1/media/download/" + uri, headers=hdr).content
    result = Image.open(io.BytesIO(raw)).convert("RGB")
    assert abs(result.width-90) <= 2 and abs(result.height-156) <= 2, result.size
    assert result.getpixel((result.width//2, 10)) == (255, 0, 0)
    assert result.getpixel((result.width//2, result.height-10)) == (0, 0, 255)
    print("PASS: drawing a freeform crop on a rotated attachment preserved the selected pixels and only uploaded on Send.")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="image-edit-") as tmp, ExitStack() as stack:
        run(Path(tmp), stack)
