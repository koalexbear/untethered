package chat.untethered.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import org.matrix.rustcomponents.sdk.*
import uniffi.matrix_sdk_ui.TimelineReadReceiptTracking

internal data class PollOption(val id: String, val label: String, val votes: Int, val mine: Boolean)
internal data class PollCard(val question: String, val options: List<PollOption>, val hidden: Boolean, val ended: Boolean, val max: Int)

internal suspend fun Room.discussionTimeline(focus: TimelineFocus) = timelineWithConfiguration(TimelineConfiguration(
    focus, TimelineFilter.All, null, DateDividerMode.DAILY, TimelineReadReceiptTracking.ALL_EVENTS, false))

@Composable internal fun PollView(chat: ChatModel, line: ChatLine, readOnly: Boolean) {
    val poll = line.poll ?: return
    val id = line.eventId
    val mine = poll.options.filter { it.mine }.map { it.id }
    var selected by remember(id, mine) { mutableStateOf(mine) }
    var confirmEnd by remember { mutableStateOf(false) }
    val showResults = poll.ended || !poll.hidden && mine.isNotEmpty()
    Column(Modifier.fillMaxWidth().padding(8.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
        Kicker(if (poll.ended) "POLL ENDED" else "POLL", BrandText)
        Text(poll.question, color = Strong)
        for (answer in poll.options) TextButton(enabled = !poll.ended && !readOnly && id != null, onClick = {
            selected = when {
                answer.id in selected -> selected - answer.id
                poll.max == 1 -> listOf(answer.id)
                selected.size < poll.max -> selected + answer.id
                else -> selected
            }
        }) {
            Text((if (answer.id in selected) "✓ " else "") + answer.label + if (showResults) " · ${answer.votes}" else "")
        }
        if (poll.hidden && !poll.ended) Text("Results hidden until the poll ends.", color = Muted)
        if (!poll.ended && !readOnly && id != null) {
            Row {
                TextButton(enabled = selected != mine && !chat.busy, onClick = { chat.vote(id, selected) }) {
                    Text(if (selected.isEmpty() && mine.isNotEmpty()) "Remove vote" else "Submit vote")
                }
                if (line.sender == chat.user) TextButton(onClick = { confirmEnd = true }) { Text("End poll") }
            }
        }
    }
    if (confirmEnd && id != null) AlertDialog(onDismissRequest = { confirmEnd = false }, title = { Text("End this poll?") },
        text = { Text("No more votes will be accepted and everyone will see the results.") },
        confirmButton = { TextButton(onClick = { confirmEnd = false; chat.endPoll(id) }) { Text("End poll now") } },
        dismissButton = { TextButton(onClick = { confirmEnd = false }) { Text("Cancel") } })
}

@Composable internal fun Discussions(chat: ChatModel, channel: Channel, close: () -> Unit) {
    var tab by rememberSaveable { mutableStateOf("Pinned messages") }
    var threads by remember { mutableStateOf(emptyList<Pair<String, String>>()) }
    var question by rememberSaveable { mutableStateOf("") }
    var answers by rememberSaveable { mutableStateOf("") }
    var hidden by rememberSaveable { mutableStateOf(false) }
    var multiple by rememberSaveable { mutableStateOf(false) }
    var error by remember { mutableStateOf("") }
    val options = answers.lineSequence().map(String::trim).filter(String::isNotEmpty).toList()
    LaunchedEffect(tab, channel.id) {
        if (tab == "Threads") {
            try { threads = chat.threadList(channel.id) }
            catch (e: CancellationException) { throw e }
            catch (_: Exception) { error = "Couldn’t load the thread list." }
        }
    }
    AlertDialog(onDismissRequest = close, title = { Text("Room discussions") }, text = {
        LazyColumn(Modifier.heightIn(max = 420.dp), verticalArrangement = Arrangement.spacedBy(5.dp)) {
            item { Row {
                listOfNotNull("Pinned messages", "Threads", "New poll".takeIf { channel.rights.post && !chat.viewingArchive }).forEach { label ->
                    TextButton(onClick = { tab = label; error = "" }) { Text(label) }
                }
            } }
            when (tab) {
                "Pinned messages" -> {
                    if (channel.pins.isEmpty()) item { Text("No pinned messages.") }
                    items(channel.pins, key = { it }) { id ->
                        TextButton(onClick = { close(); chat.jump(id) }) {
                            Text(chat.lines.find { it.eventId == id }?.text ?: id, maxLines = 2, overflow = TextOverflow.Ellipsis)
                        }
                    }
                }
                "Threads" -> {
                    val known = (threads + chat.lines.filter { it.threadReplies > 0u && it.eventId != null }
                        .map { it.eventId!! to it.text }).distinctBy { it.first }
                    if (known.isEmpty()) item { Text("No threads found.") }
                    items(known, key = { it.first }) { (id, body) ->
                        TextButton(onClick = { close(); chat.thread(id) }) { Text(body, maxLines = 2, overflow = TextOverflow.Ellipsis) }
                    }
                }
                "New poll" -> {
                    item { OutlinedTextField(question, { question = it }, singleLine = true, label = { Text("Question") }) }
                    item { OutlinedTextField(answers, { answers = it }, maxLines = 6, label = { Text("Answers, one per line") }) }
                    item { Row { Checkbox(multiple, { multiple = it }); Text("Allow multiple answers") } }
                    item { Row { Checkbox(hidden, { hidden = it }); Text("Hide results until the end") } }
                    item { Button(enabled = channel.rights.post && question.isNotBlank() && options.size in 2..20 && !chat.busy, onClick = {
                        chat.createPoll(question.trim(), options, if (multiple) options.size else 1, hidden, close)
                    }) { Text("Send poll") } }
                }
            }
            if (error.isNotBlank()) item { Text(error) }
        }
    }, confirmButton = { TextButton(onClick = close) { Text("Close") } })
}
