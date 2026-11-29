# MSC draft: A status choice that follows the account

*Draft, not submitted. Implemented in Untethered under the unstable name
below: `rust-client/src/presence.rs` (the choice, the content),
`rust-client/src/engine/presence.rs` (reading, writing, publishing).
ROADMAP step N4.*

On Discord you pick Online, Idle, Do Not Disturb or Invisible, with an
optional custom status, and every device you use keeps that choice. Matrix
presence (`m.presence`) has a state (`online`, `unavailable`, `offline`)
and a `status_msg`, but each device publishes its own, and nothing records
what the user chose. A new device, or one that restarts, publishes online
and forgets the custom status, which breaks Invisible in particular: the
account shows online until the user picks Invisible again on that device.

This draft stores the choice and custom status in global account data, and
says how a client publishes presence from it.

## Proposal

A new global account data event, `m.presence_preference` (unstable name
below):

| Field | Type | Description |
|---|---|---|
| `status` | string | `"online"`, `"idle"` or `"invisible"`. Absent or unknown: online. |
| `message` | string | The custom status. Absent: none. |

Example, as Untethered writes it:

```json
{
  "type": "io.github.koalexbear.untethered.status",
  "content": {"status": "idle", "message": "At the workshop"}
}
```

### Client behaviour

- **Publishing.** Online publishes `online` with the message as
  `status_msg`; Idle publishes `unavailable` with it; Invisible publishes
  `offline` without it.
- **Before publishing anything** at start, Untethered reads the event from
  the homeserver rather than its local store, which may not have synced it
  yet on a new device, so an Invisible account never shows online
  meanwhile. It then follows changes from other devices.
- **Going idle by itself.** Online publishes `unavailable` after five
  minutes without input in the window, as on Discord, and `online` again
  on the next input. That isn't saved: the choice stays Online.
- **The message** is one line: whitespace runs become one space, it is
  trimmed and cut to 128 characters (Discord's limit), when typed and when
  read.
- **Do Not Disturb isn't here.** Untethered keeps it in the push rules'
  master rule, which pauses notifications on every client. The spec has no
  Do Not Disturb presence, so it publishes `online`; Untethered shows other
  people's `busy` (MSC3026, where a homeserver enables it) as Do Not
  Disturb. Picking Online, Idle or Invisible turns Do Not Disturb off, as
  on Discord.
- **Where presence is off.** Many homeservers disable presence. Untethered
  notices that its own status doesn't read back, shows no presence at all,
  and offers only Do Not Disturb in the status menu.

## Potential issues

- Presence and the saved choice can disagree for a moment: a device that
  hasn't synced the event may still publish its old state.
- A device of a client that doesn't know the event still publishes online
  for an Invisible user.
- Idle by inactivity is per device: one active device keeps the account
  online, as the homeserver merges devices' presence.

## Alternatives

- **MSC4426** ("User Status Profile Fields", open) puts a status text and
  emoji in a public `m.status` profile field, outside presence. It could
  replace `status_msg` as the place others read a custom status, and
  Untethered could publish the message there too. It doesn't record the
  online, idle or invisible choice, and that choice must stay private: an
  Invisible user mustn't publish that they are invisible.
- **MSC3026** (busy presence) adds a presence state, not a saved choice.
- **Local settings only**: the choice wouldn't follow the account, which is
  the problem.

## Security considerations

Account data isn't end-to-end encrypted. The homeserver can read the custom
status (it sees `status_msg` anyway) and that the user chose Invisible (it
sees them offline while their devices sync). Nothing in the event is shown
to other users; only what the client publishes is.

## Unstable prefix

| In use today | Proposed stable name |
|---|---|
| global account data `io.github.koalexbear.untethered.status` | `m.presence_preference` |

## Dependencies

None.
