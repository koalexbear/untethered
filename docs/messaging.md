# Messages and search

## Reading and writing

Formatted messages support headings, quotes, lists, code blocks and spoilers. Plain text can use Markdown too. [Formatting and Element interoperability](../scripts/rich-text.md).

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

**Right-click menus:** Right-click a message for everything its toolbar does
plus **Copy Text**, **Copy Message Link** (a matrix.to link) and **Mark
Unread** (Matrix receipts can't move back, so this marks the room unread);
an attachment's message also has **Save Image**, **Save Video** or **Save
File**, and a picture's **Copy Image**.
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
votes go both ways between Yapwing and Element.

**Replies:** Hover a message, click **Reply**, type your response, and send.
The bar above the composer shows who you’re replying to; its **×** (Cancel
reply) keeps your text. Click the quoted line above a reply to jump to the
exact Matrix event: the timeline scrolls to it and briefly highlights the row.
The highlight fades in place; you can scroll either way or reply from there.
If the message is further back than what's loaded, Yapwing loads older
messages until it gets there, showing how far back it has reached; **Cancel**
(or Escape) stops. A message that was deleted,
or sent before you joined, gets a short notice instead. **Jump to present**
takes you back to the newest messages. Notifications, the mentions inbox,
pins, search results and message links jump the same way.

**Edits:** Hover one of your sent text messages or replies and click **Edit**,
or press **↑** in an empty composer; the cursor starts at the end of the text.
Press Enter or **save edit** to update it in place (Enter with nothing changed
just closes it); **cancel** or Escape discards the change. However the edit
closes, typing goes on in the composer, as on Discord. Editing leaves your
unsent composer draft alone. An edited reply keeps its link to the original.
Test: [`scripts/qa_edit_focus.py`](../scripts/qa_edit_focus.py).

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
test](../scripts/replies-element.md#composer-autocomplete).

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
[`scripts/qa_composer_details.py`](../scripts/qa_composer_details.py).

**Typing indicators:** While someone else writes in the open room, the line
under the composer reads **Mira is typing…**, **Mira and Jo are typing…**
(up to three names) or **Several people are typing…**, with the names the
timeline uses; it clears when they stop or send. Your own typing shows to
others from the first character of a draft until you send, clear it, switch
rooms or pause for about five seconds. To stop sending it, turn off
**User Settings → Privacy → Send typing indicators**; the setting is saved to
your Matrix account, so it applies on every device running Yapwing.
[Element test](../scripts/replies-element.md#typing-indicators).

**Link previews:** A message's first two web links show a preview below it,
as Discord's embeds do: the site, the page's title as a link, its
description and its image; a link straight to an image shows the picture.
Your homeserver fetches those previews (its `preview_url`), so the sites never
see you. Direct MP4, M4V and WebM links show a **Play video** button instead.
Only clicking it connects your device to the video host. Right-click a channel
for **Show Link Previews** or **Hide Link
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
same message when its text is edited. In encrypted rooms, Yapwing and Element
use standard `m.reaction` events: the reaction key and target ID are visible
to the homeserver, while the message text remains encrypted.

## Mentions, unread messages and search

**Mentions inbox:** Choose **Mentions** in the sidebar to see messages that
address your Matrix ID across joined rooms. Select an entry to open that
exact message in context. The inbox uses history readable on this device,
including encrypted messages, and survives restart. It updates while open;
a room-wide ping or a message that only spells out your ID is not a direct
mention. [Verified on Linux desktop and Chromium](../scripts/mentions-inbox.md).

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
test](../scripts/read-state.md). To see them as Element shows them instead,
pick **Profile pictures** under **User Settings → Appearance → Read
receipts**: each reader’s small picture sits at the right of the newest
message they’ve read and moves down as they read on, three at most and
**+N** for the rest. Hover over them to see who; click for everyone, with
when they read. Neither style shows your own receipt or the author’s on
their own message. [Live test](../scripts/qa_read_avatars.py).

**Search:** Click the **Search** box in the room header, type what you're
looking for and press Enter. Choose where at the top: the channel, its server
(when you're in a space; the default there) or **All rooms**. As on Discord,
filters narrow it down: `from:name` (part of a name or a Matrix ID),
`in:channel`, `has:file` (or `image`, `video`, `sound`, `link`), and
`before:` or `after:` a date like `2026-11-20`; `from:mira has:file` finds
Mira's attachments without any words. Unencrypted rooms are searched on the
homeserver, all of their history, also what this device never loaded; it
can't search by date, so `before:` and `after:` filter what it returns, and
when it has more matches than Yapwing reads, the results say `before:`
may have missed older ones.
Encrypted rooms are searched on this device, with edits applied, as far back
as their history is loaded (including the older rooms of an upgraded room).
Yapwing loads it in the background: **Index encrypted rooms in the
background**, on by default in the search panel and **User Settings →
Privacy**, slowly pages each encrypted
room's history onto this device, the rooms you search first and then the most
recently active, a few pages at a time with pauses. It waits while you scroll
or a call runs, slows down when the homeserver pushes back (a 429), stops at
the start of each room's history or at **back to** (all history, or a year,
six months, three months or a month), and goes on where it stopped after a
restart (or a reload in the browser); switched off, it asks the homeserver
nothing ([live test on KWin](../scripts/qa_search_index.py),
[in Chromium](../scripts/qa_search_index_web.py)). Below the query,
Yapwing says which rooms were searched where and how far back (an
encrypted room "from its start" once all of it is here), and an open search
runs again as indexing reaches further. **Load older history** loads more of
the encrypted ones at once and searches again. Open a result to jump to it in
its room's timeline; opening Search again in that room brings the same results
back. **Return to timeline** takes you back to where you were reading.
