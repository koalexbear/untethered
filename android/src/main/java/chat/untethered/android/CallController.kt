package chat.untethered.android

import android.app.Application
import android.content.Intent
import androidx.compose.runtime.*
import kotlinx.coroutines.*
import org.json.JSONObject
import org.matrix.rustcomponents.sdk.*
import uniffi.ruma_events.messageLikeEventTypeFromString
import uniffi.ruma_events.stateEventTypeFromString

internal class CallController(
    private val app: Application,
    private val client: Client,
    private val scope: CoroutineScope,
    private val changed: () -> Unit,
    private val notify: (String) -> Unit,
    private val quiet: () -> Boolean,
) {
    var active by mutableStateOf<AndroidCall?>(null)
        private set

    var offer by mutableStateOf<CallOffer?>(null)
        private set

    private val watches = mutableMapOf<String, TaskHandle>()
    private var expiry: Job? = null

    fun rooms(channels: List<Channel>) {
        val dms =
            channels
                .filter {
                    it.direct &&
                        !it.invited &&
                        it.encryption == uniffi.matrix_sdk_base.EncryptionState.ENCRYPTED
                }
                .map { it.id }
                .toSet()
        for (id in watches.keys - dms) watches.remove(id)?.apply {
            cancel()
            close()
        }
        for (id in dms - watches.keys) client.getRoom(id)?.use { room ->
            watches[id] =
                room.subscribeToMessageLikeEvents(
                    messageLikeEventTypeFromString(CALL_RING),
                    object : RoomMessageLikeEventsListener {
                        override fun onEvent(event: RoomMessageLikeEvent) {
                            val ring =
                                runCatching { CallSignal.offer(id, client.userId(), event) }
                                    .getOrNull() ?: return
                            scope.launch { incoming(ring) }
                        }
                    },
                )
        }
        if (offer?.room !in dms) offer = null
    }

    private suspend fun incoming(ring: CallOffer) {
        fun canRing() =
            ring.room in watches &&
                active == null &&
                offer == null &&
                ring.expires > System.currentTimeMillis() &&
                !quiet()
        if (!canRing()) return
        val checked =
            try {
                matrixIo {
                    val rules =
                        client
                            .accountData("m.push_rules")
                            ?.let(::JSONObject)
                            ?.optJSONObject("global")
                    if (
                        Preferences.objects(rules?.optJSONArray("override")).any {
                            it.optString("rule_id") == ".m.rule.master" && it.optBoolean("enabled")
                        }
                    )
                        return@matrixIo null
                    client.getRoom(ring.room)?.use { room ->
                        if (
                            ring.roomMention &&
                                !room.getPowerLevels().use {
                                    it.canUserTriggerRoomNotification(ring.caller)
                                }
                        )
                            return@use null
                        val member =
                            room.stateEvents(stateEventTypeFromString(CALL_MEMBER)).find {
                                it.eventId == ring.membership && it.sender == ring.caller
                            } ?: return@use null
                        val data = JSONObject(member.contentJson)
                        val device = data.optString("device_id")
                        if (
                            device.isBlank() ||
                                device == "*" ||
                                data.optString("application") != "m.call" ||
                                member.stateKey != "_${ring.caller}_${device}_m.call"
                        )
                            return@use null
                        ring.copy(
                            device = device,
                            created = data.optLong("created_ts", member.timestamp?.toLong() ?: 0),
                        )
                    }
                }
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                null
            }
        if (checked == null || !canRing()) return
        offer = checked
        expiry?.cancel()
        expiry =
            scope.launch {
                delay((checked.expires - System.currentTimeMillis()).coerceAtLeast(0))
                if (offer == checked) offer = null
            }
    }

    fun begin(channel: Channel, answer: CallOffer?) {
        if (
            active != null ||
                (answer != null &&
                    (offer != answer ||
                        answer.room != channel.id ||
                        answer.expires <= System.currentTimeMillis()))
        )
            return
        expiry?.cancel()
        offer = null
        val call =
            AndroidCall(app, client, channel, answer) { message ->
                app.stopService(Intent(app, VoiceService::class.java))
                VoiceService.hangup = null
                VoiceService.stopShare = null
                active = null
                changed()
                message?.let(notify)
            }
        try {
            VoiceService.hangup = { token ->
                if (call.token == token && active === call) call.end()
            }
            VoiceService.stopShare = { token ->
                if (call.token == token && active === call) call.screen(null)
            }
            app.startForegroundService(
                Intent(app, VoiceService::class.java).putExtra("call", call.token)
            )
            active = call
            changed()
            call.start(scope)
        } catch (_: Exception) {
            app.stopService(Intent(app, VoiceService::class.java))
            active = null
            VoiceService.hangup = null
            VoiceService.stopShare = null
            changed()
            notify("Couldn’t start a foreground voice call.")
        }
    }

    fun decline() {
        val invitation = offer ?: return
        expiry?.cancel()
        offer = null
        scope.launch {
            try {
                matrixIo {
                    client.getRoom(invitation.room)?.use { it.declineCall(invitation.event) }
                }
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                notify("Couldn’t send the decline.")
            }
        }
    }

    fun close() {
        watches.values.forEach {
            it.cancel()
            it.close()
        }
        watches.clear()
        offer = null
        expiry?.cancel()
        active?.end()
    }
}
