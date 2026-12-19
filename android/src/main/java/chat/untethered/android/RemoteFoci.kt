package chat.untethered.android

import android.app.Application
import io.livekit.android.AudioOptions
import io.livekit.android.ConnectOptions
import io.livekit.android.LiveKit
import io.livekit.android.LiveKitOverrides
import io.livekit.android.RoomOptions
import io.livekit.android.audio.NoAudioHandler
import io.livekit.android.e2ee.BaseKeyProvider
import io.livekit.android.e2ee.E2EEOptions
import io.livekit.android.events.RoomEvent
import io.livekit.android.events.collect
import io.livekit.android.room.Room
import kotlinx.coroutines.*
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit

/**
 * One receive connection per other publishing service. All book-keeping runs
 * on the call's main dispatcher. Discovery, authorization and retries must
 * never hold up Matrix heartbeats or the primary room's controls.
 */
internal class RemoteFoci(
    private val app: Application,
    private val signal: CallSignal,
    private val keys: BaseKeyProvider,
    private val scope: CoroutineScope,
    private val onEvent: (Room, RoomEvent) -> Unit,
) {
    private val jobs = mutableMapOf<String, Job>()
    private val connected = mutableMapOf<String, Room>()
    private val failed = mutableSetOf<String>()
    private val authorizations = Semaphore(3)
    private var publishers = emptyMap<String, CallPeer>()

    val status: String?
        get() = when {
            failed.isNotEmpty() -> "Couldn’t reach a participant’s call server. Retrying…"
            connected.size < jobs.size -> "Connecting to another call server…"
            else -> null
        }

    fun rooms(primary: Room) = listOf(primary) + connected.values

    /** A subscriber may also appear on our primary SFU. Only consider
     * publications and data from the device's actual MatrixRTC focus. */
    fun publisher(identity: String, primary: Room): Room? {
        val service = publishers[identity]?.focus ?: return null
        return if (service == signal.focus) primary else connected[service]
    }

    fun reconcile(members: Set<CallPeer>) {
        publishers = members.associateBy { it.identity }
        val wanted = members.map { it.focus }.toSet() - signal.focus
        for (service in jobs.keys - wanted) {
            jobs.remove(service)?.cancel()
            connected.remove(service)
            failed.remove(service)
        }
        for (service in wanted - jobs.keys) {
            jobs[service] = scope.launch {
                var attempt = 0
                while (isActive) {
                    try {
                        val ticket = authorizations.withPermit {
                            // A stale advertisement for one domain shouldn't
                            // prevent another domain on this service from connecting.
                            val peers = publishers.values.filter { it.focus == service }
                                .distinctBy { it.user.substringAfter(':') }
                            val publisher = peers[attempt++ % peers.size]
                            matrixIo { signal.subscribe(service, publisher.user) }
                        }
                        ensureActive()
                        receive(service, ticket)
                    } catch (_: Exception) {
                        // Keep other participants connected. Never display server responses.
                    }
                    ensureActive()
                    failed.add(service)
                    delay(8000)
                }
            }
        }
    }

    private suspend fun receive(service: String, ticket: CallTicket) {
        // The primary room alone owns audio routing and microphone capture.
        val room = LiveKit.create(
            app, RoomOptions(e2eeOptions = E2EEOptions(keys)),
            LiveKitOverrides(audioOptions = AudioOptions(audioHandler = NoAudioHandler(),
                disableAudioPrewarming = true, disableCommunicationModeWorkaround = true)),
        )
        try {
            val ok = withTimeoutOrNull(30_000) {
                room.connect(ticket.url, ticket.jwt, ConnectOptions(autoSubscribe = false, audio = false, video = false))
                true
            }
            if (ok != true) return
            currentCoroutineContext().ensureActive()
            check(room.localParticipant.identity?.value == signal.identity)
            connected[service] = room
            failed.remove(service)
            coroutineScope {
                val listener = launch { room.events.collect { event -> onEvent(room, event) } }
                while (room.state != Room.State.DISCONNECTED) delay(500)
                listener.cancelAndJoin()
            }
        } finally {
            connected.remove(service, room)
            try { room.disconnect() } finally { room.release() }
        }
    }
}
