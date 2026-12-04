package chat.untethered.android

import android.app.Application
import android.graphics.Bitmap
import android.net.Uri
import org.json.JSONArray
import org.json.JSONObject
import org.matrix.rustcomponents.sdk.*
import uniffi.ruma_events.MessageLikeEventType
import uniffi.ruma_events.StateEventType

internal data class RoomRights(
    val post: Boolean,
    val react: Boolean,
    val name: Boolean,
    val topic: Boolean,
    val picture: Boolean,
    val alias: Boolean,
    val channels: Boolean,
    val powers: Boolean,
    val invite: Boolean,
    val kick: Boolean,
    val ban: Boolean,
) {
    val manage
        get() = name || topic || picture || alias || channels || powers || invite || kick || ban

    companion object {
        fun from(levels: RoomPowerLevels?, encrypted: Boolean): RoomRights {
            fun send(type: MessageLikeEventType) =
                levels?.canOwnUserSendMessage(
                    if (encrypted) MessageLikeEventType.RoomEncrypted else type
                ) == true
            fun state(type: StateEventType) = levels?.canOwnUserSendState(type) == true
            return RoomRights(
                send(MessageLikeEventType.RoomMessage),
                send(MessageLikeEventType.Reaction),
                state(StateEventType.RoomName),
                state(StateEventType.RoomTopic),
                state(StateEventType.RoomAvatar),
                state(StateEventType.RoomCanonicalAlias),
                state(StateEventType.SpaceChild),
                state(StateEventType.RoomPowerLevels),
                levels?.canOwnUserInvite() == true,
                levels?.canOwnUserKick() == true,
                levels?.canOwnUserBan() == true,
            )
        }
    }
}

internal val RoomMember.rank: Long
    get() = (powerLevel as? PowerLevel.Value)?.value ?: Long.MAX_VALUE

internal enum class ChannelKind {
    Space,
    Text,
    Voice,
}

internal enum class MemberAction {
    Invite,
    Revoke,
    Kick,
    Ban,
    Unban,
}

internal data class AuditEntry(
    val event: String,
    val actor: String,
    val label: String,
    val time: Long,
)

/**
 * Alter the homeserver's current document, so saving one field does not replace unrelated
 * permissions or state that changed while the form was open.
 */
internal class RoomAdmin(private val app: Application, private val client: Client) {
    private val api = MatrixEndpoint(client)
    private val me = client.userId()
    private val via = me.substringAfter(':')

    private fun state(room: String, type: String, key: String = "") =
        listOf("rooms", room, "state", type, key)

    private suspend fun readOptional(path: List<String>) =
        try {
            api.json("GET", path)
        } catch (e: MatrixHttpError) {
            if (e.code == 404) null else throw e
        }

    suspend fun create(
        name: String,
        parent: String?,
        kind: ChannelKind,
        readOnly: Boolean,
    ): String {
        require(name.isNotBlank() && name.length <= 255 && !name.any(Char::isISOControl))
        require(kind == ChannelKind.Space || parent != null)
        if (parent != null)
            matrixIo {
                checkNotNull(client.getRoom(parent)).use { r ->
                    require(
                        r.isSpace() &&
                            r.getPowerLevels().use {
                                it.canOwnUserSendState(StateEventType.SpaceChild)
                            }
                    )
                }
            }
        val initial = JSONArray()
        fun add(type: String, key: String, content: JSONObject) {
            initial.put(
                JSONObject().put("type", type).put("state_key", key).put("content", content)
            )
        }
        add("m.room.history_visibility", "", JSONObject().put("history_visibility", "joined"))
        val power = JSONObject().put("invite", 50)
        if (readOnly) restrict(power)
        val body =
            JSONObject()
                .put("name", name.trim())
                .put("visibility", "private")
                .put("preset", "private_chat")
                .put("power_level_content_override", power)
                .put("initial_state", initial)
        if (kind != ChannelKind.Text)
            body.put(
                "creation_content",
                JSONObject()
                    .put(
                        "type",
                        if (kind == ChannelKind.Space) "m.space" else "org.matrix.msc3417.call",
                    ),
            )
        if (kind == ChannelKind.Voice)
            power.put(
                "events",
                JSONObject()
                    .put("org.matrix.msc3401.call.member", 0)
                    .put("org.matrix.msc4143.rtc.slot", 0),
            )
        if (parent != null) {
            add(
                "m.space.parent",
                parent,
                JSONObject().put("via", JSONArray().put(via)).put("canonical", true),
            )
            add(
                "m.room.join_rules",
                "",
                JSONObject()
                    .put("join_rule", "restricted")
                    .put(
                        "allow",
                        JSONArray()
                            .put(
                                JSONObject().put("type", "m.room_membership").put("room_id", parent)
                            ),
                    ),
            )
        }
        if (kind != ChannelKind.Space)
            add("m.room.encryption", "", JSONObject().put("algorithm", "m.megolm.v1.aes-sha2"))
        return api.json("POST", listOf("createRoom"), body).getString("room_id")
    }

    suspend fun link(parent: String, child: String) {
        val path = state(parent, "m.space.child", child)
        val existing = readOptional(path) ?: JSONObject()
        if ((existing.optJSONArray("via")?.length() ?: 0) == 0)
            api.json("PUT", path, existing.put("via", JSONArray().put(via)))
    }

    suspend fun power(room: String): JSONObject = api.json("GET", state(room, POWER))

    suspend fun member(room: String, id: String) = matrixIo {
        checkNotNull(client.getRoom(room)).use { it.member(id) }
    }

    suspend fun topic(room: String) =
        readOptional(state(room, "m.room.topic"))?.optString("topic").orEmpty()

    suspend fun name(room: String, value: String) {
        require(value.isNotBlank())
        api.json("PUT", state(room, "m.room.name"), JSONObject().put("name", value.trim()))
    }

    suspend fun setTopic(room: String, value: String) {
        val path = state(room, "m.room.topic")
        val content = readOptional(path) ?: JSONObject()
        // A previous formatted topic must not override the new plain one.
        content.remove("m.topic")
        api.json("PUT", path, content.put("topic", value))
    }

    suspend fun picture(room: String, uri: Uri) {
        val url = matrixIo {
            val bitmap = StagedFiles.image(app, uri, 512)
            val bytes =
                java.io.ByteArrayOutputStream().use { out ->
                    bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)
                    out.toByteArray()
                }
            client.uploadMedia("image/png", bytes, null)
        }
        api.json("PUT", state(room, "m.room.avatar"), JSONObject().put("url", url))
    }

    suspend fun canonical(room: String, alias: String) {
        val value = alias.trim()
        require(
            value.startsWith('#') &&
                value.substringBefore(':').length > 1 &&
                value.substringAfter(':') == via &&
                !value.any(Char::isWhitespace)
        )
        val path = listOf("directory", "room", value)
        val resolved = readOptional(path)?.getString("room_id")
        if (resolved == null) api.json("PUT", path, JSONObject().put("room_id", room))
        else require(resolved == room)
        val canonical = state(room, "m.room.canonical_alias")
        val content = readOptional(canonical) ?: JSONObject()
        val former = content.optString("alias")
        val alternatives = content.optJSONArray("alt_aliases")
        val aliases = (0 until (alternatives?.length() ?: 0)).map { alternatives!!.getString(it) }
        content.put("alt_aliases", JSONArray((aliases + former).filter { it.isNotBlank() && it != value }.distinct()))
        api.json("PUT", canonical, content.put("alias", value))
    }

    suspend fun removeAlias(room: String, alias: String) {
        val path = listOf("directory", "room", alias)
        require(alias.startsWith('#') && alias.substringAfter(':') == via)
        require(readOptional(path)?.optString("room_id") == room)
        val canonical = state(room, "m.room.canonical_alias")
        val content = readOptional(canonical)
        if (content != null) {
            if (content.optString("alias") == alias) content.remove("alias")
            content.optJSONArray("alt_aliases")?.let { aliases ->
                content.put("alt_aliases", JSONArray((0 until aliases.length()).map(aliases::getString).filter { it != alias }))
            }
            api.json("PUT", canonical, content)
        }
        api.json("DELETE", path)
    }

    suspend fun posting(room: String, locked: Boolean) {
        val latest = power(room)
        if (locked) {
            require(!latest.has(RESTORE))
            restrict(latest)
        } else restore(latest)
        api.json("PUT", state(room, POWER), latest)
    }

    suspend fun threshold(room: String, field: String, expected: Long, level: Long) {
        require(field in thresholds && level in 0..100)
        val latest = power(room)
        check(required(latest, field) == expected) { "Permission changed" }
        val actor = member(room, me).rank
        require(level <= actor && expected <= actor)
        if (field.startsWith("m.")) events(latest).put(field, level) else latest.put(field, level)
        api.json("PUT", state(room, POWER), latest)
    }

    suspend fun assign(room: String, target: RoomMember, level: Long) {
        require(member(room,target.userId).membership == MembershipState.Join)
        val actor = member(room, me).rank
        val latest = power(room)
        val users = latest.optJSONObject("users") ?: JSONObject().also { latest.put("users", it) }
        val current = users.optLong(target.userId, latest.optLong("users_default", 0))
        require(
            target.userId != me &&
                target.rank == current &&
                current < actor &&
                level in 0..100 &&
                level <= actor
        )
        users.put(target.userId, level)
        api.json("PUT", state(room, POWER), latest)
    }

    suspend fun moderate(room: String, id: String, action: MemberAction, reason: String) =
        matrixIo {
            require(id.startsWith('@') && ':' in id && id != me)
            checkNotNull(client.getRoom(room)).use { r ->
                val note = reason.trim().ifBlank { null }
                when (action) {
                    MemberAction.Invite -> r.inviteUserById(id)
                    MemberAction.Kick,
                    MemberAction.Revoke -> r.kickUser(id, note)
                    MemberAction.Ban -> r.banUser(id, note)
                    MemberAction.Unban -> r.unbanUser(id, note)
                }
            }
        }

    suspend fun report(room: String, event: String, reason: String) {
        require(reason.isNotBlank())
        api.json(
            "POST",
            listOf("rooms", room, "report", event),
            JSONObject().put("reason", reason.trim()),
        )
    }

    suspend fun audit(room: String, from: String?): Pair<List<AuditEntry>, String?> {
        val types =
            listOf(
                POWER,
                "m.room.member",
                "m.space.child",
                "m.space.parent",
                "m.room.name",
                "m.room.topic",
                "m.room.avatar",
                "m.room.canonical_alias",
                "m.room.redaction",
            )
        val query =
            mutableMapOf(
                "dir" to "b",
                "limit" to "50",
                "filter" to JSONObject().put("types", JSONArray(types)).toString(),
            )
        from?.let { query["from"] = it }
        val page = api.json("GET", listOf("rooms", room, "messages"), params = query)
        return Preferences.objects(page.optJSONArray("chunk")).map { e ->
            val label =
                when (val type = e.getString("type")) {
                    "m.room.member" ->
                        "${e.getJSONObject("content").optString("membership")} · ${e.optString("state_key")}"
                    else ->
                        type +
                            e.optString("state_key")
                                .takeIf { it.isNotBlank() }
                                ?.let { " · $it" }
                                .orEmpty()
                }
            AuditEntry(
                e.getString("event_id"),
                e.optString("sender"),
                label,
                e.optLong("origin_server_ts"),
            )
        } to page.optString("end").takeIf { !page.isNull("end") && it.isNotBlank() && it != from }
    }

    companion object {
        const val RESTORE = "com.untethered.posting_restore.v1"
        private const val POWER = "m.room.power_levels"
        private val posts = listOf("m.room.message", "m.room.encrypted", "m.sticker", "m.reaction")
        val thresholds =
            listOf(
                "invite",
                "kick",
                "ban",
                "redact",
                "m.room.message",
                "m.room.encrypted",
                "m.reaction",
                "m.room.pinned_events",
                "m.room.power_levels",
                "m.room.name",
                "m.room.topic",
                "m.space.child",
            )

        fun required(doc: JSONObject, field: String): Long {
            if (!field.startsWith("m.")) return doc.optLong(field, if (field == "invite") 0 else 50)
            val default = if (field in posts) doc.optLong("events_default", 0) else doc.optLong("state_default", 50)
            return doc.optJSONObject("events")?.optLong(field, default) ?: default
        }

        private fun events(doc: JSONObject) =
            doc.optJSONObject("events") ?: JSONObject().also { doc.put("events", it) }

        private fun restrict(doc: JSONObject) {
            val level = maxOf(50, Math.addExact(doc.optLong("users_default", 0), 1L))
            val saved = JSONObject().put("level", level)
            if (doc.optLong("events_default", 0) < level) {
                saved.put("events_default", doc.opt("events_default") ?: JSONObject.NULL)
                doc.put("events_default", level)
            }
            val before = JSONObject()
            val events = doc.optJSONObject("events")
            for (type in posts) if (events?.has(type) == true && events.getLong(type) < level) {
                before.put(type, events.get(type))
                events.put(type, level)
            }
            doc.put(RESTORE, saved.put("events", before))
        }

        private fun restore(doc: JSONObject) {
            val saved = doc.getJSONObject(RESTORE)
            val locked = saved.getLong("level")
            require(locked >= 50)
            if (saved.has("events_default") && doc.optLong("events_default") == locked) {
                if (saved.isNull("events_default")) doc.remove("events_default")
                else {
                    require(saved.getLong("events_default") < locked)
                    doc.put("events_default", saved.get("events_default"))
                }
            }
            val before = saved.getJSONObject("events")
            for (type in before.keys()) {
                require(type in posts && before.getLong(type) < locked)
                val events = doc.optJSONObject("events")
                if (events?.optLong(type) == locked) events.put(type, before.get(type))
            }
            doc.remove(RESTORE)
        }
    }
}
