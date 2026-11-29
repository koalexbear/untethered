# MSC draft: Space folders

*Draft, not submitted. Implemented in Untethered under the unstable name
below: `rust-client/src/engine/rail.rs` (the event),
`rust-client/src/rail_order.rs` (the rail). ROADMAP step N8.*

Discord lets people group servers in the server list into folders. A folder
has an optional name and a colour, shows as one icon that opens to show its
servers, and adds up their unread and mention counts. Matrix clients show
the user's spaces in a similar list, ordered by MSC3230
(`org.matrix.msc3230.space_order` in each space's room account data, which
Element reads and writes), but nothing groups them. Room tags (`m.tag`)
group rooms rather than the space list, and hold one ordering value per tag
rather than a named, coloured group.

This proposal adds one global account data event listing the user's
folders. Order stays with MSC3230, so a client that doesn't know folders
shows the same spaces in the same order, with each folder's spaces next to
one another.

## Proposal

A new global account data event, `m.space_folders` (unstable name below).

Content:

| Field | Type | Description |
|---|---|---|
| `folders` | [Folder] | **Required.** The user's folders. Their order carries no meaning. |

Folder:

| Field | Type | Description |
|---|---|---|
| `id` | string | **Required.** Non-empty, unique within `folders`, opaque. Clients key per-device state (such as whether the folder is open) by it. |
| `name` | string | The folder's name. Empty or absent: clients name the folder after its spaces. |
| `color` | string | `#rrggbb`. Absent or unreadable: the client's default colour. |
| `spaces` | [string] | **Required.** Room IDs of the spaces in the folder. Their order carries no meaning. |

Example, as Untethered writes it:

```json
{
  "type": "io.github.koalexbear.untethered.space_folders",
  "content": {
    "folders": [
      {
        "id": "19ac3f0b2e1",
        "name": "Games",
        "color": "#5865f2",
        "spaces": ["!abc:example.org", "!def:example.org"]
      }
    ]
  }
}
```

### Client behaviour

- **Placement.** A folder sits in the space list where its first joined
  space falls in MSC3230 order, and shows its spaces in that order. Neither
  the order of `folders` nor the order within `spaces` matters.
- **Keeping folders together.** When a client moves a space into, out of or
  within a folder, or moves a whole folder, it writes MSC3230 orders that
  keep each folder's spaces adjacent. Clients without folders then show
  them together.
- **Reading.** Untethered reads leniently. It skips a folder without a
  non-empty string `id`, or whose `id` repeats an earlier one; skips
  non-string entries in `spaces`; keeps a space listed in two folders in the
  first; skips a folder left with no spaces; trims `name`; and reads a
  `color` it can't parse as `#5865f2` (Discord's default folder colour).
  Content without a `folders` array means no folders.
- **Writing.** Account data has no partial update, so a client writes the
  whole event. A folder emptied by a move is removed. A new folder needs an
  `id` unused in the event; Untethered uses the current time in
  milliseconds, in lowercase hex. Untethered caps names at 100 characters
  and offers Discord's eleven folder colours, but reads any name and colour.
- **Spaces the user isn't in.** They aren't shown but stay in the event, so
  a folder comes back whole if the user rejoins. A folder with no joined
  space isn't shown.
- **Per-device state.** Whether a folder is open is kept on each device, as
  on Discord, not in this event.

## Potential issues

- Two devices editing folders at once: the last write wins. The event is
  small and edits are rare.
- Untethered rewrites the event with only the fields above, so a field
  another client adds is lost on its next write. This draft asks writers to
  keep unknown fields; Untethered should do so before submission.
- Untethered's colour reader is laxer than this draft: it takes `#`
  followed by any hex number up to `ffffff`, so `#fff` reads as `#000fff`.
  The draft requires exactly six hex digits.
- MSC3230 orders top-level spaces only. Untethered also lists and orders
  subspaces in its rail, and a folder may hold any space.
- It depends on MSC3230, which is itself unstable.

## Alternatives

- **Cinny's `in.cinny.spaces`.** Cinny keeps its sidebar in global account
  data: `{"sidebar": [...]}`, each item a space's room ID or a folder
  `{"id", "name"?, "content": [room IDs]}`, with no colour. The array is
  also Cinny's order, so adopting it would mean either keeping two orders
  in step (Cinny's and MSC3230's, which Element uses) or disagreeing with
  Element. Untethered chose MSC3230 for order. If other clients converge on
  Cinny's event, this draft should give way to one that adds `color` to
  Cinny's folder objects and says how its order relates to MSC3230.
- **Room tags on spaces.** Tags are per room and carry only an order, not a
  name or colour shared by a group; clients that list tagged rooms would
  show the spaces under the tag.
- **A field in each space's MSC3230 account data** (say `folder: id`):
  a folder's name and colour would have to be repeated or kept elsewhere,
  and renaming one would write every member's event.
- **A private space per folder**, holding the spaces as children: other
  clients would show it as a space, it costs a room per folder, and a
  folder is a personal list setting rather than something to share.

## Security considerations

Account data is not end-to-end encrypted. The homeserver can read folder
names and which spaces are grouped; it already knows which spaces the user
is in. Clients should not suggest folder names are private.

## Unstable prefix

| In use today | Proposed stable name |
|---|---|
| global account data `io.github.koalexbear.untethered.space_folders` | `m.space_folders` |

## Dependencies

MSC3230 (space order), not yet in the spec.
