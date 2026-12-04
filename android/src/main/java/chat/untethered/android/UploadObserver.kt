package chat.untethered.android

import kotlinx.coroutines.CompletableDeferred
import org.matrix.rustcomponents.sdk.*
import java.io.IOException

/** sendFile().join() only means the SDK has enqueued the attachment. Observe its
 * own local echo to get the transaction ID, then wait for the corresponding remote
 * acceptance before starting the next file. Ignore reactions and other room sends. */
internal class UploadObserver(private val filename: String, private val progress: (Int) -> Unit) :
    TimelineListener, SendQueueListener, AutoCloseable {
    private var armed = false
    private val seen = mutableSetOf<String>()
    private var transaction: String? = null
    private val finished = CompletableDeferred<Unit>()
    private val outcomes = mutableMapOf<String, Boolean>()
    private var timelineWatch: TaskHandle? = null
    private var queueWatch: TaskHandle? = null

    suspend fun attach(room: Room, timeline: Timeline) {
        timelineWatch = timeline.addListener(this)
        queueWatch = room.subscribeToSendQueueUpdates(this)
        synchronized(this) { armed = true }
    }

    @Synchronized private fun inspect(item: TimelineItem) = item.use {
        val e = it.asEvent() ?: return@use
        try {
            val id = (e.eventOrTransactionId as? EventOrTransactionId.TransactionId)?.transactionId ?: return@use
            if (!seen.add(id) || !armed || !e.isOwn || transaction != null) return@use
            val kind = ((e.content as? TimelineItemContent.MsgLike)?.content?.kind as? MsgLikeKind.Message)?.content?.msgType
            val name = when (kind) {
                is MessageType.Image -> kind.content.filename; is MessageType.File -> kind.content.filename
                is MessageType.Audio -> kind.content.filename; is MessageType.Video -> kind.content.filename
                else -> return@use
            }
            if (name == filename) { transaction = id; settle() }
        } finally { e.destroy() }
    }

    override fun onUpdate(diff: List<TimelineDiff>) {
        for (d in diff) when (d) {
            is TimelineDiff.Reset -> d.values.forEach(::inspect)
            is TimelineDiff.Append -> d.values.forEach(::inspect)
            is TimelineDiff.Insert -> inspect(d.value)
            is TimelineDiff.Set -> inspect(d.value)
            is TimelineDiff.PushBack -> inspect(d.value)
            is TimelineDiff.PushFront -> inspect(d.value)
            else -> Unit
        }
    }

    @Synchronized override fun onUpdate(update: RoomSendQueueUpdate) {
        try {
            if (!armed) return
            when (update) {
                is RoomSendQueueUpdate.MediaUpload -> if (update.relatedTo == transaction && update.progress.total > 0u)
                    progress((100.0 * update.progress.current.toDouble() / update.progress.total.toDouble()).toInt().coerceIn(0,100))
                is RoomSendQueueUpdate.SentEvent -> outcomes[update.transactionId] = true
                is RoomSendQueueUpdate.SendError -> outcomes[update.transactionId] = false
                is RoomSendQueueUpdate.CancelledLocalEvent -> outcomes[update.transactionId] = false
                else -> Unit
            }
            settle()
        } finally { update.destroy() }
    }
    private fun settle() {
        when (outcomes[transaction]) {
            true -> finished.complete(Unit)
            false -> finished.completeExceptionally(IOException("Upload not sent"))
            null -> Unit
        }
    }

    suspend fun awaitSent() = finished.await()
    suspend fun abort(t: Timeline): Boolean {
        val id = synchronized(this) { transaction } ?: return false
        return t.abortSend(EventOrTransactionId.TransactionId(id), SendTarget.Event)
    }
    override fun close() {
        timelineWatch?.cancel(); timelineWatch?.close(); queueWatch?.cancel(); queueWatch?.close()
    }
}
