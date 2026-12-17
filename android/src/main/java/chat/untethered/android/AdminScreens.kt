package chat.untethered.android

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.json.JSONObject
import org.matrix.rustcomponents.sdk.*

@Composable
internal fun CreatePlace(chat: ChatModel, parent: Channel?, close: () -> Unit) {
    val admin = chat.administration ?: return
    val scope = rememberCoroutineScope()
    var name by rememberSaveable { mutableStateOf("") }
    var kind by rememberSaveable {
        mutableStateOf(if (parent == null) ChannelKind.Space else ChannelKind.Text)
    }
    var readOnly by rememberSaveable { mutableStateOf(false) }
    var created by rememberSaveable { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = { if (!busy) close() },
        title = { Text(if (parent == null) "Create space" else "Create in ${parent.name}") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                if (parent != null)
                    ChoiceButtons(ChannelKind.entries.map { it.name }, kind.name, !busy && created == null) {
                        kind = ChannelKind.valueOf(it)
                    }
                OutlinedTextField(
                    name,
                    { name = it },
                    singleLine = true,
                    enabled = !busy && created == null,
                    label = { Text("Name") },
                )
                if (kind != ChannelKind.Space) {
                    Row {
                        Checkbox(
                            readOnly,
                            if (busy || created != null) null else { on -> readOnly = on },
                        )
                        Text("Read-only for members")
                    }
                    Text("Encrypted channel · Members of the parent space can join.")
                }
                if (error.isNotBlank()) Text(error)
            }
        },
        confirmButton = {
            Button(
                enabled = !busy && name.isNotBlank(),
                onClick = {
                    busy = true
                    scope.launch {
                        try {
                            val id =
                                created
                                    ?: admin
                                        .create(
                                            name,
                                            parent?.id,
                                            kind,
                                            kind != ChannelKind.Space && readOnly,
                                        )
                                        .also { created = it }
                            if (parent != null) admin.link(parent.id, id)
                            chat.goTo(id)
                            close()
                        } catch (e: CancellationException) {
                            throw e
                        } catch (_: Exception) {
                            error =
                                created?.let {
                                    "Created $it, but couldn’t add it to the space. Retry linking."
                                } ?: "Couldn’t create the room."
                        } finally {
                            busy = false
                        }
                    }
                },
            ) {
                Text(if (created != null) "Retry linking" else "Create")
            }
        },
        dismissButton = { ActionButton(enabled = !busy, onClick = close) { Text("Close") } },
    )
}

@Composable
internal fun RoomAdministration(chat: ChatModel, channel: Channel, close: () -> Unit) {
    val admin = chat.administration ?: return
    val scope = rememberCoroutineScope()
    val rights = channel.rights
    var tab by rememberSaveable { mutableStateOf(if (rights.manage) "Details" else "Audit") }
    var name by rememberSaveable { mutableStateOf(channel.name) }
    var topic by rememberSaveable { mutableStateOf("") }
    var alias by rememberSaveable { mutableStateOf(channel.alias.orEmpty()) }
    var removingAlias by rememberSaveable { mutableStateOf(false) }
    var document by remember { mutableStateOf<JSONObject?>(null) }
    var actor by remember { mutableLongStateOf(Long.MIN_VALUE) }
    var field by rememberSaveable { mutableStateOf("invite") }
    var level by rememberSaveable { mutableStateOf("") }
    var people by remember { mutableStateOf(emptyList<RoomMember>()) }
    var person by remember { mutableStateOf<RoomMember?>(null) }
    var query by rememberSaveable { mutableStateOf("") }
    var reason by rememberSaveable { mutableStateOf("") }
    var memberAction by remember { mutableStateOf<MemberAction?>(null) }
    var audit by remember { mutableStateOf(emptyList<AuditEntry>()) }
    var next by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var note by remember { mutableStateOf("") }
    var creating by rememberSaveable { mutableStateOf(false) }
    var spaceTools by rememberSaveable { mutableStateOf(false) }
    if (spaceTools) {
        SpaceTools(chat,channel) { spaceTools = false }
        return
    }
    suspend fun reloadMembers() {
        people = checkNotNull(chat.preferences).people(channel.id)
    }
    fun apply(job: suspend () -> Unit) {
        if (busy) return
        busy = true
        note = ""
        scope.launch {
            try {
                job()
                note = "Saved."
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                note = "The change wasn’t confirmed. Refresh and check your permissions."
            } finally {
                busy = false
            }
        }
    }
    LaunchedEffect(channel.id, tab) {
        note = ""
        try {
            when (tab) {
                "Details" -> topic = admin.topic(channel.id)
                "Permissions" -> {
                    document = admin.power(channel.id)
                    actor = admin.member(channel.id, checkNotNull(chat.user)).rank
                }
                "Members" -> {
                    reloadMembers()
                    actor = admin.member(channel.id, checkNotNull(chat.user)).rank
                }
                "Audit" -> {
                    val page = admin.audit(channel.id, null)
                    audit = page.first
                    next = page.second
                }
            }
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            note = "Couldn’t load room settings."
        }
    }
    LaunchedEffect(document, field) {
        level = document?.let { RoomAdmin.required(it, field).toString() }.orEmpty()
    }
    val picture =
        rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
            if (uri != null) apply { admin.picture(channel.id, uri) }
        }
    if (creating) {
        CreatePlace(chat, channel) { creating = false }
        return
    }
    if (removingAlias) {
        AlertDialog(onDismissRequest = { removingAlias = false }, title = { Text("Remove $alias?") },
            text = { Text("Links using this address will stop opening the room.") },
            confirmButton = { ActionButton(destructive = true, onClick = {
                removingAlias = false
                apply { admin.removeAlias(channel.id, alias.trim()); alias = "" }
            }) { Text("Remove address") } },
            dismissButton = { ActionButton(onClick = { removingAlias = false }) { Text("Cancel") } })
        return
    }
    val action = memberAction
    if (action != null) {
        val target = if (action == MemberAction.Invite) query.trim() else person?.userId.orEmpty()
        AlertDialog(
            onDismissRequest = { if (!busy) memberAction = null },
            title = { Text("${action.name} $target?") },
            text = {
                Column {
                    Text("Applies to ${channel.name}.")
                    if (action != MemberAction.Invite)
                        OutlinedTextField(
                            reason,
                            { reason = it },
                            label = { Text("Reason (optional)") },
                        )
                    if (note.isNotBlank()) Text(note)
                }
            },
            confirmButton = {
                Button(
                    enabled = !busy,
                    onClick = {
                        apply {
                            admin.moderate(channel.id, target, action, reason)
                            memberAction = null
                            person = null
                            query = ""
                            reloadMembers()
                            // The HTTP write can finish before the SDK has applied the
                            // membership sync. Reflect the confirmed result immediately.
                            val membership = when (action) {
                                MemberAction.Invite -> MembershipState.Invite
                                MemberAction.Ban -> MembershipState.Ban
                                else -> MembershipState.Leave
                            }
                            people = people.map { if (it.userId == target) it.copy(membership = membership) else it }
                        }
                    },
                ) {
                    Text("Confirm")
                }
            },
            dismissButton = {
                ActionButton(enabled = !busy, onClick = { memberAction = null }) { Text("Cancel") }
            },
        )
        return
    }
    AlertDialog(
        onDismissRequest = { if (!busy) close() },
        title = { Text("Manage ${channel.name}") },
        text = {
            LazyColumn(
                Modifier.heightIn(max = 500.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                item {
                    ChoiceButtons(listOfNotNull("Details", "Permissions".takeIf { rights.powers },
                        "Members", "Audit"), tab, !busy) {
                        tab = it
                        person = null
                    }
                }
                if (note.isNotBlank()) item { Text(note) }
                if (channel.space) item {
                    ActionButton(onClick = { spaceTools = true }) { Text("Space-wide roles and activity") }
                }
                when (tab) {
                    "Details" -> {
                        if (rights.name)
                            item {
                                OutlinedTextField(
                                    name,
                                    { name = it },
                                    label = { Text("Room name") },
                                    singleLine = true,
                                )
                                ActionButton(
                                    enabled = !busy && name.isNotBlank(),
                                    onClick = { apply { admin.name(channel.id, name) } },
                                ) {
                                    Text("Save name")
                                }
                            }
                        if (rights.topic)
                            item {
                                OutlinedTextField(topic, { topic = it }, label = { Text("Topic") })
                                ActionButton(
                                    enabled = !busy,
                                    onClick = { apply { admin.setTopic(channel.id, topic) } },
                                ) {
                                    Text("Save topic")
                                }
                            }
                        if (rights.picture)
                            item {
                                ActionButton(
                                    enabled = !busy,
                                    onClick = { picture.launch(arrayOf("image/*")) },
                                ) {
                                    Text("Set room picture")
                                }
                            }
                        if (rights.alias)
                            item {
                                OutlinedTextField(
                                    alias,
                                    { alias = it },
                                    label = { Text("Local room alias") },
                                    singleLine = true,
                                )
                                ActionButton(
                                    enabled = !busy && alias.isNotBlank(),
                                    onClick = { apply { admin.canonical(channel.id, alias) } },
                                ) {
                                    Text("Publish canonical alias")
                                }
                                ActionButton(enabled = !busy && alias.isNotBlank(), destructive = true, onClick = { removingAlias = true }) {
                                    Text("Remove room address")
                                }
                            }
                        if (rights.channels && channel.space)
                            item {
                                ActionButton(onClick = { creating = true }) {
                                    Text("Create channel or category")
                                }
                            }
                    }
                    "Permissions" ->
                        document?.let { doc ->
                            val locked = doc.has(RoomAdmin.RESTORE)
                            item {
                                ActionButton(
                                    enabled = !busy,
                                    onClick = {
                                        apply {
                                            admin.posting(channel.id, !locked)
                                            document = admin.power(channel.id)
                                        }
                                    },
                                ) {
                                    Text(if (locked) "Restore posting" else "Make read-only")
                                }
                            }
                            item {
                                Kicker("REQUIRED POWER LEVEL")
                                ActionButton(enabled = !busy, onClick = { apply { document = admin.power(channel.id) } }) {
                                    Text("Reload permissions")
                                }
                            }
                            items(RoomAdmin.thresholds) { key ->
                                ActionButton(enabled = !busy, active = key == field, onClick = { field = key }) {
                                    Text(
                                        (if (key == field) "✓ " else "") +
                                            "$key · ${RoomAdmin.required(doc,key)}"
                                    )
                                }
                            }
                            item {
                                OutlinedTextField(
                                    level,
                                    { level = it },
                                    label = { Text("Required level for $field") },
                                    singleLine = true,
                                )
                                val value = level.toLongOrNull()
                                val original = RoomAdmin.required(doc, field)
                                Button(
                                    enabled =
                                        !busy &&
                                            value != null &&
                                            value in 0..minOf(100L, actor) &&
                                            original <= actor,
                                    onClick = {
                                        apply {
                                            admin.threshold(
                                                channel.id,
                                                field,
                                                original,
                                                checkNotNull(value),
                                            )
                                            document = admin.power(channel.id)
                                        }
                                    },
                                ) {
                                    Text("Save permission")
                                }
                            }
                        }
                    "Members" -> {
                        val selected = person
                        if (selected == null) {
                            item {
                                OutlinedTextField(
                                    query,
                                    { query = it },
                                    singleLine = true,
                                    label = { Text("Member or full Matrix ID") },
                                )
                            }
                            if (
                                rights.invite &&
                                    query.startsWith('@') &&
                                    ':' in query &&
                                    people.none {
                                        it.userId == query &&
                                            it.membership in
                                                listOf(
                                                    MembershipState.Join,
                                                    MembershipState.Invite,
                                                    MembershipState.Ban,
                                                )
                                    }
                            )
                                item {
                                    ActionButton(onClick = { memberAction = MemberAction.Invite }) {
                                        Text("Invite $query")
                                    }
                                }
                            items(
                                people.filter {
                                    it.membership in
                                        listOf(
                                            MembershipState.Join,
                                            MembershipState.Invite,
                                            MembershipState.Ban,
                                        ) &&
                                        (it.userId.contains(query, true) ||
                                            it.displayName.orEmpty().contains(query, true))
                                },
                                key = { it.userId },
                            ) { member ->
                                val state =
                                    when (member.membership) {
                                        MembershipState.Ban -> "banned"
                                        MembershipState.Invite -> "invited"
                                        else -> "joined"
                                    }
                                ActionButton(
                                    onClick = {
                                        person = member
                                        level = member.rank.toString()
                                        reason = ""
                                    }
                                ) {
                                    Text("${member.displayName ?: member.userId} · $state")
                                }
                            }
                        } else {
                            item {
                                Text(selected.userId)
                                Text("Power level: ${selected.rank}")
                            }
                            if (selected.userId != chat.user && selected.rank < actor) {
                                if (rights.powers && selected.membership == MembershipState.Join)
                                    item {
                                        OutlinedTextField(
                                            level,
                                            { level = it },
                                            label = { Text("Member power level") },
                                            singleLine = true,
                                        )
                                        val value = level.toLongOrNull()
                                        ActionButton(
                                            enabled =
                                                !busy &&
                                                    value != null &&
                                                    value in 0..minOf(100L, actor),
                                            onClick = {
                                                apply {
                                                    admin.assign(
                                                        channel.id,
                                                        selected,
                                                        checkNotNull(value),
                                                    )
                                                    person = null
                                                    reloadMembers()
                                                }
                                            },
                                        ) {
                                            Text("Assign level")
                                        }
                                    }
                                val actions = buildList {
                                    if (rights.kick && selected.membership == MembershipState.Join)
                                        add(MemberAction.Kick)
                                    if (
                                        rights.kick && selected.membership == MembershipState.Invite
                                    )
                                        add(MemberAction.Revoke)
                                    if (rights.ban && selected.membership != MembershipState.Ban)
                                        add(MemberAction.Ban)
                                    if (
                                        rights.ban &&
                                            rights.kick &&
                                            selected.membership == MembershipState.Ban
                                    )
                                        add(MemberAction.Unban)
                                }
                                items(actions) { op ->
                                    ActionButton(enabled = !busy, onClick = { memberAction = op }) {
                                        Text(op.name)
                                    }
                                }
                            }
                            item {
                                ActionButton(onClick = { person = null }) { Text("Back to members") }
                            }
                        }
                    }
                    "Audit" -> {
                        items(audit, key = { it.event }) { row ->
                            Column {
                                Text(row.label)
                                Text(
                                    "${row.actor} · ${java.text.DateFormat.getDateTimeInstance().format(java.util.Date(row.time))}",
                                    color = Muted,
                                )
                            }
                        }
                        next?.let { cursor ->
                            item {
                                ActionButton(
                                    enabled = !busy,
                                    onClick = {
                                        apply {
                                            val page = admin.audit(channel.id, cursor)
                                            audit = (audit + page.first).distinctBy { it.event }
                                            next = page.second
                                        }
                                    },
                                ) {
                                    Text("Load older activity")
                                }
                            }
                        }
                    }
                }
            }
        },
        confirmButton = { ActionButton(enabled = !busy, onClick = close) { Text("Done") } },
    )
}
