package chat.untethered.android

import android.content.Context
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import androidx.core.content.FileProvider
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.UUID

internal object StagedFiles {
    private fun root(context: Context) = File(context.filesDir, "staged")
    fun create(context: Context, name: String): File {
        val profile = checkNotNull((context.applicationContext as Untethered).account.profile)
        val dir = File(File(root(context), profile), UUID.randomUUID().toString())
        check(dir.mkdirs())
        return File(dir, name.substringAfterLast('/').substringAfterLast('\\').filterNot(Char::isISOControl).trim('.').ifBlank { "Attachment" })
    }
    fun uri(context: Context, file: File): Uri = FileProvider.getUriForFile(context, "${context.packageName}.media", file)
    private fun owned(context: Context, uri: Uri): File? {
        val parts = uri.pathSegments
        if (uri.authority != "${context.packageName}.media" || parts.size != 4 || parts.first() != "staged") return null
        val profile = (context.applicationContext as Untethered).account.profile ?: return null
        if (parts[1] != profile || runCatching { UUID.fromString(parts[2]) }.isFailure) return null
        val dir = File(File(root(context), profile), parts[2]).canonicalFile
        return File(dir, parts[3]).canonicalFile.takeIf { it.parentFile == dir }
    }
    fun discard(context: Context, uri: Uri) { owned(context, uri)?.parentFile?.deleteRecursively() }
    fun clearProfile(context: Context, profile: String) {
        if (runCatching { UUID.fromString(profile) }.isSuccess) File(root(context), profile).deleteRecursively()
    }
    fun voice(context: Context, uri: Uri): VoiceClip? {
        val file = owned(context, uri) ?: return null
        val meta = File(file.parentFile, ".voice.json")
        if (!meta.isFile) return null
        val json = JSONObject(meta.readText())
        val values = json.getJSONArray("waveform")
        return VoiceClip(json.getLong("ms"), (0 until values.length()).map { values.getDouble(it).toFloat() })
    }
    fun finishVoice(file: File, ms: Long, values: List<Float>) {
        File(file.parentFile, ".voice.json").writeText(JSONObject().put("ms", ms)
            .put("waveform", JSONArray(values)).toString())
    }

    fun image(context: Context, uri: Uri, max: Int): Bitmap {
        val source = ImageDecoder.createSource(context.contentResolver, uri)
        return ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
            val scale = (max.toDouble() / maxOf(info.size.width, info.size.height)).coerceAtMost(1.0)
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            decoder.setTargetSize((info.size.width * scale).toInt().coerceAtLeast(1), (info.size.height * scale).toInt().coerceAtLeast(1))
        }
    }

    suspend fun import(context: Context, uri: Uri): Uri = matrixIo {
        require(uri.scheme == "content" && uri.authority != "${context.packageName}.media")
        val picked = PickedFile.inspect(context.contentResolver, uri)
        val out = create(context, picked.name)
        try {
            checkNotNull(context.contentResolver.openInputStream(uri)).use { input ->
                out.outputStream().use { output ->
                    val buffer = ByteArray(64 * 1024); var size = 0L
                    while (true) {
                        val n = input.read(buffer)
                        if (n < 0) break
                        size += n
                        if (size > 64L * 1024 * 1024) throw FileTooLarge()
                        output.write(buffer, 0, n)
                    }
                }
            }
            uri(context, out)
        } catch (e: Exception) { out.parentFile?.deleteRecursively(); throw e }
    }
}
