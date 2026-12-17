package chat.untethered.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import uniffi.matrix_sdk_base.EncryptionState

internal fun Channel.identity(spaces: List<String> = emptyList()): String {
    val context = when {
        direct -> peerIds.joinToString(", ")
        else -> (spaces + listOfNotNull(alias)).joinToString(" · ")
    }
    return context.ifBlank {
        when (memberCount) {
            0uL -> ""
            1uL -> "1 member"
            else -> "$memberCount members"
        }
    }
}

internal data class Destination(val room: Channel, val identity: String)

/** Resolve collisions against the whole list, before a search or tab hides any of the names. */
internal fun destinationLabels(rooms: List<Channel>, spaces: Map<String, List<String>>): List<Destination> {
    val rows = rooms.map { Destination(it, it.identity(spaces[it.id].orEmpty())) }
    fun Destination.key() = Triple(room.name.trim().lowercase(), room.kind, identity.lowercase())
    val counts = rows.groupingBy { it.key() }.eachCount()
    return rows.map { row ->
        if (counts.getValue(row.key()) == 1) row
        else {
            val hints = listOf(row.identity, row.room.preview.take(60), row.room.id)
            row.copy(identity = hints.filter(String::isNotBlank).joinToString(" · "))
        }
    }
}

@Composable
internal fun rememberDestinations(chat: ChatModel): List<Destination> {
    val spaces by produceState(emptyMap<String, List<String>>(), chat.spaces, chat.spaceRevision) {
        value = try {
            chat.spaces?.destinationSpaces(chat.places).orEmpty()
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            emptyMap()
        }
    }
    return remember(chat.channels, spaces) { destinationLabels(chat.channels, spaces) }
}

@Composable
internal fun DestinationRow(
    chat: ChatModel,
    room: Channel,
    identity: String,
    enabled: Boolean,
    checked: Boolean? = null,
    choose: () -> Unit,
) {
    val active = checked == true
    ActionButton(
        choose,
        Modifier.fillMaxWidth().semantics {
            if (checked != null) {
                role = Role.Checkbox
                toggleableState = ToggleableState(checked)
            }
        },
        enabled = enabled,
        active = active,
    ) {
        Face(chat, room.name, room.avatar, 40.dp, channel = !room.direct, voice = room.voice)
        Column(Modifier.weight(1f).padding(horizontal = 10.dp)) {
            Text(room.name, fontWeight = FontWeight.Bold, style = MaterialTheme.typography.titleMedium,
                maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text(room.kind, color = if (active) Color.White else BrandText, style = MaterialTheme.typography.labelMedium)
            if (identity.isNotBlank()) Text(identity, style = MaterialTheme.typography.bodySmall)
        }
        if (checked == null) Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, null)
        else Checkbox(checked, onCheckedChange = null, enabled = enabled,
            colors = CheckboxDefaults.colors(checkedColor = Color.White, checkmarkColor = Accent))
    }
}

/** Sharing stages a draft in one chat. Forwarding queues messages only after explicit selection. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun DestinationPicker(
    chat: ChatModel,
    close: () -> Unit,
    source: Channel? = null,
    eventId: String? = null,
) {
    val forwarding = source != null
    var query by rememberSaveable { mutableStateOf("") }
    var filter by rememberSaveable { mutableStateOf("All") }
    var selected by rememberSaveable { mutableStateOf(listOf<String>()) }
    var review by rememberSaveable { mutableStateOf(false) }
    var attempted by remember { mutableStateOf(false) }
    val destinations = rememberDestinations(chat).filter { (room) ->
        room.rights.post && room.id != source?.id && room.successor == null
    }
    val targets = destinations.filter { it.room.id in selected }
    val plain = targets.filter { it.room.encryption != EncryptionState.ENCRYPTED }
    val warn = forwarding && source?.encryption != EncryptionState.NOT_ENCRYPTED && plain.isNotEmpty()
    val plainIds = plain.map { it.room.id }.toSet()
    var confirmed by remember(plainIds) { mutableStateOf(false) }
    val list = rememberLazyListState()
    LaunchedEffect(query, filter, review) { list.scrollToItem(0) }
    val text = query.trim()
    val visible = if (review) targets else destinations.filter { (room, identity) ->
        (filter == "All" || room.direct == (filter == "DMs")) && (room.matches(text) || identity.contains(text, true))
    }
    ModalBottomSheet(
        onDismissRequest = { if (!chat.busy) close() },
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        containerColor = Side,
        dragHandle = null,
    ) {
        Column(Modifier.fillMaxWidth().fillMaxHeight(.9f).padding(horizontal = 14.dp, vertical = 10.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(if (forwarding) "Forward message" else "Share to a conversation",
                    Modifier.weight(1f), style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
                IconButton(enabled = !chat.busy, onClick = close) { Icon(Icons.Default.Close, "Cancel") }
            }
            if (!review) {
                OutlinedTextField(query, { query = it }, Modifier.fillMaxWidth(), singleLine = true,
                    leadingIcon = { Icon(Icons.Default.Search, null) },
                    label = { Text("Search chats, people or spaces") },
                    trailingIcon = if (query.isEmpty()) null else {
                        { IconButton(onClick = { query = "" }) { Icon(Icons.Default.Close, "Clear search") } }
                    })
                Row {
                    for (tab in listOf("All", "DMs", "Rooms")) ActionButton(
                        onClick = { filter = tab }, active = filter == tab,
                        modifier = Modifier.weight(1f).semantics { role = Role.Tab; this.selected = filter == tab },
                    ) { Text(tab) }
                }
            }
            if (!forwarding) Text("Choose a chat to review ${if (chat.incomingFiles.size == 1) "the file" else "the files"} before sending.",
                color = Muted, style = MaterialTheme.typography.bodySmall)
            if (attempted && chat.status.isNotEmpty())
                Text(chat.status, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
            LazyColumn(Modifier.weight(1f), state = list, verticalArrangement = Arrangement.spacedBy(3.dp)) {
                if (visible.isEmpty()) item {
                    Text(when {
                        chat.loadingRooms -> "Loading conversations…"
                        destinations.isEmpty() -> "No conversations you can post to."
                        else -> "No matching conversations."
                    }, Modifier.padding(12.dp), color = Muted)
                }
                if (warn && review) item {
                    Text("Server-readable destinations: " + plain.joinToString("; ") { (room, identity) ->
                        "${room.name} (${room.kind} · $identity)"
                    })
                    ActionButton(onClick = { confirmed = !confirmed }, active = confirmed) {
                        Text(if (confirmed) "✓ Allow forwarding" else "Allow forwarding")
                    }
                }
                items(visible, key = { it.room.id }) { (room, identity) ->
                    val picked = room.id in selected
                    DestinationRow(chat, room, identity, !chat.busy && (picked || selected.size < 5),
                        checked = if (forwarding) picked else null) {
                        if (!forwarding) {
                            attempted = true
                            chat.importShare(room)
                        }
                        else {
                            selected = if (picked) selected - room.id else selected + room.id
                            if (selected.isEmpty()) review = false
                            confirmed = false
                        }
                    }
                }
            }
            if (chat.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
            if (forwarding && eventId != null) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    ActionButton(onClick = { review = !review }, modifier = Modifier.weight(1f),
                        enabled = targets.isNotEmpty() || review) {
                        Text(if (review) "All chats" else "Selected · ${targets.size}/5")
                    }
                    val needsReview = warn && !confirmed
                    Button(enabled = targets.isNotEmpty() && targets.size == selected.size && !(needsReview && review) && !chat.busy,
                        modifier = Modifier.weight(1f).heightIn(min = 48.dp), onClick = {
                            if (needsReview) review = true
                            else {
                                attempted = true
                                chat.forward(eventId, targets.map { it.room.id }, if (confirmed) plainIds else emptySet(),
                                    { queued -> selected = selected - queued }, close)
                            }
                        }) { Text(if (needsReview && !review) "Review" else "Forward") }
                }
            }
        }
    }
}
