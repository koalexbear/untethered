# MSC draft: Restoring posting levels after making a room read-only

*Draft, not submitted. Implemented in Untethered under the unstable name
below: `rust-client/src/permissions.rs`. Described in the README's "Room
posting permissions"; tested by `scripts/room-permissions.md`.*

On Discord a moderator can lock a channel so ordinary members can't post,
and unlock it later to exactly how it was. In Matrix, locking means raising
levels in `m.room.power_levels` (`events_default`, or the levels of
particular message types), and nothing remembers what they were. Unlocking
then means guessing: set everything back to 0, and a room that already
required a higher level for stickers, say, loses that rule.

This draft records, inside the power levels event itself, which fields a
lock changed and what they held before, so any client can undo exactly
that.

## Proposal

A new top-level key in `m.room.power_levels` content, `m.posting_restore`
(unstable name below), present only while the room is locked:

| Field | Type | Description |
|---|---|---|
| `level` | integer | **Required.** The level the lock set. |
| `events_default` | integer or null | Present only if the lock changed `events_default`: its previous value, or `null` if it was absent. |
| `events` | {string: integer} | **Required.** For each event type whose explicit level the lock changed, its previous level. May be empty. |

Example, a room where members are at 0 and stickers already needed 70:

```json
{
  "users_default": 0,
  "events_default": 50,
  "events": {"m.room.message": 50, "m.sticker": 70, "m.room.power_levels": 100},
  "com.untethered.posting_restore.v1": {
    "level": 50,
    "events_default": 0,
    "events": {"m.room.message": 0}
  }
}
```

### Locking ("Make read-only")

- Offered only to a user who may send `m.room.power_levels`, in a room
  without a record, where members can still post.
- The lock level is 50, or `users_default + 1` if that is higher, and must
  not exceed the user's own level.
- If `events_default` is below the lock level, it is raised to it and its
  old value recorded (`null` if it was absent).
- Each of `m.room.message`, `m.room.encrypted`, `m.sticker` and
  `m.reaction` with an explicit level below the lock level is raised and
  its old level recorded. Higher levels, other event types, users and
  unknown keys are left alone.

### Restoring ("Restore posting")

- Offered whenever a record is present.
- The record's `level` must be at least 50 and no higher than the user's
  own level; every recorded type must be one of the four above, and every
  recorded value below `level`. Otherwise nothing is restored.
- A field goes back to its recorded value only if it **still** holds the
  lock level, so a change another administrator made since is kept. A
  recorded `null` removes `events_default` again.
- The record is removed in the same write.

### Allowing without a record

A room locked by another client has no record. Untethered then offers
"Allow member messages": it sets `m.room.message` and `m.room.encrypted` to
`users_default`, if the user's level permits, and leaves everything else.

### Writing safely

Untethered patches the content it just read from the homeserver and checks
that the power levels event is still the one it showed, so it never
overwrites a newer change with an older copy.

## Potential issues

- A client that rebuilds power levels from fields it knows drops the
  record. The room then reads as locked without a record, and Untethered
  falls back to "Allow member messages". Nothing breaks.
- The record is a key in an event that the homeserver's authorisation rules
  read. Those rules only check the keys they define, so an extra object is
  allowed in all room versions, but a homeserver or client that validated
  unknown keys strictly would refuse it.
- The four types are a fixed list. Other message types follow the raised
  `events_default`, but one with its own explicit level below the lock
  (polls, say) stays open.

## Alternatives

- **A separate state event holding the record**: locking would then take
  two writes, not atomic, and the record could outlive the lock if another
  client changed the power levels. Inside the power levels event, the
  record disappears whenever the levels are rebuilt without it.
- **Guessing on restore** (set posting back to `users_default`): loses
  stricter rules the room had, which the record exists to keep.
- **Room account data**: private to one moderator, so another moderator
  couldn't restore.

## Security considerations

The record is as public as the power levels: every member and homeserver in
the room sees it, and it holds only levels that were already in the room's
history. Restoring only lowers `events_default` and the four posting
levels, from a lock level no higher than the restorer's own, so a forged
record can at most reopen posting, which the restorer could do by hand. It
can't touch users' levels or other event types.

## Unstable prefix

| In use today | Proposed stable name |
|---|---|
| key `com.untethered.posting_restore.v1` in `m.room.power_levels` content | `m.posting_restore` |

This uses the older `com.untethered.*` namespace; see the
[index](README.md).

## Dependencies

None.
