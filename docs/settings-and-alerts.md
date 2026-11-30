# Settings and notifications

**User Settings:** the gear at the bottom left opens Discord's settings
sidebar. **My Account** has your profile, the call server check and the
system tray. **Privacy** has read receipts, typing indicators, the link
preview default, background search indexing and blocked people.
**Appearance** has the theme, Discord's four: **Light**, **Ash** (a greyer
dark), **Dark** (the default) and **Onyx** (near-black), applied at once and
Iced's own sliders, switches and lists with it; **Cozy** or **Compact**
message display (Compact puts each message on one line after its time and
its author's name, without pictures); read receipts as **Seen by** text (the
default) or as Element's **Profile pictures** (see [read
receipts](messaging.md)); and the chat font size, 12 to 24 px.
For **Voice & Video**, see [calls and audio devices](calls.md#devices-and-call-quality).
**Notifications** has desktop notifications, the default for group rooms
(**All messages** or **Only @mentions and keywords**), keywords, the sounds
and a link to Do Not Disturb in your status. **Keybinds** has push to talk's
key, which you can record there too, and every other shortcut to record,
reset or clear (see [navigation shortcuts](rooms-and-spaces.md#find-your-way-around)). Each setting is kept by who
needs it: the theme, the font size, the read receipt style, desktop notifications, sounds,
shortcuts, push to talk and background indexing on this device (the profile
directory, or the browser's storage on the web; the theme suits a screen
and a room, and it shows before you sign in);
Compact, read receipts and typing indicators in your account
(`io.github.koalexbear.untethered.*` account data, where values an earlier
Untethered saved as `com.untethered.*` move on first start); the group room
default and keywords in your account's push rules (`.m.rule.message` and
`.m.rule.encrypted`, content rules), and the link preview default where
Element keeps it, so other Matrix apps and devices follow them. Every colour
comes from one palette per theme (`rust-client/src/palette.rs`), by what it's
for; Light keeps text at 4.5:1 or more. The media viewer and the sign-in
card stay dark in every theme. [Live test on KWin, two
devices](../scripts/qa_settings.py); [themes](../scripts/qa_themes.py), which also
proves a build draws Dark pixel for pixel as another (`--compare`).

## Notifications and status

**Linux desktop notifications:** Click the bell (**Notification Settings**) in
the room header. **All
messages** enables ordinary message alerts; **Mute ordinary** quiets them
while higher-priority Matrix rules, such as direct mentions, still apply.
**Account default** removes the room override and follows **User Settings →
Notifications**: all messages or only mentions and keywords in group rooms
(direct messages always notify). A keyword there notifies you as a mention
does, in any room. The settings sync with your Matrix account. **Enable
desktop notifications** turns this device's popups off or on. While Untethered is running, alerts go to the desktop
notification service; the room you’re currently viewing in a focused
window doesn’t also show a popup. Click a Plasma message notification to
open the message in its room, even when the window is closed to the tray.

**Space alerts:** Select a space from the rail, click its name at the top of
the channel list, choose **Notification Settings**, and pick **All messages**
or **Mute ordinary**. The setting applies to joined
channels, including channels in nested spaces. An explicit room setting
takes priority. **Inherit** removes the space preference; the nearest
configured parent applies, or your account defaults if there is none.
For a shared room with equally close space settings, mute wins. Direct
mentions still follow your Matrix mention rule, and Do Not Disturb still
wins. Untethered updates the underlying Matrix push rules as it syncs
changes to space membership. [Linux and browser tests](../scripts/room-alerts.md#verify-space-alerts).

**Do Not Disturb:** Click your name at the bottom left and choose **Do Not
Disturb** (**User Settings → Notifications** links there too; the tray menu has
it as well). It silences message notifications across your Matrix account,
including direct mentions. Messages still arrive, and the mentions inbox still
updates. On Linux you can answer or decline an incoming call without a
ringtone or a desktop notification.
Choose **Online** on either Linux or web to restore the existing room
settings. [Cross-device and call tests](../scripts/room-alerts.md#verify-account-wide-do-not-disturb).

**Presence:** where your homeserver shares presence, a dot on people's
pictures in the member list, Direct Messages, profile cards and the user panel
says who's online (green), idle (amber), on Do Not Disturb (red) or offline
(a grey ring), with their custom status under their name; the member list
puts people under **Online** and **Offline**, as Discord does. Click your name
at the bottom left for your own status: **Online**, **Idle**, **Do Not
Disturb** (the alerts pause above) or **Invisible** (you appear offline,
without your custom status), and **Set Custom Status**. Online turns Idle
after five minutes without input in the window, and back on your next input.
Your status and custom status follow you to your other devices. Matrix has
no Do Not Disturb, so other apps show you as online then. Many large
homeservers, matrix.org among them, turn presence off: Untethered notices,
shows no dots and offers only Do Not Disturb. Sliding sync carries no
presence, so Untethered publishes yours every 20 seconds and reads the people
on screen every 40 ([live test](../scripts/qa_presence.py)).

## Tray and sounds

**System tray:** On Linux and Windows Untethered keeps an icon in the system
tray: a chat bubble with a red dot for mentions (every unread direct message
counts, as on the server rail) or a white dot for other unread messages, and a
green dot at the bottom during a call or while one rings (grey while you're
muted or deafened). Hover it for the counts and the call; click it to bring
the window to the front where it is, also when it's minimised or on another
virtual desktop. Closed to the tray, the window opens again at its last size
(and on X11 and Windows where it was; on Wayland the desktop places it). On
Wayland an app may bring its window forward only with an activation token
from the click, which KDE Plasma's panel sends; with panels that don't send
one, the window opens anew in front instead. Its menu has **Open Untethered**, **Mute**, **Deafen**, **Do Not
Disturb** and **Quit Untethered**, plus **Answer** and **Decline** while a call
rings. Closing the window keeps Untethered running in the tray, as on Discord,
so sync, notifications, ringing and calls carry on; **Quit** leaves any call
and exits. **User Settings → System tray** has the two switches: **Close to
tray** (on by default) and **Start at sign-in** (off by default), which adds an
XDG autostart entry (`~/.config/autostart/io.github.koalexbear.Untethered.desktop`)
or a Windows Run key entry that starts Untethered in the tray. Close to tray is
kept in the profile directory (`desktop.json`); the autostart entry is its own
record. On Linux the icon is a StatusNotifierItem: KDE Plasma and most panels
show it, GNOME needs the AppIndicator extension. On a desktop without a tray,
closing the window quits. Untethered runs once per profile: launching it again
shows the running window instead of starting a second copy, and a start at
sign-in leaves a running one alone. Windows has no calls or notifications yet, so there
the menu's Mute, Deafen and Do Not Disturb stay disabled.
[Live test on KWin and Plasma](../scripts/tray.md).

**Sounds:** On Linux Untethered chimes for a message and, brighter, for a
mention, and plays short tones when you join or leave a call or someone joins
or leaves yours, and when you mute, unmute, deafen or undeafen. The tones are
generated by the client (no sound files) and play on the call's speaker during
a call. A message chimes when your notification settings give it a sound
(direct messages, with Matrix's default rules), a mention always does; neither
does for your own messages, for the room you're reading with the window
focused, or under Do Not Disturb, and a burst of messages chimes once. Call
sounds play under Do Not Disturb too, as on Discord; deafened, you don't hear
people come and go. **User Settings → Notifications → Sounds** has a switch for each (Message,
Mention, Voice join, Voice leave, Mute and unmute, Deafen and undeafen), all on
by default and kept on this computer (`sounds.json` in the profile directory).
Desktop notifications from Untethered no longer ask the desktop for a sound of
its own. [Live test on KWin](../scripts/qa_sounds.py).
