# MSC draft: Notification settings for a space

*Draft, not submitted. Implemented in Untethered under the unstable names
below: `rust-client/src/notifications/spaces.rs` (the preference and the
rules), `rust-client/src/engine/rooms.rs` (reading the preference).
Described in the README's "Space alerts"; tested by
`scripts/room-alerts.md#verify-space-alerts`.*

On Discord you set a server's notifications once (all messages, only
mentions, nothing) and every channel follows unless it has its own
setting. Matrix push rules have scopes for one room, one sender, message
content and everything, but none for a space: a space is a hierarchy of
`m.space.child` links, not something the homeserver evaluates rules
against. Without a space scope, a user who mutes a 40-channel community
sets 40 room rules by hand, and rooms added later aren't covered.

This draft stores the space's preference in the space's room account
data, and has clients turn it into ordinary push rules on the rooms in the
space, which every homeserver already evaluates.

## Proposal

### The preference

Room account data on the space, `m.space_notifications` (unstable name
below):

| Field | Type | Description |
|---|---|---|
| `mode` | string | `"all"`: notify for every message (Untethered: **All messages**). `"quiet"`: don't notify for ordinary messages (**Mute ordinary**). `"default"`, absent or unknown: no preference (**Inherit**). |

```json
{
  "type": "com.untethered.space_alerts.v1",
  "content": {"mode": "quiet"}
}
```

### The rules

A client keeps one user-defined **underride** rule for each joined room the
preference applies to:

- `rule_id`: the prefix `com.untethered.space_alerts.v1.` followed by the
  room ID in unpadded URL-safe base64;
- `conditions`: exactly
  `[{"kind": "event_property_is", "key": "room_id", "value": "<room ID>"}]`;
- `actions`: `["notify"]` for `all`, `[]` for `quiet`.

```json
{
  "rule_id": "com.untethered.space_alerts.v1.IWNoYXQ6ZXhhbXBsZS5vcmc",
  "conditions": [
    {"kind": "event_property_is", "key": "room_id", "value": "!chat:example.org"}
  ],
  "actions": []
}
```

User-defined underride rules come after override, content, room and sender
rules, and before the server-default underride rules. So a room's own
setting (a room rule) wins over the space's, as do mentions and keywords
(override and content rules) and Do Not Disturb (the master rule), while
the space's setting wins over the account's group-room default
(`.m.rule.message`, `.m.rule.encrypted`).

### Which rooms, which space

- The preference applies to the joined rooms reachable from the space
  through `m.space.child`, going through joined subspaces; an upgraded room
  counts as its newest joined successor. Loops are followed once.
- When several spaces with a preference reach a room, the nearest wins
  (fewest subspace steps); between equally near ones, `quiet` wins.
- A room no space's preference reaches gets no rule; its old rule is
  deleted.

### Keeping rules in step

- Untethered waits for the initial sync and the push rules before changing
  anything, then writes one rule change at a time until the rules match:
  a new rule, a changed one, a deleted one, or a disabled rule with the
  right shape enabled again. It does this again whenever the space
  hierarchy, the preferences or the push rules change.
- A rule under the prefix whose shape isn't exactly the one above (other
  conditions or actions, or `default: true`) counts as the user's own
  customisation: it is never changed or deleted, and the space's settings
  say there is a conflict.
- A rejected write doesn't hold up other rooms; it is retried on the next
  change or when the user asks.
- The rules keep working on the homeserver while Untethered is closed;
  hierarchy changes made meanwhile are applied when an Untethered device
  next syncs.

## Potential issues

- Correctness depends on a client running: a room added to a muted space
  isn't muted until a client that knows this event syncs. A homeserver
  push condition for spaces would fix that (see Alternatives).
- A `quiet` rule's empty actions also come before the server-default
  `.m.rule.call` and the other default underride rules, so in those rooms
  calls don't notify through push either.
- Many rooms means many push rules, which every client downloads with the
  push rules.
- Two clients maintaining the same rules with different traversal rules
  would fight. The draft must fix the traversal, nearest-wins and the tie
  rule, as above.
- Untethered re-enables a matching rule that another client disabled,
  because it can't tell that from a stale rule.

## Alternatives

- **A push condition for spaces** (say, "room is a descendant of space X"),
  evaluated by the homeserver: no client upkeep, but every homeserver would
  need to follow space hierarchies while evaluating pushes, which is costly
  and changes server behaviour. This draft works on homeservers today; such
  a condition could replace its rules later.
- **Room rules instead of underride rules**: they would override the
  user's own room settings, which should win.
- **Global account data** listing every space's preference: room account
  data on the space keeps one event per space and goes away with the
  space's other data.
- We found no existing MSC for space notification settings.

## Security considerations

Room account data and push rules aren't end-to-end encrypted. The
homeserver learns which spaces the user mutes and the room IDs in rules,
which it already knows. Rules only change how this user is notified.

## Unstable prefix

| In use today | Proposed stable name |
|---|---|
| room account data `com.untethered.space_alerts.v1` on the space | `m.space_notifications` |
| push rule IDs `com.untethered.space_alerts.v1.<base64url room ID>` | `m.space_notifications.<base64url room ID>` |

These use the older `com.untethered.*` namespace, which ROADMAP's rule 2
has since replaced with `io.github.koalexbear.untethered.*`; see the
[index](README.md).

## Dependencies

None. The `event_property_is` condition is in the spec.
