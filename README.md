# Yapwing

Yapwing is a chat app for [Matrix](https://matrix.org/) with a layout you’ll recognize if you’ve used Discord. Pick a community on the left to see its channels, or open your direct messages to talk to a friend.

Matrix lets people use different apps in the same conversation. If you already use Element, you can sign in to Yapwing with the same account. Your rooms are already there, and your friends don’t have to switch.

![The Workshop in Yapwing’s local preview, with the channel list beside a conversation in #general](rust-client/docs/preview.png)

Press **Ctrl+K** to jump to a room or a direct message. If you leave halfway through a conversation, Yapwing remembers where you were reading. You can reply in a thread, run a poll, send a voice message, or drop a photo into chat and crop it before you send it.

On Linux, on Android and in a browser you can also join a voice channel, turn on your camera, or share your screen. Friends using Yapwing can point at things on a shared screen or draw on it. You can call people who use Element, too.

## What works where

Yapwing is still in development, and some platforms are further along than others.

| | Chat | Calls and screen sharing | Notifications |
|---|---|---|---|
| **Linux** | Yes | Experimental | Yes |
| **Android** 9 or later | Yes | Experimental | Yes |
| **Windows** (64-bit) | Yes | [New, tried only under Wine so far](docs/calls.md#calls-on-windows) | Not yet |
| **Browser** | Yes | [New, tested in Chromium and Firefox](docs/calls.md#calls-in-the-browser) | Yes, tested in Chromium |

Calls need a Matrix server with calling enabled.

## Try it

**Download a build.** Every change to the desktop app is built for [Windows](https://github.com/koalexbear/yapwing/actions/workflows/windows.yml?query=branch%3Amain+is%3Asuccess) and [Arch Linux](https://github.com/koalexbear/yapwing/actions/workflows/arch-linux.yml?query=branch%3Amain+is%3Asuccess). Sign in to GitHub, open the newest run in the list, and download the file under **Artifacts**.

- **Windows:** unzip it and open `untethered-iced.exe`. The file isn’t signed, so Windows may warn you before it runs.
- **Arch Linux:** unzip it and install the package inside with `sudo pacman -U`.

**On Android,** add [Yapwing’s F-Droid repository](docs/fdroid.md#install-from-it) and install it from there, with updates. To try the newest changes first, there’s also a [test build of every change](docs/android.md#install).

**Build it yourself.** Follow the instructions for [Linux](docs/getting-started.md#linux), [Windows](docs/getting-started.md#windows), [Android](docs/android.md#install), or [the browser](docs/getting-started.md#browser). You can also [host the browser version with Docker](docs/getting-started.md#run-the-browser-client-in-docker).

On a computer, Yapwing opens in a local preview. You can explore the sample rooms and try sending a message without an account; nothing leaves your computer. When you’re ready, choose **Sign in to Matrix** and enter the server where your account lives, such as `matrix.org`. On Android, you start by signing in.

Yapwing used to be called Untethered. You’ll still see the old name in some file names.

## Find out more

- [Guides](docs/README.md) explain each part of the app, from joining a community to sharing a window with its sound.
- The [desktop roadmap](ROADMAP.md) and [Android roadmap](docs/android-roadmap.md) show what’s finished and what’s next.
- Yapwing is free software, licensed under the [GNU AGPL](LICENSE), version 3 or later.
