"""Optional --window-share checks with a real Firefox window on the private KWin."""
import os
import time
from pathlib import Path
from urllib.parse import quote

import requests
from qa_native_paste import child, wait_for
from qa_window_share import FIRST, SECOND, area, choose_window, geometry, green_marker, sessions, watch


def firefox_window(stack,sender,viewer,user,video):
    kde=sender.kde
    # Both geckodriver and this throwaway browser profile live inside the
    # fixture. Only browser UI operations (Split View, detach) need chrome.
    root="http://127.0.0.1:4444"
    profile=kde.tmp/"firefox-profiles";profile.mkdir()
    driver=stack.enter_context(child(["geckodriver","--allow-system-access","--profile-root",str(profile)],
                                     {**kde.env,"MOZ_ENABLE_WAYLAND":"1"}))
    def ready():
        assert driver.poll() is None,"geckodriver exited"
        try:return requests.get(root+"/status",timeout=1).ok
        except requests.ConnectionError:return False
    wait_for("private geckodriver",ready)
    def call(method,path,body=None):
        reply=requests.request(method,root+path,json=body,timeout=45)
        assert reply.ok,(path,reply.text[:1000])
        return reply.json()["value"]
    options={"binary":str(Path(os.environ["RTC_QA_FIREFOX"]).resolve()),
             "prefs":{"browser.tabs.splitView.enabled":True,"dom.disable_open_during_load":False,
                      "browser.shell.checkDefaultBrowser":False}}
    sid=call("POST","/session",{"capabilities":{"alwaysMatch":{"moz:firefoxOptions":options}}})["sessionId"]
    base="/session/"+sid
    stack.callback(call,"DELETE",base)
    def post(path,body):return call("POST",base+path,body)
    def js(script,*args):return post("/execute/sync",{"script":script,"args":args})
    def chrome(script):
        post("/moz/context",{"context":"chrome"})
        try:return js(script)
        finally:post("/moz/context",{"context":"content"})
    def switch(handle):post("/window",{"handle":handle})
    def page(title):
        html=f"<title>{title}</title><body style='margin:0;height:100vh'></body>"
        post("/url",{"url":"data:text/html,"+quote(html)})
    def paint(pair):
        a,b=["rgb(%d,%d,%d)"%c for c in pair]
        js("document.body.style.background=`linear-gradient(to right, ${arguments[0]} 50%, ${arguments[1]} 50%)`",a,b)
    def sees(label,pair):
        wait_for("viewer sees "+label,lambda:area(viewer,pair),12)
        print("Firefox share: "+label,flush=True)

    shared=call("GET",base+"/window")
    page("Saffron");paint(FIRST)
    wid=wait_for("Firefox test window",lambda:kde.window("^Saffron"))
    kde.position(wid,1190,0,1350,860)
    kde.command("kdotool","windowactivate",sender.win)
    before=sessions(kde)
    choose_window(sender,title="Saffron")
    initial=wait_for("Firefox publication",video,20)
    grant=sessions(kde)-before
    assert len(initial)==len(grant)==1 and initial[0][1]["encryption"]=="GCM"
    watch(viewer,user);sees("selected window",FIRST)
    kde.position(wid,1190,0,1000,740)
    paint(SECOND);sees("fresh pixels at smaller size",SECOND)
    kde.command("kdotool","windowstate","--add","fullscreen",wid)
    screen=kde.capture().size
    wait_for("Firefox fullscreen",lambda:geometry(kde,wid)==(0,0,*screen))
    paint(FIRST);sees("fresh pixels in fullscreen",FIRST)
    kde.command("kdotool","windowstate","--remove","fullscreen",wid)
    wait_for("Firefox exits fullscreen",lambda:geometry(kde,wid)[2:]!=screen)
    paint(SECOND);sees("fresh pixels after fullscreen",SECOND)
    def minimized():
        info=kde.command("qdbus6","org.kde.KWin","/KWin","org.kde.KWin.getWindowInfo",wid)
        return "minimized: true" in info.stdout.splitlines()
    kde.command("kdotool","windowminimize",wid)
    wait_for("Firefox is minimized",minimized)
    # Outlast the 12-second reader timeout. Whether the compositor keeps
    # painting minimized surfaces is desktop-dependent; report what it did.
    paint(FIRST)
    time.sleep(14)
    if area(viewer,FIRST):hidden="showed the updated page"
    elif area(viewer,SECOND):hidden="held the last visible picture"
    else:hidden="stopped displaying the page"
    print("Firefox share while minimized: "+hidden,flush=True)
    kde.command("kdotool","windowstate","--remove","minimized",wid)
    wait_for("Firefox is restored",lambda:not minimized())
    paint(FIRST[::-1]);sees("fresh pixels after minimize/restore",FIRST[::-1])

    other=post("/window/new",{"type":"tab"})["handle"]
    switch(other);page("Cobalt");paint([SECOND[1]]*2)
    switch(shared);paint([SECOND[0]]*2)
    chrome("const [a,b]=gBrowser.tabs; gBrowser.addTabSplitView([a,b],{insertBefore:a,trigger:'menu_open'});")
    sees("both tabs in Firefox Split View",SECOND)
    chrome("gBrowser.selectedTab.splitview.unsplitTabs();")
    switch(other);paint([(0,255,0)]*2)
    switch(shared);paint(FIRST);sees("original tab after leaving Split View",FIRST)
    chrome("gBrowser.replaceTabWithWindow(gBrowser.tabs[1]);")
    detached=wait_for("detached Firefox window",lambda:kde.window("^Cobalt"))
    assert detached!=wid
    def check_separate(other_window,label,pair):
        kde.position(other_window,1200,50,820,540)
        kde.command("kdotool","windowactivate",other_window)
        wait_for(label+" visible over Firefox on desktop",
                 lambda:green_marker(kde.capture().crop((1210,100,2010,580))))
        paint(pair);sees("original window behind "+label,pair)
        assert not green_marker(viewer.image().crop((290,90,1175,630))),label+" leaked into share"
    check_separate(detached,"detached tab",SECOND)

    js("window.open('about:blank','popup','width=700,height=480').document.write("
       "'<title>SaffronChild</title><body style=\"background:lime;height:100vh\">')")
    popup=wait_for("Firefox child window",lambda:kde.window("^SaffronChild"))
    assert popup not in (wid,detached)
    check_separate(popup,"separate child window",FIRST)
    assert sessions(kde)-before==grant and video()[0][1]["sid"]==initial[0][1]["sid"]
    kde.command("kdotool","windowactivate",sender.win)
    sender.click("stop")
    wait_for("Firefox share stopped",lambda:not video() and sessions(kde)==before)
