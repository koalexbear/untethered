"""Performance budgets (ROADMAP S6): startup time and memory on a large account.

Build the release client (what is measured) and, the first time or after
SEED_VERSION changes, the debug client (it signs the fixture's profile in).
From the checkout:
  uv run --python 3.13 --with matrix-synapse --with requests --with websocket-client \
    --with pillow python scripts/qa_performance.py

The fixture account is in 300 rooms: six spaces (one with a subspace) with
164 channels, 78 group rooms, 50 DMs (18 encrypted) and an encrypted group
room, three invites, avatars, about 9,000 messages with images, replies,
edits, code blocks and reactions, a few long histories (1,500 and 800
messages, ten of 200), unread rooms and 25 rooms with unread mentions. It is
seeded once into a disposable Synapse over the API (rate limits off, rooms
in parallel; gomuks makes the recovery key and sends the encrypted messages,
the debug client signs the profile in) and cached, homeserver and profile
together, under ~/.cache/untethered-qa/perf-seed-v<SEED_VERSION>
(UNTETHERED_QA_PERF_CACHE moves it; --reseed rebuilds it).

Each sample copies the cached homeserver and profile (every copy is the same
device, and its first sync uses up the room keys waiting for it), and runs
the release client in a private KWin session (qa_kwin.py) with its own
PulseAudio null sink. A discarded warm-up sample comes first, so shader and
file caches are warm for every sample. Per sample:
- cold start: the first launch on the signed-in profile, its stores empty,
  so the whole first sync of the account: launch to the room list showing,
  to all 300 rooms listed, and to the first room's timeline showing, wall
  clock and the client's CPU time; then settled and peak memory;
- scrolling a 1,500-message history with images back with Page Up to 1,000
  messages (or its start), then memory;
- opening 20 rooms in a row with Ctrl+K: each room's open to timeline
  time, then memory;
- warm starts (--warm, default 3): relaunching on the now filled profile,
  the same marks, and memory after the first.
The marks come from the client's perf log (rust-client/src/perf.rs,
UNTETHERED_QA_PERF; release builds write it too). Memory is the client
process's VmRSS and VmHWM (/proc/<pid>/status), and its PSS and private
anonymous memory (the heap; smaps_rollup); "settled" is once RSS has
stopped moving for 4 s.

Medians over the samples (--runs, default 3) are checked against
scripts/perf_budgets.json. This machine is shared and often loaded far past
its CPU count by other fixtures. At a load average of 64 on 32 CPUs the
client's wall-clock startup took 3x as long as on a quiet machine and its
CPU time up to 1.65x; at 334, with the machine swapping, the room list took
96 s instead of 0.5 s and 11 s of CPU instead of 0.4 s (reclaiming memory
counts as the process's CPU time), while its memory, swapped-out pages
included, stayed the same. So:
- memory budgets are always judged; the figures count swapped-out pages
  (PSS also moves with what other processes share, so it isn't budgeted);
- timing budgets, wall clock and CPU time alike, only over launches whose
  1-minute load average stayed at or below max_load_per_cpu times the CPU
  count before and after. The script waits up to --quiet-wait seconds for
  that before each sample; with no quiet launch for a budget it reports the
  timings without judging them and exits with status 3, not 0.
A same-session baseline (the base commit's build run alternately) would
judge timings under load too, but needs a second build and twice the time,
and quiet windows come often enough here: load fell from 334 to 5 within
ten minutes. Each result records the load averages it ran under.

--regress runs one sample with a deliberate regression (200 MB of ballast
and 3 s of CPU at startup, perf.rs's hooks) and passes only if the budgets
catch it. --record writes the medians into the budget file's "baseline"
(budgets are edited by hand). --json FILE keeps the results; --keep keeps
the run directories. --check-fixture checks the cached account instead: the
debug client's QA event log (debug builds only) after a cold start, i.e.
that it decrypts the encrypted rooms. UNTETHERED_QA_UI_CLIENT measures
another build. UNTETHERED_BACKEND (gomuks, for seeding) and KWIN_INPUTSYNTH
default to the main checkout's .dev, so a worktree needs no setup.
"""
import argparse
import concurrent.futures
import contextlib
import datetime
import io
import json
import os
from pathlib import Path
import random
import secrets
import shutil
import signal
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from urllib.parse import quote

import requests

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))


def main_checkout():
    """The repository's main checkout (worktrees have no .dev of their own)."""
    try:
        common = subprocess.run(["git", "rev-parse", "--path-format=absolute", "--git-common-dir"], cwd=ROOT,
                                capture_output=True, text=True, check=True).stdout.strip()
        return Path(common).parent
    except (OSError, subprocess.CalledProcessError):
        return ROOT


def dev_tool(env, relative):
    if not os.environ.get(env):
        for base in (ROOT, main_checkout()):
            found = sorted(base.glob(relative))
            if found:
                os.environ[env] = str(found[-1])
                break


dev_tool("UNTETHERED_BACKEND", ".dev/backends/*/gomuks")
if not shutil.which(os.environ.get("KWIN_INPUTSYNTH", "selenium-webdriver-at-spi-inputsynth")):
    dev_tool("KWIN_INPUTSYNTH", ".dev/portal-qa/prefix/bin/selenium-webdriver-at-spi-inputsynth")

from qa_matrix_sdk import SERVER_NAME, free_port  # noqa: E402

SEED_VERSION = 1
BUDGETS = ROOT / "scripts/perf_budgets.json"
RELEASE = Path(os.environ.get("UNTETHERED_QA_UI_CLIENT") or ROOT / "rust-client/target/release/untethered-iced")
DEBUG = Path(os.environ.get("UNTETHERED_QA_CLIENT") or ROOT / "rust-client/target/debug/untethered-iced")
CACHE = Path(os.environ.get("UNTETHERED_QA_PERF_CACHE")
             or Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache") / "untethered-qa")
WINDOW = (0, 0, 1180, 900)
COMPOSER = (700, 847)
CONTROL, ENTER, PAGE_UP = "", "", ""
LONG_ROOM = "atlas-general"
SCROLL_TO = 1000
# The rooms opened in a row: channels in each space, DMs (encrypted and
# not), group rooms and the encrypted group room.
# DMs have no name of their own: the switcher finds them by the person's.
TOUR = ["borealis-design", "cinder-releases", "drift-help", "ember-music", "fjord-dev", "labs-ops",
        "atlas-announcements", "dm-quinn", "lobby-07", "borealis-ops", "dm-ash", "cinder-random", "lobby-31",
        "drift-ideas", "vault", "ember-photos", "dm-wren", "fjord-feedback", "lobby-52", "atlas-docs"]

# ---------------------------------------------------------------------------
# The fixture account


SPACES = [("Atlas", 36), ("Borealis", 32), ("Cinder", 28), ("Drift", 24), ("Ember", 20), ("Fjord", 16)]
SUBSPACE = ("Labs", 8)  # in Atlas
GROUPS = 78
DMS = 50
ENCRYPTED_DMS = 18
CHANNELS = ["general", "announcements", "random", "help", "dev", "design", "ops", "releases", "feedback",
            "ideas", "music", "games", "art", "photos", "events", "offtopic", "support", "meta", "docs",
            "testing", "infra", "mobile", "web", "desktop", "security", "hiring", "books", "food", "travel",
            "pets", "fitness", "movies", "news", "jobs", "showcase", "voice-notes"]
PEOPLE = ["Ash", "Blair", "Casey", "Dana", "Eden", "Finley", "Gray", "Harper", "Indy", "Jules", "Kai", "Lane",
          "Morgan", "Noel", "Oakley", "Parker", "Quinn", "River", "Sage", "Tatum", "Uma", "Vale", "Wren",
          "Xen", "Yael", "Zion", "Arden", "Bowie", "Cyan", "Drew", "Ellis", "Frankie", "Gale", "Hollis",
          "Iris", "Jesse", "Kit", "Lux", "Marlow", "Nico", "Onyx", "Peyton", "Reese", "Rowan", "Shay",
          "Toby", "Unity", "Vic", "Winter", "Zephyr"]
WORDS = ("the a we it this that build release fix test merge review deploy server client room space call "
         "voice video thread message reply edit image upload sync key backup device verify login cache "
         "store render frame scroll timeline list member role channel invite join leave mute deafen "
         "stream screen share link preview emoji reaction sticker pack theme font scale compact window "
         "tray notification sound alert mention unread read marker draft composer search filter today "
         "tomorrow yesterday later soon maybe probably definitely really quite very just still already "
         "again never always often looks works breaks feels seems needs wants makes takes gives keeps "
         "good bad slow fast big small new old odd nice weird broken fine great").split()
EMOJI = ["👍", "❤️", "😂", "🎉", "👀", "🔥", "✅", "🙏", "😮", "🚀"]
LONG = {"atlas-general": 1500, "borealis-general": 800}
MEDIUM = ["cinder-general", "drift-general", "ember-general", "fjord-general", "labs-general",
          "lobby-01", "lobby-02", "lobby-03", "lobby-04", "lobby-05"]


def synapse_dir(path):
    """A generated Synapse configuration in `path` whose paths are relative,
    so the directory runs wherever it's copied to."""
    path.mkdir(parents=True)
    subprocess.run([sys.executable, "-m", "synapse.app.homeserver", "-c", "hs.yaml", "--generate-config",
                    "-H", SERVER_NAME, "--report-stats", "no"], cwd=path, stdout=subprocess.DEVNULL, check=True)
    for name in ("hs.yaml", f"{SERVER_NAME}.log.config"):
        f = path / name
        f.write_text(f.read_text().replace(str(path) + "/", ""))


def start_synapse(path):
    """Run the homeserver in `path` on a free port: its process and URL."""
    port = free_port()
    hs = f"http://127.0.0.1:{port}"
    limit = "{per_second: 10000, burst_count: 10000}"
    (path / "local.yaml").write_text(f"""listeners:
  - port: {port}
    type: http
    tls: false
    bind_addresses: ["127.0.0.1"]
    resources: [{{names: [client, media]}}]
public_baseurl: {hs}/
enable_registration: true
enable_registration_without_verification: true
trusted_key_servers: []
federation_domain_whitelist: []
rc_message: {limit}
rc_room_creation: {limit}
rc_registration: {limit}
rc_joins: {{local: {limit}, remote: {limit}}}
rc_joins_per_room: {limit}
rc_invites: {{per_room: {limit}, per_user: {limit}, per_issuer: {limit}}}
rc_login: {{address: {limit}, account: {limit}, failed_attempts: {limit}}}
rc_presence: {{per_user: {limit}}}
""")
    synapse = subprocess.Popen([sys.executable, "-m", "synapse.app.homeserver", "-c", "hs.yaml", "-c", "local.yaml"],
                               cwd=path, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    for _ in range(600):
        if synapse.poll() is not None:
            raise RuntimeError(f"the homeserver in {path} exited")
        try:
            requests.get(hs + "/_matrix/client/versions", timeout=5).raise_for_status()
            return synapse, hs
        except requests.ConnectionError:
            time.sleep(.1)
    raise RuntimeError("the homeserver didn't start")


def stop(proc, timeout=20):
    if proc and proc.poll() is None:
        proc.terminate()
        try:
            proc.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()


class Api:
    """The client-server API as one user, safe to share between threads."""

    local = threading.local()

    def __init__(self, hs, user_id, token):
        self.hs, self.user_id, self.hdr = hs, user_id, {"Authorization": "Bearer " + token}

    def __call__(self, method, path, **kw):
        session = getattr(Api.local, "session", None) or requests.Session()
        Api.local.session = session
        headers = kw.pop("headers", self.hdr)
        for attempt in range(5):
            r = session.request(method, self.hs + path, headers=headers, timeout=60, **kw)
            if r.status_code == 429 and attempt < 4:
                time.sleep(r.json().get("retry_after_ms", 500) / 1000)
                continue
            r.raise_for_status()
            return r.json()

    def room(self, room, rest):
        return f"/_matrix/client/v3/rooms/{quote(room, safe='')}/{rest}"

    def send(self, room, kind, content):
        return self("PUT", self.room(room, f"send/{kind}/{secrets.token_hex(8)}"), json=content)["event_id"]

    def state(self, room, kind, key, content):
        return self("PUT", self.room(room, f"state/{kind}/{quote(key, safe='')}"), json=content)["event_id"]

    def join(self, room):
        self("POST", f"/_matrix/client/v3/join/{quote(room, safe='')}", json={})

    def create(self, **body):
        return self("POST", "/_matrix/client/v3/createRoom", json=body)["room_id"]

    def upload(self, data, name, mime):
        return self("POST", "/_matrix/media/v3/upload", params={"filename": name}, data=data,
                    headers={**self.hdr, "Content-Type": mime})["content_uri"]


def register(hs, name, pwd):
    r = requests.post(hs + "/_matrix/client/v3/register", timeout=60, json={
        "auth": {"type": "m.login.dummy"}, "username": name, "password": pwd})
    r.raise_for_status()
    auth = r.json()
    return Api(hs, auth["user_id"], auth["access_token"])


def picture(rng, w, h, kind="JPEG"):
    """A made-up photo: a gradient with shapes."""
    from PIL import Image, ImageDraw
    a, b = [tuple(rng.randrange(256) for _ in range(3)) for _ in range(2)]
    im = Image.linear_gradient("L").resize((w, h))
    im = Image.merge("RGB", [im.point(lambda v, i=i: a[i] + (b[i] - a[i]) * v // 255) for i in range(3)])
    d = ImageDraw.Draw(im)
    for _ in range(14):
        x, y = rng.randrange(w), rng.randrange(h)
        r = rng.randrange(10, max(11, min(w, h) // 3))
        fill = tuple(rng.randrange(256) for _ in range(3))
        (d.ellipse if rng.random() < .5 else d.rectangle)([x - r, y - r, x + r, y + r], fill=fill)
    buf = io.BytesIO()
    im.save(buf, kind, quality=85) if kind == "JPEG" else im.save(buf, kind)
    return buf.getvalue()


def sentence(rng):
    n = rng.choice([rng.randint(3, 12)] * 6 + [rng.randint(12, 35)] * 3 + [rng.randint(35, 90)])
    words = [rng.choice(WORDS) for _ in range(n)]
    text = " ".join(words).capitalize()
    if n > 40 and rng.random() < .5:
        cut = n // 2
        text = " ".join(words[:cut]).capitalize() + ".\n\n" + " ".join(words[cut:]).capitalize()
    if rng.random() < .05:
        text += f" https://example.org/notes/{rng.randrange(10**6)}"
    return text + rng.choice([".", "!", "?", ""])


def plan(rng, n, members, images, *, mention=None, mentions=0, reactions=.15):
    """A room's history, oldest first: (sender, kind, data). `members` are Api
    objects; `mention` is the user to mention in the last `mentions` messages."""
    out, senders = [], []
    reacted = set()
    for i in range(n):
        sender = rng.choice(members)
        r = rng.random()
        if images and r < .04:
            out.append((sender, "image", rng.choice(images)))
        elif i and r < .09:
            out.append((sender, "reply", rng.randrange(max(0, i - 30), i)))
        elif r < .13:
            out.append((sender, "code", None))
        else:
            out.append((sender, "text", None))
        senders.append(sender)
        if rng.random() < .02:
            out.append((sender, "edit", i))
        if i and rng.random() < reactions:
            for _ in range(rng.randint(1, 3)):
                target, who, key = rng.randrange(max(0, i - 15), i + 1), rng.choice(members), rng.choice(EMOJI)
                if (target, who.user_id, key) not in reacted:
                    reacted.add((target, who.user_id, key))
                    out.append((who, "react", (target, key)))
    others = [m for m in members if mention and m.user_id != mention[0]] or members
    for _ in range(mentions):
        out.append((rng.choice(others), "mention", None))
    return out


def content(rng, kind, data, ids, mention):
    if kind == "text":
        return "m.room.message", {"msgtype": "m.text", "body": sentence(rng)}
    if kind == "code":
        code = "\n".join(f"let {rng.choice(WORDS)} = {rng.choice(WORDS)}({rng.randrange(100)});"
                         for _ in range(rng.randint(2, 12)))
        return "m.room.message", {"msgtype": "m.text", "body": f"```rust\n{code}\n```",
                                  "format": "org.matrix.custom.html",
                                  "formatted_body": f'<pre><code class="language-rust">{code}</code></pre>'}
    if kind == "image":
        mxc, name, w, h, size = data
        return "m.room.message", {"msgtype": "m.image", "body": name, "url": mxc,
                                  "info": {"mimetype": "image/jpeg", "w": w, "h": h, "size": size}}
    if kind == "reply":
        return "m.room.message", {"msgtype": "m.text", "body": sentence(rng),
                                  "m.relates_to": {"m.in_reply_to": {"event_id": ids[data]}}}
    if kind == "edit":
        body = sentence(rng)
        return "m.room.message", {"msgtype": "m.text", "body": "* " + body,
                                  "m.new_content": {"msgtype": "m.text", "body": body},
                                  "m.relates_to": {"rel_type": "m.replace", "event_id": ids[data]}}
    if kind == "react":
        target, key = data
        return "m.reaction", {"m.relates_to": {"rel_type": "m.annotation", "event_id": ids[target], "key": key}}
    if kind == "mention":
        user, name = mention
        text = sentence(rng)
        return "m.room.message", {
            "msgtype": "m.text", "body": f"{name}: {text}", "m.mentions": {"user_ids": [user]},
            "format": "org.matrix.custom.html",
            "formatted_body": f'<a href="https://matrix.to/#/{user}">{name}</a>: {text}'}
    raise ValueError(kind)


def write_history(rng, room, events, mention):
    ids = []
    for sender, kind, data in events:
        kind_, body = content(rng, kind, data, ids, mention)
        event = sender.send(room, kind_, body)
        if kind in ("text", "code", "image", "reply", "mention"):
            ids.append(event)
    return ids


def drain(gomuks, futures):
    """Keep reading gomuks's WebSocket until `futures` are done: their results."""
    while not all(f.done() for f in futures):
        gomuks.frame(.5)
    return [f.result() for f in futures]


def seed(path):
    """Seed the fixture account into `path` (synapse/, profile/, fixture.json)."""
    from qa_matrix_sdk import Gomuks
    assert DEBUG.is_file(), f"cargo build first: {DEBUG} signs the fixture's profile in"
    rng = random.Random(SEED_VERSION)
    started = time.monotonic()
    synapse_dir(path / "synapse")
    synapse, hs = start_synapse(path / "synapse")
    gomuks = None
    try:
        pwd = secrets.token_urlsafe(18)
        with concurrent.futures.ThreadPoolExecutor(16) as pool:
            accounts = list(pool.map(lambda n: register(hs, n, pwd), ["perf"] + [p.lower() for p in PEOPLE]))
        me, people = accounts[0], dict(zip(PEOPLE, accounts[1:]))
        me_name = "Perf Tester"
        mention = (me.user_id, me_name)

        # gomuks makes cross-signing and the recovery key, then the debug
        # client signs its own device in and verifies it (engine/qa.rs),
        # before the account is in any room: its first launch is cold.
        gomuks = Gomuks(path / "gomuks", hs, "perf", pwd)
        key = gomuks.recovery(pwd)
        fixture = dict(server=hs, username="perf", password=pwd, key=key)
        signer = subprocess.Popen([str(DEBUG)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env={
            **os.environ, "UNTETHERED_PROFILE": str(path / "profile"), "UNTETHERED_QA_SEED": json.dumps(fixture),
            "UNTETHERED_KEYRING": "off"})

        # Meanwhile: names, pictures and the images the histories post.
        def profile(item):
            i, (name, api) = item
            api("PUT", f"/_matrix/client/v3/profile/{quote(api.user_id, safe='')}/displayname",
                json={"displayname": name})
            if i % 4 == 0:
                avatar = api.upload(picture(random.Random(i), 128, 128, "PNG"), "avatar.png", "image/png")
                api("PUT", f"/_matrix/client/v3/profile/{quote(api.user_id, safe='')}/avatar_url",
                    json={"avatar_url": avatar})

        def image(i):
            r = random.Random(1000 + i)
            w, h = r.choice([(1024, 768), (1280, 720), (800, 1000), (640, 480), (1600, 900)])
            data = picture(r, w, h)
            return me.upload(data, f"photo-{i:02d}.jpg", "image/jpeg"), f"photo-{i:02d}.jpg", w, h, len(data)
        with concurrent.futures.ThreadPoolExecutor(16) as pool:
            drain(gomuks, [pool.submit(profile, p) for p in enumerate([(me_name, me), *people.items()])])
            images = drain(gomuks, [pool.submit(image, i) for i in range(30)])
            icons = drain(gomuks, [pool.submit(me.upload, picture(random.Random(2000 + i), 256, 256, "PNG"),
                                               "icon.png", "image/png") for i in range(4)])
        end = time.monotonic() + 400
        while signer.poll() is None and time.monotonic() < end:
            gomuks.frame(.5)
        if signer.poll() != 0:
            signer.kill()
            raise RuntimeError("the debug client couldn't sign the fixture's profile in (engine/qa.rs)")
        print(f"seed: accounts, pictures and the signed-in profile after {time.monotonic() - started:.0f} s",
              flush=True)

        # The rooms: (name, creator, members, encrypted, history length,
        # mentions, space, dm partner). Built in parallel, each in order.
        names = list(people)
        specs, spaces = [], []
        for s, (space, count) in enumerate(SPACES):
            pool_ = [people[names[(s * 8 + k) % len(names)]] for k in range(20)]
            spaces.append((space, pool_, None))
            prefix = space.lower()
            for c in range(count):
                specs.append(dict(name=f"{prefix}-{CHANNELS[c]}", pool=pool_, space=space))
            if space == "Atlas":
                spaces.append((SUBSPACE[0], pool_[:10], "Atlas"))
                specs += [dict(name=f"labs-{CHANNELS[c]}", pool=pool_[:10], space=SUBSPACE[0])
                          for c in range(SUBSPACE[1])]
        specs += [dict(name=f"lobby-{g:02d}", pool=[people[n] for n in rng.sample(names, 12)], space=None)
                  for g in range(1, GROUPS + 1)]
        for d, person in enumerate(names[:DMS]):
            specs.append(dict(name=f"dm-{person.lower()}", pool=[people[person]], space=None, dm=person,
                              encrypted=d < ENCRYPTED_DMS))
        specs.append(dict(name="vault", pool=[people[n] for n in names[40:44]], space=None, encrypted=True))
        mention_rooms = set(rng.sample([s["name"] for s in specs if not s.get("encrypted")], 25))
        unread_rooms = mention_rooms | set(rng.sample([s["name"] for s in specs], 30))
        for s in specs:
            r = random.Random(f"{SEED_VERSION}:{s['name']}")
            s["length"] = LONG.get(s["name"]) or (200 if s["name"] in MEDIUM else
                                                  r.randint(8, 30) if s.get("dm") else r.randint(3, 25))
            s["mentions"] = r.randint(1, 3) if s["name"] in mention_rooms else 0
            s["unread"] = s["name"] in unread_rooms

        space_ids = {}
        for space, _, parent in spaces:
            i = len(space_ids)
            initial = [{"type": "m.room.avatar", "state_key": "", "content": {"url": icons[i]}}] if i < 4 else []
            rid = me.create(name=space, preset="public_chat", creation_content={"type": "m.space"},
                            initial_state=initial, power_level_content_override={"events_default": 100})
            space_ids[space] = rid
            if parent:
                me.state(space_ids[parent], "m.space.child", rid, {"via": [SERVER_NAME]})
        with concurrent.futures.ThreadPoolExecutor(16) as pool:
            drain(gomuks, [pool.submit(m.join, space_ids[space]) for space, pool_, _ in spaces for m in pool_])

        def build(s):
            r = random.Random(f"{SEED_VERSION}:{s['name']}:history")
            encryption = {"type": "m.room.encryption", "state_key": "",
                          "content": {"algorithm": "m.megolm.v1.aes-sha2"}}
            if s.get("dm"):
                partner = s["pool"][0]
                rid = partner.create(preset="trusted_private_chat", is_direct=True, invite=[me.user_id])
                me.join(rid)
                members = [me, partner]
            else:
                creator = me if r.random() < .3 else r.choice(s["pool"])
                members = [me] + r.sample(s["pool"], min(len(s["pool"]), r.randint(2, 7)))
                if creator not in members:
                    members.append(creator)
                rid = creator.create(name=s["name"], preset="public_chat" if not s.get("encrypted")
                                     else "private_chat", topic=sentence(r)[:80],
                                     initial_state=[encryption] if s["name"] == "vault" else [],
                                     invite=[m.user_id for m in members if m is not creator]
                                     if s.get("encrypted") else [])
                for m in members:
                    if m is not creator:
                        m.join(rid)
            if s["space"]:
                me.state(space_ids[s["space"]], "m.space.child", rid, {"via": [SERVER_NAME]})
            length = s["length"] if s["name"] != "vault" else 0
            events = plan(r, length, members, images, mention=mention, mentions=s["mentions"],
                          reactions=.2 if length >= 200 else .05)
            write_history(r, rid, events, mention)
            if s.get("encrypted") and s.get("dm"):
                # Plain history from before encryption was turned on, then
                # encrypted messages from this account's other device.
                partner.state(rid, encryption["type"], "", encryption["content"])
            return s["name"], rid, members

        with concurrent.futures.ThreadPoolExecutor(24) as pool:
            built = drain(gomuks, [pool.submit(build, s) for s in specs])
        rooms = {name: rid for name, rid, _ in built}
        print(f"seed: {len(rooms) + len(space_ids)} rooms with history after {time.monotonic() - started:.0f} s",
              flush=True)

        # Encrypted messages from gomuks (this account's other device): the
        # client gets their keys over to-device on its first sync.
        encrypted = [s["name"] for s in specs if s.get("encrypted")]
        for name in encrypted:
            gomuks.joined(rooms[name], timeout=120)
        time.sleep(2)  # the client's device in gomuks's device list
        sent = []
        for name in encrypted:
            r = random.Random(f"{SEED_VERSION}:{name}:e2e")
            for i in range(250 if name == "vault" else r.randint(4, 8)):
                body = f"{sentence(r)} [{name} {i}]"
                gomuks.rpc("send_message", {"room_id": rooms[name], "text": body})
                sent.append(body)
            if name == "vault":
                for i in range(4):
                    descriptor = gomuks.upload(picture(random.Random(3000 + i), 1024, 768), f"vault-{i}.jpg", True)
                    gomuks.rpc("send_message", {"room_id": rooms[name], "base_content": descriptor, "text": ""})
        waiting = set(sent)
        end = time.monotonic() + 300
        while waiting and time.monotonic() < end:
            gomuks.frame(1)
            for e in gomuks.events:
                body = (e.get("decrypted") or {}).get("body")
                if body in waiting and str(e.get("event_id", "")).startswith("$"):
                    waiting.discard(body)
        assert not waiting, f"gomuks didn't send {len(waiting)} encrypted messages"
        time.sleep(3)  # its Megolm sessions into key backup

        # DMs in m.direct, three invites, and read markers: the newest event
        # in every room but the unread ones (half way down their history).
        me("PUT", f"/_matrix/client/v3/user/{quote(me.user_id, safe='')}/account_data/m.direct",
           json={people[s["dm"]].user_id: [rooms[s["name"]]] for s in specs if s.get("dm")})
        for name in names[-3:]:
            people[name].create(name=f"invite-from-{name.lower()}", preset="private_chat", invite=[me.user_id])

        def mark(s):
            rid = rooms[s["name"]]
            chunk = me("GET", me.room(rid, "messages"), params={"dir": "b", "limit": 100})["chunk"]
            messages = [e["event_id"] for e in chunk if e["type"] in ("m.room.message", "m.room.encrypted")]
            if not messages:
                return
            target = messages[len(messages) // 2 if s["unread"] else 0]
            me("POST", me.room(rid, "read_markers"), json={"m.fully_read": target, "m.read": target})
        with concurrent.futures.ThreadPoolExecutor(16) as pool:
            drain(gomuks, [pool.submit(mark, s) for s in specs])
        joined = me("GET", "/_matrix/client/v3/joined_rooms")["joined_rooms"]
        fixture.update(joined=len(joined), rooms=rooms, spaces=space_ids, user=me.user_id,
                       seed_version=SEED_VERSION, seeded=datetime.datetime.now().isoformat(timespec="seconds"))
        gomuks.close()
        gomuks = None
    finally:
        if gomuks:
            gomuks.close()
        stop(synapse)
    # The client's first launch starts a new sliding sync connection, as
    # after a long time away, however old the cache is.
    with sqlite3.connect(path / "synapse/homeserver.db") as db:
        for (table,) in db.execute("SELECT name FROM sqlite_master WHERE type='table' "
                                   "AND name LIKE 'sliding_sync_connection%'").fetchall():
            db.execute(f"DELETE FROM {table}")
    for leftover in ("homeserver.log", "homeserver.pid"):
        (path / "synapse" / leftover).unlink(missing_ok=True)
    shutil.rmtree(path / "gomuks", ignore_errors=True)
    (path / "fixture.json").write_text(json.dumps(fixture, indent=1))
    print(f"seed: {fixture['joined']} joined rooms, done after {time.monotonic() - started:.0f} s", flush=True)
    return fixture


def seeded(reseed):
    """The cached fixture, seeding it first when needed."""
    path = CACHE / f"perf-seed-v{SEED_VERSION}"
    if reseed and path.exists():
        shutil.rmtree(path)
    if not (path / "fixture.json").is_file():
        CACHE.mkdir(parents=True, exist_ok=True)
        building = Path(tempfile.mkdtemp(prefix=f"perf-seed-v{SEED_VERSION}.", dir=CACHE))
        try:
            seed(building)
            shutil.rmtree(path, ignore_errors=True)
            building.rename(path)
        finally:
            shutil.rmtree(building, ignore_errors=True)
    return path, json.loads((path / "fixture.json").read_text())


# ---------------------------------------------------------------------------
# Measuring


def proc_kb(pid, name, field):
    try:
        for line in Path(f"/proc/{pid}/{name}").read_text().splitlines():
            if line.startswith(field + ":"):
                return int(line.split()[1])
    except (FileNotFoundError, ProcessLookupError):
        pass
    return None


def memory(pid):
    """Resident, proportional and private anonymous memory (the heap,
    without the libraries and drivers other processes share), each with what
    is swapped out, so memory pressure from other processes doesn't hide
    growth; and the peak resident memory."""
    def kb(name, field):
        return proc_kb(pid, name, field) / 1024
    return {"rss_mb": kb("status", "VmRSS") + kb("status", "VmSwap"), "hwm_mb": kb("status", "VmHWM"),
            "pss_mb": kb("smaps_rollup", "Pss") + kb("smaps_rollup", "SwapPss"),
            "anon_mb": kb("smaps_rollup", "Anonymous") + kb("smaps_rollup", "Swap"),
            "swap_mb": kb("status", "VmSwap")}


def load():
    return round(os.getloadavg()[0], 1)


def thread_cpu(pid):
    """CPU time by thread name, in ms (/proc/<pid>/task/*/stat)."""
    tick = 1000 / os.sysconf("SC_CLK_TCK")
    found = {}
    for task in Path(f"/proc/{pid}/task").glob("*"):
        try:
            stat = (task / "stat").read_text()
        except OSError:
            continue
        name, rest = stat[stat.index("(") + 1:stat.rindex(")")], stat[stat.rindex(")") + 2:].split()
        found[name] = found.get(name, 0) + (int(rest[11]) + int(rest[12])) * tick
    return found


def drivers(pid):
    """The graphics drivers the client mapped: which renderer it measured."""
    try:
        maps = Path(f"/proc/{pid}/maps").read_text()
    except FileNotFoundError:
        return []
    found = {Path(line.split()[-1]).name for line in maps.splitlines() if "/" in line}
    return sorted(n for n in found if n.startswith(("libvulkan_", "libnvidia-glcore", "libGLX_", "libEGL_mesa",
                                                    "radeonsi", "iris", "swrast", "libgallium")))


class Client:
    """One launch of the release client on `profile`."""

    launches = 0

    def __init__(self, kde, profile, env, log, events=False):
        Client.launches += 1
        self.kde, self.profile = kde, profile
        self.perf = profile / f"perf-{Client.launches}.jsonl"
        # The QA event log is written by debug builds (engine/qa.rs).
        extra = {"UNTETHERED_QA_EVENTS": str(profile / "qa-events.jsonl")} if events else {}
        self.load_before = load()
        self.t0 = time.time()
        self.proc = subprocess.Popen([str(DEBUG if events else RELEASE)], env={**env, **extra, "UNTETHERED_PROFILE": str(profile),
                                                          "UNTETHERED_QA_PERF": str(self.perf)},
                                     stdout=subprocess.DEVNULL, stderr=log, start_new_session=True)

    def marks(self, stage=None):
        try:
            text = self.perf.read_text()
        except FileNotFoundError:
            return []
        out = []
        for line in text.splitlines():
            try:
                entry = json.loads(line)
            except ValueError:
                continue
            if stage is None or entry["stage"] == stage:
                out.append(entry)
        return out

    def wait(self, what, check, timeout):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            if self.proc.poll() is not None:
                raise RuntimeError(f"the client exited ({self.proc.returncode}) waiting for {what}")
            found = check()
            if found:
                return found
            time.sleep(.05)
        raise RuntimeError(f"timed out waiting for {what}")

    def since(self, mark):
        return mark["at"] - self.t0 * 1000

    def startup(self, rooms):
        """Wait for the room list, all `rooms` listed and the first timeline."""
        first = self.wait("the room list", lambda: next(iter(self.marks("rooms")), None), 240)
        full = self.wait(f"all {rooms} rooms listed",
                         lambda: next((m for m in self.marks("rooms") if m["rooms"] >= rooms), None), 240)
        threads = thread_cpu(self.proc.pid)
        shown = self.wait("the first room's timeline", lambda: next(iter(self.marks("timeline")), None), 240)
        self.load_after = load()
        return {"rooms_ms": self.since(first), "all_rooms_ms": self.since(full), "timeline_ms": self.since(shown),
                "rooms_cpu_ms": first.get("cpu_ms"), "all_rooms_cpu_ms": full.get("cpu_ms"),
                "timeline_cpu_ms": shown.get("cpu_ms"), "first_rooms": first["rooms"], "threads": threads,
                "load": [self.load_before, self.load_after]}

    def settle(self, quiet=4.0, timeout=40.0):
        """Memory once RSS has stayed within 1% for `quiet` seconds."""
        samples = []
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            samples.append((time.monotonic(), proc_kb(self.proc.pid, "status", "VmRSS")))
            recent = [kb for t, kb in samples if t >= samples[-1][0] - quiet]
            if samples[-1][0] - samples[0][0] >= quiet and max(recent) - min(recent) <= max(recent) * .01:
                break
            time.sleep(.25)
        return memory(self.proc.pid)

    def window(self):
        wid = self.wait("the client window", lambda: self.kde.window("Untethered"), 60)
        self.kde.position(wid, *WINDOW)
        from qa_media_previews import tap
        tap(self.kde, *COMPOSER)
        time.sleep(.3)

    def open(self, name, room):
        """Open `name` with Ctrl+K and wait for its timeline: open to timeline, ms."""
        query = name.removeprefix("dm-").capitalize() if name.startswith("dm-") else name
        for attempt in range(3):
            seen = len(self.marks("open"))
            self.kde.keys(("Down", CONTROL), ("Down", "k"), ("Up", "k"), ("Up", CONTROL))
            time.sleep(.5)
            self.kde.type(query)
            time.sleep(.7)
            self.kde.keys(("Down", ENTER), ("Up", ENTER))
            try:
                opened = self.wait(f"{name} opening", lambda: next(
                    (m for m in self.marks("open")[seen:] if m["room"] == room), None), 10)
            except RuntimeError:
                if attempt == 2:
                    raise
                self.kde.keys(("Down", ""), ("Up", ""))  # Escape
                continue
            shown = self.wait(f"{name}'s timeline", lambda: next(
                (m for m in self.marks("timeline") if m["room"] == room and m["at"] >= opened["at"]), None), 60)
            return shown["at"] - opened["at"]

    def scroll(self, room, target, timeout=180):
        """Page Up through `room`'s history until `target` messages are loaded
        or its start: how many are loaded, whether it's the start, and the
        wall-clock and CPU time from the first key to the last page."""
        began = time.time()
        end = time.monotonic() + timeout
        loaded, start = 0, False
        cpu_before = self.marks()[-1].get("cpu_ms")
        while time.monotonic() < end:
            self.kde.actions("key", [a for _ in range(6) for a in (
                {"type": "keyDown", "value": PAGE_UP}, {"type": "keyUp", "value": PAGE_UP},
                {"type": "pause", "duration": 200})])
            history = [m for m in self.marks() if m["stage"] in ("timeline", "history") and m["room"] == room]
            if history:
                loaded, start = history[-1]["messages"], history[-1].get("start", False)
            if loaded >= target or start:
                break
        last = history[-1]
        return loaded, start, last["at"] - began * 1000, last.get("cpu_ms", 0) - (cpu_before or 0)

    def quit(self):
        try:
            os.killpg(self.proc.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        try:
            self.proc.wait(timeout=15)
        except subprocess.TimeoutExpired:
            os.killpg(self.proc.pid, signal.SIGKILL)
            self.proc.wait()


def decryption(profile):
    """From the QA event log: (encrypted events, ones never decrypted)."""
    from qa_events import entries
    events = [e for e in entries(profile) if e["encrypted"]]
    clear = {e["event_id"] for e in events if e["type"] != "m.room.encrypted"}
    return len({e["event_id"] for e in events}), len({e["event_id"] for e in events} - clear)


def sample(n, cache, fixture, kde, env, work, *, warm, full=True, events=False):
    """One sample on fresh copies of the cached homeserver and profile."""
    run = work / f"sample-{n}"
    run.mkdir()
    subprocess.run(["cp", "-a", "--reflink=auto", str(cache / "synapse"), str(cache / "profile"), str(run)],
                   check=True)
    synapse, hs = start_synapse(run / "synapse")
    log = (run / "client.log").open("w")
    result = {"sample": n}
    try:
        session = run / "profile/matrix-sdk/session.json"
        saved = json.loads(session.read_text())
        saved["homeserver"] = hs + "/"
        session.write_text(json.dumps(saved))
        rooms = fixture["joined"]

        client = Client(kde, run / "profile", env, log, events)
        try:
            result["cold"] = client.startup(rooms)
            result["cold"]["memory"] = client.settle()
            result["drivers"] = drivers(client.proc.pid)
            if events:
                time.sleep(20)
                total, failed = decryption(run / "profile")
                print(f"  debug client's QA event log: {total} encrypted events synced, {failed} never decrypted",
                      flush=True)
                return result
            print(f"  cold start: list {result['cold']['rooms_ms']:.0f} ms, all {rooms} rooms "
                  f"{result['cold']['all_rooms_ms']:.0f} ms, timeline {result['cold']['timeline_ms']:.0f} ms "
                  f"(CPU {result['cold']['timeline_cpu_ms']:.0f} ms), settled RSS "
                  f"{result['cold']['memory']['rss_mb']:.0f} MB, load {result['cold']['load']}", flush=True)
            if not full:
                return result
            client.window()
            long_room = fixture["rooms"][LONG_ROOM]
            client.open(LONG_ROOM, long_room)
            before = load()
            loaded, start, wall, cpu = client.scroll(long_room, SCROLL_TO)
            result["scrolled"] = {"messages": loaded, "start": start, "ms": wall, "cpu_ms": cpu,
                                  "load": [before, load()], "memory": client.settle()}
            print(f"  scrolled {LONG_ROOM} back to {loaded} messages in {wall / 1000:.1f} s (CPU {cpu:.0f} ms): RSS "
                  f"{result['scrolled']['memory']['rss_mb']:.0f} MB, peak {result['scrolled']['memory']['hwm_mb']:.0f} MB",
                  flush=True)
            opens = {}
            before = load()
            for name in TOUR:
                opens[name] = client.open(name, fixture["rooms"][name])
            result["tour"] = {"open_ms": opens, "load": [before, load()], "memory": client.settle()}
            print(f"  opened {len(TOUR)} rooms: median {statistics.median(opens.values()):.0f} ms, slowest "
                  f"{max(opens.values()):.0f} ms; RSS {result['tour']['memory']['rss_mb']:.0f} MB, peak "
                  f"{result['tour']['memory']['hwm_mb']:.0f} MB", flush=True)
        finally:
            client.quit()

        result["warm"] = []
        for w in range(warm):
            client = Client(kde, run / "profile", env, log)
            try:
                started = client.startup(rooms)
                if w == 0:
                    started["memory"] = client.settle()
                result["warm"].append(started)
                print(f"  warm start: list {started['rooms_ms']:.0f} ms, timeline {started['timeline_ms']:.0f} ms "
                      f"(CPU {started['timeline_cpu_ms']:.0f} ms)"
                      + (f", settled RSS {started['memory']['rss_mb']:.0f} MB" if w == 0 else "")
                      + f", load {started['load']}", flush=True)
            finally:
                client.quit()
        return result
    finally:
        log.close()
        stop(synapse)


# ---------------------------------------------------------------------------
# Budgets


def metrics(samples, max_load):
    """The medians the budgets name: {metric: (median, values, how)}, `how`
    being "memory" (always judged), "quiet" (a timing, from the launches
    whose load stayed within max_load), "load" (a timing with no such
    launch: not judged) or "report" (never budgeted)."""
    found = {}

    def add(name, value, quiet):
        found.setdefault(name, []).append((value, quiet))

    for s in samples:
        for phase, launches in (("cold", [s["cold"]]), ("warm", s.get("warm", []))):
            for launch in launches:
                quiet = max(launch["load"]) <= max_load
                for key in ("rooms_ms", "all_rooms_ms", "timeline_ms"):
                    add(f"startup.{phase}.{key}", launch[key], quiet)
                    cpu = key.replace("_ms", "_cpu_ms")
                    add(f"startup.{phase}.{cpu}", launch[cpu], quiet)
                for key, value in launch.get("memory", {}).items():
                    add(f"memory.{phase}.{key}", value, None)
        if "scrolled" in s:
            for key, value in s["scrolled"]["memory"].items():
                add(f"memory.scrolled.{key}", value, None)
            # Paced by the Page Up keys, so reported, never budgeted.
            add("scroll.paced_ms", s["scrolled"]["ms"], "report")
            add("scroll.cpu_ms", s["scrolled"]["cpu_ms"], max(s["scrolled"]["load"]) <= max_load)
        if "tour" in s:
            for key, value in s["tour"]["memory"].items():
                add(f"memory.rooms20.{key}", value, None)
            quiet = max(s["tour"]["load"]) <= max_load
            add("open.median_ms", statistics.median(s["tour"]["open_ms"].values()), quiet)
            add("open.max_ms", max(s["tour"]["open_ms"].values()), quiet)
    out = {}
    for name, values in found.items():
        every = [v for v, _ in values]
        kinds = {q for _, q in values}
        quiet = [v for v, q in values if q is True]
        if None in kinds:
            how, use = "memory", every
        elif "report" in kinds:
            how, use = "report", every
        elif quiet:
            how, use = "quiet", quiet
        else:
            how, use = "load", every
        out[name] = (statistics.median(use), every, how)
    return out


def check(found, budgets):
    """Print each metric against its budget: the failures."""
    failed = []
    print(f"{'metric':32} {'median':>9} {'range':>13} {'budget':>9}  verdict", flush=True)
    for name, (median, values, how) in sorted(found.items()):
        budget = budgets.get(name)
        unit = "MB" if name.startswith("memory.") else "ms"
        if budget is None or how == "report":
            verdict = ""
        elif how == "load":
            verdict = "not judged (load)"
        elif median > budget:
            verdict = "OVER BUDGET"
            failed.append(name)
        else:
            verdict = "ok"
        span = f"{min(values):.0f}-{max(values):.0f}"
        print(f"{name:32} {median:>7.0f}{unit} {span:>13} "
              f"{(f'{budget:.0f}{unit}' if budget is not None else ''):>9}  {verdict}", flush=True)
    return failed


def quiet_wait(max_load, timeout):
    end = time.monotonic() + timeout
    while load() > max_load and time.monotonic() < end:
        time.sleep(5)


def main():
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("--runs", type=int)
    args.add_argument("--warm", type=int)
    args.add_argument("--regress", action="store_true")
    args.add_argument("--record", action="store_true")
    args.add_argument("--reseed", action="store_true")
    args.add_argument("--seed-only", action="store_true")
    args.add_argument("--quiet-wait", type=float, default=600)
    args.add_argument("--json", type=Path)
    args.add_argument("--keep", action="store_true")
    args.add_argument("--check-fixture", action="store_true")
    args = args.parse_args()
    runs = args.runs or (1 if args.regress else 3)
    warm = args.warm if args.warm is not None else (1 if args.regress else 3)
    config = json.loads(BUDGETS.read_text())
    max_load = config["max_load_per_cpu"] * os.cpu_count()
    os.umask(0o077)

    cache, fixture = seeded(args.reseed)
    print(f"Fixture: {fixture['joined']} rooms (seed v{SEED_VERSION}, {fixture['seeded']}) in {cache}", flush=True)
    if args.seed_only:
        return 0
    assert RELEASE.is_file(), f"cargo build --release first: {RELEASE} is what's measured"
    regression = {}
    if args.regress:
        regression = {"UNTETHERED_QA_BALLAST_MB": str(config["regress"]["ballast_mb"]),
                      "UNTETHERED_QA_START_DELAY_MS": str(config["regress"]["start_delay_ms"])}
        print(f"Deliberate regression: {regression}", flush=True)

    from qa_kwin import KWin
    from qa_native_paste import child, isolated_env, wait_for
    work = Path(tempfile.mkdtemp(prefix="run.", dir=CACHE))
    samples = []
    try:
        with contextlib.ExitStack() as stack:
            ui = work / "ui"
            ui.mkdir()
            env = isolated_env(ui, None, "wayland")
            for key in ("UNTETHERED_QA_EVENTS", "UNTETHERED_QA_LAYOUT"):
                env.pop(key, None)
            sock = Path(env["XDG_RUNTIME_DIR"]) / "qa-pulse"
            env.update(UNTETHERED_KEYRING="off", PULSE_SERVER="unix:" + str(sock), PULSE_SINK="QASpeaker",
                       GST_REGISTRY=str(CACHE / "gst-registry.bin"))
            pulse = stack.enter_context(child([
                "pulseaudio", "-n", "--daemonize=no", "--exit-idle-time=-1", "--use-pid-file=no",
                f"--load=module-native-protocol-unix socket={sock} auth-anonymous=1",
                "--load=module-null-sink sink_name=QASpeaker rate=48000 channels=2"], env))
            wait_for("private PulseAudio", lambda: pulse.poll() is None and sock.is_socket(), 20)
            # KWin starts a client of its own; this script launches them.
            ui_client = os.environ.get("UNTETHERED_QA_UI_CLIENT")
            os.environ["UNTETHERED_QA_UI_CLIENT"] = shutil.which("true")
            try:
                kde = KWin(stack, ui, ROOT, None, env=env)
            finally:
                if ui_client is None:
                    del os.environ["UNTETHERED_QA_UI_CLIENT"]
                else:
                    os.environ["UNTETHERED_QA_UI_CLIENT"] = ui_client
            env = {**kde.env, **regression}
            print(f"Release client {RELEASE} ({datetime.datetime.fromtimestamp(RELEASE.stat().st_mtime):%F %T}); "
                  f"{os.cpu_count()} CPUs, wall-clock judged at load ≤ {max_load:.0f}", flush=True)
            print("Warm-up sample (discarded):", flush=True)
            warmup = sample(0, cache, fixture, kde, env, work, warm=0, full=False)
            print(f"  graphics drivers: {', '.join(warmup['drivers']) or 'none found'}", flush=True)
            if args.check_fixture:
                print("Fixture check (debug client, its timings don't count):", flush=True)
                sample(1, cache, fixture, kde, env, work, warm=0, full=False, events=True)
                return 0
            for n in range(1, runs + 1):
                if load() > max_load:
                    print(f"Load {load()} > {max_load:.0f}: waiting up to {args.quiet_wait:.0f} s", flush=True)
                    quiet_wait(max_load, args.quiet_wait)
                print(f"Sample {n}/{runs} (load {os.getloadavg()[0]:.1f}, {os.getloadavg()[1]:.1f}, "
                      f"{os.getloadavg()[2]:.1f}):", flush=True)
                samples.append(sample(n, cache, fixture, kde, env, work, warm=warm))
    finally:
        if args.keep:
            print(f"Kept {work}", flush=True)
        else:
            shutil.rmtree(work, ignore_errors=True)

    found = metrics(samples, max_load)
    failed = check(found, config["budgets"])
    commit = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=ROOT, capture_output=True,
                            text=True).stdout.strip()
    record = {"date": datetime.date.today().isoformat(), "commit": commit, "seed_version": SEED_VERSION,
              "runs": runs, "warm": warm, "cpus": os.cpu_count(), "regression": regression,
              # Per sample: the cold start's load averages | each warm start's.
              "loads": [" | ".join(" ".join(f"{v:g}" for v in launch["load"])
                                   for launch in [s["cold"], *s.get("warm", [])]) for s in samples],
              "medians": {k: round(v[0], 1) for k, v in found.items()}}
    if args.json:
        args.json.write_text(json.dumps({**record, "samples": samples}, indent=1))
    if args.record and not args.regress:
        config["baseline"] = record
        BUDGETS.write_text(json.dumps(config, indent=1, ensure_ascii=False) + "\n")
        print(f"Recorded the medians as the baseline in {BUDGETS.relative_to(ROOT)}", flush=True)
    if args.regress:
        if failed:
            print(f"PASS: the deliberate regression fails {len(failed)} budgets: {', '.join(failed)}", flush=True)
            return 0
        print("FAIL: the deliberate regression stayed within every budget", flush=True)
        return 1
    if failed:
        print(f"FAIL: {len(failed)} over budget: {', '.join(failed)}", flush=True)
        return 1
    unjudged = [k for k, v in found.items() if v[2] == "load" and k in config["budgets"]]
    if unjudged:
        print(f"NOT JUDGED: memory within budget, but no launch ran at load ≤ {max_load:.0f}, so "
              f"{len(unjudged)} timing budgets weren't judged; run again when the machine is quieter", flush=True)
        return 3
    print("PASS: within every budget", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
