# MSC draft: Names and colours for power levels

*Draft, not submitted. Implemented in Untethered under the unstable name
below: `rust-client/src/roles.rs` (parsing, editing, the Roles tab),
`rust-client/src/names.rs` (badges), `rust-client/src/engine/space_settings.rs`
(reading and writing). ROADMAP step C2.*

Discord servers have roles: a name and a colour, shown as a badge or a name
colour next to the people who have them. Matrix has power levels, integers
per room that the homeserver enforces. Clients name a few levels themselves
(Element: Admin at 100, Moderator at 50, a custom level otherwise) and no
event lets a community name the others, so "Helper" at 25 reads as a bare
number everywhere.

This proposal adds a state event that names and colours power levels. It
changes no permissions: levels stay in `m.room.power_levels`, and the
homeserver enforces only those.

## Proposal

A new state event, `m.room.power_level_names` (unstable name below), with
an empty state key:

| Field | Type | Description |
|---|---|---|
| `roles` | {string: Role} | Keys are power levels as decimal integers. |

Role:

| Field | Type | Description |
|---|---|---|
| `name` | string | **Required.** Non-empty after trimming. |
| `color` | string | `#rrggbb`. Absent or unreadable: the client's neutral colour. |

Example, as Untethered writes it on a space:

```json
{
  "type": "io.github.koalexbear.untethered.roles",
  "state_key": "",
  "content": {
    "roles": {
      "75": {"name": "Senior Mod", "color": "#e67e22"},
      "25": {"name": "Helper", "color": "#1abc9c"}
    }
  }
}
```

### Client behaviour

- **Scope.** Discord's roles belong to a server, so Untethered keeps one
  event on the space and uses it for the space, its joined subspaces and
  its channels. A room in several spaces takes the roles of one of them
  (Untethered takes the first by room ID that has any; the draft should
  prefer the room's canonical `m.space.parent`).
- **Which levels.** Untethered names the levels between Member and Admin
  only: 1 to 99, except 50. It always calls 100 Admin and 50 Moderator, as
  Element does, the room's `users_default` Member, and the creators of a
  version 12 room Owner. Entries outside that range, keys that aren't
  integers, and entries without a usable `name` are ignored.
- **Limits.** Names are trimmed and at most 32 characters (Discord's
  limit) when written; longer ones are cut when read. A `color` must be `#`
  and exactly six hex digits, or it reads as `#99aab5`. Untethered offers
  Discord's role colours and reads any.
- **Badges.** Someone's badge in a room is the highest named level they
  reach (custom, Moderator or Admin), and only if it's above that room's
  `users_default`. A custom role replaces Moderator or Admin only when its
  level is higher.
- **Editing.** Untethered reads the event from the homeserver, changes the
  one role being added, renamed, recoloured, moved to another level or
  removed, and writes the content back, keeping fields it doesn't know (at
  the top level and in each role). It refuses to give two roles the same
  level. It lets a user edit only roles at or below their own level.
- **Missing or empty content** means no custom roles.
- **Fetching.** The type isn't in Untethered's sliding sync required state,
  so it asks the homeserver for the event once per session and follows
  changes that arrive through sync.
- **Telling users.** The Roles tab says only Untethered shows these names.

### Power levels

Sending the event needs the level for its type in `events`, or
`state_default`. Untethered offers role editing only to users who may send
it. Communities should give the type a high level (100, say), since the
default lets moderators rename every role.

## Potential issues

- The homeserver checks only the level needed to send the event. The
  client's rule that you edit only roles up to your own level is not
  enforced: anyone who may send the event can rename any role.
- Power levels are per room, so a space's names may not match what a
  channel's levels allow. They label levels, not permissions.
- A low level can be named "Admin". Untethered never renames 50 or 100,
  but a custom role named "Admin" at 10 still shows as ADMIN.
- Which space's roles apply to a room in several spaces is a choice the
  draft must pin down.

## Alternatives

- **Cinny's `in.cinny.room.power_level_tags`.** Cinny ships a state event
  in each room whose content maps power levels to `{"name", "color"?,
  "icon"?}`, including 100 and 50. It is close to this draft. The
  differences: Cinny's is per room and has no `roles` wrapper; ours lives
  on the space, as Discord's roles do, and only names levels between the
  built-in ones. Before submitting, this draft should be reconciled with
  Cinny: a joint proposal could take Cinny's shape and add "a space's names
  apply to its rooms that have none of their own". Untethered could read
  Cinny's event in rooms without ours meanwhile.
- **Element's fixed names** cover only Admin, Moderator and a custom level.
- **Role-based access control** proposals change authorisation and need a
  new room version. This draft only names levels, which works in every
  room version today.
- **An extra key in `m.room.power_levels`**: every power level change would
  rewrite it, clients that rebuild the content from known fields would drop
  it, and naming a role would need permission to change power levels.

## Security considerations

State events aren't encrypted, so role names and colours are visible to
every member and homeserver in the room, and to anyone peeking into a
world-readable one. The event grants nothing; the risk is impersonation by
name, limited by the event's own power level.

## Unstable prefix

| In use today | Proposed stable name |
|---|---|
| state event `io.github.koalexbear.untethered.roles`, state key `""` | `m.room.power_level_names` |

## Dependencies

None.
