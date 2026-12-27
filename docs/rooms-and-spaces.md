# Rooms, spaces and people

## Find your way around

**Discord-style layout:** Hover a message to show its toolbar: **Add Reaction**,
**Reply**, **Edit** (your own text messages) and **Report Message** (other
people’s). Header icons open notification settings, posting permissions, the
member list and room search; hover any icon for its name. Click the space name
at the top of the channel list for **Server Settings**, **Invite People**,
**Create Channel**, **Edit Server Profile** and **Notification Settings**, or use **+** beside a
channel category. **+** at
the bottom of the server rail creates a space. Click the gear at the bottom
left for [User Settings](settings-and-alerts.md), or your name to change your
status. Escape closes menus, dialogs and settings. Category headers collapse; a collapsed category still lists unread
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
([live test](../scripts/qa_channel_order.py)).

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
order, without folders ([live test](../scripts/qa_server_rail.py)).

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
Discord (see [push to talk](calls.md#push-to-talk) for how the desktop handles them).
[Live test on KWin](../scripts/qa_keybinds.py).

**Where you were:** a room you leave scrolled up into its history opens at
the same message when you come back, also after restarting Yapwing; Jump to
present, or scrolling down to the newest messages, makes it open at the newest
again. Each server opens the channel you last had open there, and Yapwing
starts in the room it closed on. This is remembered on each device.

## Join rooms and start conversations

**Invites:** An invite to a room appears under **Invites** at the top of All
Rooms, a DM invite at the top of Direct Messages, and a space invite in the
server rail, each marked like a mention until you answer. Click one for its
card, with who invited you: **Accept** joins and opens it (a DM stays a DM),
**Decline** turns it down.

**Joining by link:** Matrix links (`matrix.to` and `matrix:`) and room
addresses like `#room:example.org` open in Yapwing, never the browser. A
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

## Profiles and names

**Names:** as on Discord, you can have a nickname in each server: click the
space name and **Edit Server Profile**, or right-click your own name in one
of its channels, or open your profile card there. Matrix has no per-space
names, so Yapwing sets the nickname as your name in each room of the space
(your `m.room.member` event in the space, its subspaces and channels). Element
and other clients then show it in those rooms only, and your global name
everywhere else. A channel you join later takes the nickname while it still
shows your global name; **Reset Nickname** puts the global name back in every
room of the space. In place of Discord's role colours, names carry a small
**OWNER**, **ADMIN** or **MOD** badge and colour from the room's power levels:
the creators of a version 12 room, 100 and 50, as Element names them, and
only above what every member has. They show in the timeline, reply quotes,
the member list and profile cards ([live test](../scripts/qa_names.py)).

**Profile customization:** Edit Server Profile also sets a **server
picture**, Matrix's per-room member avatar, the same way: uploaded once and
set in your member event in each room of the space, so Element shows it there
only; channels joined later take it, and **Reset Picture** puts your profile
picture back. It shows next to your messages, on your card, in calls and the
voice roster there. In User Settings → **My Account**, your profile card can
have a **banner**, an **About Me** and an **accent colour** (a strip and the
card's border when there's no banner). They are extended profile fields
(Matrix 1.16) under Yapwing's own names
(`io.github.koalexbear.untethered.banner`, `.bio`, `.accent`; the spec names
none for them), so only Yapwing shows them, as the page says; anyone's
load when their card opens. Where the homeserver's `m.profile_fields`
capability doesn't allow them, the editors are hidden. Animated GIF and WebP
pictures and banners play on the desktop ([live test](../scripts/qa_profiles.py)).

## Manage a space

**Server settings:** click the space name and **Server Settings**. Discord's
layout: **Overview** has the space's name, topic and icon (`m.room.name`,
`m.room.topic`, `m.room.avatar`, which every client shows) and a banner,
which Matrix has no event for: Yapwing keeps it in its own state event
(`io.github.koalexbear.untethered.banner`) and shows it over the channel
list, and the page says other clients don't show it. **Channels** renames
channels and sets their topics; their order is the drag in the channel list.
Each channel's card counts its own emoji and opens them (**Edit Emoji**, or
**View Emoji** without permission): a pack in that room, offered only there,
edited like the server's below.
**Emoji** lists the space's image packs: **Upload Emoji** and **Upload
Sticker** add a PNG, JPEG, GIF or WebP (up to 1 MiB) under its file name.
On desktop and in the browser, **Upload Sticker** also accepts WebM clips
up to 10 seconds and 16 MiB. Yapwing converts them locally to looping
WebP, without audio, and tries a smaller size if needed to fit 1 MiB.
Desktop conversion requires `ffmpeg` on PATH with animated WebP support.
Click a shortcode to rename it, choose what each one is offered as (emoji,
sticker or both), or delete it; a space without a pack gets **Create Emoji
Pack**. Each change reads the pack from the homeserver and writes it back
with only that image changed, keeping what other clients added, and the
pickers follow once it syncs. Every control asks the room's power levels
first: a member who can't change something sees its value instead, and a
space they can't change at all reads as a page to look at
([live test](../scripts/qa_server_settings.py)).

**Roles:** the **Roles** tab of Server Settings puts Discord's roles on
Matrix power levels, which every client shows and the homeserver enforces.
**Roles** lists Matrix's own Admin (100) and Moderator (50), Member for what
everyone has, and the creators of a version 12 room as Owner, above every
level; **Create Role** names a level between, with a colour. Matrix has no
event for role names, so Yapwing keeps them in its own state event on the
space (`io.github.koalexbear.untethered.roles`), says only Yapwing shows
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
([live test](../scripts/qa_roles.py)).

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
([live test](../scripts/qa_moderation_log.py)).

**Report a message:** Hover someone else’s message, click **Report Message**, enter
a reason, and choose **Submit report**. The report goes to your homeserver
administrator. In an encrypted room, the administrator can read your reason;
Yapwing does not attach the decrypted message or post the reason to the room.
[Verified on Linux desktop and in Chromium](../scripts/room-permissions.md#verify-message-reports).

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

## Room history and upgrades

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
you join the new room, the old room stays in the list, read-only, with **Join
the new room** above the composer. What you hadn't sent in the old room goes on
in the new one's composer: text, attached files, and replies to threads, which
stay behind in the old room.
