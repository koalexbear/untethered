package chat.untethered.android

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

private val HangUp = Color(0xffbf3046)

@Composable
private fun CallStatus(call: AndroidCall, modifier: Modifier) {
    Column(modifier) {
        Text(call.channel.name, maxLines = 1, overflow = TextOverflow.Ellipsis, color = Strong,
            style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Box(Modifier.size(8.dp).background(if (call.live) Color(0xff3bb981) else Muted, CircleShape))
            val status = when {
                !call.live || call.status != "Voice connected" -> call.status
                call.deafened -> "Deafened · Mic off"
                call.muted -> "Mic muted"
                else -> call.status
            }
            Text(listOfNotNull(status, "Camera on".takeIf { call.cameraOn }, "Sharing".takeIf { call.sharing })
                .joinToString(" · "), color = Muted, style = MaterialTheme.typography.bodySmall)
        }
    }
}

@Composable
private fun CallKey(
    label: String,
    modifier: Modifier,
    enabled: Boolean = true,
    active: Boolean = false,
    end: Boolean = false,
    compact: Boolean = false,
    hold: AndroidCall? = null,
    onClick: () -> Unit,
    icon: @Composable () -> Unit,
) {
    val background = when {
        !enabled -> ActionFill
        end -> HangUp
        active -> Accent
        else -> ActionFill
    }
    val input = if (hold == null) Modifier.clickable(enabled, role = Role.Button, onClick = onClick)
    else Modifier.pointerInput(hold, enabled) {
        if (enabled) detectTapGestures(onPress = {
            hold.pressToTalk(true)
            try { tryAwaitRelease() } finally { hold.pressToTalk(false) }
        })
    }
    val shape = if (compact) CircleShape else ActionShape
    Column(
        modifier.heightIn(min = 48.dp).clip(shape).background(background)
            .then(if (active || end) Modifier else Modifier.border(1.dp, ActionEdge, shape))
            .then(input).semantics(mergeDescendants = true) {
                if (!enabled) disabled()
                if (compact) contentDescription = label
                if (hold != null) role = Role.Button
            }.padding(vertical = if (compact) 0.dp else 10.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(5.dp, Alignment.CenterVertically),
    ) {
        CompositionLocalProvider(LocalContentColor provides when {
            !enabled -> Muted.copy(alpha = .65f)
            end || active -> Color.White
            else -> Strong
        }) {
            icon()
            if (!compact) Text(label, style = MaterialTheme.typography.labelMedium, textAlign = TextAlign.Center)
        }
    }
}

@Composable
internal fun Microphone(call: AndroidCall, modifier: Modifier, compact: Boolean = false) {
    val off = call.muted || call.deafened
    val hold = call.pushToTalk
    CallKey(
        label = when {
            call.deafened -> "Mic off"
            hold -> if (off) "Hold to talk" else "Talking"
            off -> "Unmute"
            else -> "Mute"
        },
        modifier = modifier,
        enabled = call.live && !call.deafened,
        active = if (hold) !off else off,
        compact = compact,
        hold = if (hold) call else null,
        onClick = { call.audio(mute = !call.muted) },
    ) { MicIcon(off) }
}

@Composable
private fun MicIcon(off: Boolean) {
    val tint = LocalContentColor.current
    Icon(painterResource(R.drawable.ic_mic), null, Modifier.drawWithContent {
        drawContent()
        if (off) drawLine(tint, Offset(2.dp.toPx(), 2.dp.toPx()),
            Offset(size.width - 2.dp.toPx(), size.height - 2.dp.toPx()), 2.dp.toPx())
    })
}

internal fun Channel.voiceSummary(): String = when {
    callParticipants.isNotEmpty() -> "In voice: " + callParticipants.take(3).joinToString(", ") +
        if (callParticipants.size > 3) " +${callParticipants.size - 3}" else ""
    hasCall -> "Voice in progress"
    else -> "Nobody in voice"
}

@Composable
internal fun VoiceEntry(room: Channel, start: (CallEntry) -> Unit, muted: Boolean, toggleMute: () -> Unit) {
    Column(Modifier.fillMaxWidth().padding(bottom = 6.dp)) {
        Text(room.voiceSummary(), Modifier.padding(horizontal = 6.dp, vertical = 3.dp), color = Muted,
            fontSize = 13.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
        Row(verticalAlignment = Alignment.CenterVertically) {
            ActionButton(onClick = toggleMute,
                modifier = Modifier.semantics { selected = muted }) {
                MicIcon(muted)
                Spacer(Modifier.width(6.dp))
                Text(if (muted) "Mic off" else "Mic on")
            }
            ActionButton(onClick = { start(if (muted) CallEntry.JoinMuted else CallEntry.Join) },
                active = true, modifier = Modifier.weight(1f)) {
                Icon(Icons.Default.Call, null, Modifier.size(20.dp))
                Spacer(Modifier.width(8.dp))
                Text(if (muted) "Join muted" else "Join voice")
            }
        }
    }
}

@Composable
private fun EndCall(call: AndroidCall, modifier: Modifier, compact: Boolean = false) {
    CallKey("Hang up", modifier, end = true, compact = compact, onClick = call::end) {
        Icon(Icons.Default.Call, null, Modifier.rotate(135f))
    }
}

@Composable
internal fun CallBar(call: AndroidCall, expand: () -> Unit) {
    Row(Modifier.fillMaxWidth().background(Rail).padding(horizontal = 10.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(Modifier.weight(1f).heightIn(min = 48.dp).clip(ActionShape).background(Side)
            .clickable(onClickLabel = "Open call controls", role = Role.Button, onClick = expand)
            .padding(start = 12.dp, end = 6.dp, top = 5.dp, bottom = 5.dp),
            verticalAlignment = Alignment.CenterVertically) {
            CallStatus(call, Modifier.weight(1f))
            Icon(Icons.Default.KeyboardArrowUp, "Call controls", tint = Strong)
        }
        // Keep the expand arrow in place while connecting. A tap aimed at
        // it must never land on Unmute when the call goes live.
        Microphone(call, Modifier.size(48.dp), compact = true)
        EndCall(call, Modifier.size(48.dp), compact = true)
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun CallPanel(
    call: AndroidCall,
    close: () -> Unit,
    camera: (() -> Unit)?,
    canSwitch: Boolean,
    shareEnabled: Boolean,
    share: () -> Unit,
    preview: () -> Unit,
    peopleOpen: Boolean,
    people: () -> Unit,
    routesOpen: Boolean,
    routes: () -> Unit,
    content: @Composable ColumnScope.() -> Unit,
) {
    ModalBottomSheet(onDismissRequest = close, containerColor = Side,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 14.dp).padding(bottom = 12.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                CallStatus(call, Modifier.weight(1f))
                IconButton(onClick = close) { Icon(Icons.Default.KeyboardArrowDown, "Minimize call") }
            }
            Row(Modifier.fillMaxWidth().height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(7.dp)) {
                val tile = Modifier.weight(1f).fillMaxHeight()
                Microphone(call, tile)
                if (camera != null) {
                    CallKey(if (call.cameraOn) "Stop video" else "Start video", tile,
                        enabled = !call.cameraBusy, active = call.cameraOn, onClick = camera) {
                        Icon(painterResource(R.drawable.ic_camera), null)
                    }
                }
                CallKey(if (call.sharing) "Stop sharing" else "Share screen", tile,
                    enabled = shareEnabled, active = call.sharing, onClick = share) {
                    Icon(painterResource(R.drawable.ic_present), null)
                }
                EndCall(call, tile)
            }
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                if (call.controlError.isNotEmpty()) Text(call.controlError, color = MaterialTheme.colorScheme.error)
                if (canSwitch) ActionRow("Switch camera", Icons.Default.Refresh, onClick = call::flipCamera)
                GameEntry(call, close)
                if (call.localMarks != null) ActionRow("Your share", Icons.Default.PlayArrow, opensPage = true, onClick = preview)
                Row(Modifier.height(IntrinsicSize.Min)) {
                    ActionButton(onClick = { call.audio(deafen = !call.deafened) },
                        modifier = Modifier.weight(1f).fillMaxHeight(), active = call.deafened) {
                        Icon(painterResource(R.drawable.ic_headphones), null, Modifier.size(19.dp))
                        Spacer(Modifier.width(6.dp))
                        Text(if (call.deafened) "Undeafen" else "Deafen")
                    }
                    ActionButton(onClick = call::toggleTalkMode, modifier = Modifier.weight(1f).fillMaxHeight(),
                        active = call.pushToTalk) { Text(if (call.pushToTalk) "Use open mic" else "Use hold to talk") }
                }
                ActionButton(onClick = routes, modifier = Modifier.fillMaxWidth(), active = routesOpen) {
                    Icon(painterResource(R.drawable.ic_volume), null, Modifier.size(20.dp))
                    Spacer(Modifier.width(12.dp))
                    Text("Audio route", Modifier.weight(1f))
                    call.route?.let { Text(it, Modifier.weight(1f), textAlign = TextAlign.End) }
                    Icon(if (routesOpen) Icons.Default.KeyboardArrowUp else Icons.Default.KeyboardArrowDown, null)
                }
                if (routesOpen) AudioRoutes(call, routes)
                ActionButton(onClick = people, modifier = Modifier.fillMaxWidth(), active = peopleOpen) {
                    Icon(Icons.Default.Person, null, Modifier.size(20.dp))
                    Spacer(Modifier.width(12.dp))
                    Text("People · ${call.people.size + 1}", Modifier.weight(1f))
                    Icon(if (peopleOpen) Icons.Default.KeyboardArrowUp else Icons.Default.KeyboardArrowDown, null)
                }
                if (peopleOpen) CallPeople(call)
                content()
            }
        }
    }
}
