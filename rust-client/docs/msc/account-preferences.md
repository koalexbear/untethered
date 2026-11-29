# MSC draft: Read receipt, typing notice and message display preferences

*Draft, not submitted. Implemented in Untethered under the unstable names
below: `rust-client/src/engine/settings.rs` (reading, migration),
`rust-client/src/engine/messaging.rs` and `rust-client/src/engine/typing.rs`
(writing), `rust-client/src/settings.rs` (appearance). ROADMAP step S1.*

Discord keeps a user's settings with their account, so a new device starts
with the same choices. Matrix has a place for that, global account data,
but defines no event for two privacy choices every client offers: whether
read receipts are public, and whether to send typing notices. Each client
keeps its own copy (Element in its `im.vector.web.settings` account data,
as `sendReadReceipts` and `sendTypingNotifications`), so switching off
typing notices in one client leaves them on in the next.

This draft defines one small event for each. It also records a third,
Untethered's Compact message display, which is not proposed for the spec.

## Proposal

Three global account data events. Clients write the whole content and read
missing or malformed content as the default.

### Read receipts

`m.read_receipt_preference` (unstable name below):

| Field | Type | Description |
|---|---|---|
| `public` | boolean | Send public receipts (`m.read`). Absent or not `true`: send private receipts (`m.read.private`). |

### Typing notices

`m.typing_notice_preference` (unstable name below):

| Field | Type | Description |
|---|---|---|
| `send` | boolean | Send typing notices. Absent or not `false`: send them. |

### Message display (Untethered only)

`io.github.koalexbear.untethered.appearance`:

| Field | Type | Description |
|---|---|---|
| `message_display` | string | `"compact"` or `"cozy"` (Discord's names). Anything else: cozy. |

Examples, as Untethered writes them:

```json
{"type": "io.github.koalexbear.untethered.read_receipts", "content": {"public": false}}
{"type": "io.github.koalexbear.untethered.typing_notices", "content": {"send": false}}
{"type": "io.github.koalexbear.untethered.appearance", "content": {"message_display": "compact"}}
```

### Client behaviour

- **Defaults.** Untethered keeps receipts private and sends typing notices
  unless the account says otherwise. (Element's own default is public
  receipts.)
- **Following changes.** Untethered reads the three events at sign-in and
  applies changes as they sync from other devices.
- **Old names.** Before S1, Untethered saved the first two as
  `com.untethered.read_receipts.v1` and `com.untethered.typing_notices.v1`,
  with the same content. When it finds a value under an old name and none
  under the new one (at start, or when an older Untethered on another
  device writes the old name), it copies the value to the new name. After
  that, only the new name counts. The copy is best effort; a failed one is
  tried again on the next start.
- **What stays on the device.** Font size, desktop notifications, sounds,
  shortcuts and push to talk suit one device, not an account, and stay in
  local settings. The link preview default goes where Element keeps it
  (`org.matrix.preview_urls`), and notification defaults go in push rules.

## Potential issues

- The read receipt default differs between clients today. A spec event
  needs one default; this draft keeps private, the safer choice, but that
  changes behaviour for Element users who never chose.
- Until clients adopt these events, a choice made in one client still
  doesn't reach the others.
- Message display is a matter of each client's layout; the draft doesn't
  ask other clients to read it, and only names it so its unstable name is
  on record.

## Alternatives

- **Writing Element's `im.vector.web.settings` keys.** That event is
  Element's own store for many settings with Element-specific meanings;
  other clients writing into it risk clobbering Element's values (account
  data has no partial update) and tie the format to one client.
  Untethered does read and write `org.matrix.preview_urls`, Element's link
  preview default, because that one is a small, separate event.
- **One event holding every preference**: every change rewrites the
  others, and two devices changing different settings at once lose one.
- **Leaving it to each client**, as now.

## Security considerations

Account data isn't end-to-end encrypted; the homeserver can read these
choices. It already sees which receipts and typing notices a user sends.

## Unstable prefix

| In use today | Legacy (migrated) | Proposed stable name |
|---|---|---|
| `io.github.koalexbear.untethered.read_receipts` | `com.untethered.read_receipts.v1` | `m.read_receipt_preference` |
| `io.github.koalexbear.untethered.typing_notices` | `com.untethered.typing_notices.v1` | `m.typing_notice_preference` |
| `io.github.koalexbear.untethered.appearance` | none | none: stays Untethered's |

## Dependencies

None. Private read receipts (`m.read.private`) are in the spec.
