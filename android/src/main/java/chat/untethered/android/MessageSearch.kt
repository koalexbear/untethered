package chat.untethered.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.matrix.rustcomponents.sdk.*
import org.json.JSONObject
import org.json.JSONArray
import uniffi.matrix_sdk_base.EncryptionState
import java.time.LocalDate
import java.time.ZoneId

internal data class SearchHit(val room: String, val event: String, val body: String, val sender: String,
                             val time: Long, val media: String?, val mention: Boolean, val thread: String?)

private fun SearchServiceResult.hit(me: String): SearchHit? {
    val message = (this as SearchServiceResult.Message).result
    val body = message.content.previewText() ?: return null
    val msg = ((message.content as? TimelineItemContent.MsgLike)?.content?.kind as? MsgLikeKind.Message)?.content
    val kind = when (msg?.msgType) {
        is MessageType.Image -> "image"; is MessageType.Video -> "video"; is MessageType.Audio -> "sound"
        is MessageType.File -> "file"; else -> null
    }
    return SearchHit(roomId, message.eventId, body, message.sender, message.timestamp.toLong(), kind,
        message.sender != me && me in msg?.mentions?.userIds.orEmpty(),
        (message.content as? TimelineItemContent.MsgLike)?.content?.threadRoot)
}

internal class LocalSearch(private val client: Client) {
    private val me = client.userId()
    suspend fun plainRoom(room: String, terms: String, next: String?): Pair<List<SearchHit>, String?> {
        val plain = matrixIo { client.getRoom(room)?.use { !it.isEncrypted() } == true }
        require(plain)
        val category = JSONObject().put("search_term", terms).put("order_by", "recent")
            .put("filter", JSONObject().put("rooms", JSONArray().put(room)).put("limit", 50))
        val response = MatrixEndpoint(client).json("POST", listOf("search"),
            JSONObject().put("search_categories", JSONObject().put("room_events", category)),
            next?.let { mapOf("next_batch" to it) }.orEmpty()).getJSONObject("search_categories").getJSONObject("room_events")
        val results = response.optJSONArray("results") ?: JSONArray()
        val hits = (0 until results.length()).mapNotNull { i ->
            val event = results.getJSONObject(i).optJSONObject("result") ?: return@mapNotNull null
            if (event.optString("room_id") != room || event.optString("type") != "m.room.message") return@mapNotNull null
            val content = event.optJSONObject("content") ?: return@mapNotNull null
            val text = if (content.optString("formatted_body").contains("data-mx-spoiler", true)) "[Spoiler]"
                else content.optString("body").takeIf(String::isNotBlank) ?: return@mapNotNull null
            val type = when (content.optString("msgtype")) {
                "m.image" -> "image"; "m.audio" -> "sound"; "m.file" -> "file"; "m.video" -> "video"; else -> null
            }
            val thread = content.optJSONObject("m.relates_to")?.takeIf { it.optString("rel_type") == "m.thread" }
                ?.optString("event_id")?.takeIf { it.startsWith('$') }
            SearchHit(room, event.getString("event_id"), text, event.getString("sender"), event.optLong("origin_server_ts"), type, false, thread)
        }
        return hits to response.optString("next_batch").ifBlank { null }
    }
    // The Rust SDK searches its per-session encrypted Tantivy index. The query
    // never goes to the homeserver; the SDK may fetch individual matching event IDs.
    suspend fun collect(query: String, result: (List<SearchHit>) -> Unit, ready: (SearchService) -> Unit) {
        val service = client.searchService()
        val rows = mutableListOf<SearchHit?>()
        var handle: TaskHandle? = null
        try {
            handle = matrixIo { service.subscribeToResults(object : SearchServiceResultsListener {
                override fun onUpdate(updates: List<SearchServiceResultsUpdate>) {
                    synchronized(rows) {
                        for (d in updates) try { when (d) {
                            is SearchServiceResultsUpdate.Reset -> { rows.clear(); rows.addAll(d.values.map { it.hit(me) }) }
                            SearchServiceResultsUpdate.Clear -> rows.clear()
                            is SearchServiceResultsUpdate.Append -> rows.addAll(d.values.map { it.hit(me) })
                            is SearchServiceResultsUpdate.PushBack -> rows.add(d.value.hit(me))
                            is SearchServiceResultsUpdate.PushFront -> rows.add(0, d.value.hit(me))
                            SearchServiceResultsUpdate.PopBack -> rows.removeAt(rows.lastIndex)
                            SearchServiceResultsUpdate.PopFront -> rows.removeAt(0)
                            is SearchServiceResultsUpdate.Insert -> rows.add(d.index.toInt(), d.value.hit(me))
                            is SearchServiceResultsUpdate.Set -> rows[d.index.toInt()] = d.value.hit(me)
                            is SearchServiceResultsUpdate.Remove -> rows.removeAt(d.index.toInt())
                            is SearchServiceResultsUpdate.Truncate -> rows.subList(d.length.toInt(), rows.size).clear()
                        } } finally { d.destroy() }
                        result(rows.filterNotNull())
                    }
                }
            }) }
            matrixIo { service.setQuery(query) }
            ready(service)
            awaitCancellation()
        } finally { handle?.cancel(); handle?.close(); service.close() }
    }
}

private data class Filters(val terms: String, val plainTerms: String, val from: String?, val room: String?, val has: String?,
                           val before: Long?, val after: Long?) {
    fun matches(hit: SearchHit, name: String) = (from == null || hit.sender.contains(from, true)) &&
        (room == null || name.contains(room.removePrefix("#"), true) || room == hit.room) &&
        (before == null || hit.time < before) && (after == null || hit.time >= after) &&
        when (has) { null -> true; "file" -> hit.media != null; "link" -> "https://" in hit.body || "http://" in hit.body; else -> hit.media == has }

    companion object {
        fun parse(query: String): Filters {
            val words = query.trim().split(Regex("\\s+"))
            val filters = words.filter { it.substringBefore(':') in setOf("from", "in", "has", "before", "after") && ':' in it }
            val fields = filters.associate { it.substringBefore(':') to it.substringAfter(':') }
            fun date(field: String) = fields[field]?.let { LocalDate.parse(it).atStartOfDay(ZoneId.systemDefault()).toInstant().toEpochMilli() }
            val search = (words - filters.toSet()).filter(String::isNotBlank)
            val text = search.joinToString(" AND ") {
                "\"" + it.replace("\\", "\\\\").replace("\"", "\\\"") + "\""
            }
            return Filters(text.ifBlank { "*" }, search.joinToString(" "), fields["from"], fields["in"], fields["has"], date("before"), date("after"))
        }
    }
}

@Composable internal fun SearchMessages(chat: ChatModel, close: () -> Unit) {
    val index = chat.localSearch ?: return
    val room = chat.room
    var scope by rememberSaveable { mutableStateOf(chat.lastSearchScope ?: if (room != null) "Room" else "All") }
    var query by rememberSaveable { mutableStateOf(chat.lastSearchQuery) }
    var mentions by rememberSaveable { mutableStateOf(chat.lastSearchMentions) }
    var focusOnOpen by remember { mutableStateOf(query.isBlank() && !mentions) }
    var server by rememberSaveable { mutableStateOf(false) }
    var token by remember { mutableStateOf<String?>(null) }
    var hits by remember { mutableStateOf(emptyList<SearchHit>()) }
    var active by remember { mutableStateOf<SearchService?>(null) }
    var error by remember { mutableStateOf("") }
    var loading by remember { mutableStateOf(false) }
    var spaceRooms by remember { mutableStateOf(emptySet<String>()) }
    var finished by remember { mutableStateOf(false) }
    val filters = remember(query) { runCatching { Filters.parse(query) }.getOrNull() }
    val serverAllowed = scope == "Room" && room?.encryption == EncryptionState.NOT_ENCRYPTED && !mentions
    val remote = server && serverAllowed
    val ui = rememberCoroutineScope()
    LaunchedEffect(scope, chat.activeSpace, chat.spaceRevision) {
        val space = chat.places.find { it.id == chat.activeSpace } ?: return@LaunchedEffect
        if (scope == "Space") try {
            spaceRooms = chat.spaces?.sections(space, chat.places.associateBy { it.id })?.flatMap { it.edges.map(ChildEdge::child) }?.toSet().orEmpty()
        } catch (e: CancellationException) { throw e } catch (_: Exception) { error = "Couldn’t load space membership." }
    }
    LaunchedEffect(index, filters?.terms, query.isBlank(), mentions, remote) {
        active = null; finished = false; error = ""; hits = emptyList(); loading = false
        if (filters == null || query.isBlank() && !mentions) return@LaunchedEffect
        delay(300)
        loading = true
        try {
            if (remote && room != null) {
                if (filters.plainTerms.isBlank()) { error = "Enter words to search on the homeserver."; loading = false; return@LaunchedEffect }
                val (page, next) = index.plainRoom(room.id, filters.plainTerms, null)
                hits = page; token = next; finished = next == null; loading = false
                return@LaunchedEffect
            }
            val owner = this
            index.collect(filters.terms, { snapshot -> owner.launch { hits = snapshot } }) {
                active = it; loading = false
                finished = (it.paginationState() as? uniffi.matrix_sdk_ui.SearchServicePaginationState.Idle)?.endReached == true
            }
        } catch (e: CancellationException) { throw e }
        catch (_: Exception) { error = if (remote) "The homeserver didn’t return search results." else "Couldn’t read this device’s index."; loading = false }
    }
    val names = remember(chat.channels) { chat.channels.associate { it.id to it.name } }
    val matches = remember(hits, filters, scope, spaceRooms, mentions, names) {
        hits.filter { hit -> (!mentions || hit.mention) && (scope != "Room" || hit.room == room?.id) &&
            (scope != "Space" || hit.room in spaceRooms) && filters?.matches(hit, names[hit.room].orEmpty()) == true }
    }
    SearchDialog(if (mentions) "Mentions inbox" else "Search messages", close) {
        LazyColumn(Modifier.fillMaxWidth().weight(1f, fill = false), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            item {
                val focus = remember { FocusRequester() }
                OutlinedTextField(query, { query = it }, Modifier.fillMaxWidth().focusRequester(focus), singleLine = true,
                    label = { Text("Search messages") })
                if (focusOnOpen) LaunchedEffect(Unit) {
                    focus.requestFocus()
                    focusOnOpen = false
                }
            }
            item { Text("Filters: from:  in:  has:  before:  after:", color = Muted) }
            item {
                ChoiceButtons(listOfNotNull("All", room?.let { "Room" }, chat.activeSpace?.let { "Space" }), scope) { scope = it }
                ActionButton(onClick = { mentions = !mentions; scope = "All" }, active = mentions) { Text(if (mentions) "All messages" else "Mentions") }
            }
            if (serverAllowed) item { ActionButton(onClick = { server = !server }) { Text(
                if (server) "Use local search instead" else "Send query to homeserver for full room history") } }
            item {
                val count = if (matches.size == 1) "1 match" else "${matches.size} matches"
                val source = if (remote) "Searching this unencrypted room on the homeserver."
                    else "Searching history indexed on this device."
                Text(if (query.isBlank() && !mentions) source else "$source $count shown.", color = Muted)
            }
            item { ActionButton(onClick = { chat.indexHistory(!chat.indexEnabled) }) { Text(if (chat.indexEnabled) "Pause history indexing" else "Index older history") } }
            if (filters == null) item { Text("Use dates like 2026-12-04.") }
            if (error.isNotBlank()) item { Text(error) }
            if (loading) item { Text("Searching…") }
            if (matches.isEmpty() && !loading && (query.isNotBlank() || mentions)) item { Text("No matches in these results.") }
            items(matches, key = { "${it.room}/${it.event}" }) { hit ->
                ActionButton(modifier = Modifier.fillMaxWidth(), onClick = {
                    chat.lastSearchQuery = query; chat.lastSearchScope = scope; chat.lastSearchMentions = mentions
                    close(); chat.openSearchHit(hit)
                }) {
                    Column(Modifier.fillMaxWidth()) {
                        val target = chat.channels.find { it.id == hit.room }
                        Kicker(target?.let { "${it.name} · ${it.kind}" } ?: hit.room)
                        Text(hit.body, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
            if (remote && token != null && !finished && room != null) item { ActionButton(enabled = !loading, onClick = {
                val next = token
                loading = true
                ui.launch {
                    try {
                        val (page, more) = index.plainRoom(room.id, filters?.plainTerms.orEmpty(), next)
                        hits = (hits + page).distinctBy { it.event }; token = more; finished = more == null
                    } catch (e: CancellationException) { throw e } catch (_: Exception) { error = "Couldn’t load older matches." }
                    finally { loading = false }
                }
            }) { Text("More results") } }
            if (!remote && active != null && !finished) item { ActionButton(enabled = !loading, onClick = {
                val service = active ?: return@ActionButton
                loading = true
                ui.launch {
                    try {
                        matrixIo { service.paginate() }
                        if (active === service) finished = (service.paginationState() as? uniffi.matrix_sdk_ui.SearchServicePaginationState.Idle)?.endReached == true
                    } catch (e: CancellationException) { throw e } catch (_: Exception) { error = "Couldn’t load more results." }
                    finally { if (active === service) loading = false }
                }
            }) { Text("More results") } }
        }
    }
}

// Keep dismissal above scrollable results, including when Gboard opens.
@Composable private fun SearchDialog(title: String, close: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    Dialog(onDismissRequest = close, properties = DialogProperties(
        usePlatformDefaultWidth = false, decorFitsSystemWindows = false,
    )) {
        Surface(Modifier.safeDrawingPadding().imePadding().padding(12.dp)
            .widthIn(max = 520.dp).fillMaxWidth().heightIn(max = 600.dp),
            color = Side, shape = MaterialTheme.shapes.extraLarge) {
            Column(Modifier.padding(horizontal = 16.dp, vertical = 10.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(title, Modifier.weight(1f), style = MaterialTheme.typography.titleLarge, color = Strong)
                    ActionButton(onClick = close) { Text("Close") }
                }
                content()
            }
        }
    }
}
