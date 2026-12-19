package chat.untethered.android

import android.content.Context
import kotlinx.coroutines.*
import kotlinx.coroutines.channels.Channel as Signal
import org.json.JSONObject
import org.matrix.rustcomponents.sdk.*
import uniffi.matrix_sdk_ui.TimelineEventFocusThreadMode
import uniffi.matrix_sdk_ui.TimelineReadReceiptTracking

internal data class ReadingPosition(val event: String, val offset: Int = 0, val source: String? = null)
internal data class ScrollTarget(val position: ReadingPosition, val highlight: Boolean, val fromAlert: Boolean = false,
                                 val thread: String? = null)

internal suspend fun Room.around(event: String): Timeline = timelineWithConfiguration(TimelineConfiguration(
    // /context splits its limit between before and after the target. Leave enough
    // older rows to fill a phone even when the saved anchor sits at the bottom.
    focus = TimelineFocus.Event(event, 100u, TimelineEventFocusThreadMode.Automatic(false)),
    filter = TimelineFilter.All, internalIdPrefix = null, dateDividerMode = DateDividerMode.DAILY,
    trackReadReceipts = TimelineReadReceiptTracking.DISABLED, reportUtds = false))

/** Reading state is private to this Matrix profile; commit in navigation order off the UI thread. */
internal class ReadingPlaces(context: Context, profile: String) {
    private val name = "places-$profile"
    private val vault = Vault(context, name)
    private val pending = Signal<Pair<String, String?>>(Signal.UNLIMITED)
    private val local = mutableMapOf<String, String?>()
    private val writer = CoroutineScope(Dispatchers.IO).launch {
        for ((key, value) in pending) vault.write(key, value)
    }

    suspend fun load(key: String): String? {
        if (local.containsKey(key)) return local[key]
        val disk = matrixIo { vault.read(key) }
        return if (local.containsKey(key)) local[key] else disk
    }
    fun store(key: String, value: String?) {
        if (local.containsKey(key) && local[key] == value) return
        local[key] = value
        pending.trySend(key to value)
    }
    suspend fun position(room: String): ReadingPosition? = load(room)?.let {
        val json = JSONObject(it)
        ReadingPosition(json.getString("event"), json.optInt("offset"), json.optString("source").ifEmpty { null })
    }
    fun position(room: String, at: ReadingPosition?) {
        store(room, at?.let { JSONObject().put("event", it.event).put("offset", it.offset).put("source", it.source).toString() })
    }
    fun close() { pending.close() }
    suspend fun forget(context: Context) {
        close()
        writer.join()
        context.deleteSharedPreferences(name)
    }
}
