package chat.untethered.android

import android.app.Application
import android.content.Intent
import android.os.SystemClock
import android.util.Base64
import androidx.compose.runtime.*
import io.livekit.android.ConnectOptions
import io.livekit.android.LiveKit
import io.livekit.android.RoomOptions
import io.livekit.android.audio.AudioSwitchHandler
import io.livekit.android.e2ee.BaseKeyProvider
import io.livekit.android.e2ee.E2EEOptions
import io.livekit.android.events.RoomEvent
import io.livekit.android.events.collect
import io.livekit.android.room.Room as MediaRoom
import io.livekit.android.room.track.*
import io.livekit.android.room.track.screencapture.ScreenCaptureParams
import java.util.UUID
import kotlinx.coroutines.*
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import livekit.LivekitModels
import livekit.org.webrtc.FrameCryptorKeyDerivationAlgorithm
import org.json.JSONObject
import org.matrix.rustcomponents.sdk.*

internal data class RemoteScreen(val owner: String, val sid: String, val video: VideoTrack?)

/**
 * One explicit user call. Its coroutine owns the SFU, key listener, membership, microphone and
 * projection; all exit paths go through the same cleanup.
 */
internal class AndroidCall(
    private val app: Application,
    private val client: Client,
    val channel: Channel,
    private val offer: CallOffer?,
    private val finished: (String?) -> Unit,
) {
    val token = UUID.randomUUID().toString()
    var status by mutableStateOf("Connecting…")
        private set

    var controlError by mutableStateOf("")
        private set

    var live by mutableStateOf(false)
        private set

    var muted by mutableStateOf(false)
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

    var people by mutableStateOf(emptyList<String>())
        private set

    var routes by mutableStateOf(emptyList<String>())
        private set

    var route by mutableStateOf<String?>(null)
        private set

    var quality by mutableStateOf("Unknown")
        private set

    var receivedAudio by mutableStateOf("Waiting for audio")
        private set

    var media by mutableStateOf<MediaRoom?>(null)
        private set

    private var running: Job? = null
    private var controls: CoroutineScope? = null
    private val devices = Mutex()
    private val ready = mutableSetOf<String>()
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
        val signal = CallSignal(client, checkNotNull(client.getRoom(channel.id)))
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
            val ring = channel.direct && offer == null && peers.isEmpty()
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
            if (ring) {
                val ringId = matrixIo { signal.ring(member, users) }
                val declined = mutableSetOf<String>()
                decline =
                    signal.room.subscribeToCallDeclineEvents(
                        ringId,
                        object : CallDeclineListener {
                            override fun call(declinerUserId: String) {
                                controls?.launch {
                                    declined.add(declinerUserId)
                                    if (declined.containsAll(users)) {
                                        failure = "Call declined."
                                        end()
                                    }
                                }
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
            controls?.launch {
                lk.events.collect { event ->
                    when (event) {
                        is RoomEvent.ConnectionQualityChanged ->
                            if (event.participant === lk.localParticipant)
                                quality = event.quality.name.lowercase()
                        is RoomEvent.TrackE2EEStateEvent ->
                            if (event.track is RemoteAudioTrack)
                                receivedAudio =
                                    when (event.state) {
                                        io.livekit.android.e2ee.E2EEState.OK ->
                                            "Decrypting peer audio"
                                        io.livekit.android.e2ee.E2EEState.MISSING_KEY ->
                                            "Waiting for peer key"
                                        io.livekit.android.e2ee.E2EEState.DECRYPTION_FAILED ->
                                            "Couldn’t decrypt peer audio"
                                        else -> receivedAudio
                                    }
                        else -> Unit
                    }
                }
            }
            var previous = emptySet<CallPeer>()
            var selected = caller
            var connected = false
            var keysDelivered = false
            var lastKeySend = 0L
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
                if (!connected && channel.direct && SystemClock.elapsedRealtime() >= deadline)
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
                if (members != previous || !keysDelivered && now - lastKeySend >= 4000) {
                    keysDelivered = matrixIo { signal.sendKey(outgoing, members) }
                    lastKeySend = now
                }
                previous = members
                if (!connected && (!channel.direct || members.any { it.identity in ready })) {
                    status = "Connecting media…"
                    lk.connect(ticket.url, ticket.jwt, ConnectOptions(autoSubscribe = false))
                    check(lk.localParticipant.identity?.value == signal.identity)
                    check(lk.localParticipant.setMicrophoneEnabled(true))
                    connected = true
                    live = true
                }
                if (connected) {
                    if (lk.state == MediaRoom.State.DISCONNECTED)
                        throw CallFailure("Media disconnected.")
                    refreshTracks(lk)
                    status =
                        if (lk.state == MediaRoom.State.RECONNECTING) "Reconnecting…"
                        else "Voice connected"
                }
                delay(700)
            }
        } finally {
            live = false
            controls = null
            withContext(NonCancellable) {
                controlJob.cancelAndJoin()
                heartbeat?.cancelAndJoin()
                val lk = media
                media = null
                try {
                    if (lk != null) {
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

    private fun refreshTracks(lk: MediaRoom) {
        val offered = mutableListOf<RemoteScreen>()
        for ((identity, peer) in lk.remoteParticipants) for (pub in
            peer.trackPublications.values.filterIsInstance<RemoteTrackPublication>()) {
            val admitted =
                identity.value in ready && pub.encryptionType == LivekitModels.Encryption.Type.GCM
            val screen = pub.source == Track.Source.SCREEN_SHARE
            if (admitted && screen)
                offered += RemoteScreen(identity.value, pub.sid, pub.track as? VideoTrack)
            val want =
                admitted &&
                    when (pub.source) {
                        Track.Source.MICROPHONE -> !deafened
                        Track.Source.SCREEN_SHARE -> pub.sid == watching
                        else -> false
                    }
            if (pub.isDesired != want) pub.setSubscribed(want)
            (pub.track as? RemoteAudioTrack)?.setVolume(if (want) 1.0 else 0.0)
        }
        if (offered.none { it.sid == watching }) watching = null
        screens = offered
        people = lk.remoteParticipants.keys.map { it.value }.filter { it in ready }
        val audio = lk.audioHandler as? AudioSwitchHandler
        routes = audio?.availableAudioDevices.orEmpty().map { it.name }
        route = audio?.selectedAudioDevice?.name
    }

    fun audio(mute: Boolean = muted, deafen: Boolean = deafened) {
        controls?.launch {
            devices.withLock {
                val lk = media ?: return@withLock
                if (!live) return@withLock
                controlError = ""
                try {
                    check(lk.localParticipant.setMicrophoneEnabled(!mute && !deafen))
                    muted = mute
                    deafened = deafen
                    refreshTracks(lk)
                } catch (e: CancellationException) {
                    throw e
                } catch (_: Exception) {
                    controlError = "Couldn’t change the microphone."
                }
            }
        }
    }

    fun selectRoute(name: String) {
        val audio = media?.audioHandler as? AudioSwitchHandler ?: return
        audio.availableAudioDevices.find { it.name == name }?.let(audio::selectDevice)
    }

    fun watch(sid: String?) {
        watching = sid
        media?.let(::refreshTracks)
    }

    fun screen(consent: Intent?) {
        val lk = media ?: return
        val scope = controls ?: return
        if (!live || sharePending) return
        controlError = ""
        sharePending = true
        scope.launch {
            try {
                val params =
                    consent?.let {
                        ScreenCaptureParams(
                            it,
                            8244,
                            VoiceService.projectionNotice(app, token),
                            onStop = { scope.launch { sharing = false } },
                        )
                    }
                if (lk.localParticipant.setScreenShareEnabled(params != null, params))
                    sharing = lk.localParticipant.isScreenShareEnabled
                else controlError = "Screen sharing didn’t start."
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
