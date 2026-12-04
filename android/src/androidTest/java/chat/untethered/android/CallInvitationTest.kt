package chat.untethered.android

import androidx.test.ext.junit.runners.AndroidJUnit4
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.matrix.rustcomponents.sdk.EventEncryptionInfo
import org.matrix.rustcomponents.sdk.RoomMessageLikeEvent
import org.matrix.rustcomponents.sdk.ShieldState
import uniffi.ruma_events.messageLikeEventTypeFromString

@RunWith(AndroidJUnit4::class)
class CallInvitationTest {
    @Test
    fun onlyFreshAddressedEncryptedRingsOfferAnAnswer() {
        val now = System.currentTimeMillis()
        val me = "@listener:example.org"
        val caller = "@caller:example.org"
        val body =
            JSONObject()
                .put("notification_type", "ring")
                .put("m.call.intent", "audio")
                .put("m.mentions", JSONObject().put("user_ids", JSONArray().put(me)))
                .put("sender_ts", now)
                .put("lifetime", 45_000)
                .put(
                    "m.relates_to",
                    JSONObject().put("rel_type", "m.reference").put("event_id", "\$member"),
                )
        val encryption =
            EventEncryptionInfo(caller, "CALLER", null, null, ShieldState.None, ShieldState.None)
        val ring =
            RoomMessageLikeEvent(
                messageLikeEventTypeFromString(CALL_RING),
                "\$ring",
                caller,
                now.toULong(),
                body.toString(),
                encryption,
            )
        fun parse(event: RoomMessageLikeEvent) = CallSignal.offer("!dm:example.org", me, event)
        assertEquals("\$member", parse(ring)?.membership)
        assertNull(parse(ring.copy(encryptionInfo = null)))
        assertNull(parse(ring.copy(sender = me)))
        assertNull(parse(ring.copy(contentJson = body.put("sender_ts", now - 60_000).toString())))
        body
            .put("sender_ts", now)
            .put("m.mentions", JSONObject().put("user_ids", JSONArray().put(caller)))
        assertNull(parse(ring.copy(contentJson = body.toString())))
    }
}
