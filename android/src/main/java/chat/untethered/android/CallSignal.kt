package chat.untethered.android

import android.net.Uri
import android.util.Base64
import java.io.IOException
import java.security.SecureRandom
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.suspendCancellableCoroutine
import okhttp3.Call
import okhttp3.Callback
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import org.json.JSONArray
import org.json.JSONObject
import org.matrix.rustcomponents.sdk.*
import uniffi.ruma_events.stateEventTypeFromString

internal const val CALL_MEMBER = "org.matrix.msc3401.call.member"
internal const val CALL_RING = "org.matrix.msc4075.rtc.notification"
internal const val CALL_KEY = "io.element.call.encryption_keys"
internal const val CALL_SLOT = "m.call#ROOM"
private const val SLOT_EVENT = "org.matrix.msc4143.rtc.slot"

internal data class CallPeer(
    val user: String,
    val device: String,
    val member: String,
    val created: Long,
    val focus: String,
) {
    val identity
        get() = "$user:$device"
}

internal data class CallOffer(
    val room: String,
    val event: String,
    val caller: String,
    val membership: String,
    val expires: Long,
    val roomMention: Boolean,
    val device: String? = null,
    val created: Long? = null,
    val video: Boolean = false,
)

internal class CallFailure(val explanation: String) : Exception(explanation)

internal class CallTicket(val url: String, val jwt: String)

private val callHttp = OkHttpClient.Builder()
    .followRedirects(false)
    .connectTimeout(8, TimeUnit.SECONDS)
    .callTimeout(20, TimeUnit.SECONDS)
    .build()

// Hanging up must release capture even when another service hasn't answered.
// Neither OpenID nor discovery requests may be redirected to a different URL.
private suspend fun callJson(url: String, body: JSONObject? = null): JSONObject =
    suspendCancellableCoroutine { continuation ->
        val request = Request.Builder().url(url)
        if (body != null) request.post(body.toString().toRequestBody("application/json".toMediaType()))
        val call = callHttp.newCall(request.build())
        continuation.invokeOnCancellation { call.cancel() }
        call.enqueue(object : Callback {
            override fun onFailure(call: Call, e: IOException) {
                continuation.resumeWith(Result.failure(e))
            }

            override fun onResponse(call: Call, response: Response) {
                continuation.resumeWith(runCatching {
                    response.use {
                        if (!it.isSuccessful) throw IOException("Call server request failed.")
                        val source = it.body?.source() ?: throw IOException("Empty response.")
                        if (source.request(1_048_577L)) throw IOException("Oversized response.")
                        JSONObject(source.readUtf8())
                    }
                })
            }
        })
    }

private fun validService(value: String, local: Boolean): Boolean {
    val uri = Uri.parse(value)
    return uri.allowedServer() && (uri.scheme == "https" || local) &&
        uri.query == null && uri.fragment == null && '\\' !in value &&
        runCatching { java.net.URI(value).host != null }.getOrDefault(false)
}

internal fun mediaUrl(address: String, local: Boolean): String {
    val uri = Uri.parse(address)
    val secure = when (uri.scheme) {
        "wss", "https" -> true
        "ws", "http" -> false
        else -> throw CallFailure("Unsupported call server URL.")
    }
    require((secure || local) && uri.fragment == null && '\\' !in address &&
        java.net.URI(address).host != null &&
        uri.buildUpon().scheme(if (secure) "https" else "http").build().allowedServer())
    return uri.buildUpon().scheme(if (secure) "wss" else "ws").build().toString()
}

/**
 * Room state identifies each publisher's service. Only a service independently
 * advertised by the publisher's homeserver may receive an OpenID token.
 */
internal class CallSignal(val client: Client, val room: Room, private val video: Boolean = false) {
    val user = client.userId()
    val device = client.deviceId()
    val identity = "$user:$device"
    val id = room.id()
    private val stateKey = "_${user}_${device}_m.call"
    private val created = System.currentTimeMillis()
    private var delayId: String? = null
    private var joined = false
    lateinit var focus: String
        private set
    private val homeserver = Uri.parse(client.session().homeserverUrl)
    private val localServer = homeserver.host in setOf("localhost", "127.0.0.1")

    suspend fun authorize(): CallTicket {
        if (
            client.encryption().use { it.verificationState() } != VerificationState.VERIFIED ||
                room.membership() != Membership.JOINED ||
                !room.isEncrypted()
        )
            throw CallFailure("Calls require a verified device in a joined, encrypted room.")
        focus = discoverFocus()
        return ticket(focus, localServer, primary = true)
    }

    suspend fun subscribe(service: String, publisher: String): CallTicket {
        val domain = publisher.substringAfter(':')
        val sameServer = domain == user.substringAfter(':')
        val local = sameServer && localServer
        require(validService(service, local))
        val base = if (sameServer) homeserver else Uri.parse("https://$domain")
        require(base.allowedServer() && (local || base.scheme == "https"))
        if (service !in advertised(base)) throw CallFailure("Unconfirmed participant call service.")
        return ticket(service, local, primary = false)
    }

    private suspend fun ticket(service: String, local: Boolean, primary: Boolean): CallTicket {
        val openid = client.requestOpenidToken()
        val json = if (primary) JSONObject().put("room", id).put("device_id", device)
            else JSONObject().put("room_id", id).put("slot_id", CALL_SLOT)
                .put("member", JSONObject().put("id", identity).put("claimed_user_id", user)
                    .put("claimed_device_id", device))
        json.put(
            "openid_token",
            JSONObject()
                .put("access_token", openid.accessToken)
                .put("matrix_server_name", openid.matrixServerName)
                .put("token_type", openid.tokenType)
                .put("expires_in", openid.expiresInSeconds.toLong()),
        )
        val endpoint = if (primary) "sfu/get" else "get_token"
        val reply = try {
            callJson("$service/$endpoint", json)
        } catch (_: IOException) {
            throw CallFailure("Call server authorization failed.")
        }
        return CallTicket(mediaUrl(reply.getString("url"), local), reply.getString("jwt"))
    }

    private suspend fun advertised(base: Uri): List<String> {
        val url = base.buildUpon().path("/.well-known/matrix/client").clearQuery().fragment(null).build()
        val data = callJson(url.toString())
        return services(data.optJSONArray("org.matrix.msc4143.rtc_foci") ?: return emptyList())
    }

    private fun services(foci: JSONArray) = (0 until foci.length()).mapNotNull { i ->
        foci.optJSONObject(i)?.takeIf { it.optString("type") == "livekit" }
            ?.optString("livekit_service_url")?.takeIf { validService(it, localServer) }?.trimEnd('/')
    }

    private suspend fun discoverFocus(): String {
        val transports =
            try {
                client.discoverRtcTransports().orEmpty()
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                emptyList()
            }
        transports
            .filterIsInstance<RtcTransport.LiveKit>()
            .mapNotNull { it.serviceUrl }
            .firstOrNull { validService(it, localServer) }
            ?.let {
                return it.trimEnd('/')
            }

        // Older Element Call deployments advertise only the unstable well-known
        // field. Fetch discovery without credentials; never use a room-provided URL.
        val canonical = Uri.parse("https://${user.substringAfter(':')}")
        for (base in listOf(homeserver, canonical).distinctBy { it.authority }) {
            if (!validService(base.toString(), localServer)) continue
            try {
                advertised(base).firstOrNull()?.let { return it }
            } catch (_: java.io.IOException) {
                // Try the canonical server name if it differs from the client API.
            } catch (_: org.json.JSONException) {
                // Some homeservers serve HTML instead of a discovery document.
            }
        }
        throw CallFailure("No supported MatrixRTC LiveKit service advertised.")
    }

    suspend fun openSlot() {
        val existing =
            room.stateEvents(stateEventTypeFromString(SLOT_EVENT)).find { it.stateKey == CALL_SLOT }
        val slot = existing?.let { JSONObject(it.contentJson) } ?: JSONObject()
        if (
            slot.optString("status") == "open" &&
                slot.optJSONObject("application")?.optString("type") == "m.call" &&
                slot.optJSONObject("encryption")?.optString("type") ==
                    "org.matrix.msc4143.per_member"
        )
            return
        slot
            .put("application", JSONObject().put("type", "m.call"))
            .put("status", "open")
            .put("encryption", JSONObject().put("type", "org.matrix.msc4143.per_member"))
        room.sendStateEventRaw(SLOT_EVENT, CALL_SLOT, slot.toString())
    }

    suspend fun join(): String {
        delayId?.let {
            client.updateDelayedEvent(it, DelayedEventUpdateAction.CANCEL)
            delayId = null
        }
        val content =
            JSONObject()
                .put("application", "m.call")
                .put("scope", "m.room")
                .put("call_id", "")
                .put("m.call.intent", if (video) "video" else "audio")
                .put("device_id", device)
                .put("membershipID", identity)
                .put("created_ts", created)
                .put("expires", 300_000 + (System.currentTimeMillis() - created).coerceAtLeast(0))
                .put(
                    "focus_active",
                    JSONObject().put("type", "livekit").put("focus_selection", "multi_sfu"),
                )
                .put(
                    "foci_preferred",
                    JSONArray()
                        .put(JSONObject().put("type", "livekit").put("livekit_service_url", focus)),
                )
        joined = true
        val event = room.sendStateEventRaw(CALL_MEMBER, stateKey, content.toString())
        delayId = room.sendDelayedStateEvent(CALL_MEMBER, stateKey, "{}", 16_000u)
        return event
    }

    suspend fun heartbeat() =
        client.updateDelayedEvent(checkNotNull(delayId), DelayedEventUpdateAction.RESTART)

    suspend fun leave() {
        if (!joined) return
        val delay = delayId
        if (
            delay == null ||
                runCatching { client.updateDelayedEvent(delay, DelayedEventUpdateAction.SEND) }
                    .isFailure
        )
            room.sendStateEventRaw(CALL_MEMBER, stateKey, "{}")
    }

    suspend fun joinedUsers(): Set<String> =
        MatrixEndpoint(client)
            .json("GET", listOf("rooms", id, "joined_members"))
            .getJSONObject("joined")
            .keys()
            .asSequence()
            .toSet()

    // Keep presentation data out of CallPeer equality: a rename is not
    // a membership change and must not interrupt a call or rotate keys.
    var names: Map<String, String> = emptyMap()
        private set

    private var ownName: String? = null

    suspend fun roster(): Map<CallPeer, String> {
        if (room.membership() != Membership.JOINED) throw CallFailure("You left the call room.")
        val peers = mutableMapOf<CallPeer, String>()
        val labels = mutableMapOf<String, String>()
        for (e in room.stateEvents(stateEventTypeFromString(CALL_MEMBER))) {
            val c = JSONObject(e.contentJson)
            val peerDevice = c.optString("device_id")
            val since = c.optLong("created_ts", e.timestamp?.toLong() ?: 0)
            val age = System.currentTimeMillis() - since
            if (
                c.optString("application") != "m.call" ||
                    c.optString("scope") != "m.room" ||
                    c.optString("call_id", "?") != "" ||
                    peerDevice.isBlank() ||
                    peerDevice == "*" ||
                    e.stateKey != "_${e.sender}_${peerDevice}_m.call" ||
                    age !in -60_000L until c.optLong("expires", 14_400_000L) ||
                    e.stateKey == stateKey
            )
                continue
            val foci = c.optJSONArray("foci_preferred") ?: continue
            val publisher = services(foci).firstOrNull() ?: continue
            val member = room.member(e.sender)
            if (member.membership != MembershipState.Join) continue
            labels[e.sender] = member.displayName?.takeIf(String::isNotBlank) ?: e.sender
            val peer =
                CallPeer(
                    e.sender,
                    peerDevice,
                    c.optString("membershipID", "${e.sender}:$peerDevice"),
                    since,
                    publisher,
                )
            peers[peer] = e.eventId ?: continue
        }
        // Ours too: the colour game numbers players whose names start alike.
        ownName = ownName ?: room.member(user).displayName?.takeIf(String::isNotBlank) ?: user
        names = labels + (user to checkNotNull(ownName))
        return peers
    }

    suspend fun ring(membership: String, others: Set<String>): String {
        val mentions =
            if (others.size == 1) JSONObject().put("user_ids", JSONArray(others.toList()))
            else JSONObject().put("room", true).put("user_ids", JSONArray())
        val body =
            JSONObject()
                .put("slot_id", CALL_SLOT)
                .put("notification_type", "ring")
                .put("m.mentions", mentions)
                .put(
                    "m.relates_to",
                    JSONObject().put("rel_type", "m.reference").put("event_id", membership),
                )
                .put("m.call.intent", if (video) "video" else "audio")
                .put("sender_ts", System.currentTimeMillis())
                .put("lifetime", 45_000)
                .put("msc4354_sticky_key", CALL_SLOT)
        return room.sendRaw(CALL_RING, body.toString())
    }

    suspend fun sendKey(key: ByteArray, targets: Set<CallPeer>): Boolean {
        if (targets.isEmpty()) return true
        val entry =
            JSONObject().put("index", 0).put("key", Base64.encodeToString(key, Base64.NO_WRAP))
        val body =
            JSONObject()
                .put("room_id", id)
                .put("member_id", identity)
                .put("member", JSONObject().put("id", identity).put("claimed_device_id", device))
                .put("media_key", entry)
                .put("keys", entry)
        return client
            .sendEncryptedToDeviceMessage(
                CALL_KEY,
                targets.groupBy({ it.user }, { it.device }),
                body.toString(),
            )
            .failures
            .isEmpty()
    }

    companion object {
        fun freshKey() = ByteArray(32).also { SecureRandom().nextBytes(it) }

        fun offer(room: String, me: String, event: RoomMessageLikeEvent): CallOffer? {
            val now = System.currentTimeMillis()
            if (event.encryptionInfo?.senderId != event.sender || event.sender == me) return null
            val body = JSONObject(event.contentJson)
            val ts = event.timestamp.toLong()
            val lifetime = body.optLong("lifetime", 0).coerceIn(0, 45_000)
            val expires = minOf(ts, body.optLong("sender_ts", ts)) + lifetime
            if (
                expires <= now ||
                    ts > now + 5_000 ||
                    body.optString("notification_type") != "ring" ||
                    body.optString("m.call.intent") !in setOf("audio", "video") ||
                    body.optString("slot_id", CALL_SLOT) != CALL_SLOT
            )
                return null
            val mentions = body.optJSONObject("m.mentions") ?: return null
            val ids = mentions.optJSONArray("user_ids")
            val direct = (0 until (ids?.length() ?: 0)).any { ids?.optString(it) == me }
            if (!direct && !mentions.optBoolean("room")) return null
            val rel = body.optJSONObject("m.relates_to") ?: return null
            if (
                rel.optString("rel_type") != "m.reference" ||
                    !rel.optString("event_id").startsWith('$')
            )
                return null
            return CallOffer(
                room,
                event.eventId,
                event.sender,
                rel.getString("event_id"),
                expires,
                !direct,
                video = body.optString("m.call.intent") == "video",
            )
        }
    }
}
