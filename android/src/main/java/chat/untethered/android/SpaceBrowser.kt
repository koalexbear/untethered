package chat.untethered.android

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject
import org.matrix.rustcomponents.sdk.*
import uniffi.ruma_events.StateEventType

internal data class ChildEdge(val child: String, val via: List<String>, val order: String?, val timestamp: ULong)
internal data class SpaceSection(val parent: String, val title: String, val edges: List<ChildEdge>, val editable: Boolean)
internal data class Folder(val id: String, val name: String, val rooms: List<String>)

internal class Spaces(private val client: Client) {
    /** A room may be listed in several joined spaces, independently of the current view. */
    suspend fun destinationSpaces(places: List<Channel>): Map<String, List<String>> = matrixIo {
        val names = mutableMapOf<String, MutableList<String>>()
        for (space in places.filter { it.space && !it.invited }) {
            for (edge in children(space.id)) names.getOrPut(edge.child) { mutableListOf() }.add(space.name)
        }
        names
    }

    private suspend fun children(id: String): List<ChildEdge> = client.getRoom(id)?.use { r ->
        r.stateEvents(StateEventType.SpaceChild).mapNotNull { event ->
            val content = JSONObject(event.contentJson)
            val via = content.optJSONArray("via") ?: return@mapNotNull null
            if (via.length() == 0) return@mapNotNull null
            val order = content.optString("order").takeIf { content.has("order") && it.length <= 50 && it.all { c -> c.code in 32..126 } }
            ChildEdge(event.stateKey, (0 until via.length()).map(via::getString), order, event.timestamp ?: 0u)
        }.sortedWith(compareBy<ChildEdge> { it.order == null }.thenBy { it.order }.thenBy { it.timestamp }.thenBy { it.child })
    }.orEmpty()

    suspend fun sections(root: Channel, known: Map<String, Channel>): List<SpaceSection> = matrixIo {
        val result = mutableListOf<SpaceSection>()
        val visited = mutableSetOf<String>()
        suspend fun visit(space: Channel, title: String) {
            if (!visited.add(space.id) || visited.size > 128) return
            val children = children(space.id)
            val editable = client.getRoom(space.id)?.use { r ->
                r.getPowerLevels().use { it.canOwnUserSendState(StateEventType.SpaceChild) }
            } == true
            val rooms = children.filter { known[it.child]?.space != true }
            result += SpaceSection(space.id, title, rooms, editable)
            for (edge in children) {
                val child = known[edge.child] ?: continue
                if (child.space && !child.invited) visit(child, if (space.id == root.id) child.name else "$title / ${child.name}")
            }
        }
        visit(root, root.name)
        result
    }

    suspend fun folders(): List<Folder> = matrixIo {
        val array = client.accountData(FOLDERS)?.let(::JSONObject)?.optJSONArray("folders") ?: JSONArray()
        (0 until array.length()).mapNotNull { i ->
            val obj = array.optJSONObject(i) ?: return@mapNotNull null
            val rooms = obj.optJSONArray("spaces") ?: return@mapNotNull null
            Folder(obj.optString("id"), obj.optString("name").ifBlank { "Folder" }, (0 until rooms.length()).map(rooms::getString))
        }
    }

    suspend fun folder(room: String, name: String?) = matrixIo {
        val content = client.accountData(FOLDERS)?.let(::JSONObject) ?: JSONObject()
        val array = content.optJSONArray("folders") ?: JSONArray()
        var target: JSONObject? = null
        val next = JSONArray()
        for (i in 0 until array.length()) {
            val obj = array.getJSONObject(i)
            val ids = obj.optJSONArray("spaces") ?: JSONArray()
            val keep = JSONArray((0 until ids.length()).map(ids::getString).filter { it != room })
            if (name != null && obj.optString("name") == name && target == null) { target = obj; keep.put(room) }
            obj.put("spaces", keep)
            if (keep.length() > 0) next.put(obj)
        }
        if (name != null && target == null) next.put(JSONObject().put("id", java.util.UUID.randomUUID().toString())
            .put("name", name).put("color", "#5865f2").put("spaces", JSONArray().put(room)))
        client.setAccountData(FOLDERS, content.put("folders", next).toString())
    }

    suspend fun reorder(parent: String, child: String, direction: Int) = matrixIo {
        val edges = children(parent)
        val keys = edges.associate { it.child to it.order }
        val order = edges.map { it.child }.toMutableList()
        val i = order.indexOf(child)
        val target = i + direction
        if (i < 0 || target !in order.indices) return@matrixIo
        order.removeAt(i); order.add(target, child)
        val lo = order.getOrNull(target - 1)?.let(keys::get)
        val hi = order.getOrNull(target + 1)?.let(keys::get)
        // Prefer changing just the moved edge. If two adjacent keys leave no
        // printable slot, assign evenly spaced keys to the siblings instead.
        val candidate = when {
            lo == null && target != 0 -> null
            hi == null -> (lo.orEmpty() + "P").takeIf { it.length <= 50 }
            else -> {
                var at = 0
                while (at < lo.orEmpty().length && at < hi.length && lo!![at] == hi[at]) at++
                val low = lo?.getOrNull(at)?.code ?: 31
                val high = hi.getOrNull(at)?.code ?: 31
                val middle = if (high > low + 1) hi.take(at) + ((low + high) / 2).toChar()
                    else lo.orEmpty() + "P"
                middle.takeIf { it.length <= 50 && (lo == null || it > lo) && it < hi }
            }
        }
        val changes = if (candidate == null) order.mapIndexed { index, id -> id to index.toString().padStart(8, '0') }
            else listOf(child to candidate)
        checkNotNull(client.getRoom(parent)).use { r ->
            for ((id, key) in changes) {
                val current = r.stateEvents(StateEventType.SpaceChild).firstOrNull { it.stateKey == id } ?: continue
                val content = JSONObject(current.contentJson)
                if (content.optJSONArray("via")?.length() ?: 0 > 0 && content.optString("order") != key)
                    r.sendStateEventRaw("m.space.child", id, content.put("order", key).toString())
            }
        }
    }

    suspend fun move(child: String, from: String, to: String) = matrixIo {
        checkNotNull(client.getRoom(from)).use { src ->
            val event = src.stateEvents(StateEventType.SpaceChild).first { it.stateKey == child }
            val content = JSONObject(event.contentJson)
            require(content.getJSONArray("via").length() > 0)
            content.remove("order")
            checkNotNull(client.getRoom(to)).use { dest ->
                val old = dest.stateEvents(StateEventType.SpaceChild).find { it.stateKey == child }
                if (old == null || JSONObject(old.contentJson).optJSONArray("via")?.length() ?: 0 == 0)
                    dest.sendStateEventRaw("m.space.child", child, content.toString())
            }
            src.sendStateEventRaw("m.space.child", child, "{}")
        }
    }

    companion object { private const val FOLDERS = "io.github.koalexbear.untethered.space_folders" }
}

@Composable internal fun SpacePicker(chat: ChatModel, allRooms: () -> Unit, close: () -> Unit) {
    val spaces = chat.spaces ?: return
    val joined = chat.places.filter { it.space && !it.invited }
    val destinations = rememberDestinations(chat)
    var folders by remember { mutableStateOf(emptyList<Folder>()) }
    var query by rememberSaveable { mutableStateOf("") }
    var folderRoom by remember { mutableStateOf<Channel?>(null) }
    var name by remember { mutableStateOf("") }
    var error by remember { mutableStateOf("") }
    val scope = rememberCoroutineScope()
    LaunchedEffect(joined) { try { folders = spaces.folders() } catch (e: CancellationException) { throw e } catch (_: Exception) {} }
    AlertDialog(onDismissRequest = close, title = { Text(if (folderRoom == null) "Switch space" else "Space folder") }, text = {
        val editing = folderRoom
        if (editing != null) Column {
            Text(editing.name)
            OutlinedTextField(name, { name = it }, singleLine = true, label = { Text("Folder name") })
            Text("Leave blank to remove from its folder.", color = Muted)
            ActionButton(onClick = { scope.launch {
                try { spaces.folder(editing.id, name.trim().ifBlank { null }); folders = spaces.folders(); folderRoom = null }
                catch (e: CancellationException) { throw e } catch (_: Exception) { error = "Couldn’t save the folder." }
            } }) { Text("Save folder") }
        } else LazyColumn(Modifier.heightIn(max = 400.dp)) {
            item { OutlinedTextField(query, { query = it }, singleLine = true, label = { Text("Find a space or conversation") }) }
            item { ActionButton(onClick = { allRooms(); close() }, modifier = Modifier.fillMaxWidth(),
                active = chat.activeSpace == null) { Text("All rooms") } }
            val groups = joined.filter { it.name.contains(query, true) }.groupBy { s -> folders.firstOrNull { s.id in it.rooms } }
            groups.forEach { (folder, rooms) ->
                if (folder != null) item { Kicker(folder.name) }
                items(rooms.sortedBy { it.name.lowercase() }, key = { it.id }) { s ->
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        ActionButton(modifier = Modifier.weight(1f), active = chat.activeSpace == s.id,
                            onClick = { chat.chooseSpace(s.id); close() }) { Text(s.name) }
                        IconButton(onClick = { folderRoom = s; name = folder?.name.orEmpty() }) { Icon(Icons.Default.MoreVert, "Folder for ${s.name}") }
                    }
                }
            }
            if (query.isNotBlank()) {
                val matches = destinations.filter { it.room.matches(query.trim()) || it.identity.contains(query.trim(), true) }
                    .sortedWith(compareByDescending<Destination> { it.room.mentions }.thenByDescending { it.room.hasUnread }.thenByDescending { it.room.time })
                items(matches, key = { it.room.id }) { (channel, identity) ->
                    DestinationRow(chat, channel, identity, enabled = true) { chat.open(channel); close() }
                }
            }
        }
        if (error.isNotBlank()) Text(error)
    }, confirmButton = { ActionButton(onClick = close) { Text("Close") } })
}

@Composable internal fun ColumnScope.SpaceBrowser(chat: ChatModel, space: Channel, switch: () -> Unit) {
    val service = chat.spaces ?: return
    val known = remember(chat.places) { chat.places.associateBy { it.id } }
    val last by produceState<String?>(null, space.id) { value = chat.lastChannel(space.id) }
    var sections by remember(space.id) { mutableStateOf(emptyList<SpaceSection>()) }
    var collapsed by rememberSaveable(space.id) { mutableStateOf(arrayListOf<String>()) }
    var edit by remember { mutableStateOf<Pair<SpaceSection, ChildEdge>?>(null) }
    var error by remember { mutableStateOf("") }
    var refresh by remember { mutableIntStateOf(0) }
    var settings by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(space.id, chat.spaceRevision, refresh) {
        try { sections = service.sections(space, known); error = "" }
        catch (e: CancellationException) { throw e } catch (_: Exception) { error = "Couldn’t load all channels." }
    }
    Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, top = 6.dp, bottom = 6.dp),
        verticalAlignment = Alignment.CenterVertically) {
        Row(Modifier.weight(1f).heightIn(min = 48.dp).clickable(onClickLabel = "Switch space", onClick = switch),
            verticalAlignment = Alignment.CenterVertically) {
            Text(space.name, Modifier.weight(1f, fill = false), style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.Bold, color = Strong, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Icon(Icons.Default.ArrowDropDown, null, tint = Muted)
        }
        IconButton(onClick = { settings = true }) { Icon(Icons.Default.MoreVert,"Space settings") }
    }
    HorizontalDivider(color = ActionEdge)
    if (settings) chat.preferences?.let { pref -> SpacePreferences(chat,pref,space,sections) { settings=false } }
    val banner by produceState<String?>(null,space.id,chat.spaceRevision,settings){
        try{value=chat.profileAppearance?.banner(space.id)}
        catch(e:CancellationException){throw e}catch(_:Exception){value=null}
    }
    banner?.let { PackThumbnail(chat,it,"Space banner",Modifier.fillMaxWidth().height(76.dp)) }
    if (error.isNotBlank()) ActionButton(onClick = { refresh++ }) { Text("$error Retry") }
    val list = androidx.compose.foundation.lazy.rememberLazyListState()
    TrackScroll(chat, list)
    LazyColumn(Modifier.weight(1f), state = list, contentPadding = PaddingValues(horizontal = 8.dp)) {
        if (error.isBlank() && sections.isNotEmpty() && sections.all { it.edges.isEmpty() })
            item { Text("No channels yet", Modifier.padding(12.dp), color = Muted) }
        sections.forEach { section ->
            for (voice in listOf(false, true)) {
                val edges = section.edges.filter { (known[it.child]?.voice == true) == voice }
                if (edges.isEmpty()) continue
                val k = "${section.parent}:$voice"
                item(key = k) { Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable {
                    collapsed = if (k in collapsed) ArrayList(collapsed - k) else ArrayList(collapsed + k)
                }, verticalAlignment = Alignment.CenterVertically) {
                    Icon(if (k in collapsed) Icons.Default.KeyboardArrowUp else Icons.Default.KeyboardArrowDown,
                        if (k in collapsed) "Expand" else "Collapse", tint = Muted)
                    Text((if (section.parent == space.id) "" else "${section.title} · ") +
                        if (voice) "Voice channels" else "Text channels",
                        color = Muted, style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.Bold)
                } }
                items(edges.filter { k !in collapsed || known[it.child]?.hasUnread == true }, key = { "$k/${it.child}" }) { child ->
                    val ch = known[child.child]
                    val recent = last == child.child
                    val unread = ch?.hasUnread == true
                    Row(Modifier.fillMaxWidth().background(if (recent) ActionFill else Color.Transparent, ActionShape),
                        verticalAlignment = Alignment.CenterVertically) {
                        Row(Modifier.weight(1f).heightIn(min = 48.dp).semantics { selected = recent }
                            .clickable { if (ch != null && !ch.invited) chat.openSpaceChannel(space.id, ch)
                                else chat.showRoomLink(RoomAddress(child.child, child.via)) }
                            .padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            if (voice) Icon(painterResource(R.drawable.ic_volume), null, Modifier.size(20.dp), tint = Muted)
                            else Text("#", Modifier.width(20.dp), color = Muted, fontWeight = FontWeight.Bold)
                            Column(Modifier.weight(1f)) {
                                Text(ch?.name ?: child.child, color = if (unread || recent) Strong else Normal,
                                    fontWeight = if (unread) FontWeight.Bold else FontWeight.Normal,
                                    maxLines = 1, overflow = TextOverflow.Ellipsis)
                                if (ch?.hasCall == true) Text(ch.voiceSummary(), color = BrandText,
                                    style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            }
                            if (unread) UnreadBadge(ch)
                        }
                        if (section.editable) IconButton(onClick = { edit = section to child }) { Icon(Icons.Default.MoreVert, "Arrange ${ch?.name ?: "channel"}") }
                    }
                }
            }
        }
    }
    edit?.let { (section, child) ->
        fun change(work: suspend () -> Unit) { edit = null; scope.launch {
            try { work(); refresh++ }
            catch (e: CancellationException) { throw e } catch (_: Exception) { error = "Couldn’t finish moving the channel. Refresh to see its current location." }
        } }
        AlertDialog(onDismissRequest = { edit = null }, title = { Text("Arrange channel") }, text = {
            LazyColumn(Modifier.heightIn(max = 350.dp)) {
                item { ActionButton(onClick = { change { service.reorder(section.parent, child.child, -1) } }) { Text("Move up") } }
                item { ActionButton(onClick = { change { service.reorder(section.parent, child.child, 1) } }) { Text("Move down") } }
                items(sections.filter { it.editable && it.parent != section.parent }, key = { it.parent }) { dest ->
                    ActionButton(onClick = { change { service.move(child.child, section.parent, dest.parent) } }) { Text("Move to ${dest.title}") }
                }
            }
        }, confirmButton = { ActionButton(onClick = { edit = null }) { Text("Cancel") } })
    }
}
