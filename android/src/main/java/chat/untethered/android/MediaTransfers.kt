package chat.untethered.android

import android.app.Application
import android.net.Uri
import androidx.compose.runtime.mutableStateMapOf
import kotlinx.coroutines.*
import org.matrix.rustcomponents.sdk.*

internal data class UploadState(val name: String, val current: Int, val total: Int, val percent: Int? = null)

/** A batch owns its target room and timeline even if the foreground UI changes. */
internal class MediaTransfers(private val app: Application, private val client: Client, private val scope: CoroutineScope) {
    val active = mutableStateMapOf<String, UploadState>()
    val errors = mutableStateMapOf<String, String>()
    private val jobs = mutableMapOf<String, Job>()

    fun start(roomId: String, thread: String?, input: RoomDraft, draftChanged: (RoomDraft) -> Unit) {
        val key = thread?.let { "$roomId/thread/$it" } ?: roomId
        if (input.files.isEmpty() || jobs.keys.any { it == roomId || it.startsWith("$roomId/thread/") }) return
        errors.remove(key)
        val job = scope.launch(start = CoroutineStart.LAZY) {
            var remaining = input
            try {
                client.enableSendQueueUploadProgress(true)
                val limit = matrixIo { client.getMaxMediaUploadSize() }.coerceAtMost(64uL * 1024u * 1024u)
                checkNotNull(client.getRoom(roomId)).use { r ->
                    matrixIo { r.discussionTimeline(thread?.let { TimelineFocus.Thread(it) } ?: TimelineFocus.Live(true)) }.use { t ->
                            for ((i, uri) in input.files.withIndex()) {
                                val file = matrixIo { PickedFile.inspect(app.contentResolver, Uri.parse(uri)) }
                                active[key] = UploadState(file.name, i + 1, input.files.size)
                                val previous = remaining
                                UploadObserver(file.name) { percent ->
                                    scope.launch { active[key]?.takeIf { it.current == i + 1 }?.let { active[key] = it.copy(percent = percent) } }
                                }.use { observer ->
                                    matrixIo { observer.attach(r, t) }
                                    matrixIo {
                                        file.send(app.contentResolver, app.cacheDir, limit, t, previous.text, previous.reply,
                                            previous.pills.map { it.target }.filter { it.startsWith('@') }.distinct(),
                                            StagedFiles.voice(app, file.uri))
                                    }
                                    // After enqueue the SDK owns this send, also across process death.
                                    remaining = previous.copy(text = "", pills = emptyList(), files = previous.files.drop(1))
                                    if (remaining.files.isEmpty()) remaining = RoomDraft()
                                    draftChanged(remaining)
                                    try { observer.awaitSent() }
                                    catch (e: Exception) {
                                        // Restore it for Retry only if the SDK positively aborted it.
                                        val aborted = withContext(NonCancellable) { matrixIo { runCatching { observer.abort(t) }.getOrDefault(false) } }
                                        if (aborted) draftChanged(previous)
                                        throw e
                                    }
                                }
                                StagedFiles.discard(app, file.uri)
                            }
                    }
                }
            } catch (e: CancellationException) {
                errors[key] = "Upload paused. Retry sends the remaining files."
                throw e
            } catch (_: FileTooLarge) { errors[key] = "File exceeds the upload limit. Remove or resize it." }
            catch (_: Exception) { errors[key] = "Upload failed. Your remaining files are still staged." }
            finally { active.remove(key); jobs.remove(key) }
        }
        jobs[key] = job
        active[key] = UploadState("Preparing files…", 1, input.files.size)
        job.start()
    }

    fun cancel(key: String) { jobs[key]?.cancel() }
    fun close() { jobs.values.toList().forEach { it.cancel() } }
}
