package chat.untethered.android

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.graphics.drawable.AnimatedImageDrawable
import android.net.Uri
import android.util.LruCache
import androidx.core.content.FileProvider
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import org.json.JSONObject
import org.matrix.rustcomponents.sdk.*
import java.io.File
import java.io.IOException
import java.util.UUID

// Keep the SDK descriptor (including encryption metadata), not a bare mxc URL.
// Never put the descriptor in a picker intent, saved UI state, or log.
internal data class ReceivedMedia(
    val source: String, val name: String, val mime: String?, val size: ULong?,
    val image: Boolean = false, val thumbnail: String? = null,
    val width: ULong? = null, val height: ULong? = null, val animated: Boolean = false,
    val playable: Boolean = false, val waveform: List<Float> = emptyList()
) {
    val safeName: String get() = name.substringAfterLast('/').substringAfterLast('\\')
        .filterNot(Char::isISOControl).trim('.').ifBlank { "Attachment" }
    val contentType: String get() = mime?.takeIf { MIME.matches(it) } ?: "application/octet-stream"
    override fun toString() = "ReceivedMedia(image=$image)"

    companion object { private val MIME = Regex("[a-zA-Z0-9!#$&^_.+-]+/[a-zA-Z0-9!#$&^_.+-]+") }
}

internal fun MessageType.receivedMedia(): ReceivedMedia? = when (this) {
    is MessageType.Image -> content.run { ReceivedMedia(source.toJson(), filename, info?.mimetype, info?.size, true,
        info?.thumbnailSource?.toJson(), info?.width, info?.height,
        info?.isAnimated == true || info?.mimetype in listOf("image/gif", "image/webp", "image/apng")) }
    is MessageType.File -> content.run { ReceivedMedia(source.toJson(), filename, info?.mimetype, info?.size) }
    is MessageType.Video -> content.run { ReceivedMedia(source.toJson(), filename, info?.mimetype, info?.size,
        thumbnail = info?.thumbnailSource?.toJson(), width = info?.width, height = info?.height, playable = true) }
    is MessageType.Audio -> content.run { ReceivedMedia(source.toJson(), filename, info?.mimetype, info?.size,
        playable = true, waveform = audio?.waveform?.map { it.toFloat() / 1024f }.orEmpty()) }
    else -> null
}

internal class MediaReader(private val context: Context, private val client: Client) {
    private val slots = Semaphore(3)
    private val thumbnails = object : LruCache<String, Bitmap>(12 * 1024 * 1024) {
        override fun sizeOf(key: String, value: Bitmap) = value.allocationByteCount
    }

    fun cached(media: ReceivedMedia): Bitmap? = thumbnails.get(media.thumbnail ?: media.source)

    private suspend fun <T> file(descriptor: String, mime: String, read: suspend (File) -> T): T = matrixIo {
        MediaSource.fromJson(descriptor).use { source ->
            client.getMediaFile(source, null, mime, true, context.cacheDir.path).use { handle -> read(File(handle.path())) }
        }
    }

    suspend fun play(media: ReceivedMedia, consume: suspend (File) -> Unit) = file(media.source, media.contentType, consume)
    suspend fun animation(media: ReceivedMedia, show: suspend (AnimatedImageDrawable) -> Unit) {
        require(media.size != null && media.size <= 16_777_216u)
        file(media.source, media.contentType) { src ->
            val drawable = ImageDecoder.decodeDrawable(ImageDecoder.createSource(src)) { decoder, info, _ ->
                val scale = (512.0 / maxOf(info.size.width, info.size.height)).coerceAtMost(1.0)
                decoder.setTargetSize((info.size.width * scale).toInt().coerceAtLeast(1), (info.size.height * scale).toInt().coerceAtLeast(1))
            }
            if (drawable is AnimatedImageDrawable) show(drawable)
        }
    }

    suspend fun picture(media: ReceivedMedia, full: Boolean): Bitmap = slots.withPermit {
        if (!full) cached(media)?.let { return@withPermit it }
        val bound = if (full) 3072 else 512
        val descriptor = when {
            full -> media.source
            media.thumbnail != null -> media.thumbnail
            // The server can't resize ciphertext. Only auto-fetch a small known original.
            JSONObject(media.source).has("file") -> {
                if (media.size == null || media.size > 8_388_608u) throw IOException("Open original to view")
                media.source
            }
            else -> null
        }
        val bitmap = if (descriptor != null) file(descriptor, media.contentType) {
            decode(bound) { options -> BitmapFactory.decodeFile(it.path, options) }
        } else matrixIo {
            MediaSource.fromJson(media.source).use { source ->
                val bytes = client.getMediaThumbnail(source, 512u, 512u)
                decode(bound) { options -> BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options) }
            }
        }
        if (!full) thumbnails.put(media.thumbnail ?: media.source, bitmap)
        bitmap
    }

    private fun decode(bound: Int, load: (BitmapFactory.Options) -> Bitmap?): Bitmap {
        val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        load(options)
        if (minOf(options.outWidth, options.outHeight) <= 0) throw IOException("Unsupported image")
        options.inJustDecodeBounds = false
        options.inSampleSize = 1
        while (maxOf(options.outWidth, options.outHeight) / options.inSampleSize > bound) options.inSampleSize *= 2
        return load(options) ?: throw IOException("Couldn’t decode image")
    }

    suspend fun save(media: ReceivedMedia, destination: Uri) = file(media.source, media.contentType) { src ->
        require(destination.scheme == "content")
        val out = context.contentResolver.openOutputStream(destination, "wt") ?: throw IOException("No writable document")
        out.use { src.inputStream().use { input -> input.copyTo(it) } }
        Unit
    }

    suspend fun share(media: ReceivedMedia): Uri = file(media.source, media.contentType) { src ->
        val dir = File(sharedRoot(context), UUID.randomUUID().toString())
        check(dir.mkdirs())
        try {
            val copy = src.copyTo(File(dir, media.safeName))
            FileProvider.getUriForFile(context, "${context.packageName}.media", copy)
        } catch (e: Exception) {
            dir.deleteRecursively()
            throw e
        }
    }

    companion object {
        private fun sharedRoot(context: Context) = File(context.cacheDir, "shared-media")
        fun expireShares(context: Context, all: Boolean = false) {
            val cutoff = System.currentTimeMillis() - 24 * 60 * 60 * 1000L
            sharedRoot(context).listFiles()?.filter { all || it.lastModified() < cutoff }?.forEach { it.deleteRecursively() }
        }
    }
}
