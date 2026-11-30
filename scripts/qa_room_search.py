"""A real cache, cold UI, cross-room decoy and pixel-level reading bookmark."""
import os
import re
from pathlib import Path
from urllib.parse import quote
import qa_events
from qa_native_paste import wait_for
from qa_ui import CHAT_X, HEADER, line_words, near

BANNER=(0x47,0x52,0xC4)  # "N new messages since …" above the feed (view.rs).


def check_room_search(tmp,hs,page,room,native,hdr,http,messages,restart,words,locate,click,x,paths,ui):
    native_id="@"+native["username"]+":test.invalid"
    other=page.evaluate("""async uid=>(await window.mxMatrixClientPeg.get().createRoom({
        name:"zz-search-control",preset:"private_chat",invite:[uid],initial_state:[{type:"m.room.encryption",
        state_key:"",content:{algorithm:"m.megolm.v1.aes-sha2"}}]})).room_id""",native_id)
    http("POST",hs+"/_matrix/client/v3/rooms/"+quote(other,safe="")+"/join",headers=hdr,json={})
    page.wait_for_function("([r,u])=>window.mxMatrixClientPeg.get().getRoom(r)?.getMember(u)?.membership==='join'",arg=[other,native_id])
    parent,reply,edit,neighbor,decoy=page.evaluate("""async ([r,other])=>{
        const c=window.mxMatrixClientPeg.get(), send=async (room,body,extra={})=>
          (await c.sendEvent(room,'m.room.message',{msgtype:'m.text',body,...extra})).event_id;
        const p=await send(r,'Survey briefing');
        const m=await send(r,'Retired glacier path',{'m.relates_to':{'m.in_reply_to':{event_id:p}}});
        const e=await send(r,'* Saffron comet launch',{'m.relates_to':{rel_type:'m.replace',event_id:m},
            'm.new_content':{msgtype:'m.text',body:'Saffron comet launch'}});
        return [p,m,e,await send(r,'Context beacon'),await send(other,'Saffron comet diversion')];
    }""",[room,other])
    gap=messages([f"Ledger sequence {i:03}" for i in range(150)])
    # Both rooms must actually be synced and decrypted on the searching device.
    def cached(eid,r):
        e=qa_events.event(tmp/"seed",r,eid)
        return e and e["encrypted"] and e["content"].get("body")
    wait_for("both encrypted rooms decrypted on this device",lambda:cached(edit,room)=="* Saffron comet launch"
             and cached(decoy,other)=="Saffron comet diversion" and cached(gap[-1],room)=="Ledger sequence 149",35)
    restart()
    def point(ws,w):return next(((xx,y) for word,xx,y in ws if word==w and xx>CHAT_X),None)
    def markers(ws):
        return [(int(num),y) for word,xx,y in ws if word=="ledger" and xx>CHAT_X and 68<y<630
                for num,xxx,yy in ws if re.fullmatch(r"\d{3}",num) and xx<xxx<xx+200 and abs(yy-y)<4]
    locate("cold recent page",lambda ws:point(ws,"149"))
    def scrolled(ws):return m if len(m:=markers(ws))>=6 and not point(ws,"149") else None
    # A wheel turn straight after the cold start is sometimes lost: turn
    # again if the timeline hasn't moved.
    for turn in range(3):
        x("mousemove","--window","WIN","690","400","click","--repeat","2","4")
        try:
            before=wait_for("scrolled-away ledger rows",lambda:scrolled(words()),8);break
        except RuntimeError:
            if turn==2:
                print("Client visible words:",[w for w,_,_ in words()],flush=True);raise
    anchor,y=before[len(before)//2]
    def unread_banner():
        """The height of the unread banner over the feed, 0 while read."""
        im=ui.image()
        return sum(near(im.getpixel((CHAT_X+8,yy)),BANNER,24) for yy in range(HEADER,HEADER+90))
    banner_before=unread_banner()
    def tap(w):click(locate(w,lambda ws:point(ws,w)))
    # The search panel (N7) replaces the timeline. Its background indexing
    # switch is always there; the timeline's search-hit bar isn't.
    def panel(ws):return point(ws,"timeline") and point(ws,"background")
    tap("search")
    locate("search panel",panel)
    def submit(q):
        x("key","ctrl+a");x("type","--clearmodifiers",q);x("key","Return")
    paths.clear()
    submit("Retired glacier")
    locate("superseded body yields no match",lambda ws:panel(ws) and point(ws,"no") and point(ws,"matches"))
    # What was searched, under the count: "Encrypted, on this device only:
    # #media-proof from its start" (search_reach). N7 dropped Check coverage
    # and its message count; this line is what says the search stayed in this
    # room and covered its whole history on this device.
    def reach(ws):
        at=point(ws,"only")
        if not at:return None
        line=sorted((xx,w) for w,xx,y in ws if xx>at[0] and abs(y-at[1])<5)
        # Up to the Load older history button at the row's end.
        words=[w for _,w in line]
        return words[:words.index("load")] if "load" in words else words
    line=locate("search reach names this room's whole history",
                lambda ws:(r:=reach(ws)) and "start" in r and any("media-proof" in w for w in r) and r)
    assert not any("zz" in w or "control" in w for w in line),line
    submit("saffron comet")
    def result(ws):
        # Unique body in the search results, not text in the query field.
        if point(ws,"diversion"):raise AssertionError("result escaped its room")
        return point(ws,"launch") if panel(ws) and point(ws,"match") and not point(ws,"matches") else None
    hit=locate("one edited result in the selected room",result)
    assert not any("/context/" in p or "/event/" in p or "/search" in p for p in paths),paths
    print("Searched on this device only: #media-proof from its start. Both encrypted rooms decrypted; 150 newer messages; retired wording absent; "
          "one current-room result for 'saffron comet', no homeserver search or event fetch.",flush=True)
    # While the results show, three messages arrive and an offscreen row
    # above the reading bookmark grows; Return to timeline puts the reading
    # position back.
    new=messages(["While away one","While away two","While away three"])
    # The bookmark may be the clipped row above the first OCR-readable one.
    # Grow an offscreen row, not the bookmark itself.
    above=len(gap)-45
    assert len(gap)-50<=above<anchor,(above,anchor,before)
    assert above+3<min(n for n,_ in before)
    change=page.evaluate("""async ([r,target])=>{
        const body='Expanded landmark\\nLine two\\nLine three\\nLine four\\nLine five';
        return (await window.mxMatrixClientPeg.get().sendEvent(r,'m.room.message',{
            msgtype:'m.text',body:'* '+body,'m.new_content':{msgtype:'m.text',body},
            'm.relates_to':{rel_type:'m.replace',event_id:target}})).event_id
    }""",[room,gap[above]])
    wait_for("incoming append and above-bookmark edit processed",
             lambda:qa_events.event(tmp/"seed",room,new[-1]) and qa_events.event(tmp/"seed",room,change))
    tap("timeline")
    # The three new messages leave the room unread, so "3 new messages since
    # …" now shows above the feed and pushes it down by its height (view.rs
    # keeps the banner's slot, empty while the room is read). The row must
    # be where it was in the feed.
    def restored(ws):
        rows=markers(ws);at=y+unread_banner()-banner_before
        return next(((n,yy) for n,yy in rows if n==anchor and abs(yy-at)<=1),None)
    try:_,yy=locate("same scrolled message at original vertical position",restored)
    except RuntimeError:
        print(f"Ledger {anchor:03} was at y={y} among {before} under a {banner_before} px banner; restored viewport "
              f"under a {unread_banner()} px banner:",markers(words()),flush=True)
        if shots:=os.environ.get("SEARCH_QA_SHOTS"):ui.image().save(Path(shots)/"restored.png")
        raise
    shift=unread_banner()-banner_before
    below=f" (below the new {shift} px unread banner)" if shift else ""
    print(f"Reading position restored: Ledger {anchor:03} at y={y} before search, y={yy} after return{below}, "
          f"despite three new messages and Ledger {above:03} expanding to five lines above it.",flush=True)
    # Opening a hit jumps the room's own timeline to it (replies.rs),
    # highlighted as the search match; Search opens again on its results.
    tap("search")
    locate("search panel",panel)
    paths.clear()
    submit("saffron comet")
    hit=locate("the edited result again",result)
    click(hit)
    def edited(ws,w):
        # The small grey "(edited)" after the text needs its own reading.
        at=point(ws,w)
        return at and any(v=="edited" for v,_,_ in line_words(ui.image(),*at))
    locate("exact edited reply highlighted in the timeline",lambda ws:edited(ws,"launch")
           and point(ws,"beacon") and point(ws,"briefing") and point(ws,"match"))
    # A reply the timeline already holds is scrolled to; otherwise the client
    # looks it up while it loads older pages: the base, not the edit.
    contexts=[p for p in paths if "/context/" in p]
    assert contexts in ([],[f"/_matrix/client/v3/rooms/{room}/context/{reply}"]),paths
    how=f"looked up base reply {reply} (not edit {edit}) and paged to it" if contexts else "scrolled to the loaded reply, no lookup"
    print(f"Search result {how}; the timeline showed 'Saffron comet launch' and 'Context beacon'.",flush=True)
    tap("search")
    click(locate("retained search results",result))
    locate("reopened result in the timeline",lambda ws:point(ws,"launch") and point(ws,"match") and point(ws,"beacon"))
    print("Search opened again on the same result, which jumped to it again.",flush=True)
