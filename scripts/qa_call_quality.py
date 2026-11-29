"""Connection info in the Voice Connected panel (calls plan C4).

Runs inside `--call-quality`: Alice's desktop calls Bob in Element Web from
its own network namespace (qa_rtc_link, as `--call-reconnect` does), and the
test shapes that namespace's veth with tc netem. Delay and loss on the
gateway's end reach the desktop's inbound packets and its STUN answers; loss
inside the namespace reaches what it sends. The panel's signal must move to
the bucket the thresholds give (desktop_call/connection.rs: ping 250/500 ms,
loss 5/15 %), and the popover's figures must follow, read through the QA
control map (`connection`, `connection-ping`, …).

Then the panel's noise suppression toggle: voice.json and the Voice & Video
page's choice must follow it, it must come back to the page's last choice
(Strong here), and the panel must follow the page.
"""
import json
import re
import time
from pathlib import Path

from qa_native_paste import wait_for
from qa_rtc_link import netem

FIGURES = ("ping", "average", "outbound-loss", "inbound-loss", "server", "route")


def connection_quality(layout, press, link, settings, profile, evidence=lambda name: None):
    def figures():
        return {n: (layout.get(f"connection-{n}") or {}).get("tip") for n in FIGURES}

    def number(name):
        m = re.match(r"([\d.]+) ", figures()[name] or "")
        return m and float(m.group(1))

    def shown():
        f = figures()
        return (f"{layout.state('connection')}: ping {f['ping']}, average {f['average']}, "
                f"loss out {f['outbound-loss']} / in {f['inbound-loss']}")

    def reach(bucket, why, check=lambda: True, timeout=30):
        start = time.monotonic()
        try:
            wait_for(f"{bucket} connection {why}",
                     lambda: layout.state("connection") == bucket
                     and layout.state("connection-info") == bucket and check(), timeout)
        except RuntimeError:
            raise RuntimeError(f"{why}: wanted {bucket}; the panel shows {shown()}") from None
        print(f"{why}: the signal turned {bucket} after {time.monotonic()-start:.1f} s ({shown()}).", flush=True)

    def settle(bucket, why, check):
        # The figures cover ten seconds: a full window later they show only
        # the new conditions, and the colour holds.
        time.sleep(11)
        if not (layout.state("connection") == bucket and check()):
            raise RuntimeError(f"{why}, settled: wanted {bucket}; the panel shows {shown()}")
        print(f"{why}, settled: {shown()}.", flush=True)

    # The popover opens from the signal and stays open while the figures
    # change underneath it.
    layout.wait("connection", "good", timeout=40)
    tip = layout.get("connection")["tip"]
    assert re.fullmatch(r"Ping: \d+ ms", tip), tip
    press(*layout.find("connection"))
    layout.wait("connection-info", timeout=8)
    reach("good", "Clean link", lambda: (number("ping") or 1e9) < 100)
    f = figures()
    assert f["server"] not in (None, "Unknown") and f["route"] in ("UDP", "TCP"), f
    print(f"Hover: {tip!r}. Popover: server {f['server']}, route {f['route']}, ping {f['ping']}.", flush=True)

    with netem(link, inbound="delay 300ms"):
        reach("fair", "300 ms delay toward the desktop",
              lambda: 280 <= (number("ping") or 0) <= 450 and 250 <= (number("average") or 0))
        evidence("c4-connection-fair")
    with netem(link, inbound="delay 650ms"):
        reach("poor", "650 ms delay", lambda: 620 <= (number("ping") or 0) <= 850)
        evidence("c4-connection-poor")
    reach("good", "Delay removed", lambda: (number("average") or 1e9) < 100)

    # Element's microphone is the only stream to the desktop: about 500
    # packets in the ten seconds the figures cover.
    with netem(link, inbound="loss 25%"):
        reach("poor", "25 % loss toward the desktop", lambda: 15 <= (number("inbound-loss") or 0) <= 40)
        settle("poor", "25 % loss toward the desktop", lambda: 18 <= (number("inbound-loss") or 0) <= 32)
    with netem(link, inbound="loss 10%"):
        reach("fair", "10 % loss toward the desktop", lambda: 5 <= (number("inbound-loss") or 0) < 15)
        settle("fair", "10 % loss toward the desktop", lambda: 5 <= (number("inbound-loss") or 0) <= 14)
    reach("good", "Loss removed", lambda: (number("inbound-loss") or 0) < 5)
    # What the desktop sends: the SFU's receiver reports count it.
    with netem(link, outbound="loss 25%"):
        reach("poor", "25 % loss from the desktop", lambda: 15 <= (number("outbound-loss") or 0) <= 40)
        settle("poor", "25 % loss from the desktop", lambda: 18 <= (number("outbound-loss") or 0) <= 32)
    reach("good", "Link restored", lambda: (number("outbound-loss") or 0) < 5)
    press(*layout.wait("connection"))
    wait_for("connection info closed", lambda: not layout.get("connection-info"), 8)
    print("A second click on the signal closed the popover.", flush=True)

    # Noise suppression: the panel's toggle, voice.json and the page agree,
    # and the toggle comes back to the page's last choice (off, standard or
    # strong).
    voice = Path(profile) / "voice.json"

    def saved():
        try:
            chosen = json.loads(voice.read_text())
        except (FileNotFoundError, ValueError):
            return None
        on = chosen.get("noise_suppression", True)
        return chosen.get("noise_suppressor", "standard") if on else "off"

    def page(choice):
        settings.open()
        settings.click(f"voice-noise-{choice}", "selected")
        settings.close()
        wait_for(f"voice.json saves {choice}", lambda: saved() == choice, 8)

    before = saved() or "standard"
    state = lambda choice: "off" if choice == "off" else "on"
    tip = lambda: (layout.get("noise-suppression") or {}).get("tip")
    layout.wait("noise-suppression", state(before))
    page("strong")
    layout.wait("noise-suppression", "on")
    assert tip() == "Noise suppression: Strong", tip()
    press(*layout.find("noise-suppression"))
    layout.wait("noise-suppression", "off")
    wait_for("voice.json follows the panel", lambda: saved() == "off", 8)
    settings.open()
    wait_for("the page follows the panel", lambda: layout.state("voice-noise-off") == "selected", 8)
    settings.close()
    press(*layout.find("noise-suppression"))
    layout.wait("noise-suppression", "on")
    wait_for("the toggle comes back to Strong", lambda: saved() == "strong", 8)
    assert tip() == "Noise suppression: Strong", tip()
    page(before)
    layout.wait("noise-suppression", state(before))
    print(f"Noise suppression: Strong chosen on the Voice & Video page; the panel's toggle turned it off "
          f"(voice.json and the page followed) and back to Strong; the page set {before} again (the panel "
          f"followed).", flush=True)
