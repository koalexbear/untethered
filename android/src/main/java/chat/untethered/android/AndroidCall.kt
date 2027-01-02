package chat.untethered.android

import android.app.Application
import android.content.Intent
import android.os.Build
import android.os.SystemClock
import android.util.Base64
import androidx.compose.runtime.*
import io.livekit.android.ConnectOptions
import io.livekit.android.LiveKit
import io.livekit.android.RoomOptions
import io.livekit.android.audio.AudioSwitchHandler
import io.livekit.android.audio.MixerAudioBufferCallback
import io.livekit.android.audio.ScreenAudioCapturer
import io.livekit.android.e2ee.BaseKeyProvider
import io.livekit.android.e2ee.E2EEOptions
import io.livekit.android.events.RoomEvent
import io.livekit.android.events.collect
import io.livekit.android.room.Room as MediaRoom
import io.livekit.android.room.participant.Participant
import io.livekit.android.room.track.*
import io.livekit.android.room.track.screencapture.ScreenCaptureParams
import java.nio.ByteBuffer
import java.util.UUID
import kotlinx.coroutines.*
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import livekit.LivekitModels
import livekit.org.webrtc.FrameCryptorKeyDerivationAlgorithm
import org.json.JSONObject
import org.matrix.rustcomponents.sdk.*

internal data class RemoteScreen(val owner: String, val sid: String, val video: VideoTrack?, val room: MediaRoom)

internal data class CallParticipant(
    val identity: String,
    val user: String,
    val name: String,
    val speaking: Boolean,
    val camera: VideoTrack?,
    val room: MediaRoom,
)

internal enum class ShareQuality(val label: String, val preset: ScreenSharePresets) {
    Low("360p · 15 fps", ScreenSharePresets.H360_FPS15),
    Standard("720p · 30 fps", ScreenSharePresets.H720_FPS30),
    High("1080p · 30 fps", ScreenSharePresets.H1080_FPS30),
    Source("Source · 30 fps", ScreenSharePresets.ORIGINAL),
}

/**
 * One explicit user call. Its coroutine owns the SFU, key listener, membership, microphone and
 * projection; all exit paths go through the same cleanup.
 */
internal class AndroidCall(
    private val app: Application,
    private val client: Client,
    val channel: Channel,
    private val offer: CallOffer?,
    private val entry: CallEntry,
    private val finished: (String?) -> Unit,
) {
    val token = UUID.randomUUID().toString()
    val markAppearance = MarkAppearance(app)
    var status by mutableStateOf("Connecting…")
        private set

    var controlError by mutableStateOf("")
        private set

    var live by mutableStateOf(false)
        private set

    var muted by mutableStateOf(entry == CallEntry.JoinMuted)
        private set

    var deafened by mutableStateOf(false)
        private set

    var sharing by mutableStateOf(false)
        private set

    var sharePending by mutableStateOf(false)
        private set

    var screens by mutableStateOf(emptyList<RemoteScreen>())
        private set

    var watching by mutableStateOf<String?>(null)
        private set

    var people by mutableStateOf(emptyList<CallParticipant>())
        private set

    var cameraOn by mutableStateOf(false)
        private set

    var cameraBusy by mutableStateOf(false)
        private set

    var shareQuality by mutableStateOf(ShareQuality.Source)
        private set

    var playbackAudio by mutableStateOf(false)
        private set

    var playbackPending by mutableStateOf(false)
        private set

    private var playback: ScreenAudioCapturer? = null
    private var micWithPlayback: LocalAudioTrack? = null
    private var screenGeneration = 0L
    private var projectionSize: ProjectionSize? = null
    private val volumes = mutableStateMapOf<String, Float>()
    private val hiddenCameras = mutableStateListOf<String>()
    private var showCameras = false
    var floating by mutableStateOf<String?>(null)
        private set

    fun floating(target: String?) {
        floating = target
        media?.let(::refreshTracks)
    }

    var routes by mutableStateOf(emptyList<String>())
        private set

    var route by mutableStateOf<String?>(null)
        private set

    var quality by mutableStateOf("Unknown")
        private set

    var receivedAudio by mutableStateOf("Waiting for audio")
        private set

    var networkRoute by mutableStateOf("Checking route")
        private set

    var media by mutableStateOf<MediaRoom?>(null)
        private set

    private var running: Job? = null
    private var controls: CoroutineScope? = null
    private var subscribers: RemoteFoci? = null
    private var roster = emptyMap<String, CallPeer>()
    private var names by mutableStateOf(emptyMap<String, String>())
    private val gameDue =
        kotlinx.coroutines.channels.Channel<Unit>(kotlinx.coroutines.channels.Channel.CONFLATED)

    /** The colour game played in this call. */
    val game = CallGame(client.userId()) { gameDue.trySend(Unit) }

    fun name(user: String) = names[user] ?: user
    private val devices = Mutex()
    private val ready = mutableSetOf<String>()
    var localMarks by mutableStateOf<MarkSheet?>(null)
        private set

    var watchedMarks by mutableStateOf<MarkSheet?>(null)
        private set

    private data class PendingMark(
        val sheet: MarkSheet,
        val packet: MarkPacket,
        val recipients: List<String>,
        val time: Long,
    )

    private val pendingMarks = kotlinx.coroutines.channels.Channel<PendingMark>(64)
    private val inbox = ArrayDeque<Pair<Long, ToDeviceMessage>>()
    private var failure: String? = null

    fun start(scope: CoroutineScope) {
        check(running == null)
        running =
            scope.launch(start = CoroutineStart.UNDISPATCHED) {
                try {
                    session()
                } catch (e: CancellationException) {
                    throw e
                } catch (e: CallFailure) {
                    failure = e.explanation
                } catch (_: Exception) {
                    failure =
                        "Couldn’t connect the encrypted call. Check the call server and network."
                } finally {
                    finished(failure)
                }
            }
    }

    fun end() {
        running?.cancel()
        live = false
        status = "Disconnecting…"
    }

    suspend fun endAndWait() {
        end()
        running?.join()
    }

    private suspend fun session() = coroutineScope {
        val startVideo = entry == CallEntry.Video
        val signal = CallSignal(client, checkNotNull(client.getRoom(channel.id)), startVideo)
        var keys: BaseKeyProvider? = null
        var messages: TaskHandle? = null
        var decline: TaskHandle? = null
        var heartbeat: Job? = null
        val controlJob = SupervisorJob(coroutineContext[Job])
        controls = CoroutineScope(coroutineContext + controlJob)
        try {
            val ticket = matrixIo { signal.authorize() }
            val users =
                if (channel.direct) matrixIo { signal.joinedUsers() } - signal.user else emptySet()
            if (channel.direct && users.isEmpty())
                throw CallFailure("The other person hasn’t joined this conversation.")
            val pair = channel.direct && users.size == 1
            var peers = matrixIo { signal.roster() }
            // Permission and authorization can outlast the call the user tapped.
            if (channel.direct && entry.joinOnly && peers.isEmpty())
                throw CallFailure("The call has ended.")
            val caller =
                offer?.let { invitation ->
                    peers.entries
                        .find {
                            it.key.user == invitation.caller &&
                                (it.value == invitation.membership ||
                                    it.key.device == invitation.device &&
                                        it.key.created == invitation.created)
                        }
                        ?.key ?: throw CallFailure("The caller has already left.")
                }
            // Same ten-member limit as desktop. Larger DMs join quietly, like channels.
            val ring =
                channel.direct && !entry.joinOnly &&
                    users.size < 10 &&
                    offer == null &&
                    peers.isEmpty() &&
                    (pair ||
                        matrixIo {
                            signal.room.getPowerLevels().use {
                                it.canOwnUserTriggerRoomNotification()
                            }
                        })
            val waitForPeer = pair || ring || offer != null
            if (offer == null) matrixIo { signal.openSlot() }
            messages =
                client.subscribeToCustomToDeviceMessages(
                    listOf(CALL_KEY),
                    object : ToDeviceMessageListener {
                        override fun onMessage(message: ToDeviceMessage) {
                            if (
                                message.encryptionInfo?.senderId != message.senderId ||
                                    message.content.length > 4096
                            )
                                return
                            synchronized(inbox) {
                                if (inbox.size >= 128) inbox.removeFirst()
                                inbox.addLast(SystemClock.elapsedRealtime() to message)
                            }
                        }
                    },
                )
            val member = matrixIo { signal.join() }
            heartbeat = launch {
                var beats = 0
                var lastConfirmed = SystemClock.elapsedRealtime()
                while (isActive) {
                    delay(4000)
                    // Retry a dropped heartbeat only while the previous server-side
                    // delayed leave is still safely in the future.
                    val remaining = 15_000 - (SystemClock.elapsedRealtime() - lastConfirmed)
                    if (remaining <= 0) throw CallFailure("Lost Matrix call membership.")
                    val sentAt = SystemClock.elapsedRealtime()
                    val ok =
                        withTimeoutOrNull(minOf(remaining, 5000)) {
                            try {
                                matrixIo {
                                    if ((beats + 1) % 10 == 0) signal.join() else signal.heartbeat()
                                }
                                true
                            } catch (e: CancellationException) {
                                throw e
                            } catch (_: Exception) {
                                false
                            }
                        }
                    if (ok == true) {
                        beats++
                        lastConfirmed = sentAt
                    } else if (SystemClock.elapsedRealtime() - lastConfirmed >= 11_000)
                        throw CallFailure("Lost Matrix call membership.")
                }
            }
            val declined = mutableSetOf<String>()
            if (ring) {
                val ringId = matrixIo { signal.ring(member, users) }
                decline =
                    signal.room.subscribeToCallDeclineEvents(
                        ringId,
                        object : CallDeclineListener {
                            override fun call(declinerUserId: String) {
                                controls?.launch { declined.add(declinerUserId) }
                            }
                        },
                    )
                status = "Ringing…"
            }
            LiveKit.init(app)
            val provider =
                BaseKeyProvider(
                    enableSharedKey = false,
                    ratchetWindowSize = 10,
                    keyRingSize = 255,
                    discardFrameWhenCryptorNotReady = true,
                    keyDerivationAlgorithm = FrameCryptorKeyDerivationAlgorithm.HKDF,
                )
            keys = provider
            var outgoing = CallSignal.freshKey()
            check(provider.rtcKeyProvider.setKey(signal.identity, 0, outgoing))
            val lk =
                LiveKit.create(
                    app,
                    // This client subscribes explicitly when the viewer opens. Avoid
                    // an initially invisible Compose host disabling the chosen track.
                    RoomOptions(e2eeOptions = E2EEOptions(provider)),
                )
            media = lk
            val foci = RemoteFoci(app, signal, provider, checkNotNull(controls), ::mediaEvent)
            subscribers = foci
            controls?.launch {
                for ((sheet, packet, recipients, time) in pendingMarks) {
                    if (!currentSheet(lk, sheet) || sheet.mode == MarkMode.Off) continue
                    if (
                        SystemClock.elapsedRealtime() - time > 400 &&
                            (packet.mark is ShareMark.Click || packet.mark is ShareMark.Line)
                    )
                        continue
                    val to = recipients.filter { admitted(lk, it) }
                    if (
                        to.isNotEmpty() &&
                            withTimeoutOrNull(1000) {
                                val laser = (packet.mark as? ShareMark.Line)?.laser == true
                                lk.publishSealed(MARK_TOPIC, packet.encode(), to, lossy = laser)
                            } != true
                    )
                        controlError = "Couldn’t send the screen annotation."
                }
            }
            controls?.launch {
                for (due in gameDue) for ((only, packet) in game.table.take()) {
                    val to = (only?.let(::listOf) ?: roster.keys).filter { admitted(lk, it) }
                    // A lost packet is made up for at the next tick.
                    withTimeoutOrNull(1000) { lk.publishSealed(GAME_TOPIC, packet, to) }
                }
            }
            controls?.launch { lk.events.collect { event -> mediaEvent(lk, event) } }
            var previous = emptySet<CallPeer>()
            var lastRoster = emptySet<CallPeer>()
            var selected = caller
            var connected = false
            var sendsRemaining = 0
            var lastKeySend = 0L
            var lastStats = 0L
            var lastTick = 0L
            val deadline = SystemClock.elapsedRealtime() + 45_000
            while (isActive) {
                peers = matrixIo { signal.roster() }
                var members = peers.keys.toSet()
                if (pair) {
                    if (selected == null) selected = members.firstOrNull { it.user in users }
                    val peer = selected
                    if (peer != null && peer !in members) break
                    members = setOfNotNull(peer)
                }
                // A decline from a second device must not terminate an accepted call.
                if (!connected && ring && members.isEmpty() && declined.containsAll(users))
                    throw CallFailure("Call declined.")
                if (!connected && waitForPeer && SystemClock.elapsedRealtime() >= deadline)
                    throw CallFailure("No answer from the other device.")
                if (previous.isNotEmpty() && previous != members) {
                    // Existing publications use index 0. Replace its binary key before
                    // distributing anything to the new roster, including after a leave.
                    outgoing.fill(0)
                    outgoing = CallSignal.freshKey()
                    check(provider.rtcKeyProvider.setKey(signal.identity, 0, outgoing))
                }
                if (channel.direct && !connected && members.isNotEmpty())
                    status = "Exchanging call keys…"
                ready.retainAll(members.intersect(previous).map { it.identity }.toSet())
                installKeys(signal.id, members, provider)
                val now = SystemClock.elapsedRealtime()
                // A homeserver can accept the key before a new client's call listener
                // is ready. Replay just the current key once after the join settles.
                if (members != previous) sendsRemaining = if (members.isEmpty()) 0 else 2
                if (sendsRemaining > 0 && (members != previous || now - lastKeySend >= 4000)) {
                    if (matrixIo { signal.sendKey(outgoing, members) }) sendsRemaining--
                    lastKeySend = now
                }
                previous = members
                if (!connected && (!waitForPeer || members.any { it.identity in ready })) {
                    status = "Connecting media…"
                    lk.connect(ticket.url, ticket.jwt, ConnectOptions(autoSubscribe = false))
                    check(lk.localParticipant.identity?.value == signal.identity)
                    // A muted join must never publish even a first frame of audio.
                    if (!manualMute) check(lk.localParticipant.setMicrophoneEnabled(true))
                    connected = true
                    live = true
                    if (startVideo) camera(true)
                    decline?.apply {
                        cancel()
                        close()
                    }
                    decline = null
                }
                if (connected) {
                    if (lk.state == MediaRoom.State.DISCONNECTED)
                        throw CallFailure("Media disconnected.")
                    names += signal.names
                    if (members != lastRoster) {
                        roster = members.associateBy { it.identity }
                        foci.reconcile(members)
                        lastRoster = members
                    }
                    refreshTracks(lk)
                    if (now - lastTick >= 4000) {
                        lastTick = now
                        game.tick(signal.identity, roster.mapValues { it.value.user })
                    }
                    if (now - lastStats >= 5000) {
                        lastStats = now
                        val outbound =
                            lk.localParticipant.getTrackPublication(Track.Source.MICROPHONE)?.track
                        try {
                            networkRoute = selectedRoute(outbound) ?: networkRoute
                        } catch (e: CancellationException) {
                            throw e
                        } catch (_: Exception) {
                            /* Stats can disappear while WebRTC reconnects. */
                        }
                    }
                    status =
                        if (lk.state == MediaRoom.State.RECONNECTING) "Reconnecting…"
                        else foci.status ?: "Voice connected"
                }
                delay(700)
            }
        } finally {
            live = false
            pendingMarks.cancel()
            localMarks = null
            watchedMarks = null
            controls = null
            withContext(NonCancellable) {
                controlJob.cancelAndJoin()
                subscribers = null
                people = emptyList()
                heartbeat?.cancelAndJoin()
                val lk = media
                media = null
                try {
                    if (lk != null) {
                        stopPlayback()
                        projectionSize?.close()
                        projectionSize = null
                        runCatching { lk.localParticipant.setScreenShareEnabled(false) }
                        try {
                            lk.disconnect()
                        } finally {
                            lk.release()
                        }
                    }
                } finally {
                    sharing = false
                    sharePending = false
                    screens = emptyList()
                    keys?.rtcKeyProvider?.dispose()
                    messages?.apply {
                        cancel()
                        close()
                    }
                    decline?.apply {
                        cancel()
                        close()
                    }
                    synchronized(inbox) { inbox.clear() }
                    try {
                        withTimeoutOrNull(6000) { matrixIo { runCatching { signal.leave() } } }
                    } finally {
                        signal.room.close()
                    }
                }
            }
        }
    }

    private fun installKeys(room: String, members: Set<CallPeer>, provider: BaseKeyProvider) {
        val now = SystemClock.elapsedRealtime()
        synchronized(inbox) {
            val it = inbox.iterator()
            while (it.hasNext()) {
                val (time, message) = it.next()
                val c = runCatching { JSONObject(message.content) }.getOrNull()
                if (c == null || c.optString("room_id") != room || now - time > 8_000) {
                    it.remove()
                    continue
                }
                val member = c.optJSONObject("member")
                val device = member?.optString("claimed_device_id")
                val peer =
                    members.find { p -> p.user == message.senderId && p.device == device }
                        ?: continue
                it.remove()
                val authenticatedDevice = message.encryptionInfo?.senderDeviceId
                if (
                    authenticatedDevice != null && authenticatedDevice != device ||
                        c.optString("member_id", member?.optString("id").orEmpty()) != peer.member
                )
                    continue
                val key = c.optJSONObject("media_key") ?: c.optJSONObject("keys") ?: continue
                val index = key.optInt("index", -1)
                val bytes =
                    runCatching { Base64.decode(key.getString("key"), Base64.DEFAULT) }.getOrNull()
                        ?: continue
                if (
                    index in 0..254 &&
                        bytes.size in listOf(16, 32) &&
                        provider.rtcKeyProvider.setKey(peer.identity, index, bytes)
                )
                    ready.add(peer.identity)
                bytes.fill(0)
            }
        }
    }

    private fun mediaEvent(origin: MediaRoom, event: RoomEvent) {
        val primary = media ?: return
        when (event) {
            is RoomEvent.DataReceived -> {
                val author = event.participantIdentity
                if (event.encryptionType != LivekitModels.Encryption.Type.GCM ||
                    subscribers?.publisher(author, primary) !== origin || !admitted(origin, author)) return
                if (event.topic == GAME_TOPIC)
                    roster[author]?.let { game.receive(author, it.user, event.data) }
                if (event.topic != MARK_TOPIC) return
                val packet = MarkPacket.decode(event.data) ?: return
                val sheet = if (packet.track == localMarks?.sid) localMarks else watchedMarks
                if (sheet != null && currentSheet(primary, sheet)) sheet.record(packet, author)
            }
            is RoomEvent.TrackUnpublished, is RoomEvent.ParticipantDisconnected -> refreshTracks(primary)
            is RoomEvent.ConnectionQualityChanged ->
                if (event.participant === primary.localParticipant) quality = event.quality.name.lowercase()
            is RoomEvent.TrackE2EEStateEvent ->
                if (event.track is RemoteAudioTrack) receivedAudio = when (event.state) {
                    io.livekit.android.e2ee.E2EEState.OK -> "Decrypting peer audio"
                    io.livekit.android.e2ee.E2EEState.MISSING_KEY -> "Waiting for peer key"
                    io.livekit.android.e2ee.E2EEState.DECRYPTION_FAILED -> "Couldn’t decrypt peer audio"
                    else -> receivedAudio
                }
            else -> Unit
        }
    }

    private fun refreshTracks(lk: MediaRoom) {
        val foci = subscribers ?: return
        val offered = mutableListOf<RemoteScreen>()
        val participants = mutableListOf<CallParticipant>()
        for (room in foci.rooms(lk)) for ((identity, peer) in room.remoteParticipants) {
            val publisher = identity.value in ready && foci.publisher(identity.value, lk) === room
            val watchingPeer =
                peer.trackPublications.values.any {
                    it.source == Track.Source.SCREEN_SHARE && it.sid == watching
                }
            for (pub in peer.trackPublications.values.filterIsInstance<RemoteTrackPublication>()) {
                val admitted =
                    publisher &&
                        pub.encryptionType == LivekitModels.Encryption.Type.GCM
                val screen = pub.source == Track.Source.SCREEN_SHARE
                if (admitted && screen)
                    offered += RemoteScreen(identity.value, pub.sid, pub.track as? VideoTrack, room)
                val want =
                    admitted &&
                        when (pub.source) {
                            Track.Source.MICROPHONE -> !deafened
                            Track.Source.CAMERA ->
                                (showCameras || floating == identity.value) &&
                                    identity.value !in hiddenCameras
                            Track.Source.SCREEN_SHARE -> pub.sid == watching
                            Track.Source.SCREEN_SHARE_AUDIO -> !deafened && watchingPeer
                            else -> false
                        }
                if (pub.isDesired != want) pub.setSubscribed(want)
                (pub.track as? RemoteAudioTrack)?.setVolume(
                    if (want) volume(identity.value).toDouble() else 0.0
                )
            }
            if (publisher) {
                val member = roster[identity.value] ?: continue
                val camera = peer.getTrackPublication(Track.Source.CAMERA)
                val visible = (showCameras || floating == identity.value) &&
                    camera?.muted == false && camera.encryptionType == LivekitModels.Encryption.Type.GCM &&
                    identity.value !in hiddenCameras
                participants += CallParticipant(identity.value, member.user, names[member.user] ?: member.user, peer.isSpeaking,
                    if (visible) camera?.track as? VideoTrack else null, room)
            }
        }
        if (offered.none { it.sid == watching }) watching = null
        val watched = offered.find { it.sid == watching && it.video != null }
        if (watched?.sid != watchedMarks?.sid)
            watchedMarks = watched?.let { MarkSheet(it.sid, it.owner) }
        val local = lk.localParticipant
        val localSid =
            if (sharing) local.getTrackPublication(Track.Source.SCREEN_SHARE)?.sid else null
        if (localSid != localMarks?.sid)
            localMarks = localSid?.let { sid -> local.identity?.let { MarkSheet(sid, it.value) } }
        screens = offered
        people = participants.sortedBy { it.identity }
        val audio = lk.audioHandler as? AudioSwitchHandler
        routes = audio?.availableAudioDevices.orEmpty().map { it.name }
        route = audio?.selectedAudioDevice?.name
    }

    private suspend fun selectedRoute(track: Track?): String? {
        val stats = track?.getRTCStats()?.statsMap ?: return null
        val transport =
            stats.values.firstOrNull {
                it.type == "transport" && it.members["selectedCandidatePairId"] != null
            } ?: return null
        val pair = stats[transport.members["selectedCandidatePairId"]] ?: return null
        val local = stats[pair.members["localCandidateId"]] ?: return null
        val type = local.members["candidateType"]
        val protocol =
            (local.members["relayProtocol"] ?: local.members["protocol"])
                ?.toString()
                ?.uppercase()
                .orEmpty()
        return if (type == "relay") "TURN relay · $protocol" else "Direct · $protocol"
    }

    var pushToTalk by mutableStateOf(false)
        private set

    private var held = false
    private var manualMute = muted
    private var requestedDeafen = false

    fun toggleTalkMode() {
        pushToTalk = !pushToTalk
        held = false
        updateAudio()
    }

    fun pressToTalk(pressed: Boolean) {
        held = pressed && pushToTalk && !requestedDeafen
        updateAudio()
    }

    fun audio(mute: Boolean = manualMute, deafen: Boolean = requestedDeafen) {
        manualMute = mute
        requestedDeafen = deafen
        if (deafen) held = false
        updateAudio()
    }

    private fun updateAudio() {
        val scope = controls ?: return
        scope.launch {
            devices.withLock {
                val lk = media ?: return@withLock
                if (!live) return@withLock
                controlError = ""
                try {
                    val mute = if (pushToTalk) !held else manualMute
                    val deafen = requestedDeafen
                    check(lk.localParticipant.setMicrophoneEnabled(!mute && !deafen))
                    muted = mute
                    deafened = deafen
                    refreshTracks(lk)
                } catch (e: CancellationException) {
                    throw e
                } catch (_: Exception) {
                    controlError = "Couldn’t change the microphone."
                    if (pushToTalk && !held) end()
                    return@withLock
                }
                if (Build.VERSION.SDK_INT >= 29 && sharing && playbackPending && !muted && !deafened) {
                    try {
                        startPlayback(lk, scope)
                    } catch (e: CancellationException) {
                        throw e
                    } catch (_: Exception) {
                        stopPlayback()
                        controlError = "Sharing video only: playback audio is unavailable."
                    }
                }
            }
        }
    }

    fun selectRoute(name: String) {
        val audio = media?.audioHandler as? AudioSwitchHandler ?: return
        audio.availableAudioDevices.find { it.name == name }?.let(audio::selectDevice)
    }

    fun volume(identity: String) = volumes[identity] ?: 1f

    fun volume(identity: String, value: Float) {
        volumes[identity] = value.coerceIn(0f, 2f)
        media?.let(::refreshTracks)
    }

    fun showsCamera(identity: String) = identity !in hiddenCameras

    fun toggleRemoteCamera(identity: String) {
        if (!hiddenCameras.remove(identity)) hiddenCameras.add(identity)
        media?.let(::refreshTracks)
    }

    fun visibleCameras(visible: Boolean) {
        showCameras = visible
        media?.let(::refreshTracks)
    }

    fun camera(on: Boolean) {
        val lk = media ?: return
        val scope = controls ?: return
        if (!live || cameraBusy) return
        cameraBusy = true
        scope.launch {
            controlError = ""
            try {
                if (on) VoiceService.camera(token, true)
                check(lk.localParticipant.setCameraEnabled(on))
                cameraOn = on
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                controlError = "Couldn’t change the camera."
            } finally {
                cameraBusy = false
                if (!cameraOn) runCatching { VoiceService.camera(token, false) }
            }
        }
    }

    fun flipCamera() {
        val track =
            media?.localParticipant?.getTrackPublication(Track.Source.CAMERA)?.track
                as? LocalVideoTrack
        if (cameraOn && track != null) {
            val opposite =
                when (track.options.position) {
                    CameraPosition.FRONT -> CameraPosition.BACK
                    CameraPosition.BACK -> CameraPosition.FRONT
                    null -> null
                }
            track.switchCamera(position = opposite)
        }
    }

    private fun stopPlayback() {
        playbackPending = false
        micWithPlayback?.setAudioBufferCallback(null)
        micWithPlayback = null
        if (Build.VERSION.SDK_INT >= 29) playback?.releaseAudioResources()
        playback = null
        playbackAudio = false
    }

    @androidx.annotation.RequiresApi(29)
    private fun startPlayback(lk: MediaRoom, scope: CoroutineScope) {
        // A muted join has no publication to mix into until the first unmute.
        // Never start the microphone just because the user shared their screen.
        playbackPending = muted || deafened
        if (playbackPending) return
        val participant = lk.localParticipant
        val mic =
            participant.getTrackPublication(Track.Source.MICROPHONE)?.track as? LocalAudioTrack
        val screen = participant.getTrackPublication(Track.Source.SCREEN_SHARE)?.track
        val capture = try {
            ScreenAudioCapturer.createFromScreenShareTrack(screen)
        } catch (_: SecurityException) {
            // Recording permission may have changed while the projection picker was open.
            null
        }
        if (mic == null || capture == null) {
            capture?.releaseAudioResources()
            controlError = "Sharing video only: playback audio is unavailable."
            return
        }
        playback = capture
        micWithPlayback = mic
        // AudioRecord is opened on WebRTC's first callback, not when the user
        // ticks the box. Silence is valid; a failed/empty read is not confirmation.
        mic.setAudioBufferCallback(
            object : MixerAudioBufferCallback() {
                private var confirmed = false
                private var missed = 0

                override fun onBufferRequest(
                    originalBuffer: ByteBuffer,
                    audioFormat: Int,
                    channelCount: Int,
                    sampleRate: Int,
                    bytesRead: Int,
                    captureTimeNs: Long,
                ): BufferResponse? {
                    val response = try {
                        capture.onBufferRequest(
                            originalBuffer,
                            audioFormat,
                            channelCount,
                            sampleRate,
                            bytesRead,
                            captureTimeNs,
                        )
                    } catch (_: SecurityException) {
                        // AudioRecord can also reject the first read. Use the video-only fallback below.
                        null
                    }
                    if (response != null) {
                        missed = 0
                        if (!confirmed) {
                            confirmed = true
                            scope.launch { if (playback === capture) playbackAudio = true }
                        }
                    } else if (++missed == 50) {
                        scope.launch {
                            if (playback === capture) {
                                stopPlayback()
                                controlError =
                                    "Sharing video only: Android didn’t supply playback audio."
                            }
                        }
                    }
                    return response
                }
            }
        )
    }

    private fun admitted(room: MediaRoom, identity: String) =
        live &&
            room.state == MediaRoom.State.CONNECTED &&
            identity in ready &&
            Participant.Identity(identity) in room.remoteParticipants

    private fun currentSheet(room: MediaRoom, sheet: MarkSheet): Boolean {
        if (!live || room.state != MediaRoom.State.CONNECTED) return false
        val peer =
            if (sheet === localMarks && sharing) room.localParticipant
            else if (sheet === watchedMarks && watching == sheet.sid) {
                val origin = subscribers?.publisher(sheet.publisher, room) ?: return false
                if (!admitted(origin, sheet.publisher)) return false
                origin.remoteParticipants[Participant.Identity(sheet.publisher)]
            }
            else null
        val pub = peer?.trackPublications?.get(sheet.sid)
        return pub?.source == Track.Source.SCREEN_SHARE &&
            pub.track != null &&
            pub.encryptionType == LivekitModels.Encryption.Type.GCM
    }

    fun mark(sheet: MarkSheet, mark: ShareMark, stroke: ULong? = null) {
        val room = media ?: return
        val author = room.localParticipant.identity?.value ?: return
        if (!currentSheet(room, sheet)) return
        if (
            mark is ShareMark.Click && sheet.mode != MarkMode.Point ||
                mark is ShareMark.Line &&
                    sheet.mode != (if (mark.laser) MarkMode.Laser else MarkMode.Pen)
        )
            return
        val packet = MarkPacket(sheet.sid, mark, stroke)
        val now = SystemClock.elapsedRealtime()
        if (!sheet.record(packet, author, now)) return
        val to = ready.filter { admitted(room, it) }
        if (to.isNotEmpty() && pendingMarks.trySend(PendingMark(sheet, packet, to, now)).isFailure)
            controlError = "Screen annotations are sending too quickly."
    }

    fun watch(sid: String?) {
        if (watching != sid) watchedMarks = null
        watching = sid
        media?.let(::refreshTracks)
    }

    fun screen(
        consent: Intent?,
        quality: ShareQuality = shareQuality,
        includeAudio: Boolean = false,
    ) {
        val lk = media ?: return
        val scope = controls ?: return
        if (!live || sharePending) return
        if (consent != null && sharing) return
        val generation = ++screenGeneration
        controlError = ""
        sharePending = true
        scope.launch {
            try {
                if (consent == null) {
                    stopPlayback()
                    projectionSize?.close()
                    projectionSize = null
                } else {
                    lk.screenShareTrackCaptureDefaults =
                        lk.screenShareTrackCaptureDefaults.copy(
                            captureParams = quality.preset.capture
                        )
                    lk.screenShareTrackPublishDefaults =
                        lk.screenShareTrackPublishDefaults.copy(
                            videoEncoding = quality.preset.encoding
                        )
                }
                val params =
                    consent?.let {
                        ScreenCaptureParams(
                            it,
                            8244,
                            VoiceService.projectionNotice(app, token),
                            onStop = {
                                scope.launch {
                                    if (screenGeneration == generation) {
                                        sharing = false
                                        localMarks = null
                                        stopPlayback()
                                        projectionSize?.close()
                                        projectionSize = null
                                    }
                                }
                            },
                        )
                    }
                if (lk.localParticipant.setScreenShareEnabled(params != null, params)) {
                    val track =
                        if (params == null) null
                        else
                            lk.localParticipant
                                .getTrackPublication(Track.Source.SCREEN_SHARE)
                                ?.track as? LocalVideoTrack
                    sharing = track != null
                    refreshTracks(lk)
                    if (track != null) {
                        shareQuality = quality
                        projectionSize = ProjectionSize.follow(app, track, quality)
                        if (includeAudio && Build.VERSION.SDK_INT >= 29) startPlayback(lk, scope)
                    }
                } else controlError = "Screen sharing didn’t start."
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                controlError = "Couldn’t change screen sharing."
            } finally {
                sharePending = false
            }
        }
    }
}
