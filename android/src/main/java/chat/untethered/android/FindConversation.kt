package chat.untethered.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.matrix.rustcomponents.sdk.*

@Composable internal fun RoomLinkDialog(chat: ChatModel, target: RoomAddress, close: () -> Unit) {
    val nav = chat.navigation ?: return
    val scope = rememberCoroutineScope()
    var info by remember(target) { mutableStateOf<RoomPreviewInfo?>(null) }
    var error by remember(target) { mutableStateOf("") }
    var busy by remember(target) { mutableStateOf(false) }
    val joined = chat.places.find { !it.invited && (it.id == target.id || it.alias == target.id) }
    LaunchedEffect(target, joined?.id) {
        if (joined != null) { chat.goTo(joined.id, target.event); close(); return@LaunchedEffect }
        try { info = nav.preview(target) }
        catch (e: CancellationException) { throw e }
        catch (_: Exception) { error = "This homeserver couldn’t preview the room. You can still try to join." }
    }
    AlertDialog(onDismissRequest = close, title = { Text(info?.name ?: "Room preview") }, text = {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(info?.canonicalAlias ?: target.id)
            info?.let { Text("${it.numJoinedMembers} members"); it.topic?.let { topic -> Text(topic) } }
            if (error.isNotEmpty()) Text(error)
        }
    }, confirmButton = {
        Button(enabled = !busy && (info != null || error.isNotEmpty()), onClick = {
            busy = true
            scope.launch {
                try { chat.goTo(nav.join(target), target.event); close() }
                catch (e: CancellationException) { throw e }
                catch (_: Exception) { error = "Couldn’t join. This room may require an invitation." }
                finally { busy = false }
            }
        }) { Text("Join") }
    }, dismissButton = { TextButton(onClick = close) { Text("Cancel") } })
}

@Composable internal fun FindConversation(chat: ChatModel, close: () -> Unit) {
    val nav = chat.navigation ?: return
    var tab by rememberSaveable { mutableStateOf("New message") }
    var query by rememberSaveable { mutableStateOf("") }
    var picked by rememberSaveable { mutableStateOf(arrayListOf<String>()) }
    var people by remember { mutableStateOf(emptyList<UserProfile>()) }
    var rooms by remember { mutableStateOf(emptyList<RoomDescription>()) }
    var error by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    var create by rememberSaveable { mutableStateOf(false) }
    if (create) { CreatePlace(chat,null,close); return }
    fun preview(address: RoomAddress) { close(); chat.showRoomLink(address) }
    LaunchedEffect(tab, query) {
        error = ""; people = emptyList(); rooms = emptyList()
        delay(250)
        try {
            if (tab == "Explore") nav.directory(query.trim()).collect { rooms = it }
            if (tab == "New message" && query.isNotBlank()) people = nav.people(query.trim())
        } catch (e: CancellationException) { throw e }
        catch (_: Exception) { error = "Search is unavailable. Try a full Matrix ID or room address." }
    }
    fun pick(id: String) {
        if (id == chat.user || id in picked || picked.size >= 9) return
        picked = ArrayList(picked + id); query = ""
    }
    AlertDialog(onDismissRequest = close, title = { Text("Find a conversation") }, text = {
        LazyColumn(Modifier.heightIn(max = 400.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            item { Row {
                listOf("New message", "Join", "Explore").forEach {
                    TextButton(onClick = { tab = it; query = "" }) { Text(it, color = if (tab == it) BrandText else Muted) }
                }
            } }
            item { OutlinedTextField(query, { query = it }, singleLine = true,
                label = { Text(when (tab) { "Join" -> "Room link or alias"; "Explore" -> "Public directory"; else -> "Name or Matrix ID" }) }) }
            if (error.isNotEmpty()) item { Text(error) }
            if (tab == "Join") item { TextButton(enabled = chat.verified,onClick = { create = true }) { Text("Create a space") } }
            when (tab) {
                "New message" -> {
                    items(picked) { id -> TextButton(onClick = { picked = ArrayList(picked - id) }) { Text("Remove $id") } }
                    val full = query.trim()
                    if (full.startsWith('@') && ':' in full && full != chat.user && full !in picked)
                        item { TextButton(onClick = { pick(full) }) { Text("Add $full") } }
                    items(people.filter { it.userId !in picked }, key = { it.userId }) { person ->
                        TextButton(onClick = { pick(person.userId) }) { Text("${person.displayName.orEmpty()} ${person.userId}") }
                    }
                }
                "Explore" -> items(rooms, key = { it.roomId }) { room ->
                    TextButton(onClick = { preview(RoomAddress(room.alias ?: room.roomId)) }) {
                        Text("${room.name ?: room.alias ?: room.roomId} · ${room.joinedMembers}")
                    }
                }
            }
        }
    }, confirmButton = {
        if (tab == "Join") Button(enabled = query.isNotBlank(), onClick = {
            val address = RoomAddress.parse(query)
            if (address != null) preview(address) else error = "Enter a room alias, ID or Matrix room link."
        }) { Text("Preview room") }
        if (tab == "New message") Button(enabled = picked.isNotEmpty() && !busy, onClick = {
            busy = true
            scope.launch {
                try { chat.goTo(nav.direct(picked)); close() }
                catch (e: CancellationException) { throw e }
                catch (_: Exception) { error = "Couldn’t start an encrypted conversation with those people." }
                finally { busy = false }
            }
        }) { Text("Start chat") }
    }, dismissButton = { TextButton(onClick = close) { Text("Close") } })
}

@Composable internal fun BlockedPeople(nav: RoomNavigation, close: () -> Unit) {
    var blocked by remember { mutableStateOf(emptyList<String>()) }
    var loaded by remember { mutableStateOf(false) }
    var id by rememberSaveable { mutableStateOf("") }
    var error by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(nav) {
        try { blocked = nav.blocked(); loaded = true }
        catch (e: CancellationException) { throw e }
        catch (_: Exception) { error = "Couldn’t load blocked people." }
    }
    fun change(user: String, on: Boolean) {
        busy = true
        scope.launch {
            try { nav.block(user, on); blocked = if (on) (blocked + user).distinct() else blocked - user; id = ""; error = "" }
            catch (e: CancellationException) { throw e }
            catch (_: Exception) { error = "Couldn’t update blocked people. Check the Matrix ID." }
            finally { busy = false }
        }
    }
    AlertDialog(onDismissRequest = close, title = { Text("Blocked people") }, text = {
        LazyColumn(Modifier.heightIn(max = 350.dp)) {
            item { Text("Blocking hides this person’s messages and invitations across your Matrix account.") }
            item { OutlinedTextField(id, { id = it }, label = { Text("Full Matrix ID") }, singleLine = true) }
            item { TextButton(enabled = loaded && !busy && id.trim().startsWith('@') && ':' in id, onClick = { change(id.trim(), true) }) { Text("Block person") } }
            items(blocked, key = { it }) { user -> TextButton(enabled = !busy, onClick = { change(user, false) }) { Text("Unblock $user") } }
            if (error.isNotEmpty()) item { Text(error) }
        }
    }, confirmButton = { TextButton(onClick = close) { Text("Done") } })
}
