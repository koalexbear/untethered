# Calls and screen sharing

Calls work the same way in every Yapwing client for computers, so most of this
guide, written for Linux, applies to [Windows](#calls-on-windows) and
[the browser](#calls-in-the-browser) too. Those two sections say what's different
there and what hasn't been tried yet. Android has [its own guide](android.md).

## Start or answer a call

**Linux DM calls (experimental):** Open an encrypted direct message with one
other joined user and click the phone icon (**Start Voice Call**). Element rings; when the recipient
accepts, Yapwing uses the default microphone and output through `pacat`
(PulseAudio or PipeWire-Pulse). **Disconnect** releases both streams. Calling
needs a verified Matrix device and a homeserver advertising a LiveKit
`livekit_service_url` with OpenID authorization. Source builds need Clang for
the LiveKit SDK. **User Settings → Check call server support** queries the homeserver's
MSC4143 RTC transports; legacy deployments can also advertise in `.well-known`.

With Yapwing open, an incoming DM call (from Element or another
Yapwing) plays a ringtone and shows a card in the middle of the window,
whatever you have open: the caller's picture in a pulsing ring, their display
name, **Incoming voice call** or **Incoming video call**, and **Decline**,
**Accept** and, for a video call, **Accept with video**. The DM's header says
**Calling…** while it rings. When the window isn't focused (or is closed to
the tray), a desktop notification offers the same answers; it never shows
under Do Not Disturb and closes when the ring ends. Declining notifies the
caller without opening your microphone. Accepting joins the existing
encrypted call. Either participant can hang up.

**Linux DM video (experimental):** Click the camera icon (**Start Video Call**)
in an encrypted DM.
The other person sees an incoming video invitation. Your camera is requested
through the Camera portal after they accept; **Accept** leaves **their**
camera off until they choose the camera button, and **Accept with video**
turns it on as they answer. The same camera control is
available during a voice call. As on Discord, a call shows in the **Voice
Connected** panel above your profile: its status with a signal icon, the
call's room (click it, or **Open call view**, to expand the call to the
stage), **Voice Settings**, **Disconnect**, and the **Camera** and **Screen**
buttons, green while live. On the stage, a control bar at the bottom centre
has **Camera**, **Screen**, [**Play Tint Hint**](#play-a-game), **Mute**, **Deafen**, **Disconnect** and **Full
Screen**, and each tile's name shows a red muted microphone (and crossed
headphones for a deafened Yapwing user). Click a participant tile to
focus it, or hover it for its toolbar: **Focus**/**Unfocus**, **Full
Screen**, and that person's volume; right-click it for their whole menu.
The stage's header has **Open Chat**, **Hide Members Without Video**,
**Theater** and **Full Screen**: full screen shows only the stage, the
focused tile filling the screen with the control bar over its foot, and
**Esc** returns the window to its earlier size. **Pop Out**, on a playing
camera's or screen share's toolbar (or the header's, for the tile shown
big), opens it in a window of its own, named for whose it is and what it
shows; the stage shows **Popped out** with **Bring back** in its place. The
popout keeps playing while the main window shows another channel or server,
or closes to the tray, and has its own **Full Screen**, the person's volume
and **Return to stage**; closing it returns the tile, and it closes when the
stream ends or you leave the call. Turning the camera off
keeps the conversation going; **Disconnect** releases capture.
[Two-way Linux video test](../experiments/rtc-audio/README.md#verify-dm-video).

## Share a screen or window

**To go live:** click **Screen** (**Share screen**). The **Go Live** sheet
asks where the share comes from (**Screen or window**, which opens your
desktop's picker, or **Share last selection** once you've shared something:
the desktop shares it again without asking), the **Resolution** (720p,
1080p, or **Source**, your screen's own size up to 1440p), **Frame rate**
(15, 30 or 60 fps), **Codec** and the **Audio** sent with it: none,
**Entire system**, or one app that's playing. Then **Go Live**. Quality is
free: there are no tiers. **Codec** is **Auto** (H.264 on your graphics
card where it can take the stream, else VP8), **H.264**, **VP9** (sharper
text for more CPU) or **VP8**; the line under it says what will encode it.
On Linux, NVIDIA NVENC can encode up to 1440p at 60 fps. AMD uses VA-API when
the driver provides an H.264 encoder. The sheet warns about CPU use if
software encoding is expected. Cameras also use hardware when available.
The connection signal's popover shows the encoder each video you send runs on (**Screen encoder**,
**Camera encoder**: "H.264 · NVENC (GPU)", "VP8 · libvpx (CPU)").
`UNTETHERED_VIDEO_ENCODER=software` turns hardware encoding off.
Your own tile, **Your screen · LIVE**, opens on the stage; hover it for
**Stream settings** and **Stop streaming**. **Stream settings** (also a link
in the Voice Connected panel) changes the resolution, frame rate, codec or sound
while you stream, without asking the desktop again, and viewers keep
watching; a new codec starts a new stream for them, as a new size does.
If you switch to someone’s camera, click **Your screen** in the strip to watch
it again. Your choice of view doesn’t change what anyone else receives.

**Watching someone's stream:** in a voice room, a share isn't sent to you
until you ask: its tile shows the sharer's picture, **LIVE** and **Watch
Stream**. Click it (or their **LIVE** pill under the voice room) to watch;
**Stop watching** in the stream tile's hover toolbar stops receiving it and
its sound. When
they stop and later go live again, you're asked again. In a DM call you watch
the other person's share at once, as on Discord.
**Theater** hides the sidebars, leaving the stage and its control bar;
**Open Chat** returns to the docked preview.
[Live screen-share test and screenshots](../experiments/rtc-audio/README.md#verify-the-call-stage).

When someone shares a browser tab **with audio**, the Linux client plays
the tab alongside their microphone. Uncheck **Play shared audio** to hear
just the conversation; this changes only your playback. **Deafen** silences
both and restores your previous choice when turned off.

**To send an app’s sound with your share:** play audio in the app, then
choose its playback stream under **Audio** in the Go Live sheet (or in
**Stream settings** while you share). If it just started playing, click
**Refresh apps**. Only the selected stream is shared, even if other apps are
using the same speakers. **No audio** in Stream settings stops only the sound,
leaving the video and microphone running. Stopping the share also stops the
app recording. This works with PulseAudio and PipeWire-Pulse and uses `pactl`
and `parec`.

**To send everything you hear:** choose **Entire system** under **Audio**.
It sends every app's sound, including apps that start while you stream,
but never Yapwing's own: not the call (so nobody hears themselves back),
not ringing and not notification sounds. What you hear doesn't change. It
needs PipeWire: the `untethered-system-audio` helper links each app's
playback to a virtual sink of its own as well as to your speakers, and
records that sink. The sink is internal (your sound settings don't list it)
and goes away, with its links, when the sound or the share stops, the call
ends, or Yapwing quits or crashes. Switch between **No audio**, **Entire
system** and an app in **Stream settings** while you stream; Go Live starts
with **Entire system** again if your last stream had it.

![Yapwing showing the user's own shared playtest board during a call](../experiments/rtc-audio/evidence/own-share-stage.png)

## Play a game

Tint Hint is a colour guessing game for 2 to 10 people in a call. In the call view, click the die in the control bar to invite everyone. The others see an invitation above the tiles. Once someone has joined, any player can start.

1. One player secretly picks one of four colours and gives a clue of one word, written or said out loud.
2. Everyone else clicks the colour on the board they think it is, then **Guess**. Nobody sees the others' guesses until all are in.
3. A second clue of one or two words follows, and a second guess on another colour.
4. The colour is shown. The very colour is worth 3 points, one right next to it 2, and one a step further 1. The clue giver gets a point for every guess that is at most a step away. The board's left and right edges meet.

Then the next player gives the clues, until everyone has had their turns. You can join or leave at any time. If someone is taking too long, **Don't wait** or **Skip this round** goes on without them. The close button only hides the board: the die brings it back.

Everyone who plays needs Yapwing, on Linux, [Android](android.md#play-a-game) (where the game opens from the call's panel), or in a browser. The Windows client has it too, tried so far only [under Wine](#calls-on-windows). People on other clients stay in the call but don't see the game. It uses the call's own encrypted connection and no other server. The secret colour stays on the clue giver's device until it is shown.

## Devices and call quality

Video calls also work with **Element Web** in either caller direction.
When the other person turns off their camera, Yapwing clears their last
frame and shows **No incoming video**. Turning the camera back on restores
the picture without redialing. [Element interoperability test](../experiments/rtc-audio/README.md#verify-video-with-element).

If two Linux devices are signed into the same account, both can ring.
Answer or decline on either one: the other stops ringing and shows what
happened in the DM. Only the device that answers opens its microphone.
[Two-device call test](../experiments/rtc-audio/README.md#verify-answering-on-another-device).

When you open another room during a Linux video call, the sidebar shows
a small live view of the other person above the Voice Connected panel. **Hide preview** gives you more room
to type without stopping your camera. **Open call view** opens the full
view and keeps the draft in the room where you wrote it.

**Mute** and **Deafen** are beside your name in the user panel, as on
Discord, in a call or before one. **Mute**
releases your microphone and leaves the other person audible. **Deafen**
silences playback and also mutes your microphone. **Undeafen** restores
playback and your previous mute setting. Mute or deafen before joining and the
call starts that way: your microphone reaches the call server already muted,
so nobody gets a frame of it until you unmute. Both stay set for your next
call until you quit the app.

The arrow beside **Mute** lists your microphones, the one beside **Deafen**
your speakers. Each starts on **System default**. Switching during a call
keeps its encrypted tracks connected and preserves mute and deafen; the choice
also applies to your next call. Each menu reads the devices again when it
opens, and **Refresh devices** updates it after plugging in or removing one.

**User Settings → Voice & Video** (the gear in the user panel, or **Voice
Settings** in either device menu) has the rest, as on Discord: input and
output device, **Input volume** and **Output volume** (0–200 %), a **mic
test** (**Let’s Check** plays your microphone back to you through the same
processing and gate as a call, with a level meter), the **input mode**
(Voice Activity or Push to Talk), input sensitivity, the push-to-talk key and
release delay, the voice processing switches, and the camera with a preview.
Every choice applies to the call in progress at once and to every later call,
and stays on this computer (`voice.json` in the profile directory), across
restarts.

As on Discord, your microphone goes through **echo cancellation**, **noise
suppression** and **automatic gain control** (WebRTC's audio processing), and
then a voice-activity gate: below it, the others receive silence, while your
microphone stays unmuted and your own speaking ring follows the gate without
waiting for the server. **Input sensitivity** on the Voice & Video page
follows the room's noise by default (**Automatically determine input
sensitivity**). Turn that
off to set the threshold with the slider over the live level meter, which
turns green above it; at −100 dB everything is sent and your ring stays lit,
as on Discord. Each processing switch is under **Voice processing**, where
**Noise suppression** has three choices, as Discord's Krisp, Standard and
None: **Strong** runs RNNoise (a small neural network, `nnnoiseless`) and
then WebRTC's suppressor on what it leaves, and also takes noise that isn't
steady, such as typing; **Standard** is WebRTC's suppressor alone, for steady
noise such as fans and hum; **Off** sends your microphone as it is. Strong
costs about 0.4 % of one core more than Standard. The noise-suppression
toggle under **Disconnect** in the Voice Connected panel turns it off and
back to the last of Strong or Standard. Changes apply to the call at once
and stay on this computer for later calls (`voice.json` in the profile
directory). While push-to-talk is on, the key is the gate.
[Voice processing test](../experiments/rtc-audio/README.md#verify-voice-processing).

On Linux, choose **List cameras** on the Voice & Video page to list sources
allowed by your desktop Camera portal. Pick a camera before starting video, or
switch while it’s on; the choice is saved by the camera's PipeWire node name.
A live switch updates your preview and the other participant’s picture
without redialing. If the selected camera disappears, your video stops;
choose another camera and press the camera button to resume. **Test Video**
shows the chosen camera on the page without sending it anywhere.
[Camera switching test with Element](../experiments/rtc-audio/README.md#verify-live-camera-switching).

During a network interruption, the Voice Connected panel shows **Reconnecting**.
A DM call releases the audio devices; a voice room keeps your microphone and
stops playback. When connectivity returns, encrypted audio resumes on the same
call membership. After a longer outage (16 seconds or more), the homeserver has
already ended your membership. Yapwing then rejoins on its own with a new
membership and a new encryption key, for up to five minutes, and doesn't ring
again. A DM rejoins only while the other person is still in the call: when they
hang up, or their client leaves once you have, as Element does, the call ends.
If the other person's connection drops instead, your call waits for them to
rejoin. The [voice-room reconnect test](../experiments/rtc-audio/README.md#verify-voice-room-recovery)
covers short outages, a blocked SFU and a rejoin.

If direct media is blocked, both clients can use the TURN relay advertised by
LiveKit. The [relay-only test](../experiments/rtc-audio/README.md#verify-turn-only-calls)
verified encrypted audio with either Yapwing or Element initiating.
The [two-desktop test](../experiments/rtc-audio/README.md#two-native-linux-desktops)
also verified calling in both directions between Linux Yapwing clients.
An unanswered invitation times out after 45 seconds without opening either
microphone. A server without a supported call transport shows an error
before anyone is rung.

The [desktop call tests](../experiments/rtc-audio/README.md) drive both clients'
actual call controls and measure audio through isolated Linux devices.

## Group calls and voice rooms

**Linux text channels (experimental):** Opening an encrypted text channel
always opens its chat. If someone starts a voice chat there, including from
Element, a speaker icon appears beside the channel name. Hover over it to see
who's talking together, or choose **3 in voice · Join** (the count varies)
in the chat header to join. To start one, right-click the channel and choose
**Start voice chat**. It doesn't ring the room. You can keep reading and
typing, mute or disconnect from the sidebar, or click the call's room name
there to expand it. The indicator disappears when the last person leaves.
The same homeserver and room permission requirements as voice channels apply.

**Linux group DM calls (experimental):** In a group DM (a DM with several
people, as **New message** starts), the phone and camera icons start a call
and ring everyone else, in Yapwing and in Element: the same card and
desktop notification as a DM call, naming the caller and the group. The DM's
header says **Calling…** until someone answers, and the call ends if nobody
does. Declining stops only your own ringing: the call goes on for the others,
and while it runs the DM's header offers **Join call** to anyone not in it.
Who's in the call shows under the DM in the sidebar, as in a voice room, and
each person stays until they leave. A group DM of more than ten people
doesn't ring: its call starts quietly and members join it from the header.

**Linux voice rooms (experimental):** Click an existing encrypted Matrix call
room (`org.matrix.msc3417.call`, marked **♪**) in the room list to join its
call, as on Discord; **Join voice** joins it again from the room. Clicking it
while you're in its call opens the call, and clicking another voice room
moves you there once the current call has ended.
People in voice appear under the room name, with their avatars. While you’re
connected, each person talking, including you, gets a green ring around their
avatar, which clears when their microphone goes quiet. At the right of each
row a red microphone shows whoever is muted, a red headset whoever is
deafened (you, and other Yapwing users: Element doesn't say), a camera
whoever has theirs on, and a red **LIVE** pill whoever shares their screen;
click **LIVE** to watch it on the stage (shares in voice rooms are sent only
to those who watch). Joining never rings the other
members. **Disconnect** leaves with only your device; the others can keep
talking. The [three-person test](../experiments/rtc-audio/README.md#verify-three-person-voice-rooms)
uses three Linux clients on the same MatrixRTC LiveKit service.
Room permissions must allow publishing call membership and, for the first
participant, opening the voice slot if it is not already open.

Right-click someone in the call (their row under the voice room, their tile
on the stage, or their name in the chat) for Discord's call entries in their
menu, in a voice room or a DM call. **User Volume** changes how loud they
sound to you for this call, from **0%** (silent for you) to **200%**; ctrl-click
the slider for **100%**, or move it with Left and Right. **Mute** silences them for you
only, and unticking it gives back the volume they had. **Disable Video**
stops receiving their camera until you untick it. Other listeners keep their
own mixes and video.

## Calls on Windows

**New, and not tried on a real Windows computer yet.** The Windows client has the same
calls as Linux, built on the same code. The build GitHub makes with Microsoft's tools
has made calls under Wine, which runs Windows programs on Linux but has its own sound,
cameras and screen capture, so Windows itself may still behave differently.

- **Worked under Wine**, on test servers of our own: a voice channel with the Linux
  client and Chromium, and DMs with Linux and with Element Web, also where each side
  has a call server of its own. Ringing, answering, declining, mute, deafen, sharing the
  whole screen, drawing on it, watching others' cameras and screens, the colour game and
  push to talk all worked, and sound came back after the call server stopped for a while.
- **Not tried anywhere:** turning on a camera, and sound with a share.
- **Sharing a single window** sent a black picture under Wine, which can't read another
  program's window. Windows has its own way of capturing one, untried so far.

What's different on Windows:

- **Microphone and speakers** go through WASAPI, Windows' own sound system.
- **Cameras** are listed on the Voice & Video page and opened through Media
  Foundation.
- **Screen sharing:** Windows has no picker of its own, so the **Go Live** sheet
  lists your screens and windows to choose from. If the window you chose closes first,
  choose again: Yapwing doesn't share the whole screen in its place.
- **Sound with a share:** one app's, or **Entire system**, which leaves Yapwing's
  own sound out. It needs Windows 10 version 2004 or later.
- **Push to talk** and the mute and deafen keys work in any app. Yapwing looks only
  at the keys you chose, and the app in front still gets them.

Video is always encoded on the processor. An incoming call rings, shows its card
and flashes the taskbar button, but there are no desktop notifications on Windows
yet.

Only builds made with Microsoft's toolchain have calls, such as
[the ones GitHub makes](getting-started.md#windows).

## Calls in the browser

**New.** The browser client has the same call screens and the same call code as Linux,
with LiveKit's own library for browsers underneath.

It has been tried only on test servers of our own, with pretend cameras and microphones:

- **In Chromium:** voice channels, DMs and group DMs with the Linux client and with other
  browsers, and DMs with Element Web, also where each side's homeserver has a call server
  of its own. Voice, cameras, screen sharing with sound, drawing on a share, the colour
  game and push to talk worked, and calls came back after the network was cut.
- **In Firefox:** the same kinds of calls, with voice, cameras and watching shares. Sharing
  Firefox's own screen, drawing and the game weren't tried there.
- **With the Android client:** one call each way in a DM, with Chromium and an older
  preview build in an emulator. They connected and cameras showed both ways; the emulator
  had no sound to check. The phone didn't ring when the browser called, nor when the Linux
  client did, so there the call was joined from the DM.
- **Not tried:** Safari, phones' browsers, real microphones and cameras, and a public
  homeserver.

Calls need a secure (`https`) address, or `localhost`, and a browser that can encrypt
call media: a current Chrome, Edge, Firefox or Safari. Your browser asks before the
microphone or camera is used for the first time, and lists devices by name after that.

What's different in a browser:

- **Sharing a screen** opens your browser's own picker, every time. For sound, choose
  **What you share** under **Audio** in the Go Live sheet and tick the sound box in the
  picker. Browsers offer it for a tab, and some for a whole screen. Phones' browsers
  mostly can't share a screen.
- **Push to talk** works while the Yapwing tab is in front. A browser doesn't hear keys
  meant for other windows.
- Echo cancellation, noise suppression and gain control are the browser's. There's no
  **Strong** noise suppression, and no noise suppression for other people's voices.
- Streams can't pop out into windows of their own.
- An incoming call rings once you've clicked somewhere in the page, as browsers keep a
  page silent until then. With notifications allowed, it also shows one while the tab is
  in the background. It can't ring with Yapwing closed.
- Firefox downloads its H.264 decoder by itself soon after it's installed. Until then it
  can't show video from a computer that encodes on its graphics card.
- Large video uses more of your processor than on Linux, because the browser client
  draws its window without the graphics card.

## Push to talk

Check the box beside **Join voice** or choose **Push to Talk** under
**Input mode** on the Voice & Video page; it applies to voice
rooms and DM calls alike. Hold the key the Voice Connected panel names to send
your voice. **Record Keybind** takes the next key you press (with Ctrl,
Shift, Alt or Super held, or a modifier such as Right Ctrl on its own);
**Default** goes back to Right Ctrl. Your microphone closes after the
**release delay** (100 ms unless you change it), so the end of a word isn't
cut off; you still hear the room. **Mute** and **Deafen** override the key,
and after either you press it again to talk. The input mode, key and delay
are saved with the other Voice & Video settings.

While push-to-talk is on, the key also works when another application has
focus, and so do **Toggle mute, in any app** and **Toggle deafen, in any
app** once you record them on the Keybinds page (they start unset; before a
call they mute or deafen the call to come, as the user panel's buttons do):

- **X11:** hold your key (**Right Ctrl** unless you recorded another).
  Yapwing only listens (XInput2 raw key events), so the focused
  application still gets the key too. A toggle fires only with exactly its
  modifiers held.
- **Wayland:** turning push-to-talk on asks your desktop to bind **Push to
  talk** (your recorded key suggested, else Pause); recording a toggle asks
  for that one, with your combination suggested. Change or clear them in
  that dialog (on KDE, *Global Shortcuts Requested*; later under System
  Settings › Shortcuts). It needs the GlobalShortcuts portal (KDE Plasma
  5.27 or later, GNOME 48 or later). The installed package names itself
  to the portal as `io.github.koalexbear.Untethered`, so the dialog says
  Yapwing and later launches reuse your keys without asking again; a run
  from the checkout has no installed desktop file, and the desktop names the
  app after whatever launched it. The desktop keeps a bound key to
  itself: it no longer reaches the focused application, so choose one you
  don't type with. A modifier on its own, such as Right Ctrl, can't hold
  the microphone open there, because KDE fires those shortcuts on release.
- Your key (**Right Ctrl** by default) always works while Yapwing is
  focused, and so do the toggles while no desktop-wide listener runs.
  Without a desktop-wide key (no portal, or you cancel the dialog),
  switching applications closes your microphone. On Wayland the desktop
  keeps the key you first confirmed; change it in its shortcut settings.

`UNTETHERED_GLOBAL_SHORTCUTS=0` keeps only the in-window keys.
`UNTETHERED_PTT_KEY` sets the push-to-talk key while none is recorded on the
page, written as the desktop shortcut format writes it (`Pause`, `F9`,
`CTRL+grave`); recorded keys are saved in that format too. On X11
it accepts modifier keys, Pause, Scroll_Lock, Insert, Menu, F1 to F35 and
single characters.

## Screen sharing and camera details

In the Voice Connected panel, click **Screen** (**Share screen**), choose the
settings in **Go Live** and pick a screen or a window in your desktop's
chooser. Participants who watch see it live; **Open call view** puts it on
the stage. Shares keep their source size up to the chosen resolution (720p,
1080p, or Source up to 2560×1440) and send at the chosen frame rate, with a
bitrate cap for each pair (1080p at 30 fps: 2.5 Mbps, the default; 720p at
15 fps: 1 Mbps; Source at 60 fps: 6 Mbps); the pointer is included when the
portal offers it. The desktop is asked to remember the choice
(`PersistMode::ExplicitlyRevoked`), which is what **Share last selection** uses. Cameras send 1280×720 at up to 30 fps (1.7 Mbps cap), in three
simulcast layers (320×180, 640×360 and 1280×720, all at 30 fps). A 1600×900
test window arrived at 1600×928 and 30 fps on both receivers
([measurements](../experiments/rtc-audio/README.md#verify-portal-window-sharing)).
You can browse another channel and use **Stop sharing** there without
leaving voice. Capture requires a ScreenCast portal backend, PipeWire and
GStreamer (`gst-launch-1.0`, `pipewiresrc`, and the base video plugins).
The share carries screen pixels; microphones remain separate encrypted tracks.

When sharing a **window**, resizing it or entering fullscreen keeps the same
share. The new shape is fitted into the stream's original frame, with borders
if needed. Minimizing is not a pause control: on KDE, a shared Firefox
window can still send updates while minimized. Viewers don't have to rejoin
when you restore it. Firefox Split View shows both panes; detaching a tab
leaves the share on the original window. KDE also includes attached popup
menus, but a separate browser window opened over the shared one stays out.

The **Camera** button (**Start camera**) uses the Linux Camera portal and the camera selected on the
**Voice & Video** page (system default initially). Other participants see a **Camera** tile with your name.
**Stop camera** releases capture and removes the tile while voice continues.
Camera and window sharing have independent controls and encrypted tracks.

Incoming video appears in a grid in the voice room. Click any tile to
enlarge it; the other feeds stay live as thumbnails. Click a thumbnail to
switch focus, or **Back to grid** to see everyone at equal size. Your choice
only changes your view. If the focused feed ends, the grid returns automatically.

Each tile receives the camera layer its size needs: the focused tile
1280×720, a grid of up to six 640×360, thumbnails, larger grids and the
sidebar's call preview 320×180. Video you can't see is paused at the SFU and costs no
bandwidth: the stage collapsed with the preview hidden, tiles scrolled out of
the thumbnail strip or grid, the media viewer open, or the window closed to the
tray. It comes back within a second when shown again. Senders stop encoding
layers nobody watches.
