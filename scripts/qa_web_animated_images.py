"""Browser GIF and custom WebP emoji playback against a disposable Synapse.

Build with scripts/rust-web.sh --release, then run with the same Python
dependencies and debug seeding client as scripts/qa_web_video.py.
"""
import contextlib
import functools
from http.server import ThreadingHTTPServer
import io
import os
from pathlib import Path
import secrets
import shutil
import tempfile
import threading
import time
from urllib.parse import quote

from PIL import Image
from playwright.sync_api import sync_playwright

from qa_matrix_sdk import http
from qa_matrix_sdk_web import Quiet, VIEWPORT, wait_for
from qa_media_previews import homeserver, interop
from qa_web_login import login_client

DIST = Path(__file__).resolve().parents[1] / "rust-client/web/dist"
GIF = ((245, 25, 175), (15, 230, 65))
WEBP = ((245, 155, 15), (35, 195, 230))


def seed_media(fixture, hdr):
    hs = fixture["server"]
    room = quote(fixture["room"], safe="")

    def send(content):
        http("PUT", f"{hs}/_matrix/client/v3/rooms/{room}/send/m.room.message/{secrets.token_hex(8)}",
             headers=hdr, json=content)

    def upload(fmt, size, colours):
        frames = [Image.new("RGB", size, colour) for colour in colours]
        data = io.BytesIO()
        frames[0].save(data, fmt, save_all=True, append_images=frames[1:], duration=120, loop=0, lossless=True)
        mime = "image/" + fmt.lower()
        return http("POST", hs + "/_matrix/media/v3/upload", headers={**hdr, "Content-Type": mime},
                    data=data.getvalue()).json()["content_uri"]

    for i in range(40):
        send({"msgtype": "m.text", "body": f"Earlier message {i}"})
    send({"msgtype": "m.image", "body": "blink.gif", "url": upload("GIF", (128, 80), GIF),
          "info": {"mimetype": "image/gif", "w": 128, "h": 80}})
    emoji = upload("WEBP", (32, 32), WEBP)
    send({"msgtype": "m.text", "body": "Custom emoji :blink:", "format": "org.matrix.custom.html",
          "formatted_body": f'Custom emoji <img data-mx-emoticon src="{emoji}" alt=":blink:" height="32">'})


# Count rendered WebGL batches, not screenshots or animation-frame callbacks:
# a browser can continue dispatching callbacks while the Iced canvas is idle.
COUNT_PAINTS = """
window.paints = 0;
let painting = false;
for (const method of ["drawArrays", "drawElements", "drawArraysInstanced", "drawElementsInstanced"]) {
    const original = WebGL2RenderingContext.prototype[method];
    WebGL2RenderingContext.prototype[method] = function(...args) {
        if (!painting) {
            painting = true;
            window.paints++;
            queueMicrotask(() => { painting = false; });
        }
        return original.apply(this, args);
    };
}
"""


def verify(page):
    def colours():
        im = Image.open(io.BytesIO(page.screenshot())).convert("RGB")
        chat = im.crop((330, 80, im.width, im.height - 65))
        # Interior pixels of the flat-colour frames, away from their edges.
        samples = set(chat.resize((chat.width // 4, chat.height // 4), Image.Resampling.NEAREST).getdata())
        return {c for c in GIF + WEBP if any(max(abs(a - b) for a, b in zip(p, c)) < 6 for p in samples)}

    def plays():
        seen = set()

        def both():
            seen.update(colours())
            return seen == set(GIF + WEBP)

        wait_for("both colours of the GIF and both colours of the WebP emoji", both, 45)

    def paints():
        before = page.evaluate("window.paints")
        time.sleep(3)
        return page.evaluate("window.paints") - before

    plays()
    visible = paints()
    page.mouse.move(660, 320)
    page.mouse.wheel(0, -1500)
    wait_for("both animations scrolled out of view", lambda: not colours())
    time.sleep(1)
    hidden = paints()
    assert visible >= 10 and hidden * 2 < visible, f"3s paint counts: visible={visible}, hidden={hidden}"
    page.mouse.wheel(0, 2500)
    plays()
    print(f"PASS: GIF and WebP emoji both animated, paused off screen ({visible} → {hidden} paints in 3s), "
          "and animated again after scrolling back")


def main():
    assert (DIST / "index.html").is_file(), "build the web client first"
    with tempfile.TemporaryDirectory(prefix="untethered-web-animation-") as tmp, contextlib.ExitStack() as stack:
        # Without server-generated thumbnails the two different original codecs
        # reach the browser; Synapse otherwise transcodes animated GIFs to WebP.
        synapse, hs = homeserver(Path(tmp), extra="thumbnail_sizes: []\n")
        stack.callback(synapse.wait, timeout=20)
        stack.callback(synapse.terminate)
        fixture, hdr = interop().seed(Path(tmp), hs, encrypted=False)
        seed_media(fixture, hdr)
        server = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=DIST)))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        stack.callback(server.shutdown)
        pw = stack.enter_context(sync_playwright())
        browser = pw.chromium.launch(executable_path=os.getenv("CHROMIUM") or shutil.which("chromium"),
                                     args=["--disable-dev-shm-usage", "--enable-unsafe-swiftshader"])
        stack.callback(browser.close)
        page = browser.new_page(viewport=VIEWPORT)
        page.add_init_script(COUNT_PAINTS)
        login_client(page, f"http://127.0.0.1:{server.server_port}/", fixture)
        verify(page)


if __name__ == "__main__":
    main()
