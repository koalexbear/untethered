package chat.untethered.android

import android.content.ContentResolver
import android.net.Uri
import android.provider.OpenableColumns
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.MediaMetadataRetriever
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import org.matrix.rustcomponents.sdk.*
import java.io.File
import java.io.IOException
import java.nio.file.Files

internal data class PickedFile(val uri: Uri, val name: String, val size: Long?, val mime: String?) {
    companion object {
        fun inspect(resolver: ContentResolver, uri: Uri): PickedFile {
            require(uri.scheme == ContentResolver.SCHEME_CONTENT)
            val columns = arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
            return resolver.query(uri, columns, null, null, null).use { cursor ->
                val found = cursor?.moveToFirst() == true
                val name = if (found) cursor!!.getString(0) else null
                val size = if (found && !cursor!!.isNull(1)) cursor.getLong(1) else null
                PickedFile(uri, name.orEmpty().ifBlank { "Attachment" }, size, resolver.getType(uri))
            }
        }
    }

    suspend fun send(resolver: ContentResolver, cache: File, limit: ULong, timeline: Timeline, caption: String, reply: String?,
                     mentions: List<String> = emptyList(), voice: VoiceClip? = null) {
        if (size != null && size >= 0 && size.toULong() > limit) throw FileTooLarge()
        val directory = Files.createTempDirectory(cache.toPath(), "attachment-").toFile()
        try {
            // Android grants a content URI; the Rust SDK needs a local file until the send joins.
            val basename = name.substringAfterLast('/').substringAfterLast('\\').trim('.').ifBlank { "Attachment" }
            val file = File(directory, basename)
            val input = resolver.openInputStream(uri) ?: throw IOException("File unavailable")
            input.use { source -> file.outputStream().use { out ->
                val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
                var total = 0uL
                while (true) {
                    currentCoroutineContext().ensureActive()
                    val n = source.read(buffer)
                    if (n < 0) break
                    total += n.toULong()
                    if (total > limit) throw FileTooLarge()
                    out.write(buffer, 0, n)
                }
            } }
            val params = UploadParameters(UploadSource.File(file.path), caption.ifBlank { null }, null, Mentions(mentions, false), reply)
            val handle = when {
                voice != null -> timeline.sendVoiceMessage(params, AudioInfo(java.time.Duration.ofMillis(voice.duration),
                    file.length().toULong(), "audio/ogg"), voice.waveform)
                mime?.startsWith("image/") == true -> image(file, params, timeline)
                mime?.startsWith("video/") == true -> video(file, params, timeline)
                else -> timeline.sendFile(params, FileInfo(mime, file.length().toULong(), null, null))
            }
            handle.use {
                try { it.join() }
                catch (e: CancellationException) { it.cancel(); throw e }
            }
        } finally { directory.deleteRecursively() }
    }

    private fun image(file: File, params: UploadParameters, t: Timeline): SendAttachmentJoinHandle {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(file.path, bounds)
        if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return t.sendFile(params, FileInfo(mime, file.length().toULong(), null, null))
        val w = bounds.outWidth; val h = bounds.outHeight
        bounds.inSampleSize = 1
        while (maxOf(w, h) / bounds.inSampleSize > 512) bounds.inSampleSize *= 2
        bounds.inJustDecodeBounds = false
        val thumb = BitmapFactory.decodeFile(file.path, bounds)?.let(::poster)
        val animated = when (mime) {
            "image/png", "image/apng", "image/webp" -> runCatching { AnimatedFrames.animated(file.inputStream(),mime!="image/webp") }.getOrNull()
            else -> null
        }
        return t.sendImage(params, thumb?.first, ImageInfo(h.toULong(), w.toULong(), mime, file.length().toULong(), thumb?.second, null, null, animated))
    }

    private fun video(file: File, params: UploadParameters, t: Timeline): SendAttachmentJoinHandle {
        val probe = MediaMetadataRetriever()
        try {
            probe.setDataSource(file.path)
            fun value(key: Int) = probe.extractMetadata(key)?.toLongOrNull()
            val w = value(MediaMetadataRetriever.METADATA_KEY_VIDEO_WIDTH)
            val h = value(MediaMetadataRetriever.METADATA_KEY_VIDEO_HEIGHT)
            val msec = value(MediaMetadataRetriever.METADATA_KEY_DURATION)
            val rotated = value(MediaMetadataRetriever.METADATA_KEY_VIDEO_ROTATION) in listOf(90L,270L)
            val thumb = runCatching { probe.getScaledFrameAtTime(0, MediaMetadataRetriever.OPTION_CLOSEST_SYNC, 480, 320) }.getOrNull()?.let(::poster)
            return t.sendVideo(params, thumb?.first, VideoInfo(msec?.let(java.time.Duration::ofMillis),
                (if (rotated) w else h)?.toULong(), (if (rotated) h else w)?.toULong(), mime, file.length().toULong(),
                thumb?.second, null, null))
        } finally { probe.release() }
    }

    private fun poster(bitmap: Bitmap): Pair<UploadSource, ThumbnailInfo> {
        val bytes = java.io.ByteArrayOutputStream().use { out -> bitmap.compress(Bitmap.CompressFormat.JPEG, 85, out); out.toByteArray() }
        return UploadSource.Data(bytes, "thumbnail.jpg") to ThumbnailInfo(bitmap.height.toULong(), bitmap.width.toULong(), "image/jpeg", bytes.size.toULong())
    }
}

internal class FileTooLarge : IOException()
internal data class VoiceClip(val duration: Long, val waveform: List<Float>)
