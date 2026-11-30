"""Upload framing in Chromium against a disposable Synapse. Build with
scripts/rust-web.sh --release; use qa_web_video.py's Python dependencies.
"""
from contextlib import ExitStack
from functools import partial
from http.server import ThreadingHTTPServer
import io
import base64
import os
import random
import time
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
    synapse, hs = homeserver(tmp, "max_upload_size: 32K")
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
    def drop(data, name, mime):
        page.evaluate("""([b64, name, mime]) => {
        const data = new DataTransfer();
        data.items.add(new File([Uint8Array.fromBase64(b64)], name, {type:mime}));
        window.dispatchEvent(new DragEvent('drop', {bubbles:true, dataTransfer:data}));
        }""", [base64.b64encode(data).decode(), name, mime])
    drop(before,"stripes.png","image/png")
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

    # Each noisy frame has an identifiable solid center. The source exceeds
    # the server cap; the middle two frames fit. Nothing is sent until Send.
    rng = random.Random(17)
    colors = [(225,25,30),(25,210,35),(30,40,230),(235,185,20),(200,30,190),(20,190,195)]
    palette = [v for color in colors for v in color] + list(rng.randbytes(3*(128-len(colors))))
    frames = []
    for i in range(len(colors)):
        im = Image.frombytes("P",(128,96),rng.randbytes(128*96)).point(lambda n:n%128)
        im.putpalette(palette)
        im.paste(i,(44,30,84,66))
        frames.append(im)
    buf=io.BytesIO()
    frames[0].save(buf,"GIF",save_all=True,append_images=frames[1:],loop=2,
                   duration=[200,300,400,500,600,700],optimize=False)
    assert len(buf.getvalue())>32*1024
    drop(buf.getvalue(),"animation.gif","image/gif")
    # On a noisy thumbnail a whole-window OCR pass may miss the button.
    # It sits at the top-left of this file's card, above its filename.
    x,y=label("animation.gif")
    page.mouse.click(x-24,y-73)
    label("pause")
    label("over")
    # Click on the disabled button; the same editor must remain open.
    click("apply");label("pause")
    (x,y,w,h),preview=panels()
    left_center=(round(x+w/2),round(y+h/2))
    right_center=((preview[0]+preview[2])//2,(preview[1]+preview[3])//2)
    def marker(point,shot):
        rgb=shot.getpixel(point)
        return next((i for i,c in enumerate(colors) if max(abs(a-b) for a,b in zip(rgb,c))<14),None)
    seen=set()
    def moving():
        im=screenshot()
        a,b=marker(left_center,im),marker(right_center,im)
        if a is not None and a==b:seen.add(a)
        return len(seen)>=3
    wait_for("both panes play matching GIF frames",moving,8)
    # Keep holding the spatial selection through a frame change. Replacing
    # a texture as the GIF plays must not cancel an in-progress crop drag.
    page.mouse.move(x+w*.05,y+h*.05)
    page.mouse.down()
    page.mouse.move(x+w*.45,y+h*.5,steps=6)
    time.sleep(.8)
    page.mouse.move(x+w*.94,y+h*.92,steps=6)
    page.mouse.up()
    click("pause");label("play")
    # Locate the initially full highlighted track between its caption and Play.
    top=label("trim")[1];bottom=label("play")[1];im=screenshot()
    def accent_line(y):
        return [x for x in range(100,1080) if (lambda p:p[2]>150 and p[2]-p[0]>65)(im.getpixel((x,y)))]
    _,xs,ty=max((len(xs),xs,y) for y in range(top+8,bottom-10) if len(xs:=accent_line(y))>500)
    a,b=min(xs)-4,max(xs)+4
    at=lambda ms:(round(a+(b-a)*ms/2700),ty)
    drag(at(2700),at(1400));drag(at(0),at(500))
    label("within")
    page.mouse.click(*at(1100))
    wait_for("scrub to last kept frame",lambda:marker(right_center,screenshot())==3,5)
    time.sleep(.65)
    assert marker(right_center,screenshot())==3,"scrubbing must stay paused"
    measured=[word.strip("()") for word,_,_ in words(page)]
    click("apply"); wait_for("trimmed GIF staged",staged_again)
    page.mouse.click(1140,708)
    event=wait_for("trimmed animation sent",lambda:(e:=sent_image()) and e.get("body")=="animation.gif" and e,40)
    raw=http("GET",hs+"/_matrix/client/v1/media/download/"+event["url"].removeprefix("mxc://"),headers=hdr).content
    assert str(len(raw)) in measured,(len(raw),measured)
    gif=Image.open(io.BytesIO(raw))
    assert gif.n_frames==2 and gif.info["loop"]==2
    assert abs(gif.width-114)<=2 and abs(gif.height-84)<=2, gif.size
    for i in range(2):
        gif.seek(i)
        assert gif.info["duration"]==[400,500][i]
        assert marker((gif.width//2,gif.height//2),gif.convert("RGB"))==i+2
    print(f"PASS: oversize {len(buf.getvalue())}-byte GIF played in both panes; trimming to 0.50–1.40 s "
          f"produced exactly the displayed {len(raw)} bytes, including both frame delays and the loop count.")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="image-edit-") as tmp, ExitStack() as stack:
        run(Path(tmp), stack)
