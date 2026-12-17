package chat.untethered.android

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.ArrowForward
import androidx.compose.material.icons.automirrored.filled.List
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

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
    if (page == "Forward message" && id != null) {
        DestinationPicker(chat, close, channel, id)
        return
    }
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
                        ActionButton(onClick = { if (id != null) chat.reaction(id, emoji); close() }, modifier = Modifier.weight(1f)) { Text(emoji) }
                    }
                }
                OutlinedTextField(query, { query = it }, singleLine = true, label = { Text("Emoji or reaction") })
            }
            else -> LazyColumn(Modifier.fillMaxWidth()) {
                if (writable && channel.rights.post && line.canReply) item {
                    ActionRow("Reply", Icons.AutoMirrored.Filled.ArrowBack) { reply(); close() }
                }
                if (id != null) {
                    if (writable && channel.rights.react) item { ActionRow("React", Icons.Default.Face, opensPage = true) { page = "React" } }
                    if (writable && channel.rights.post && line.editable) item { ActionRow("Edit", Icons.Default.Edit, opensPage = true) { page = "Edit message" } }
                    if (writable && line.forwardable) item { ActionRow("Forward", Icons.AutoMirrored.Filled.ArrowForward, opensPage = true) { page = "Forward message" } }
                    if (writable && chat.threadRoot == null) item { ActionRow("Open thread", Icons.AutoMirrored.Filled.List, opensPage = true) { close(); chat.thread(id) } }
                    if (writable && channel.canPin) item {
                        ActionRow(if (id in channel.pins) "Unpin message" else "Pin message", Icons.Default.Star) {
                            close(); chat.pin(id, id !in channel.pins)
                        }
                    }
                    item { ActionRow("Copy message link", Icons.Default.Share) { chat.copyLink(id, line.sourceRoom, context::copyMessage); close() } }
                }
                item { ActionRow("Copy text", Icons.Default.Create) { context.copyMessage(line.text); close() } }
                item { ActionRow("Select messages", Icons.Default.CheckCircle) { select(); close() } }
                item { ActionRow("Mark unread", Icons.Default.MailOutline) { chat.markUnread(); close() } }
                if (id != null && line.sender != chat.user) item {
                    ActionRow("Report message", Icons.Default.Warning, destructive = true) { page = "Report message" }
                }
                if (writable && id != null && (line.sender == chat.user || channel.canRedactOthers))
                    item { ActionRow("Delete", Icons.Default.Delete, destructive = true) { page = "Delete message?" } }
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
        }
    }, dismissButton = { ActionButton(onClick = close) { Text("Cancel") } })
}
