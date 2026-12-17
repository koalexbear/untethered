package chat.untethered.android

import android.Manifest
import android.app.Activity
import android.content.pm.PackageManager
import android.media.projection.MediaProjectionManager
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.findViewTreeLifecycleOwner
import io.livekit.android.renderer.TextureViewRenderer
import io.livekit.android.room.Room
import io.livekit.android.room.track.CameraPosition
import io.livekit.android.room.track.LocalVideoTrack
import io.livekit.android.room.track.Track
import io.livekit.android.room.track.VideoTrack
import io.livekit.android.util.flow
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
    var pendingVideo by rememberSaveable { mutableStateOf(false) }
    var requestedProjection by rememberSaveable { mutableStateOf<String?>(null) }
    var pendingQuality by rememberSaveable { mutableStateOf(ShareQuality.Source) }
    var pendingAudio by rememberSaveable { mutableStateOf(false) }
    val permission =
        rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
            val granted =
                context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) ==
                    PackageManager.PERMISSION_GRANTED &&
                    (!pendingVideo ||
                        context.checkSelfPermission(Manifest.permission.CAMERA) ==
                            PackageManager.PERMISSION_GRANTED)
            val target = chat.channels.firstOrNull { it.id == pendingRoom }
            val answer =
                controller.offer?.takeIf { it.event == pendingOffer && it.room == pendingRoom }
            if (!granted)
                chat.status =
                    if (pendingVideo)
                        "Camera and microphone permissions are required for video calls."
                    else "Microphone permission is required for voice calls."
            else if (
                target != null &&
                    chat.verified &&
                    (answer != null || pendingOffer == null && chat.room?.id == target.id)
            )
                controller.begin(target, answer, pendingVideo)
            pendingRoom = null
            pendingOffer = null
        }
    fun begin(room: Channel, ring: CallOffer?, video: Boolean = false) {
        val permissions =
            if (video) arrayOf(Manifest.permission.RECORD_AUDIO, Manifest.permission.CAMERA)
            else arrayOf(Manifest.permission.RECORD_AUDIO)
        if (
            permissions.all { context.checkSelfPermission(it) == PackageManager.PERMISSION_GRANTED }
        )
            controller.begin(room, ring, video)
        else {
            pendingRoom = room.id
            pendingOffer = ring?.event
            pendingVideo = video
            permission.launch(permissions)
        }
    }
    val activity = context as? MainActivity
    val request = activity?.notificationRing
    LaunchedEffect(request, chat.verified, chat.channels, controller) {
        if (request != null && chat.verified) {
            val (ring, answerNow) = request
            val channel = chat.channels.find { it.id == ring.room } ?: return@LaunchedEffect
            controller.incoming(ring)
            val validated =
                controller.offer?.takeIf { it.event == ring.event && it.room == ring.room }
            activity.notificationRing = null
            if (answerNow && validated != null) begin(channel, validated)
        }
    }
    val projection =
        rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { result
            ->
            if (result.resultCode == Activity.RESULT_OK && result.data != null)
                controller.active
                    ?.takeIf { it.token == requestedProjection }
                    ?.screen(result.data, pendingQuality, pendingAudio)
            requestedProjection = null
            pendingAudio = false
        }
    if (call != null) {
        var expanded by rememberSaveable(call.token) { mutableStateOf(false) }
        var routing by rememberSaveable(call.token) { mutableStateOf(false) }
        var details by rememberSaveable(call.token) { mutableStateOf(false) }
        var participants by rememberSaveable(call.token) { mutableStateOf(false) }
        var settings by rememberSaveable(call.token) { mutableStateOf(false) }
        var preview by rememberSaveable(call.token) { mutableStateOf<String?>(null) }
        var cameraRequest by rememberSaveable { mutableStateOf<String?>(null) }
        val cameraPermission =
            rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { allowed
                ->
                if (allowed && controller.active?.token == cameraRequest)
                    controller.active?.camera(true)
                else if (!allowed) chat.status = "Camera permission is required to send video."
                cameraRequest = null
            }
        val owner = LocalView.current.findViewTreeLifecycleOwner()
        val receiveCameras by rememberUpdatedState(expanded && participants)
        LaunchedEffect(call, expanded, participants) {
            call.visibleCameras(
                receiveCameras &&
                    owner?.lifecycle?.currentState?.isAtLeast(Lifecycle.State.STARTED) != false
            )
            if (!expanded) call.watch(null)
        }
        DisposableEffect(call, owner) {
            val observer = LifecycleEventObserver { _, event ->
                if (event == Lifecycle.Event.ON_START) call.visibleCameras(receiveCameras)
                if (event == Lifecycle.Event.ON_PAUSE && call.pushToTalk) call.pressToTalk(false)
                if (event == Lifecycle.Event.ON_STOP) {
                    if (
                        (context as? Activity)?.isChangingConfigurations != true &&
                            call.floating == null
                    )
                        call.watch(null)
                    call.visibleCameras(false)
                }
            }
            owner?.lifecycle?.addObserver(observer)
            onDispose {
                owner?.lifecycle?.removeObserver(observer)
                if (
                    (context as? Activity)?.isChangingConfigurations != true &&
                        call.floating == null
                )
                    call.watch(null)
                call.visibleCameras(false)
            }
        }
        CallBar(call) { expanded = true }
        if (expanded && call.live) {
            val hasCamera = context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)
            val canSwitch = remember(call.cameraOn) {
                call.cameraOn && runCatching {
                    context.getSystemService(android.hardware.camera2.CameraManager::class.java).cameraIdList.size > 1
                }.getOrDefault(false)
            }
            fun camera() {
                if (call.cameraOn) call.camera(false)
                else if (context.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED)
                    call.camera(true)
                else {
                    cameraRequest = call.token
                    cameraPermission.launch(Manifest.permission.CAMERA)
                }
            }
            CallPanel(
                call, close = { expanded = false; participants = false; routing = false; preview = null },
                camera = if (hasCamera) ::camera else null, canSwitch = canSwitch,
                shareEnabled = !call.sharePending && requestedProjection == null,
                share = { if (call.sharing) call.screen(null) else settings = true },
                preview = { preview = call.localMarks?.sid },
                peopleOpen = participants, people = { participants = !participants },
                routesOpen = routing, routes = { routing = !routing },
            ) {
                ActionButton(onClick = { details = !details }, modifier = Modifier.fillMaxWidth(), active = details) {
                    Icon(Icons.Default.Info, null, Modifier.size(20.dp))
                    Spacer(Modifier.width(12.dp))
                    Text("Call details", Modifier.weight(1f))
                    Icon(if (details) Icons.Default.KeyboardArrowUp else Icons.Default.KeyboardArrowDown, null)
                }
                if (settings)
                    ShareSettings(call.shareQuality, { settings = false }) { quality, audio ->
                        settings = false
                        pendingQuality = quality
                        pendingAudio = audio
                        requestedProjection = call.token
                        projection.launch(
                            context
                                .getSystemService(MediaProjectionManager::class.java)
                                .createScreenCaptureIntent()
                        )
                    }
                if (details)
                    Text(
                        "Connection: ${call.quality} · ${call.networkRoute} · ${call.receivedAudio}\nOther connected devices: ${call.people.size}" +
                            if (call.sharing)
                                " · ${call.shareQuality.label} · ${if(call.playbackAudio) "Playback audio included" else "Video only"}"
                            else ""
                    )
                val localSheet = call.localMarks
                val room = call.media
                val localVideo =
                    room?.localParticipant?.getTrackPublication(Track.Source.SCREEN_SHARE)?.track
                        as? VideoTrack
                if (
                    room != null &&
                        localSheet != null &&
                        localVideo != null &&
                        preview == localSheet.sid
                )
                    ShareViewer(
                        call,
                        room,
                        localSheet,
                        localVideo,
                        "Your shared screen",
                        "Close preview",
                    ) {
                        preview = null
                    }
                for (screen in call.screens) {
                    ActionButton(
                        modifier = Modifier.fillMaxWidth(),
                        active = call.watching == screen.sid,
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
                    val sheet = call.watchedMarks
                    if (sheet?.sid == screen.sid && video != null && media != null)
                        ShareViewer(
                            call,
                            media,
                            sheet,
                            video,
                            "Shared screen from ${screen.owner}",
                            "Stop watching",
                        ) {
                            call.watch(null)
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
            title = { Text(if (offer.video) "Incoming video call" else "Incoming voice call") },
            text = { Text("${offer.caller} · ${incoming.name}") },
            confirmButton = {
                Column {
                    Button(onClick = { begin(incoming, offer) }) { Text("Answer") }
                    if (offer.video)
                        ActionButton(onClick = { begin(incoming, offer, true) }) {
                            Text("Answer with video")
                        }
                }
            },
            dismissButton = { ActionButton(onClick = controller::decline, destructive = true) { Text("Decline") } },
        )
    } else if (
        selected != null &&
            chat.verified &&
            !chat.viewingArchive &&
            chat.threadRoot == null &&
            selected.encryption == EncryptionState.ENCRYPTED
    ) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 3.dp).height(IntrinsicSize.Min)) {
            ActionButton(onClick = { begin(selected, null) }, modifier = Modifier.weight(1f).fillMaxHeight()) {
                Icon(Icons.Default.Call, null, Modifier.size(19.dp))
                Spacer(Modifier.width(8.dp))
                Text(
                    when {
                        selected.hasCall -> "Join voice"
                        selected.direct -> "Start voice call"
                        selected.voice -> "Join voice channel"
                        else -> "Start quiet voice chat"
                    }
                )
            }
            if (selected.direct && !selected.hasCall)
                ActionButton(onClick = { begin(selected, null, true) }, modifier = Modifier.weight(1f).fillMaxHeight()) {
                    Icon(painterResource(R.drawable.ic_camera), null, Modifier.size(19.dp))
                    Spacer(Modifier.width(8.dp))
                    Text("Start video call")
                }
        }
    }
}

@Composable
internal fun AudioRoutes(call: AndroidCall, close: () -> Unit) {
    val context = LocalContext.current
    val bluetooth = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {}
    for (route in call.routes) {
        ActionButton(onClick = { call.selectRoute(route); close() }, modifier = Modifier.fillMaxWidth(),
            active = call.route == route) {
            Text(if (call.route == route) "✓ $route" else route)
        }
    }
    if (Build.VERSION.SDK_INT >= 31 &&
        context.checkSelfPermission(Manifest.permission.BLUETOOTH_CONNECT) != PackageManager.PERMISSION_GRANTED)
        ActionButton(onClick = { bluetooth.launch(Manifest.permission.BLUETOOTH_CONNECT) }) { Text("Allow Bluetooth") }
}

@Composable
private fun ShareSettings(
    initial: ShareQuality,
    close: () -> Unit,
    choose: (ShareQuality, Boolean) -> Unit,
) {
    var quality by rememberSaveable { mutableStateOf(initial) }
    var audio by rememberSaveable { mutableStateOf(false) }
    AlertDialog(
        onDismissRequest = close,
        title = { Text("Share screen") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                Text("Capture quality")
                for (option in ShareQuality.entries) ActionButton(onClick = { quality = option },
                    modifier = Modifier.fillMaxWidth(), active = quality == option) {
                    Text((if (quality == option) "✓ " else "") + option.label)
                }
                if (Build.VERSION.SDK_INT >= 29) {
                    Row(
                        Modifier.fillMaxWidth().heightIn(min = 48.dp).toggleable(
                            value = audio,
                            role = Role.Checkbox,
                            onValueChange = { audio = it },
                        ),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Checkbox(audio, null)
                        Text("Include device playback audio")
                    }
                    Text(
                        "Eligible media from this device is mixed into your microphone for everyone in the call. Muting your microphone mutes both."
                    )
                } else Text("This Android version can share video only.")
            }
        },
        confirmButton = {
            Button(onClick = { choose(quality, audio) }) { Text("Choose what to share") }
        },
        dismissButton = { ActionButton(onClick = close) { Text("Cancel") } },
    )
}

@Composable
internal fun CallPeople(call: AndroidCall) {
    val room = call.media ?: return
    LazyColumn(Modifier.heightIn(max = 220.dp)) {
        if (call.people.isEmpty() && !call.cameraOn) item { Text("You’re the only one here.", Modifier.padding(12.dp), color = Muted) }
        if (call.cameraOn)
            item(key = "local-camera") {
                val track =
                    room.localParticipant.getTrackPublication(Track.Source.CAMERA)?.track
                        as? LocalVideoTrack
                if (track != null) {
                    val options by track::options.flow.collectAsState()
                    CallVideo(room, track, "Your camera", options.position == CameraPosition.FRONT)
                }
            }
        items(call.people, key = { it.identity }) { peer ->
            Text(peer.identity + if (peer.speaking) " · Speaking" else "")
            Row(verticalAlignment = Alignment.CenterVertically) {
                ActionButton(onClick = { call.toggleRemoteCamera(peer.identity) }) {
                    Text(if (call.showsCamera(peer.identity)) "Hide video" else "Show video")
                }
                Text("Volume ${(call.volume(peer.identity)*100).toInt()}%")
            }
            Slider(
                call.volume(peer.identity),
                { call.volume(peer.identity, it) },
                valueRange = 0f..2f,
            )
            peer.camera?.let {
                CallVideo(room, it, "Camera from ${peer.identity}")
                FloatingButton(call, peer.identity)
            }
        }
    }
}

@Composable
internal fun CallVideo(
    room: Room,
    track: VideoTrack,
    label: String,
    mirror: Boolean = false,
    modifier: Modifier = Modifier.fillMaxWidth().height(170.dp),
) =
    key(room, track) {
        AndroidView(
            factory = {
                TextureViewRenderer(it).also { view ->
                    room.initVideoRenderer(view)
                    view.contentDescription = label
                    track.addRenderer(view)
                }
            },
            modifier = modifier,
            update = { it.setMirror(mirror) },
            onRelease = { view ->
                track.removeRenderer(view)
                view.release()
            },
        )
    }
