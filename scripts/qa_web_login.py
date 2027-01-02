"""Sign a disposable account into an actual 1180×760 Untethered canvas."""
import io

from PIL import Image

from qa_native_paste import wait_for
from qa_ui import read


def caption_field(im,caption):
    """The input under a sign-in caption (HOMESERVER, USERNAME, PASSWORD, or
    RECOVERY on the verification card) in a
    1180×760 screenshot of the sign-in card, or None. The card recentres when
    it shows a notice, so this finds the caption rather than a fixed position;
    it matches case, because the subtitle and placeholders repeat the words."""
    at=next(((x,y) for w,x,y in read(im) if w.strip(".:")==caption),None)
    return at and (590,at[1]+37)


def field(page,caption):
    return wait_for(f"the {caption} field",lambda:caption_field(
        Image.open(io.BytesIO(page.screenshot())).convert("RGB"),caption),30)


def open_sign_in(page):
    from qa_matrix_sdk_web import words
    page.wait_for_function("document.title.includes('Preview')",timeout=90000)
    point = wait_for("the preview sign-in button", lambda: next(
        ((x, y) for word, x, y in words(page) if word == "matrix" and x > 400 and y < 200), None), 45)
    page.mouse.move(*point)
    page.mouse.click(*point, delay=100)


def login_client(page,web,fixture,*,navigate=True,room="media-proof"):
    """Sign in on the matrix-sdk engine's sign-in card and verify with the
    recovery key. With navigate=False the page already shows the preview.
    `room` opens by itself, as the account's only or first room."""
    if navigate:page.goto(web,wait_until="commit")
    open_sign_in(page)
    for caption,key in [("HOMESERVER","server"),("USERNAME","username"),("PASSWORD","password")]:
        page.mouse.click(*field(page,caption));page.keyboard.type(fixture[key],delay=6)
    page.keyboard.press("Enter")
    secret=page.get_by_label("Recovery key or passphrase")
    secret.fill(fixture["key"],timeout=90000);secret.press("Enter")
    page.wait_for_function("room => document.title.includes(room)",arg=room,timeout=90000)


def check_browser_sso(dist, homeserver, user_id):
    """Run Synapse's CAS SSO through the browser build and restore its session."""
    from contextlib import ExitStack
    from functools import partial
    from http.server import ThreadingHTTPServer
    import os
    import shutil
    from threading import Thread

    from playwright.sync_api import sync_playwright
    from qa_matrix_sdk_web import Quiet, words, wait_for as wait

    assert (dist / "auth-callback.html").is_file(), f"No J5 build in {dist}"
    with ExitStack() as stack:
        server = stack.enter_context(ThreadingHTTPServer(
            ("127.0.0.1", 0), partial(Quiet, directory=str(dist))))
        Thread(target=server.serve_forever, daemon=True).start()
        stack.callback(server.shutdown)
        playwright = stack.enter_context(sync_playwright())
        browser = playwright.chromium.launch(
            executable_path=os.environ.get("CHROMIUM") or shutil.which("chromium"),
            args=["--disable-dev-shm-usage"])
        stack.callback(browser.close)
        page = browser.new_page(viewport={"width": 1180, "height": 760})
        page.goto(f"http://127.0.0.1:{server.server_port}/", wait_until="commit")
        open_sign_in(page)
        page.mouse.click(*field(page, "HOMESERVER"))
        page.keyboard.type(homeserver, delay=6)

        def click_word(label):
            try:
                point = wait(label, lambda: next(
                    ((x, y) for word, x, y in words(page) if word == label), None))
            except RuntimeError as exc:
                raise RuntimeError(f"{label} is absent from the sign-in card: {words(page)}") from exc
            page.mouse.click(*point)

        click_word("continue")
        with page.expect_popup() as opened:
            page.get_by_role("link", name="Open homeserver sign-in").click()
        popup = opened.value
        popup.get_by_text("You can close this tab and return to Untethered.").wait_for()
        assert not popup.evaluate("location.search || location.hash"), "callback retained credentials"
        key = "untethered.matrix-sdk.session"
        page.wait_for_function("([key, user]) => localStorage.getItem(key)?.includes(user)",
                               arg=[key, user_id])
        popup.close()
        page.reload(wait_until="commit")
        page.get_by_text(user_id, exact=True).wait_for(timeout=90000)
