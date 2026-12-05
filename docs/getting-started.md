# Getting started

Run the commands below from the root of the checkout. The first launch opens a local preview; you can look around before signing in.

## Linux

On x86-64 Linux, install a current Rust toolchain, Clang, CMake, Protobuf and the development libraries for GStreamer, PipeWire, Wayland and X11. The [Arch package recipe](../PKGBUILD) lists the dependencies. Then run:

```sh
bash scripts/rust-client.sh
```

The launcher tries wgpu first and falls back to tiny-skia. To compare
renderers with the default development profile, close the client between runs
and test scrolling and typing in the same room with the same amount of history.

```sh
ICED_BACKEND=tiny-skia bash scripts/rust-client.sh
ICED_BACKEND=wgpu bash scripts/rust-client.sh
```

In Code OSS, **Ctrl+Shift+B** builds the Rust binary; **Terminal → Run Task →
untethered: Run** launches the desktop app.

## Windows

On x64 Windows with Rust and the MSVC build tools: `.\scripts\rust-client.ps1`.
The Linux and Windows source launchers store this client's session in `.dev/rust-profile`. Set
`UNTETHERED_PROFILE` to use a dedicated profile.

**Windows installation and updates:** For a packaged release, download and
open its `Untethered.appinstaller` in Windows App Installer, then launch
Untethered from Start. Windows checks the feed on launch and in the
background. Quit from the tray to let an update replace the running app.
The packaged default profile is `LocalState\profile` in the package family's
app-data directory, which survives updates. Uninstalling or resetting the app
can remove it. No production-signed feed is published by this checkout.

**Publishing a Windows update:** On x64 Windows 10 build 19041 or later,
install Rust's MSVC toolchain, the Visual C++ build tools and a recent Windows
SDK. Put its x64 `makeappx.exe` and `signtool.exe` on PATH. Run, for example:

```powershell
.\scripts\package-windows.ps1 -Version 1.0.0.0 -BaseUri https://downloads.example.org/windows/ -CertificateThumbprint $thumbprint -TimestampUrl $timestampService
```

Use a trusted code-signing certificate in `CurrentUser\My`. Keep its publisher
subject, the package name and the feed URL stable, and increase the four-part
version for every release. Upload the versioned `.msix` from `.dev/windows-updates/<version>/`
first, then replace `Untethered.appinstaller` at the stable URL. Serve them
over HTTPS with MIME types `application/msix` and `application/appinstaller`,
respectively. The script verifies the signed package before emitting the pair.
For a private test, trust only your disposable signing certificate in the test
VM. Two test-signed releases passed signature checks, and a tampered package
failed verification. Installing the update and keeping a signed-in session
on native Windows still needs testing; use
[`scripts/qa_windows_updates.ps1`](../scripts/qa_windows_updates.ps1) for that check.

## Arch Linux package (x86-64)

Run `makepkg -s` in the checkout to build the **current local Git commit**.
The package installs `/usr/bin/untethered` (and its camera and system audio
helpers in `/usr/lib/untethered`). Since `0.1.0-9` it no longer ships gomuks. Since
`0.1.0-10` its desktop file is `io.github.koalexbear.Untethered.desktop`,
the app ID its window and desktop portal requests carry. Since `0.1.0.r144`
the version names the commit it was built from
(`0.1.0.r<commit count>.g<short hash>`), so each new commit is an upgrade.
The packaged app keeps its Matrix device in `$XDG_DATA_HOME/untethered-iced`
(default `~/.local/share/untethered-iced`), separate from the development profile.
An [in-place upgrade from `0.1.0-2` to `0.1.0-6`](../scripts/linux-upgrade.md#recorded-run-with-gomuks-2026-11-25)
preserved the device ID and both public keys. The upgraded app decrypted
old and new messages from Element without signing in again.

With paru, the repository can be a PKGBUILD repository: an `[untethered]`
section in `paru.conf` with `Url = https://github.com/koalexbear/untethered.git`
and `GenerateSrcinfo`. The repository commits no `.SRCINFO`, and without
`GenerateSrcinfo` paru keeps the first one it generated, with that build's
version. `paru -Syu` then fetches new commits along with the package
databases and offers the upgrade; `paru -Sya` skips PKGBUILD repositories.

## Browser

The browser runs the same Rust view, with the matrix-rust-sdk engine in a Web
Worker. Its Matrix device lives in the browser's IndexedDB, independently of
the desktop profile. Use a modern browser at `localhost` or an HTTPS origin.

Only one tab can use the browser device at once. Another tab waits and connects
automatically when the active tab closes. Keep the site data: that’s where the
device’s encryption keys live. A browser that ran an earlier gomuks build signs
in once more, as on the desktop.

```sh
rustup target add wasm32-unknown-unknown
# Requires Trunk and wasm-bindgen-cli matching Cargo.lock.
bash scripts/rust-web.sh
python3 -m http.server 8080 --bind 127.0.0.1 --directory rust-client/web/dist
```

Open `http://127.0.0.1:8080`.

### Run the browser client in Docker

From the repository root on the VPS:

```sh
docker build -t untethered-web .
docker run -d --name untethered-web --restart unless-stopped \
  -p 127.0.0.1:8080:80 untethered-web
```

Open `http://127.0.0.1:8080` for local testing.

For a public demo with Traefik running in Docker, point `demo.example.com`
at the VPS. This example assumes Traefik has the Docker provider enabled,
uses a shared Docker network called `proxy`, listens for HTTPS on the
`websecure` entrypoint and has a certificate resolver named `letsencrypt`.
Replace those values with the ones from your Traefik setup. For this
deployment, use the following command in place of the local test command.

```sh
docker run -d --name untethered-web --restart unless-stopped \
  --network proxy \
  --label traefik.enable=true \
  --label traefik.docker.network=proxy \
  --label 'traefik.http.routers.untethered-web.rule=Host(`demo.example.com`)' \
  --label traefik.http.routers.untethered-web.entrypoints=websecure \
  --label traefik.http.routers.untethered-web.tls.certresolver=letsencrypt \
  --label traefik.http.services.untethered-web.loadbalancer.server.port=80 \
  untethered-web
```

Open `https://demo.example.com/`. Traefik reaches Nginx over the shared
Docker network. Keep the hostname stable so returning browsers can find
their existing Matrix session and encryption keys.

The image serves the client, including its worker and browser sign-in callback.
The browser connects directly to the chosen Matrix homeserver, which needs
Simplified Sliding Sync and browser-compatible CORS. Visitors can use the
built-in preview or sign in with their own Matrix account.

## Sign in and recover history

In the preview, try switching channels or sending a message (Enter sends;
Shift+Enter adds a line). Preview messages disappear when you quit. Choose
**Sign in to Matrix** for live rooms. Enter a homeserver such as `matrix.org`;
the client adds `https://` and checks which sign-in options your server offers.
If you have an existing recovery key (grouped or compact) or recovery passphrase,
you can use it to verify this device and recover encrypted history.
The web verification form supports ordinary keyboard and context-menu paste.

**How startup works:** The app locks the profile, restores its Matrix session
from `matrix-sdk/session.json`, opens its encrypted SQLite stores (the store
passphrase lives in the OS keyring when one answers) and syncs with Simplified
Sliding Sync, which the homeserver must support. There's no separate service
to start.

**Encrypted history:** messages older than this device decrypt with keys
from your key backup. The first time a room (or an older room it was
upgraded from) shows messages waiting for keys, Untethered asks the backup
for all of that room's keys at once. A message that can't be decrypted says
why when the reason is known: sent before you joined, withheld by the
sender, key backup off, or this device not verified. Otherwise it shows
**Waiting for encryption keys…** until its key arrives.

**Memory:** a room you leave lets go of the history you scrolled through,
keeping its newest messages, and loads it again from this device's cache
when you come back; the open room does the same once you return to its
newest messages after reading far back.

**Coming from a gomuks build:** earlier builds ran
[gomuks](https://github.com/gomuks/gomuks) as the Matrix engine. The first
start shows why you need to sign in again: it's a new device, and your
recovery key restores your encrypted history. Remove the old session under
**Devices** afterwards. gomuks's files in the profile are left alone. See the
[migration notes](../rust-client/docs/matrix-sdk-migration.md).

## Browser notifications

**Browser notifications:** In a room, open **Alerts → Enable browser
notifications** and allow the site in your browser’s prompt. **Mute
ordinary** suppresses routine messages while retaining direct mentions
under the default Matrix mention rule. An open background tab can notify
after decryption, and clicking the notification returns to its room.
If you previously blocked notifications, change the permission in your
browser’s site settings. [Verified in desktop Chromium on Linux](../scripts/room-alerts.md#verify-browser-tab-notifications).

**Closed-tab notifications:** On a configured deployment, go to **User Settings →
Notifications**, allow browser notifications, then choose **Enable push**. With
the browser running and every Untethered tab closed, a notification opens the
room when clicked. **Disable push** removes the browser subscription and its
Matrix pusher. Turning desktop notifications off also disables push.

For deployment, configure a [Sygnal WebPush application](https://github.com/element-hq/sygnal/blob/main/docs/applications.md#webpush)
named `io.github.koalexbear.untethered.web`. In the served `index.html`, set
`untethered-push-url` to its HTTPS `/_matrix/push/v1/notify` URL and
`untethered-push-key` to its public base64url VAPID application server key.
Keep the private key on the gateway. With either value absent the browser
offers open-tab notifications only. Closed-tab delivery follows the
homeserver's push rules and shows **New activity in a room**: the worker
has no decryption keys, and the gateway gets event and room IDs rather than
message text. In encrypted rooms the homeserver cannot distinguish mentions
in ciphertext. Subscription changes are reconciled when the app reopens.

## Testing and performance

The desktop and web clients share a Rust interface built with Iced and the
[Matrix Rust SDK](https://github.com/matrix-org/matrix-rust-sdk). The engine,
room model and view are in `rust-client/src`. `cargo test --manifest-path rust-client/Cargo.toml` runs the
unit tests; `scripts/qa_matrix_sdk.py` runs the live engine tests against a
disposable Synapse, and its `UNTETHERED_QA_ONLY=web` mode the browser test.

**Performance budgets:** `scripts/qa_performance.py` measures the release
build on a 300-room account (spaces, DMs, encrypted rooms, long histories
with images and reactions, unread mentions) in a private KWin session:
startup to the room list and to the first timeline, cold (the account's
first sync) and warm, memory after the room list loads, after scrolling
1,000 messages back and after opening 20 rooms, and how long each room
takes to open. It fails when a median passes
[`scripts/perf_budgets.json`](../scripts/perf_budgets.json). The account is
seeded once (about four minutes) and cached in `~/.cache/untethered-qa`;
three samples take about a quarter of an hour. Memory budgets are always
judged; timings only over launches while the load average stays at most
half the CPU count, since other fixtures can slow startup many times over.
When no launch was quiet it exits with status 3 instead of passing. Its
docstring explains the measurements; `--regress` proves the check fails on
a deliberate regression.

```sh
cargo build --manifest-path rust-client/Cargo.toml          # signs the fixture in, once
cargo build --release --manifest-path rust-client/Cargo.toml
uv run --python 3.13 --with matrix-synapse --with requests --with websocket-client \
  --with pillow python scripts/qa_performance.py
```
