"""Verify the portal-selected window on both remote clients' rendered surfaces."""
import io
import json
import os
import re
import subprocess as sp
import time
from pathlib import Path

from PIL import Image
from qa_desktop_dm import sfu_participants
from qa_native_paste import wait_for


def area(peer,palette):
    raw=sp.check_output(["import","-window",peer.win,"png:-"],env=peer.env,timeout=6)
    im=Image.open(io.BytesIO(raw)).convert("RGB")
    # Two adjacent unique fields at rendered video-tile scale, not an icon.
    boxes=[]
    for color in palette:
        pts=[(x,y) for y in range(90,630,5) for x in range(290,1175,5)
             if max(abs(v-w) for v,w in zip(im.getpixel((x,y)),color))<32]
        if len(pts)<800:return False
        boxes.append((min(x for x,_ in pts),max(x for x,_ in pts),min(y for _,y in pts),max(y for _,y in pts)))
    a,b=boxes
    return 0<b[0]-a[1]<16 and abs(a[2]-b[2])<10 and abs(a[3]-b[3])<10


def green_marker(image):
    """Does a solid lime popup-sized patch appear, allowing codec loss?"""
    return sum(g>200 and r<60 and b<60 for r,g,b in
               image.convert("RGB").resize((160,100)).getdata())>45


STAT=re.compile(r"^RTC video (inbound|outbound|render) sid=(\S+) (?:source=(\w+) )?(?:rid=(\S+) )?"
                r"width=(\d+) height=(\d+) fps=([\d.]+)(.*)$",re.M)
def video_stats(desk,direction,source=None):
    """Latest UNTETHERED_QA_VIDEO_STATS sample per track SID in a client's log.

    A simulcast track's layers are keyed SID/RID (q, h and f: low to high)."""
    latest={}
    for m in STAT.finditer(desk.stats.read_text(errors="replace")):
        if m[1]==direction and (source is None or m[3]==source):
            extra=dict(kv.split("=",1) for kv in m[8].split() if "=" in kv)
            key=m[2] if m[4] in (None,"-") else f"{m[2]}/{m[4]}"
            latest[key]={"width":int(m[5]),"height":int(m[6]),"fps":float(m[7]),**extra}
    return latest

def process_cpu(pids,seconds=8):
    """CPU % (100 = one core) per process and per thread name over one window."""
    tick=os.sysconf("SC_CLK_TCK")
    def threads(pid):
        out={}
        for task in Path(f"/proc/{pid}/task").glob("*"):
            try:raw=(task/"stat").read_text()
            except OSError:continue
            f=raw[raw.rindex(")")+2:].split()
            out[task.name]=(raw[raw.index("(")+1:raw.rindex(")")],int(f[11])+int(f[12]))
        return out
    before={p:threads(p) for p in pids};start=time.monotonic()
    time.sleep(seconds)
    after={p:threads(p) for p in pids};span=time.monotonic()-start
    result={}
    for p in pids:
        names={}
        for tid,(name,used) in after[p].items():
            name=re.sub(r"[-_ ]?\d+$","",name)
            names[name]=names.get(name,0)+(used-before[p].get(tid,(name,0))[1])/tick/span*100
        result[p]=(sum(names.values()),sorted(names.items(),key=lambda kv:-kv[1]))
    return result

def children(pid):
    found=[]
    for stat in Path("/proc").glob("[0-9]*/stat"):
        try:raw=stat.read_text()
        except OSError:continue
        if raw[raw.rindex(")")+2:].split()[1]==str(pid):found.append(int(stat.parent.name))
    return found

def comm(pid):
    try:return Path(f"/proc/{pid}/comm").read_text().strip()
    except OSError:return str(pid)

def cpu_line(label,usage):
    total,names=usage
    top=", ".join(f"{n} {v:.0f}%" for n,v in names[:4] if v>=1)
    return f"{label} {total:.0f}% ({top})"

def debug_stats(desk):
    """The client prints UNTETHERED_QA_VIDEO_STATS lines: a debug build.

    Release builds (UNTETHERED_QA_UI_CLIENT) print none; skip the rate checks."""
    if not desk.stats:return False
    try:return bool(wait_for("video stats in the client log",lambda:STAT.search(desk.stats.read_text(errors="replace")),10))
    except RuntimeError:
        print("No video stats in the client log (release build): rate checks skipped.",flush=True)
        desk.stats=None
        return False

def share_res():
    """Go Live's resolution for the fixture's first share."""
    return os.getenv("RTC_QA_SHARE_RES","1080p").lower()

def share_fps():
    fps=int(os.getenv("RTC_QA_SHARE_FPS","30"))
    assert fps in (30,60),"RTC_QA_SHARE_FPS must be 30 or 60"
    return fps

def min_width():
    """The narrowest the 1598-px Prism goes out at with share_res()."""
    return 1200 if share_res()=="720p" else 1280

def share_codec():
    """Go Live's codec for the fixtures' shares (calls plan C1):
    RTC_QA_SHARE_CODEC=auto (the default), h264, vp9 or vp8."""
    return os.getenv("RTC_QA_SHARE_CODEC","auto").lower()

def check_encoder(sender,out):
    """The share's encoder follows calls plan C1: on Auto, H.264 on a
    hardware encoder that takes the share and VP8 in software otherwise
    (UNTETHERED_VIDEO_ENCODER=software turns hardware off). VP8 and VP9
    always run in software. RTC_QA_EXPECT_ENCODER=NVIDIA requires NVENC
    rather than accepting libwebrtc's OpenH264 fallback. The stats, QA
    event log and connection popover agree."""
    codec,enc=out.get("codec","-"),out.get("encoder","-").replace("_"," ")
    hardware=out.get("hw")=="1" or any(n in enc for n in ("NVIDIA","VAAPI"))
    want=share_codec();forced=os.getenv("UNTETHERED_VIDEO_ENCODER","").lower()
    print(f"Share encoder: {codec} on {enc} ({'hardware' if hardware else 'software'}); Go Live codec {want}"
          +(f", UNTETHERED_VIDEO_ENCODER={forced}" if forced else "")+".",flush=True)
    assert enc!="-",out
    if forced in ("software","off","0"):
        assert not hardware,("hardware encoding was turned off",out)
        if want=="auto":assert codec=="VP8",("Auto without hardware: VP8",out)
    if expected:=os.getenv("RTC_QA_EXPECT_ENCODER"):
        assert hardware and expected.lower() in enc.lower(),("expected hardware encoder "+expected,out)
    if forced=="nvenc" and want in ("auto","h264"):assert codec=="H264",("NVENC named: H.264",out)
    if want=="auto":
        assert (codec,hardware) in (("H264",True),("VP8",False),("H264",False)),("Auto: H.264 on hardware, else VP8",out)
        if codec=="H264" and not hardware:
            assert "OpenH264" in enc,out
            print("Note: a hardware encoder was found but didn't start; libwebrtc fell back to OpenH264.",flush=True)
    else:assert codec.lower()==want,(want,out)
    if want in ("vp8","vp9"):assert not hardware,out
    from qa_events import entries
    from pathlib import Path
    def logged():
        found=[e for e in entries(Path(sender.env["UNTETHERED_QA_EVENTS"]).parent,"video_encoder") if e["source"]=="screen"]
        return found and found[-1]
    event=wait_for("the share's encoder in the QA event log",logged,10)
    assert event["implementation"] in enc and event["hardware"]==hardware,(event,out)
    layout=sender.layout
    sender.close_popups("connection")
    sender.press(*layout.wait("connection"))
    tip=f"{event['codec']}: {event['implementation']}"
    wait_for("the connection popover shows the share's encoder",lambda:(c:=layout.get("connection-screen-encoder"))
             and c["tip"]==tip and c["state"]==("hardware" if hardware else "software"),8)
    shown=layout.get("connection-screen-encoder")
    print(f"Connection popover: {shown['text']!r} (state {shown['state']}).",flush=True)
    sender.press(*layout.wait("connection"))
    wait_for("connection info closed",lambda:not layout.get("connection-info"),8)

def check_video_rate(sender,peers,others=()):
    """Sender and receivers sustain at least 80% of the selected capture rate.

    CPU is sampled first so a slow run still reports where the time went.
    `others` adds (label, pid) pairs such as the compositor and source window."""
    def sample():
        out=list(video_stats(sender,"outbound","screenshare").values())
        got=[list(video_stats(p,"inbound","screenshare").values()) for p in peers]
        return (out[0],[g[0] for g in got]) if len(out)==1 and all(len(g)==1 for g in got) else None
    wait_for("video stats from the sender and both receivers",sample,30)
    pids=[sender.client.pid,*children(sender.client.pid),*(p.client.pid for p in peers),*(pid for _,pid in others)]
    # RTC_QA_CPU_SECONDS lengthens the window, for calls plan C1's 60 s figures.
    seconds=int(os.getenv("RTC_QA_CPU_SECONDS","8"))
    usage=process_cpu(pids,seconds)
    out,inbound=sample()
    check_encoder(sender,out)
    capture=re.findall(r"^RTC video capture .* fps=([\d.]+)$",sender.stats.read_text(errors="replace"),re.M)
    rendered=[list(video_stats(p,"render").values()) for p in peers]
    print(f"Video: sender captures {capture[-1] if capture else '?'} fps and encodes {out['width']}x{out['height']} "
          f"at {out['fps']:.1f} fps ({out.get('encoder','?')}, limit={out.get('limit','?')}); receivers decode "
          +" / ".join(f"{i['width']}x{i['height']} at {i['fps']:.1f} fps" for i in inbound)
          +"; converted for display at "
          +" / ".join(f"{r[0]['fps']:.1f} fps, {r[0]['convert_ms']} ms per frame" if r else "n/a" for r in rendered),flush=True)
    n=len(peers)
    children_of=pids[1:len(pids)-n-len(others)]
    print(f"CPU over {seconds} s (100% = one core): "+"; ".join([cpu_line("sender client",usage[pids[0]]),
          *(cpu_line("sender child "+comm(c),usage[c]) for c in children_of if usage[c][0]>=1),
          *(cpu_line(f"receiver {i+1}",usage[p.client.pid]) for i,p in enumerate(peers)),
          *(cpu_line(label,usage[pid]) for label,pid in others)]),flush=True)
    min_fps=share_fps()*0.8
    def sent():
        out=list(video_stats(sender,"outbound","screenshare").values())
        return out[0] if len(out)==1 and out[0]["width"]>=min_width() and out[0]["fps"]>=min_fps else None
    def received():
        got=[list(video_stats(p,"inbound","screenshare").values()) for p in peers]
        return [g[0] for g in got] if all(len(g)==1 and g[0]["fps"]>=min_fps for g in got) else None
    try:
        out=wait_for(f"sender outbound screen share >={min_width()} px wide at >={min_fps:g} fps",sent,30)
        inbound=wait_for(f"receivers decode the share at >={min_fps:g} fps",received,30)
    except RuntimeError:
        print("Sender outbound:",video_stats(sender,"outbound"),
              "Receivers inbound:",[video_stats(p,"inbound") for p in peers],flush=True)
        raise
    print(f"Video rate: sender outbound {out['width']}x{out['height']} at {out['fps']:.1f} fps; receivers inbound "
          +" / ".join(f"{i['fps']:.1f} fps" for i in inbound)+".",flush=True)

def evidence(desks,name):
    """Save each client's screen as <name>-<n>.png under RTC_QA_SCREENSHOTS, if set."""
    if not (dest:=os.getenv("RTC_QA_SCREENSHOTS")):return
    path=Path(dest);path.mkdir(parents=True,exist_ok=True)
    for i,d in enumerate(desks):
        try:d.shot().save(path/f"{name}-{i+1}.png")
        except Exception as e:print(f"Screenshot {name}-{i+1} failed: {e!r}",flush=True)

def own_share(desks,sender):
    """The sharer's own stage shows clean, upright fields at the capture rate.

    Prism's width isn't a multiple of 8, so GStreamer pads its I420 rows; a
    reader that assumes packed rows shears the picture and drifts through the
    planes (colour errors and tearing) on the stage and at every receiver."""
    from qa_room_layout import pattern_box
    kde=sender.kde
    sender.open_stage()
    def stage():
        box=pattern_box(kde.capture().crop((282,60,1180,700)),FIRST)
        return box if box and box[2]-box[0]>700 else None
    try:own=wait_for("sharer sees their own window upright on stage",stage,20)
    except RuntimeError:
        evidence(desks,"own-stage-failed");raise
    evidence(desks,"own-stage")
    if not debug_stats(sender):
        print(f"Sharer's own stage shows Prism {own[2]-own[0]} px wide.",flush=True);return
    def smooth():
        got=video_stats(sender,"render").get("local-window")
        return got if got and got["fps"]>=24 else None
    try:rate=wait_for("sharer's own preview redrawn at >=24 fps",smooth,20)
    except RuntimeError:
        print("Sharer's own preview:",video_stats(sender,"render"),flush=True);raise
    print(f"Sharer's own stage shows Prism {own[2]-own[0]} px wide; its preview is converted at "
          f"{rate['fps']:.1f} fps from {rate['width']}x{rate['height']}, {rate['convert_ms']} ms per frame.",flush=True)

def steady(desks,n=10):
    """Every capture of the sharer's stage and both receivers' tiles shows the share.

    iced 0.14 uploads images of 2 MiB or more on a worker thread and draws
    nothing until the upload is done. A tile handed a new frame that way is
    presented empty once per video frame: it flickers."""
    from qa_room_layout import pattern_box
    sender,*peers=desks
    def own():
        box=pattern_box(sender.kde.capture().crop((282,60,1180,700)),FIRST)
        return bool(box and box[2]-box[0]>700)
    seen={}
    for i,(label,check) in enumerate([("sender's own stage",own),*((f"receiver {j+1}",lambda p=p:area(p,FIRST)) for j,p in enumerate(peers))]):
        hits=0
        for k in range(n):
            if check():hits+=1
            elif k==0 or hits==k:evidence([desks[i]],f"blank-{label.split()[0]}{i+1}-{k}")
        seen[label]=hits
    print("Steady video: "+", ".join(f"{label} {hits}/{n}" for label,hits in seen.items())+" captures showed Prism.",flush=True)
    assert all(hits==n for hits in seen.values()),seen

def pattern_window(stack,sender):
    kde=sender.kde
    source=sp.Popen(["/usr/bin/python",str(Path(__file__).with_name("qa_window_pattern.py"))],env=kde.env,stdin=sp.PIPE,stdout=sp.DEVNULL)
    def stop():source.terminate();source.wait(timeout=5)
    stack.callback(stop)
    for title,x in [("Prism",1190),("Decoy",2800)]:
        wid=wait_for(title,lambda:kde.window("^"+title+"$"))
        kde.command("kdotool","windowmove",wid,str(x),"0")
    kde.command("kdotool","windowactivate",sender.win)
    return source

def pw_nodes(kde,classes=False):
    """The video nodes in the private PipeWire graph: id → name, or id →
    (name, media class) with `classes`."""
    graph=json.loads(kde.command("pw-dump").stdout)
    props=lambda x:x["info"]["props"]
    return {x["id"]:(props(x).get("node.name",""),props(x).get("media.class","")) if classes else props(x).get("node.name","")
            for x in graph if x.get("type")=="PipeWire:Interface:Node" and "Video" in props(x).get("media.class","")}
def sessions(kde):
    tree=kde.command("busctl","--address="+kde.env["DBUS_SESSION_BUS_ADDRESS"],"--list",
                     "tree","org.freedesktop.portal.Desktop").stdout
    return {p.strip() for p in tree.splitlines() if re.fullmatch(r"/org/freedesktop/portal/desktop/session/[^/]+/[^/]+",p.strip())}
FIRST=[(235,36,119),(14,204,153)]
SECOND=[(24,79,234),(245,132,33)]

def open_sheet(desk):
    """Open the Go Live sheet from the Voice Connected panel's Screen button,
    or Stream settings from the panel's link while sharing (calls plan U4)."""
    layout=desk.layout
    if layout.get("go-live"):return
    if layout.state("screen")=="off":desk.click("share")
    else:
        desk.close_popups("stream-settings-panel")
        desk.press(*layout.wait("stream-settings-panel"))
    wait_for("Go Live sheet",lambda:layout.get("go-live"),8)

def sheet_choose(desk,*names):
    """Choose `go-live-…` options in the open sheet (each a control name)."""
    layout=desk.layout
    for name in names:
        if layout.state(name)=="selected":continue
        desk.press(*layout.wait(name))
        wait_for(name+" chosen",lambda:layout.state(name)=="selected",6)

def confirm_sheet(desk):
    """Press Go Live (Apply in Stream settings); the sheet closes."""
    layout=desk.layout
    desk.press(*layout.wait("go-live-confirm"))
    wait_for("Go Live sheet closed",lambda:not layout.get("go-live"),6)

def go_live(desk,res=None,fps=None,pick="picker"):
    """Go Live with these settings, from the desktop's picker or the last
    selection. Nothing to do while a share is starting or live already."""
    if desk.layout.state("screen") not in (None,"off"):return
    open_sheet(desk)
    res=res or share_res()
    fps=fps or share_fps()
    sheet_choose(desk,f"go-live-pick-{pick}",f"go-live-res-{res}",f"go-live-fps-{fps}",f"go-live-codec-{share_codec()}")
    evidence([desk],f"go-live-{pick}")
    confirm_sheet(desk)

def picker_window(kde):
    return kde.window("^Screen Sharing Requested")

def choose_window(sender,*,cancel=False,title="Prism"):
    kde=sender.kde
    def picker():return picker_window(kde)
    def request():
        if wid:=picker():return wid
        # The Screen button opens Go Live; Go Live hands off to the picker.
        go_live(sender)
        try:return wait_for("portal opening",picker,4)
        except RuntimeError:return None
    wid=wait_for("KDE window picker",request,24)
    kde.command("kdotool","windowactivate",wid)
    if not cancel:
        # The picker lists screens ("Share “Virtual-0”") above the windows, and
        # thumbnails load after it opens. Click the Prism card until the dialog
        # closes. Older pickers select first and need the bottom Share button;
        # never click a screen card's "Share" title.
        def chosen():
            if picker()!=wid:return True
            geom=kde.command("kdotool","getwindowgeometry",wid).stdout
            x,y=map(int,re.search(r"Position: (-?\d+),(-?\d+)",geom).groups())
            w,h=map(int,re.search(r"Geometry: (\d+)x(\d+)",geom).groups())
            words=kde.words((x,y+24,x+w,y+h))
            if hit:=next(((a,b) for t,a,b in words if t.strip("|:").lower()==title.lower()),None):
                kde.actions("pointer",[{"type":"pointerMove","x":hit[0],"y":hit[1]},{"type":"pause","duration":300},
                    {"type":"pointerDown","button":0},{"type":"pause","duration":120},{"type":"pointerUp","button":0}])
                time.sleep(1.5)
            if picker()==wid and (button:=next(((a,b) for t,a,b in kde.words((x,y+h-70,x+w,y+h))
                                                if t.strip("|:").lower()=="share"),None)):
                kde.click(*button);time.sleep(1)
            return picker()!=wid
        wait_for(title+" chosen in the KDE picker",chosen,30)
        return
    kde.keys(("Down","\ue00c"),("Up","\ue00c"))  # Escape in the private chooser.
    wait_for("cancelled picker closed",lambda:not picker())
    wait_for("desktop acknowledged cancellation",lambda:any(w in ("cancelled","denied") for w,_,_ in sender.words()))

def inbound_screen(desk,sid=None):
    """The newest inbound screen-share sample in a debug client's log (of
    track `sid`, if given), or None. Release clients log none."""
    if not desk.stats:return None
    found=None
    for m in STAT.finditer(desk.stats.read_text(errors="replace")):
        if m[1]=="inbound" and m[3]=="screenshare" and (sid is None or m[2]==sid):
            found={"sid":m[2],"width":int(m[5]),"height":int(m[6]),"fps":float(m[7])}
    return found

def unwatched(peers,palette,seconds=4,since=None):
    """For `seconds`, none of `peers` shows the pattern or (debug clients)
    logs an inbound screen-share sample after `since` (a log offset)."""
    since=since or {}
    end=time.monotonic()+seconds
    while time.monotonic()<end:
        for p in peers:
            assert not area(p,palette),f"desktop {p.i+1} shows the share before watching it"
            if p.stats:
                log=p.stats.read_text(errors="replace")[since.get(p.i,0):]
                assert not any(m[1]=="inbound" and m[3]=="screenshare" for m in STAT.finditer(log)),\
                    f"desktop {p.i+1} receives the screen share before watching it"
        time.sleep(.5)

def log_offsets(desks):
    return {d.i:len(d.stats.read_text(errors="replace")) for d in desks if d.stats}

def stream_settings(sender,res,fps):
    """Change the live share's settings from Stream settings on the
    sharer's own tile; the desktop's picker must not open."""
    kde=sender.kde;layout=sender.layout
    if not layout.get("go-live"):
        sender.close_popups("stream-settings")
        sender.press(*layout.wait("stream-settings"))
        wait_for("Stream settings",lambda:layout.state("go-live")=="live",8)
    sheet_choose(sender,f"go-live-res-{res}",f"go-live-fps-{fps}")
    evidence([sender],"stream-settings")
    confirm_sheet(sender)
    assert not picker_window(kde),"Stream settings opened the desktop's picker"

# The popped-out share's window (calls plan C5): a KWin frame beside Decoy,
# clear of Prism and the main window; its content starts below the 28 px
# title bar.
POP=(2810,290,480,300)
POP_CONTENT=(POP[0],POP[1]+28,POP[2],POP[3]-28)

def popout_window(kde):
    return kde.window("^Your screen")

def geometry(kde,wid):
    """KWin's (x, y, width, height) for a window's frame."""
    info=kde.command("kdotool","getwindowgeometry",wid).stdout
    pos=re.search(r"Position: (-?\d+),(-?\d+)",info);size=re.search(r"Geometry: (\d+)x(\d+)",info)
    return (*map(int,pos.groups()),*map(int,size.groups())) if pos and size else None

def in_box(kde,pair,box):
    """Where `pair`'s fields show inside `box` (x, y, w, h), scaled to fill
    most of its width or height, as (left, top, right, bottom) in it."""
    from qa_room_layout import pattern_box
    x,y,w,h=box
    hit=pattern_box(kde.capture().crop((x,y,x+w,y+h)),pair)
    return hit if hit and (hit[2]-hit[0]>0.6*w or hit[3]-hit[1]>0.6*h) else None

def still_moving(kde,pair,box):
    """Prism's sweeping bar, under its fields, moves between two captures
    of `box`: new frames keep arriving."""
    from PIL import ImageChops
    hit=in_box(kde,pair,box)
    if not hit:return False
    x,y,w,h=box
    band=(x+hit[0],y+hit[3]+2,x+hit[2],min(y+h,y+hit[3]+max(6,(hit[3]-hit[1])*120//780)))
    a=kde.capture().crop(band);time.sleep(.3);b=kde.capture().crop(band)
    return ImageChops.difference(a,b).getbbox() is not None

POPOUT=re.compile(r"^RTC video popout redraws=([\d.]+) asked=([\d.]+) fps=([\d.]+)$",re.M)
def popout_rate(desk,since=0):
    """A debug client's newest popout sample after log offset `since`:
    redraws, uploads asked and new frames shown per second; None in a
    release build or before one."""
    if not desk.stats:return None
    found=POPOUT.findall(desk.stats.read_text(errors="replace")[since:])
    return tuple(map(float,found[-1])) if found else None

def pop_out(sender,user):
    """Pop the sharer's own share out from its tile's hover toolbar (calls
    plan C5): a second KWin window, titled for it, shows the share while the
    stage shows its placeholder."""
    kde,layout=sender.kde,sender.layout
    button=f"popout-screen:{user}"
    sender.close_popups(button)
    # inputsynth sometimes drops a click: press again until the window opens.
    def opened():
        if wid:=popout_window(kde):return wid
        sender.press(*layout.wait(button))
        try:return wait_for("the popout window",lambda:popout_window(kde),4)
        except RuntimeError:return None
    wid=wait_for("Pop Out opening a window",opened,20)
    assert wid!=sender.win
    kde.position(wid,*POP)
    layout.wait(f"popped-screen:{user}")
    layout.wait(f"popped-return-screen:{user}")
    return wid

def popout_fullscreen(sender,wid,user,pair):
    """Full Screen from the popout's own hover controls covers the output
    with the share; Escape in it gives the window its size back."""
    from qa_layout import Layout
    kde=sender.kde
    screen=kde.capture().size
    windowed=Layout(sender.layout.path,POP_CONTENT[:2])
    button=f"popout-fullscreen-screen:{user}"
    sender.press(*windowed.wait(button))
    try:wait_for("popout covers the output",lambda:geometry(kde,wid)==(0,0,*screen),10)
    except RuntimeError:
        print("Popout geometry:",geometry(kde,wid),"output:",screen,flush=True);raise
    full=Layout(sender.layout.path)
    full.wait(button,"on",8)
    assert full.state(f"popout-view-screen:{user}")=="fullscreen"
    big=wait_for("full-screen popout shows the share",lambda:in_box(kde,pair,(0,0,*screen)),12)
    wait_for("full-screen popout keeps playing",lambda:still_moving(kde,pair,(0,0,*screen)),12)
    if dest:=os.getenv("RTC_QA_SCREENSHOTS"):
        Path(dest).mkdir(parents=True,exist_ok=True);kde.capture().save(Path(dest)/"c5-popout-fullscreen.png")
    kde.command("kdotool","windowactivate",wid)
    kde.keys(("Down","\ue00c"),("Up","\ue00c"))  # Escape
    try:wait_for("Escape gave the popout its size back",lambda:(g:=geometry(kde,wid)) and g[2:]==POP[2:],10)
    except RuntimeError:
        print("Popout geometry:",geometry(kde,wid),flush=True);raise
    windowed.wait(button,"off",8)
    return f"{big[3]-big[1]} px tall on the {screen[0]}x{screen[1]} output"

def popout_share(sender,user,pair):
    """Calls plan C5, with the sharer on the stage: pop the own share out
    into a window of its own, which plays it."""
    kde=sender.kde
    from qa_room_layout import pattern_box
    wait_for("sharer's own share on stage",lambda:(b:=pattern_box(kde.capture().crop((282,60,1180,700)),pair)) and b[2]-b[0]>500,20)
    wid=pop_out(sender,user)
    since=log_offsets([sender]).get(sender.i,0)
    shown=wait_for("the popout shows the share",lambda:in_box(kde,pair,POP_CONTENT),15)
    wait_for("the popout's frames keep changing",lambda:still_moving(kde,pair,POP_CONTENT),12)
    if sender.stats:
        # Stream settings left the share at 15 fps.
        rate=wait_for("the popout's frame rate in the client log",lambda:(r:=popout_rate(sender,since)) and r[2]>=10 and r,15)
        print(f"Popout window: {rate[2]:.1f} new frames/s shown, {rate[0]:.0f} redraws/s, read from the call's own decoded frames.",flush=True)
    if dest:=os.getenv("RTC_QA_SCREENSHOTS"):
        Path(dest).mkdir(parents=True,exist_ok=True);kde.capture().save(Path(dest)/"c5-popout.png")
    print(f"Pop Out: a second window '{kde.command('kdotool','getwindowname',wid).stdout.strip()}' showed the share "
          f"{shown[2]-shown[0]}x{shown[3]-shown[1]} px with new frames; the stage showed Popped out with Bring back.",flush=True)
    return wid

def popout_closes(sender,wid,user):
    """The popout's close button returns the tile to the stage."""
    kde,layout=sender.kde,sender.layout
    kde.command("kdotool","windowclose",wid)
    wait_for("the popout window closed",lambda:not popout_window(kde),10)
    sender.open_stage()
    wait_for("the tile back on stage",lambda:layout.get(f"stage-screen:{user}") and not layout.get(f"popped-screen:{user}"),10)
    from qa_room_layout import pattern_box
    wait_for("the stage plays the share again",lambda:(b:=pattern_box(kde.capture().crop((282,60,1180,700)),SECOND)) and b[2]-b[0]>500,20)

def popout_tray(sender,popout,user):
    """The tray (N6) with a popout playing. A click on the icon in Plasma's
    panel while the popout has the focus raises the main window where it is
    (Plasma's xdg-activation token); the popout plays on while the main
    window is closed to the tray and opened again, and the reopened window
    still shows the tile as popped out."""
    from qa_tray import click_icon
    kde=sender.kde
    def active():return kde.command("kdotool","getactivewindow",check=False).stdout.strip()
    place=geometry(kde,sender.win)
    kde.command("kdotool","windowactivate",popout)
    wait_for("the popout focused",lambda:active()==popout,10)
    click_icon(kde,lambda:active()==sender.win,"the tray icon raising the main window")
    assert kde.window("^Untethered")==sender.win and geometry(kde,sender.win)==place,(sender.win,kde.window("^Untethered"),geometry(kde,sender.win),place)
    assert popout_window(kde)==popout
    wait_for("the popout keeps playing",lambda:still_moving(kde,SECOND,POP_CONTENT),12)
    kde.command("kdotool","windowclose",sender.win)
    wait_for("the main window closed to the tray",lambda:not kde.window("^Untethered"),10)
    assert sender.kde.native.poll() is None and popout_window(kde)==popout
    wait_for("the popout plays with the main window in the tray",lambda:still_moving(kde,SECOND,POP_CONTENT),12)
    win=click_icon(kde,lambda:active() if active()==kde.window("^Untethered") else None,
                   "the tray icon opening the main window again")
    reopened=geometry(kde,win)
    assert reopened[2:]==place[2:],(reopened,place)
    # Wayland left its place to KWin: put it back for the steps after this.
    sender.win=win
    kde.position(win,*place)
    sender.layout.wait(f"popped-screen:{user}")
    assert popout_window(kde)==popout
    wait_for("the popout still playing",lambda:still_moving(kde,SECOND,POP_CONTENT),12)
    print("Tray with a popout playing: the icon raised the main window in place from behind the focused popout; "
          f"closed to the tray, the popout played on; the icon opened it again at its size {place[2]}x{place[3]}, "
          "the tile still popped out and playing.",flush=True)

def watch(desk,user,name="watch-stream"):
    desk.close_popups(f"{name}:{user}")
    desk.press(*desk.layout.wait(f"{name}:{user}",timeout=15))

def annotations(desks, alice):
    """RTC_QA_ANNOTATIONS=1 --window-share: two viewers mark a third client's
    real share. Check pixels over the solid left field, at corresponding
    positions on differently sized stages, without relying on packet logs."""
    from qa_room_layout import pattern_box
    sender, bruno, clara = desks
    for peer in (bruno, clara):
        watch(peer, alice)
    sender.open_stage()
    control = f"annotations:{alice}"
    def open_panel(desk):
        if not desk.layout.get("annotation-panel"):
            desk.press(*desk.layout.wait(control))
            desk.layout.wait("annotation-panel")
    def action(desk, name):
        open_panel(desk)
        desk.press(*desk.layout.wait("annotation-"+name))
    def close_panel(desk):
        desk.press(*desk.layout.wait("annotation-close"))
        wait_for("annotation panel closed", lambda: not desk.layout.get("annotation-panel"))
    def choose(desk, name):
        action(desk, name)
        wait_for("tool selected and ready to draw", lambda: not desk.layout.get("annotation-panel"))

    geometry = {}
    for desk in desks:
        desk.layout.wait(control, timeout=20)
        cx, cy = desk.layout.wait(f"stage-screen:{alice}")
        box = wait_for("pattern on stage", lambda: pattern_box(desk.shot(), FIRST), 15)
        geometry[desk] = (cx, cy, box[2]-box[0])

    def point(desk, x, y):
        cx, cy, width = geometry[desk]
        return int(cx + x*width), int(cy + y*width)
    def marked(desk, pos, radius=18):
        x, y = point(desk, *pos)
        crop = desk.shot().crop((x-radius, y-radius, x+radius, y+radius))
        return sum(max(abs(v-b) for v,b in zip(pixel, FIRST[0])) > 42
                   for pixel in crop.convert("RGB").getdata()) >= 12

    left, right = (-0.28, 0), (-0.24, 0)
    action(sender, "heat")
    action(sender, "10s")
    action(sender, "motion")
    sender.layout.wait("annotation-motion","on")
    action(sender, "rings")
    sender.layout.wait("annotation-rings","off")
    evidence([sender], "annotations-palette")
    close_panel(sender)
    for desk, pos in [(bruno, left), (clara, right)]:
        choose(desk, "ping")
        for _ in range(3):
            desk.press(*point(desk, *pos))
    time.sleep(2)  # Only the heatmap remains, not the original click pings.
    assert all(marked(sender, p) for p in (left, right)), "heatmap missing a viewer's click"
    assert marked(sender, (-0.26, 0), radius=3), "nearby clicks didn't blend"
    evidence(desks, "annotations-heatmap")
    wait_for("old clicks leave the ten-second window", lambda: not marked(sender, (-0.26,0)), 12)
    action(sender, "60s")
    close_panel(sender)
    assert marked(sender, (-0.26, 0)), "longer history didn't recover recent clicks"
    action(clara, "enabled")
    close_panel(clara)
    choose(bruno, "draw")
    def stroke(y):
        a = point(bruno, -0.36, y)
        b = point(bruno, -0.16, y)
        bruno.cmd("xdotool", "mousemove", *map(str,a), "mousedown", "1",
                  "sleep", "0.12", "mousemove", *map(str,b), "sleep", "0.12", "mouseup", "1")
    stroke(-0.09)
    midway = (-0.26, -0.09)
    wait_for("sharer sees viewer's drawing", lambda: marked(sender, midway), 8)
    assert not marked(clara, midway), "opted-out viewer sees a drawing"
    stroke(-0.15)
    second = (-0.26, -0.15)
    wait_for("second drawing is visible", lambda: marked(sender, second), 5)
    action(bruno, "undo")
    close_panel(bruno)
    wait_for("undo removed just the latest stroke", lambda: not marked(sender, second), 5)
    assert marked(sender, midway), "undo also erased the previous stroke"
    action(clara, "enabled")
    close_panel(clara)
    choose(bruno, "laser")
    stroke(0.08)
    laser = (-0.26, 0.08)
    wait_for("other viewer sees laser line", lambda: marked(clara, laser), 1.6)
    wait_for("laser fades from the same pixels", lambda: not marked(clara, laser), 4)
    assert not marked(clara, midway), "drawing received while off reappeared"
    action(bruno, "clear-mine")
    close_panel(bruno)
    wait_for("viewer cleaned their drawing on the sharer's screen", lambda: not marked(sender, midway), 4)
    action(clara, "heat")
    close_panel(clara)
    choose(sender, "ping")
    wid = pop_out(sender, alice)
    box = wait_for("video in the pop-out", lambda: in_box(sender.kde, FIRST, POP_CONTENT), 10)
    x, y, w, h = POP_CONTENT
    width = box[2]-box[0]
    target = (-0.24, 0.13)
    sender.press(int(x+w/2 + target[0]*width), int(y+h/2 + target[1]*width))
    wait_for("click from the pop-out on viewer's heatmap", lambda: marked(clara, target), 5)
    sender.kde.command("kdotool", "windowclose", wid)
    wait_for("share returned to stage", lambda: not popout_window(sender.kde)
             and not sender.layout.get(f"popped-screen:{alice}") and not sender.layout.get(f"popout-view-screen:{alice}"))
    sender.kde.command("kdotool", "windowactivate", sender.win)
    assert marked(sender, target), "pop-out click missing from sharer's stage"
    action(sender, "clear-view")
    close_panel(sender)
    assert not marked(sender, target) and marked(clara, target), "local clear affected another participant"
    action(sender, "clear-all")
    close_panel(sender)
    wait_for("sharer cleared viewer's heat", lambda: not marked(clara, target), 5)
    print("Both viewers' clicks on sharer's heatmap; remote drawing visible to the sharer "
          "and hidden for the opted-out viewer; laser visible after opting back in, then faded; "
          "click from the sharer's pop-out arrived on the viewer's heatmap. Rolling heat expired; "
          "local, author and sharer cleanup had their intended scopes.", flush=True)

def window_share(stack,desks,secret,original,publications,users):
    sender,*peers=desks
    bruno,clara=peers
    alice=users[0]
    kde=sender.kde
    def video():
        return [(p["identity"],t) for p in sfu_participants(secret) for t in p.get("tracks",[]) if t.get("type")=="VIDEO"]
    for p in peers:p.open_stage()
    if os.getenv("RTC_QA_FIREFOX"):
        from qa_share_transitions import firefox_window
        firefox_window(stack,sender,bruno,alice,video)
        return
    source=pattern_window(stack,sender)
    if sender.stats:
        idle=process_cpu([p.client.pid for p in peers],4)
        print("Receiver CPU on the stage before any video (100% = one core): "
              +"; ".join(cpu_line(f"receiver {i+1}",idle[p.client.pid]) for i,p in enumerate(peers)),flush=True)
    before=pw_nodes(kde);before_sessions=sessions(kde)
    choose_window(sender,cancel=True)
    assert not video()
    wait_for("cancelled capture released",lambda:pw_nodes(kde)==before and sessions(kde)==before_sessions)
    print("Cancelled chooser (opened from the Go Live sheet): no screen publication, portal session or video nodes left.",flush=True)
    marks=log_offsets(peers)
    choose_window(sender)
    share=wait_for("GCM screen publication",video,25)
    assert len(share)==1 and share[0][1]["source"]=="SCREEN_SHARE" and share[0][1]["encryption"]=="GCM",share
    if os.getenv("RTC_QA_ANNOTATIONS"):
        try:
            annotations(desks, alice)
            sender.click("stop")
            wait_for("annotated share unpublished", lambda: not video(), 10)
        except Exception:
            evidence(desks, "annotations-failed")
            raise
        return
    during=pw_nodes(kde,True);capture_nodes=set(during)-set(before)
    assert capture_nodes, "expected a new capture source or PipeWire reader"
    # KWin's screencast stream is an output node; our GStreamer reader an input.
    streams={i for i in capture_nodes if "Output" in during[i][1]}
    active=sessions(kde)-before_sessions
    assert len(active)==1,active
    # (1) Voice rooms don't watch a share until asked (calls plan U4).
    for p in peers:p.layout.wait(f"watch-stream:{alice}",timeout=20)
    evidence(desks,"watch-stream")
    unwatched(peers,FIRST,5,marks)
    print("Before anyone clicked Watch Stream: both peers' tiles offered Watch Stream; for 5 s neither "
          "showed Prism's pixels"+(" nor logged an inbound screen track." if bruno.stats else "."),flush=True)
    # (2) Only the watcher receives the share.
    marks=log_offsets([clara])
    watch(bruno,alice)
    try:wait_for("Bruno renders Prism after Watch Stream",lambda:area(bruno,FIRST),20)
    except RuntimeError:
        if sender.stats:print("Video stats:",[(video_stats(d,"outbound"),video_stats(d,"inbound"),video_stats(d,"render")) for d in desks],flush=True)
        evidence(desks,"watch-failed");raise
    unwatched([clara],FIRST,4,marks)
    evidence(peers,"watching")
    if bruno.stats:
        got=wait_for(f"Bruno's inbound share at {share_res()}{share_fps()}",lambda:(i:=inbound_screen(bruno,share[0][1]["sid"]))
                     and min_width()<=i["width"]<=1920 and i["height"]<=1080 and i["fps"]>=24 and i,30)
        print(f"Bruno watches: inbound {got['width']}x{got['height']} at {got['fps']:.1f} fps; Clara still received nothing.",flush=True)
    else:print("Bruno watches and renders Prism; Clara still shows nothing.",flush=True)
    # Change the picture after each configure: a repeated last frame can
    # keep a publication (and even its fps counter) looking healthy.
    wid=kde.window("^Prism$");place=geometry(kde,wid)
    kde.position(wid,1190,0,982,716)
    source.stdin.write(b"change\n");source.stdin.flush()
    wait_for("new pixels after resizing the shared window",lambda:area(bruno,SECOND),5)
    kde.position(wid,*place)
    source.stdin.write(b"first\n");source.stdin.flush()
    wait_for("new pixels after growing the shared window",lambda:area(bruno,FIRST),5)
    kde.command("kdotool","windowactivate",wid)
    source.stdin.write(b"menu\n");source.stdin.flush()
    def popup_visible():return green_marker(bruno.image().crop((290,90,1175,630)))
    wait_for("KWin includes the shared window's attached popup",popup_visible,8)
    source.stdin.write(b"dismiss\n");source.stdin.flush()
    wait_for("attached popup gone from the share",lambda:not popup_visible() and area(bruno,FIRST),8)
    assert sessions(kde)-before_sessions==active and video()[0][1]["sid"]==share[0][1]["sid"]
    kde.command("kdotool","windowactivate",sender.win)
    print("Window shrank and grew; attached popup appeared and disappeared on the same share.",flush=True)
    own_share(desks,sender)
    steady([sender,bruno])
    if sender.stats:check_video_rate(sender,[bruno],[("KWin",kde.kw.pid),("pattern window",source.pid)])
    # (3) Stream settings: 1080p30 to 720p15 on the same portal session.
    marks=log_offsets([bruno])
    stream_settings(sender,"720p",15)
    def republished():
        now=video()
        return now if len(now)==1 and now[0][1]["sid"]!=share[0][1]["sid"] else None
    end=time.monotonic()+20
    resized=None
    while time.monotonic()<end and not resized:
        assert not picker_window(kde),"Stream settings opened the desktop's picker"
        resized=republished();time.sleep(.3)
    assert resized,("no new screen track after Stream settings",video())
    assert resized[0][1]["encryption"]=="GCM"
    after=pw_nodes(kde,True)
    assert sessions(kde)-before_sessions==active,("a new portal session",sessions(kde)-before_sessions,active)
    assert streams<=set(after),("KWin's screencast node went away",streams,after)
    readers_now={i for i in set(after)-set(before) if "Input" in after[i][1]}
    wait_for("Bruno renders Prism at the new settings",lambda:area(bruno,FIRST),20)
    if bruno.stats:
        def small():
            i=inbound_screen(bruno,resized[0][1]["sid"])
            return i if i and i["width"]<=1280 and i["height"]<=720 and 10<=i["fps"]<=18 else None
        try:got=wait_for("Bruno's inbound share at 720p15",small,30)
        except RuntimeError:
            print("Bruno inbound:",inbound_screen(bruno),"sender outbound:",video_stats(sender,"outbound","screenshare"),flush=True);raise
        print(f"Stream settings {share_res()}{share_fps()} → 720p15: same portal session and KWin node {sorted(streams)}, "
              f"reader node(s) now {sorted(readers_now)}; Bruno's inbound {got['width']}x{got['height']} at {got['fps']:.1f} fps "
              "on the new track; no picker.",flush=True)
    else:print(f"Stream settings 720p15: same portal session and KWin node {sorted(streams)}; new GCM track; no picker.",flush=True)
    share=resized
    # (3b) Pop the own share out into its own window (calls plan C5).
    popout=popout_share(sender,alice,FIRST)
    # (4) Clara watches from her LIVE pill; the sharer browses another room.
    sender.click("media-proof")
    wait_for("sharer is browsing another room",lambda:kde.window("Untethered.*media-proof"))
    desks[0].tone=3;desks[1].tone=4
    fresh=[{830,1030},{530,1030},{530,830}]
    source.stdin.write(b"change\n");source.stdin.flush()
    wait_for("Bruno renders new Prism pixels after navigation",lambda:area(bruno,SECOND),18)
    wait_for("the popout shows Prism's change while the sharer reads a text channel",lambda:in_box(kde,SECOND,POP_CONTENT),15)
    wait_for("the popout keeps playing",lambda:still_moving(kde,SECOND,POP_CONTENT),12)
    assert not sender.layout.get(f"popped-screen:{alice}") and kde.window("Untethered.*media-proof")
    print("With the sharer in media-proof (a text channel), the popout followed Prism to its blue/orange pattern and kept playing.",flush=True)
    watch(clara,alice,"voice-live")
    wait_for("Clara's LIVE pill watches and shows the share",lambda:area(clara,SECOND),20)
    wait_for("new audio tones while sharing from another channel",lambda:all(d.hears(h) for d,h in zip(desks,fresh)))
    current=video()
    assert publications(3)==original and len(current)==1 and current[0][1]["sid"]==share[0][1]["sid"] and current[0][1]["encryption"]=="GCM"
    print("Sharer browsed media-proof; Bruno rendered Prism's new blue/orange pattern; Clara's LIVE pill started "
          "watching and showed it. Speakers decoded [830,1030], [530,1030], [530,830] Hz on the original audio tracks.",flush=True)
    # Bruno stops watching; Clara keeps it.
    watch(bruno,alice,"stop-watching")
    wait_for("Bruno's tile offers Watch Stream again",lambda:bruno.layout.get(f"watch-stream:{alice}") and not area(bruno,SECOND),12)
    assert area(clara,SECOND)
    print("Bruno's Stop watching cleared his tile back to Watch Stream; Clara kept the share.",flush=True)
    # The popout's Full Screen, and its close button (calls plan C5).
    full=popout_fullscreen(sender,popout,alice,SECOND)
    popout_closes(sender,popout,alice)
    print(f"Popout Full Screen covered the output ({full}); Escape gave back {POP[2]}x{POP[3]}; closing the "
          "window returned the tile to the stage, playing.",flush=True)
    popout=pop_out(sender,alice)
    wait_for("the popout shows the share again",lambda:in_box(kde,SECOND,POP_CONTENT),15)
    popout_tray(sender,popout,alice)
    # (5) Stop streaming; the popout closes with the share.
    sender.click("stop")
    wait_for("screen track unpublished",lambda:not video(),12)
    wait_for("the popout closed with the share",lambda:not popout_window(kde),10)
    wait_for("the stage's placeholder gone",lambda:not sender.layout.get(f"popped-screen:{alice}"),5)
    print("Stop streaming closed the popout window.",flush=True)
    wait_for("private video graph returned to baseline",lambda:pw_nodes(kde)==before,12)
    wait_for("portal session removed",lambda:sessions(kde)==before_sessions,10)
    wait_for("remote tiles cleared",lambda:all(not area(p,SECOND) and not p.layout.get(f"watch-stream:{alice}") and
             not any(w=="shared" for w,_,_ in p.words()) for p in peers),10)
    assert all(d.hears(h) for d,h in zip(desks,fresh)) and publications(3)==original
    print(f"Stop sharing: portal session gone, {len(capture_nodes)} PipeWire video node(s) removed, 0 screen tracks and both remote tiles cleared; original microphones still live.",flush=True)
    # (6) Share last selection: the portal's restore token, no picker.
    go_live(sender,"1080p",30,"last")
    end=time.monotonic()+20
    again=None
    while time.monotonic()<end and not again:
        assert not picker_window(kde),"Share last selection opened the desktop's picker"
        again=video() or None;time.sleep(.3)
    assert again and len(again)==1 and again[0][1]["encryption"]=="GCM",again
    assert len(sessions(kde)-before_sessions)==1
    # Clara's choice went with the share that ended: she asks again.
    watch(clara,alice)
    wait_for("Clara renders the restored share",lambda:area(clara,SECOND),20)
    print("Share last selection: the restore token reshared Prism with no picker; Clara watched it again.",flush=True)
    sender.click("stop")
    wait_for("restored share unpublished",lambda:not video(),12)
    wait_for("restored share's portal session removed",lambda:sessions(kde)==before_sessions,10)
    desks[0].tone=0;desks[1].tone=1

def dm_share(stack,sender,user,tracks,readers,picture,audio,share_sound=None):
    """The two cameras and two microphones are already live in this DM."""
    kde=sender.kde
    source=pattern_window(stack,sender)
    baseline=tracks();key=(user,"SCREEN_SHARE")
    procs=set(readers());nodes=pw_nodes(kde);leases=sessions(kde)
    assert len(procs)==1 and len(baseline)==4
    choose_window(sender,cancel=True)
    wait_for("cancel released screen grant only",lambda:pw_nodes(kde)==nodes and sessions(kde)==leases)
    assert tracks()==baseline and set(readers())==procs
    choose_window(sender)
    wait_for("new screen publication",lambda:key in tracks())
    live=tracks()
    assert len(live)==5 and live[key][1]=="GCM" and all(live[k]==v for k,v in baseline.items())
    assert len(sessions(kde)-leases)==1 and len(set(readers())-procs)==1
    a=wait_for("receiver rendered chosen window",lambda:picture(FIRST),20)
    from qa_room_layout import pattern_box
    def own_stage(pair):
        return pattern_box(kde.capture().crop((288,270,1178,430)),pair)
    first=wait_for("sharer sees their own window on stage",lambda:own_stage(FIRST))
    def thumb(label):
        def target():
            # Filmstrip labels are separate from the stage's title/caption.
            if label=="remote" and share_sound:
                from qa_element_video import BROWSER
                # The filmstrip sits under the stage, down to the window's foot.
                im=kde.capture().crop((282,640,1180,848))
                for pair in BROWSER:
                    if hit:=pattern_box(im,pair):return 282+(hit[0]+hit[2])//2,640+hit[1]+42
            if label=="your":
                im=kde.capture()
                for y in range(570,840,8):
                    for x in range(320,1140,4):
                        if all(max(abs(v-w) for v,w in zip(im.getpixel((x+offset,y)),color))<25
                               for offset,color in [(-24,SECOND[0]),(24,SECOND[1])]):
                            return x,y+20
            return next(((x,y) for w,x,y in kde.words((282,540,1180,848))
                         if w.lower().strip("|:.,")==label or label=="remote" and w.lower().startswith("media")),None)
        x,y=wait_for("filmstrip "+label,target,12)
        kde.actions("pointer",[{"type":"pointerMove","x":x,"y":y-20},{"type":"pause","duration":380},
                    {"type":"pointerDown","button":0},{"type":"pause","duration":160},{"type":"pointerUp","button":0}])
    thumb("remote")
    wait_for("own share demoted to thumbnail",lambda:not own_stage(FIRST))
    source.stdin.write(b"change\n");source.stdin.flush()
    b=wait_for("receiver rendered changed window",lambda:picture(SECOND),18)
    thumb("your");r=wait_for("own share reselected with new frames",lambda:own_stage(SECOND))
    assert first[2]-first[0]>700 and r[2]-r[0]>700
    sender.click("theater")
    def wide():
        big=pattern_box(kde.capture().crop((0,275,1179,435)),SECOND)
        return big and big[2]-big[0]>r[2]-r[0]+40
    wait_for("theater shows larger own share",wide)
    if dest:=os.getenv("RTC_QA_SCREENSHOTS"):
        source.stdin.write(b"board\n");source.stdin.flush()
        wait_for("readable shared board",lambda:any(w.lower()=="playtest" for w,_,_ in kde.words((0,90,1179,570))))
        path=Path(dest);path.mkdir(parents=True,exist_ok=True)
        kde.capture().crop((0,0,1180,850)).save(path/"own-share-theater.png")
    def sidebar_back():
        if kde.capture().getpixel((80,300))==(43,45,49):return True
        sender.click("exit")
        return False
    wait_for("exited theater",sidebar_back)
    if dest:
        kde.capture().crop((0,0,1180,850)).save(path/"own-share-stage.png")
        source.stdin.write(b"change\n");source.stdin.flush()
        wait_for("share still visible",lambda:picture(SECOND))
    full=fullscreen(sender,user,source)
    audio()
    assert tracks()==live
    audio_closed=share_sound(live) if share_sound else None
    sender.click("sharing")
    wait_for("window stopped but cameras and microphones remain",lambda:tracks()==baseline)
    wait_for("window grant and capture closed",lambda:sessions(kde)==leases and pw_nodes(kde)==nodes and set(readers())==procs)
    if audio_closed:wait_for("window stop also released selected app recorder",audio_closed)
    wait_for("no stale screen tile",lambda:not picture(SECOND))
    audio()
    print(f"DM window: remote rendered Prism at {a[2]-a[0]} then {b[2]-b[0]} px wide. "
          f"Sender refocused Your screen at {r[2]-r[0]} px and enlarged it in theater, then in full screen ({full}). "
          "Cancel/stop released the grant; both cameras and both mics kept their GCM SIDs.",flush=True)


def window_geometry(desk):
    """KWin's (x, y, width, height) for the client's window frame."""
    info=desk.kde.command("kdotool","getwindowgeometry",desk.win).stdout
    pos=re.search(r"Position: (-?\d+),(-?\d+)",info);size=re.search(r"Geometry: (\d+)x(\d+)",info)
    return (*map(int,pos.groups()),*map(int,size.groups())) if pos and size else None


def fullscreen(sender,user,source):
    """Full screen from the own share's hover toolbar (calls plan U6): the
    window covers KWin's whole output, the focused tile covers at least 90 %
    of the screenshot and follows the window as it changes, and Escape gives
    the window its earlier geometry back. The window is SECOND's pattern."""
    from qa_room_layout import pattern_box
    kde,layout=sender.kde,sender.layout
    before=window_geometry(sender)
    screen=kde.capture().size
    button=f"fullscreen-screen:{user}"
    sender.close_popups(button)
    # The toolbar shows once the pointer is over the tile; press() moves there first.
    sender.press(*layout.wait(button))
    try:wait_for("window covers the output",lambda:window_geometry(sender)==(0,0,*screen),10)
    except RuntimeError:
        print("Window geometry:",window_geometry(sender),"output:",screen,layout.missing(),flush=True);raise
    def covered():
        # No title bar now: the map's window coordinates are the screen's.
        c=layout.get(f"stage-screen:{user}")
        if not c or layout.state(button)!="on" or layout.get("stage-theater"):return None
        share=c["w"]*c["h"]/(screen[0]*screen[1])
        return share if share>=0.9 else None
    share=wait_for("own share tile covers 90 % of the screen",covered,10)
    def shows(pair):
        hit=pattern_box(kde.capture(),pair)
        return hit if hit and hit[3]-hit[1]>0.6*screen[1] else None
    first=wait_for("full-screen tile shows the window",lambda:shows(SECOND),12)
    source.stdin.write(b"board\n");source.stdin.flush()
    wait_for("full-screen tile follows the window's change",lambda:not pattern_box(kde.capture(),SECOND),12)
    source.stdin.write(b"change\n");source.stdin.flush()
    again=wait_for("full-screen tile shows the pattern again",lambda:shows(SECOND),12)
    if dest:=os.getenv("RTC_QA_SCREENSHOTS"):
        Path(dest).mkdir(parents=True,exist_ok=True);kde.capture().save(Path(dest)/"u6-fullscreen.png")
    kde.command("kdotool","windowactivate",sender.win)
    kde.keys(("Down","\ue00c"),("Up","\ue00c"))  # Escape
    try:wait_for("Escape restored the window's geometry",lambda:window_geometry(sender)==before,10)
    except RuntimeError:
        print("Window geometry:",window_geometry(sender),"before:",before,flush=True);raise
    layout.wait("stage-theater","off",10)
    assert layout.state(button)=="off"
    print(f"Full screen: the window covered the {screen[0]}x{screen[1]} output, the own share's tile covered "
          f"{share:.0%} of it and showed the pattern {first[3]-first[1]} px tall, then the board, then the pattern "
          f"again ({again[3]-again[1]} px); Escape restored {before[2]}x{before[3]} at {before[0]},{before[1]}.",flush=True)
    return f"{share:.0%} of {screen[0]}x{screen[1]}"
