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

from PIL import Image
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
    # Zoom to a smaller square; shift vertically after rotating the two
    # stripes so the crop is solid red rather than half red and half blue.
    x, y = label("zoom")
    page.mouse.click(x + 240, y)
    x, y = label("vertical")
    page.mouse.click(x + 94, y)
    click("apply")
    mxc = wait_for("cropped avatar saved", lambda: http("GET", profile, headers=hdr).json().get("avatar_url"), 30)
    data = http("GET", hs + "/_matrix/client/v1/media/download/" + mxc.removeprefix("mxc://"), headers=hdr).content
    image = Image.open(io.BytesIO(data)).convert("RGB")
    assert 0 < image.width == image.height < 120, image.size
    assert image.getcolors() == [(image.width * image.height, (255, 0, 0))], image.getcolors()
    assert photo.read_bytes() == before
    print(f"PASS: Cancel left the profile unchanged; rotate, zoom and position uploaded a solid red {image.width}px square.")
    page.keyboard.press("Escape")
    page.wait_for_function("document.title.includes('media-proof')")
    page.evaluate("""b64 => {
        const data = new DataTransfer();
        data.items.add(new File([Uint8Array.fromBase64(b64)], 'stripes.png', {type:'image/png'}));
        window.dispatchEvent(new DragEvent('drop', {bubbles:true, dataTransfer:data}));
    }""", base64.b64encode(before).decode())
    click("edit")
    click("rotate")
    click("apply")
    label("edit")  # the edited attachment is staged again, not sent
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
    assert result.size == (120, 240) and result.getpixel((60, 10)) == (255, 0, 0)
    assert result.getpixel((60, 230)) == (0, 0, 255)
    print("PASS: the dropped image remained staged until Send; downloaded pixels match a clockwise rotation.")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="image-edit-") as tmp, ExitStack() as stack:
        run(Path(tmp), stack)
