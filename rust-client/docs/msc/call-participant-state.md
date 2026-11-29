# MSC draft: Deafen state in MatrixRTC calls

*Draft, not submitted. Implemented in Untethered under the unstable name
below: `rust-client/src/desktop_call/roster.rs` (the packet, merging),
`rust-client/src/desktop_call/channel.rs` (sending and receiving),
`rust-client/src/view/voice_roster.rs` (the icon). Calls plan step U3
(`rust-client/docs/calls-parity-plan.md`).*

In a Discord voice channel everyone sees who has deafened themselves (their
speakers off, and their microphone with them), so nobody talks to someone
who can't hear. In a MatrixRTC call (MSC4143) over LiveKit, others can see
that a participant's microphone is muted, from the SFU's track state, but
nothing carries deafen: not the call membership event, not Element Call,
not LiveKit's track state.

LiveKit participant attributes could carry it, but setting your own needs
the `canUpdateOwnMetadata` grant, which lk-jwt-service (the token service
MatrixRTC deployments use) leaves off by default. This draft sends it in
an end-to-end encrypted LiveKit data packet instead.

## Proposal

Each device in a call sends a **reliable LiveKit data packet** on the topic
`m.rtc.participant_state` (unstable name below). Its payload is a UTF-8
JSON object of at most 256 bytes:

| Field | Type | Description |
|---|---|---|
| `deafened` | boolean | **Required.** This device is deafened. |

Example payload, as Untethered sends it on topic `io.untethered.call.state`:

```json
{"deafened": true}
```

Later fields can join `deafened` in the same object; receivers ignore
fields they don't know.

### Sending

- A device sends the packet to everyone when its deafen state changes, and
  again with each of its next two call heartbeats (every 4 s in
  Untethered), in case one is lost while keys rotate.
- While deafened, it sends the packet with every heartbeat, to each
  participant who connects (addressed to that participant), and again after
  reconnecting.
- A device that isn't deafened sends nothing after those repeats; silence
  means not deafened.
- With end-to-end encryption on, LiveKit encrypts data packets with the
  sender's media key. LiveKit uses the key index its key provider was given
  last, which may be a peer's, so Untethered selects its own current key
  again just before sending; otherwise members who joined after that
  index was replaced couldn't read the packet.

### Receiving

- Accept the packet only from a participant whose LiveKit identity
  (`@user:server:DEVICE`) belongs to an admitted member of the call (in the
  MatrixRTC membership and sharing keys). Ignore it from anyone else.
- Ignore payloads over 256 bytes, payloads that aren't JSON, and objects
  whose `deafened` isn't a boolean (the last good value stands).
- A device not heard from is not deafened. Forget a device's state when it
  leaves.
- A user shows as deafened only if **every** device of theirs in the call
  says so (as a user shows as muted only if no device sends an unmuted
  microphone).

Untethered shows a red headphones-off icon beside the muted microphone in
the voice channel's participant rows. Element users never send the packet
and show mute only.

## Potential issues

- Only participants in the call see it. Discord shows deafen to anyone
  looking at the channel; Untethered shows rows outside the call with names
  and pictures only.
- It relies on LiveKit's data channel and on its encryption of data
  packets; a non-LiveKit MatrixRTC transport would need its own way.
- Repeats cost a few bytes every 4 s per deafened device.

## Alternatives

- **Participant attributes** would be LiveKit's natural place, but need a
  grant lk-jwt-service doesn't give by default, and the SFU can read them.
- **A field in the call membership event** (`org.matrix.msc3401.call.member`):
  each toggle would be a state event, stored in room state forever, rate
  limited, and visible to every room member and homeserver.
- **A room event**, as Element Call raises a hand (an `m.reaction`
  annotating the sender's membership event, redacted to lower it): fine for
  a rare gesture, but deafen toggles often, and each toggle would stay in
  room history.
- **To-device messages** (as call keys travel): end-to-end encrypted
  without the SFU, but one message per device per change, through the
  homeserver, and late joiners need a resend anyway.

## Security considerations

With end-to-end encryption, the SFU can't read the packet; call members
can. Without it, the SFU can. Accepting packets only from admitted members
keeps someone connected to the SFU without a MatrixRTC membership from
marking others deafened; a member can still only describe their own
devices, since state is keyed by the sending identity. The size cap bounds
parsing work.

## Unstable prefix

| In use today | Proposed stable name |
|---|---|
| LiveKit data packet topic `io.untethered.call.state` | `m.rtc.participant_state` |

The topic is the only name under `io.untethered.*`; Untethered's other
names use `io.github.koalexbear.untethered.*` or `com.untethered.*` (see
the [index](README.md)).

## Dependencies

MatrixRTC (MSC4143) with its LiveKit transport, not yet in the spec.
