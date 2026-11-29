"""Polls (ROADMAP M9), live against a disposable Synapse.

Build the debug client (it seeds the profile) and the release client (it
runs the UI). From the checkout:
  uv run --python 3.13 --with matrix-synapse --with requests --with websocket-client \
    --with playwright --with pillow python scripts/qa_polls.py

The test account shares an encrypted room, lunch, with Enzo on a gomuks
device. Enzo starts a poll there with the events Element sends
(`org.matrix.msc3381.poll.*`), edits it as Element does and votes in it.
The release client in a private KWin session (as qa_kwin.py needs) must:
- show the poll as edited, hide its results until the test account votes,
  then vote, take the vote back and vote again, each reaching Enzo's device;
- show the final tally once Enzo ends it, the same one Enzo's events give,
  and take no more votes;
- show a stable-name poll Enzo starts, vote in it, and recognize a
  moderator's end even after the moderator loses redaction permission;
- edit a stable poll the test account started from another device, from the
  hover toolbar, as a stable `m.replace`; ignore ordinary member Enzo's end,
  offer no Edit once Enzo voted; end
  it from its card with a stable end and its counts;
- start a multiple-choice poll from the composer's + menu, which Enzo's
  device reads as Element's poll, edit it from the right-click menu as
  Element edits polls (answers keep their IDs), offer no Edit once Enzo
  voted, count Enzo's two answers alongside its own, and end it from the
  card, with the top answer in the end event's fallback text.
--shots DIR keeps the screenshots; UNTETHERED_QA_UI_CLIENT runs another
client build.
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

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from qa_matrix_sdk import Gomuks, http, register  # noqa: E402
from qa_media_previews import homeserver, interop, tap  # noqa: E402
from qa_ui import Ui, clean  # noqa: E402

WINDOW = (0, 0, 1180, 900)
TITLE_BAR = 28
SIDEBAR = (72, 40, 330, 840)
MAIN = (330, 40, 1180, 900)
ENTER = ""
ESCAPE = "\ue00c"
START = "org.matrix.msc3381.poll.start"
RESPONSE = "org.matrix.msc3381.poll.response"
END = "org.matrix.msc3381.poll.end"
STABLE_START = "m.poll.start"
STABLE_RESPONSE = "m.poll.response"
STABLE_END = "m.poll.end"
LUNCH = "Where should we have lunch?"
LUNCH_EDITED = "Where should we have lunch today?"
LUNCH_ANSWERS = ("Pizza", "Soup", "Tacos")
PICNIC = "Which day suits the picnic?"
PICNIC_ANSWERS = ("Saturday", "Sunday")
SNACK = "Which snack for the meeting?"
SNACK_EDITED = "Which snack for Friday?"
SNACK_ANSWERS = ("Crisps", "Fruit")
COLOUR = "Which colour for the banner?"
COLOUR_EDITED = "Which colour for the new banner?"
COLOURS = ("Crimson", "Emerald", "Cobalt")


def element_start(question, answers, ids=None):
    """What Element Web sends for a poll: its answers' IDs (new ones unless
    given), and the content."""
    ids = ids or {a: secrets.token_urlsafe(9) for a in answers}
    return ids, {
        START: {"question": {"org.matrix.msc1767.text": question, "body": question, "msgtype": "m.text"},
                "kind": "org.matrix.msc3381.poll.disclosed", "max_selections": 1,
                "answers": [{"id": ids[a], "org.matrix.msc1767.text": a} for a in answers]},
        "org.matrix.msc1767.text": question + "".join(f"\n{i}. {a}" for i, a in enumerate(answers, 1))}


def stable_start(question, answers):
    """A poll under MSC3381's stable names: its answers' IDs, and the content."""
    ids = {a: secrets.token_urlsafe(9) for a in answers}
    return ids, {
        "m.text": [{"body": question + "".join(f"\n{i}. {a}" for i, a in enumerate(answers, 1))}],
        "m.poll": {"kind": "m.disclosed", "max_selections": 1, "question": {"m.text": [{"body": question}]},
                   "answers": [{"m.id": ids[a], "m.text": [{"body": a}]} for a in answers]}}


def main():
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("--shots", type=Path)
    args = args.parse_args()
    os.umask(0o077)
    tmp = Path(tempfile.mkdtemp(prefix="untethered-polls-"))
    synapse = None
    peer = None
    try:
        synapse, hs = homeserver(tmp)
        _, hdr = interop().seed(tmp, hs, encrypted=False)
        me = http("GET", hs + "/_matrix/client/v3/account/whoami", headers=hdr).json()["user_id"]
        enzo, enzo_pwd, enzo_hdr = register(hs, "enzo" + secrets.token_hex(3))
        encryption = [{"type": "m.room.encryption", "state_key": "", "content": {"algorithm": "m.megolm.v1.aes-sha2"}}]
        lunch = http("POST", hs + "/_matrix/client/v3/createRoom", headers=hdr, json=dict(
            name="lunch", preset="private_chat", invite=[enzo], initial_state=encryption)).json()["room_id"]
        http("POST", f"{hs}/_matrix/client/v3/rooms/{quote(lunch, safe='')}/join", headers=enzo_hdr, json={})
        moderator, _, mod_hdr = register(hs, "moderator" + secrets.token_hex(3))
        room_url = f"{hs}/_matrix/client/v3/rooms/{quote(lunch, safe='')}"
        http("POST", room_url + "/invite", headers=hdr, json={"user_id": moderator})
        http("POST", room_url + "/join", headers=mod_hdr, json={})

        peer = Gomuks(tmp / "enzo", hs, enzo, enzo_pwd)
        peer.recovery(enzo_pwd)  # gomuks syncs rooms once its encryption is set up
        peer.joined(lunch)
        polls = Polls(peer, lunch)
        # Exactly what Element Web sends for a new poll, and for an edit of
        # it before anyone voted: only the new content and the relation.
        ids, content = element_start(LUNCH, LUNCH_ANSWERS)
        polls.send(START, content)
        poll = polls.started(enzo, LUNCH)["event_id"]
        polls.send(START, {"m.new_content": element_start(LUNCH_EDITED, LUNCH_ANSWERS, ids)[1],
                           "m.relates_to": {"rel_type": "m.replace", "event_id": poll}})
        polls.waiting("Enzo's edit", lambda: polls.edits(START, poll))
        polls.vote(poll, [ids["Soup"]])
        time.sleep(2)
        print(f"Synapse at {hs}: {me} with {enzo} on gomuks, who started a poll in lunch and edited it", flush=True)
        def send_raw(kind, content):
            """An event from the test account's other device (unencrypted)."""
            http("PUT", f"{hs}/_matrix/client/v3/rooms/{quote(lunch, safe='')}/send/{kind}/{secrets.token_hex(8)}",
                 headers=hdr, json=content)
        def moderator_end(poll_id):
            levels_url = room_url + "/state/m.room.power_levels/"
            levels = http("GET", levels_url, headers=hdr).json()
            levels.setdefault("users", {})[moderator] = levels.get("redact", 50)
            http("PUT", levels_url, headers=hdr, json=levels)
            http("PUT", room_url + f"/send/{STABLE_END}/{secrets.token_hex(8)}", headers=mod_hdr, json={
                "m.text": [{"body": "The poll has ended."}],
                "m.relates_to": {"rel_type": "m.reference", "event_id": poll_id}})
            del levels["users"][moderator]
            http("PUT", levels_url, headers=hdr, json=levels)

        look(tmp, args.shots, me, enzo, polls, poll, ids, send_raw, moderator_end)
        print("PASS: a poll from Element's events shows edited, takes votes and ends with the same tally on both "
              "devices; a stable-name poll shows, takes a stable vote and honors a moderator's end; a stable poll "
              "of ours is edited and ended here under the stable names; a poll started here reads as Element's, "
              "is edited as Element edits, offers no Edit once voted in, and ends from its card", flush=True)
    finally:
        if peer:
            peer.close()
        if synapse:
            synapse.terminate()
            synapse.wait(timeout=20)
        shutil.rmtree(tmp, ignore_errors=True)


class Polls:
    """Polls as Enzo's gomuks device sees them, counted as MSC3381 says."""

    def __init__(self, peer, room):
        self.peer, self.room = peer, room

    def send(self, kind, content):
        self.peer.rpc("send_event", {"room_id": self.room, "type": kind, "content": content})

    def events(self, kind):
        seen, out = set(), []
        for e in self.peer.events:
            if e.get("room_id") != self.room or not str(e.get("event_id", "")).startswith("$"):
                continue
            if e["event_id"] in seen:
                continue
            content = e.get("decrypted") if e.get("type") == "m.room.encrypted" else e.get("content")
            if (e.get("decrypted_type") or e.get("type")) == kind and content:
                seen.add(e["event_id"])
                out.append({**e, "content": content})
        return out

    def started(self, sender, question, timeout=60, stable=False):
        def asks(e):
            if stable:
                block = e["content"].get("m.poll") or {}
                texts = (block.get("question") or {}).get("m.text") or [{}]
                return texts[0].get("body") == question
            return (e["content"].get(START) or {}).get("question", {}).get("org.matrix.msc1767.text") == question
        kind = STABLE_START if stable else START
        return self.waiting(question, lambda: next((
            e for e in self.events(kind) if e["sender"] == sender and e.get("relation_type") != "m.replace"
            and asks(e)), None), timeout)

    def vote(self, poll, answers, stable=False):
        relation = {"m.relates_to": {"rel_type": "m.reference", "event_id": poll}}
        if stable:
            self.send(STABLE_RESPONSE, {"m.selections": answers, **relation})
        else:
            self.send(RESPONSE, {RESPONSE: {"answers": answers}, **relation})

    def end(self, poll, text, stable=False):
        relation = {"m.relates_to": {"rel_type": "m.reference", "event_id": poll}}
        if stable:
            self.send(STABLE_END, {"m.text": [{"body": text}], **relation})
        else:
            self.send(END, {END: {}, "org.matrix.msc1767.text": text, **relation})

    def related(self, kind, poll):
        # An encrypted event's m.relates_to stays outside its ciphertext;
        # gomuks gives the target as relates_to either way.
        return [e for e in self.events(kind) if e.get("relates_to") == poll and e.get("relation_type") != "m.replace"]

    def edits(self, kind, poll):
        """The edits of `poll` (`m.replace`), oldest first."""
        return sorted((e for e in self.events(kind) if e.get("relates_to") == poll
                       and e.get("relation_type") == "m.replace"), key=lambda e: e["timestamp"])

    def ballots(self, poll, stable=False):
        """Each voter's newest answers, up to the poll's end."""
        ends = [e["timestamp"] for e in self.related(STABLE_END if stable else END, poll)]
        latest = {}
        for e in sorted(self.related(STABLE_RESPONSE if stable else RESPONSE, poll), key=lambda e: e["timestamp"]):
            if ends and e["timestamp"] > min(ends):
                continue
            latest[e["sender"]] = e["content"]["m.selections"] if stable else e["content"][RESPONSE]["answers"]
        return latest

    def tally(self, poll, stable=False):
        counts = {}
        for answers in self.ballots(poll, stable).values():
            for a in answers:
                counts[a] = counts.get(a, 0) + 1
        return counts

    def waiting(self, label, check, timeout=60):
        """What `check` returns once it's something, as Enzo's device syncs."""
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            if found := check():
                return found
            self.peer.frame(1)
        raise RuntimeError(f"gomuks never saw {label}")


def look(tmp, shots, me, enzo, polls, poll, ids, send_raw, moderator_end):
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
        map_file = ui / "controls.json"
        env.update(UNTETHERED_PROFILE=str(tmp / "seed"), UNTETHERED_KEYRING="off",
                   UNTETHERED_QA_LAYOUT=str(map_file))
        kde = KWin(stack, ui, ROOT, None, env=env)
        kde.position(wait_for("client window", lambda: kde.window("Untethered"), 60), *WINDOW)
        controls = Layout(map_file, origin=(0, TITLE_BAR))

        def shot(name):
            im = kde.capture().crop(WINDOW).convert("RGB")
            if shots:
                shots.mkdir(parents=True, exist_ok=True)
                im.save(shots / f"{name}.png")
            return im

        def words(rect=MAIN):
            return [(clean(w), x, y) for w, x, y in kde.words(rect)]

        def word(part, rect=MAIN):
            return next(((x, y) for w, x, y in words(rect) if part in w), None)

        def exact(text, rect=MAIN):
            return [(x, y) for w, x, y in words(rect) if w == text]

        def phrase(*parts, rect=MAIN):
            """Where `parts` read in order on one line."""
            ws = words(rect)
            for w, x, y in ws:
                if w != parts[0]:
                    continue
                at, ok = x, True
                for part in parts[1:]:
                    nxt = [(vx, vy) for v, vx, vy in ws if v == part and abs(vy - y) < 8 and 0 < vx - at < 160]
                    if not nxt:
                        ok = False
                        break
                    at = min(nxt)[0]
                if ok:
                    return x, y
            return None

        def settled(label, find, timeout=20):
            """Where `find` reads twice in a row, a moment apart: the timeline
            keeps its bottom in place, so a receipt or line arriving below
            moves everything above it."""
            def still():
                first = find()
                time.sleep(0.8)
                second = find()
                return first if first and second and abs(first[0] - second[0]) < 4 \
                    and abs(first[1] - second[1]) < 4 else None
            return wait_for(label, still, timeout)

        def card(*parts):
            """From the poll asking `parts` (on one line) down: the newest
            poll's card, and nothing of the cards above it."""
            at = phrase(*parts)
            return at and (MAIN[0], max(MAIN[1], at[1] - 20), MAIN[2], MAIN[3])

        def right_click(x, y):
            kde.actions("pointer", [{"type": "pointerMove", "x": x, "y": y}, {"type": "pause", "duration": 250},
                                    {"type": "pointerDown", "button": 2}, {"type": "pause", "duration": 80},
                                    {"type": "pointerUp", "button": 2}])

        def hover(x, y):
            kde.actions("pointer", [{"type": "pointerMove", "x": x, "y": y}, {"type": "pause", "duration": 300}])

        def edit_question(question):
            """In the open Edit Poll dialog: the question replaced, saved."""
            wait_for("Edit Poll", lambda: phrase("edit", "poll", rect=WINDOW), 10)
            time.sleep(0.5)
            kde.select_all()
            kde.type(question)
            time.sleep(0.5)
            shot("edit-poll-" + question.split()[-1].strip("?").lower())
            tap(kde, *wait_for("Save", lambda: (exact("save", WINDOW) or [None])[-1], 10))
            wait_for("the dialog closed", lambda: not phrase("edit", "poll", rect=WINDOW), 30)

        def end_from_card(rect):
            tap(kde, *settled("End poll on the card", lambda: phrase("end", "poll", rect=rect())))
            wait_for("End Poll's question", lambda: word("everyone", WINDOW), 10)
            # The dialog's End Poll, beside its Cancel, not the card's link under the backdrop.
            cancel = wait_for("Cancel", lambda: word("cancel", WINDOW), 10)
            tap(kde, *next(p for p in exact("end", WINDOW) if abs(p[1] - cancel[1]) < 10 and p[0] > cancel[0]))

        def no_edit_offered(label, *question):
            """Neither the hover toolbar nor the menu offers Edit on the poll."""
            at = settled(label, lambda: phrase(*question))
            hover(*at)
            controls.wait("toolbar-reply")
            assert not controls.find("toolbar-edit"), "the hover toolbar still offers Edit"
            right_click(*at)
            controls.wait("menu-reply")
            assert not controls.find("menu-edit-poll"), "the menu still offers Edit Poll"
            shot("no-edit-" + label.replace(" ", "-"))
            kde.keys(("Down", ESCAPE), ("Up", ESCAPE))
            wait_for("the menu closed", lambda: not controls.find("menu-reply"), 10)

        def mine(poll, stable=False):
            return polls.ballots(poll, stable).get(me)

        def received():
            return sorted({(e.get("decrypted_type") or e.get("type"), e.get("relates_to"),
                            bool(e.get("decrypted")), e.get("decryption_error") or "")
                           for e in polls.peer.events if e.get("sender") == me}, key=str)

        def voted(label, poll, answers, stable=False):
            try:
                polls.waiting(label, lambda: mine(poll, stable) == answers)
            except RuntimeError:
                shot("missing-" + label.replace(" ", "-"))
                print(f"Expected {answers}, ballots {polls.ballots(poll, stable)}; Enzo's device saw from the test "
                      f"account: {received()}; status words: {[w for w, _, y in words(WINDOW) if y > 860]}",
                      flush=True)
                raise

        tap(kde, *wait_for("lunch in the sidebar", lambda: word("lunch", SIDEBAR), 90))
        wait_for("the poll's question", lambda: phrase("have", "lunch"), 60)
        try:
            wait_for("Enzo's edit", lambda: phrase("lunch", "today") and word("edited"), 30)
        finally:
            shot("poll-edited-in-element")
        print("UI: Enzo's edit, sent as Element sends it before anyone voted, shows: the new question, (edited)",
              flush=True)
        # Enzo voted; a disclosed poll shows its results only to those who did.
        try:
            wait_for("results hidden until voting", lambda: phrase("vote", "to", "see"), 20)
        finally:
            shot("poll-before-voting")
        assert not exact("100"), "results showed before voting"
        print("UI: Enzo's poll shows its question and answers, 1 vote, its results waiting for a vote", flush=True)

        tap(kde, *settled("Pizza", lambda: word("pizza")))
        voted("the vote for Pizza", poll, [ids["Pizza"]])
        wait_for("the results after voting", lambda: len(exact("50")) >= 2 and phrase("2", "votes"), 30)
        shot("poll-voted")
        tap(kde, *settled("Remove vote", lambda: phrase("remove", "vote")))
        voted("the vote taken back", poll, [])
        wait_for("results hidden again", lambda: phrase("vote", "to", "see"), 30)
        tap(kde, *settled("Soup", lambda: word("soup")))
        voted("the vote for Soup", poll, [ids["Soup"]])
        assert polls.tally(poll) == {ids["Soup"]: 2}, polls.tally(poll)
        wait_for("Soup at 100%", lambda: exact("100") and phrase("2", "votes"), 30)
        print("Matrix: Enzo's device read the votes for Pizza, none, then Soup; both now on Soup", flush=True)

        polls.end(poll, "The poll has ended. Top answer: Soup")
        try:
            wait_for("the final results", lambda: phrase("final", "results") and phrase("poll", "closed"), 30)
        finally:
            shot("poll-ended")
        assert polls.tally(poll) == {ids["Soup"]: 2}
        assert exact("100") and phrase("2", "votes"), "the final tally differs from Enzo's"
        tap(kde, *settled("Pizza", lambda: word("pizza")))
        time.sleep(3)
        assert mine(poll) == [ids["Soup"]], "a vote went out after the poll ended"
        print("UI: once Enzo ended it, the poll shows Enzo's final tally (Soup, 2 votes) and takes no votes",
              flush=True)

        # A poll under the stable names, from Enzo.
        picnic_ids, content = stable_start(PICNIC, PICNIC_ANSWERS)
        polls.send(STABLE_START, content)
        picnic = polls.started(enzo, PICNIC, stable=True)["event_id"]
        polls.vote(picnic, [picnic_ids["Sunday"]], stable=True)
        picnic_card = lambda: card("suits", "the")  # noqa: E731
        try:
            wait_for("the stable poll", lambda: picnic_card() and phrase("vote", "to", "see", rect=picnic_card()), 60)
        finally:
            shot("stable-poll")
        tap(kde, *settled("Saturday", lambda: word("saturday")))
        voted("the stable vote for Saturday", picnic, [picnic_ids["Saturday"]], stable=True)
        assert not polls.related(RESPONSE, picnic), "a vote in a stable poll went out under the unstable names"
        wait_for("the stable poll's results", lambda: len(exact("50", picnic_card())) >= 2
                 and phrase("2", "votes", rect=picnic_card()), 30)
        print("Matrix: the vote in Enzo's stable-name poll reached Enzo's device as m.poll.response "
              "(m.selections), nothing under the unstable names", flush=True)
        moderator_end(picnic)
        try:
            wait_for("the stable poll's final results", lambda: phrase("final", "results", rect=picnic_card())
                     and phrase("poll", "closed", rect=picnic_card()), 30)
        finally:
            shot("stable-poll-ended")
        tally = polls.tally(picnic, stable=True)
        assert tally == {picnic_ids["Saturday"]: 1, picnic_ids["Sunday"]: 1}, tally
        assert len(exact("50", picnic_card())) >= 2 and phrase("2", "votes", rect=picnic_card()), \
            "the stable poll's final tally differs from Enzo's"
        print("UI: the moderator's m.poll.end closed Enzo's stable poll (one vote each, 50%)", flush=True)

        # A stable poll the test account started on another device: edit it
        # from the hover toolbar, then end it from its card.
        snack_ids, content = stable_start(SNACK, SNACK_ANSWERS)
        send_raw(STABLE_START, content)
        snack = polls.started(me, SNACK, stable=True)["event_id"]
        snack_at = settled("our stable poll", lambda: phrase("snack", "for"), 60)
        hover(*snack_at)
        try:
            tap(kde, *controls.wait("toolbar-edit"))
        except Exception:
            shot("missing-toolbar-edit")
            print(controls.missing(), flush=True)
            raise
        edit_question(SNACK_EDITED)
        edit = polls.waiting("the stable edit", lambda: polls.edits(STABLE_START, snack), 60)[-1]
        new = edit["content"]["m.new_content"]
        # edits() goes by gomuks's relation_type: the SDK may keep m.relates_to
        # outside the ciphertext only.
        assert edit["sender"] == me, edit
        assert new["m.poll"]["question"]["m.text"][0]["body"] == SNACK_EDITED, new
        assert {a["m.text"][0]["body"]: a["m.id"] for a in new["m.poll"]["answers"]} == snack_ids, new
        assert edit["content"]["m.text"][0]["body"].startswith("* " + SNACK_EDITED), edit
        assert not polls.edits(START, snack), "a stable poll's edit went out under the unstable names"
        snack_card = lambda: card("snack", "for")  # noqa: E731
        wait_for("the edited stable poll", lambda: word("friday") and phrase("select", "one", rect=snack_card())
                 and word("edited", snack_card()), 30)
        print("Matrix: the hover toolbar's Edit sent a stable m.replace of our stable poll, its answers keeping "
              "their IDs; the card shows the new question, (edited)", flush=True)
        polls.end(snack, "This ordinary member cannot end the poll.", stable=True)
        polls.waiting("Enzo's unauthorized end", lambda: polls.related(STABLE_END, snack))
        polls.vote(snack, [snack_ids["Fruit"]], stable=True)
        wait_for("Enzo's vote in our stable poll", lambda: phrase("1", "vote", rect=snack_card()), 30)
        no_edit_offered("after Enzo voted in our stable poll", "snack", "for")
        print("UI: once Enzo voted, neither the hover toolbar nor the menu offers Edit on our stable poll",
              flush=True)
        end_from_card(snack_card)
        try:
            end = polls.waiting("our stable end", lambda: next(
                (e for e in polls.related(STABLE_END, snack) if e["sender"] == me), None), 60)
        finally:
            shot("our-stable-poll-ended")
        assert end["sender"] == me, end
        assert end["content"]["m.text"][0]["body"] == "The poll has ended. Top answer: Fruit", end
        assert end["content"]["m.poll.results"] == {snack_ids["Fruit"]: 1, snack_ids["Crisps"]: 0}, end
        assert not polls.related(END, snack), "a stable poll's end went out under the unstable names"
        wait_for("our stable poll's final results", lambda: phrase("final", "results", rect=snack_card())
                 and exact("100", snack_card()), 30)
        print("Matrix: End poll on our stable poll's card sent m.poll.end with Fruit on top and the counts",
              flush=True)

        # Create Poll from the composer's +.
        toolbar = Ui(lambda: words(WINDOW), lambda pos: None, lambda: kde.capture().convert("RGB"),
                     width=WINDOW[2], height=WINDOW[3] - TITLE_BAR, origin=(0, TITLE_BAR))
        tap(kde, *toolbar.attach())
        tap(kde, *wait_for("Create Poll in the + menu", lambda: phrase("create", "poll"), 10))
        wait_for("Create a Poll", lambda: phrase("create", "a", "poll", rect=WINDOW), 10)
        kde.type(COLOUR)
        kde.keys(("Down", ENTER), ("Up", ENTER))
        for i, answer in enumerate(COLOURS):
            kde.type(answer)
            if i < len(COLOURS) - 1:
                kde.keys(("Down", ENTER), ("Up", ENTER))  # Enter in the last answer adds another
        tap(kde, *wait_for("Allow multiple answers", lambda: word("multiple", WINDOW), 10))
        time.sleep(0.5)
        shot("create-poll")
        tap(kde, *wait_for("Post", lambda: (exact("post", WINDOW) or [None])[-1], 10))
        wait_for("the dialog closed", lambda: not phrase("create", "a", "poll", rect=WINDOW), 30)

        start = polls.started(me, COLOUR, timeout=90)
        content = start["content"]
        block = content[START]
        assert [a["org.matrix.msc1767.text"] for a in block["answers"]] == list(COLOURS), block
        assert block["max_selections"] == 3, block
        assert block["kind"] == "org.matrix.msc3381.poll.disclosed", block
        assert content["org.matrix.msc1767.text"] == COLOUR + "".join(
            f"\n{i}. {a}" for i, a in enumerate(COLOURS, 1)), content
        colours = {a["org.matrix.msc1767.text"]: a["id"] for a in block["answers"]}
        print("Matrix: Enzo's device read the new poll as Element's: three answers, any number may be picked",
              flush=True)

        # Edit it from the right-click menu before anyone votes.
        right_click(*settled("our new poll", lambda: phrase("colour", "for")))
        try:
            tap(kde, *controls.wait("menu-edit-poll"))
        except Exception:
            shot("missing-menu-edit-poll")
            print(controls.missing(), flush=True)
            raise
        edit_question(COLOUR_EDITED)
        edit = polls.waiting("the edit", lambda: polls.edits(START, start["event_id"]), 60)[-1]
        assert edit["sender"] == me, edit
        new = edit["content"]["m.new_content"]
        assert new[START]["question"]["org.matrix.msc1767.text"] == COLOUR_EDITED, new
        assert {a["org.matrix.msc1767.text"]: a["id"] for a in new[START]["answers"]} == colours, new
        assert new[START]["max_selections"] == 3, new
        assert new["org.matrix.msc1767.text"] == COLOUR_EDITED + "".join(
            f"\n{i}. {a}" for i, a in enumerate(COLOURS, 1)), new
        # As Element edits: no second poll beside the new content.
        assert START not in edit["content"], edit
        colour_card = lambda: card("colour", "for")  # noqa: E731
        wait_for("the edited poll", lambda: phrase("the", "new", "banner") and word("edited", colour_card()), 30)
        print("Matrix: the menu's Edit Poll sent Element's poll edit (m.new_content, m.replace), the answers "
              "keeping their IDs; the card shows the new question, (edited)", flush=True)

        polls.vote(start["event_id"], [colours["Crimson"], colours["Cobalt"]])
        wait_for("Enzo's vote", lambda: phrase("1", "vote", rect=colour_card()), 30)
        no_edit_offered("after Enzo voted in our poll", "colour", "for")
        print("UI: once Enzo voted, neither the hover toolbar nor the menu offers Edit Poll", flush=True)
        tap(kde, *settled("Emerald", lambda: word("emerald")))
        voted("the vote for Emerald", start["event_id"], [colours["Emerald"]])
        tap(kde, *settled("Cobalt", lambda: word("cobalt")))
        voted("Emerald and Cobalt", start["event_id"], [colours["Emerald"], colours["Cobalt"]])
        wait_for("both votes counted", lambda: exact("100", colour_card()) and len(exact("50", colour_card())) >= 2
                 and phrase("2", "votes", rect=colour_card()), 30)
        shot("created-poll-voted")
        end_from_card(colour_card)
        try:
            end = polls.waiting("the end event", lambda: polls.related(END, start["event_id"]), 60)[0]
        finally:
            shot("end-poll-confirmed")
            print("Enzo's device saw from the test account:", received(), flush=True)
        assert end["sender"] == me, end
        assert end["content"]["org.matrix.msc1767.text"] == "The poll has ended. Top answer: Cobalt", end
        wait_for("the final results", lambda: phrase("final", "results", rect=colour_card())
                 and phrase("poll", "closed", rect=colour_card()), 30)
        shot("created-poll-ended")
        print("UI: the + menu's Create Poll started it, Enzo's and this account's votes counted, and End poll "
              "ended it with Cobalt on top", flush=True)


if __name__ == "__main__":
    main()
