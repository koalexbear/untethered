# Verify room-scoped local search

Build the native debug client and use the [Element interoperability test
environment](replies-element.md). From the checkout:

```sh
cargo build --locked --manifest-path rust-client/Cargo.toml
ELEMENT_WEB_DIR=/path/to/element-v1.12.35 \
  /path/to/qa/venv/bin/python scripts/test-media-interop.py --room-search
```

Element sends a reply, changes its wording to “Saffron comet launch,” and
adds 150 newer messages. A second encrypted room contains “Saffron comet
diversion.” The fixture checks that the native device decrypted both, then
restarts Untethered and scrolls away from the bottom of the
recent timeline. It records the visible ledger rows and their pixel positions.

Searching the retired wording must return no matches, and the panel must say
it searched this room alone, on this device, from its start (“Encrypted, on
this device only: #media-proof from its start”; N7 replaced the old message
count with this line). Searching “saffron comet” must return the edited reply
alone. A loopback proxy checks that searching makes no Matrix search, event
lookup or context request.

While the results show, three messages arrive and an offscreen row above
the bookmark grows to five lines. **Return to timeline** must restore the
same ledger row within one pixel of its prior place in the timeline. If the room was read before,
the new messages bring the “3 new messages since …” banner, which sits
above the timeline and moves it down by its height (35 px): the row moves
with it.

Searching again and opening the hit must scroll the room’s own timeline to
the **base reply** with its edited body, highlighted as the search match,
with the quoted parent and the neighboring message. A reply the timeline
already holds is scrolled to; otherwise the only `/context` request must be
for the base reply, never the edit. Opening Search again must show the same
result, and opening it again must jump to it again.
