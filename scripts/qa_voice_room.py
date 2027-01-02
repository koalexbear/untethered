"""Three distinct native clients, each with its own Matrix device, mic and speaker."""
import array
import cmath
import io
import json
import math
import os
import subprocess as sp
import threading
import time
from collections import deque
from contextlib import ExitStack
from pathlib import Path
from urllib.parse import quote

from PIL import Image
from qa_desktop_dm import sfu_participants
from qa_layout import WORDS, Layout, resolve
from qa_native_paste import child, isolated_env, start_display, wait_for
from qa_ui import CHAT_X, GREEN, Ui, clean, near, read

MEMBER = "org.matrix.msc3401.call.member"
TONES = (410, 670, 1030, 530, 830)
PCM = [array.array("h", (round(7000 * math.sin(n * math.tau * hz / 48000))
                        for n in range(4800))).tobytes() for hz in TONES]
SILENCE = len(PCM)
PCM.append(bytes(len(PCM[0])))
# 100 ms, every fourth sample. Bin amplitudes distinguish both superimposed
# tones from one stream, our own echo, comfort noise, and stale queued audio.
BINS = [[cmath.exp(-1j * math.tau * hz * n / 12000) for n in range(1200)] for hz in TONES]


def client_cores(i):
    cores=sorted(os.sched_getaffinity(0))
    return cores[4*i:4*i+4] if len(cores)>=4*i+4 else cores[:4]


class Desktop:
    def __init__(self,stack,root,env,i,kde=None,*,prefix=(),room="Atrium",log=None,pipe=None,command=None):
        self.env=env
        self.i=i
        self.kde=kde
        self.room=room
        # A click on a voice channel in the room list opens it and joins its
        # call (14e985b). Leave it unclicked until the fixture joins: it opens
        # by itself as the account's only room (test_group).
        self.voice=room=="Atrium"
        self.tone=i
        self.windows=deque(maxlen=12)
        self.audit=None
        self.stats=None  # UNTETHERED_QA_VIDEO_STATS log, when enabled
        # The call controls' map (qa_layout.py); a KWin window's content
        # starts below its 28 px title bar.
        self.layout=Layout(env["UNTETHERED_QA_LAYOUT"],(0,28) if kde else (0,0))
        # When a list: (monotonic time read, 12 kHz samples) per 100 ms window.
        self.capture=None
        # When the current input signal started feeding (qa_voice_processing).
        self.fed=0.0
        pcm=["--raw","--rate=48000","--channels=1","--format=s16le","--latency-msec=40"]
        def process(args,**kw):
            proc=sp.Popen(args,env=env,stderr=sp.DEVNULL,**kw)
            def stop():
                proc.terminate();proc.wait(timeout=5)
            stack.callback(stop)
            return proc
        source=process(["pacat","--playback",f"--device=Mic{i}",*pcm],stdin=sp.PIPE,bufsize=0)
        if pipe:
            # Less queued input, so a new signal reaches the client sooner.
            import fcntl
            fcntl.fcntl(source.stdin.fileno(),1031,pipe)  # F_SETPIPE_SZ
        speaker=process(["pacat","--record",f"--device=Out{i}.monitor",*pcm],stdout=sp.PIPE)
        def feed():
            # `tone` is an index into PCM or a signal of whole 100 ms pieces,
            # fed 100 ms at a time so a new signal starts within one.
            fed,at=None,0
            try:
                while True:
                    tone=self.tone
                    signal=tone if isinstance(tone,bytes) else PCM[tone]
                    if tone is not fed:fed,at,self.fed=tone,0,time.monotonic()
                    source.stdin.write(signal[at:at+9600])
                    at=(at+9600)%len(signal)
            except (BrokenPipeError,ValueError):pass
        def listen():
            while data:=speaker.stdout.read(9600):
                samples=array.array("h");samples.frombytes(data)
                if (capture:=self.capture) is not None:
                    # A 4-sample average before decimating keeps most of
                    # the band above 6 kHz from folding into the analysis.
                    capture.append((time.monotonic(),[sum(samples[n:n+4])/4 for n in range(0,len(samples),4)]))
                samples=samples[::4]
                amps=[2*abs(sum(v*c for v,c in zip(samples,b)))/len(samples) for b in BINS]
                self.windows.append(amps)
                if (audit:=self.audit) is not None:audit.append((time.monotonic(),amps))
        for fn in (feed,listen):threading.Thread(target=fn,daemon=True).start()
        if kde:
            self.attach(room)
            return
        # Limit per-client rendering/codec parallelism in this three-GUI fixture.
        # Separate four-core sets, when available, stand in for separate machines.
        cores=client_cores(i)
        # `command` runs the Windows client under Wine instead.
        wine=command is not None
        command=command or [os.getenv("UNTETHERED_QA_UI_CLIENT") or os.getenv("UNTETHERED_QA_CLIENT")
                            or root/"rust-client/target/debug/untethered-iced"]
        self.client=stack.enter_context(child([*prefix,"taskset","-c",",".join(map(str,cores)),*command],env,stderr=log))
        def window():
            assert self.client.poll() is None,f"client {i+1} exited"
            return self.cmd("xdotool","search","--onlyvisible","--name","Yapwing",check=False).strip()
        self.win=wait_for(f"client {i+1} window",window,35).splitlines()[0]
        self.show(room,f"client {i+1}")
        # Wine stops painting a window that moves without a window manager;
        # a `command` client keeps the size it opens at, which is this one.
        if not wine:
            self.cmd("xdotool","windowmove",self.win,"0","0")
            self.cmd("xdotool","windowsize",self.win,"1180","760")

    def attach(self,room):
        """Wait for KWin's client window and open `room` in it."""
        kde=self.kde
        self.client=kde.native
        def opened():
            assert self.client.poll() is None,"Wayland client exited"
            return kde.window("^Yapwing")
        self.win=wait_for("Wayland call window",opened,35)
        kde.position(self.win,0,0,1180,850)
        self.show(room,"Wayland client")

    def show(self,room,who):
        """Wait until `room` is the open room, after the first sync."""
        def shown():
            assert self.client.poll() is None,who+" exited"
            if room in self.title():return True
            # matrix-sdk shows its stored rooms before the first sync and may
            # open another one first. A voice channel must open by itself, as
            # the account's only room (test_group); open others from the sidebar.
            if self.voice:return False
            spot=next(((x,y) for w,x,y in self.words() if w==room.lower() and x<CHAT_X),None)
            if spot:self.press(*spot)
            return False
        try:wait_for(f"{who} opened {room}",shown,35)
        except RuntimeError:
            if debug:=os.environ.get("KWIN_QA_DEBUG"):self.image().save(Path(debug)/f"open-{self.i}.png")
            print(f"{who} title:",self.title().strip(),"labels:",[w for w,_,_ in self.words()],flush=True)
            raise

    def restart(self,room="Atrium"):
        """KWin desktops: quit the client and start it on the same profile."""
        self.kde.restart_native()
        self.attach(room)

    def cmd(self,*args,check=True):
        return sp.run(args,env=self.env,text=True,capture_output=True,timeout=8,check=check).stdout

    def image(self):
        """A screenshot in the same coordinates as words() and click()."""
        if self.kde:return self.kde.capture()
        shot=sp.check_output(["import","-window",self.win,"png:-"],env=self.env,timeout=8)
        return Image.open(io.BytesIO(shot)).convert("RGB")

    def words(self):
        if self.kde:
            return [(clean(w),x,y) for w,x,y in self.kde.words((0,28,1180,850))]
        # The voice roster's grey names need the sidebar pass.
        return [(clean(w),x,y) for w,x,y in read(self.image(),sidebar=True)]

    @property
    def ui(self):
        # KWin windows are 1180×850 frames below a 28 px title bar.
        point=lambda pos:self.hover(*map(int,pos))
        if self.kde:return Ui(self.words,point,self.image,width=1180,height=822,origin=(0,28))
        return Ui(self.words,point,self.image,width=1180,height=760)

    def press(self,x,y):
        if self.kde:
            self.kde.actions("pointer",[{"type":"pointerMove","x":x,"y":y},{"type":"pause","duration":380},
                {"type":"pointerDown","button":0},{"type":"pause","duration":170},{"type":"pointerUp","button":0}])
        else:self.cmd("xdotool","mousemove","--window",self.win,str(x),str(y),"click","1")

    def shot(self):
        if self.kde:return self.kde.capture().crop((0,0,1180,850))
        return Image.open(io.BytesIO(sp.check_output(["import","-window",self.win,"png:-"],env=self.env,timeout=6))).convert("RGB")

    def hover(self,x,y):
        if self.kde:self.kde.actions("pointer",[{"type":"pointerMove","x":x,"y":y}])
        else:self.cmd("xdotool","mousemove","--window",self.win,str(x),str(y))

    def right_press(self,x,y):
        if self.kde:
            self.kde.actions("pointer",[{"type":"pointerMove","x":x,"y":y},{"type":"pause","duration":380},
                {"type":"pointerDown","button":2},{"type":"pause","duration":170},{"type":"pointerUp","button":2}])
        else:self.cmd("xdotool","mousemove","--window",self.win,str(x),str(y),"click","3")

    def user_menu(self,user,place="voice-user"):
        """Open `user`'s right-click menu (calls plan U3) from their row under
        the voice channel, or from `place`, such as "stage-tile"."""
        if self.layout.get("context-menu"):self.close_menu()
        name=f"{place}:{user}"
        self.close_popups(name)
        # inputsynth sometimes drops an event: try the right click again.
        for attempt in range(3):
            self.right_press(*self.layout.wait(name))
            try:return wait_for(f"{user}'s menu",lambda:self.layout.get("menu-user-volume"),6)
            except RuntimeError:
                if attempt==2:
                    print(f"Desktop {self.i+1}",self.layout.missing(),flush=True)
                    raise

    def close_menu(self):
        if self.kde:self.kde.keys(("Down","\ue00c"),("Up","\ue00c"))
        else:self.cmd("xdotool","windowfocus",self.win,"key","Escape")
        wait_for("menu closed",lambda:not self.layout.get("context-menu"),6)

    def scroll(self,x,y,dy):
        """Turn the mouse wheel over (x, y); a positive dy scrolls down."""
        if self.kde:
            self.kde.actions("wheel",[{"type":"scroll","x":x,"y":y,"deltaX":0,"deltaY":dy}])
            # The client only applies the axis event with the next pointer frame.
            self.kde.actions("pointer",[{"type":"pointerMove","x":x+2,"y":y+2}])
        else:self.cmd("xdotool","mousemove","--window",self.win,str(x),str(y),
                      "click","--repeat",str(max(1,abs(dy)//60)),"5" if dy>0 else "4")

    def devices_panel(self,end):
        """Scroll the Voice Settings popup to its "top" or "bottom"."""
        x,y=self.layout.wait("voice-settings")
        self.scroll(x,y,600 if end=="bottom" else -600)

    def settings(self,open=True):
        """Open or close Voice Settings from the Voice Connected panel."""
        want="on" if open else "off"
        if self.layout.state("voice-settings-open")!=want:
            self.press(*self.layout.wait("voice-settings-open"))
            wait_for("Voice Settings "+("open" if open else "closed"),
                     lambda:self.layout.state("voice-settings-open")==want,6)

    def close_popups(self,name):
        """A click outside an open popup only closes it: close any that
        `name` isn't in before clicking it. The control that opened one
        closes it anyway."""
        if name in ("voice-settings-open","mute-menu","deafen-menu","settings-input","settings-output"):return
        for popup in ("voice-settings","go-live","input-menu","output-menu","settings-input-menu","settings-output-menu","context-menu"):
            if self.layout.get(popup) and not self.layout.inside(name,popup):
                self.press(*self.layout.find(name))
                wait_for(popup+" closed",lambda:not self.layout.get(popup),6)

    def reveal(self,name):
        """Scroll Voice Settings until `name` shows whole; its centre."""
        for _ in range(20):
            if self.layout.inside(name,"voice-settings"):return self.layout.find(name)
            c,area=self.layout.get(name),self.layout.get("voice-settings")
            if c and area:
                x,y=self.layout.centre(area)
                self.scroll(x,y,120 if c["y"]>area["y"] else -120)
            time.sleep(.45)
        raise RuntimeError(f"{name} not shown in Voice Settings; {self.layout.missing()}")

    def voice_page(self,open=True):
        """Open User Settings on its Voice & Video page (calls plan U2), from
        the user panel's gear and the sidebar, or close it."""
        layout=self.layout
        if not open:
            if layout.get("settings-close"):
                self.close_popups("settings-close")
                self.press(*layout.find("settings-close"))
                wait_for("User Settings closed",lambda:not layout.get("settings-close"),8)
            return
        if layout.state("settings-voice")=="selected":return
        if not layout.get("settings-voice"):
            self.close_popups("user-settings")
            self.press(*layout.wait("user-settings"))
        self.press(*layout.wait("settings-voice"))
        wait_for("Voice & Video page",lambda:layout.state("settings-voice")=="selected"
                 and layout.get("input-mode-voice"),8)

    def reveal_page(self,name):
        """Scroll the settings page until `name` shows whole; its centre."""
        for _ in range(30):
            if self.layout.inside(name,"settings-page"):return self.layout.find(name)
            c,area=self.layout.get(name),self.layout.get("settings-page")
            if c and area:
                x,y=self.layout.centre(area)
                self.scroll(x,y,120 if c["y"]>area["y"] else -120)
            time.sleep(.45)
        raise RuntimeError(f"{name} not shown on the settings page; {self.layout.missing()}")

    def title(self):
        if self.kde:return self.kde.command("kdotool","getwindowname",self.win,check=False).stdout
        return self.cmd("xdotool","getwindowname",self.win,check=False)

    def click(self,label):
        if self.kde:self.kde.command("kdotool","windowactivate",self.win)
        if label=="join" and self.voice and self.room not in self.title():
            # Join from the room list, which also opens the voice channel.
            self.press(*wait_for(self.room+" in the room list",lambda:next(
                ((x,y) for w,x,y in self.words() if w==self.room.lower() and x<CHAT_X),None),12))
            return
        if label in ("voice","video"):
            # DM calls start from the phone and camera icons in the channel header.
            tip="start "+label+" call"
            self.press(*wait_for(tip,lambda:self.ui.header(tip),20))
            return
        if label=="push-to-talk":
            # Beside Join voice before joining; during a call, the input mode
            # on the Voice & Video page.
            if spot:=self.layout.find("ptt-header"):
                self.press(*spot)
                return
            self.voice_page()
            want="input-mode-voice" if self.layout.state("input-mode-ptt")=="selected" else "input-mode-ptt"
            self.press(*self.reveal_page(want))
            wait_for("input mode "+want,lambda:self.layout.state(want)=="selected",6)
            self.voice_page(False)
            return
        if label in WORDS or label in ("stop","cancel","sharing"):
            # The call's icon-only controls, through the control map.
            try:name=wait_for(label,lambda:resolve(self.layout,label),12)
            except RuntimeError:
                print(f"Desktop {self.i+1}",self.layout.missing(),flush=True)
                raise
            self.close_popups(name)
            self.press(*self.layout.find(name))
            return
        x,y=wait_for(label,lambda:next(((x,y) for word,x,y in self.words() if word==label),None),12)
        self.press(x,y)

    def open_stage(self):
        """Calls start docked in the sidebar; expand this client to the stage
        from the Voice Connected panel's room link (the control map's
        `call-room`), or the preview's "Open call view"."""
        def opened():
            if self.layout.get("stage-theater"):return True
            if spot:=self.layout.find("call-room"):self.press(*spot)
            elif "open" in {w for w,_,_ in self.words()}:self.click("open")
            return False
        wait_for("call stage",opened,20)

    def hears(self,expected):
        windows=list(self.windows)
        return len(windows)==12 and all(all(a>500 if f in expected else a<200 for a,f in zip(amps,TONES))
                                        for amps in windows)


def evidence(desks,name):
    """Save each client's window as <name>-<n>.png under RTC_QA_SCREENSHOTS, if set."""
    if not (dest:=os.getenv("RTC_QA_SCREENSHOTS")):return
    path=Path(dest);path.mkdir(parents=True,exist_ok=True)
    time.sleep(.5)
    for i,d in enumerate(desks):
        try:d.shot().save(path/f"{name}-{i+1}.png")
        except Exception as e:print(f"Screenshot {name}-{i+1} failed: {e!r}",flush=True)


def muted_from_start(secret,user,seconds=3):
    """Poll the SFU from the join click: `user`'s microphone must be muted
    in every sample from the first one that shows it, for `seconds` after."""
    seen=[];until=None
    deadline=time.monotonic()+40
    while time.monotonic()<deadline and (until is None or time.monotonic()<until):
        for p in sfu_participants(secret,allow_empty=True):
            if p["identity"].rsplit(":",1)[0]!=user:continue
            audio=[t for t in p.get("tracks",[]) if t.get("type","AUDIO")=="AUDIO"]
            if audio:
                seen.append(audio[0].get("muted",False))
                until=until or time.monotonic()+seconds
        time.sleep(.05)
    assert seen,f"{user}'s microphone never appeared at the SFU"
    assert all(seen),f"{user}'s microphone was unmuted at the SFU: {seen}"
    return len(seen)


def ring(peer,im,user):
    """Whether `user`'s avatar in `peer`'s voice roster has the green
    speaking ring (calls plan U3): the 2 px band at the edge of its
    `voice-avatar:` box, outside the picture, mostly green. None while the
    avatar isn't shown."""
    c=peer.layout.get(f"voice-avatar:{user}")
    if not c:return None
    left,top,right,bottom=map(int,peer.layout.box(c))
    cx,cy,outer=(left+right)/2,(top+bottom)/2,(right-left)/2
    # The map's bounds are rounded and the ring's edges blend, so a third
    # of the band is enough; a picture never reaches it, nor does a ring
    # that isn't drawn.
    band=[(x,y) for y in range(top,bottom) for x in range(left,right)
          if outer-2<=math.hypot(x+.5-cx,y+.5-cy)<=outer]
    return sum(near(im.getpixel(p),GREEN,40) for p in band)>=len(band)//3


def highlights(peer,users):
    """Who `peer`'s voice roster shows speaking (indices into `users`), from
    the pixels around each avatar, or None until every avatar is shown."""
    im=peer.image()
    rings=[ring(peer,im,u) for u in users]
    return None if None in rings else {i for i,r in enumerate(rings) if r}


def red_mark(peer,name):
    """Whether the control `name` (a red MicOff, say) is on screen, red."""
    c=peer.layout.get(name)
    if not c:return False
    left,top,right,bottom=map(int,peer.layout.box(c))
    im=peer.image()
    return sum(near(im.getpixel((x,y)),(0xF2,0x3F,0x43),40) for y in range(top,bottom) for x in range(left,right))>=12


def mutes_within(desks,user,muted,limit=1.0):
    """Wait until every client's roster shows `user`'s MicOff (or none), and
    say how long it took; fail past `limit` seconds."""
    start=time.monotonic()
    while time.monotonic()-start<limit+4:
        if all(bool(d.layout.get(f"voice-muted:{user}"))==muted for d in desks):
            took=time.monotonic()-start
            assert took<=limit,f"MicOff {'appeared' if muted else 'cleared'} on all rosters after {took:.2f} s, over {limit} s"
            return took
        time.sleep(.03)
    raise RuntimeError(f"MicOff for {user} never {'appeared' if muted else 'cleared'} on all rosters")


def check_speaking(desks,names,users):
    def verify(active):
        wait_for("decoded sound matches selected inputs",lambda:all(
            d.hears({TONES[j] for j in active if j!=i}) for i,d in enumerate(desks)),12)
        expected=", ".join(names[i] for i in sorted(active)) or "silence"
        wait_for(f"all three speaking rings: {expected}",lambda:all(highlights(d,users)==active for d in desks),12)
        print(f"Speaking rings: {expected}; the pixels around each avatar matched on all 3 rosters, with decoded audio checked at each client.",flush=True)
    def stage(active):
        for i,d in enumerate(desks):d.tone=i if i in active else SILENCE
        verify(active)
    stage(set())
    for i in range(len(desks)):
        stage({i})
        stage(set())
    stage({0,2})
    stage({2})
    # Clara's input stays loud during mute. An open input or a recent
    # speaker flag alone must not keep a muted name lit. Her MicOff shows on
    # every roster within a second (calls plan U3).
    clara=users[2]
    assert not any(d.layout.get(f"voice-muted:{clara}") for d in desks)
    desks[2].click("mute")
    took=mutes_within(desks,clara,True)
    wait_for("Clara's MicOff drawn red on all 3 rosters",lambda:all(red_mark(d,f"voice-muted:{clara}") for d in desks),4)
    verify(set())
    desks[2].click("unmute")
    cleared=mutes_within(desks,clara,False)
    verify({2})
    print(f"Mute: Clara's MicOff showed on all 3 rosters {took:.2f} s after her click (cleared {cleared:.2f} s after "
          "unmute), and her ring went out with her input still active; unmute restored it.",flush=True)
    stage(set())
    # Deafen isn't in MatrixRTC: Untethered peers tell one another in a
    # LiveKit data packet (io.untethered.call.state), so every roster here
    # shows Bruno's HeadphonesOff, and his MicOff with it.
    bruno=users[1]
    def deafened(on):
        return all(bool(d.layout.get(f"voice-deafened:{bruno}"))==on and bool(d.layout.get(f"voice-muted:{bruno}"))==on
                   for d in desks)
    desks[1].click("deafen")
    wait_for("Bruno's HeadphonesOff and MicOff on all 3 rosters",lambda:deafened(True),6)
    wait_for("Bruno's HeadphonesOff drawn red on all 3 rosters",lambda:all(red_mark(d,f"voice-deafened:{bruno}") for d in desks),4)
    desks[1].click("undeafen")
    wait_for("Bruno's HeadphonesOff gone from all 3 rosters",lambda:deafened(False),6)
    print("Deafen: Bruno's red HeadphonesOff and MicOff showed on all 3 rosters and cleared when he undeafened.",flush=True)


def check_theater(desks,users):
    """Alice opens the stage from her Voice Connected panel's room link and
    turns on Theater: the sidebar goes, and the stage's control bar (calls
    plan U6) sits at its bottom centre with Mute and Deafen, which work
    there. Bruno's muted tile shows MicOff on her stage."""
    alice=desks[0]
    for i,d in enumerate(desks):d.tone=i  # check_speaking left everyone silent
    alice.press(*alice.layout.wait("call-room"))
    alice.layout.wait("stage-theater","off",20)
    alice.click("theater")
    width=alice.image().width
    def centred():
        # The sidebar is gone; the bar sits at the bottom centre, nothing
        # overlays the stage's corner.
        bar,mute=alice.layout.get("stage-bar"),alice.layout.get("bar-mute")
        if not bar or not mute or alice.layout.get("call-status") or alice.layout.get("mute"):return False
        left,top,right,bottom=alice.layout.box(bar)
        return abs((left+right)/2-width/2)<12 and bottom>alice.image().height-90
    wait_for("Theater with the control bar at the bottom centre",centred,15)
    evidence(desks,"voice-room-theater")
    alice.click("mute")
    wait_for("Alice muted from Theater",lambda:desks[1].hears({1030}) and desks[2].hears({670}),12)
    wait_for("Alice's own tile shows MicOff",lambda:alice.layout.get(f"stage-muted:{users[0]}"),6)
    alice.click("unmute")
    wait_for("Alice unmuted from Theater",lambda:desks[1].hears({410,1030}) and desks[2].hears({410,670}),12)
    wait_for("Alice's MicOff gone",lambda:not alice.layout.get(f"stage-muted:{users[0]}"),6)
    # Bruno mutes: his badge on Alice's stage shows MicOff, then not.
    bruno=desks[1]
    bruno.click("mute")
    wait_for("Bruno's MicOff on Alice's stage",lambda:alice.layout.get(f"stage-muted:{users[1]}"),8)
    bruno.click("unmute")
    wait_for("Bruno's MicOff gone from Alice's stage",lambda:not alice.layout.get(f"stage-muted:{users[1]}"),8)
    alice.click("exit")
    alice.layout.wait("stage-theater","off",12)
    alice.click("chat")
    alice.layout.wait("stage-chat","on")
    assert alice.layout.get("bar-disconnect") and alice.layout.get(f"stage-tile:{users[1]}")
    evidence(desks,"voice-room-chat-dock")
    alice.cmd("xdotool","windowsize",alice.win,"760","600")
    wait_for("narrow window makes room for chat",lambda:not alice.layout.get("call-room")
             and alice.layout.get("dock-close") and alice.layout.get("bar-disconnect"),8)
    dock=alice.layout.get("chat-dock")
    bar=alice.layout.get("stage-bar")
    assert bar["x"]>=0 and bar["x"]+bar["w"]<=dock["x"] and dock["x"]+dock["w"]<=761
    alice.press(*alice.layout.wait("dock-close"))
    alice.layout.wait("stage-chat","off")
    alice.click("chat")
    alice.layout.wait("stage-chat","on")
    alice.cmd("xdotool","windowsize",alice.win,"1180","760")
    alice.layout.wait("call-room")  # the wide layout has restored the sidebar
    alice.press(*alice.layout.wait("dock-expand"))
    wait_for("back to the docked call",lambda:alice.layout.find("call-room") and not alice.layout.get("stage-theater"),12)
    print("Theater: the call-room link opened the stage; in Theater the control bar sat at the bottom centre with no "
          "sidebar panel over the stage, Mute/Unmute there silenced and restored Alice at both peers, and MicOff "
          "showed on Alice's and Bruno's tile badges while each was muted.",flush=True)


def test_group(tmp,hs,name,root,backend,seed,http,secret,*,share=False,camera=False,ptt=False,layout=False,reconnect=False,processing=False,jwt=None):
    dirs=[tmp/f"p{i}" for i in range(3)]
    for p in dirs:p.mkdir()
    # Atrium is each account's only room, so the client opens it by itself.
    # Push-to-talk is armed in the open voice channel's header, and a click on
    # Atrium in the room list would join its call (14e985b). A seeded
    # "media-proof" room stays in the client's store and opens first.
    credentials=[seed(p,hs,room=False) for p in dirs]
    users=["@"+f["username"]+":"+name for f,_ in credentials]
    auth=credentials[0][1]
    assert len(set(users))==3
    names=("Alice","Bruno","Clara")
    for user,(_,hdr),label in zip(users,credentials,names):
        http("PUT",hs+"/_matrix/client/v3/profile/"+quote(user,safe="")+"/displayname",headers=hdr,json={"displayname":label})
    room=http("POST",hs+"/_matrix/client/v3/createRoom",headers=auth,json={
        "name":"Atrium","preset":"private_chat","invite":users[1:],
        "creation_content":{"type":"org.matrix.msc3417.call"},
        "power_level_content_override":{"events":{MEMBER:0,"org.matrix.msc4143.rtc.slot":0}},
        "initial_state":[{"type":"m.room.encryption","state_key":"","content":{"algorithm":"m.megolm.v1.aes-sha2"}}]
    }).json()["room_id"]
    api=hs+"/_matrix/client/v3/rooms/"+quote(room,safe="")
    for _,hdr in credentials[1:]:http("POST",api+"/join",headers=hdr,json={})

    def member_events():
        return [(e["sender"],e["event_id"],e["content"].get("created_ts")) for e in http("GET",api+"/state",headers=auth).json()
                if e["type"]==MEMBER and e["content"].get("application")=="m.call"]
    def members():
        return sorted(sender for sender,_,_ in member_events())
    def no_ring():
        # Prove no timeline event (including an encrypted wrapper hiding a ring)
        # was sent in this fresh room. Examine all pages, not just the last sync.
        args={"dir":"b","limit":100}
        while True:
            batch=http("GET",api+"/messages",headers=auth,params=args).json()
            unexpected=[e["type"] for e in batch["chunk"] if "state_key" not in e or e["type"] in
                        {"org.matrix.msc4075.rtc.notification","org.matrix.msc4075.call.notify","m.call.invite"}]
            assert not unexpected,unexpected
            if not batch.get("end") or not batch["chunk"]:break
            args["from"]=batch["end"]
    def publications(n):
        peers=sfu_participants(secret)
        if len(peers)!=n:return None
        tracks={}
        for p in peers:
            a=[t for t in p.get("tracks",[]) if t.get("type","AUDIO")=="AUDIO"]
            if len(a)!=1:return None
            assert a[0]["encryption"]=="GCM" and a[0]["source"]=="MICROPHONE"
            tracks[p["identity"].rsplit(":",1)[0]]=(p["sid"],a[0]["sid"])
        return tracks if set(tracks)==set(users[:n]) else None
    desks=[]
    with ExitStack() as stack:
        sock=tmp/"pulse"
        link=logs=None
        if reconnect:
            # Bruno's own link to the Matrix and call services, to cut.
            from urllib.parse import urlsplit
            from qa_rtc_link import client_link
            link=client_link(stack,[urlsplit(u).port for u in (hs,"https://"+name,jwt)]+[18820],"room")
            logs=[Path(os.environ.get("KWIN_QA_DEBUG") or d)/f"native-{i}.log" for i,d in enumerate(dirs)]
        for i,d in enumerate(dirs):
            wayland=((share or camera or ptt=="wayland") and i==0) or (layout and i in (1,2))
            env=isolated_env(d,backend,"wayland" if wayland else "x11");env.update(TOKIO_WORKER_THREADS="2",RAYON_NUM_THREADS="2",GOMAXPROCS="2")
            # Plain --room-ptt checks the in-window key on its own.
            if ptt=="window":env["UNTETHERED_GLOBAL_SHORTCUTS"]="0"
            if not wayland:start_display(stack,d,env,"x11")
            env.update(PULSE_SERVER="unix:"+str(sock),PULSE_SOURCE=f"Mic{i}.monitor",PULSE_SINK=f"Out{i}")
            log=None
            if reconnect:
                env["UNTETHERED_QA_RECOVERY"]="1"
                log=stack.enter_context(logs[i].open("w"))
            if share or camera:
                # Debug builds print per-track video stats every second.
                env["UNTETHERED_QA_VIDEO_STATS"]="1"
                # KWIN_QA_DEBUG keeps the logs after the disposable home is removed.
                logs=Path(os.environ.get("KWIN_QA_DEBUG") or d)/f"native-{i}.log"
                log=stack.enter_context(logs.open("w"))
            if i==0:
                stack.enter_context(child(["pulseaudio","-n","--daemonize=no","--exit-idle-time=-1","--use-pid-file=no",
                    f"--load=module-native-protocol-unix socket={sock} auth-anonymous=1",
                    *(f"--load=module-null-sink sink_name={k}{j} channels=1 rate=48000" for j in range(3) for k in ("Mic","Out"))],env))
                wait_for("private audio devices",lambda:sock.is_socket() and
                         "Out2" in sp.run(["pactl","list","short","sinks"],env=env,capture_output=True,text=True).stdout)
            kde=None
            if wayland:
                from qa_kwin import KWin
                # The sharer's desktop has Plasma's panel and tray (qa_window_share.popout_tray).
                kde=KWin(stack,d,root,backend,env=env,screencast=ptt!="wayland",native_log=log,
                         global_shortcuts=ptt=="wayland",tray="plasma" if share else False)
            prefix=link.prefix if reconnect and i==1 else ()
            desks.append(Desktop(stack,root,env,i,kde,prefix=prefix,log=log,pipe=16384 if processing and i==0 else None))
            if log:desks[-1].stats=logs
        try:
            def audio_counts():
                def devices(kind):
                    return {v["name"]:int(v["index"]) for v in json.loads(desks[0].cmd("pactl","-f","json","list",kind))}
                def streams(kind,port):
                    return [int(v[port]) for v in json.loads(desks[0].cmd("pactl","-f","json","list",kind))
                            if v["properties"].get("application.name")=="Untethered"]
                sources,sinks=devices("sources"),devices("sinks")
                inputs,outputs=streams("source-outputs","source"),streams("sink-inputs","sink")
                return [(inputs.count(sources[f"Mic{i}.monitor"]),outputs.count(sinks[f"Out{i}"])) for i in range(3)]
            def sidebar(peer,n):
                # Each participant's row under the voice channel, with their
                # name (calls plan U3).
                return all((names[i].lower() in peer.layout.text(f"voice-user:{u}").lower())==(i<n)
                           for i,u in enumerate(users))
            original={}
            if ptt:
                desks[0].click("push-to-talk")
                if ptt=="wayland":
                    # Arming push-to-talk binds its portal shortcut (the
                    # toggles in any app wait until the Keybinds page binds
                    # them). The portal names the app from its registered
                    # app ID's desktop file, not from the launcher's scope.
                    offered=desks[0].kde.accept_shortcuts({"untethered","talk","pause"})
                    assert "mute" not in offered and "deafen" not in offered,offered
                    print("KDE's Global Shortcuts Requested dialog named Untethered and offered Push to talk (Pause) "
                          f"alone; accepted ({len(offered)} words read).",flush=True)
                for d in desks[1:]:d.audit=[]
            # Plain --voice-room: Clara mutes in her user panel before she
            # joins (calls plan U1), and unmutes once all three are in.
            join_muted=not (share or camera or ptt or layout or reconnect or processing)
            if join_muted:
                # Open just the voice channel's text, from outside its timeline.
                alice=desks[0]
                alice.click("mentions")
                wait_for("left the voice room timeline",lambda:not alice.layout.get("ptt-header"),8)
                alice.press(*alice.layout.wait(f"voice-chat:{room}"))
                alice.layout.wait("ptt-header")
                assert members()==[] and not alice.layout.get("call-room")
            for i,d in enumerate(desks):
                if i==2 and join_muted:
                    d.click("mute")
                    wait_for("Clara muted before joining",lambda:d.layout.state("mute")=="on",8)
                d.click("join")
                if i==2 and join_muted:samples=muted_from_start(secret,users[2])
                wait_for("silent join membership",lambda:members()==sorted(users[:i+1]))
                if i==1:
                    wait_for("pair audio before third joins",lambda:desks[0].hears({670}) and desks[1].hears(set() if ptt else {410}),20)
                    original=wait_for("original pair",lambda:publications(2))
                    assert audio_counts()==[(int(not ptt),1),(1,1),(0,0)]
                    # The same moment before and after the call controls change.
                    evidence(desks,"voice-room-pair")
            tracks=wait_for("three encrypted microphone publications",lambda:publications(3))
            evidence(desks,"voice-room-joined")
            if join_muted:
                wait_for("Alice and Bruno hear only each other",lambda:desks[0].hears({670}) and desks[1].hears({410})
                         and desks[2].hears({410,670}),20)
                assert audio_counts()==[(1,1),(1,1),(0,1)]
                wait_for("Clara's MicOff on all three rosters",lambda:all(d.layout.get(f"voice-muted:{users[2]}") for d in desks),8)
                print(f"Clara joined muted: the SFU reported her microphone muted in all {samples} samples from its "
                      "first appearance; Alice and Bruno heard no 1030 Hz; her client opened no capture stream; "
                      "all three rosters showed her MicOff.",flush=True)
                desks[2].click("unmute")
                wait_for("Clara's MicOff gone",lambda:not any(d.layout.get(f"voice-muted:{users[2]}") for d in desks),8)
            expected=[set(TONES[:3])-{hz} for hz in TONES[:3]]
            if ptt:
                for tones in expected:tones.discard(410)
            wait_for("three-client decoded audio",lambda:all(d.hears(h) for d,h in zip(desks,expected)),25)
            assert {u:tracks[u] for u in original}==original
            # One mixed playback stream per client, however many peers it hears.
            assert audio_counts()==[(int(not ptt),1),(1,1),(1,1)]
            wait_for("participant names under the voice channel",lambda:all(sidebar(d,3) for d in desks),8)
            no_ring()
            for i,heard in enumerate(expected):
                print(f"Client {i+1}: input {TONES[i]} Hz; speaker received {sorted(heard)} Hz, no self tone (12 consecutive 100 ms windows).",flush=True)
            print("Three joined devices, three GCM microphones, one mixed playback stream per client; zero ring or other non-state events.",flush=True)
            # Connection info (calls plan C4): every panel's signal measured its SFU link.
            def signals():
                tips=[(d.layout.get("connection") or {}).get("tip","") for d in desks]
                return all(d.layout.state("connection")=="good" for d in desks) and all(t.startswith("Ping: ") for t in tips) and tips
            print("Voice Connected signals: good,",", ".join(wait_for("every panel's connection signal",signals,15)),flush=True)
            if ptt:
                from qa_room_ptt import check_ptt
                keys=check_ptt(stack,desks,audio_counts,lambda:publications(3)==tracks,None if ptt=="window" else ptt,
                               sfu=(secret,users[0]))
            elif layout:
                from qa_room_layout import check_layout
                check_layout(stack,desks,users,secret,tracks,publications)
            elif processing:
                from qa_voice_processing import check_processing
                check_processing(desks,names,secret,users,dirs)
                assert publications(3)==tracks and audio_counts()==[(1,1)]*3
            elif reconnect:
                from qa_room_reconnect import check_reconnect
                tracks=check_reconnect(desks,users,names,link,logs,member_events,members,publications,audio_counts)
                # Clara's departure below must leave Alice's and Bruno's current tracks alone.
                original={u:tracks[u] for u in users[:2]}
            elif not share and not camera:
                from qa_room_volume import check_volume
                check_volume(desks,users)
                assert publications(3)==tracks and audio_counts()==[(1,1)]*3
                check_speaking(desks,names,users)
                assert publications(3)==tracks
                check_theater(desks,users)
                assert publications(3)==tracks
            if share:
                # A room for Alice to browse while she shares. Not seeded:
                # the client would open it before Atrium (cc7c62c).
                http("POST",hs+"/_matrix/client/v3/createRoom",headers=credentials[0][1],
                     json={"name":"media-proof","preset":"private_chat"})
                from qa_window_share import window_share
                window_share(stack,desks,secret,tracks,publications,users)
            if camera:
                from qa_room_camera import room_camera
                preview=room_camera(stack,desks,secret,tracks,publications)
            if not layout:desks[2].click("leave")
            wait_for("third device left MatrixRTC",lambda:members()==sorted(users[:2]))
            remaining=wait_for("third device left SFU",lambda:publications(2))
            assert remaining==original
            desks[0].tone=3;desks[1].tone=4
            wait_for("fresh two-party audio after leave",lambda:desks[0].hears({830}) and desks[1].hears({530}) and desks[2].hears(set()),20)
            assert publications(2)==original
            assert audio_counts()==[(1,1),(1,1),(0,0)]
            wait_for("remaining pair in sidebar",lambda:all(sidebar(d,2) for d in desks),8)
            print("Client 3 left. Clients 1 and 2 decoded fresh 830/530 Hz with unchanged participant and GCM microphone SIDs; client 3's speaker was silent.",flush=True)
            for d in desks[:2]:d.click("leave")
            wait_for("empty voice roster",lambda:not members())
            wait_for("all desktop audio streams released",lambda:audio_counts()==[(0,0)]*3)
            no_ring()
            print("Final leave: 0 active memberships, 0 Untethered audio streams, 0 ring events.",flush=True)
            if camera:
                from qa_room_camera import camera_preview
                camera_preview(desks[0],secret,*preview)
            if ptt=="wayland":
                from qa_room_ptt import check_restart
                check_restart(desks[0],keys,lambda:members()==users[:1],lambda:not members())
        except Exception:
            for d in desks:
                print("Desktop",d.i+1,"labels:",[w for w,_,_ in d.words()],"PCM amplitudes:",[int(n) for n in d.windows[-1]] if d.windows else [])
                print("Desktop",d.i+1,d.layout.missing(),"· call status:",d.layout.text("call-status"),"· notes:",d.layout.text("call-notes"),flush=True)
            print("Voice roster size:",len(members()),flush=True)
            raise
