"""Moderation history and join links (ROADMAP C3), live against a disposable Synapse.

Build the debug client (it seeds the profile) and the release client (it
runs the UI). From the checkout:
  uv run --python 3.13 --with matrix-synapse --with requests --with websocket-client \
    --with playwright --with pillow python scripts/qa_moderation_log.py

Enzo creates a space, Workshop (address #workshop), with the channels
general and random. The test account, Quinn, is a Moderator (50) in all
three; Mira, Nora and Vic are members. Over the client-server API, standing
in for Element, Enzo kicks Mira from general ("Too loud"), bans Vic from
Workshop and general ("Spam links"), makes Nora a Moderator, changes the
topic and invites Zed. The release client in a private KWin session (as
qa_kwin.py needs) opens Server Settings and must:
- Audit Log: show the kick and the ban with their reasons, and Nora's role
  change by C2's role names; filter to Kick Member and to Ban Member;
- Bans: list Vic, banned from the server and #general for spam, and unban
  him: he is no longer banned in either room, as Enzo reads it, and the log
  shows Quinn's unban;
- Invites: show #workshop as the main address; add #makers, which then
  resolves to Workshop in the room directory and is published in
  m.room.canonical_alias; remove it, after which `/directory/room` doesn't
  find it; revoke Zed's invite: Zed's own sync then reports the room as left,
  and the page no longer lists him;
- once Enzo makes Quinn an ordinary member, show Bans and Invites
  read-only (no Unban, Add Address, Remove or Revoke) while Wes's new ban,
  Zed's new invite and the log still show.
--shots DIR keeps the screenshots; UNTETHERED_QA_UI_CLIENT runs another
client build. From a worktree, point UNTETHERED_BACKEND (the seed step) at
the main checkout's `.dev/backends/…/gomuks`.
"""
import argparse
import contextlib
import os
from pathlib import Path
import secrets
import shutil
import sys
import tempfile
import time
from urllib.parse import quote

import requests

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from qa_matrix_sdk import SERVER_NAME, http, register  # noqa: E402
from qa_media_previews import homeserver, interop, tap  # noqa: E402
from qa_ui import clean, read  # noqa: E402

WINDOW = (0, 0, 1180, 900)
TITLE_BAR = 28
SIDEBAR = (72, 40, 330, 840)
RAIL_X = 36
FIRST_SPACE = 186
RAIL_STEP = 56
# Server Settings: the tabs left of this, the page right of it.
NAV = (0, 40, 400, 900)
PAGE = (400, 40, 1180, 900)
ESCAPE = ""  # WebDriver's Escape key
LIMIT = "{per_second: 1000, burst_count: 1000}"
EXTRA = (f"rc_invites: {{per_room: {LIMIT}, per_user: {LIMIT}, per_issuer: {LIMIT}}}\n"
         f"rc_registration: {LIMIT}\n")


def main():
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("--shots", type=Path)
    args = args.parse_args()
    os.umask(0o077)
    tmp = Path(tempfile.mkdtemp(prefix="untethered-moderation-"))
    synapse = None
    try:
        synapse, hs = homeserver(tmp, EXTRA)
        _, hdr = interop().seed(tmp, hs, encrypted=False)
        api = hs + "/_matrix/client/v3"
        me = http("GET", api + "/account/whoami", headers=hdr).json()["user_id"]
        accounts = {}
        for name in ("Enzo", "Mira", "Nora", "Vic", "Zed", "Wes"):
            user, _, headers = register(hs, name.lower() + secrets.token_hex(3))
            http("PUT", f"{api}/profile/{quote(user, safe='')}/displayname", headers=headers,
                 json={"displayname": name})
            accounts[name] = (user, headers)
        http("PUT", f"{api}/profile/{quote(me, safe='')}/displayname", headers=hdr, json={"displayname": "Quinn"})
        enzo, enzo_hdr = accounts["Enzo"]
        mira, mira_hdr = accounts["Mira"]
        nora, nora_hdr = accounts["Nora"]
        vic, vic_hdr = accounts["Vic"]
        zed, zed_hdr = accounts["Zed"]
        wes, wes_hdr = accounts["Wes"]

        def path(room):
            return f"{api}/rooms/{quote(room, safe='')}"

        def create(headers, **body):
            return http("POST", api + "/createRoom", headers=headers, json=body).json()["room_id"]

        def put_state(headers, room, kind, key, content):
            return http("PUT", f"{path(room)}/state/{kind}/{quote(key, safe='')}", headers=headers, json=content)

        def state(room, kind, key="", headers=enzo_hdr):
            """A state event's content as Enzo reads it."""
            r = requests.get(f"{path(room)}/state/{kind}/{quote(key, safe='')}", headers=headers, timeout=10)
            return r.json() if r.status_code == 200 else None

        def membership(room, user):
            return (state(room, "m.room.member", user) or {}).get("membership")

        def post(headers, room, action, **body):
            return http("POST", f"{path(room)}/{action}", headers=headers, json=body)

        def levels(room, user, level):
            content = state(room, "m.room.power_levels")
            if level is None:
                content["users"].pop(user, None)
            else:
                content["users"][user] = level
            put_state(enzo_hdr, room, "m.room.power_levels", "", content)

        moderator = {"users": {enzo: 100, me: 50}}
        common = dict(preset="private_chat", room_version="10", invite=[me, mira, nora, vic, wes],
                      power_level_content_override=moderator)
        workshop = create(enzo_hdr, name="Workshop", creation_content={"type": "m.space"},
                          room_alias_name="workshop", **common)
        general = create(enzo_hdr, name="general", **common)
        random_ = create(enzo_hdr, name="random", **common)
        for child in (general, random_):
            put_state(enzo_hdr, workshop, "m.space.child", child, {"via": [SERVER_NAME]})
            put_state(enzo_hdr, child, "m.space.parent", workshop, {"via": [SERVER_NAME], "canonical": True})
        for headers in (hdr, mira_hdr, nora_hdr, vic_hdr, wes_hdr):
            for room in (workshop, general, random_):
                post(headers, room, "join")
        alias = f"#workshop:{SERVER_NAME}"
        assert state(workshop, "m.room.canonical_alias") == {"alias": alias}

        # Another client's moderation, which the log must show.
        post(enzo_hdr, general, "kick", user_id=mira, reason="Too loud")
        for room in (workshop, general):
            post(enzo_hdr, room, "ban", user_id=vic, reason="Spam links")
        levels(workshop, nora, 50)
        put_state(enzo_hdr, workshop, "m.room.topic", "", {"topic": "Making things together"})
        post(enzo_hdr, workshop, "invite", user_id=zed)
        print(f"Synapse at {hs}: {enzo} owns Workshop ({alias}) with general and random; {me} (Quinn) is a "
              f"Moderator. Enzo kicked Mira from general and banned Vic from Workshop and general, made Nora a "
              f"Moderator and invited Zed", flush=True)

        def directory(name):
            r = requests.get(f"{api}/directory/room/{quote(name, safe='')}", headers=zed_hdr, timeout=10)
            return r.json().get("room_id") if r.status_code == 200 else r.status_code

        zed_since = {}

        def zed_sync(section):
            """Workshop is in `section` of Zed's own client's next sync. The
            first is an initial sync; the rest follow on from it (Synapse
            caches an initial sync's answer for minutes)."""
            params = {"timeout": 0, **zed_since}
            body = http("GET", api + "/sync", headers=zed_hdr, params=params).json()
            zed_since["since"] = body["next_batch"]
            return workshop in body.get("rooms", {}).get(section, {})

        def demote():
            """Enzo makes Quinn an ordinary member everywhere, bans Wes and
            invites Zed again."""
            for room in (workshop, general, random_):
                levels(room, me, None)
            post(enzo_hdr, workshop, "ban", user_id=wes, reason="Raiding")
            post(enzo_hdr, workshop, "invite", user_id=zed)

        rooms = dict(workshop=workshop, general=general, random=random_)
        people = dict(me=me, vic=vic, zed=zed, wes=wes)
        calls = dict(state=state, membership=membership, directory=directory, zed_sync=zed_sync,
                     demote=demote, alias=alias)
        look(tmp, args.shots, rooms, people, calls)
        print("PASS: the Audit Log shows another client's kick and ban with their reasons and a role change, "
              "and filters them; Unban lifts Vic's bans in both rooms; an address added here resolves and "
              "stops resolving once removed; a revoked invite leaves the invitee's sync; Bans and Invites are "
              "read-only for an ordinary member", flush=True)
    finally:
        if synapse:
            synapse.terminate()
            synapse.wait(timeout=20)
        shutil.rmtree(tmp, ignore_errors=True)


def look(tmp, shots, rooms, people, calls):
    from qa_kwin import KWin
    from qa_native_paste import isolated_env, wait_for
    release = Path(os.environ.get("UNTETHERED_QA_UI_CLIENT") or ROOT / "rust-client/target/release/untethered-iced")
    assert release.is_file(), "cargo build --release first (debug builds panic under synthetic input)"
    os.environ["UNTETHERED_QA_CLIENT"] = str(release)
    state, membership, directory = calls["state"], calls["membership"], calls["directory"]
    ui = tmp / "ui"
    ui.mkdir()
    with contextlib.ExitStack() as stack:
        env = isolated_env(ui, None, "wayland")
        env.update(UNTETHERED_PROFILE=str(tmp / "seed"), UNTETHERED_KEYRING="off")
        kde = KWin(stack, ui, ROOT, None, env=env)
        client = wait_for("client window", lambda: kde.window("Untethered"), 60)
        kde.position(client, *WINDOW)

        def grab():
            return kde.capture().crop(WINDOW).convert("RGB")

        def shot(name):
            im = grab()
            if shots:
                shots.mkdir(parents=True, exist_ok=True)
                im.save(shots / f"moderation-{name}.png")
            return im

        def words(rect=WINDOW):
            """Cleaned words in `rect`, grey ones too (read at four times
            their size)."""
            x0, y0, x1, y1 = rect
            return [(clean(w), x, y) for w, x, y in read(grab(), sidebar=True, dialogs=False)
                    if x0 <= x < x1 and y0 <= y < y1]

        def exact(text, rect=WINDOW):
            """The topmost place `text` reads in `rect`."""
            found = [(y, x) for w, x, y in words(rect) if w == text]
            return (min(found)[1], min(found)[0]) if found else None

        def phrase(*parts, rect=PAGE, gap=260):
            """Where `parts` read in order on one line."""
            ws = words(rect)
            for w, x, y in sorted(ws, key=lambda v: v[2]):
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

        def on_row(text, row, rect=PAGE, right_of=0):
            """`text` on the line of `row` (a (x, y)) or the card's next
            lines, right of `right_of`."""
            return next(((x, y) for w, x, y in words(rect) if w == text and -12 < y - row[1] < 30 and x > right_of),
                        None)

        def address(alias):
            """Where the row of `alias` (cleaned, without its #) starts: the
            word with Copy Link on its line, not a note naming it."""
            ws = words(PAGE)
            for w, x, y in sorted(ws, key=lambda v: v[2]):
                if w == alias and any(v == "copy" and abs(vy - y - 8) < 14 and vx > 800 for v, vx, vy in ws):
                    return x, y
            return None

        def away():
            kde.actions("pointer", [{"type": "pointerMove", "x": 760, "y": 640}])
            time.sleep(0.4)

        def chord(*keys):
            kde.keys(*[("Down", k) for k in keys], *[("Up", k) for k in reversed(keys)])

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
            def item():
                return phrase("server", "settings", rect=(72, TITLE_BAR + 48, 330, TITLE_BAR + 320))
            if not item():
                tap(kde, 72 + 80, TITLE_BAR + 24)
            tap(kde, *wait_for("Server Settings in the server menu", item, 15))
            wait_for("the settings page", lambda: phrase("server", "overview"), 15)
            away()

        def close_settings():
            chord(ESCAPE)
            wait_for("the settings page closed", lambda: not exact("esc", PAGE), 10)

        def tab(*name):
            """A tab of Server Settings, by its words."""
            tap(kde, *wait_for(f"the {' '.join(name)} tab", lambda: phrase(*name, rect=NAV), 10))
            away()

        def pick(current, choice):
            """In the picker that shows `current`, pick `choice` (both word
            tuples): the menu's entry off the picker's line."""
            at = wait_for(f"the {' '.join(current)} picker", lambda: phrase(*current), 10)
            tap(kde, *at)

            def entry():
                ws = words(PAGE)
                for w, x, y in ws:
                    if w != choice[0] or abs(y - at[1]) < 12 or abs(x - at[0]) > 140:
                        continue
                    if phrase(*choice, rect=(x - 4, y - 10, x + 300, y + 10)):
                        return x, y
                return None
            tap(kde, *wait_for(f"{' '.join(choice)} in the menu", entry, 10))
            away()

        def button_on(name, label, right_of=900):
            """The `label` button on `name`'s row."""
            row = wait_for(f"{name}'s row", lambda: exact(name), 15)
            return wait_for(f"{label} on {name}'s row", lambda: on_row(label, row, right_of=right_of), 10)

        workshop, general = rooms["workshop"], rooms["general"]
        vic, zed, wes = people["vic"], people["zed"], people["wes"]
        server = SERVER_NAME.lower()

        def steps():
            open_space("general", "random")
            shot("workshop")
            open_settings()

            # Audit Log: another client's kick and ban, with their reasons.
            tab("audit", "log")
            try:
                wait_for("Enzo's ban", lambda: phrase("enzo", "banned", "vic"), 30)
                wait_for("the ban's reason", lambda: phrase("reason", "spam", "links"), 10)
                wait_for("Nora's role change", lambda: phrase("changed", "nora's", "role"), 10)
                assert phrase("member", "to", "moderator"), "the role change isn't named by role"
            finally:
                shot("log")
            # The kick is older than a screenful: the filter brings it up.
            pick(("all", "actions"), ("kick", "member"))
            try:
                wait_for("Enzo's kick", lambda: phrase("enzo", "kicked", "mira"), 15)
                wait_for("the kick's reason", lambda: phrase("reason", "too", "loud"), 10)
                assert not phrase("enzo", "banned"), "Kick Member shows a ban"
            finally:
                shot("log-kicks")
            pick(("kick", "member"), ("ban", "member"))
            try:
                wait_for("only bans", lambda: phrase("enzo", "banned", "vic") and not phrase("enzo", "kicked"), 15)
            finally:
                shot("log-bans")
            pick(("ban", "member"), ("all", "actions"))
            print("UI: the Audit Log shows Enzo's kick of Mira (Reason: Too loud), his ban of Vic (Reason: Spam "
                  "links) and Nora's role change from Member to Moderator; Kick Member and Ban Member filter them",
                  flush=True)

            # Bans: Vic, then unbanned here.
            tab("bans")
            try:
                wait_for("Vic's ban", lambda: exact("vic"), 20)
                wait_for("where and why", lambda: phrase("reason", "spam", "links"), 10)
                assert phrase("banned", "from", "the", "server"), "the ban doesn't say where"
            finally:
                shot("bans")
            tap(kde, *button_on("vic", "unban"))
            for room in (workshop, general):
                wait_for(f"Vic unbanned in {room}", lambda r=room: membership(r, vic) == "leave", 20)
            try:
                wait_for("the empty ban list", lambda: phrase("nobody", "is", "banned"), 20)
            finally:
                shot("unbanned")
            tab("audit", "log")
            try:
                wait_for("Quinn's unban in the log", lambda: phrase("quinn", "unbanned", "vic"), 30)
            finally:
                shot("log-unban")
            print("Matrix: Vic's membership in Workshop and general is leave after Unban; the log shows Quinn "
                  "unbanned Vic", flush=True)

            # Invites: addresses and Zed's invite.
            tab("invites")
            try:
                wait_for("#workshop", lambda: address(f"workshop:{server}"), 20)
                wait_for("the main address", lambda: phrase("main", "address"), 10)
                wait_for("Zed's invite", lambda: exact("zed"), 10)
            finally:
                shot("invites")
            # The field fills the row left of Add Address and ":server".
            add = wait_for("Add Address", lambda: phrase("add", "address"), 10)
            tap(kde, add[0] - 300, add[1])
            time.sleep(0.4)
            kde.type("makers")
            tap(kde, *wait_for("Add Address", lambda: phrase("add", "address"), 10))
            away()
            makers = f"#makers:{SERVER_NAME}"
            wait_for("#makers in the directory", lambda: directory(makers) == workshop, 20)
            published = state(workshop, "m.room.canonical_alias")
            assert published == {"alias": calls["alias"], "alt_aliases": [makers]}, published
            try:
                wait_for("#makers listed", lambda: address(f"makers:{server}"), 20)
            finally:
                shot("makers")
            print(f"Matrix: {makers} resolves to Workshop (/directory/room) and is in m.room.canonical_alias's "
                  "alt_aliases", flush=True)
            at = wait_for("#makers' row", lambda: address(f"makers:{server}"), 10)
            tap(kde, *wait_for("Remove on #makers' row", lambda: on_row("remove", at, right_of=800), 10))
            away()
            wait_for("#makers gone from the directory", lambda: directory(makers) == 404, 20)
            assert state(workshop, "m.room.canonical_alias") == {"alias": calls["alias"]}
            wait_for("#makers gone from the page", lambda: not address(f"makers:{server}"), 20)
            print(f"Matrix: after Remove, /directory/room/{makers} answers 404 and canonical_alias lists only "
                  f"{calls['alias']}", flush=True)
            assert calls["zed_sync"]("invite"), "Zed's client has no invite to revoke"
            tap(kde, *button_on("zed", "revoke"))
            wait_for("Zed's invite revoked", lambda: membership(workshop, zed) == "leave", 20)
            wait_for("the invite withdrawn in Zed's sync", lambda: calls["zed_sync"]("leave"), 20)
            try:
                wait_for("no pending invites", lambda: phrase("no", "invites", "are", "waiting"), 20)
            finally:
                shot("revoked")
            print("Matrix: Zed's invite is revoked (his membership is leave) and his own sync moves the room from "
                  "invite to leave; the page lists no invites", flush=True)
            close_settings()

            # An ordinary member: read-only.
            calls["demote"]()
            wait_for("Quinn a member", lambda: me_level() == 0, 20)
            time.sleep(4)
            open_settings()
            tab("bans")
            try:
                wait_for("the read-only notice", lambda: phrase("you", "can", "view"), 20)
                row = wait_for("Wes's ban", lambda: exact("wes"), 20)
                assert not on_row("unban", row, right_of=900), "a member was offered Unban"
            finally:
                shot("bans-read-only")
            tab("invites")
            try:
                row = wait_for("Zed's new invite", lambda: exact("zed"), 20)
                wait_for("the read-only notice", lambda: phrase("you", "can", "view"), 10)
                assert not on_row("revoke", row, right_of=900), "a member was offered Revoke"
                main_row = address(f"workshop:{server}")
                assert main_row, "a member doesn't see the address"
                assert not on_row("remove", main_row, right_of=800), "a member was offered Remove"
                assert not phrase("add", "address"), "a member was offered Add Address"
            finally:
                shot("invites-read-only")
            tab("audit", "log")
            try:
                wait_for("Wes's ban in the log", lambda: phrase("enzo", "banned", "wes"), 30)
            finally:
                shot("log-member")
            close_settings()
            print("UI: as an ordinary member, Quinn sees Wes's ban and Zed's invite without Unban, Revoke, Remove "
                  "or Add Address, and still reads the Audit Log", flush=True)

        def me_level():
            content = state(workshop, "m.room.power_levels")
            return content["users"].get(people["me"], content.get("users_default", 0))

        try:
            steps()
        except Exception:
            shot("failure")
            raise


if __name__ == "__main__":
    main()
