package chat.untethered.android

import android.content.ContentResolver
import android.net.Uri
import android.provider.OpenableColumns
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

    suspend fun send(resolver: ContentResolver, cache: File, limit: ULong, timeline: Timeline, caption: String, reply: String?) {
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
                    val n = source.read(buffer)
                    if (n < 0) break
                    total += n.toULong()
                    if (total > limit) throw FileTooLarge()
                    out.write(buffer, 0, n)
                }
            } }
            val params = UploadParameters(UploadSource.File(file.path), caption.ifBlank { null }, null, null, reply)
            val info = FileInfo(mime, file.length().toULong(), null, null)
            timeline.sendFile(params, info).use { it.join() }
        } finally { directory.deleteRecursively() }
    }
}

internal class FileTooLarge : IOException()
