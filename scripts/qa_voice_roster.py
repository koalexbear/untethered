"""Who's in a voice channel's call stays put while nobody joins or leaves.

Alice watches the voice channel Atrium, in the space Guild, from outside
its call. Bruno is in the call on his own native client, which renews his
membership's absolute expiry every 36 s (`rtc_membership.rs`). Clara is in
it as Element Call leaves a membership: no `created_ts`, a four-hour expiry.
Alice's wall clock runs 30 s ahead of Bruno's (`QA_ROSTER_SKEW_MS`, an
LD_PRELOAD shim): as Bruno's renewals look to her when they reach her half a
minute late over federation or a slow homeserver, or when his clock is
behind. For several minutes her room list switches between Direct Messages,
All Rooms, Guild and the space Annex (Ctrl+Alt+Down, as the rail does),
holding each a while. Whenever Atrium is in her room list, both rows are
under it; none vanish and come back. Then Bruno leaves, and his row goes
within seconds while Clara's stays.
"""
import os
import subprocess as sp
import time
from contextlib import ExitStack
from urllib.parse import quote

from qa_desktop_dm import sfu_participants
from qa_native_paste import isolated_env, start_display, wait_for
from qa_voice_room import MEMBER, Desktop, evidence


# CLOCK_REALTIME (SystemTime) shifted by QA_CLOCK_OFFSET_MS; monotonic
# clocks, which timers use, are left alone.
SKEW_SHIM = r"""
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdlib.h>
#include <time.h>
#include <sys/time.h>
static long long offset_ns(void) {
    static long long off = -1;
    if (off == -1) { const char *v = getenv("QA_CLOCK_OFFSET_MS"); off = v ? atoll(v) * 1000000LL : 0; }
    return off;
}
static void shift(struct timespec *ts) {
    long long ns = (long long)ts->tv_sec * 1000000000LL + ts->tv_nsec + offset_ns();
    ts->tv_sec = ns / 1000000000LL; ts->tv_nsec = ns % 1000000000LL;
}
int clock_gettime(clockid_t id, struct timespec *ts) {
    static int (*real)(clockid_t, struct timespec *);
    if (!real) real = dlsym(RTLD_NEXT, "clock_gettime");
    int r = real(id, ts);
    if (r == 0 && (id == CLOCK_REALTIME || id == CLOCK_REALTIME_COARSE)) shift(ts);
    return r;
}
int gettimeofday(struct timeval *tv, void *tz) {
    struct timespec ts;
    int r = clock_gettime(CLOCK_REALTIME, &ts);
    if (r == 0 && tv) { tv->tv_sec = ts.tv_sec; tv->tv_usec = ts.tv_nsec / 1000; }
    return r;
}
"""


def skew_shim(tmp):
    src, lib = tmp/"skew.c", tmp/"skew.so"
    src.write_text(SKEW_SHIM)
    sp.run(["cc", "-shared", "-fPIC", "-O2", "-o", str(lib), str(src), "-ldl"], check=True)
    return lib


def test_roster(tmp, hs, name, root, backend, seed, http, secret, minutes=4.0):
    dirs = [tmp/f"p{i}" for i in range(3)]
    for p in dirs:
        p.mkdir()
    credentials = [seed(p, hs, room=False) for p in dirs[:2]]
    clara_auth = http("POST", hs+"/_matrix/client/v3/register", json={
        "auth": {"type": "m.login.dummy"}, "username": "clara"+os.urandom(3).hex(),
        "password": os.urandom(12).hex()}).json()
    credentials.append(({"username": clara_auth["user_id"][1:].split(":")[0]},
                        {"Authorization": "Bearer "+clara_auth["access_token"]}))
    users = ["@"+f["username"]+":"+name for f, _ in credentials]
    names = ("Alice", "Bruno", "Clara")
    for user, (_, hdr), label in zip(users, credentials, names):
        http("PUT", hs+"/_matrix/client/v3/profile/"+quote(user, safe="")+"/displayname",
             headers=hdr, json={"displayname": label})
    auth = credentials[0][1]

    def room(body):
        return http("POST", hs+"/_matrix/client/v3/createRoom", headers=auth,
                    json={"preset": "private_chat", "invite": users[1:], **body}).json()["room_id"]

    def child(space, rid):
        http("PUT", f"{hs}/_matrix/client/v3/rooms/{quote(space, safe='')}/state/m.space.child/{quote(rid, safe='')}",
             headers=auth, json={"via": [name]})

    guild = room({"name": "Guild", "creation_content": {"type": "m.space"}})
    atrium = room({"name": "Atrium", "creation_content": {"type": "org.matrix.msc3417.call"},
                   "power_level_content_override": {"events": {MEMBER: 0, "org.matrix.msc4143.rtc.slot": 0}},
                   "initial_state": [{"type": "m.room.encryption", "state_key": "",
                                      "content": {"algorithm": "m.megolm.v1.aes-sha2"}}]})
    general = room({"name": "general"})
    annex = room({"name": "Annex", "creation_content": {"type": "m.space"}})
    lobby = room({"name": "lobby"})
    child(guild, atrium)
    child(guild, general)
    child(annex, lobby)
    # Bruno is in Atrium alone (besides the space), so his client opens it
    # by itself and his click joins its call (qa_voice_room.Desktop).
    for rid in (guild, atrium):
        http("POST", hs+"/_matrix/client/v3/rooms/"+quote(rid, safe="")+"/join", headers=credentials[1][1], json={})
    for rid in (guild, atrium, general):
        http("POST", hs+"/_matrix/client/v3/rooms/"+quote(rid, safe="")+"/join", headers=credentials[2][1], json={})
    api = hs+"/_matrix/client/v3/rooms/"+quote(atrium, safe="")

    def members():
        return sorted(e["sender"] for e in http("GET", api+"/state", headers=auth).json()
                      if e["type"] == MEMBER and e["content"].get("application") == "m.call")

    # Clara's membership, as Element Call (matrix-js-sdk) first sends it.
    clara_key = f"_{users[2]}_CLARA_m.call"
    http("PUT", api+"/state/"+MEMBER+"/"+quote(clara_key, safe=""), headers=credentials[2][1], json={
        "application": "m.call", "call_id": "", "scope": "m.room", "device_id": "CLARA",
        "expires": 14_400_000, "m.call.intent": "audio",
        "focus_active": {"type": "livekit", "focus_selection": "oldest_membership"},
        "foci_preferred": [{"type": "livekit", "livekit_service_url": "http://127.0.0.1:1"}]})

    skew = int(os.environ.get("QA_ROSTER_SKEW_MS", "30000"))
    with ExitStack() as stack:
        sock = tmp/"pulse"
        desks = []
        for i, d in enumerate(dirs[:2]):
            env = isolated_env(d, backend, "x11")
            env.update(TOKIO_WORKER_THREADS="2", RAYON_NUM_THREADS="2", GOMAXPROCS="2")
            if i == 0 and skew:
                env.update(LD_PRELOAD=str(skew_shim(tmp)), QA_CLOCK_OFFSET_MS=str(skew))
            start_display(stack, d, env, "x11")
            env.update(PULSE_SERVER="unix:"+str(sock), PULSE_SOURCE=f"Mic{i}.monitor", PULSE_SINK=f"Out{i}")
            if i == 0:
                from qa_native_paste import child as process
                stack.enter_context(process(["pulseaudio", "-n", "--daemonize=no", "--exit-idle-time=-1", "--use-pid-file=no",
                    f"--load=module-native-protocol-unix socket={sock} auth-anonymous=1",
                    *(f"--load=module-null-sink sink_name={k}{j} channels=1 rate=48000" for j in range(2) for k in ("Mic", "Out"))], env))
                wait_for("private audio devices", lambda: sock.is_socket() and
                         "Out1" in sp.run(["pactl", "list", "short", "sinks"], env=env, capture_output=True, text=True).stdout)
            log = stack.enter_context((tmp/f"native-{i}.log").open("w"))
            if debug := os.environ.get("KWIN_QA_DEBUG"):
                log = stack.enter_context(open(os.path.join(debug, f"native-{i}.log"), "w"))
            desks.append(Desktop(stack, root, env, i, room="general" if i == 0 else "Atrium", log=log))
        alice, bruno = desks
        bruno.click("join")
        wait_for("Bruno's membership", lambda: members() == sorted(users[1:]), 30)
        wait_for("Bruno on the SFU", lambda: len(sfu_participants(secret, allow_empty=True)) == 1, 30)

        def rows():
            return {u for u in users if alice.layout.get(f"voice-user:{u}")}

        def next_server():
            # Real (XTEST) key presses: winit ignores events sent to a window.
            alice.cmd("xdotool", "windowfocus", alice.win, "key", "ctrl+alt+Down")

        wait_for("Bruno's and Clara's rows under Atrium", lambda: rows() == set(users[1:]), 30)
        evidence([alice], "voice-roster-start")
        print("Alice's room list shows Bruno and Clara under Atrium.", flush=True)
        # Each view held for 4-11 s; through four server switches per cycle.
        holds = [4, 7, 11, 5]
        end = time.monotonic() + minutes*60
        samples = blinks = shown = 0
        # Who was missing, from when, for how long (s).
        gaps = []
        step = 0
        while time.monotonic() < end:
            next_server()
            hold = holds[step % len(holds)]
            step += 1
            until = time.monotonic() + hold
            while time.monotonic() < until:
                now = rows()
                if now:
                    shown += 1
                    if now != set(users[1:]):
                        blinks += 1
                        missing = [names[users.index(u)] for u in sorted(set(users[1:]) - now)]
                        t = time.monotonic()
                        if gaps and gaps[-1][0] == missing and t - gaps[-1][1] - gaps[-1][2] < 1:
                            gaps[-1][2] = t - gaps[-1][1]
                        else:
                            gaps.append([missing, t, 0.0])
                samples += 1
                time.sleep(.15)
        print(f"{step} view switches over {minutes:g} min; {samples} samples, {shown} with Atrium's rows shown.", flush=True)
        if gaps:
            start = gaps[0][1]
            print("Missing under Atrium though they never left:", "; ".join(
                f"{'+'.join(who)} at +{t-start:.1f} s for {d:.1f} s" for who, t, d in gaps), flush=True)
        # All Rooms and Guild list Atrium; Direct Messages and Annex don't.
        assert 0 < shown < samples, "the room list never switched between views with and without Atrium"
        assert blinks == 0, f"{blinks} samples were missing a participant who never left"
        print("Bruno and Clara stayed under Atrium in every sample; nobody vanished and came back.", flush=True)
        # A real leave still shows promptly.
        def atrium_shown():
            if rows():
                return True
            next_server()
            time.sleep(1)
            return False
        wait_for("Atrium shown", atrium_shown, 30)
        bruno.click("disconnect")
        left = time.monotonic()
        wait_for("Bruno's row gone after he left", lambda: rows() == {users[2]}, 15)
        print(f"Bruno left: his row went after {time.monotonic()-left:.1f} s; Clara's stayed.", flush=True)
