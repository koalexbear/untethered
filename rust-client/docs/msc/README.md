# MSC drafts

ROADMAP's "Matrix support" rule 6: a format Untethered invents gets a
Matrix spec proposal under our own unstable name, so other clients can
adopt it. These are those proposals, one per format, following the
[matrix-spec-proposals template](https://github.com/matrix-org/matrix-spec-proposals/blob/main/proposals/0000-proposal-template.md).

**They are drafts, not yet submitted.** None has an MSC number; files are
named after what they describe. Each describes what Untethered sends and
reads today, names the code that does it, and proposes stable names. When
one is submitted, its pull request number becomes its MSC number; note it
here.

| Draft | What | Where it lives | Name in use | Step |
|---|---|---|---|---|
| [space-folders.md](space-folders.md) | Folders of spaces in the server rail | global account data | `io.github.koalexbear.untethered.space_folders` | N8 |
| [space-banner.md](space-banner.md) | A space's banner picture | state event | `io.github.koalexbear.untethered.banner` | C1 |
| [role-names.md](role-names.md) | Names and colours for power levels | state event on the space | `io.github.koalexbear.untethered.roles` | C2 |
| [profile-fields.md](profile-fields.md) | Profile banner, bio and accent colour | profile fields (MSC4133) | `io.github.koalexbear.untethered.banner`, `.bio`, `.accent` | M15 |
| [call-participant-state.md](call-participant-state.md) | Deafen state in calls | LiveKit data packet topic | `io.untethered.call.state` | U3 |
| [account-preferences.md](account-preferences.md) | Read receipts public or private, typing notices, Compact display | global account data | `io.github.koalexbear.untethered.read_receipts`, `.typing_notices`, `.appearance` | S1 |
| [saved-status.md](saved-status.md) | Online, idle or invisible, and the custom status, for all devices | global account data | `io.github.koalexbear.untethered.status` | N4 |
| [space-notifications.md](space-notifications.md) | A space's notification setting, kept as push rules on its rooms | room account data on the space, push rule IDs | `com.untethered.space_alerts.v1` | README "Space alerts" |
| [posting-restore.md](posting-restore.md) | What "Make read-only" changed, to restore it | key in `m.room.power_levels` | `com.untethered.posting_restore.v1` | README "Room posting permissions" |

Formats Untethered uses but didn't invent (MSC3230 space order, MSC2545
image packs and Cinny's `im.ponies.user_emotes`, MatrixRTC's events,
Element's `org.matrix.preview_urls`, `m.marked_unread` and so on) aren't
here. Local settings files and browser storage keys aren't Matrix formats.

## Where a draft should give way

- **Profile banner and bio:** MSC4427 (profile banners) and MSC4440
  (profile biography) are open and cover the same ground. Untethered should
  move to their names when they settle; only the accent colour needs a
  proposal of its own.
- **Role names:** Cinny's `in.cinny.room.power_level_tags` is nearly the
  same format, per room rather than per space. Reconcile with Cinny before
  submitting.
- **Space folders:** Cinny keeps folders in `in.cinny.spaces`, mixed with
  its own order. Ours keeps order in MSC3230, as Element does. Worth asking
  Cinny before submitting.
- **Compact display** (`.appearance`) is a client presentation choice and
  isn't proposed for the spec; it is recorded so its name is on file.

## Open questions for the user

1. **Three namespaces are in use.** ROADMAP rule 2 says
   `io.github.koalexbear.untethered.*`, and most names follow it. The
   LiveKit topic is `io.untethered.call.state`, and the space alert
   preference, its push rule IDs and the posting restore record are
   `com.untethered.*.v1`, the namespace S1 migrated read receipts and
   typing notices away from. Unstable prefixes are meant to be reverse-DNS
   names their author controls: `io.github.koalexbear` qualifies
   (koalexbear.github.io); nothing says the project holds `untethered.io`
   or `untethered.com`. Move the `io.untethered` and `com.untethered` names
   under rule 2's namespace, before or along with submitting? Each needs a
   migration: space alerts touch room account data on every space and
   rewrite push rules; the restore record sits in rooms' power levels; the
   call topic must be sent and accepted under both names while older
   Untethered versions are in calls. Nothing was renamed here.
2. **`io.github.koalexbear.untethered.banner` names two things:** the space
   banner state event and the profile banner field. They can't collide, but
   it reads as one format. The drafts propose different stable names.
3. **Old names in other docs and fixtures:** `scripts/qa_read_state.py`
   still waits for `com.untethered.read_receipts.v1`, which Untethered no
   longer writes since S1 (the fixture probably fails at that step);
   `scripts/replies-element.md` and `rust-client/docs/matrix-sdk-migration.md`
   still name the old read receipt and typing notice keys.
4. **Stable names** in the drafts (`m.space_folders`, `m.room.banner`,
   `m.room.power_level_names`, `m.accent_color`, `m.rtc.participant_state`,
   `m.read_receipt_preference`, `m.typing_notice_preference`,
   `m.presence_preference`, `m.space_notifications`, `m.posting_restore`)
   are suggestions for review, not settled.
5. **Fix before submitting:** the folder event drops fields it doesn't know
   when Untethered rewrites it, and its colour reader takes short forms such
   as `#fff`, where role and accent colours require exactly six hex digits.
6. **Which to submit first?** Suggested: the space banner and the accent
   colour (small, no overlap), then role names after talking to Cinny.
