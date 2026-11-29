# Untethered

Untethered is written in Rust using Iced. Its Matrix engine is
[matrix-rust-sdk](https://github.com/matrix-org/matrix-rust-sdk), in process on
the desktop and in a Web Worker in the browser.

See the [Discord-parity roadmap and milestone checks](ROADMAP.md).

## Desktop

Try the native Discord-style frontend from the checkout:

```sh
bash scripts/rust-client.sh       # Linux x86-64, current Rust toolchain and system GUI libraries
```

On x64 Windows with Rust and the MSVC build tools: `.\scripts\rust-client.ps1`.
Both launchers store this client's session in `.dev/rust-profile`. Set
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
VM. [`scripts/qa_windows_updates.ps1`](scripts/qa_windows_updates.ps1) checks
two signed releases, payload tampering, and preservation of a signed-in device
on a native Windows desktop with App Installer.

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
[migration notes](rust-client/docs/matrix-sdk-migration.md).

The Linux launcher tries wgpu first and falls back to tiny-skia. To compare
renderers with the default development profile, close the client between runs
and test scrolling and typing in the same room with the same amount of history.

```sh
ICED_BACKEND=tiny-skia bash scripts/rust-client.sh
ICED_BACKEND=wgpu bash scripts/rust-client.sh
```

In Code OSS, **Ctrl+Shift+B** builds the Rust binary; **Terminal → Run Task →
untethered: Run** launches the desktop app.

The first launch opens a **local preview**: try the space rail, direct messages,
channel switching, the member list and copy buttons in the channel header, or the
composer (Enter sends, Shift+Enter adds a line). Preview messages are never sent and disappear when you quit. Choose
**Sign in to Matrix** for live rooms. Enter a homeserver such as `matrix.org`;
the client adds `https://`. This prototype supports password login and verification
with the account’s existing recovery key (grouped or compact) or recovery passphrase.
The web verification form supports ordinary keyboard and context-menu paste.
Single sign-on and emoji comparison (SAS) are desktop-only for now. Messages
show the formatting Element sends: bold, italic, strikethrough, inline code,
code blocks (hover one for **Copy**), quotes, lists, links, headings and
spoilers, which stay hidden until clicked. Plain messages from bots and
bridges get the same Markdown and Discord-style `||spoilers||`; raw HTML in
them stays text ([checked against Element](scripts/rich-text.md)). Profile
pictures and server icons load from the homeserver, cropped to circles;
anyone without one shows their initials.

**Discord-style layout:** Hover a message to show its toolbar: **Add Reaction**,
**Reply**, **Edit** (your own text messages) and **Report Message** (other
people’s). Header icons open notification settings, posting permissions, the
member list and room search; hover any icon for its name. Click the space name
at the top of the channel list for **Server Settings**, **Invite People**,
**Create Channel**, **Edit Server Profile** and **Notification Settings**, or use **+** beside a
channel category. **+** at
the bottom of the server rail creates a space. Click the gear at the bottom
left for **User Settings** (see User Settings below), or your name for your
status (see Presence). Escape closes menus, dialogs and settings. Category headers collapse; a collapsed category still lists unread
and selected channels.

**Channel order:** a space's channel list shows its own channels under **Text
Channels** and **Voice Channels**, then a category for each space it lists,
each sorted the way Element's space view sorts them: by each `m.space.child`
edge's `order`, then by when it was added. Where you may manage the space's
channels (send `m.space.child` at its power levels, as Discord's Manage
Channels), drag a channel to reorder it, onto another category to move it
there, or a category by its heading; a line shows where it lands and Escape
cancels. Only the moved channel gets a new `order` where its neighbours leave
room, so Element and other clients show the same order
([live test](scripts/qa_channel_order.py)).

**Server rail:** servers line up in the rail in the order Element's space
panel shows them: by each space's `org.matrix.msc3230.space_order` (MSC3230),
then by room ID; a subspace has its own place there too. Drag a server to
move it; a line shows where it lands and Escape cancels. Only the moved server
gets a new order where its neighbours leave room (servers without one ahead
of it get one too), so Element shows the same order. As on Discord, drop a
server on another to make a folder: click the folder to open or close it
(each device remembers which are open), drop more servers on it (hold one
over a closed folder for a moment and it opens), drag one out to take it out
(a folder left empty goes), and right-click it for **Folder Settings**, its
name and colour. A closed folder adds up its servers' unreads and mentions.
Folders are kept in
your account data (`io.github.koalexbear.untethered.space_folders`), so your
other devices show them; other Matrix apps show the same servers in the same
order, without folders ([live test](scripts/qa_server_rail.py)).

**Quick switcher:** **Ctrl+K**, also while typing a message, opens a search of
your rooms, DMs and spaces: type a few letters, move with the arrow keys and
press **Enter**. Unread rooms come first, mentions before them. Start with `#`
for text channels, `!` for voice channels, `@` for DMs or `*` for spaces.
**Escape** or **Ctrl+K** again closes it.

**Keyboard shortcuts:** as on Discord, **Alt+↓** and **Alt+↑** open the next
and previous channel of the open server's list (text channels, then direct
messages; around at the ends), and **Ctrl+Alt+↓** and **Ctrl+Alt+↑** the next
and previous server in the rail. **Alt+Shift+↓** opens the next unread
channel and **Alt+Shift+↑** the previous one: down the open server's channel
list, then on through the servers below it in the rail and around. Voice
channels are skipped, since opening one joins its call. With **Ctrl** as
well, only channels with mentions count (every unread direct message does).
**Shift+Escape** marks every room of the open server read, as each room's
**Mark as Read** does. **Ctrl+I** opens the mentions inbox, **Ctrl+P** the
pinned messages, **Ctrl+U** the member list and **Ctrl+F** search; **Ctrl+E**
the emoji picker and **Ctrl+Shift+U** the file chooser; **Ctrl+Shift+M** and
**Ctrl+Shift+D** toggle mute and deafen, in a call or before one. **Ctrl+/**
lists every shortcut. They all work while typing a message.

**User Settings → Keybinds** changes them: **Record** takes the next
combination you press (with Ctrl, Alt or Super, unless it's a key that types
nothing, such as F1 to F24), **Reset** goes back to the default and **Clear**
leaves a shortcut without one. A combination another shortcut, push to talk
or Copy and Paste already has is refused, naming which. Changes apply at once
and are kept on this computer (`keybinds.json` in the profile directory, the
browser's storage on the web), as keyboards differ. The page also has push to
talk's key and **Toggle mute, in any app** and **Toggle deafen, in any app**,
which work while another application has focus; they start unset, as on
Discord (see push-to-talk below for how the desktop takes them).
[Live test on KWin](scripts/qa_keybinds.py).

**Where you were:** a room you leave scrolled up into its history opens at
the same message when you come back, also after restarting Untethered; Jump to
present, or scrolling down to the newest messages, makes it open at the newest
again. Each server opens the channel you last had open there, and Untethered
starts in the room it closed on. This is remembered on each device.

**Selecting text:** Drag across messages to select their text, as on
Discord: the selection runs on from one paragraph, quote, code block or
message into the next, as many as you pass, and dragging near the top or
bottom of the timeline scrolls it. Double-click for a word (a drag then goes
on by words) or triple-click for the whole paragraph, then press **Ctrl+C**
to copy it: each paragraph's text in order, a line each, with a custom emoji
as its `:shortcode:`, a mention as `@name`, a hidden spoiler as its text and
no "(edited)". Clicking anywhere else clears it, links still open with a
click, and a selection ends cleanly when the message it starts or ends in is
edited or leaves the shown timeline (120 messages).

**Invites:** An invite to a room appears under **Invites** at the top of All
Rooms, a DM invite at the top of Direct Messages, and a space invite in the
server rail, each marked like a mention until you answer. Click one for its
card, with who invited you: **Accept** joins and opens it (a DM stays a DM),
**Decline** turns it down.

**Joining by link:** Matrix links (`matrix.to` and `matrix:`) and room
addresses like `#room:example.org` open in Untethered, never the browser. A
room you're in opens, at the linked message if there is one; any other shows
its picture, name, topic and member count with **Join**, which joins and
opens it. To use a link someone gave you, click **+** at the bottom of the
server rail and paste it under **Have an invite already?**, then **Join a
Server**.

**Explore:** the compass under the server rail's **+** lists the public
spaces and rooms your homeserver publishes in its room directory, with
their picture, topic and member count. Type to search them; **Spaces** and
**Rooms** in the sidebar narrow the list. Click one for its preview with
**Join**, and **Back** for the list again; a space or room you're in opens
instead. In a space, channels you haven't joined yet are listed after the
ones you have, their icons dimmed: click one for its preview, and **Join**
opens it in the space. Unlike on Discord, joining a space doesn't join all
its channels: homeservers limit how fast an account joins rooms.

**Direct messages and blocking:** in Direct Messages, the **+** beside the
heading opens **New Message**. Type a name to search your homeserver's user
directory, or a full Matrix ID like `@alex:example.org`, and pick one person
for a DM or up to nine for a group DM. Both are encrypted, and other Matrix
apps list them as DMs. To block someone, right-click their name or open their
profile and choose **Block**: their messages, invites and calls stay away,
here and in other Matrix apps, and they aren't told. Unblock them under
**User Settings → Privacy → Blocked people**.

**Right-click menus:** Right-click a message for everything its toolbar does
plus **Copy Text**, **Copy Message Link** (a matrix.to link) and **Mark
Unread** (Matrix receipts can't move back, so this marks the room unread).
Right-click a person (their picture or name on a message, or a member-list
entry) for **Profile** (their member card), **Mention**, **Message** (when
you already have a DM with them), **Copy User ID**, and **Kick…** / **Ban…**
when your power level allows; those open the member card, where you can add
a reason. Right-click a channel or DM in the sidebar for **Mark as Read**,
**Notification Settings**, **Copy Link** and **Leave**, which asks first.
Shift+F10 or the Menu key opens the menu for whatever is under the pointer,
or the newest message; arrow keys and Enter choose, Escape or a click
elsewhere closes it.

**Forward:** Hover a message and click **Forward**, or right-click it, to
send it on to up to five channels or DMs at once: find them in **Forward
To**, add a message of your own if you like, and **Send**. Matrix has no
"forwarded" label, so it arrives as an ordinary message from you, as when
Element forwards. A file is sent with the same encrypted copy and key, not
uploaded again, and nobody it mentions is notified again. Forwarding from an
encrypted room to one that isn't says first that its server can read it.

**Polls:** Click **+** beside the composer and **Create Poll**: ask a
question with two to twenty answers, choose whether people may pick several,
and whether the results stay hidden until you end it. A poll shows as a card
in the timeline; click an answer to vote, click another to change your vote,
or **Remove vote**. Once you've voted you see how the votes stand, with a
bar and percentage per answer, unless the poll keeps its results for the
end. Its creator ends it from the card or its right-click menu (**End Poll
Now…**), and then everyone sees the final results. Polls are Element's
(MSC3381, sent under its `org.matrix.msc3381.poll.*` names), so polls and
votes go both ways between Untethered and Element.

**Voice messages:** On Linux, Windows and Chromium, while the composer is empty, a microphone
takes the Send button's place, as in Element. Click it to record: a red dot,
a timer and live levels take the composer's place; **Escape** or **×** throws
the recording away, and **Enter** or **Send** sends it. It goes out as Element
sends one (MSC3245): Ogg Opus, 48 kHz mono at 24 kbit/s, with its length and a
100-bar waveform, encrypted in encrypted rooms, so Element shows it as a voice
message that plays. Chromium asks for microphone permission and packages the
recorded Opus audio as Ogg without re-encoding it. Linux records from the input device chosen in the voice
settings (or the system default) through PulseAudio (PipeWire's pulse server
works) and GStreamer: `gst-plugins-base` for Opus and Ogg, `gst-plugins-good`
for the microphone. The microphone hides where you can't post, and it's off
during a call, which has the microphone (and would hear the message too); a
call joined mid-recording doesn't stop it. A recording stops at 15 minutes,
ready to send. Received voice messages show their waveform as the seek bar,
and their length before they play. The Windows build records the default
microphone through WASAPI and encodes mono Ogg Opus. Its encrypted send,
cancel and Element playback have been checked under Wine; capture on a
native Windows device remains unverified (`scripts/qa_windows_voice_messages.py`).
Tests: [`scripts/qa_voice_messages.py`](scripts/qa_voice_messages.py) (Linux)
and [`scripts/qa_web_voice_messages.py`](scripts/qa_web_voice_messages.py) (Chromium).

**Custom emoji and stickers:** A space's image packs serve all its
channels, as a Discord server's emoji do; a room's own packs and your own
pack work there too. They show in the emoji picker (by pack), in `:`
autocomplete (before Unicode's), in the reaction picker, and as pictures in
messages and reaction chips. A custom emoji you send goes out as Cinny and
FluffyChat send one: its picture in the message's HTML, its `:shortcode:`
in the plain text, so a client without image packs shows the shortcode.
The sticker button beside the emoji button sends a pack's stickers. Tick
**Use everywhere** on a pack's header to use a room's pack in every room.
Packs are read under the spec's names (`m.room.image_pack`,
`m.image_pack.rooms`) and the unstable ones Cinny writes (`im.ponies.*`);
"Use everywhere" is saved under both. A space's pack, and a channel's own,
are made and edited in its Server Settings (below). Your own pack is on User
Settings → **Emoji**: upload, rename, choose emoji, sticker or both, and
delete, as for a server's. Matrix's spec has no personal packs, so it's kept
as Cinny keeps one (`im.ponies.user_emotes` in your account data): Cinny,
FluffyChat and Nheko show it, Element doesn't, as the page says. Animated
custom emoji play on the desktop and pause off screen
([live test](scripts/qa_emotes.py)).

**Names:** as on Discord, you can have a nickname in each server: click the
space name and **Edit Server Profile**, or right-click your own name in one
of its channels, or open your profile card there. Matrix has no per-space
names, so Untethered sets the nickname as your name in each room of the space
(your `m.room.member` event in the space, its subspaces and channels). Element
and other clients then show it in those rooms only, and your global name
everywhere else. A channel you join later takes the nickname while it still
shows your global name; **Reset Nickname** puts the global name back in every
room of the space. In place of Discord's role colours, names carry a small
**OWNER**, **ADMIN** or **MOD** badge and colour from the room's power levels:
the creators of a version 12 room, 100 and 50, as Element names them, and
only above what every member has. They show in the timeline, reply quotes,
the member list and profile cards ([live test](scripts/qa_names.py)).

**Profile customization:** Edit Server Profile also sets a **server
picture**, Matrix's per-room member avatar, the same way: uploaded once and
set in your member event in each room of the space, so Element shows it there
only; channels joined later take it, and **Reset Picture** puts your profile
picture back. It shows next to your messages, on your card, in calls and the
voice roster there. In User Settings → **My Account**, your profile card can
have a **banner**, an **About Me** and an **accent colour** (a strip and the
card's border when there's no banner). They are extended profile fields
(Matrix 1.16) under Untethered's own names
(`io.github.koalexbear.untethered.banner`, `.bio`, `.accent`; the spec names
none for them), so only Untethered shows them, as the page says; anyone's
load when their card opens. Where the homeserver's `m.profile_fields`
capability doesn't allow them, the editors are hidden. Animated GIF and WebP
pictures and banners play on the desktop ([live test](scripts/qa_profiles.py)).

**Server settings:** click the space name and **Server Settings**. Discord's
layout: **Overview** has the space's name, topic and icon (`m.room.name`,
`m.room.topic`, `m.room.avatar`, which every client shows) and a banner,
which Matrix has no event for: Untethered keeps it in its own state event
(`io.github.koalexbear.untethered.banner`) and shows it over the channel
list, and the page says other clients don't show it. **Channels** renames
channels and sets their topics; their order is the drag in the channel list.
Each channel's card counts its own emoji and opens them (**Edit Emoji**, or
**View Emoji** without permission): a pack in that room, offered only there,
edited like the server's below.
**Emoji** lists the space's image packs: **Upload Emoji** and **Upload
Sticker** add a PNG, JPEG, GIF or WebP (up to 1 MiB) under its file name,
click a shortcode to rename it, choose what each one is offered as (emoji,
sticker or both), or delete it; a space without a pack gets **Create Emoji
Pack**. Each change reads the pack from the homeserver and writes it back
with only that image changed, keeping what other clients added, and the
pickers follow once it syncs. Every control asks the room's power levels
first: a member who can't change something sees its value instead, and a
space they can't change at all reads as a page to look at
([live test](scripts/qa_server_settings.py)).

**Roles:** the **Roles** tab of Server Settings puts Discord's roles on
Matrix power levels, which every client shows and the homeserver enforces.
**Roles** lists Matrix's own Admin (100) and Moderator (50), Member for what
everyone has, and the creators of a version 12 room as Owner, above every
level; **Create Role** names a level between, with a colour. Matrix has no
event for role names, so Untethered keeps them in its own state event on the
space (`io.github.koalexbear.untethered.roles`), says only Untethered shows
them, and colours the badges in the space's rooms with them. **Members**
gives someone a role: their power level in the space and in each of its
rooms you may change, as Matrix keeps power levels per room. **Permissions**
sets the role each action needs: sending messages, reacting, pinning,
deleting others' messages, inviting, kicking, banning, managing the channel
and managing roles. The server's defaults are the space's own levels, and
changing one changes the channels that had it; pick a channel to give it
limits of its own, such as an announcement channel only moderators post in.
A channel that differs says so and is listed under **Channels with their own
permissions**; **Use the Server's Permissions** puts the defaults back.
Where your role can't post, the composer reads as read-only, and where it
can't react, Add Reaction isn't offered (in an encrypted channel reactions
need what posting needs, as the server sees only encrypted events). Each
change is made on the room's current power levels, read just before writing,
so the rest of them stays. Only what the homeserver would accept is offered:
nothing above your own level, no one at or above it, and nothing where you
can't change power levels, which reads as a page to look at
([live test](scripts/qa_roles.py)).

**Audit Log, Bans and Invites:** three more tabs of Server Settings.
**Audit Log** lists what moderators did across the space and its channels:
kicks, bans and unbans with their reasons, invites and revoked invites, role
and permission changes (named as the Roles tab names them), name, topic,
icon and banner changes, channels added and removed, and address and join
rule changes, each with who did it, to whom, where and when. Filter it by
user and by action as on Discord; **Load Older Entries** reads further back.
It's read from the rooms' history (their state events, which aren't
encrypted), so actions taken in Element show too; Matrix shares that history
with every member, so the tab is everyone's to read, as it says. **Bans**
lists who is banned anywhere in the server, why and by whom; **Unban** lifts
the ban in every room your role allows. **Invites** shows the space's
addresses and its `matrix.to` link with **Copy**, and pending invites with
who sent them. Matrix has no invite links that expire or run out, so none
are offered: a moderator adds an address on their homeserver (it goes into
the room directory and `m.room.canonical_alias`), makes one the main
address, or removes it, which is how a link stops working. **Revoke**
withdraws an invite by kicking the invited user, as Element does. Unban,
Revoke and the address controls follow the rooms' power levels; without
them the tabs read as pages to look at
([live test](scripts/qa_moderation_log.py)).

**Replies:** Hover a message, click **Reply**, type your response, and send.
The bar above the composer shows who you’re replying to; its **×** (Cancel
reply) keeps your text. Click the quoted line above a reply to jump to the
exact Matrix event. If it
is outside the loaded timeline, Untethered loads that part of the room’s
history from the homeserver. **Preceding messages** shows what led up to it, and
**Back to latest** returns to the conversation.

**History:** Older messages load from the homeserver as you scroll up, a
screen before you reach the top, and keep loading while you stay at the top;
a room opens with at least a screenful. **Page Up** and **Page Down** scroll
the messages, also while you type. Once you're a screen or more above the
newest message, a **You're viewing older messages** bar appears above the
composer: click anywhere on it to jump to the present. Scrolled up, the
messages you're reading stay where they are as new ones arrive below them;
at the newest message, new ones show as they arrive.

**Upgraded rooms:** A room upgraded in Element (or any client) stays one
channel, like a Discord channel's single history. Once you've joined the new
room, the old one leaves the rail, channel lists, DMs, unread counts, the tray
badge and `#` suggestions, and a space that lists the old room shows the new
one. Scrolling back past the new room's first message continues into the old
room's history below a **Room upgraded on …** divider, through any number of
upgrades. Messages from before an upgrade are read-only: you can copy them,
copy their link and see their reactions, but you reply, react and edit in the
current room, where new messages go. Search, reply quotes and Matrix links
that point into the old room open it in the merged channel. If you weren't a
member of the old room, the divider says older history isn't available. Until
you join the new room, the old room stays in the list, read-only, with
**Join the new room** above the composer.

**User Settings:** the gear at the bottom left opens Discord's settings
sidebar. **My Account** has your profile, the call server check and the
system tray. **Privacy** has read receipts, typing indicators, the link
preview default, background search indexing and blocked people.
**Appearance** has the theme, Discord's four: **Light**, **Ash** (a greyer
dark), **Dark** (the default) and **Onyx** (near-black), applied at once and
Iced's own sliders, switches and lists with it; **Cozy** or **Compact**
message display (Compact puts each message on one line after its time and
its author's name, without pictures) and the chat font size, 12 to 24 px.
**Voice & Video** is below.
**Notifications** has desktop notifications, the default for group rooms
(**All messages** or **Only @mentions and keywords**), keywords, the sounds
and a link to Do Not Disturb in your status. **Keybinds** has push to talk's
key, which you can record there too, and every other shortcut to record,
reset or clear (see Keyboard shortcuts above). Each setting is kept by who
needs it: the theme, the font size, desktop notifications, sounds,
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
devices](scripts/qa_settings.py); [themes](scripts/qa_themes.py), which also
proves a build draws Dark pixel for pixel as another (`--compare`).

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
window doesn’t also show a popup.

**Space alerts:** Select a space from the rail, click its name at the top of
the channel list, choose **Notification Settings**, and pick **All messages**
or **Mute ordinary**. The setting applies to joined
channels, including channels in nested spaces. An explicit room setting
takes priority. **Inherit** removes the space preference; the nearest
configured parent applies, or your account defaults if there is none.
For a shared room with equally close space settings, mute wins. Direct
mentions still follow your Matrix mention rule, and Do Not Disturb still
wins. Untethered updates the underlying Matrix push rules as it syncs
changes to space membership. [Linux and browser tests](scripts/room-alerts.md#verify-space-alerts).

**Do Not Disturb:** Click your name at the bottom left and choose **Do Not
Disturb** (**User Settings → Notifications** links there too; the tray menu has
it as well). It silences message notifications across your Matrix account,
including direct mentions. Messages still arrive, and the mentions inbox still
updates. On Linux you can answer or decline an incoming call without a
ringtone or a desktop notification.
Choose **Online** on either Linux or web to restore the existing room
settings. [Cross-device and call tests](scripts/room-alerts.md#verify-account-wide-do-not-disturb).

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
on screen every 40 ([live test](scripts/qa_presence.py)).

**System tray:** On Linux and Windows Untethered keeps an icon in the system
tray: a chat bubble with a red dot for mentions (every unread direct message
counts, as on the server rail) or a white dot for other unread messages, and a
green dot at the bottom during a call or while one rings (grey while you're
muted or deafened). Hover it for the counts and the call; click it to open the
window. Its menu has **Open Untethered**, **Mute**, **Deafen**, **Do Not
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
[Live test on KWin and Plasma](scripts/tray.md).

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
its own. [Live test on KWin](scripts/qa_sounds.py).

**Mentions inbox:** Choose **Mentions** in the sidebar to see messages that
address your Matrix ID across joined rooms. Select an entry to open that
exact message in context. The inbox uses history readable on this device,
including encrypted messages, and survives restart. It updates while open;
a room-wide ping or a message that only spells out your ID is not a direct
mention. [Verified on Linux desktop and Chromium](scripts/mentions-inbox.md).

**Read state:** Reading the bottom of a focused conversation clears its
unread badge across your devices. A hidden browser tab, search results, or
a timeline scrolled up into history won’t do that. The **New messages**
divider shows where new messages begin when the read marker is loaded.
Use **Mark unread** below the composer to leave a reminder; it stays until
you choose **Mark read**, even after restart.

Read receipts are private by default. To let other room members see your
future reads, turn on **User Settings → Privacy → Send read receipts**; turn it
off to stop sharing. Other people’s public receipts
appear as **Seen by** beneath the message. [Linux, Chromium and Element
test](scripts/read-state.md).

**Report a message:** Hover someone else’s message, click **Report Message**, enter
a reason, and choose **Submit report**. The report goes to your homeserver
administrator. In an encrypted room, the administrator can read your reason;
Untethered does not attach the decrypted message or post the reason to the room.
[Verified on Linux desktop and in Chromium](scripts/room-permissions.md#verify-message-reports).

**Room posting permissions:** Click the shield (**Posting Permissions**) in the
room header to see
the levels required for plain and encrypted messages. If your role allows it,
choose **Make read-only** to stop ordinary members from posting. Members with
sufficient power can still post announcements. **Restore posting** brings
back the previous posting levels, including inherited defaults, and keeps
rules another administrator changed in the meantime.

**Room membership:** Open the member list from the room header, find the member
by name or Matrix ID,
and select their row. **Kick** removes a joined member. They cannot post while
out, but can rejoin a public room without an invitation. **Ban** also prevents
rejoining. Either action accepts an optional reason. To readmit a banned
member, select their **Banned** row and choose
**Unban**. In an invite-only room, choose **Invite** separately. Their status
changes to **Joined** when they accept. Membership controls use your room role
and the selected account’s full Matrix ID.

**Search:** Click the **Search** box in the room header, type what you're
looking for and press Enter. Choose where at the top: the channel, its server
(when you're in a space; the default there) or **All rooms**. As on Discord,
filters narrow it down: `from:name` (part of a name or a Matrix ID),
`in:channel`, `has:file` (or `image`, `video`, `sound`, `link`), and
`before:` or `after:` a date like `2026-11-20`; `from:mira has:file` finds
Mira's attachments without any words. Unencrypted rooms are searched on the
homeserver, all of their history, also what this device never loaded; it
can't search by date, so `before:` and `after:` filter what it returns, and
when it has more matches than Untethered reads, the results say `before:`
may have missed older ones.
Encrypted rooms are searched on this device, with edits applied, as far back
as their history is loaded (including the older rooms of an upgraded room).
Untethered loads it in the background: **Index encrypted rooms in the
background**, on by default in the search panel and **User Settings →
Privacy**, slowly pages each encrypted
room's history onto this device, the rooms you search first and then the most
recently active, a few pages at a time with pauses. It waits while you scroll
or a call runs, slows down when the homeserver pushes back (a 429), stops at
the start of each room's history or at **back to** (all history, or a year,
six months, three months or a month), and goes on where it stopped after a
restart (or a reload in the browser); switched off, it asks the homeserver
nothing ([live test on KWin](scripts/qa_search_index.py),
[in Chromium](scripts/qa_search_index_web.py)). Below the query,
Untethered says which rooms were searched where and how far back (an
encrypted room "from its start" once all of it is here), and an open search
runs again as indexing reaches further. **Load older history** loads more of
the encrypted ones at once and searches again. Open a result to see it in
context, in its room.
**Back to results** keeps your query; **Return to timeline** takes you back to
where you were reading.

**Edits:** Hover one of your sent text messages or replies and click **Edit**.
Press Enter or **save edit** to update it in place; **cancel** or Escape discards
the change. Editing leaves your unsent composer draft alone. An edited reply
keeps its link to the original.

**Mentions, channels and emoji:** In the composer, a reply or an edit, type
`@` to list the room's members, `#` to list channels and `:` plus two letters
of a shortcode (`:tad`) to list emoji. Typing narrows the list; **↑** and **↓**
move, **Tab** or **Enter** inserts, a click inserts that row and **Escape**
closes the list. A finished `:shortcode:` turns into its emoji. A member you
pick is sent as a proper Matrix mention: a pill link in the formatted message
and their ID in `m.mentions`, so Element highlights the message for them and
it lands in their mentions inbox. Typing a name without picking it mentions
nobody. A channel becomes a `matrix.to` room link. The smiley button beside
**Send** opens the emoji picker and inserts at the cursor. [Element
test](scripts/replies-element.md#composer-autocomplete).

**Composer shortcuts and commands:** As on Discord, **↑** in an empty
composer edits your last message in the channel, and **Escape** marks the
channel read once nothing else is open (it first closes menus, pickers and
the autocomplete list, then cancels an edit or a reply) and leaves the
composer focused. Typing `/` at the start of the composer lists the
commands: `/me text` sends an action (`m.emote`), which shows as
"* Name text", as Element shows it; `/shrug text` adds ¯\\\_(ツ)\_/¯ to the
end; `/spoiler text` hides the whole message (`data-mx-spoiler`, with
`||text||` for clients without HTML). Any other text starting with a slash is
sent as written. A message of only emoji, Unicode or custom, up to 27 of
them, shows them larger, and code blocks that name their language
(```` ```rust ````) get syntax colours. There's no spell check yet: Iced's
text editor can't check spelling or mark a word, and the browser build's
editor is drawn on a canvas the browser can't check. Test:
[`scripts/qa_composer_details.py`](scripts/qa_composer_details.py).

**Typing indicators:** While someone else writes in the open room, the line
under the composer reads **Mira is typing…**, **Mira and Jo are typing…**
(up to three names) or **Several people are typing…**, with the names the
timeline uses; it clears when they stop or send. Your own typing shows to
others from the first character of a draft until you send, clear it, switch
rooms or pause for about five seconds. To stop sending it, turn off
**User Settings → Privacy → Send typing indicators**; the setting is saved to
your Matrix account, so it applies on every device running Untethered.
[Element test](scripts/replies-element.md#typing-indicators).

**Link previews:** A message's first two web links show a preview below it,
as Discord's embeds do: the site, the page's title as a link, its
description and its image; a link straight to an image shows the picture.
Your homeserver fetches the pages (its `preview_url`), so the sites never
see you. Right-click a channel for **Show Link Previews** or **Hide Link
Previews**: unencrypted rooms show them unless you turn them off, encrypted
rooms only once you turn them on, because asking tells your homeserver the
link. The switch is stored where Element keeps it, so both clients agree.
**User Settings → Privacy → Show link previews** turns the default for
unencrypted rooms off or on (Element's `org.matrix.preview_urls`).

**Reactions:** Hover a message and click **Add Reaction** (or use the smile
beside its reactions) to choose a quick reaction, search emoji by shortcode,
or enter your own emoji or text. The picker floats under the button that
opened it; a click elsewhere or Escape closes it. Click an existing reaction to add yours;
click a highlighted reaction to remove only yours. Reactions stay on the
same message when its text is edited. In encrypted rooms, Untethered and Element
use standard `m.reaction` events: the reaction key and target ID are visible
to the homeserver, while the message text remains encrypted.

**Files:** Drop files onto a room, or click **+** and **Upload a File**, to stage them, optionally type
a caption for the first attachment, then press **Send** or Enter: the
composer keeps the keyboard through a drop or paste. A local preview strip
shows image thumbnails or file-type cards; use **×** to remove a file. PNG,
JPEG, GIF and WebP previews are static. Oversized or unsupported images still
send as ordinary attachments within the upload limit. Each file is a standard
Matrix media event. Draft attachments stay in their original room when you switch.

**Images in the timeline:** Every image in the loaded history shows as a
picture, nearest the scroll position first: from its thumbnail, or else from
the homeserver's thumbnail of the original (plain rooms) or the original
itself up to 48 MiB (encrypted rooms). A picture keeps its space while it
loads, so the timeline doesn't move when it arrives, and a failed one tries
again on its own before offering **Retry image preview**. Videos show their
thumbnail.

**Media viewer:** Click an image or video in a room to open it over the
window; closing it leaves the timeline where it was. Images load at full size (originals up to 48 MiB); **←** and **→**,
the side arrows or the strip of thumbnails along the bottom step through the
room's images and videos, loading older history past the first. The pictures
either side load ahead, so stepping through screenshots doesn't wait. **Escape**, **×** or a click outside closes it, and
**Download** saves the file. Click a picture to zoom in on that spot (to twice
its size, or to its own pixels if it was shrunk to fit) and again to fit it;
the mouse wheel zooms in and out around the pointer, up to eight times, and a
drag moves a zoomed picture around. Zooming into a picture larger than
2560×1600 loads it sharper, up to 4096 pixels across.
**Galleries:** pictures sent together (one sender, a minute apart at most,
without captions) lay out as a grid under one header, as Discord shows a
message's attachments; each still has its own menu and opens in the viewer.
**Copy Image** puts a picture's original on the clipboard as a PNG, ready to
paste elsewhere: in a message's right-click menu, and as the copy button in the
viewer (desktop only). On Linux, videos play in the viewer through
GStreamer with play/pause (**Space** or a click on the picture), seeking and
mute; common codecs need `gst-plugins-good` and `gst-libav`. The decrypted
copy lives in `$XDG_RUNTIME_DIR` only while the viewer shows it. On Windows
they play with the same controls through Media Foundation, which Windows has
built in (N editions need the Media Feature Pack), with the sound through the
default output; the decrypted copy is read into memory and removed from the
temporary folder as playback starts. So far that's checked under Wine only
(`scripts/qa_windows_video.py`), not on Windows itself. In the browser, the
viewer plays videos in the browser's own player over the picture.
**Animated pictures:** GIFs and animated WebPs play in the timeline, in
galleries and in the viewer, and so do stickers and animated profile pictures
(the homeserver sends animated thumbnails); a picture scrolled out of sight
stops, so it costs nothing until it's back (desktop; the browser shows them
still).
**Playing in the timeline:** on Linux and Windows, a click on a video plays it where it is,
at its poster's size. Its controls lie over its bottom edge, as on Discord:
play/pause, time, a seek bar, mute and open in the viewer. They show while it's
paused and when the pointer moves over it, and hide a moment after the pointer
stops, so the video just plays; a click on the picture pauses it. Audio files
and voice messages get a player card with the same controls. One thing plays at
a time; opening the viewer or another room stops it.
**Sending video:** a video you send goes with its width, height, duration and
a poster frame (its first frame, as a JPEG thumbnail), so other clients such
as Element show a picture before it plays (Linux through GStreamer, Windows
through Media Foundation).
Uploads are sequential, with up to 10 staged files per room and a 64 MiB/file cap
(lower if the homeserver advertises a smaller limit). Click a received file’s
name or its **Download** button to save it. Preview mode simulates a send locally; it never uploads.

If a file is too large, the composer shows its name, size, and the limit
in bytes. Valid files from the same selection stay staged. If none fit,
your caption stays in the composer; choose another file or dismiss the
notice to send just the text. [Linux and Chromium limit tests](scripts/kwin-element.md#verify-plain-rooms-and-upload-limits).

On native Wayland you can drop a URI list or a file-transfer portal offer
from a sandboxed app. Portal files stay bound to the room that received the
drop, even if you navigate away before the desktop portal responds. The app
holds a read-only handle to each selected file while it is staged.

During upload the card shows the transfer percentage and a **Cancel** button.
Cancel stops the active upload and pauses the batch, keeping the files and
caption in the original room. **Retry** resumes the unsent files; files already
confirmed in the room are not sent again. Once an attachment is sending its
room event, it can no longer be cancelled as an upload.

To send a screenshot, copy it and press **Ctrl+V in the message composer**.
An image becomes a removable PNG attachment; plain text is inserted at the cursor.
The image stays local until Send. Linux Wayland reads the focused clipboard
through the app's existing data device; no clipboard watcher or helper daemon is needed.

Received images show an inline thumbnail in the active conversation. The client
uses encrypted Matrix thumbnails when available, or decodes a small original
(up to 4 MiB). Hover an image and click **Download** to save the original. The repeatable
`scripts/test-media-interop.py` test checks actual pixels in an independent browser
device after both login and reload against a disposable Synapse.

The [KWin/Element acceptance test](scripts/kwin-element.md) exercises a real
Dolphin multi-file drag, room switching during upload, and byte-for-byte PNG/PDF
downloads in both directions using the two clients’ visible controls.

**Linux DM calls (experimental):** Open an encrypted direct message with one
other joined user and click the phone icon (**Start Voice Call**). Element rings; when the recipient
accepts, Untethered uses the default microphone and output through `pacat`
(PulseAudio or PipeWire-Pulse). **Disconnect** releases both streams. Calling
needs a verified Matrix device and a homeserver advertising a LiveKit
`livekit_service_url` with OpenID authorization. Source builds need Clang for
the LiveKit SDK. **User Settings → Check call server support** queries the homeserver's
MSC4143 RTC transports; legacy deployments can also advertise in `.well-known`.

With Untethered open, an incoming DM call (from Element or another
Untethered) plays a ringtone and shows a card in the middle of the window,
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
has **Camera**, **Screen**, **Mute**, **Deafen**, **Disconnect** and **Full
Screen**, and each tile's name shows a red muted microphone (and crossed
headphones for a deafened Untethered user). Click a participant tile to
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
[Two-way Linux video test](experiments/rtc-audio/README.md#verify-dm-video).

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
With NVIDIA's encoder that's up to 720p at 30 fps for now: larger, and 60
fps, are encoded in software, which the sheet warns costs a lot of CPU. A
camera uses the graphics card the same way. The connection signal's
popover shows the encoder each video you send runs on (**Screen encoder**,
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
[Live screen-share test and screenshots](experiments/rtc-audio/README.md#verify-the-call-stage).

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
but never Untethered's own: not the call (so nobody hears themselves back),
not ringing and not notification sounds. What you hear doesn't change. It
needs PipeWire: the `untethered-system-audio` helper links each app's
playback to a virtual sink of its own as well as to your speakers, and
records that sink. The sink is internal (your sound settings don't list it)
and goes away, with its links, when the sound or the share stops, the call
ends, or Untethered quits or crashes. Switch between **No audio**, **Entire
system** and an app in **Stream settings** while you stream; Go Live starts
with **Entire system** again if your last stream had it.

![Untethered showing the user's own shared playtest board during a call](experiments/rtc-audio/evidence/own-share-stage.png)

Video calls also work with **Element Web** in either caller direction.
When the other person turns off their camera, Untethered clears their last
frame and shows **No incoming video**. Turning the camera back on restores
the picture without redialing. [Element interoperability test](experiments/rtc-audio/README.md#verify-video-with-element).

If two Linux devices are signed into the same account, both can ring.
Answer or decline on either one: the other stops ringing and shows what
happened in the DM. Only the device that answers opens its microphone.
[Two-device call test](experiments/rtc-audio/README.md#verify-answering-on-another-device).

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
[Voice processing test](experiments/rtc-audio/README.md#verify-voice-processing).

On Linux, choose **List cameras** on the Voice & Video page to list sources
allowed by your desktop Camera portal. Pick a camera before starting video, or
switch while it’s on; the choice is saved by the camera's PipeWire node name.
A live switch updates your preview and the other participant’s picture
without redialing. If the selected camera disappears, your video stops;
choose another camera and press the camera button to resume. **Test Video**
shows the chosen camera on the page without sending it anywhere.
[Camera switching test with Element](experiments/rtc-audio/README.md#verify-live-camera-switching).

During a network interruption, the Voice Connected panel shows **Reconnecting**.
A DM call releases the audio devices; a voice room keeps your microphone and
stops playback. When connectivity returns, encrypted audio resumes on the same
call membership. After a longer outage (16 seconds or more), the homeserver has
already ended your membership. Untethered then rejoins on its own with a new
membership and a new encryption key, for up to five minutes, and doesn't ring
again. A DM rejoins only while the other person is still in the call: when they
hang up, or their client leaves once you have, as Element does, the call ends.
If the other person's connection drops instead, your call waits for them to
rejoin. The [voice-room reconnect test](experiments/rtc-audio/README.md#verify-voice-room-recovery)
covers short outages, a blocked SFU and a rejoin.

If direct media is blocked, both clients can use the TURN relay advertised by
LiveKit. The [relay-only test](experiments/rtc-audio/README.md#verify-turn-only-calls)
verified encrypted audio with either Untethered or Element initiating.
The [two-desktop test](experiments/rtc-audio/README.md#two-native-linux-desktops)
also verified calling in both directions between Linux Untethered clients.
An unanswered invitation times out after 45 seconds without opening either
microphone. A server without a supported call transport shows an error
before anyone is rung.

The [desktop call tests](experiments/rtc-audio/README.md) drive both clients'
actual call controls and measure audio through isolated Linux devices.

**Linux group DM calls (experimental):** In a group DM (a DM with several
people, as **New message** starts), the phone and camera icons start a call
and ring everyone else, in Untethered and in Element: the same card and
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
deafened (you, and other Untethered users: Element doesn't say), a camera
whoever has theirs on, and a red **LIVE** pill whoever shares their screen;
click **LIVE** to watch it on the stage (shares in voice rooms are sent only
to those who watch). Joining never rings the other
members. **Disconnect** leaves with only your device; the others can keep
talking. The [three-person test](experiments/rtc-audio/README.md#verify-three-person-voice-rooms)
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

For **Push-to-talk**, check the box beside **Join voice** or choose **Push to
Talk** under **Input mode** on the Voice & Video page; it applies to voice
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
  Untethered only listens (XInput2 raw key events), so the focused
  application still gets the key too. A toggle fires only with exactly its
  modifiers held.
- **Wayland:** turning push-to-talk on asks your desktop to bind **Push to
  talk** (your recorded key suggested, else Pause); recording a toggle asks
  for that one, with your combination suggested. Change or clear them in
  that dialog (on KDE, *Global Shortcuts Requested*; later under System
  Settings › Shortcuts). It needs the GlobalShortcuts portal (KDE Plasma
  5.27 or later, GNOME 48 or later). The installed package names itself
  to the portal as `io.github.koalexbear.Untethered`, so the dialog says
  Untethered and later launches reuse your keys without asking again; a run
  from the checkout has no installed desktop file, and the desktop names the
  app after whatever launched it. The desktop keeps a bound key to
  itself: it no longer reaches the focused application, so choose one you
  don't type with. A modifier on its own, such as Right Ctrl, can't hold
  the microphone open there, because KDE fires those shortcuts on release.
- Your key (**Right Ctrl** by default) always works while Untethered is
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
([measurements](experiments/rtc-audio/README.md#verify-portal-window-sharing)).
You can browse another channel and use **Stop sharing** there without
leaving voice. Capture requires a ScreenCast portal backend, PipeWire and
GStreamer (`gst-launch-1.0`, `pipewiresrc`, and the base video plugins).
The share carries screen pixels; microphones remain separate encrypted tracks.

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

![Untethered room preview in the Rust frontend](rust-client/docs/preview.png)

## Browser

The browser runs the same Rust view, with the matrix-rust-sdk engine in a Web
Worker. Its Matrix device lives in the browser's IndexedDB, independently of
the desktop profile. Use a modern browser at `localhost` or an HTTPS origin.

Only one tab can use the browser device at once. Another tab waits and connects
automatically when the active tab closes. Keep the site data: that’s where the
device’s encryption keys live. A browser that ran an earlier gomuks build signs
in once more, as on the desktop.

**Browser notifications:** In a room, open **Alerts → Enable browser
notifications** and allow the site in your browser’s prompt. **Mute
ordinary** suppresses routine messages while retaining direct mentions
under the default Matrix mention rule. An open background tab can notify
after decryption, and clicking the notification returns to its room.
If you previously blocked notifications, change the permission in your
browser’s site settings. [Verified in desktop Chromium on Linux](scripts/room-alerts.md#verify-browser-tab-notifications).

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

```sh
rustup target add wasm32-unknown-unknown
# Requires Trunk and wasm-bindgen-cli matching Cargo.lock.
bash scripts/rust-web.sh
python3 -m http.server 8080 --bind 127.0.0.1 --directory rust-client/web/dist
```

Open `http://127.0.0.1:8080`. The engine, room model and Iced view are in
`rust-client/src`. `cargo test --manifest-path rust-client/Cargo.toml` runs the
unit tests; `scripts/qa_matrix_sdk.py` runs the live engine tests against a
disposable Synapse, and its `UNTETHERED_QA_ONLY=web` mode the browser test.

**Performance budgets:** `scripts/qa_performance.py` measures the release
build on a 300-room account (spaces, DMs, encrypted rooms, long histories
with images and reactions, unread mentions) in a private KWin session:
startup to the room list and to the first timeline, cold (the account's
first sync) and warm, memory after the room list loads, after scrolling
1,000 messages back and after opening 20 rooms, and how long each room
takes to open. It fails when a median passes
[`scripts/perf_budgets.json`](scripts/perf_budgets.json). The account is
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
An [in-place upgrade from `0.1.0-2` to `0.1.0-6`](scripts/linux-upgrade.md#recorded-run-2026-11-25)
preserved the device ID and both public keys. The upgraded app decrypted
old and new messages from Element without signing in again.

With paru, the repository can be a PKGBUILD repository: an `[untethered]`
section in `paru.conf` with `Url = https://github.com/koalexbear/untethered.git`
and `GenerateSrcinfo`. The repository commits no `.SRCINFO`, and without
`GenerateSrcinfo` paru keeps the first one it generated, with that build's
version. `paru -Syu` then fetches new commits along with the package
databases and offers the upgrade; `paru -Sya` skips PKGBUILD repositories.
