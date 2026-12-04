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
import kotlinx.coroutines.launch
import org.matrix.rustcomponents.sdk.*

private data class RoleChange(val room: Channel, val member: RoomMember, val level: Long)

private data class LogRow(val room: Channel, val entry: AuditEntry)

@Composable
internal fun SpaceTools(chat: ChatModel, space: Channel, close: () -> Unit) {
    val admin = chat.administration ?: return
    val scope = rememberCoroutineScope()
    var rooms by remember { mutableStateOf(emptyList<Channel>()) }
    var audit by rememberSaveable { mutableStateOf(true) }
    var filter by rememberSaveable { mutableStateOf("") }
    var target by rememberSaveable { mutableStateOf("") }
    var level by rememberSaveable { mutableStateOf("0") }
    var changes by remember { mutableStateOf(emptyList<RoleChange>()) }
    var checked by remember { mutableStateOf(emptySet<String>()) }
    var notes by remember { mutableStateOf(emptyList<String>()) }
    var logs by remember { mutableStateOf(emptyList<LogRow>()) }
    val cursors = remember { mutableStateMapOf<String, String?>() }
    var busy by remember { mutableStateOf(false) }
    LaunchedEffect(space, chat.spaceRevision) {
        try {
            val known = chat.places.associateBy { it.id }
            val sections = chat.spaces?.sections(space, known).orEmpty()
            rooms =
                sections
                    .flatMap { listOf(it.parent) + it.edges.map(ChildEdge::child) }
                    .distinct()
                    .mapNotNull(known::get)
                    .filterNot { it.invited }
            changes = emptyList()
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            notes = listOf("Couldn’t load the space hierarchy.")
        }
    }
    fun run(job: suspend (MutableList<String>) -> Unit) {
        if (busy) return
        busy = true
        scope.launch {
            val outcomes = mutableListOf<String>()
            try {
                job(outcomes)
            } catch (e: CancellationException) {
                throw e
            } finally {
                notes = outcomes
                busy = false
            }
        }
    }
    fun older() = run { outcomes ->
        for (room in rooms.filter { it.id !in cursors || cursors[it.id] != null }) {
            try {
                val page = admin.audit(room.id, cursors[room.id])
                logs =
                    (logs + page.first.map { LogRow(room, it) })
                        .distinctBy { it.room.id to it.entry.event }
                        .sortedByDescending { it.entry.time }
                cursors[room.id] = page.second
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                outcomes.add("${room.name}: couldn’t read activity.")
            }
        }
    }
    AlertDialog(
        onDismissRequest = { if (!busy) close() },
        title = { Text(space.name) },
        text = {
            LazyColumn(Modifier.heightIn(max = 530.dp)) {
                item {
                    Row {
                        TextButton(
                            enabled = !busy,
                            onClick = {
                                audit = true
                                notes = emptyList()
                            },
                        ) {
                            Text("Activity")
                        }
                        TextButton(
                            enabled = !busy,
                            onClick = {
                                audit = false
                                notes = emptyList()
                            },
                        ) {
                            Text("Roles")
                        }
                    }
                }
                if (audit) {
                    item {
                        OutlinedTextField(
                            filter,
                            { filter = it },
                            label = { Text("Filter by room, member or action") },
                        )
                        TextButton(
                            enabled =
                                !busy && rooms.any { it.id !in cursors || cursors[it.id] != null },
                            onClick = ::older,
                        ) {
                            Text(
                                if (cursors.isEmpty()) "Load space activity"
                                else "Load older activity"
                            )
                        }
                    }
                    items(
                        logs.filter {
                            "${it.room.name} ${it.room.id} ${it.entry.actor} ${it.entry.label}"
                                .contains(filter.trim(), true)
                        }
                    ) {
                        Text("${it.room.name} · ${it.entry.label}")
                        Text(
                            "${it.entry.actor} · ${java.text.DateFormat.getDateTimeInstance().format(java.util.Date(it.entry.time))}",
                            color = Muted,
                        )
                    }
                } else {
                    item {
                        OutlinedTextField(
                            target,
                            {
                                target = it
                                changes = emptyList()
                            },
                            enabled = !busy,
                            label = { Text("Full Matrix user ID") },
                        )
                        OutlinedTextField(
                            level,
                            {
                                level = it
                                changes = emptyList()
                            },
                            enabled = !busy,
                            label = { Text("New power level (0–100)") },
                        )
                        val wanted = level.toLongOrNull()
                        TextButton(
                            enabled =
                                !busy &&
                                    rooms.isNotEmpty() &&
                                    target.startsWith('@') &&
                                    ':' in target &&
                                    target != chat.user &&
                                    wanted != null &&
                                    wanted in 0..100,
                            onClick = {
                                run { outcomes ->
                                    val proposed = mutableListOf<RoleChange>()
                                    for (room in rooms) try {
                                        val member = admin.member(room.id, target)
                                        val mine =
                                            admin.member(room.id, checkNotNull(chat.user)).rank
                                        if (
                                            member.membership == MembershipState.Join &&
                                                room.rights.powers &&
                                                member.rank < mine &&
                                                wanted!! <= mine &&
                                                member.rank != wanted
                                        )
                                            proposed.add(RoleChange(room, member, wanted))
                                        else
                                            outcomes.add("${room.name}: unchanged or not eligible.")
                                    } catch (e: CancellationException) {
                                        throw e
                                    } catch (_: Exception) {
                                        outcomes.add(
                                            "${room.name}: member or permissions unavailable."
                                        )
                                    }
                                    changes = proposed
                                    checked = proposed.map { it.room.id }.toSet()
                                }
                            },
                        ) {
                            Text("Preview role changes")
                        }
                    }
                    items(changes, key = { it.room.id }) { c ->
                        Row {
                            Checkbox(
                                c.room.id in checked,
                                if (busy) null
                                else
                                    { on ->
                                        checked =
                                            if (on) checked + c.room.id else checked - c.room.id
                                    },
                            )
                            Text("${c.room.name}: ${c.member.rank} → ${c.level}")
                        }
                    }
                    if (changes.isNotEmpty())
                        item {
                            Button(
                                enabled = !busy && checked.isNotEmpty(),
                                onClick = {
                                    run { outcomes ->
                                        for (change in
                                            changes.filter { it.room.id in checked }) try {
                                            admin.assign(
                                                change.room.id,
                                                change.member,
                                                change.level,
                                            )
                                            changes = changes - change
                                            checked = checked - change.room.id
                                            outcomes.add("${change.room.name}: saved.")
                                        } catch (e: CancellationException) {
                                            throw e
                                        } catch (_: Exception) {
                                            outcomes.add(
                                                "${change.room.name}: not confirmed; preview again to refresh."
                                            )
                                        }
                                    }
                                },
                            ) {
                                Text("Apply to ${checked.size} rooms")
                            }
                        }
                }
                if (busy) item { LinearProgressIndicator() }
                items(notes) { Text(it) }
            }
        },
        confirmButton = { TextButton(enabled = !busy, onClick = close) { Text("Done") } },
    )
}
