# Local control (Linux)

The running desktop client accepts authenticated HTTP requests on `127.0.0.1`, including while its window is in the tray. No Matrix login is needed to connect. It controls **Yapwing’s** audio settings, not the system microphone. Multiple clients can connect at once.

## Find the client

The instance that owns the profile writes `control-v1.json` in that profile with permissions `0600`. It contains a numeric `port` and a bearer `token`, both for this run. Read the file again after a disconnect. A file left after a crash does not mean the client is online.

| How you run Yapwing | Discovery file |
|---|---|
| Installed Linux app | `$XDG_DATA_HOME/untethered-iced/control-v1.json` (default: `~/.local/share/untethered-iced/control-v1.json`) |
| `scripts/rust-client.sh` | `.dev/rust-profile/control-v1.json` in the Yapwing checkout |
| Custom `UNTETHERED_PROFILE` | `control-v1.json` inside that directory |

Send `Authorization: Bearer <token>` on every request. For example, from a source checkout, this reads the current state without putting the token on the command line:

```sh
file="${UNTETHERED_PROFILE:-.dev/rust-profile}/control-v1.json"
jq -r '"header = \"Authorization: Bearer \(.token)\"\nurl = \"http://127.0.0.1:\(.port)/v1/state\""' "$file" |
  curl --noproxy '*' --fail --silent --show-error --config -
```

## API v1

| Method and path | Behavior |
|---|---|
| `GET /v1/state` | Current JSON snapshot |
| `GET /v1/events` | Server-sent events (`text/event-stream`). The first `state` event is a full snapshot; subsequent events carry the latest changed snapshot. Reconnect for a fresh one. |
| `GET /v1/avatar` | Your PNG avatar, using the active call’s room profile when available. |
| `PUT /v1/calls/{call}/end` | End the identified call, with no request body. Returns `409` if the call has changed. |
| `GET /v1/calls/{call}/members/{user}/avatar` | PNG thumbnail of a connected participant, when available. |
| `PUT /v1/calls/{call}/members/{user}/mute` | Set local mute for that participant with `{"value":true}` or `{"value":false}`. Unmuting restores their previous volume. |
| `PUT /v1/controls/{control}` | Set `mute`, `deafen`, or `dnd`. Send `Content-Type: application/json` with `{"value": true}` or `{"value": false}`. |
| `POST /v1/controls/{control}/toggle` | Toggle once on the app’s update thread. No body. Use `PUT` for automations that may retry. |

Example snapshot:

```json
{"muted":false,"deafened":false,"in_call":true,"call_participants":["Ada","Ben"],"ringing":false,"unread":true,"mentions":2,"dnd":false,"dnd_pending":false}
```

`muted` includes deafen. Muting before a call sets the preference for the next call. Deafen temporarily mutes the microphone and restores the previous mute setting when lifted. Unmuting while deafened returns `409`. An unmuted setting does not imply audio is being transmitted (for example, with push-to-talk). The `call_participants` array contains the display names of other users currently connected to your call. It is empty outside a call or while no peers are connected. Names come from the room and fall back to the short username. Joins and departures update the snapshots returned by both `/v1/state` and `/v1/events`. Unread and mention totals follow the tray badge. Room names, incoming callers and message contents are not included.

The snapshot includes `self_name` (your Matrix display name, using the active room profile when set), `self_avatar_revision` (null when no own avatar is available), `self_speaking` (your live microphone activity in the current call), `call_id`, and `call_members`. Each member has `user` (URL-encode it for the routes above), `name`, `muted`, `speaking` (the current voice activity shown in Yapwing), and `avatar_revision` (null when no thumbnail is available). The call ID prevents a button from affecting a later call. Muting changes only what you hear on this Yapwing client.

`204` means the requested state is in effect. `202` means a DND change has been submitted to the homeserver: watch the confirmed `dnd` value and `dnd_pending` for the outcome. `dnd: null` means the setting is unavailable. Requests with missing or incorrect credentials return `401`; an unavailable control or a conflicting change returns `409`. A busy or shutting-down client can return `503`. If a toggle loses its reply, read state rather than replaying the toggle.

## Deckhand

Install the external **Yapwing** plugin from Deckhand’s `crates/deckhand-untethered` and restart the Deckhand daemon. Assign **Microphone**, **Deafen**, **Do Not Disturb**, **Call Status**, or **Unread and Mentions** to a key and give that action control of the center label. The first three keys act on a short press. The last two display status.

The plugin discovers the installed Linux profile automatically. For a development or custom profile, select its `control-v1.json` in Deckhand’s **Plugins → Yapwing** settings. The plugin shares one state stream across keys and shows `OFFLINE` until it reconnects.

## Home Assistant (optional)

Enable the MQTT integration and discovery in Home Assistant. Run the bridge **on the Yapwing computer**, as the user who can read the discovery file. It connects outward to the same MQTT broker as Home Assistant.

From the Yapwing checkout:

```sh
python3 -m venv ~/.local/share/untethered-mqtt-venv
venv=~/.local/share/untethered-mqtt-venv
"$venv/bin/pip" install -r integrations/home-assistant/requirements.txt
"$venv/bin/python" integrations/home-assistant/bridge.py \
  --broker mqtt.example.org --tls --id workstation \
  --file "$PWD/.dev/rust-profile/control-v1.json"
```

Set `MQTT_USERNAME` and `MQTT_PASSWORD` in the bridge’s environment if needed. `--tls` uses the system trust store (port 8883); `--ca` selects a private CA. Without TLS the default port is 1883. `--port` overrides either. Choose a stable, distinct `--id` for each desktop profile.

Home Assistant discovers one device with an **In call** binary sensor and a **Do Not Disturb** switch. Use the sensor’s transition to `on` to trigger an automation such as turning on a desk light. The switch is unavailable while signed out or waiting for DND confirmation. Both entities become unavailable when the app or bridge disconnects. The bridge publishes only these two values and availability to the broker; the local API token stays on the desktop.
