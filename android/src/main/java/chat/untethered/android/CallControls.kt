package chat.untethered.android

import android.Manifest
import android.app.Activity
import android.content.pm.PackageManager
import android.media.projection.MediaProjectionManager
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.findViewTreeLifecycleOwner
import io.livekit.android.renderer.TextureViewRenderer
import uniffi.matrix_sdk_base.EncryptionState

@Composable
internal fun CallControls(chat: ChatModel) {
    val controller = chat.calls ?: return
    val call = controller.active
    val offer = controller.offer
    val selected = chat.room?.let { room -> chat.channels.firstOrNull { it.id == room.id } }
    val incoming = offer?.let { ring -> chat.channels.firstOrNull { it.id == ring.room } }
    val context = LocalContext.current
    var pendingRoom by rememberSaveable { mutableStateOf<String?>(null) }
    var pendingOffer by rememberSaveable { mutableStateOf<String?>(null) }
    var requestedProjection by rememberSaveable { mutableStateOf<String?>(null) }
    val permission =
        rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
            val target = chat.channels.firstOrNull { it.id == pendingRoom }
            val answer =
                controller.offer?.takeIf { it.event == pendingOffer && it.room == pendingRoom }
            if (!granted) chat.status = "Microphone permission is required for voice calls."
            else if (
                target != null &&
                    chat.verified &&
                    (answer != null || pendingOffer == null && chat.room?.id == target.id)
            )
                controller.begin(target, answer)
            pendingRoom = null
            pendingOffer = null
        }
    fun begin(room: Channel, ring: CallOffer?) {
        if (
            context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) ==
                PackageManager.PERMISSION_GRANTED
        )
            controller.begin(room, ring)
        else {
            pendingRoom = room.id
            pendingOffer = ring?.event
            permission.launch(Manifest.permission.RECORD_AUDIO)
        }
    }
    val projection =
        rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { result
            ->
            if (result.resultCode == Activity.RESULT_OK && result.data != null)
                controller.active?.takeIf { it.token == requestedProjection }?.screen(result.data)
            requestedProjection = null
        }
    if (call != null) {
        var expanded by rememberSaveable(call.token) { mutableStateOf(false) }
        var routing by rememberSaveable(call.token) { mutableStateOf(false) }
        var details by rememberSaveable(call.token) { mutableStateOf(false) }
        val owner = LocalView.current.findViewTreeLifecycleOwner()
        DisposableEffect(call, owner, expanded) {
            val observer = LifecycleEventObserver { _, event ->
                if (event == Lifecycle.Event.ON_STOP) call.watch(null)
            }
            owner?.lifecycle?.addObserver(observer)
            onDispose {
                owner?.lifecycle?.removeObserver(observer)
                call.watch(null)
            }
        }
        Column(Modifier.fillMaxWidth().padding(horizontal = 10.dp)) {
            Row {
                TextButton(onClick = { expanded = !expanded }, modifier = Modifier.weight(1f)) {
                    Text("${call.status} · ${call.channel.name}", maxLines = 1)
                }
                TextButton(onClick = call::end) { Text("Hang up") }
            }
            if (expanded && call.live) {
                if (call.controlError.isNotEmpty()) Text(call.controlError)
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    TextButton(onClick = { call.audio(mute = !call.muted) }) {
                        Text(if (call.muted) "Unmute" else "Mute")
                    }
                    TextButton(onClick = { call.audio(deafen = !call.deafened) }) {
                        Text(if (call.deafened) "Undeafen" else "Deafen")
                    }
                    TextButton(onClick = { routing = !routing }) { Text("Audio route") }
                }
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    TextButton(
                        enabled = !call.sharePending && requestedProjection == null,
                        onClick = {
                            if (call.sharing) call.screen(null)
                            else {
                                requestedProjection = call.token
                                val manager =
                                    context.getSystemService(MediaProjectionManager::class.java)
                                projection.launch(manager.createScreenCaptureIntent())
                            }
                        },
                    ) {
                        Text(if (call.sharing) "Stop sharing" else "Share screen")
                    }
                    TextButton(onClick = { details = !details }) { Text("Call details") }
                }
                if (details)
                    Text(
                        "Connection: ${call.quality} · ${call.receivedAudio}\nOther connected devices: ${call.people.size}. Screen sharing sends video only."
                    )
                if (routing) {
                    val bluetooth =
                        rememberLauncherForActivityResult(
                            ActivityResultContracts.RequestPermission()
                        ) {}
                    Row(Modifier.horizontalScroll(rememberScrollState())) {
                        for (route in call.routes) TextButton(
                            onClick = {
                                call.selectRoute(route)
                                routing = false
                            }
                        ) {
                            Text(if (call.route == route) "✓ $route" else route)
                        }
                        if (
                            Build.VERSION.SDK_INT >= 31 &&
                                context.checkSelfPermission(
                                    Manifest.permission.BLUETOOTH_CONNECT
                                ) != PackageManager.PERMISSION_GRANTED
                        )
                            TextButton(
                                onClick = {
                                    bluetooth.launch(Manifest.permission.BLUETOOTH_CONNECT)
                                }
                            ) {
                                Text("Allow Bluetooth")
                            }
                    }
                }
                for (screen in call.screens) {
                    TextButton(
                        onClick = {
                            call.watch(if (call.watching == screen.sid) null else screen.sid)
                        }
                    ) {
                        Text(
                            (if (call.watching == screen.sid) "Stop watching" else "Watch screen") +
                                " · ${screen.owner}"
                        )
                    }
                    val video = screen.video
                    val media = call.media
                    if (call.watching == screen.sid && video == null)
                        Text("Waiting for screen video…")
                    if (call.watching == screen.sid && video != null && media != null)
                        key(video, media) {
                            AndroidView(
                                factory = {
                                    TextureViewRenderer(it).also { view ->
                                        media.initVideoRenderer(view)
                                        view.contentDescription =
                                            "Shared screen from ${screen.owner}"
                                        video.addRenderer(view)
                                    }
                                },
                                modifier = Modifier.fillMaxWidth().height(170.dp),
                                onRelease = { view ->
                                    video.removeRenderer(view)
                                    view.release()
                                },
                            )
                        }
                }
            }
        }
    } else if (offer != null && incoming != null) {
        DisposableEffect(offer.event) {
            val audio = context.getSystemService(android.media.AudioManager::class.java)
            val ring =
                if (audio.ringerMode == android.media.AudioManager.RINGER_MODE_NORMAL)
                    runCatching {
                            android.media.RingtoneManager.getRingtone(
                                    context,
                                    android.media.RingtoneManager.getDefaultUri(
                                        android.media.RingtoneManager.TYPE_RINGTONE
                                    ),
                                )
                                ?.apply {
                                    isLooping = true
                                    play()
                                }
                        }
                        .getOrNull()
                else null
            onDispose { ring?.stop() }
        }
        AlertDialog(
            onDismissRequest = controller::decline,
            title = { Text("Incoming voice call") },
            text = { Text("${offer.caller} · ${incoming.name}") },
            confirmButton = { Button(onClick = { begin(incoming, offer) }) { Text("Answer") } },
            dismissButton = { TextButton(onClick = controller::decline) { Text("Decline") } },
        )
    } else if (
        selected != null &&
            chat.verified &&
            !chat.viewingArchive &&
            chat.threadRoot == null &&
            selected.encryption == EncryptionState.ENCRYPTED
    ) {
        TextButton(onClick = { begin(selected, null) }) {
            Text(
                when {
                    selected.hasCall -> "Join voice"
                    selected.direct -> "Start voice call"
                    selected.voice -> "Join voice channel"
                    else -> "Start quiet voice chat"
                }
            )
        }
    }
}
