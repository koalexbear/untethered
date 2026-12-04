"""Verify a disposable test.invalid account across two Android UIs.

Open Account on both devices, one already verified and the other unverified.
uv run --with uiautomator2 android/qa_emoji.py NEW_SERIAL TRUSTED_SERIAL
"""
import argparse
import re
from xml.etree import ElementTree

import uiautomator2


def account(device):
    root = ElementTree.fromstring(device.dump_hierarchy())
    return next((n.get("text") for n in root.iter("node")
                 if re.fullmatch(r"@[^:]+:test\.invalid", n.get("text", ""))), None)


def codes(device):
    assert device(text="Compare emoji").wait(timeout=30), "No emoji challenge appeared"
    nodes = ElementTree.fromstring(device.dump_hierarchy()).iter("node")
    entries = [n.get("text") for n in nodes if re.match(r"^[1-7]\.  ", n.get("text", ""))]
    assert [s[:1] for s in entries] == list("1234567"), "Could not read all seven emoji in order"
    return entries


def tap(device, label):
    # Dialogs resize between steps. A tap during a window animation can miss;
    # every action here replaces the dialog or dismisses it.
    button = device.xpath(f'//*[@text="{label}"]/ancestor::*[@clickable="true" and @enabled="true"][1]')
    button.click(timeout=30)
    for _ in range(3):
        if button.wait_gone(timeout=2):
            return
        button.click(timeout=2)
    assert button.wait_gone(timeout=3), f"Did not advance after {label}"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("new_device")
    parser.add_argument("trusted_device")
    args = parser.parse_args()
    assert args.new_device != args.trusted_device
    phone, peer = (uiautomator2.connect(s) for s in (args.new_device, args.trusted_device))
    user = account(phone)
    if not user or account(peer) != user:
        raise SystemExit("Open Account on both devices with the same disposable test.invalid account.")
    assert phone(text="Verify with another device").wait(timeout=10)
    assert peer(text="Device verified").wait(timeout=10)

    for matches in (False, True):
        tap(phone, "Verify with another device")
        tap(peer, "Accept")
        assert codes(phone) == codes(peer), "The two devices received different emoji"
        tap(phone, "They match" if matches else "They don’t match")
        if matches:
            assert phone(text="Waiting for the comparison to finish on both devices…").exists(timeout=5)
            tap(peer, "They match")
            assert phone(text="Verification complete.").wait(timeout=30)
        else:
            assert phone(text="The codes didn’t match. Nothing was verified.").wait(timeout=20)
        tap(phone, "Done")
        tap(peer, "Done")
        expected = "Device verified" if matches else "Verify with another device"
        assert phone(text=expected).wait(timeout=20), expected
    print("Mismatch left the new session unverified; seven matching emoji verified it after both confirmations.")


if __name__ == "__main__":
    main()
