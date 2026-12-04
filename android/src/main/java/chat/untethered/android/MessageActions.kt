package chat.untethered.android

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import uniffi.matrix_sdk_base.EncryptionState

internal fun Context.copyMessage(value: String) {
    getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Matrix message", value))
}

@Composable internal fun MessageActions(chat: ChatModel, line: ChatLine, channel: Channel, close: () -> Unit,
                                        reply: () -> Unit, select: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var reason by rememberSaveable { mutableStateOf("") }
    var reporting by remember { mutableStateOf(false) }
    var reportError by remember { mutableStateOf(false) }
    val id = line.eventId
    val writable = !chat.viewingArchive && line.sourceRoom == channel.id
    var page by rememberSaveable { mutableStateOf("Actions") }
    var edit by rememberSaveable { mutableStateOf(line.text) }
    var query by rememberSaveable { mutableStateOf("") }
    var destinations by rememberSaveable { mutableStateOf(arrayListOf<String>()) }
    var confirmed by remember { mutableStateOf(false) }
    val targets = chat.channels.filter { it.id in destinations && it.rights.post }
    val plain = targets.filter { it.encryption != EncryptionState.ENCRYPTED }.map { it.id }
    val warn = channel.encryption != EncryptionState.NOT_ENCRYPTED && plain.isNotEmpty()
    LaunchedEffect(plain) { confirmed = false }
    AlertDialog(onDismissRequest = close, title = { Text(page) }, text = {
        when (page) {
            "Edit message" -> OutlinedTextField(edit, { edit = it }, label = { Text("Message") }, maxLines = 6)
            "Delete message?" -> Text("Remove this message for everyone in the room? This can’t be undone.")
            "Report message" -> Column {
                Text("Your homeserver receives the event ID and your reason. The app does not attach the decrypted message.")
                OutlinedTextField(reason, { reason = it }, label = { Text("Reason for report") })
                if (reportError) Text("The homeserver didn’t confirm the report.")
            }
            "React" -> Column {
                Row {
                    listOf("👍", "❤️", "😂", "🎉").forEach { emoji ->
                        TextButton(onClick = { if (id != null) chat.reaction(id, emoji); close() }) { Text(emoji) }
                    }
                }
                OutlinedTextField(query, { query = it }, singleLine = true, label = { Text("Emoji or reaction") })
            }
            "Forward message" -> Column {
                OutlinedTextField(query, { query = it }, singleLine = true, label = { Text("Find a room") })
                LazyColumn(Modifier.heightIn(max = 200.dp)) {
                    items(chat.channels.filter { it.rights.post && it.id != channel.id && it.name.contains(query, true) }, key = { it.id }) { room ->
                        TextButton(enabled = !chat.busy && (room.id in destinations || destinations.size < 5), onClick = {
                            destinations = ArrayList(if (room.id in destinations) destinations-room.id else destinations+room.id)
                            confirmed = false
                        }) {
                            Text(if (room.id in destinations) "✓ ${room.name}" else room.name)
                        }
                    }
                }
                Text("${targets.size} of 5 destinations")
                if (warn) {
                    Text("Server-readable destinations: ${targets.filter { it.id in plain }.joinToString { it.name }}.")
                    TextButton(onClick = { confirmed = !confirmed }) { Text(if (confirmed) "✓ Allow forwarding" else "Allow forwarding") }
                }
            }
            else -> LazyColumn {
                if (writable && channel.rights.post && line.canReply) item { TextButton(onClick = { reply(); close() }) { Text("Reply") } }
                if (id != null) {
                    if (writable && channel.rights.react) item { TextButton(onClick = { page = "React" }) { Text("React") } }
                    if (writable && channel.rights.post && line.editable) item { TextButton(onClick = { page = "Edit message" }) { Text("Edit") } }
                    if (writable && line.forwardable) item { TextButton(onClick = { page = "Forward message" }) { Text("Forward") } }
                    if (writable && chat.threadRoot == null) item { TextButton(onClick = { close(); chat.thread(id) }) { Text("Open thread") } }
                    if (writable && channel.canPin) item { TextButton(onClick = { close(); chat.pin(id, id !in channel.pins) }) {
                        Text(if (id in channel.pins) "Unpin message" else "Pin message")
                    } }
                    item { TextButton(onClick = { chat.copyLink(id, line.sourceRoom, context::copyMessage); close() }) { Text("Copy message link") } }
                    if (line.sender != chat.user) item { TextButton(onClick = { page = "Report message" }) { Text("Report message") } }
                }
                item { TextButton(onClick = { context.copyMessage(line.text); close() }) { Text("Copy text") } }
                item { TextButton(onClick = { select(); close() }) { Text("Select messages") } }
                item { TextButton(onClick = { chat.markUnread(); close() }) { Text("Mark unread") } }
                if (writable && id != null && (line.sender == chat.user || channel.canRedactOthers))
                    item { TextButton(onClick = { page = "Delete message?" }) { Text("Delete") } }
            }
        }
    }, confirmButton = {
        if (id != null) when (page) {
            "Report message" -> Button(enabled = reason.isNotBlank() && !reporting, onClick = {
                reporting = true
                scope.launch {
                    try { checkNotNull(chat.administration).report(line.sourceRoom,id,reason); close() }
                    catch (e: CancellationException) { throw e }
                    catch (_: Exception) { reportError = true }
                    finally { reporting = false }
                }
            }) { Text("Send report") }
            "Edit message" -> Button(enabled = edit.isNotBlank() && !chat.busy, onClick = { chat.edit(id, edit, close) }) { Text("Save edit") }
            "Delete message?" -> Button(enabled = !chat.busy, onClick = { chat.redact(id); close() }) { Text("Delete for everyone") }
            "React" -> Button(enabled = query.isNotBlank() && !chat.busy, onClick = { chat.reaction(id, query.trim()); close() }) { Text("React") }
            "Forward message" -> Button(enabled = targets.isNotEmpty() && (!warn || confirmed) && !chat.busy,
                onClick = { chat.forward(id, targets.map { it.id }, if (confirmed) plain.toSet() else emptySet(),
                    { queued -> destinations = ArrayList(destinations-queued) }, close) }) { Text("Forward") }
        }
    }, dismissButton = { TextButton(onClick = close) { Text("Cancel") } })
}
