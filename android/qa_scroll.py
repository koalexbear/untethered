"""Measure Android frame deadlines while scrolling the currently open Untethered list.

Open a scrollable room list or conversation first. Use the same device, screen,
content and starting position when comparing APKs. Does not read message text.
"""
import argparse
import re
import subprocess
import time


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("serial", help="adb device serial")
    parser.add_argument("--package", default="chat.untethered.android")
    args = parser.parse_args()
    if not re.fullmatch(r"[a-zA-Z0-9_.]+", args.package):
        parser.error("invalid package name")

    def shell(*command):
        return subprocess.check_output(["adb", "-s", args.serial, "shell", *command], text=True)

    focused = next((line for line in shell("dumpsys", "window").splitlines() if "mCurrentFocus=" in line), "")
    if f" {args.package}/" not in focused:
        parser.error("Open the app and dismiss the keyboard or dialogs before measuring.")
    sizes = re.findall(r"(?:Physical|Override) size: (\d+)x(\d+)", shell("wm", "size"))
    width, height = map(int, sizes[-1])
    x, top, bottom = width // 2, height * 31 // 100, height * 65 // 100
    up = f"input swipe {x} {bottom} {x} {top} 390"
    down = f"input swipe {x} {top} {x} {bottom} 390"
    shell(f"{up}; {down}")
    time.sleep(1)
    shell("dumpsys", "gfxinfo", args.package, "reset")
    shell("; ".join([up, down] * 9))
    time.sleep(0.4)
    stats = shell("dumpsys", "gfxinfo", args.package)
    metrics = ("Total frames rendered:", "Janky frames:", "50th percentile:", "95th percentile:",
               "99th percentile:", "Number Slow UI thread:")
    print("\n".join(line for line in stats.splitlines() if line.startswith(metrics)))
    if not re.search(r"Total frames rendered: [1-9]", stats):
        raise SystemExit("No frames measured; check that the list is visible and scrollable.")


if __name__ == "__main__":
    main()
