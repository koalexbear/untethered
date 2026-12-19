package chat.untethered.android

import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.draw.drawBehind
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.colorResource
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import java.time.*
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale

// Desktop Dark, from rust-client/src/palette.rs. Keep distinct surfaces for navigation, chat and input.
internal val Accent = Color(0xff5865f2)
private val Rule = Color(0xff45474e)
private val hues = listOf(0xff5865a1, 0xff337a79, 0xff95613d, 0xff865b89, 0xff536bab).map { Color(it) }
internal val chatColors: ColorScheme @Composable get() = (if (LocalPalette.current == PhoneTheme.Light) lightColorScheme() else darkColorScheme()).copy(primary = BrandText, onPrimary = Rail, primaryContainer = Accent,
    onPrimaryContainer = Color.White, surface = Chat, background = Rail, surfaceVariant = Input,
    surfaceContainerHigh = Side, onSurface = Normal, onSurfaceVariant = Muted, outline = Muted, outlineVariant = Rule)

@Composable internal fun Kicker(text: String, color: Color = Muted) {
    Text(text, color = color, fontSize = 11.sp, fontWeight = FontWeight.Bold, letterSpacing = 1.2.sp)
}

@Composable internal fun BrandLogo(size: Dp) {
    Image(painterResource(R.drawable.yapwing), null,
        Modifier.size(size).background(colorResource(R.color.yapwing_lime), RoundedCornerShape(20)))
}

@Composable internal fun BrandLabel() {
    Kicker(stringResource(R.string.app_name).uppercase(), BrandText)
}

@Composable internal fun Face(chat: ChatModel, name: String, url: String?, size: Dp, channel: Boolean = false,
                             voice: Boolean = false, space: Boolean = false) {
    val bitmap = if (url == null) null else key(chat.user, url) {
        produceState(chat.cachedAvatar(url)) { if (value == null) value = chat.avatar(url) }.value
    }
    val color = if (channel) Input else remember(name) {
        hues[name.toByteArray().sumOf { it.toInt() and 255 } % hues.size]
    }
    Box(Modifier.size(size).clip(if (channel || space) RoundedCornerShape(12.dp) else CircleShape)
        .background(color).clearAndSetSemantics {},
        contentAlignment = Alignment.Center) {
        if (bitmap != null) Image(remember(bitmap) { bitmap.asImageBitmap() }, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        else if (voice) Icon(painterResource(R.drawable.ic_volume), null, Modifier.size(size * .58f), tint = Muted)
        else Text(if (channel) "#" else remember(name) { initials(name) }, color = if (channel) Muted else Color.White,
            fontSize = (size.value * if (channel) .60f else .39f).sp, fontWeight = FontWeight.SemiBold, maxLines = 1)
    }
}

private val whitespace = Regex("\\s+")
private fun initials(name: String) = name.trim().split(whitespace, limit = 3).take(2)
    .filter(String::isNotEmpty).joinToString("") { String(Character.toChars(it.codePointAt(0))) }
    .uppercase(Locale.getDefault())

private val clockFormat = DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT)
private val dayFormat = DateTimeFormatter.ofPattern("EEE, MMM d")
private fun localTime(time: Long) = Instant.ofEpochMilli(time).atZone(ZoneId.systemDefault())
private fun dayLabel(day: LocalDate): String = when (day) {
    LocalDate.now() -> "Today"
    LocalDate.now().minusDays(1) -> "Yesterday"
    else -> day.format(if (day.year == LocalDate.now().year) dayFormat else DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM))
}

private enum class InboxFilter(val label: String) { All("All rooms"), Direct("DMs"), Unread("Unread") }

@Composable
private fun RailButton(label: String, selected: Boolean, click: () -> Unit, caption: String = label, icon: @Composable () -> Unit) {
    Box(Modifier.fillMaxWidth().heightIn(min = 60.dp)
        .clickable(role = Role.Tab, onClick = click)
        .semantics { this.selected = selected; contentDescription = label },
        contentAlignment = Alignment.Center) {
        if (selected) Box(Modifier.align(Alignment.CenterStart).width(4.dp).height(32.dp)
            .background(BrandText, CircleShape))
        Column(Modifier.width(66.dp).background(if (selected) ActionFill else Color.Transparent, ActionShape)
            .padding(vertical = 5.dp).clearAndSetSemantics {}, horizontalAlignment = Alignment.CenterHorizontally) {
            icon()
            for (part in caption.split(' ', limit = 2)) {
                Text(part, color = if (selected) Strong else Muted,
                    fontSize = 11.sp, lineHeight = 15.sp, fontWeight = FontWeight.SemiBold,
                    textAlign = TextAlign.Center, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

@Composable internal fun ColumnScope.Inbox(chat: ChatModel, account: () -> Unit) {
    var filter by rememberSaveable { mutableStateOf(InboxFilter.All) }
    var picker by rememberSaveable { mutableStateOf(false) }
    val joined = remember(chat.places) { chat.places.filter { it.space && !it.invited }.sortedBy { it.name.lowercase() } }
    val space = joined.find { it.id == chat.activeSpace }
    fun select(option: InboxFilter) {
        filter = option
        chat.chooseSpace(null)
    }
    if (picker) SpacePicker(chat, allRooms = { select(InboxFilter.All) }) { picker = false }
    BackHandler(space != null) { chat.chooseSpace(null) }
    Row(Modifier.weight(1f).fillMaxWidth()) {
        if (joined.isNotEmpty()) Column(Modifier.fillMaxHeight().width(74.dp).background(Rail),
            horizontalAlignment = Alignment.CenterHorizontally) {
            LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(vertical = 6.dp)) {
                items(InboxFilter.entries, key = { it.name }) { option ->
                    RailButton(option.label, space == null && filter == option, { select(option) },
                        if (option == InboxFilter.All) "Rooms" else option.label) {
                        when (option) {
                            InboxFilter.All -> BrandLogo(36.dp)
                            InboxFilter.Direct -> Icon(Icons.Default.MailOutline, null, Modifier.size(28.dp), tint = Strong)
                            InboxFilter.Unread -> BadgedBox(badge = {
                                val count = chat.channels.count { it.hasUnread }
                                if (count > 0) Badge(containerColor = Color(0xffb62941), contentColor = Color.White) {
                                    Text(if (count > 99) "99+" else "$count")
                                }
                            }) { Icon(Icons.Default.Notifications, null, Modifier.size(28.dp), tint = Strong) }
                        }
                    }
                }
                item { HorizontalDivider(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), color = ActionEdge) }
                items(joined, key = { it.id }) { target ->
                    RailButton(target.name, space?.id == target.id, { chat.chooseSpace(target.id) }) {
                        Face(chat, target.name, target.avatar, 40.dp, space = true)
                    }
                }
            }
            IconButton(onClick = { picker = true }) { Icon(Icons.Default.Menu, "Switch space", tint = Strong) }
            IconButton(onClick = account) { Icon(Icons.Default.AccountCircle, "Account", Modifier.size(30.dp), tint = Strong) }
        }
        Column(Modifier.weight(1f).fillMaxHeight()) {
            if (space != null) key(space.id) { SpaceBrowser(chat, space) { picker = true } }
            else RoomList(chat, joined.isNotEmpty(), account, { picker = true }, filter, ::select)
        }
    }
}

@Composable
private fun ColumnScope.RoomList(
    chat: ChatModel, rail: Boolean, account: () -> Unit, picker: () -> Unit,
    filter: InboxFilter, select: (InboxFilter) -> Unit,
) {
    var searching by rememberSaveable { mutableStateOf(false) }
    var query by rememberSaveable { mutableStateOf("") }
    var discover by rememberSaveable { mutableStateOf(false) }
    var messages by rememberSaveable { mutableStateOf(false) }
    BackHandler(searching) { searching = false; query = "" }
    if (discover) FindConversation(chat) { discover = false }
    if (messages) SearchMessages(chat) { messages = false }
    val visible = remember(chat.channels, filter, query) { chat.channels.filter {
        it.matches(query.trim()) && when (filter) {
            InboxFilter.All -> true
            InboxFilter.Direct -> it.direct
            InboxFilter.Unread -> it.hasUnread
        }
    } }
    val duplicateNames = remember(chat.channels) {
        chat.channels.filter { it.direct }.groupingBy { it.name.trim().lowercase() }
            .eachCount().filterValues { it > 1 }.keys
    }
    Column(Modifier.fillMaxWidth().background(if (rail) Side else Rail).padding(start = 16.dp, end = 8.dp, top = 6.dp, bottom = 6.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Row(Modifier.weight(1f).heightIn(min = 48.dp).clickable(onClickLabel = "Switch space", onClick = picker),
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                if (!rail) BrandLogo(36.dp)
                Text(if (rail) filter.label else "Rooms", color = Strong, fontSize = 22.sp,
                    fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            IconButton(onClick = { discover = true }) { Icon(Icons.Default.Add, "Find a conversation") }
            IconButton(onClick = { searching = !searching; query = "" }) {
                Icon(if (searching) Icons.Default.Close else Icons.Default.Search, if (searching) "Close search" else "Search rooms")
            }
            if (!rail) IconButton(onClick = account) {
                Icon(Icons.Default.AccountCircle, "Account", tint = Muted, modifier = Modifier.size(28.dp))
            }
        }
        if (searching) {
            val focus = remember { FocusRequester() }
            OutlinedTextField(query, { query = it }, Modifier.fillMaxWidth().focusRequester(focus),
                label = { Text("Search rooms") }, singleLine = true)
            LaunchedEffect(Unit) { focus.requestFocus() }
            ActionButton(onClick = { messages = true }, modifier = Modifier.fillMaxWidth()) { Text("Search messages and mentions") }
        }
        if (!rail) Row(Modifier.horizontalScroll(rememberScrollState()).padding(top = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            InboxFilter.entries.forEach { option ->
                val selected = filter == option
                Box(Modifier.heightIn(min = 48.dp).clickable(role = Role.Tab) { select(option) }
                    .semantics { this.selected = selected }, contentAlignment = Alignment.Center) {
                    Text(option.label, Modifier.background(if (selected) Accent else Side, RoundedCornerShape(9.dp))
                        .padding(horizontal = 15.dp, vertical = 7.dp), color = if (selected) Color.White else Muted,
                        fontWeight = FontWeight.SemiBold, fontSize = 14.sp)
                }
            }
        }
    }
    HorizontalDivider(color = ActionEdge)
    if (visible.isEmpty() && chat.invitations.isEmpty()) Box(Modifier.weight(1f).fillMaxWidth().padding(24.dp), contentAlignment = Alignment.Center) {
        Text(when {
            chat.loadingRooms -> "Loading your rooms…"
            query.isNotBlank() -> "No rooms match “${query.trim()}”."
            filter == InboxFilter.Unread -> "You’re all caught up."
            filter == InboxFilter.Direct -> "No direct messages yet."
            else -> "No joined rooms yet."
        }, color = Muted)
    } else key(filter, query) {
        val state = rememberLazyListState()
        TrackScroll(chat, state)
        FollowLatest(state, chat.invitations.firstOrNull()?.id ?: visible.firstOrNull()?.id)
        LazyColumn(Modifier.weight(1f), state = state, contentPadding = PaddingValues(bottom = 12.dp)) {
            items(chat.invitations, key = { it.id }) { invite ->
                Column(Modifier.fillMaxWidth().background(Chat).padding(12.dp)) {
                    Kicker(if (invite.space) "SPACE INVITE" else if (invite.direct) "DM INVITE" else "ROOM INVITE", BrandText)
                    Text(invite.name, color = Strong)
                    invite.inviter?.let { Text("From $it", color = Muted, fontSize = 12.sp) }
                    Row {
                        ActionButton(enabled = !chat.busy, active = true, onClick = { chat.answerInvite(invite.id, true) }) { Text("Accept") }
                        ActionButton(enabled = !chat.busy, destructive = true, onClick = { chat.answerInvite(invite.id, false) }) { Text("Decline") }
                    }
                }
            }
            items(visible, key = { it.id }) { channel ->
                RoomRow(chat, channel, channel.direct && channel.name.trim().lowercase() in duplicateNames)
            }
        }
    }
}

// Both lists put the newest item at index zero. Compose normally anchors the
// first visible key when a row moves ahead of it. Follow the new first row
// only at the live edge; otherwise preserve the reader's place.
@Composable private fun FollowLatest(list: LazyListState, latestKey: String?, enabled: Boolean = true) {
    var previousLatest by remember(list) { mutableStateOf<String?>(null) }
    SideEffect {
        if (latestKey != previousLatest) {
            if (previousLatest != null && latestKey != null && enabled && !list.canScrollBackward && !list.isScrollInProgress)
                list.requestScrollToItem(0)
            previousLatest = latestKey
        }
    }
}

@Composable internal fun TrackScroll(chat: ChatModel, list: LazyListState) {
    LaunchedEffect(chat, list) {
        try { snapshotFlow { list.isScrollInProgress }.collect(chat::listScrolling) }
        finally { chat.listScrolling(false) }
    }
}

@Composable private fun RoomRow(chat: ChatModel, room: Channel, showIdentity: Boolean) {
    Row(Modifier.fillMaxWidth().clickable { chat.open(room) }.padding(start = 4.dp, end = 12.dp, top = 9.dp, bottom = 9.dp),
        verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.width(10.dp)) {
            if (room.hasUnread) Box(Modifier.size(5.dp).background(Strong, CircleShape))
        }
        Face(chat, room.name, room.avatar, 42.dp, channel = !room.direct, voice = room.voice)
        Column(Modifier.weight(1f).padding(start = 10.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(room.name, Modifier.weight(1f, fill = false), color = Strong, maxLines = 1, overflow = TextOverflow.Ellipsis,
                        fontSize = 16.sp, fontWeight = if (room.hasUnread) FontWeight.Bold else FontWeight.Medium)
                    if (room.direct || room.voice)
                        Text(if (room.direct) "DM" else "VOICE", Modifier.background(Input, RoundedCornerShape(5.dp))
                            .padding(horizontal = 5.dp), color = BrandText, fontWeight = FontWeight.Bold, fontSize = 10.sp)
                }
                if (room.hasUnread) UnreadBadge(room)
            }
            if (showIdentity) Text(room.peerIds.joinToString(", ").ifBlank { room.id },
                color = BrandText, fontSize = 13.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(if (room.hasCall) room.voiceSummary() else room.preview.ifBlank { room.identity().ifBlank { room.kind } },
                    Modifier.weight(1f), color = if (room.hasCall) BrandText else Muted,
                    maxLines = 1, overflow = TextOverflow.Ellipsis, fontSize = 14.sp)
                if (room.time > 0) {
                    val label = remember(room.time) {
                        val stamp = localTime(room.time)
                        if (stamp.toLocalDate() == LocalDate.now()) stamp.format(clockFormat) else dayLabel(stamp.toLocalDate())
                    }
                    Text(label, fontSize = 11.sp, color = Muted)
                }
            }
        }
    }
}

@Composable internal fun UnreadBadge(room: Channel) {
    val mention = room.mentions > 0u
    val count = if (mention) room.mentions else room.unread
    val label = when { count > 99u -> "99+"; count > 0u -> "$count"; else -> "•" }
    Text(label, Modifier.background(if (mention) Color(0xffb62941) else Input, CircleShape)
        .padding(horizontal = 7.dp).semantics { contentDescription = if (mention) "$count mentions" else "Unread: $label" },
        color = if (mention) Color.White else Strong, fontSize = 12.sp, lineHeight = 19.sp, fontWeight = FontWeight.Bold)
}

@OptIn(ExperimentalLayoutApi::class)
@Composable internal fun ColumnScope.Conversation(chat: ChatModel, startCall: ((CallEntry) -> Unit)?) {
    val room = chat.room ?: return
    val current = chat.channels.firstOrNull { it.id == room.id } ?: room
    // An unresolved alert may still redirect into a thread with its own draft.
    val canCompose = current.rights.post && chat.composerReady && chat.scrollTarget?.fromAlert != true
    val draft = chat.draft
    val replyId = draft.reply
    val upload = chat.transfers?.active?.get(chat.transferKey)
    val composer = remember { FocusRequester() }
    val keyboard = LocalSoftwareKeyboardController.current
    var focusReply by remember(room.id, chat.threadRoot) { mutableStateOf(false) }
    if (focusReply) LaunchedEffect(Unit) {
        composer.requestFocus()
        keyboard?.show()
        focusReply = false
    }
    fun canReply(line: ChatLine) = canCompose && upload == null && line.canReply && line.eventId != null &&
        line.sourceRoom == room.id && !chat.viewingArchive
    fun reply(line: ChatLine) {
        if (!canReply(line)) return
        chat.updateDraft(chat.draft.copy(reply = line.eventId))
        focusReply = true
    }
    var fieldValue by remember(room.id) { mutableStateOf(TextFieldValue(draft.text, TextRange(draft.text.length))) }
    LaunchedEffect(draft.text) {
        if (fieldValue.text != draft.text) fieldValue = TextFieldValue(draft.text, TextRange(draft.text.length))
    }
    var viewing by rememberSaveable { mutableStateOf<String?>(null) }
    var actions by rememberSaveable { mutableStateOf<String?>(null) }
    var selectionStart by rememberSaveable { mutableStateOf<String?>(null) }
    var selectionEnd by rememberSaveable { mutableStateOf<String?>(null) }
    var leave by remember { mutableStateOf(false) }
    var discussions by rememberSaveable { mutableStateOf(false) }
    var searchMessages by rememberSaveable { mutableStateOf(false) }
    var roomSettings by rememberSaveable { mutableStateOf(false) }
    var showPacks by rememberSaveable { mutableStateOf(false) }
    var voice by remember { mutableStateOf(false) }
    var editing by remember { mutableStateOf<PickedFile?>(null) }
    var playing by remember(room.id) { mutableStateOf<String?>(null) }
    val selected = remember(selectionStart, selectionEnd, chat.lines) {
        if (selectionStart == null) emptyList() else {
            val a = chat.lines.indexOfFirst { it.id == selectionStart }
            val b = chat.lines.indexOfFirst { it.id == (selectionEnd ?: selectionStart) }
            if (a < 0 || b < 0) emptyList() else chat.lines.subList(minOf(a, b), maxOf(a, b) + 1)
        }
    }
    val context = LocalContext.current
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { picked ->
        if (chat.room?.id == room.id && picked.isNotEmpty()) {
            val combined = (chat.draft.files + picked.map(Uri::toString)).distinct()
            if (combined.size > 10) chat.status = "Stage up to ten files at once."
            picked.filter { it.toString() in combined.take(10) }.forEach { uri ->
                runCatching { context.contentResolver.takePersistableUriPermission(uri, android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION) }
            }
            chat.updateDraft(chat.draft.copy(files = combined.take(10)))
        }
    }
    BackHandler {
        if (selectionStart != null) { selectionStart = null; selectionEnd = null }
        else if (chat.fromSearch) { chat.fromSearch = false; searchMessages = true }
        else if (chat.threadRoot != null) chat.closeThread() else if (chat.returnToReading) chat.returnFromJump() else chat.back()
    }
    val dmCalls = startCall != null && current.direct && !current.hasCall && !current.voice
    val joinVoice = startCall != null && (current.voice || current.hasCall)
    var joinMuted by rememberSaveable(room.id) { mutableStateOf(false) }
    val compactHeader = dmCalls && LocalConfiguration.current.screenWidthDp / LocalDensity.current.fontScale < 350
    Row(Modifier.fillMaxWidth().background(Side).padding(end = 6.dp, top = 5.dp, bottom = 5.dp),
        verticalAlignment = Alignment.CenterVertically) {
        IconButton(onClick = { if (chat.threadRoot == null) chat.back() else chat.closeThread() }) {
            Icon(Icons.AutoMirrored.Filled.ArrowBack, if (chat.threadRoot == null) "Back to rooms" else "Back to conversation")
        }
        Row(Modifier.weight(1f).heightIn(min = 48.dp).clip(ActionShape).clickable(
            role = Role.Button, onClickLabel = "People and room settings") { roomSettings = true },
            verticalAlignment = Alignment.CenterVertically) {
            if (!compactHeader) Face(chat, current.name, current.avatar, 34.dp, !current.direct, current.voice)
            Column(Modifier.weight(1f).padding(start = if (compactHeader) 0.dp else 8.dp)) {
                Text(current.name, color = Strong, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(if (chat.threadRoot != null) "Thread" else if (compactHeader && current.kind == "Direct message") "DM" else current.kind, color = Muted, fontSize = 12.sp,
                    maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            Icon(Icons.Default.ArrowDropDown, "People and room settings", tint = Muted)
        }
        if (dmCalls) {
            val colors = IconButtonDefaults.filledTonalIconButtonColors(containerColor = ActionFill, contentColor = Strong)
            FilledTonalIconButton(onClick = { startCall(CallEntry.Voice) }, colors = colors) {
                Icon(Icons.Default.Call, "Start voice call", Modifier.size(21.dp))
            }
            FilledTonalIconButton(onClick = { startCall(CallEntry.Video) }, colors = colors) {
                Icon(painterResource(R.drawable.ic_camera), "Start video call", Modifier.size(21.dp))
            }
        } else IconButton(onClick = { searchMessages = true }) { Icon(Icons.Default.Search, "Search messages") }
        if (chat.threadRoot == null) Box {
            var more by remember { mutableStateOf(false) }
            IconButton(onClick = { more = true }) { Icon(Icons.Default.MoreVert, "More options") }
            DropdownMenu(expanded = more, onDismissRequest = { more = false }) {
                if (dmCalls) DropdownMenuItem(text = { Text("Search messages") }, leadingIcon = { Icon(Icons.Default.Search, null) },
                    onClick = { more = false; searchMessages = true })
                DropdownMenuItem(text = { Text("Room discussions") }, leadingIcon = { Icon(Icons.Default.Star, null) },
                    onClick = { more = false; discussions = true })
                if (startCall != null && !dmCalls && !joinVoice)
                    DropdownMenuItem(text = { Text("Start quiet voice chat") }, leadingIcon = { Icon(Icons.Default.Call, null) },
                        onClick = { more = false; startCall(CallEntry.Voice) })
            }
        }
    }
    if (discussions) Discussions(chat, current) { discussions = false }
    if (roomSettings) chat.preferences?.let {
        RoomPreferences(chat, it, current, leave = { roomSettings = false; leave = true }) { roomSettings = false }
    }
    if (showPacks) PackPicker(chat,current,{image ->
        val start=fieldValue.selection.min
        val end=fieldValue.selection.max
        val token=":${image.code}:"
        val text=draft.text.replaceRange(start,end,"$token ")
        val next=draft.replace(text)
        chat.updateDraft(next.copy(pills=next.pills+Pill(start,token,image.url)))
        fieldValue=TextFieldValue(text,TextRange(start+token.length+1))
    }, unicode = { emoji ->
        val start = fieldValue.selection.min
        val next = draft.replace(draft.text.replaceRange(start,fieldValue.selection.max,emoji))
        chat.updateDraft(next)
        fieldValue = TextFieldValue(next.text,TextRange(start+emoji.length))
    }) { showPacks=false }
    if (searchMessages) SearchMessages(chat) { searchMessages = false }
    if (leave) AlertDialog(onDismissRequest = { leave = false }, title = { Text("Leave ${current.name}?") },
        text = { Text("You may need another invitation to rejoin.") },
        confirmButton = { ActionButton(onClick = { leave = false; chat.leaveChannel(room.id) }, destructive = true) { Text("Leave room") } },
        dismissButton = { ActionButton(onClick = { leave = false }) { Text("Cancel") } })
    if (selectionStart != null) Row(verticalAlignment = Alignment.CenterVertically) {
        Text("Tap the last message", Modifier.weight(1f).padding(start = 12.dp), color = Muted)
        ActionButton(enabled = selected.isNotEmpty(), onClick = {
            context.copyMessage(selected.joinToString("\n") { it.text })
            selectionStart = null; selectionEnd = null
        }) { Text("Copy (${selected.size})") }
        ActionButton(onClick = { selectionStart = null; selectionEnd = null }) { Text("Cancel") }
    }
    // A newly opened timeline (including a notification for this same
    // conversation) must not inherit the last list's numeric scroll index.
    val list = key(chat.timelineRevision) { rememberLazyListState() }
    TrackScroll(chat, list)
    var highlighted by remember(room.id) { mutableStateOf<String?>(null) }
    val groups = remember(chat.lines,chat.unreadMarker) { galleryRows(chat.lines,chat.unreadMarker) }
    val currentGroups by rememberUpdatedState(groups)
    val fade = remember(room.id) { Animatable(0f) }
    val scrollTarget = chat.scrollTarget
    LaunchedEffect(list, scrollTarget) {
        if (scrollTarget == null) return@LaunchedEffect
        while (true) {
            val index = snapshotFlow {
                val rows = currentGroups
                val i = rows.indexOfLast { group -> group.any { it.eventId == scrollTarget.position.event } }
                if (i < 0 || list.layoutInfo.totalItemsCount != rows.size + 1) -1 else rows.lastIndex - i
            }.first { it >= 0 }
            // If newer messages arrived while opening the alert, highlight it
            // in place rather than scrolling away from the live bottom.
            if (scrollTarget.fromAlert && list.layoutInfo.visibleItemsInfo.any { it.index == index }) break
            list.scrollToItem(index, scrollTarget.position.offset)
            if (list.firstVisibleItemIndex >= index || chat.history != HistoryState.Ready) break
            // Compose clamps scrollToItem if a short context page wouldn't fill
            // the viewport. Extend it before recording a different reading position.
            val oldest = chat.lines.firstOrNull()?.id ?: break
            chat.loadOlder(room.id)
            snapshotFlow { chat.lines.firstOrNull()?.id != oldest || chat.history != HistoryState.Loading }.first { it }
            if (chat.lines.firstOrNull()?.id == oldest) break
        }
        if (scrollTarget.highlight) highlighted = scrollTarget.position.event
        chat.scrolledTo(scrollTarget)
    }
    LaunchedEffect(highlighted) {
        if (highlighted != null) {
            fade.snapTo(.50f); fade.animateTo(0f, tween(1400)); highlighted = null
        }
    }
    LaunchedEffect(room.id, list) {
        snapshotFlow {
            if (list.isScrollInProgress || chat.scrollTarget != null) return@snapshotFlow null
            val row = list.layoutInfo.visibleItemsInfo.find { it.index == list.firstVisibleItemIndex } ?: return@snapshotFlow null
            val line = currentGroups.getOrNull(currentGroups.lastIndex - row.index)?.first() ?: return@snapshotFlow null
            if (line.id != row.key || line.eventId == null) return@snapshotFlow null
            if (!list.canScrollBackward && chat.focusedEvent == null) ReadingPosition("", 0)
            else ReadingPosition(line.eventId, list.firstVisibleItemScrollOffset, line.sourceRoom)
        }.filterNotNull().collect { chat.rememberReading(it.takeIf { pos -> pos.event.isNotEmpty() }) }
    }
    FollowLatest(list, groups.lastOrNull()?.last()?.id,
        enabled = chat.focusedEvent == null && (scrollTarget == null || scrollTarget.fromAlert))
    val newest = chat.lines.lastOrNull { it.eventId != null }?.eventId
    val atBottom by remember(list) { derivedStateOf { !list.canScrollBackward && !list.isScrollInProgress } }
    // Dialogs and bottom sheets keep the activity resumed, but take window focus.
    val canRead = (context.applicationContext as Untethered).chatResumed && LocalWindowInfo.current.isWindowFocused
    LaunchedEffect(list, newest, atBottom, scrollTarget, canRead) {
        if (canRead && atBottom && newest != null && scrollTarget == null) {
            if (chat.focusedEvent != null) chat.followContextEnd() else chat.readThrough(newest)
        }
    }
    LaunchedEffect(room.id, list) {
        snapshotFlow {
            val lines = chat.lines
            val layout = list.layoutInfo
            // Index 0 is newest. Older pages extend the high-index end without moving
            // existing keys. Use the measured list, not a stale index during a diff.
            val lastVisible = layout.visibleItemsInfo.lastOrNull()?.index ?: -1
            if (chat.history == HistoryState.Ready && layout.totalItemsCount == currentGroups.size + 1 &&
                lastVisible >= 0 && lastVisible >= currentGroups.lastIndex - 5) lines.firstOrNull()?.id else null
        }.filterNotNull().collect { oldest -> chat.loadOlder(room.id, oldest) }
    }
    if (chat.lines.isEmpty()) Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) {
        if (current.voice && chat.history == HistoryState.Start && chat.threadRoot == null) {
            Column(Modifier.padding(20.dp), horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Icon(painterResource(R.drawable.ic_volume), null, Modifier.size(48.dp)
                    .background(ActionFill, CircleShape).padding(10.dp), tint = BrandText)
                Text(current.name, color = Strong, style = MaterialTheme.typography.titleLarge,
                    fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(if (current.rights.post) "You can send messages here without joining voice." else "No messages yet.",
                    textAlign = TextAlign.Center, color = Muted)
            }
        } else HistoryEdge(chat.history, empty = true) { chat.loadOlder(room.id) }
    } else LazyColumn(Modifier.weight(1f).fillMaxWidth(), state = list, reverseLayout = true,
        contentPadding = PaddingValues(vertical = 10.dp)) {
        items(groups.size, key = { groups[groups.lastIndex - it].first().id }) { index ->
            val i = groups.lastIndex - index
            // A reverse-layout list reverses sibling placeables too; keep the date above its message.
            val group = groups[i]
            val line = group.first()
            val previous = groups.getOrNull(i - 1)?.last()
            Column(Modifier.background(if (selected.isNotEmpty() && line in selected) Input else Chat)
                .then(if (highlighted == line.eventId && highlighted != null) Modifier.drawBehind {
                    drawRect(Accent.copy(alpha = fade.value))
                } else Modifier)) {
                if (previous != null && previous.sourceRoom != line.sourceRoom)
                    Text("Room upgraded · earlier history is read-only", Modifier.padding(12.dp), color = BrandText)
                if (previous != null && chat.unreadMarker != null && previous.eventId == chat.unreadMarker)
                    Text("New messages", Modifier.padding(start = 16.dp, top = 5.dp), color = BrandText, fontSize = 12.sp)
                if (group.size > 1) {
                    val columns = if (group.size == 2 || group.size == 4) 2 else 3
                    if (previous == null || localTime(previous.time).toLocalDate() != localTime(line.time).toLocalDate())
                        Kicker(dayLabel(localTime(line.time).toLocalDate()))
                    Text("${line.name} · ${localTime(line.time).format(clockFormat)}", Modifier.padding(8.dp),color=Strong)
                    for (tiles in group.chunked(columns)) Row(Modifier.fillMaxWidth(),horizontalArrangement=Arrangement.spacedBy(3.dp)) {
                        for (tile in tiles) key(tile.id) {
                            GalleryTile(chat,tile,tile in selected || highlighted != null && highlighted == tile.eventId,
                                { if (selectionStart == null) viewing=tile.id else selectionEnd=tile.id },
                                { if (selectionStart == null) actions=tile.id else selectionEnd=tile.id }, Modifier.weight(1f))
                        }
                        repeat(columns - tiles.size) { Spacer(Modifier.weight(1f)) }
                    }
                } else MessageRow(chat, current.rights, line, previous, playing == line.id,
                    { playing = if (playing == line.id) null else line.id },
                    { if (selectionStart == null) { playing = null; viewing = line.id } else selectionEnd = line.id },
                    { if (selectionStart == null) actions = line.id else selectionEnd = line.id },
                    if (selectionStart == null && canReply(line)) ::reply else null)
            }
        }
        item(key = "history-edge", contentType = "history") {
            HistoryEdge(chat.history, empty = false) { chat.loadOlder(room.id) }
        }
    }
    Column(Modifier.fillMaxWidth().background(Side).padding(horizontal = 10.dp, vertical = 8.dp)) {
        if (joinVoice && !WindowInsets.isImeVisible && draft.files.isEmpty())
            VoiceEntry(current, startCall, joinMuted) { joinMuted = !joinMuted }
        val awayFromPresent by remember(list) { derivedStateOf { list.firstVisibleItemIndex >= 12 } }
        if (chat.focusedEvent != null || awayFromPresent || chat.returnToReading) Row {
            if (chat.returnToReading) ActionButton(onClick = chat::returnFromJump) { Text("Return to reading") }
            if (chat.focusedEvent != null || list.canScrollBackward)
                ActionButton(onClick = chat::present) { Text("Jump to present") }
        }
        if (chat.typing.isNotEmpty()) Text(chat.typing.take(3).joinToString(", ") { it.removePrefix("@").substringBefore(':') } +
            if (chat.typing.size == 1) " is typing…" else " are typing…", color = Muted, fontSize = 12.sp)
        if (!current.rights.post) Text("Read-only channel · You can read but cannot post.", color = Muted)
        if (canCompose && fieldValue.text == draft.text && fieldValue.selection.collapsed) {
            Completions(chat, fieldValue) { input, cursor ->
                fieldValue = TextFieldValue(input.text, TextRange(cursor))
                chat.updateDraft(input)
            }
        }
        if (replyId != null) {
            val target = remember(replyId, chat.lines) { chat.lines.find { it.eventId == replyId } }
            ComposerNote("Replying to ${target?.name ?: "message"}", target?.previewText.orEmpty(), "Cancel reply") { chat.updateDraft(draft.copy(reply = null)) }
        }
        if (draft.files.isNotEmpty()) {
            val destination = if (chat.threadRoot != null) "Thread in ${current.name}" else current.name
            Text("To: $destination · ${current.kind}" + current.identity().takeIf { it.isNotBlank() }?.let { " · $it" }.orEmpty(),
                Modifier.padding(horizontal = 8.dp), color = BrandText, style = MaterialTheme.typography.labelMedium,
                maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
        if (draft.files.isNotEmpty()) Row(Modifier.horizontalScroll(rememberScrollState())) {
            draft.files.forEach { raw -> key(raw) {
                val uri = remember(raw) { Uri.parse(raw) }
                val file by produceState<PickedFile?>(null, uri) {
                    try { value = matrixIo { PickedFile.inspect(context.contentResolver, uri) } }
                    catch (e: CancellationException) { throw e } catch (_: Exception) { /* Can remove an unreadable document. */ }
                }
                Column(Modifier.width(210.dp).padding(4.dp)) {
                    Text(file?.name ?: "Attachment", maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (file?.mime?.startsWith("image/") == true) {
                        val preview by produceState<android.graphics.Bitmap?>(null, uri) {
                            value = matrixIo { runCatching { StagedFiles.image(context, uri, 200) }.getOrNull() }
                        }
                        preview?.let { Image(it.asImageBitmap(), "Staged preview", Modifier.height(56.dp)) }
                    }
                    Row {
                        if (file?.mime?.startsWith("image/") == true) ActionButton(enabled = upload == null, modifier = Modifier.weight(1f),
                            onClick = { editing = file }) { Text("Edit image") }
                        ActionButton(enabled = upload == null, destructive = true, modifier = Modifier.weight(1f), onClick = {
                            chat.updateDraft(chat.draft.copy(files = chat.draft.files - raw)); StagedFiles.discard(context, uri)
                        }) { Text("Remove") }
                    }
                }
            } }
        }
        val error = chat.transfers?.errors?.get(chat.transferKey)
        if (upload != null) ComposerNote("Uploading ${upload.current} of ${upload.total}",
            upload.name + (upload.percent?.let { " · $it%" } ?: ""), "Cancel upload") { chat.transfers?.cancel(chat.transferKey) }
        else if (error != null && draft.files.isNotEmpty()) Text(error, color = Muted)
        Row(Modifier.fillMaxWidth().background(Input, RoundedCornerShape(16.dp)), verticalAlignment = Alignment.CenterVertically) {
            IconButton(enabled = !chat.busy && upload == null && canCompose, onClick = { picker.launch(arrayOf("*/*")) }) { Icon(Icons.Default.Add, "Attach a file", tint = Muted) }
            IconButton(enabled = canCompose && upload == null, onClick = { showPacks = true }) {
                Icon(Icons.Default.Face, "Emoji and stickers")
            }
            val hint = when {
                draft.files.isNotEmpty() -> "Add a caption"
                chat.threadRoot != null -> "Reply in thread"
                else -> "Message ${if (current.direct) "" else "#"}${current.name}"
            }
            BasicTextField(fieldValue, {
                fieldValue = it
                chat.updateDraft(draft.replace(it.text))
            }, Modifier.weight(1f).focusRequester(composer).padding(vertical = 12.dp)
                .semantics { contentDescription = hint }, enabled = canCompose && upload == null, maxLines = 5,
                textStyle = MaterialTheme.typography.bodyLarge.copy(color = Strong), cursorBrush = SolidColor(BrandText),
                decorationBox = { field -> Box {
                    if (fieldValue.text.isEmpty()) Text(hint,
                        maxLines = 1, overflow = TextOverflow.Ellipsis, color = Muted)
                    field()
                } })
            val ready = !chat.busy && upload == null && canCompose && (draft.text.isNotBlank() || draft.files.isNotEmpty())
            if (!ready && upload == null && draft.text.isBlank() && draft.files.isEmpty())
                FilledTonalIconButton(enabled = canCompose && !chat.busy, onClick = { voice = true },
                    colors = IconButtonDefaults.filledTonalIconButtonColors(containerColor = Side, contentColor = Strong)) {
                    Icon(painterResource(R.drawable.ic_mic), "Record voice message")
                }
            else
            IconButton(enabled = ready, onClick = {
                chat.send(draft) { if (chat.draft == draft) chat.updateDraft(RoomDraft()) }
            }) {
                Box(Modifier.size(32.dp).background(if (ready) Accent else Side, CircleShape), contentAlignment = Alignment.Center) {
                    Icon(Icons.AutoMirrored.Filled.Send, "Send", Modifier.size(18.dp), tint = if (ready) Color.White else Muted)
                }
            }
        }
    }
    if (voice) RecordVoice({ uri -> chat.updateDraft(chat.draft.copy(files = listOf(uri.toString()))) }) { voice = false }
    editing?.let { file -> ImageCrop(file, { editing = null }) { replacement ->
        chat.updateDraft(chat.draft.copy(files = chat.draft.files.map { if (it == file.uri.toString()) replacement.toString() else it }))
        StagedFiles.discard(context, file.uri)
    } }
    viewing?.let { id ->
        val media = chat.lines.firstOrNull { it.id == id }?.media
        val reader = chat.mediaReader
        if (media != null && reader != null) key(id) {
            val gallery = chat.lines.filter { it.media?.image == true || it.media?.playable == true }
            val index = gallery.indexOfFirst { it.id == id }
            MediaViewer(reader, media, gallery.getOrNull(index - 1)?.let { { viewing = it.id } },
                if (index < 0) null else gallery.getOrNull(index + 1)?.let { { viewing = it.id } }) { viewing = null }
        }
    }
    actions?.let { id -> chat.lines.find { it.id == id }?.let { line ->
        key(id) { MessageActions(chat, line, current, { actions = null },
            if (canReply(line)) ({ reply(line) }) else null, { selectionStart = id; selectionEnd = id }) }
    } }
}

@Composable private fun HistoryEdge(state: HistoryState, empty: Boolean, load: () -> Unit) {
    Box(Modifier.fillMaxWidth().heightIn(min = 48.dp), contentAlignment = Alignment.Center) {
        when (state) {
            HistoryState.Opening, HistoryState.Loading -> Text(if (empty) "Loading messages…" else "Loading older messages…", color = Muted)
            HistoryState.Start -> Text(if (empty) "No messages to show" else "Beginning of available history", color = Muted)
            HistoryState.Ready -> ActionButton(onClick = load) { Text("Load older messages") }
            HistoryState.Failed -> ActionButton(onClick = load) { Text("Couldn’t load messages · Retry") }
        }
    }
}

@Composable private fun ComposerNote(title: String, detail: String, action: String, remove: () -> Unit) {
    Row(Modifier.fillMaxWidth().padding(start = 12.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(title, color = BrandText, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
            Text(detail, color = Muted, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        IconButton(onClick = remove) { Icon(Icons.Default.Close, action, Modifier.size(18.dp)) }
    }
}

@Composable private fun SwipeReply(line: ChatLine, modifier: Modifier, reply: ((ChatLine) -> Unit)?,
                                   content: @Composable RowScope.() -> Unit) {
    val latestReply by rememberUpdatedState(reply)
    var distance by remember { mutableFloatStateOf(0f) }
    val threshold = with(LocalDensity.current) { 56.dp.toPx() }
    val gesture = if (reply == null) Modifier else Modifier.pointerInput(line.eventId, threshold) {
        try {
            detectHorizontalDragGestures(
                onDragEnd = {
                    if (distance >= threshold) latestReply?.invoke(line)
                    distance = 0f
                },
                onDragCancel = { distance = 0f },
            ) { _, delta -> distance = (distance - delta).coerceIn(0f, threshold * 1.4f) }
        } finally { distance = 0f }
    }
    Box(Modifier.fillMaxWidth().then(gesture)) {
        val offset = if (distance == 0f) Modifier else Modifier.clipToBounds().graphicsLayer { translationX = -distance }
        Row(offset.then(modifier), content = content)
        if (distance > 0) {
            val ready = distance >= threshold
            Icon(Icons.AutoMirrored.Filled.ArrowBack, null,
                Modifier.align(Alignment.CenterEnd).padding(end = 10.dp).size(28.dp)
                    .background(if (ready) Accent else ActionFill, CircleShape).padding(5.dp),
                tint = if (ready) Color.White else Muted)
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable private fun MessageRow(chat: ChatModel, rights: RoomRights, line: ChatLine, previous: ChatLine?, playing: Boolean, play: () -> Unit, openMedia: () -> Unit, actions: () -> Unit, reply: ((ChatLine) -> Unit)?) {
    val stamp = remember(line.time) { localTime(line.time) }
    val newDay = remember(stamp, previous?.time) { previous == null || stamp.toLocalDate() != localTime(previous.time).toLocalDate() }
    val compact = chat.preferences?.compact == true
    val header = compact || newDay || line.quote != null || previous?.sender != line.sender || line.time - previous.time > 300_000
    if (newDay) Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 14.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        HorizontalDivider(Modifier.weight(1f), color = Rule)
        Kicker(dayLabel(stamp.toLocalDate()))
        HorizontalDivider(Modifier.weight(1f), color = Rule)
    }
    SwipeReply(line, Modifier.fillMaxWidth().combinedClickable(onLongClickLabel = "Message actions", onLongClick = actions, onClick = actions)
        .padding(start = 14.dp, end = 16.dp, top = if (header) 8.dp else 1.dp, bottom = 2.dp), reply) {
        if (!compact) { if (header) Face(chat, line.name, line.avatar, 36.dp) else Spacer(Modifier.width(36.dp)) }
        Column(Modifier.padding(start = 10.dp)) {
            if (line.quote != null) Text("↳  ${line.quote.name}  ·  ${line.quote.body}",
                Modifier.clickable(onClickLabel = "Jump to quoted message") { chat.jump(line.quote.eventId, line.sourceRoom) }, color = Muted,
                fontSize = 12.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
            if (header) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(line.name, Modifier.weight(1f, fill = false), color = Strong, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(remember(stamp) { stamp.format(clockFormat) }, color = Muted, fontSize = 11.sp)
            }
            val reader = chat.mediaReader
            if (line.media != null && reader != null) MediaCard(line.media, reader, playing, play, openMedia)
            if (line.poll != null) PollView(chat, line, line.sourceRoom != chat.room?.id || chat.viewingArchive || !rights.post)
            else if (line.media?.name != line.text) RichMessage(chat, line, chat.fontSize)
            if (chat.preferences?.roomPreviews == true && line.media == null && line.html?.contains("data-mx-spoiler") != true) {
                val url = remember(line.text) { webLink.find(line.text)?.value?.trimEnd('.',',',')') }
                if (url != null) {
                    val title by produceState<String?>(null, line.sourceRoom, url) {
                        try { value = chat.preferences?.preview(line.sourceRoom,url) }
                        catch (e: CancellationException) { throw e } catch (_: Exception) { /* Link remains usable without metadata. */ }
                    }
                    title?.let { Text(it, Modifier.background(Input).padding(8.dp), color = BrandText, fontSize = 13.sp) }
                }
            }
            if (line.threadReplies > 0u && chat.threadRoot == null && line.eventId != null && line.sourceRoom == chat.room?.id)
                ActionButton(onClick = { chat.thread(line.eventId) }) { Text("Thread · ${line.threadReplies} replies") }
            if (line.failed) Text("Not sent", color = MaterialTheme.colorScheme.error, fontSize = 12.sp)
            if (line.edited) Text("Edited", color = Muted, fontSize = 11.sp)
            if (line.reactions.isNotEmpty() && line.eventId != null) Row(Modifier.horizontalScroll(rememberScrollState())) {
                line.reactions.forEach { reaction -> ActionButton(enabled = line.sourceRoom == chat.room?.id && !chat.viewingArchive && rights.react,
                    onClick = { chat.reaction(line.eventId, reaction.key) }) {
                    Text("${reaction.key} ${reaction.count}", color = if (reaction.mine) BrandText else Normal)
                } }
            }
        }
    }
}
internal fun galleryRows(lines: List<ChatLine>, unread: String?): List<List<ChatLine>> {
    fun eligible(line: ChatLine) = line.eventId != null && line.media?.image == true && line.media.name == line.text &&
        line.quote == null && !line.failed && !line.edited && line.reactions.isEmpty() && line.threadReplies == 0uL
    val groups = mutableListOf<MutableList<ChatLine>>()
    for (line in lines) {
        val group = groups.lastOrNull()
        val last = group?.last()
        if (group != null && group.size < 9 && last != null && eligible(last) && eligible(line) &&
            last.eventId != unread && last.sender == line.sender && last.sourceRoom == line.sourceRoom &&
            line.time-last.time in 0..60_000 && localTime(last.time).toLocalDate() == localTime(line.time).toLocalDate())
            group.add(line)
        else groups.add(mutableListOf(line))
    }
    return groups
}

private val webLink = Regex("https?://[^\\s<>]+", RegexOption.IGNORE_CASE)
