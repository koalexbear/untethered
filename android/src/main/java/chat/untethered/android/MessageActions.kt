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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

internal fun Context.copyMessage(value: String) {
    getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Matrix message", value))
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable internal fun MessageActions(chat: ChatModel, line: ChatLine, channel: Channel, close: () -> Unit,
                                        reply: (() -> Unit)?, select: () -> Unit) {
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
    if (page == "Actions") {
        ModalBottomSheet(onDismissRequest = close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
            containerColor = Side) {
            LazyColumn(Modifier.fillMaxWidth().heightIn(max = 480.dp), contentPadding = PaddingValues(start = 12.dp, end = 12.dp, bottom = 16.dp)) {
                item {
                    Text(line.name, Modifier.padding(horizontal = 8.dp, vertical = 4.dp), color = BrandText,
                        style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                if (writable && id != null && channel.rights.react) item {
                    Row(Modifier.fillMaxWidth().padding(vertical = 4.dp), horizontalArrangement = Arrangement.SpaceEvenly) {
                        for (emoji in listOf("👍", "❤️", "😂", "🎉")) {
                            FilledTonalIconButton(onClick = { chat.reaction(id, emoji); close() },
                                colors = IconButtonDefaults.filledTonalIconButtonColors(
                                    containerColor = if (line.reactions.any { it.key == emoji && it.mine }) Accent else ActionFill)) {
                                Text(emoji, fontSize = 21.sp)
                            }
                        }
                        FilledTonalIconButton(onClick = { page = "React" },
                            colors = IconButtonDefaults.filledTonalIconButtonColors(containerColor = ActionFill, contentColor = Strong)) {
                            Icon(Icons.Default.Add, "React")
                        }
                    }
                }
                if (reply != null) item {
                    ActionRow("Reply", Icons.AutoMirrored.Filled.ArrowBack) { reply(); close() }
                }
                if (id != null && writable && channel.rights.post && line.editable)
                    item { ActionRow("Edit", Icons.Default.Edit, opensPage = true) { page = "Edit message" } }
                if (id != null && writable && line.forwardable)
                    item { ActionRow("Forward", Icons.AutoMirrored.Filled.ArrowForward, opensPage = true) { page = "Forward message" } }
                item { ActionRow("Copy text", Icons.Default.Create) { context.copyMessage(line.text); close() } }
                if (id != null) {
                    if (writable && chat.threadRoot == null) item { ActionRow("Open thread", Icons.AutoMirrored.Filled.List, opensPage = true) { close(); chat.thread(id) } }
                    if (writable && channel.canPin) item {
                        ActionRow(if (id in channel.pins) "Unpin message" else "Pin message", Icons.Default.Star) {
                            close(); chat.pin(id, id !in channel.pins)
                        }
                    }
                    item { ActionRow("Copy message link", Icons.Default.Share) { chat.copyLink(id, line.sourceRoom, context::copyMessage); close() } }
                }
                item { ActionRow("Select messages", Icons.Default.CheckCircle) { select(); close() } }
                item { ActionRow("Mark unread", Icons.Default.MailOutline) { chat.markUnread(); close() } }
                if (id != null && line.sender != chat.user) item {
                    ActionRow("Report message", Icons.Default.Warning, destructive = true) { page = "Report message" }
                }
                if (writable && id != null && (line.sender == chat.user || channel.canRedactOthers))
                    item { ActionRow("Delete", Icons.Default.Delete, destructive = true) { page = "Delete message?" } }
            }
        }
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
            "React" -> OutlinedTextField(query, { query = it }, singleLine = true, label = { Text("Emoji or reaction") })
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
