"""Send the entire system's sound with an active window share (calls plan C2).

Runs after qa_app_sound in `--element-video --dm-window`, with Prism (730 Hz)
and Decoy (1030 Hz) playing on the AppMix sink and Element's microphone
(670 Hz) playing from the desktop client's own call stream. **Entire system**
is `go-live-audio-system` in Stream settings (qa_layout.py). The fixture's
audio server is PipeWire-Pulse, and the client's helper links apps in that
PipeWire (`UNTETHERED_SYSTEM_AUDIO_REMOTE`), where `pw-dump` reads its
virtual sink and links."""
import array
import json
import math
import subprocess as sp
import threading
from qa_native_paste import wait_for
from qa_voice_room import evidence
from qa_window_share import confirm_sheet, open_sheet, sessions, sheet_choose

PREFIX="untethered-system-audio-"


def graph(kde):
    """Our virtual sinks (id → name, media class) and every link into
    them, as (output node's application name, input node id), in the
    private audio PipeWire."""
    env={**kde.env,"PIPEWIRE_REMOTE":kde.env["UNTETHERED_SYSTEM_AUDIO_REMOTE"]}
    objects=json.loads(sp.run(["pw-dump"],env=env,capture_output=True,text=True,timeout=12,check=True).stdout)
    props=lambda o:(o.get("info") or {}).get("props") or {}
    nodes={o["id"]:props(o) for o in objects if o.get("type")=="PipeWire:Interface:Node"}
    sinks={i:(p.get("node.name"),p.get("media.class")) for i,p in nodes.items()
           if p.get("node.name","").startswith(PREFIX) and not p["node.name"].endswith("-recorder")}
    recorders={i for i,p in nodes.items() if p.get("node.name","").startswith(PREFIX) and p["node.name"].endswith("-recorder")}
    links=[]
    for o in objects:
        if o.get("type")!="PipeWire:Interface:Link":continue
        info=o.get("info") or {}
        out,into=info.get("output-node-id"),info.get("input-node-id")
        if into in sinks or out in sinks or into in recorders:
            links.append((nodes.get(out,{}).get("application.name") or nodes.get(out,{}).get("node.name"),into))
    return sinks,links,recorders


def system_sound(stack,desk,w,tracks,user,baseline,app_closed):
    kde=desk.kde
    layout=desk.layout
    key=(user,"SCREEN_SHARE_AUDIO")
    screen=(user,"SCREEN_SHARE")
    portal=sessions(kde)
    def play(name,hz,peak=6500):
        pcm=array.array("h",(round(peak*math.sin(i*math.tau*hz/48000)) for i in range(4800))).tobytes()
        p=sp.Popen(["pacat","--playback","--raw","--format=s16le","--rate=48000","--channels=1","--latency-msec=40",
            "--device=AppMix","--client-name="+name,"--stream-name="+name],env=kde.env,stdin=sp.PIPE,bufsize=0)
        def stop():
            if p.poll() is None:p.terminate();p.wait(timeout=4)
            try:p.stdin.close()
            except OSError:pass
        stack.callback(stop)
        def feed():
            try:
                while p.poll() is None:p.stdin.write(pcm)
            except (OSError,ValueError):pass
        threading.Thread(target=feed,daemon=True).start()
        return stop
    sinks,links,_=graph(kde)
    assert not sinks and not links,(sinks,links)
    app_track=tracks().get(key)
    assert app_track,"qa_app_sound leaves Prism's sound shared"
    def choose(name,shot=None):
        def chosen():
            open_sheet(desk)
            sheet_choose(desk,name)
            if shot:evidence([desk],shot)
            confirm_sheet(desk)
            return True
        wait_for(name+" applied in Stream settings",chosen,20)
    def meters():return w.evaluate("window.qaAudioMix()")
    # A tone is present above -50 dB in each of the last ten 100 ms
    # windows, and absent below -55 dB in all of them. Measured on
    # 2026-11-29: the apps' tones arrive at -27 to -33 dB; with several
    # tones playing, Opus's noise at 670 Hz reaches -59 dB; and the control below
    # (670 Hz from another app at the ~900 PCM peak Element's voice has in
    # our speaker, as an echo would) arrives at -48 to -45 dB.
    ON,OFF=-50,-55
    def system_track(*present,absent=(670,)):
        """A receiver of ours hears every `present` tone and none of
        `absent` for a second: the system share's track."""
        for m in meters():
            lv={int(k):v for k,v in m.get("levels",{}).items()}
            if all(len(lv.get(t,[]))==10 and min(lv[t])>ON for t in present) and \
               all(len(lv.get(t,[]))==10 and max(lv[t])<OFF for t in absent):
                return {t:(min(v),max(v)) for t,v in lv.items()}
    def levels():
        return [{t:(min(v),max(v)) for t,v in m.get("levels",{}).items() if v} for m in meters()]
    def wait_heard(description,check,timeout):
        try:return wait_for(description,check,timeout)
        except RuntimeError:
            print("Tone levels (min, max dB) per received track:",levels(),flush=True);raise
    # Stream settings → Entire system: the app's track is replaced, the
    # window share and the portal session stay.
    choose("go-live-audio-system","c2-entire-system")
    def published():
        t=tracks()
        return key in t and t[key]!=app_track and t[screen]==baseline_screen
    baseline_screen=tracks()[screen]
    wait_for("system sound published in place of Prism's",published,20)
    live=tracks()
    assert live[key][1:]==("GCM",False) and sessions(kde)==portal
    def linked(*apps):
        sinks,links,recorders=graph(kde)
        names={n for n,into in links if into in sinks}
        return (len(sinks)==1 and set(sinks.values())<={(n,"Audio/Sink/Internal") for n,_ in sinks.values()}
                and set(apps)<=names and "Untethered" not in names and recorders and (sinks,names))
    sinks,names=wait_for("virtual sink linked to both apps, not to Untethered's call",lambda:linked("Prism","Decoy"),15)
    print("System audio graph:",sinks,sorted(n for n in names if n),flush=True)
    pulse=json.loads(kde.command("pactl","-f","json","list","sinks").stdout)
    assert not any(s["name"].startswith(PREFIX) for s in pulse),"the virtual sink is internal, not an output device"
    heard=wait_heard("Element hears 730 + 1030 Hz on the system track, not its own 670 Hz",lambda:system_track(730,1030),25)
    print("System track levels (min, max dB):",heard,flush=True)
    # Element's tone is still playing from our speaker meanwhile.
    desk.windows.clear()
    wait_for("desktop speaker plays Element's 670 Hz",lambda:desk.hears({670}),15)
    assert system_track(730,1030),"own echo or a lost tone while the speaker played 670 Hz"
    # An app that starts while live is linked and heard.
    stop_third=play("Third",1230)
    wait_for("third app linked mid-share",lambda:linked("Prism","Decoy","Third"),15)
    heard=wait_heard("Element hears the third app's 1230 Hz too",lambda:system_track(730,1030,1230),20)
    print("With the third app (min, max dB):",heard,flush=True)
    stop_third()
    wait_for("third app's links gone with it",lambda:(r:=linked("Prism","Decoy")) and "Third" not in r[1],10)
    wait_heard("Element stops hearing 1230 Hz",lambda:system_track(730,1030,absent=(670,1230)),15)
    # Control: 670 Hz from another app at the level Element's voice plays
    # from our speaker (~900 PCM peak) must count as heard, so the echo
    # check above would have caught our call in the share.
    stop_control=play("Control",670,900)
    def echo_detected():
        for m in meters():
            v=m.get("levels",{}).get("670") or m.get("levels",{}).get(670) or []
            if len(v)==10 and min(v)>OFF and system_track(730,1030,absent=()):return (min(v),max(v))
    control=wait_heard("a 670 Hz app at our speaker's level is heard on the system track",echo_detected,20)
    print("Control 670 Hz at 900 PCM peak (min, max dB):",control,flush=True)
    stop_control()
    wait_heard("control gone again",lambda:system_track(730,1030),15)
    assert tracks()==live
    # Back to one app, then the system again: no portal prompt, same share.
    open_sheet(desk)
    prism=wait_for("Prism listed",lambda:layout.item("go-live-audio-","prism"),8)
    sheet_choose(desk,prism);confirm_sheet(desk)
    wait_for("virtual sink removed when an app's sound replaces it",lambda:graph(kde)[:2]==({},[]),15)
    wait_for("Element hears Prism only again",lambda:any(m["clean730"]>=10 for m in meters()),20)
    choose("go-live-audio-system")
    wait_for("system sound again",lambda:linked("Prism","Decoy"),15)
    wait_heard("Element hears both apps again",lambda:system_track(730,1030),20)
    assert sessions(kde)==portal and tracks()[screen]==baseline_screen
    print("Entire system: Element heard Prism 730 Hz + Decoy 1030 Hz on one GCM share track and never its own 670 Hz "
          "while the desktop played it; a third app (1230 Hz) started mid-share was linked and heard, then unlinked; "
          "switching to Prism and back kept the window share and its portal session. The virtual sink is "
          "Audio/Sink/Internal, absent from pactl's sinks.",flush=True)
    def closed():
        sinks,links,recorders=graph(kde)
        return app_closed() and not sinks and not links and not recorders
    return closed
