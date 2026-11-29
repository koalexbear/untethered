# MSC draft: Room and space banners

*Draft, not submitted. Implemented in Untethered under the unstable name
below: `rust-client/src/engine/space_settings.rs` (reading and writing),
`rust-client/src/server_settings.rs` and
`rust-client/src/view/server_settings.rs` (the editor and the channel
list). ROADMAP step C1.*

A Discord server can have a banner: a wide picture behind the server's name
at the top of its channel list. Matrix gives a room or space a picture
(`m.room.avatar`), a name and a topic, and nothing wider. We found no MSC
for room or space banners (searched November 2026); MSC4427 proposes
banners for user profiles, not rooms.

This proposal adds a state event for a banner, shaped like `m.room.avatar`.

## Proposal

A new state event, `m.room.banner` (unstable name below), with an empty
state key. Its content matches `m.room.avatar`:

| Field | Type | Description |
|---|---|---|
| `url` | string | The banner's `mxc://` URI. Absent: no banner. |
| `info` | ImageInfo | As in `m.room.avatar`: `mimetype`, `size`, `w`, `h`. |

Sending `{}` removes the banner, as with `m.room.avatar`.

Example, as Untethered writes it:

```json
{
  "type": "io.github.koalexbear.untethered.banner",
  "state_key": "",
  "content": {
    "url": "mxc://example.org/AbCdEf",
    "info": {"mimetype": "image/png", "size": 482113, "w": 960, "h": 540}
  }
}
```

### Client behaviour

- **Where.** Untethered sets and shows banners on spaces only: behind the
  header of the space's channel list, 135 px high, cropped to fill the
  sidebar's width (Discord's 240 × 135), with a dark strip behind the
  header's text. It shows the first frame of an animated picture. The draft
  allows the event in any room, leaving it to clients where to show it.
- **Uploading.** Untethered accepts PNG, JPEG, GIF and WebP up to 8 MiB and
  4096 × 4096 pixels, and fills `info` from the file.
- **Reading.** A `url` that isn't a string starting with `mxc://` means no
  banner, as does a redacted or empty event. Clients must not fetch
  non-`mxc` URLs. Events with a non-empty state key are ignored.
- **Fetching.** The type isn't in Untethered's sliding sync required state,
  so it asks the homeserver for the event once per session when a space
  opens (`GET /rooms/{roomId}/state/{eventType}/`) and follows changes that
  arrive through sync after that.
- **Telling users.** Server Settings says other Matrix apps don't show the
  banner.

### Power levels

Sending the event needs the level for its type in `events`, or
`state_default` (50 unless the room says otherwise), as for any state
event. Untethered offers the banner editor only to users who may send it,
and doesn't add the type to `events`; rooms that want icon and banner
editing to match can list both.

## Potential issues

- Clients that don't know the type ignore it or show it as an unknown state
  event.
- Banners come in any shape; clients crop them. The draft could recommend
  a 16:9 picture without requiring one.
- The unstable name is also one of Untethered's profile field keys (see
  [profile-fields.md](profile-fields.md)). They live in separate
  namespaces, so they don't collide, but the stable names should differ.

## Alternatives

- **`m.room.avatar`** already holds the icon; a second picture needs its own
  event.
- **An image pack (MSC2545) entry with a banner role** would mix room
  identity with emoji and stickers, and packs can be edited by people who
  shouldn't change a space's look.
- **Room account data** is per user, so others wouldn't see it.
- **MSC4427** (open) covers user profiles; nothing in it applies to rooms.

## Security considerations

State events aren't end-to-end encrypted, even in encrypted rooms: every
member, every homeserver in the room and, for world-readable rooms,
anyone peeking can read the URI and fetch the picture (through
authenticated media where the server requires it). Offensive banners are
moderated as avatars are, through the event's power level.

## Unstable prefix

| In use today | Proposed stable name |
|---|---|
| state event `io.github.koalexbear.untethered.banner`, state key `""` | `m.room.banner` |

## Dependencies

None.
