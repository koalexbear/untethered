package chat.untethered.android

import android.app.Application
import android.net.Uri
import androidx.compose.runtime.*
import androidx.compose.ui.graphics.Color
import org.json.JSONArray
import org.json.JSONObject
import org.matrix.rustcomponents.sdk.*
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.ruma_events.StateEventType
import uniffi.matrix_sdk_base.EncryptionState

internal enum class PhoneTheme(val rail: Long, val side: Long, val chat: Long, val input: Long,
                              val strong: Long, val normal: Long, val muted: Long, val brand: Long) {
    Dark(0xff1e1f22,0xff2b2d31,0xff313338,0xff383a40,0xfff2f3f5,0xffdbdee1,0xffb5bac1,0xffb7bcff),
    Light(0xffe3e5e8,0xfff2f3f5,0xffffffff,0xffebedef,0xff060607,0xff313338,0xff5c5e66,0xff4752c4),
    Ash(0xff2a2b30,0xff323338,0xff393a40,0xff44454c,0xfff2f3f5,0xffdbdee1,0xffbdc1c8,0xffb7bcff),
    Onyx(0xff000000,0xff0a0a0c,0xff111214,0xff1e1f22,0xfff2f3f5,0xffdbdee1,0xffb5bac1,0xffb7bcff)
}
internal val LocalPalette = staticCompositionLocalOf { PhoneTheme.Dark }
internal val Rail: Color @Composable get() = Color(LocalPalette.current.rail)
internal val Side: Color @Composable get() = Color(LocalPalette.current.side)
internal val Chat: Color @Composable get() = Color(LocalPalette.current.chat)
internal val Input: Color @Composable get() = Color(LocalPalette.current.input)
internal val Strong: Color @Composable get() = Color(LocalPalette.current.strong)
internal val Normal: Color @Composable get() = Color(LocalPalette.current.normal)
internal val Muted: Color @Composable get() = Color(LocalPalette.current.muted)
internal val BrandText: Color @Composable get() = Color(LocalPalette.current.brand)

internal class Preferences(private val app: Application, private val client: Client) {
    private val api = MatrixEndpoint(client)
    var compact by mutableStateOf(false); private set
    var publicReads by mutableStateOf(false); private set
    var typing by mutableStateOf(false); private set
    var previews by mutableStateOf(true); private set
    var roomPreviews by mutableStateOf(false); private set
    private var previewRoom: String? = null
    private var encryptedPreviewOptIn = false
    private var previewRevision = 0L
    var dnd by mutableStateOf<Boolean?>(null); private set
    var keywords by mutableStateOf(emptyMap<String, String>()); private set
    private val previewCache = android.util.LruCache<String, String>(80)

    suspend fun refresh() {
        val values = matrixIo {
            listOf(APPEARANCE, READ, TYPING, PREVIEW).map { kind ->
                val old = when (kind) { READ -> "com.untethered.read_receipts.v1"; TYPING -> "com.untethered.typing_notices.v1"; else -> null }
                (client.accountData(kind) ?: old?.let { client.accountData(it) })?.let(::JSONObject) ?: JSONObject()
            }
        }
        compact = values[0].optString("message_display") == "compact"
        publicReads = values[1].optBoolean("public", false)
        typing = values[2].optBoolean("send", true)
        previews = !values[3].optBoolean("disable", false)
    }

    suspend fun set(kind: String, on: Boolean) {
        val field = when (kind) { APPEARANCE -> "message_display"; READ -> "public"; TYPING -> "send"; PREVIEW -> "disable"; else -> error("Unknown setting") }
        matrixIo {
            val saved = client.accountData(kind)?.let(::JSONObject) ?: JSONObject()
            val value: Any = when (kind) { APPEARANCE -> if (on) "compact" else "cozy"; PREVIEW -> !on; else -> on }
            client.setAccountData(kind, saved.put(field, value).toString())
        }
        when (kind) { APPEARANCE -> compact = on; READ -> publicReads = on; TYPING -> typing = on; PREVIEW -> previews = on }
    }

    fun clearRoom() {
        previewRevision++
        previewRoom = null
        encryptedPreviewOptIn = false
        roomPreviews = false
    }
    private fun roomData(room: String, kind: String) = listOf("user",client.userId(),"rooms",room,"account_data",kind)
    private suspend fun content(path: List<String>): JSONObject? = try { api.json("GET",path) }
        catch (e: MatrixHttpError) { if (e.code == 404) null else throw e }

    suspend fun loadRoom(room: String) {
        clearRoom()
        val revision = previewRevision
        previewRoom = room
        val encrypted = !isPlain(room)
        val allowed = if (encrypted) content(roomData(room, ELEMENT_ROOM))?.optBoolean(E2EE,false) == true
        else {
            val own = content(roomData(room, ROOM_PREVIEW))
            own?.takeIf { it.has("disable") }?.let { !it.getBoolean("disable") } ?:
                (previews && content(listOf("rooms",room,"state",ROOM_PREVIEW,""))?.optBoolean("disable") != true)
        }
        if (revision == previewRevision) {
            encryptedPreviewOptIn = encrypted && allowed
            roomPreviews = allowed
        }
    }

    suspend fun setRoomPreviews(room: String, on: Boolean) {
        val revision = ++previewRevision
        val encrypted = !isPlain(room)
        val path = roomData(room, if (encrypted) ELEMENT_ROOM else ROOM_PREVIEW)
        val data = content(path) ?: JSONObject()
        if (encrypted) data.put(E2EE, on) else data.put("disable", !on)
        api.json("PUT", path, data)
        if (previewRoom == room && previewRevision == revision) {
            encryptedPreviewOptIn = encrypted && on
            roomPreviews = on
        }
    }

    private suspend fun isPlain(room: String) = matrixIo {
        client.getRoom(room)?.use { it.latestEncryptionState() } == EncryptionState.NOT_ENCRYPTED
    }

    suspend fun preview(room: String, url: String): String? {
        if (room != previewRoom || !roomPreviews) return null
        previewCache.get(url)?.let { return it.ifEmpty { null } }
        val revision = previewRevision
        if (encryptedPreviewOptIn) {
            // A second device can revoke consent while this room remains open.
            if (content(roomData(room, ELEMENT_ROOM))?.optBoolean(E2EE) != true) {
                if (revision == previewRevision) roomPreviews = false
                return null
            }
        } else if (!isPlain(room)) return null
        if (revision != previewRevision) return null
        val card = matrixIo { client.getUrlPreview(url, null)?.let(::JSONObject) }
        val title = card?.optString("og:title").orEmpty()
        previewCache.put(url,title)
        return title.ifBlank { null }
    }

    suspend fun rules() {
        val rules = api.json("GET", listOf("pushrules","")).getJSONObject("global")
        val master = objects(rules.optJSONArray("override")).firstOrNull {
            it.optString("rule_id") == ".m.rule.master" && it.optBoolean("default") &&
                it.optJSONArray("conditions")?.length() == 0 && it.optJSONArray("actions").toString() in listOf("[]","[\"dont_notify\"]")
        }
        dnd = master?.optBoolean("enabled")
        keywords = objects(rules.optJSONArray("content")).filter { !it.optBoolean("default") && it.optBoolean("enabled",true) }
            .associate { it.getString("rule_id") to it.getString("pattern") }
    }
    suspend fun dnd(on: Boolean) {
        require(dnd != null)
        api.json("PUT", listOf("pushrules","global","override",".m.rule.master","enabled"),JSONObject().put("enabled",on))
        dnd = on
    }
    suspend fun keyword(word: String, add: Boolean) {
        if (add) require(word.isNotBlank() && !word.startsWith('.') && word.length <= 100 &&
            (word !in keywords || keywords[word] == word))
        val path = listOf("pushrules","global","content",word)
        val actions = JSONArray().put("notify").put(JSONObject().put("set_tweak","sound").put("value","default"))
            .put(JSONObject().put("set_tweak","highlight").put("value",true))
        api.json(if (add) "PUT" else "DELETE", path, if (add) JSONObject().put("pattern",word).put("actions",actions) else null)
        rules()
    }
    suspend fun roomAlerts(room: String, mode: String) {
        val path = listOf("pushrules","global","room",room)
        if (mode == "Inherit") {
            try { api.json("DELETE",path) } catch (e: MatrixHttpError) { if (e.code != 404) throw e }
        } else {
            api.json("PUT",path,JSONObject().put("actions", if (mode == "All") JSONArray().put("notify") else JSONArray()))
            api.json("PUT",path+"enabled",JSONObject().put("enabled",true))
        }
    }
    suspend fun roomMode(room: String): String = content(listOf("pushrules","global","room",room))?.takeIf { it.optBoolean("enabled") }?.let {
        if (it.optJSONArray("actions").toString().contains("\"notify\"")) "All" else "Mentions"
    } ?: "Inherit"

    suspend fun people(room: String): List<RoomMember> = matrixIo {
        checkNotNull(client.getRoom(room)).use { r -> r.members().use { iterator -> buildList {
            while (true) { val next = iterator.nextChunk(256u) ?: break; if (next.isEmpty()) break; addAll(next) }
        } } }
    }
    suspend fun profile(user: String) = matrixIo { client.getProfile(user) }
    suspend fun updateName(name: String) = matrixIo { client.setDisplayName(name.trim()) }
    suspend fun updateAvatar(uri: Uri) = matrixIo {
        val bitmap = StagedFiles.image(app, uri, 512)
        val bytes = java.io.ByteArrayOutputStream().use { out -> bitmap.compress(android.graphics.Bitmap.CompressFormat.PNG,100,out); out.toByteArray() }
        client.uploadAvatar("image/png", bytes)
    }
    suspend fun presenceOf(user: String): Pair<String,String>? {
        val value = content(listOf("presence",user,"status")) ?: return null
        if (value.optString("presence") == "offline" && !value.has("last_active_ago") && !value.has("status_msg")) return null
        return value.optString("presence") to value.optString("status_msg")
    }
    suspend fun publishPresence(state: String, text: String) {
        api.json("PUT",listOf("presence",client.userId(),"status"),JSONObject().put("presence",state).put("status_msg",text))
    }
    suspend fun groupAlerts(all: Boolean) {
        for (rule in listOf(".m.rule.message",".m.rule.encrypted")) {
            api.json("PUT",listOf("pushrules","global","underride",rule,"actions"),
                JSONObject().put("actions", if(all) JSONArray().put("notify") else JSONArray()))
        }
    }
    suspend fun nick(space: String, channels: List<String>, nickname: String) = matrixIo {
        for (rid in (listOf(space) + channels).distinct())
            client.getRoom(rid)?.use { room -> if (room.membership() == Membership.JOINED) room.setOwnMemberDisplayName(nickname.ifBlank { null }) }
    }

    suspend fun spacePicture(space: String, channels: List<String>, uri: Uri) {
        val mxc = matrixIo {
            val bitmap = StagedFiles.image(app,uri,512)
            val bytes = java.io.ByteArrayOutputStream().use { out -> bitmap.compress(android.graphics.Bitmap.CompressFormat.PNG,100,out);out.toByteArray() }
            client.uploadMedia("image/png",bytes,null)
        }
        for (rid in (listOf(space)+channels).distinct()) {
            val path = listOf("rooms",rid,"state","m.room.member",client.userId())
            val member = api.json("GET",path)
            if (member.optString("membership") == "join") api.json("PUT",path,member.put("avatar_url",mxc))
        }
    }

    private val reconcile = Mutex()
    suspend fun spaceMode(room: String) = content(roomData(room,SPACE_MODE))?.optString("mode") ?: "default"
    suspend fun setSpaceMode(space: String, mode: String, places: List<Channel>) {
        api.json("PUT",roomData(space,SPACE_MODE),JSONObject().put("mode",mode))
        inherit(places)
    }

    // Underrides stay below explicit room rules, mentions and the master DND rule.
    // At equal distance (multi-parent room) Desktop chooses the quietest ancestor.
    suspend fun inherit(places: List<Channel>) = reconcile.withLock {
        val spaces = places.filter { it.space && !it.invited }
        val modes = spaces.associate { it.id to spaceMode(it.id) }
        val graph = matrixIo {
            spaces.associate { space -> space.id to client.getRoom(space.id)?.use { r ->
                r.stateEvents(StateEventType.SpaceChild).filter { JSONObject(it.contentJson).optJSONArray("via")?.length() ?: 0 > 0 }.map { it.stateKey }
            }.orEmpty() }
        }
        val wanted = mutableMapOf<String,Pair<Int,String>>()
        val joined = places.filter { !it.invited && !it.space }.map { it.id }.toSet()
        for ((root,mode) in modes.filterValues { it == "all" || it == "quiet" }) {
            val queue = ArrayDeque<Pair<String,Int>>()
            val seen = mutableSetOf(root)
            queue.add(root to 0)
            while (queue.isNotEmpty()) {
                val (parent,depth) = queue.removeFirst()
                for (id in graph[parent].orEmpty()) {
                    if (id in graph && seen.add(id)) queue.add(id to depth+1)
                    if (id !in joined) continue
                    val prior = wanted[id]
                    if (prior == null || depth < prior.first || depth == prior.first && mode == "quiet") wanted[id]=depth to mode
                }
            }
        }
        val rules = api.json("GET",listOf("pushrules","")).getJSONObject("global")
        val existing = objects(rules.optJSONArray("underride")).filter { it.optString("rule_id").startsWith("$SPACE_MODE.") }
            .associateBy { it.getString("rule_id") }
        val desired = wanted.mapKeys { (id,_) -> "$SPACE_MODE."+android.util.Base64.encodeToString(id.toByteArray(),
            android.util.Base64.URL_SAFE or android.util.Base64.NO_WRAP or android.util.Base64.NO_PADDING) }
        for (key in existing.keys + desired.keys) {
            val id = runCatching { android.util.Base64.decode(key.removePrefix("$SPACE_MODE."),android.util.Base64.URL_SAFE).decodeToString() }.getOrNull() ?: continue
            if (!id.startsWith('!')) continue
            val conditions = JSONArray().put(JSONObject().put("kind","event_property_is").put("key","room_id").put("value",id))
            val current = existing[key]
            if (current != null) {
                val saved = current.optJSONArray("conditions")
                val cond = saved?.optJSONObject(0)
                if (current.optBoolean("default") || saved?.length()!=1 || cond?.length()!=3 ||
                    cond.optString("kind")!="event_property_is" || cond.optString("key")!="room_id" ||
                    cond.optString("value")!=id || current.optJSONArray("actions").toString() !in listOf("[]","[\"notify\"]")) continue
            }
            val path = listOf("pushrules","global","underride",key)
            val mode = desired[key]?.second
            if (mode == null) api.json("DELETE",path)
            else {
                val actions = if (mode == "all") JSONArray().put("notify") else JSONArray()
                if (current?.optJSONArray("actions").toString() != actions.toString())
                    api.json("PUT",path,JSONObject().put("actions",actions).put("conditions",conditions))
                if (current?.optBoolean("enabled") == false)
                    api.json("PUT",path+"enabled",JSONObject().put("enabled",true))
            }
        }
    }

    companion object {
        const val APPEARANCE = "io.github.koalexbear.untethered.appearance"
        const val READ = "io.github.koalexbear.untethered.read_receipts"
        const val TYPING = "io.github.koalexbear.untethered.typing_notices"
        const val PREVIEW = "org.matrix.preview_urls"
        private const val ROOM_PREVIEW = "org.matrix.room.preview_urls"
        private const val ELEMENT_ROOM = "im.vector.web.settings"
        private const val E2EE = "urlPreviewsEnabled_e2ee"
        private const val SPACE_MODE = "com.untethered.space_alerts.v1"
        fun objects(array: JSONArray?) = (0 until (array?.length() ?: 0)).mapNotNull { array?.optJSONObject(it) }
    }
}
