# Files and media

## Send a file

**Files:** Drop files onto a room, or click **+** and **Upload a File**, to stage them, optionally type
a caption for the first attachment, then press **Send** or Enter: the
composer keeps the keyboard through a drop or paste. A local preview strip
shows image thumbnails or file-type cards; use **×** to remove a file. PNG,
JPEG, GIF and WebP previews are static. Oversized or unsupported images still
send as ordinary attachments within the upload limit. Each file is a standard
Matrix media event. Draft attachments stay in their original room when you switch.

Choose **Edit image** on a staged photo. Drag on the photo to select a crop;
the dimmed area is left out. Move the selection or drag a corner to resize
it, and check the live **Preview** before choosing **Apply crop**. Only the
staged copy changes; you still choose when to send it.
When picking a profile picture, banner, custom emoji, sticker, or thread
image, the same editor opens before upload. Profile pictures start with a
square crop and banners with a wide one. **Use original** keeps the file
as you picked it. [Image editor test](../scripts/qa_image_editor.py).

GIFs, animated WebP and animated PNG play in both panes. Drag the ends of
**Trim animation** to keep a frame range. The preview loops that range;
click the range to scrub or use **Pause** to crop a still frame. **Edited
size** measures the actual encoded file locally and shows how far over the
limit it is. **Apply crop** becomes available when the result fits. Edited
animations are saved as GIFs.

Uploads are sequential, with up to 10 staged files per room and a 64 MiB/file cap
(lower if the homeserver advertises a smaller limit, e.g. Synapse's
`max_upload_size` in `homeserver.yaml`). Profile and server pictures also
have an 8 MiB cap; custom emoji and stickers have a 1 MiB cap. Click a received file’s
name or its **Download** button to save it. Preview mode simulates a send locally; it never uploads.

An oversized editable image (up to 96 MiB of local input) stays staged as
**Edit to fit**. Trim, crop or remove it before sending the batch. Other
oversized files are skipped with their name, size, and the limit in bytes.
Valid files from the same selection stay staged. If none fit,
your caption stays in the composer; choose another file or dismiss the
notice to send just the text. [Linux and Chromium limit tests](../scripts/kwin-element.md#verify-plain-rooms-and-upload-limits).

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

The [KWin/Element acceptance test](../scripts/kwin-element.md) exercises a real
Dolphin multi-file drag, room switching during upload, and byte-for-byte PNG/PDF
downloads in both directions using the two clients’ visible controls.

## View pictures and play media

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
2560×1600 loads it sharper, up to 4096 pixels across. Right-click the picture
or video (also while it plays) for the media part of its message's menu:
**Forward**, **Copy Image** (pictures, desktop only), **Save Image** or **Save
Video**, and **Copy Message Link**, about whatever the viewer shows. Escape or
a click elsewhere closes the menu and leaves the viewer open; **Forward**
closes the viewer and opens its picker over the room. In the browser a
playing video is the browser's own player, so it shows the browser's menu.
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
stops until it's back. Chromium also animates GIFs and WebP images;
browsers without `ImageDecoder` show the first frame.
**Playing in the timeline:** on Linux and Windows, a click on a video plays it where it is,
at its poster's size. Its controls lie over its bottom edge, as on Discord:
play/pause, time, a seek bar, mute and open in the viewer. They show while it's
paused and when the pointer moves over it, and hide a moment after the pointer
stops, so the video just plays; a click on the picture pauses it. Audio files
and voice messages get a player card with the same controls. One thing plays at
a time; opening the viewer or another room stops it, and so does closing the
window to the tray or quitting.
**Sending video:** a video you send goes with its width, height, duration and
a poster frame (its first frame, as a JPEG thumbnail), so other clients such
as Element show a picture before it plays (Linux through GStreamer, Windows
through Media Foundation).

## Voice messages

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
Tests: [`scripts/qa_voice_messages.py`](../scripts/qa_voice_messages.py) (Linux)
and [`scripts/qa_web_voice_messages.py`](../scripts/qa_web_voice_messages.py) (Chromium).

## Custom emoji and stickers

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
are made and edited in [Server Settings](rooms-and-spaces.md#manage-a-space). Your own pack is on User
Settings → **Emoji**: upload, rename, choose emoji, sticker or both, and
delete, as for a server's. Matrix's spec has no personal packs, so it's kept
as Cinny keeps one (`im.ponies.user_emotes` in your account data): Cinny,
FluffyChat and Nheko show it, Element doesn't, as the page says. Animated
custom emoji play on the desktop and pause off screen
([live test](../scripts/qa_emotes.py)).
