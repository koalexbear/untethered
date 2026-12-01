"""Measure local mixer changes at all three clients' actual speaker monitors."""
import json
from pathlib import Path
from statistics import median

from qa_native_paste import wait_for


def check_volume(desks,users):
    alice,_,_=desks
    layout=alice.layout
    # Each participant's User Volume is in their right-click menu (calls plan
    # U3), here from their row under the voice channel: a slider with the
    # percent beside it, then Mute (for Alice only) with its tick box. Arrow
    # keys move the slider while the pointer is on its row; ctrl-click gives
    # back 100 %.
    who={"bruno":users[1],"clara":users[2]}

    def percent():
        words=layout.text("menu-user-volume").split()
        p=next((w[:-1] for w in words if w.endswith("%")),"")
        return int(p) if p.isdecimal() else None

    def set_gain(name,old,new,reset=False):
        alice.user_menu(who[name])
        wait_for(f"{name} slider at {old}%",lambda:percent()==old,8)
        x,y=layout.find("menu-user-volume-slider")
        alice.cmd("xdotool","windowfocus",alice.win,"mousemove","--window",alice.win,str(x),str(y))
        if reset:alice.cmd("xdotool","keydown","ctrl","click","1","keyup","ctrl")
        else:alice.cmd("xdotool","key","--repeat",str(abs(new-old)//5),"--delay","65",
                       "Left" if new<old else "Right")
        wait_for(f"{name} slider at {new}%",lambda:percent()==new,8)
        alice.close_menu()

    def local_mute(name,mute,then):
        """Tick or untick Mute in their menu (it closes the menu), then
        find their volume at `then` percent."""
        alice.user_menu(who[name])
        wait_for(f"{name}'s Mute "+("unticked" if mute else "ticked"),
                 lambda:layout.state("menu-mute")==("off" if mute else "on"),6)
        alice.press(*layout.find("menu-mute"))
        wait_for("menu closed",lambda:not layout.get("context-menu"),6)
        alice.user_menu(who[name])
        wait_for(f"{name} at {then}% with Mute "+("ticked" if mute else "unticked"),
                 lambda:percent()==then and layout.state("menu-mute")==("on" if mute else "off"),6)
        alice.close_menu()

    def fresh():
        for d in desks:d.windows.clear()

    def levels(windows):
        return [[median(frame[j] for frame in frames) for j in range(3)] for frames in windows]

    fresh()
    def baseline():
        windows=[list(d.windows) for d in desks]
        if all(len(frames)==12 and all(all(amp<200 if i==j else 6000<amp<8000
               for j,amp in enumerate(f[:3])) for f in frames) for i,frames in enumerate(windows)):
            return levels(windows)
    reference=wait_for("unattenuated six-path reference",baseline,12)

    def measure(bruno,clara):
        fresh()  # No pre-adjustment samples in any receiver's measurement.
        def steady():
            windows=[list(d.windows) for d in desks]
            for i,frames in enumerate(windows):
                if len(frames)!=12:return None
                for f in frames:
                    for j,amp in enumerate(f):
                        gain=([0,bruno,clara][j] if i==0 and j<3 else 100)/100
                        if j>=3 or i==j or gain==0:
                            if amp>160:return None
                        elif abs(amp/reference[i][j]-gain)>max(.02,.05*gain):
                            return None
            return levels(windows)
        measured=wait_for(f"six independent levels with Alice's Bruno/Clara at {bruno}%/{clara}%",steady,12)
        def pair(i,a,b):return f"{measured[i][a]:.0f}/{measured[i][b]:.0f}"
        print(f"Alice's menus {bruno}%/{clara}%: Alice hears Bruno/Clara {pair(0,1,2)}, "
              f"Bruno hears Alice/Clara {pair(1,0,2)}, Clara hears Alice/Bruno {pair(2,0,1)} "
              "(median PCM amplitudes; 12 consecutive 100 ms windows checked).",flush=True)

    measure(100,100)
    set_gain("bruno",100,25)
    measure(25,100)
    set_gain("clara",100,150)
    measure(25,150)
    set_gain("clara",150,100,reset=True)
    # Mute for Alice only takes Bruno to 0; unmuting gives back his 25 %.
    local_mute("bruno",True,0)
    measure(0,100)
    local_mute("bruno",False,25)
    measure(25,100)
    set_gain("bruno",25,0)
    measure(0,100)
    set_gain("bruno",0,100,reset=True)
    measure(100,100)
    print("User Volume from each participant's menu: slider, ctrl-click reset, and Mute with its volume given back.",flush=True)

    # A steady tone looks like noise to the suppressor. Only the path from
    # Bruno to Alice should get quieter, even though all three are talking.
    alice.user_menu(users[1])
    assert layout.state("menu-noise-suppression-off") == "on"
    assert layout.state("menu-automatic-gain") == "off"
    for level in ("standard", "strong"):
        control = "menu-noise-suppression-" + level
        alice.press(*layout.find(control))
        wait_for(level + " selected", lambda: layout.state(control) == "on", 5)
        fresh()
        def isolated():
            windows = [list(d.windows) for d in desks]
            if not all(len(w) == 12 for w in windows):
                return None
            heard = levels(windows)
            for listener in range(3):
                for talker in range(3):
                    if listener == talker:
                        continue
                    ratio = heard[listener][talker] / reference[listener][talker]
                    if (listener, talker) == (0, 1):
                        if ratio >= .5:
                            return None
                    elif not .94 < ratio < 1.06:
                        return None
            return heard
        heard = wait_for(level + " filtering only Bruno at Alice's speaker", isolated, 15)
        print(f"{level}: Alice heard Bruno at {heard[0][1]:.0f} (was {reference[0][1]:.0f}); "
              "the other five audio paths stayed within 6%.", flush=True)
    alice.press(*layout.find("menu-automatic-gain"))
    wait_for("menu closed", lambda: not layout.get("context-menu"), 6)
    alice.user_menu(users[2])
    assert layout.state("menu-noise-suppression-off") == "on" and layout.state("menu-automatic-gain") == "off"
    alice.user_menu(users[1])
    assert layout.state("menu-noise-suppression-strong") == "on" and layout.state("menu-automatic-gain") == "on"
    saved = Path(alice.env["UNTETHERED_PROFILE"]) / "voice.json"
    def saved_peers():
        return json.loads(saved.read_text()).get("peer_voices", {})
    wait_for("Bruno's settings saved locally", lambda: saved_peers() == {
        users[1]: {"noise": "strong", "automatic_gain": True}}, 6)
    alice.press(*layout.find("menu-noise-suppression-off"))
    wait_for("suppression off again", lambda: layout.state("menu-noise-suppression-off") == "on", 5)
    alice.press(*layout.find("menu-automatic-gain"))
    wait_for("menu closed", lambda: not layout.get("context-menu"), 6)
    wait_for("default settings cleared from the profile", lambda: not saved_peers(), 6)
    measure(100,100)

    # Give Bruno a quiet input. Clara hears it raw while Alice switches AGC
    # on: compare the same publication at the two real speakers.
    from qa_voice_processing import pcm, tone
    bruno, clara = desks[1:]
    bruno.tone = pcm(tone(670, 700))
    def received(desk):
        windows = list(desk.windows)
        return median(w[1] for w in windows) if len(windows) == 12 else 0
    wait_for("both listeners hearing quiet Bruno", lambda: all(600 < received(d) < 800 for d in (alice, clara)), 12)
    alice.user_menu(users[1])
    alice.press(*layout.find("menu-automatic-gain"))
    fresh()
    def louder_here():
        boosted, raw = received(alice), received(clara)
        return (boosted, raw) if 600 < raw < 800 and boosted > 1.4 * raw else None
    boosted, raw = wait_for("gain lifting Bruno only at Alice", louder_here, 12)
    print(f"Automatic gain on quiet Bruno: {boosted:.0f} at Alice versus {raw:.0f} at Clara.", flush=True)
    alice.user_menu(users[1])
    alice.press(*layout.find("menu-automatic-gain"))
    wait_for("both listeners back at Bruno's quiet level", lambda: all(600 < received(d) < 800 for d in (alice, clara)), 12)
    bruno.tone = 1
    measure(100,100)
