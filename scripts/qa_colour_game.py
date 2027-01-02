"""The colour game in calls (colour_game.rs), played by native Linux clients
in one encrypted call.

Three clients in a group DM's call: Alice starts a game, the others get the
invitation and join. They play a round with both clues: nobody sees a guess
before all are in, and the points match the board. Then Alice, whose client
keeps the game, hangs up: Bruno's carries on with everyone's points, and she
returns to it after calling back. Two clients play a round in an ordinary DM,
whose calls run on code of their own.
"""
import json
import time
from contextlib import ExitStack
from pathlib import Path
from urllib.parse import quote

from qa_native_paste import child, isolated_env, start_display, wait_for
from qa_voice_room import MEMBER, Desktop, evidence

import subprocess as sp

COLUMNS, ROWS = 30, 16


def cell(name):
    """A colour's number, from its name on the board ("F12")."""
    return (ord(name[0])-65)*COLUMNS+int(name[1:])-1


def steps(a, b):
    across = abs(a % COLUMNS-b % COLUMNS)
    return max(min(across, COLUMNS-across), abs(a//COLUMNS-b//COLUMNS))


def moved(at, across, down):
    """The colour so many steps away, downwards or upwards, whichever fits."""
    row = at//COLUMNS+down
    return (row if row < ROWS else at//COLUMNS-down)*COLUMNS+(at % COLUMNS+across) % COLUMNS


class Player(Desktop):
    def press_on(self, name, state=None):
        self.press(*self.layout.wait(name, state))

    def spot(self, at):
        """Where a colour is on screen: view/colour_game.rs's Grid."""
        left, top, right, bottom = self.layout.box(self.layout.get("game-board"))
        size = min((right-left)/(COLUMNS+1), (bottom-top)/(ROWS+1))
        x = (left+right-(COLUMNS+1)*size)/2+size*(at % COLUMNS+1.5)
        y = (top+bottom-(ROWS+1)*size)/2+size*(at//COLUMNS+1.5)
        return int(x), int(y)

    def marked(self, at):
        """Whether someone's guess shows there: a white disc with a dark edge."""
        x, y = self.spot(at)
        im = self.shot()
        around = [im.getpixel((x+dx, y+dy)) for dx in range(-8, 9) for dy in range(-8, 9)]
        return sum(min(p) > 235 for p in around) > 60

    def guess(self, at):
        self.layout.wait("game-board", "pick")
        self.press(*self.spot(at))
        label = f"{chr(65+at//COLUMNS)}{at % COLUMNS+1}"
        wait_for(f"{label} picked", lambda: self.layout.text("game-place").strip() == f"Guess {label}", 6)
        self.press_on("game-place")
        wait_for("the guess went in", lambda: not self.layout.get("game-place"), 6)

    def say(self, words, enter=False):
        """Write the clue, whose field has the focus once it shows or is clicked."""
        self.press_on("game-clue")
        self.cmd("xdotool", "windowfocus", self.win, "type", words)
        time.sleep(.5)
        if enter:
            self.cmd("xdotool", "key", "Return")
        else:
            self.press_on("game-tell")

    def prompt(self):
        return self.layout.text("game-prompt")


def everyone(what, players, check, timeout=12):
    return wait_for(what, lambda: all(check(p) for p in players), timeout)


def test_colour_game(tmp, hs, name, root, backend, seed, http, secret, people=3):
    dirs = [tmp/f"p{i}" for i in range(people)]
    for p in dirs:
        p.mkdir()
    credentials = [seed(p, hs, room=False) for p in dirs]
    users = ["@"+f["username"]+":"+name for f, _ in credentials]
    for user, (_, hdr), label in zip(users, credentials, ("Alice", "Bruno", "Clara")):
        http("PUT", hs+"/_matrix/client/v3/profile/"+quote(user, safe="")+"/displayname",
             headers=hdr, json={"displayname": label})
    auth = credentials[0][1]
    body = {"preset": "trusted_private_chat", "is_direct": True, "invite": users[1:], "name": "Huddle",
            "initial_state": [{"type": "m.room.encryption", "state_key": "",
                               "content": {"algorithm": "m.megolm.v1.aes-sha2"}}]}
    room = http("POST", hs+"/_matrix/client/v3/createRoom", headers=auth, json=body).json()["room_id"]
    api = hs+"/_matrix/client/v3/rooms/"+quote(room, safe="")
    for _, hdr in credentials[1:]:
        http("POST", api+"/join", headers=hdr, json={})
    for me, (_, hdr) in zip(users, credentials):
        http("PUT", hs+"/_matrix/client/v3/user/"+quote(me, safe="")+"/account_data/m.direct",
             headers=hdr, json={u: [room] for u in users if u != me})

    def members():
        return sorted(e["sender"] for e in http("GET", api+"/state", headers=auth).json()
                      if e["type"] == MEMBER and e["content"].get("application") == "m.call")

    desks = []
    with ExitStack() as stack:
        sock = tmp/"pulse"
        for i, d in enumerate(dirs):
            env = isolated_env(d, backend, "x11")
            env.update(TOKIO_WORKER_THREADS="2", RAYON_NUM_THREADS="2", GOMAXPROCS="2")
            start_display(stack, d, env, "x11")
            env.update(PULSE_SERVER="unix:"+str(sock), PULSE_SOURCE=f"Mic{i}.monitor", PULSE_SINK=f"Out{i}")
            if i == 1:
                # Bruno uses the light theme.
                settings = Path(env["UNTETHERED_PROFILE"])/"settings.json"
                saved = json.loads(settings.read_text()) if settings.exists() else {}
                settings.write_text(json.dumps({**saved, "theme": "light"}))
            if i == 0:
                stack.enter_context(child(["pulseaudio", "-n", "--daemonize=no", "--exit-idle-time=-1", "--use-pid-file=no",
                    f"--load=module-native-protocol-unix socket={sock} auth-anonymous=1",
                    *(f"--load=module-null-sink sink_name={k}{j} channels=1 rate=48000"
                      for j in range(people) for k in ("Mic", "Out"))], env))
                wait_for("private audio devices", lambda: sock.is_socket() and f"Out{people-1}" in sp.run(
                    ["pactl", "list", "short", "sinks"], env=env, capture_output=True, text=True).stdout)
            desks.append(Player(stack, root, env, i, room="Huddle"))
        alice, *others = desks
        bruno = others[0]
        chip = lambda p, who: p.layout.text(f"game-player:{users[who]}")
        state = lambda p, who: p.layout.state(f"game-player:{users[who]}")
        try:
            alice.click("voice")
            for p in others:
                p.layout.wait("incoming-accept", timeout=25)
                p.click("accept")
            wait_for("everyone in the call", lambda: members() == sorted(users), 30)
            for p in desks:
                p.open_stage()

            # Alice invites; the others see it and join.
            wait_for("the game can start", lambda: alice.layout.get("bar-game")
                     and "Huddle" in alice.title(), 10)
            time.sleep(4.5)
            alice.press_on("bar-game")
            alice.layout.wait("game-start-1")
            everyone("the invitation", others, lambda p: "Alice invited everyone" in p.layout.text("game-invitation"))
            evidence(desks, "game-invitation")
            for p in others:
                p.press_on("game-look")
                p.press_on("game-join-in")
            everyone("all players on every board", desks, lambda p: all(chip(p, i) for i in range(people)))
            evidence(desks, "game-lobby")
            print(f"Invitation: {people-1} got it and joined; every client lists {people} players.", flush=True)

            # A round. Only Alice sees her card.
            alice.press_on("game-start-1")
            alice.layout.wait("game-card-3")
            everyone("Alice thinks of a clue", others, lambda p: "Alice is thinking" in p.prompt())
            assert not any(p.layout.get("game-card-0") for p in others)
            alice.press_on("game-card-0")
            alice.layout.wait("game-clue")
            target = cell(alice.layout.get("game-card-0")["tip"])
            evidence(desks, "game-card")
            alice.say("ocean")
            everyone("the clue", others, lambda p: "“ocean”" in p.prompt())
            first = [target, moved(target, 2, 0)][:people-1]
            second = [moved(target, 0, 1), moved(target, 0, 3)][:people-1]
            bruno.guess(first[0])
            wait_for("Bruno sees his own guess", lambda: bruno.marked(first[0]), 6)
            if people > 2:
                clara = others[1]
                everyone("Bruno has guessed", desks, lambda p: state(p, 1) == "placed")
                assert "Waiting for" in alice.prompt(), alice.prompt()
                assert not clara.marked(first[0]), "Clara sees Bruno's guess before hers"
                evidence(desks, "game-guessing")
                # The smallest window there can be: its colours are smaller.
                size = clara.layout.get("game-board")
                clara.cmd("xdotool", "windowsize", clara.win, "760", "500")
                wait_for("Clara's smaller board", lambda: clara.layout.get("game-board") != size, 8)
                time.sleep(.5)
                evidence(desks, "game-small")
                clara.guess(first[1])
                clara.cmd("xdotool", "windowsize", clara.win, "1180", "760")
                time.sleep(.5)
            everyone("all first guesses on every board", desks,
                     lambda p: all(p.marked(at) for at in first))
            alice.say("deep water", enter=True)
            everyone("the second clue", others, lambda p: "“deep water”" in p.prompt() and "“ocean”" in p.prompt())
            # His first guess can't be picked again.
            bruno.press(*bruno.spot(first[0]))
            time.sleep(.5)
            assert bruno.layout.text("game-place").strip() == "Guess", bruno.layout.text("game-place")
            for p, at in zip(others, second):
                p.guess(at)
            everyone("the colour", desks, lambda p: f"It was {alice.layout.text('game-prompt').split()[2]}" in p.prompt()
                     and p.layout.get("game-next"))
            assert cell(alice.prompt().split()[2].strip(".")) == target, alice.prompt()
            gains = [max(0, 3-steps(a, target))+max(0, 3-steps(b, target)) for a, b in zip(first, second)]
            gains.insert(0, sum(steps(at, target) < 2 for at in first+second))
            everyone("the points", desks, lambda p: all(f"+{n}" in chip(p, i) for i, n in enumerate(gains)))
            evidence(desks, "game-result")
            print(f"Round: one colour, two clues, {len(first+second)} guesses; points {gains} on every client, as "
                  "computed here from the board. No guess showed before all were in.", flush=True)

            # In full screen the board has the window, its buttons below it.
            bruno.press_on("bar-fullscreen")
            bruno.layout.wait("bar-fullscreen", "on")
            time.sleep(.5)
            evidence(desks, "game-fullscreen")
            board, bar = bruno.layout.get("game-board"), bruno.layout.get("stage-bar")
            assert board["y"]+board["h"] <= bar["y"], (board, bar)
            bruno.press_on("bar-fullscreen")
            bruno.layout.wait("bar-fullscreen", "off")

            # Bruno's turn. He says the clue out loud; then the game ends.
            bruno.press_on("game-next")
            bruno.layout.wait("game-card-0")
            if people > 2:
                # Alice's client keeps the game. Hers hangs up.
                alice.press_on("bar-disconnect")
                wait_for("Alice left the call", lambda: members() == sorted(users[1:]), 20)
                everyone("Alice is out of the game", others, lambda p: state(p, 0) == "away", 25)
                assert all(str(gains[i]) in chip(clara, i) for i in range(3)), [chip(clara, i) for i in range(3)]
            bruno.press_on("game-card-2")
            bruno.press_on("game-aloud")
            guesser = desks[2 if people > 2 else 0]
            everyone("the spoken clue", [guesser], lambda p: "Bruno said the clue out loud" in p.prompt())
            if people > 2:
                clara.guess(77)
                wait_for("Bruno gives a second clue", lambda: bruno.layout.get("game-clue"), 8)
                evidence(desks, "game-taken-over")
                print("Hang-up: Alice's client kept the game; after she left, Bruno's went on with it and everyone's "
                      "points.", flush=True)

                # She calls back: the game is still there, and so are her points.
                alice.press_on("join-call")
                wait_for("Alice back in the call", lambda: members() == sorted(users), 30)
                alice.open_stage()
                wait_for("the running game", lambda: "is going on" in alice.layout.text("game-invitation"), 20)
                alice.press_on("game-look")
                alice.press_on("game-join")
                everyone("Alice waits for the next round", desks, lambda p: state(p, 0) == "next")
                assert str(gains[0]) in chip(alice, 0), chip(alice, 0)
                evidence(desks, "game-returned")
                print("Return: Alice called back, saw the running game and joined it with her points.", flush=True)
                # Clara's turn, skipped; everyone has had theirs.
                clara.press_on("game-skip")
                clara.layout.wait("game-card-0")
                bruno.press_on("game-skip")
            else:
                # He doesn't wait for her guess, and she not for his next clue.
                bruno.press_on("game-skip")
                wait_for("Bruno's second clue awaited", lambda: "thinking" in alice.prompt(), 8)
                alice.press_on("game-skip")
            everyone("the standings", desks, lambda p: "point" in p.layout.text("game-standings"))
            evidence(desks, "game-over")
            bruno.press_on("game-again")
            everyone("the lobby again", desks, lambda p: p.layout.get("game-start-2"))
            bruno.press_on("game-hide")
            bruno.layout.wait("bar-game", "waiting")
            bruno.press_on("bar-game")
            bruno.press_on("game-leave")
            everyone("Bruno left the game", [alice], lambda p: not chip(p, 1))
            alice.press_on("game-leave")
            everyone("the game closed", [alice, bruno], lambda p: people > 2 or not p.layout.get("game-hide"))
            print("End: the standings, Play again, hiding and leaving work on every client.", flush=True)
            for p in desks:
                p.press_on("bar-disconnect")
            wait_for("no call memberships", lambda: not members(), 20)
        except Exception:
            evidence(desks, "game-failed")
            for d in desks:
                print("Desktop", d.i+1, d.layout.missing(), "· prompt:", d.prompt(), flush=True)
            print("Call members:", members(), flush=True)
            raise
