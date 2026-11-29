# MSC draft: Profile banner, bio and accent colour

*Draft, not submitted. Implemented in Untethered under the unstable names
below: `rust-client/src/engine/profile_fields.rs` (reading and writing),
`rust-client/src/profile_fields.rs` and `rust-client/src/view/profile_fields.rs`
(the profile card and My Account). ROADMAP step M15.*

A Discord profile card has a banner picture, an About Me and an accent
colour (shown as the banner when there is no picture). A Matrix profile has
a display name and an avatar. Since Matrix 1.16 (MSC4133) a profile can
hold other fields, but the spec names only one more, `m.tz` (MSC4175).

This draft defines three profile fields. Two of them overlap open MSCs, and
for those the draft should give way (see Alternatives); it is written down
so that what Untethered sends today is on record.

## Proposal

Three extended profile fields (MSC4133), set with
`PUT /_matrix/client/v3/profile/{userId}/{keyName}` and removed with
`DELETE` on the same path:

| Field (stable name proposed) | Type | Description |
|---|---|---|
| `m.banner` | string | An `mxc://` URI of the banner picture. |
| `m.bio` | string | Plain text, may contain line breaks. At most 190 characters (Discord's About Me limit). |
| `m.accent_color` | string | `#rrggbb`. |

Example profile, as Untethered writes the fields:

```json
{
  "displayname": "Mira",
  "avatar_url": "mxc://example.org/avatar",
  "io.github.koalexbear.untethered.banner": "mxc://example.org/banner",
  "io.github.koalexbear.untethered.bio": "Plays the cello.",
  "io.github.koalexbear.untethered.accent": "#3ccfae"
}
```

### Client behaviour

- **Whether to offer editing.** Untethered asks the homeserver's
  `m.profile_fields` capability which fields the account may set, and
  shows an editor only for those. Without the capability it shows none and
  says the homeserver doesn't offer profile fields.
- **Writing.** The banner is uploaded first (PNG, JPEG, GIF or WebP, up to
  8 MiB), then its URI is set. The bio is trimmed and cut to 190
  characters; an empty bio deletes the field. The accent is written in
  lowercase. Removing a banner or accent deletes its field.
- **Reading.** Untethered fetches the whole profile
  (`GET /_matrix/client/v3/profile/{userId}`) each time someone's card
  opens. A value that isn't a string, or is empty after trimming, counts as
  absent. A banner that doesn't start with `mxc://` is ignored and never
  fetched. A bio is cut to 380 characters (twice the write limit). An
  accent must be `#` and exactly six hex digits, in either case.
- **Showing.** The banner fills the top of the card, cropped, and plays if
  animated. Without a banner, the accent fills that strip and borders the
  card. My Account says only Untethered shows these fields.

## Potential issues

- Profile changes don't reach member events, so other users see them only
  when they fetch the profile; nothing pushes a change.
- Whether custom fields cross federation depends on the homeserver.
- MSC4133 caps a whole profile's size; a long bio counts towards it.
- These are global. Per-room profiles (as Discord's per-server profiles)
  aren't covered; Untethered does per-server names and pictures with
  `m.room.member`.

## Alternatives

- **Banner: MSC4427** ("Custom banners for user profiles", open) defines a
  profile field holding an `mxc://` URI, as ours does. Its unstable name
  changed during review and its stable name wasn't settled when this was
  written. Untethered should read and write MSC4427's field once it
  settles, and this draft should drop its banner.
- **Bio: MSC4440** ("Profile Biography via Global Profiles", open) defines
  a biography field as an object in the extensible events text format
  (MSC1767), with plain-text and HTML representations; implementations use
  the unstable name `gay.fomx.biography`. Untethered's bio is a plain
  string. It should move to MSC4440's shape (writing the plain-text
  representation) once that MSC is stable enough, and this draft should
  drop its bio.
- **Accent colour:** we found no MSC. This field is the part of the draft
  worth submitting on its own.
- **Account data** is private to the user, so others couldn't read it.
- **A state event in a personal room** would need everyone to join or peek
  into that room.

## Security considerations

Profile fields aren't encrypted and are public to anyone who may look up
the profile (homeservers may limit that to users who share a room).
Clients must fetch only `mxc://` banners, so a profile can't make viewers
contact another host. A banner can be offensive, like an avatar; clients
should treat it the same way. Readers should cap the bio's length, as
Untethered does, so a long one can't break layouts.

## Unstable prefix

| In use today | Proposed stable name |
|---|---|
| profile field `io.github.koalexbear.untethered.banner` | MSC4427's field, once settled |
| profile field `io.github.koalexbear.untethered.bio` | MSC4440's field |
| profile field `io.github.koalexbear.untethered.accent` | `m.accent_color` |

The table under Proposal gives working names for all three in case the
other MSCs stall.

## Dependencies

MSC4133 (in the spec since v1.16).
