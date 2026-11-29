"""Background indexing for search in encrypted rooms (ROADMAP N7), live
against a disposable Synapse behind a logging proxy.

Build the debug client (it seeds the profile) and the release client (it
runs the UI). From the checkout:
  uv run -q --python 3.13 --with matrix-synapse --with requests --with websocket-client \
    --with playwright --with pillow python scripts/qa_search_index.py

The test account's encrypted room, vault, gets a long history from Enzo on a
gomuks device after the client's profile is seeded and before the client
runs: an oldest message with "aubergine" in it and 600 after it. The client
never opens vault. A proxy in front of Synapse logs every request (the
client's only way to the homeserver) and answers one of vault's /messages
with a 429. The release client in a private KWin session (as qa_kwin.py
needs) starts with indexing switched off in its profile and must:
- send no /messages for vault while it's off;
- once switched on in the search panel, page vault back with pauses, and
  wait longer after the page that met the 429 (the SDK waits out its
  Retry-After, then the indexer backs off);
- send no more once switched off again mid-way;
- after a restart (still off), send none until switched on, then go on
  from the token where it stopped instead of starting over;
- once vault's history is in, find the oldest message for "aubergine"
  without anyone clicking Load older history, in a search that was open
  before it got there.
--shots DIR keeps the screenshots; UNTETHERED_QA_UI_CLIENT runs another
client build. qa_search_index_web.py is the same test in Chromium.
"""
import argparse
import contextlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import sys
import tempfile
import threading
import time
from urllib.parse import parse_qs, quote, unquote, urlsplit

import requests

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from qa_matrix_sdk import Gomuks, http, register  # noqa: E402
from qa_media_previews import homeserver, interop, tap  # noqa: E402

WINDOW = (0, 0, 1180, 900)
SIDEBAR = (72, 40, 330, 840)
MAIN = (330, 40, 1180, 900)
ENTER = "\ue007"  # WebDriver Return
HISTORY = 600
# engine/search_index.rs: the pause after a fast page, and what counts as slow.
PAUSE = 1.5
RETRY_AFTER = 4.0
HOP = {"host", "content-length", "connection", "keep-alive", "transfer-encoding", "accept-encoding",
       "content-encoding", "proxy-connection", "upgrade", "te", "trailer"}


class Proxy:
    """Forwards everything to Synapse and logs it; answers the nth /messages
    of one room with a 429."""

    def __init__(self, upstream):
        self.upstream = upstream
        self.log = []
        self.lock = threading.Lock()
        self.limit = None  # (room, nth)
        self.local = threading.local()
        proxy = self

        class Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def handle_one(self):
                try:
                    proxy.forward(self)
                except (BrokenPipeError, ConnectionResetError):
                    pass  # the client gave up waiting (a sync it restarted)

            do_GET = do_POST = do_PUT = do_DELETE = do_OPTIONS = handle_one

            def log_message(self, *args):
                pass

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.server.daemon_threads = True
        self.url = f"http://127.0.0.1:{self.server.server_address[1]}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def session(self):
        if not hasattr(self.local, "session"):
            self.local.session = requests.Session()
        return self.local.session

    def messages(self, room):
        with self.lock:
            return [e for e in self.log if e.get("room") == room]

    def forward(self, h):
        length = int(h.headers.get("Content-Length") or 0)
        body = h.rfile.read(length) if length else None
        url = urlsplit(h.path)
        entry = {"t0": time.monotonic(), "method": h.command, "path": url.path}
        # Not a browser's CORS preflight (OPTIONS) before each one.
        match = h.command == "GET" and re.fullmatch(r"/_matrix/client/v3/rooms/([^/]+)/messages", url.path)
        if match:
            query = parse_qs(url.query)
            entry.update(room=unquote(match[1]), dir=(query.get("dir") or [""])[0],
                         **{"from": (query.get("from") or [None])[0]})
        with self.lock:
            self.log.append(entry)
            nth = sum(1 for e in self.log if match and e.get("room") == entry["room"])
            refuse = match and self.limit == (entry["room"], nth)
        if refuse:
            payload = json.dumps({"errcode": "M_LIMIT_EXCEEDED", "error": "Too Many Requests",
                                  "retry_after_ms": int(RETRY_AFTER * 1000)}).encode()
            entry.update(status=429, t1=time.monotonic())
            h.send_response(429)
            # As Synapse's own: without it a browser hides the answer.
            h.send_header("Access-Control-Allow-Origin", "*")
            h.send_header("Content-Type", "application/json")
            h.send_header("Retry-After", str(int(RETRY_AFTER)))
            h.send_header("Content-Length", str(len(payload)))
            h.end_headers()
            h.wfile.write(payload)
            return
        headers = {k: v for k, v in h.headers.items() if k.lower() not in HOP}
        try:
            r = self.session().request(h.command, self.upstream + h.path, data=body, headers=headers,
                                       timeout=300, allow_redirects=False)
        except requests.RequestException:
            entry.update(status=502, t1=time.monotonic())
            h.send_response(502)
            h.send_header("Content-Length", "0")
            h.end_headers()
            return
        entry.update(status=r.status_code, t1=time.monotonic())
        if match and r.status_code == 200:
            answer = r.json()
            entry.update(end=answer.get("end"), events=len(answer.get("chunk") or []))
        content = r.content
        if url.path.endswith("/login") or url.path.startswith("/.well-known/"):
            # Synapse names its own address (public_baseurl) there, and the
            # client would go straight to it.
            content = content.replace(self.upstream.encode(), self.url.encode())
        h.send_response(r.status_code)
        for k, v in r.headers.items():
            if k.lower() not in HOP:
                h.send_header(k, v)
        h.send_header("Content-Length", str(len(content)))
        h.end_headers()
        h.wfile.write(content)


def history(tmp, hs, hdr):
    """The test account's encrypted room, vault, with Enzo's long history from
    a gomuks device: an oldest message with "aubergine" in it and HISTORY
    after it. The room's ID and Enzo's gomuks peer, to close."""
    enzo, enzo_pwd, enzo_hdr = register(hs, "enzo" + secrets.token_hex(3))

    def path(room):
        return f"{hs}/_matrix/client/v3/rooms/{quote(room, safe='')}"

    vault = http("POST", hs + "/_matrix/client/v3/createRoom", headers=hdr, json={
        "name": "vault", "preset": "private_chat", "invite": [enzo], "initial_state": [
            {"type": "m.room.encryption", "state_key": "", "content": {"algorithm": "m.megolm.v1.aes-sha2"}}]
    }).json()["room_id"]
    http("POST", f"{path(vault)}/join", headers=enzo_hdr, json={})

    peer = Gomuks(tmp / "enzo", hs, enzo, enzo_pwd)
    try:
        peer.recovery(enzo_pwd)  # gomuks syncs rooms once its encryption is set up
        peer.joined(vault)
        started = time.monotonic()

        def send(body):
            peer.rpc("send_message", {"room_id": vault, "text": body})

        def sent(body):
            peer.find(body, lambda e: (e.get("decrypted") or {}).get("body") == body
                      and str(e.get("event_id", "")).startswith("$"), timeout=300)

        send("Aubergine ledger opened by Enzo")
        sent("Aubergine ledger opened by Enzo")
        for n in range(HISTORY):
            send(f"vault chatter {n:03}")
            if n % 50 == 49:
                sent(f"vault chatter {n:03}")
        sent(f"vault chatter {HISTORY - 1:03}")
    except BaseException:
        peer.close()
        raise
    print(f"Enzo posted {HISTORY + 1} encrypted messages in vault in {time.monotonic() - started:.0f} s",
          flush=True)
    return vault, peer


def main():
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("--shots", type=Path)
    args = args.parse_args()
    os.umask(0o077)
    tmp = Path(tempfile.mkdtemp(prefix="untethered-index-"))
    synapse = None
    peer = None
    proxy = None
    try:
        synapse, hs = homeserver(tmp)
        proxy = Proxy(hs)
        # The client's session (and so everything it asks) goes through the proxy.
        _, hdr = interop().seed(tmp, proxy.url, encrypted=False)
        vault, peer = history(tmp, hs, hdr)
        # Off at the start: the client must ask nothing until switched on.
        (tmp / "seed" / "search_index.json").write_text(json.dumps({"on": False, "days": None}))
        look(tmp, proxy, vault, args.shots)
        print("PASS: background indexing pages an encrypted room back with pauses, backs off after a 429, "
              "sends nothing while off, resumes from its token after a restart, and makes the oldest "
              "message searchable without Load older history", flush=True)
    finally:
        if peer:
            peer.close()
        if proxy:
            proxy.server.shutdown()
        if synapse:
            synapse.terminate()
            synapse.wait(timeout=20)
        shutil.rmtree(tmp, ignore_errors=True)


def look(tmp, proxy, vault, shots):
    from qa_kwin import KWin
    from qa_native_paste import isolated_env, wait_for
    release = Path(os.environ.get("UNTETHERED_QA_UI_CLIENT") or ROOT / "rust-client/target/release/untethered-iced")
    assert release.is_file(), "cargo build --release first (debug builds panic under synthetic input)"
    os.environ["UNTETHERED_QA_CLIENT"] = str(release)
    ui = tmp / "ui"
    ui.mkdir()
    with contextlib.ExitStack() as stack:
        env = isolated_env(ui, None, "wayland")
        env.update(UNTETHERED_PROFILE=str(tmp / "seed"), UNTETHERED_KEYRING="off")
        kde = KWin(stack, ui, ROOT, None, env=env)

        def place():
            kde.position(wait_for("client window", lambda: kde.window("Untethered"), 60), *WINDOW)

        def shot(name):
            im = kde.capture().crop(WINDOW)
            if shots:
                shots.mkdir(parents=True, exist_ok=True)
                im.save(shots / f"{name}.png")
            return im

        def words(rect):
            return {w.strip(".,:;|?!#“”()…").lower() for w, _, _ in kde.words(rect)}

        def has(rect, *needles):
            found = words(rect)
            return all(n in found for n in needles)

        def at(rect, word, top=0, bottom=10_000):
            return next(((x, y) for w, x, y in kde.words(rect)
                         if w.strip(".,:;|?!#“”()…").lower() == word and top <= y <= bottom), None)

        def pages():
            """vault's answered /messages, oldest first."""
            return [e for e in proxy.messages(vault) if e.get("status") == 200]

        def quiet(label, since, seconds):
            time.sleep(seconds)
            late = [e for e in proxy.messages(vault) if e["t0"] > since]
            assert not late, f"{label}: vault /messages after {since:.1f}: {late}"

        def open_search(query):
            tap(kde, 1080, 51)  # the header's Search
            wait_for("the search panel", lambda: has(MAIN, "return", "timeline", "background"), 20)
            tap(kde, *wait_for("All rooms", lambda: at(MAIN, "all", 60, 140), 10))
            time.sleep(0.5)
            tap(kde, 700, 152)  # the search's field
            kde.select_all()
            kde.type(query)
            kde.keys(("Down", ENTER), ("Up", ENTER))

        def switch():
            """Click the indexing switch: the times just before the click
            and once it surely arrived (the client acts within the click)."""
            spot = wait_for("the indexing switch", lambda: at(MAIN, "index", 150, 330), 10)
            before = time.monotonic()
            tap(kde, *spot)
            return before, time.monotonic()

        place()
        wait_for("media-proof listed", lambda: has(SIDEBAR, "media-proof") and has(SIDEBAR, "vault"), 120)
        quiet("off at start", 0, 15)
        print("Off in the profile: no /messages for vault in the first 15 s", flush=True)

        open_search("aubergine")
        try:
            wait_for("no match yet, and the switch off", lambda: has(MAIN, "no", "matches", "off"), 60)
        finally:
            shot("off-no-match")

        # The 2nd page of vault meets a 429.
        proxy.limit = (vault, 2)
        switch()
        try:
            wait_for("four pages of vault, one after a 429", lambda: len(pages()) >= 4, 120)
        except RuntimeError:
            shot("switched-on")
            print("vault /messages:", proxy.messages(vault), flush=True)
            raise
        _, off = switch()
        log = proxy.messages(vault)
        refused = next(i for i, e in enumerate(log) if e.get("status") == 429)
        first, retry, after = log[refused - 1], log[refused + 1], log[refused + 2]
        assert retry["from"] == log[refused]["from"], "the SDK asks the refused page again"
        waited = retry["t0"] - log[refused]["t1"]
        before = log[refused]["t0"] - first["t1"]
        backed = after["t0"] - retry["t1"]
        print(f"Paced: {before:.1f} s after a fast page; the refused page asked again after {waited:.1f} s "
              f"(Retry-After {RETRY_AFTER:.0f} s); the next page {backed:.1f} s after it", flush=True)
        assert waited >= RETRY_AFTER - 0.2, waited
        assert before < PAUSE * 1.7, before
        assert backed >= PAUSE * 1.9, backed
        try:
            wait_for("the switch off", lambda: has(MAIN, "off"), 20)
        finally:
            shot("switched-off")
        quiet("switched off", off + 0.5, 20)
        stopped = pages()
        token = stopped[-1]["end"]
        assert token, "vault isn't indexed to its start yet"
        print(f"Switched off after {len(stopped)} pages: no /messages for vault in 20 s", flush=True)

        kde.restart_native()
        place()
        restarted = time.monotonic()
        wait_for("vault listed again", lambda: has(SIDEBAR, "vault"), 120)
        quiet("still off after a restart", restarted, 10)
        open_search("aubergine")
        wait_for("no match yet after the restart", lambda: has(MAIN, "no", "matches", "off"), 60)
        on, _ = switch()
        wait_for("vault paged again", lambda: [e for e in pages() if e["t0"] > on], 60)
        resumed = next(e for e in proxy.messages(vault) if e["t0"] > on)
        assert resumed["from"] == token, f"started over: {resumed['from']} != {token}"
        print("Restarted and switched on: vault's first /messages went on from the token where it stopped",
              flush=True)
        wait_for("vault's history in", lambda: any(e["t0"] > on and not e.get("end") for e in pages()), 240)
        try:
            # The open search runs again as indexing finishes vault.
            wait_for("the oldest message found", lambda: has(MAIN, "aubergine", "ledger", "enzo")
                     and has(MAIN, "start") and not has(MAIN, "no", "matches"), 60)
        finally:
            shot("found")
        total = len(pages())
        print(f"vault indexed to its start in {total} pages; the open search found Enzo's oldest message "
              "for “aubergine” with no click on Load older history, and says it searched vault from its start",
              flush=True)


if __name__ == "__main__":
    main()
