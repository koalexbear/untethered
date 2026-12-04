package chat.untethered.android

import android.app.Application
import android.graphics.BitmapFactory
import android.net.Uri
import org.json.JSONArray
import org.json.JSONObject
import org.matrix.rustcomponents.sdk.*
import uniffi.ruma_events.stateEventTypeFromString

internal data class PackId(val room: String?, val type: String, val key: String = "")

internal data class PackImage(
    val code: String,
    val url: String,
    val body: String,
    val info: String?,
    val emoji: Boolean,
    val sticker: Boolean,
)

internal data class ImagePack(
    val id: PackId,
    val name: String,
    val items: List<PackImage>,
    val editable: Boolean,
)

internal class ImagePacks(private val app: Application, private val client: Client) {
    private val api = MatrixEndpoint(client)
    private val me = client.userId()

    private fun path(id: PackId) =
        id.room?.let { listOf("rooms", it, "state", id.type, id.key) }
            ?: listOf("user", me, "account_data", id.type)

    private suspend fun content(id: PackId) =
        try {
            api.json("GET", path(id))
        } catch (e: MatrixHttpError) {
            if (e.code == 404) JSONObject() else throw e
        }

    suspend fun available(room: Channel?, places: List<Channel>): List<ImagePack> {
        val personal = PackId(null, PERSONAL)
        val result = mutableListOf(parse(personal, content(personal), "Personal", true))
        if (room == null) return result
        val everywhere = matrixIo {
            listOf("m.image_pack.rooms", "im.ponies.emote_rooms")
                .flatMap { kind ->
                    val rooms =
                        client.accountData(kind)?.let(::JSONObject)?.optJSONObject("rooms")
                            ?: JSONObject()
                    rooms
                        .keys()
                        .asSequence()
                        .flatMap { r ->
                            rooms.optJSONObject(r)?.keys()?.asSequence()?.map { r to it }
                                ?: emptySequence()
                        }
                        .toList()
                }
                .toSet()
        }
        // Navigation does not determine pack visibility: a room opened from
        // search or a notification still inherits its joined ancestor spaces.
        val ancestors = matrixIo {
            val parents = mutableMapOf<String, MutableList<String>>()
            for (space in places.filter { it.space && !it.invited }) client
                .getRoom(space.id)
                ?.use { r ->
                    for (e in r.stateEvents(uniffi.ruma_events.StateEventType.SpaceChild)) {
                        if ((JSONObject(e.contentJson).optJSONArray("via")?.length() ?: 0) > 0)
                            parents.getOrPut(e.stateKey) { mutableListOf() }.add(space.id)
                    }
                }
            val found = mutableSetOf(room.id)
            val queue = ArrayDeque(listOf(room.id))
            while (queue.isNotEmpty()) for (p in parents[queue.removeFirst()].orEmpty()) if (
                found.add(p)
            )
                queue.add(p)
            found
        }
        for (rid in ancestors + everywhere.map { it.first }) {
            val place = places.firstOrNull { it.id == rid && !it.invited } ?: continue
            matrixIo {
                client.getRoom(rid)?.use { r ->
                    for (kind in listOf(STABLE, UNSTABLE)) {
                        val ty = stateEventTypeFromString(kind)
                        val edit = r.getPowerLevels().use { it.canOwnUserSendState(ty) }
                        for (e in r.stateEvents(ty)) {
                            if (rid !in ancestors && (rid to e.stateKey) !in everywhere) continue
                            result +=
                                parse(
                                    PackId(rid, kind, e.stateKey),
                                    JSONObject(e.contentJson),
                                    place.name,
                                    edit,
                                )
                        }
                        if (
                            rid in ancestors &&
                                kind == STABLE &&
                                result.none { it.id == PackId(rid, kind) } &&
                                edit
                        )
                            result += ImagePack(PackId(rid, kind), place.name, emptyList(), true)
                    }
                }
            }
        }
        return result
    }

    suspend fun edit(
        pack: ImagePack,
        old: PackImage?,
        code: String?,
        uri: Uri?,
        emoji: Boolean,
        sticker: Boolean,
    ) {
        require(pack.editable)
        if (code != null) require(code.matches(Regex("[A-Za-z0-9_+-]{1,64}")) && (emoji || sticker))
        val uploaded = uri?.let { upload(it) }
        val doc = content(pack.id)
        val images = doc.optJSONObject("images") ?: JSONObject().also { doc.put("images", it) }
        val entry =
            old?.let {
                val current = images.getJSONObject(it.code)
                check(current.getString("url") == it.url) { "Image changed" }
                current
            } ?: JSONObject()
        if (code != old?.code && code != null) require(!images.has(code))
        if (old != null) images.remove(old.code)
        if (code != null) {
            if (uploaded != null) entry.put("url", uploaded.first).put("info", uploaded.second)
            require(entry.optString("url").startsWith("mxc://"))
            entry.put(
                "usage",
                JSONArray().apply {
                    if (emoji) put("emoticon")
                    if (sticker) put("sticker")
                },
            )
            images.put(code, entry)
        }
        api.json("PUT", path(pack.id), doc)
    }

    suspend fun upload(uri: Uri): Pair<String, JSONObject> = matrixIo {
        val picked = PickedFile.inspect(app.contentResolver, uri)
        require(picked.mime in setOf("image/png", "image/jpeg", "image/gif", "image/webp"))
        val bytes =
            checkNotNull(app.contentResolver.openInputStream(uri)).use { input ->
                val out = java.io.ByteArrayOutputStream()
                val buffer = ByteArray(8192)
                while (true) {
                    val n = input.read(buffer)
                    if (n < 0) break
                    require(out.size() + n <= 1_048_576)
                    out.write(buffer, 0, n)
                }
                out.toByteArray()
            }
        val info = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, info)
        require(info.outWidth > 0 && info.outHeight > 0 && info.outMimeType == picked.mime)
        client.uploadMedia(picked.mime, bytes, null) to
            JSONObject()
                .put("mimetype", picked.mime)
                .put("w", info.outWidth)
                .put("h", info.outHeight)
                .put("size", bytes.size)
    }

    suspend fun sticker(room: String, image: PackImage, thread: String?, reply: String?) =
        matrixIo {
            require(image.sticker)
            val body =
                JSONObject()
                    .put("url", image.url)
                    .put("body", image.body.ifBlank { ":${image.code}:" })
                    .put("info", image.info?.let(::JSONObject) ?: JSONObject())
            val relation = JSONObject()
            if (thread != null)
                relation
                    .put("rel_type", "m.thread")
                    .put("event_id", thread)
                    .put("is_falling_back", reply == null)
            (reply ?: thread)?.let {
                relation.put("m.in_reply_to", JSONObject().put("event_id", it))
            }
            if (relation.length() > 0) body.put("m.relates_to", relation)
            checkNotNull(client.getRoom(room)).use { it.sendRaw("m.sticker", body.toString()) }
        }

    private fun parse(id: PackId, doc: JSONObject, fallback: String, editable: Boolean): ImagePack {
        val meta = doc.optJSONObject("pack")
        val images = doc.optJSONObject("images") ?: JSONObject()
        val items =
            images
                .keys()
                .asSequence()
                .sorted()
                .mapNotNull { code ->
                    val image = images.optJSONObject(code) ?: return@mapNotNull null
                    val url = image.optString("url")
                    if (!url.startsWith("mxc://") || code.isBlank() || code.any(Char::isWhitespace))
                        return@mapNotNull null
                    val usage = image.optJSONArray("usage") ?: meta?.optJSONArray("usage")
                    val uses = (0 until (usage?.length() ?: 0)).map { usage!!.optString(it) }
                    PackImage(
                        code,
                        url,
                        image.optString("body"),
                        image.optJSONObject("info")?.toString(),
                        uses.isEmpty() || "emoticon" in uses,
                        uses.isEmpty() || "sticker" in uses,
                    )
                }
                .toList()
        return ImagePack(
            id,
            meta?.optString("display_name")?.ifBlank { fallback } ?: fallback,
            items,
            editable,
        )
    }

    companion object {
        const val PERSONAL = "im.ponies.user_emotes"
        const val STABLE = "m.room.image_pack"
        const val UNSTABLE = "im.ponies.room_emotes"
    }
}
