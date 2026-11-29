"""Video playback on Windows (ROADMAP P4), run under Wine; the same checks
run against the Linux build with --linux.

Build the debug clients first, from rust-client/:
  cargo build --target x86_64-pc-windows-gnu    # and `cargo build` for --linux
then from the checkout:
  uv run --python 3.13 --with pillow --with numpy python scripts/qa_windows_video.py \
      [--linux] [--keep DIR] [--prefix WINEPREFIX] [CLIP ...]

Each clip plays through the client's `UNTETHERED_QA_PLAY` hook (debug builds,
player/qa.rs), which drives the player as the media viewer does with no
window: the first picture, playing on, pause, a seek while paused, mute, the
end, and playing again; it must report PASS. Around it this fixture:
- compares the first picture and the one shown after the seek with ffmpeg's
  decode of the same frames (BT.601 and BT.709 references; the closer one
  must be within a few levels per channel);
- records a private PulseAudio null sink, which Wine's winepulse (or
  GStreamer's pulsesink) plays into, and checks that sound came out at the
  clip's pitch, so it was decoded and resampled right.
Without CLIPs it makes two with ffmpeg: 1080p30 H.264 with 44.1 kHz stereo
AAC (the decoder pads 1080 to 1088 rows; 44.1 kHz needs converting for a
48 kHz output), and 360p25 with 48 kHz mono AAC.

Wine's Media Foundation decodes through the host's GStreamer (winegstreamer;
gst-libav here), so a PASS shows the Windows build's Media Foundation and
WASAPI code paths working on Wine, not on Windows itself. The Wine prefix is
private and new unless --prefix names one (wineboot takes a minute the first
time). UNTETHERED_QA_PIXELS=nv12 (or rgb32, i420, yuy2) asks the player for
that picture format first.
"""
import argparse
import contextlib
import os
import shutil
import signal
import subprocess as sp
import sys
import tempfile
import time
from pathlib import Path

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
CLIENT = ROOT / "rust-client" / "target"


@contextlib.contextmanager
def child(args, env, **kw):
    proc = sp.Popen(args, env=env, stdout=kw.pop("stdout", sp.DEVNULL),
                    stderr=kw.pop("stderr", sp.DEVNULL), start_new_session=True, **kw)
    try:
        yield proc
    finally:
        with contextlib.suppress(ProcessLookupError):
            os.killpg(proc.pid, signal.SIGTERM)
        try:
            proc.wait(timeout=4)
        except sp.TimeoutExpired:
            os.killpg(proc.pid, signal.SIGKILL)
            proc.wait()


def wait_for(what, check, timeout=20):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if check():
            return
        time.sleep(.1)
    raise RuntimeError(f"timed out waiting for {what}")


def make_clips(tmp):
    """Two clips, colour-tagged so every decoder knows the matrix."""
    clips = []
    for name, size, rate, tone, sr, ch, matrix in (
            ("clip1080.mp4", "1920x1080", 30, 440, 44100, 2, "bt709"),
            ("clip360.mp4", "640x360", 25, 660, 48000, 1, "smpte170m")):
        path = tmp / name
        sp.run(["ffmpeg", "-hide_banner", "-loglevel", "error", "-y",
                "-f", "lavfi", "-i", f"testsrc2=size={size}:rate={rate}",
                "-f", "lavfi", "-i", f"sine=frequency={tone}:sample_rate={sr}",
                "-t", "6", "-c:v", "libx264", "-pix_fmt", "yuv420p",
                "-colorspace", matrix, "-color_primaries", "bt709" if matrix == "bt709" else "smpte170m",
                "-color_trc", "bt709" if matrix == "bt709" else "smpte170m", "-color_range", "tv",
                "-c:a", "aac", "-ac", str(ch), "-movflags", "+faststart", str(path)], check=True)
        clips.append((path, tone))
    return clips


def probe(clip):
    out = sp.run(["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries",
                  "stream=width,height,r_frame_rate", "-of", "csv=p=0", str(clip)],
                 text=True, capture_output=True, check=True).stdout.strip().split(",")
    num, den = out[2].split("/")
    return int(out[0]), int(out[1]), int(num) / int(den)


def reference(clip, at, matrix, size):
    """ffmpeg's RGB picture at `at` seconds, through a given YUV matrix."""
    w, h = size
    raw = sp.run(["ffmpeg", "-v", "error", "-ss", f"{at:.4f}", "-i", str(clip), "-frames:v", "1",
                  "-vf", f"scale=in_color_matrix={matrix}:in_range=tv:out_range=pc,format=rgb24",
                  "-f", "rawvideo", "-"], capture_output=True, check=True).stdout
    return np.frombuffer(raw, np.uint8).reshape(h, w, 3).astype(np.int16)


def compare(shot, clip, times, fps):
    """The smallest mean difference between a shown picture and ffmpeg's
    frames near those times, with the matrix it came from."""
    w, h, _ = probe(clip)
    picture = Image.open(shot).convert("RGB")
    if picture.size != (w, h):
        return None, f"size {picture.size[0]}x{picture.size[1]}, the clip is {w}x{h}"
    shown = np.asarray(picture).astype(np.int16)
    best = None
    for t in times:
        for k in (-1, 0, 1):
            at = max(0., t + k / fps)
            for matrix in ("bt601", "bt709"):
                diff = float(np.abs(shown - reference(clip, at, matrix, (w, h))).mean())
                if best is None or diff < best[0]:
                    best = (diff, f"{matrix} frame at {at:.3f} s")
    return best


def pitch(raw, rate=48000):
    """The loudest second's dominant frequency and level (dBFS)."""
    samples = np.frombuffer(raw, np.int16).reshape(-1, 2).astype(np.float64).mean(axis=1) / 32768
    if len(samples) < rate:
        return None, -120.
    seconds = [samples[i:i + rate] for i in range(0, len(samples) - rate + 1, rate // 2)]
    loudest = max(seconds, key=lambda s: np.sqrt(np.mean(s * s)))
    level = 20 * np.log10(max(np.sqrt(np.mean(loudest * loudest)), 1e-6))
    spectrum = np.abs(np.fft.rfft(loudest * np.hanning(len(loudest))))
    return float(np.argmax(spectrum) * rate / len(loudest)), float(level)


def wine_path(path):
    return "Z:" + str(path).replace("/", "\\")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("clips", nargs="*", type=Path)
    parser.add_argument("--linux", action="store_true", help="run the Linux build instead")
    parser.add_argument("--keep", type=Path, help="keep pictures, sound and reports here")
    parser.add_argument("--prefix", type=Path, help="a Wine prefix to reuse")
    parser.add_argument("--tone", type=float, help="the given clips' tone in Hz")
    args = parser.parse_args()
    tmp = args.keep or Path(tempfile.mkdtemp(prefix="qa-windows-video-"))
    tmp.mkdir(parents=True, exist_ok=True)
    clips = [(c.resolve(), args.tone) for c in args.clips] or make_clips(tmp)
    env = os.environ.copy()
    for k in ("DISPLAY", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "PIPEWIRE_REMOTE"):
        env.pop(k, None)
    for k in ("HOME", "XDG_RUNTIME_DIR", "XDG_CACHE_HOME", "XDG_CONFIG_HOME"):
        folder = tmp / k
        folder.mkdir(mode=0o700, exist_ok=True)
        env[k] = str(folder)
    failures = []
    with contextlib.ExitStack() as stack:
        # A socket's path must be short (108 bytes), wherever --keep is.
        sock = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="qa-pulse-"))) / "pulse"
        env.update(PULSE_SERVER=f"unix:{sock}", PULSE_SINK="Out", WINEDEBUG=env.get("WINEDEBUG", "-all"),
                   WINEDLLOVERRIDES="mscoree,mshtml=", WINEPREFIX=str(args.prefix or tmp / "prefix"))
        stack.enter_context(child(
            ["pulseaudio", "-n", "--daemonize=no", "--exit-idle-time=-1", "--use-pid-file=no",
             f"--load=module-native-protocol-unix socket={sock} auth-anonymous=1",
             "--load=module-null-sink sink_name=Out rate=48000 channels=2"], env))
        wait_for("the private sound server", lambda: sock.is_socket() and "Out" in sp.run(
            ["pactl", "list", "short", "sinks"], env=env, text=True, capture_output=True).stdout)
        # Keep the null sink running with a silent stream: started from
        # idle, it takes over a second to play a new stream (GStreamer
        # waits; Wine's audio clock runs on meanwhile and that sound is lost).
        stack.enter_context(child(
            ["pacat", "--playback", "--device=Out", "--format=s16le", "--rate=48000", "--channels=2", "--raw"],
            env, stdin=sp.DEVNULL if os.getenv("QA_NO_KEEPALIVE") else open("/dev/zero", "rb")))
        if args.linux:
            command = [str(CLIENT / "debug" / "untethered-iced")]
            path = str
        else:
            prefix = Path(env["WINEPREFIX"])
            if not (prefix / "system.reg").exists():
                print(f"creating the Wine prefix {prefix}…", flush=True)
                sp.run(["wineboot", "-i"], env=env, stdout=sp.DEVNULL, stderr=sp.DEVNULL, timeout=600)
                sp.run(["wineserver", "-w"], env=env, timeout=600)
            command = ["wine", str(CLIENT / "x86_64-pc-windows-gnu" / "debug" / "untethered-iced.exe")]
            path = wine_path
        for clip, tone in clips:
            out = tmp / f"out-{clip.stem}"
            shutil.rmtree(out, ignore_errors=True)
            out.mkdir()
            sound = out / "sound.raw"
            run_env = dict(env, UNTETHERED_QA_PLAY=path(clip), UNTETHERED_QA_PLAY_OUT=path(out))
            print(f"\n== {clip.name} ({'Linux' if args.linux else 'Windows build under Wine'})", flush=True)
            with open(sound, "wb") as recording, child(
                    ["parec", "--device=Out.monitor", "--format=s16le", "--rate=48000", "--channels=2", "--raw"],
                    env, stdout=recording):
                # parec takes a moment to start recording.
                recording.flush()
                wait_for("the recording", lambda: sound.stat().st_size > 0)
                (out / "sound.start").write_text(f"{time.time():.3f}")
                time.sleep(.3)
                started = time.monotonic()
                try:
                    result = sp.run(command, env=run_env, capture_output=True, text=True, timeout=180)
                    code = result.returncode
                    stderr = result.stderr
                except sp.TimeoutExpired as e:
                    code, stderr = "timeout", (e.stderr or b"").decode(errors="replace")
                took = time.monotonic() - started
                (out / "stderr.txt").write_text(stderr)
                time.sleep(.3)
            report = out / "report.txt"
            text = report.read_text() if report.exists() else stderr
            print(text.rstrip())
            print(f"exit {code} after {took:.1f} s")
            if code != 0 or not text.rstrip().endswith(" PASS"):
                failures.append(f"{clip.name}: the player's checks didn't pass (exit {code})")
                if stderr and not report.exists():
                    print(stderr[-3000:])
                continue
            w, h, fps = probe(clip)
            middle = next((float(line.split("position ")[1].split(" ")[0])
                           for line in text.splitlines() if "seek to the middle" in line), None)
            for shot, times in (("first.png", [0.]), ("middle.png", [middle] if middle is not None else [])):
                if not times or not (out / shot).exists():
                    failures.append(f"{clip.name}: no {shot}")
                    continue
                diff, which = compare(out / shot, clip, times, fps)
                ok = diff is not None and diff < 6
                # GStreamer's colours are its own business (playbin may pick a
                # hardware converter): on Linux the difference is only noted.
                mark = "ok  " if ok else "note" if args.linux else "FAIL"
                print(f"{mark} {shot} vs ffmpeg: mean difference "
                      f"{'-' if diff is None else f'{diff:.2f}'} ({which})")
                if not ok and not args.linux:
                    failures.append(f"{clip.name}: {shot} doesn't match the clip")
            freq, level = pitch(sound.read_bytes())
            if tone:
                ok = freq is not None and abs(freq - tone) < tone * .02 and level > -40
                print(f"{'ok  ' if ok else 'FAIL'} sound: {level:.1f} dBFS at {freq} Hz (the clip's tone {tone} Hz)")
                if not ok:
                    failures.append(f"{clip.name}: no sound at the clip's pitch")
            else:
                print(f"     sound: {level:.1f} dBFS at {freq} Hz")
    print()
    for f in failures:
        print("FAIL", f)
    print("PASS" if not failures else "FAIL", f"(kept in {tmp})" if args.keep else "")
    if not args.keep:
        shutil.rmtree(tmp, ignore_errors=True)
    sys.exit(1 if failures else 0)


if __name__ == "__main__":
    main()
