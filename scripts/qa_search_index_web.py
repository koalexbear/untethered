"""Background indexing for search in encrypted rooms (ROADMAP N7) in the web
client: the browser side of qa_search_index.py, live in Chromium against a
disposable Synapse behind the same logging proxy.

Build the web client (scripts/rust-web.sh --release) and the debug client
(it prepares the account). From the checkout:
  uv run -q --python 3.13 --with matrix-synapse --with requests --with websocket-client \
    --with playwright --with pillow python scripts/qa_search_index_web.py

The web client signs in through the proxy (its only way to the homeserver,
from the engine's worker) with indexing switched off in the page's storage,
and closes. Then the test account's encrypted room, vault, gets Enzo's long
history from a gomuks device: an oldest message with "aubergine" in it and
600 after it, while no page is open, so the browser's device holds the keys
but none of the history. The page opens again (vault is never opened in it)
and must:
- send no /messages for vault while indexing is off;
- once switched on in the search panel, page vault back with pauses, and
  after the page the proxy answers with a 429 wait at least twice its
  Retry-After before asking for that page again (the SDK doesn't wait out a
  429 in the browser, so the 429 reaches the indexer);
- send no more once switched off again mid-way;
- after a reload (still off), send none until switched on, then go on from
  the token where it stopped, out of IndexedDB's event cache, instead of
  starting over;
- once vault's history is in, find the oldest message for "aubergine"
  without anyone clicking Load older history, in a search that was open
  before it got there.
--shots DIR keeps the screenshots.
"""
import argparse
import contextlib
import functools
import io
import json
import os
from pathlib import Path
import shutil
import sys
import tempfile
import threading
import time
from http.server import ThreadingHTTPServer

from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from qa_matrix_sdk import http  # noqa: E402
from qa_matrix_sdk_web import VIEWPORT, Quiet  # noqa: E402
from qa_media_previews import homeserver, interop  # noqa: E402
from qa_search_index import PAUSE, RETRY_AFTER, Proxy, history  # noqa: E402
from qa_ui import CHAT_X, read  # noqa: E402
from qa_web_login import login_client  # noqa: E402

DIST = ROOT / "rust-client/web/dist"
# search/index.rs: where the page keeps the setting.
SETTING = "untethered:search-index:v1"
SIDEBAR = (72, 0, CHAT_X, VIEWPORT["height"])
MAIN = (CHAT_X, 0, VIEWPORT["width"], VIEWPORT["height"])


def main():
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("--shots", type=Path)
    args = args.parse_args()
    assert (DIST / "index.html").is_file(), "scripts/rust-web.sh --release first"
    os.umask(0o077)
    tmp = Path(tempfile.mkdtemp(prefix="untethered-webindex-"))
    synapse = None
    proxy = None
    try:
        synapse, hs = homeserver(tmp)
        proxy = Proxy(hs)
        # The account's sessions (and so everything the page asks) go through the proxy.
        fixture, hdr = interop().seed(tmp, proxy.url, encrypted=False)
        look(tmp, hs, hdr, fixture, proxy, args.shots)
        print("PASS: in the browser, background indexing pages an encrypted room back with pauses, waits "
              "longer after a 429, sends nothing while off, resumes from its token in IndexedDB after a "
              "reload, and makes the oldest message searchable without Load older history", flush=True)
    finally:
        if proxy:
            proxy.server.shutdown()
        if synapse:
            synapse.terminate()
            synapse.wait(timeout=20)
        shutil.rmtree(tmp, ignore_errors=True)


def signed_devices(hs, hdr, user):
    """The account's devices its self-signing key signed: verified ones."""
    keys = http("POST", hs + "/_matrix/client/v3/keys/query", headers=hdr,
                json={"device_keys": {user: []}}).json()
    ssk = next(iter((keys.get("self_signing_keys") or {}).get(user, {}).get("keys", {})), None)
    devices = keys["device_keys"].get(user, {})
    return {d for d, k in devices.items() if ssk and ssk in k.get("signatures", {}).get(user, {})}


def look(tmp, hs, hdr, fixture, proxy, shots):
    from playwright.sync_api import sync_playwright
    chromium = os.environ.get("CHROMIUM") or shutil.which("chromium")
    assert chromium, "Set CHROMIUM or install chromium"
    user = http("GET", hs + "/_matrix/client/v3/account/whoami", headers=hdr).json()["user_id"]
    with contextlib.ExitStack() as stack:
        server = ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=str(DIST)))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        stack.callback(server.shutdown)
        url = f"http://127.0.0.1:{server.server_address[1]}/"
        pw = stack.enter_context(sync_playwright())
        browser = pw.chromium.launch(executable_path=chromium, args=["--disable-dev-shm-usage"])
        stack.callback(browser.close)
        page = browser.new_context(viewport=VIEWPORT).new_page()
        errors = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        vault = None

        def shot(name):
            data = page.screenshot()
            if shots:
                shots.mkdir(parents=True, exist_ok=True)
                (shots / f"{name}.png").write_bytes(data)
            return Image.open(io.BytesIO(data)).convert("RGB")

        def words(rect):
            im = shot("last").crop(rect)
            return [(w.strip(".,:;|?!#“”()…").lower(), x + rect[0], y + rect[1]) for w, x, y in read(im)]

        def has(rect, *needles):
            found = {w for w, _, _ in words(rect)}
            return all(n in found for n in needles)

        def at(rect, word, top=0, bottom=10_000):
            return next(((x, y) for w, x, y in words(rect) if w == word and top <= y <= bottom), None)

        def until(what, check, seconds):
            end = time.monotonic() + seconds
            while time.monotonic() < end:
                if (got := check()):
                    return got
                time.sleep(0.5)
            raise RuntimeError(f"Timed out waiting for {what}")

        def pages():
            """vault's answered /messages, oldest first."""
            return [e for e in proxy.messages(vault) if e.get("status") == 200]

        def quiet(label, since, seconds):
            time.sleep(seconds)
            late = [e for e in proxy.messages(vault) if e["t0"] > since]
            assert not late, f"{label}: vault /messages after {since:.1f}: {late}"

        def opened():
            """The page is back with its session, past the preview."""
            page.wait_for_function("document.title.includes('Untethered') && !document.title.includes('Preview')",
                                   timeout=90000)

        def open_search(query):
            page.mouse.click(*until("the header's Search", lambda: at(MAIN, "search", 0, 60), 20))
            until("the search panel", lambda: has(MAIN, "return", "timeline", "background"), 20)
            page.mouse.click(*until("All rooms", lambda: at(MAIN, "all", 40, 140), 10))
            time.sleep(0.5)
            # The field sits just above the filters' hint line.
            _, y = until("the filters' hint", lambda: at(MAIN, "from:name", 100, 220), 10)
            page.mouse.click(700, y - 40)
            page.keyboard.press("Control+a")
            page.keyboard.type(query, delay=20)
            page.keyboard.press("Enter")

        def switch():
            """Click the indexing switch: the times just before the click
            and once it surely arrived (the page acts within the click)."""
            spot = until("the indexing switch", lambda: at(MAIN, "index", 100, 330), 10)
            before = time.monotonic()
            page.mouse.click(*spot)
            return before, time.monotonic()

        try:
            page.goto(url, wait_until="commit")
            page.wait_for_function("document.title.includes('Preview')", timeout=90000)
            # Off from the start: the page must ask nothing until switched on.
            page.evaluate("([k, v]) => localStorage.setItem(k, v)",
                          [SETTING, json.dumps({"on": False, "days": None})])
            known = signed_devices(hs, hdr, user)
            login_client(page, url, fixture)
            until("the browser's device verified", lambda: signed_devices(hs, hdr, user) - known, 60)
            print("Chromium: signed in through the proxy and verified, indexing off", flush=True)
            # Closed while vault's history is written, so none of it comes
            # in by sync: the room keys wait for the device on the homeserver.
            page.goto("about:blank")
            vault, peer = history(tmp, hs, hdr)
            peer.close()

            page.goto(url, wait_until="commit")
            opened()
            reopened = time.monotonic()
            until("vault listed", lambda: has(SIDEBAR, "vault"), 120)
            assert "vault" not in page.title(), page.title()
            quiet("off at start", reopened, 15)
            print("Off in the page's storage: no /messages for vault in the first 15 s", flush=True)

            open_search("aubergine")
            try:
                until("no match yet, and the switch off", lambda: has(MAIN, "no", "matches", "off"), 60)
            finally:
                shot("off-no-match")

            # The 2nd page of vault meets a 429.
            proxy.limit = (vault, 2)
            switch()
            try:
                until("four pages of vault, one after a 429", lambda: len(pages()) >= 4, 120)
            except RuntimeError:
                shot("switched-on")
                print("vault /messages:", proxy.messages(vault), flush=True)
                raise
            _, off = switch()
            log = proxy.messages(vault)
            print("vault's /messages (wait before it, status, events):", ", ".join(
                f"{e['t0'] - log[i - 1]['t1'] if i else 0:.1f} s {e['status']} {e.get('events', '-')}"
                for i, e in enumerate(log)), flush=True)
            refused = next(i for i, e in enumerate(log) if e.get("status") == 429)
            first, retry = log[refused - 1], log[refused + 1]
            assert retry["from"] == log[refused]["from"], "the refused page is asked again"
            before = log[refused]["t0"] - first["t1"]
            waited = retry["t0"] - log[refused]["t1"]
            print(f"Paced: {before:.1f} s after a fast page; the refused page asked again after {waited:.1f} s "
                  f"(Retry-After {RETRY_AFTER:.0f} s)", flush=True)
            assert PAUSE * 0.9 <= before < PAUSE * 1.7, before
            # Twice the homeserver's wait: the indexer's own, as the SDK
            # asks only once in the browser.
            assert waited >= RETRY_AFTER * 2 - 0.2, waited
            try:
                until("the switch off", lambda: has(MAIN, "off"), 20)
            finally:
                shot("switched-off")
            quiet("switched off", off + 0.5, 20)
            stopped = pages()
            token = stopped[-1]["end"]
            assert token, "vault isn't indexed to its start yet"
            print(f"Switched off after {len(stopped)} pages: no /messages for vault in 20 s", flush=True)

            page.reload(wait_until="commit")
            opened()
            reloaded = time.monotonic()
            until("vault listed again", lambda: has(SIDEBAR, "vault"), 120)
            quiet("still off after a reload", reloaded, 10)
            open_search("aubergine")
            until("no match yet after the reload", lambda: has(MAIN, "no", "matches", "off"), 60)
            on, _ = switch()
            until("vault paged again", lambda: [e for e in pages() if e["t0"] > on], 60)
            resumed = next(e for e in proxy.messages(vault) if e["t0"] > on)
            assert resumed["from"] == token, f"started over: {resumed['from']} != {token}"
            print("Reloaded and switched on: vault's first /messages went on from the token where it stopped",
                  flush=True)
            until("vault's history in", lambda: any(e["t0"] > on and not e.get("end") for e in pages()), 240)
            try:
                # The open search runs again as indexing finishes vault.
                until("the oldest message found", lambda: has(MAIN, "aubergine", "ledger", "enzo")
                      and has(MAIN, "start") and not has(MAIN, "no", "matches"), 60)
            finally:
                shot("found")
            print(f"vault indexed to its start in {len(pages())} pages; the open search found Enzo's oldest "
                  "message for “aubergine” with no click on Load older history, and says it searched vault "
                  "from its start", flush=True)
        except Exception:
            print("Browser title:", page.title(), "errors:", errors[-5:], flush=True)
            print("Browser words:", [w for w, _, _ in words((0, 0, VIEWPORT["width"], VIEWPORT["height"]))],
                  flush=True)
            raise
        assert not errors, errors


if __name__ == "__main__":
    main()
