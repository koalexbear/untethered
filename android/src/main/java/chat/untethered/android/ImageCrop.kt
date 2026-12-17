package chat.untethered.android

import android.content.Context
import android.graphics.Bitmap
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import com.bumptech.glide.gifdecoder.GifDecoder
import com.bumptech.glide.gifdecoder.GifHeaderParser
import com.bumptech.glide.gifdecoder.StandardGifDecoder
import com.squareup.gifencoder.GifEncoder
import com.squareup.gifencoder.ImageOptions
import kotlinx.coroutines.*
import java.io.File
import java.nio.ByteBuffer
import java.util.concurrent.TimeUnit
import kotlin.math.*

private object FrameBuffers : GifDecoder.BitmapProvider {
    override fun obtain(width: Int, height: Int, config: Bitmap.Config) = Bitmap.createBitmap(width, height, config)
    override fun release(bitmap: Bitmap) { bitmap.recycle() }
    override fun obtainByteArray(size: Int) = ByteArray(size)
    override fun release(bytes: ByteArray) {}
    override fun obtainIntArray(size: Int) = IntArray(size)
    override fun release(array: IntArray) {}
}

internal interface EditableFrames {
    val count: Int
    val extension: String
    fun frame(index: Int): Bitmap
    suspend fun export(file: File, rect: Rect, range: IntRange)
}

private class GifFrames(private val bytes: ByteArray) : EditableFrames {
    private val header = GifHeaderParser().setData(bytes).parseHeader()
    override val count = header.numFrames
    override val extension = "gif"
    init { require(count in 1..600 && header.width.toLong() * header.height in 1..20_000_000L) }
    private fun decoder(bound: Int): StandardGifDecoder {
        var sample = 1
        while (max(header.width, header.height) / sample > bound) sample *= 2
        return StandardGifDecoder(FrameBuffers, header, ByteBuffer.wrap(bytes), sample)
    }
    override fun frame(index: Int): Bitmap {
        val d = decoder(720)
        try {
            repeat(index) { d.advance(); d.nextFrame?.recycle() }
            d.advance(); return checkNotNull(d.nextFrame)
        } finally { d.clear() }
    }
    override suspend fun export(file: File, rect: Rect, range: IntRange) {
        val d = decoder(720)
        try {
            file.outputStream().buffered().use { out ->
                var encoder: GifEncoder? = null
                for (i in 0..range.last) {
                    currentCoroutineContext().ensureActive()
                    d.advance()
                    val frame = checkNotNull(d.nextFrame)
                    try {
                        if (i !in range) continue
                        val crop = rect.pixels(frame)
                        val w = crop.width(); val h = crop.height()
                        val values = IntArray(w * h)
                        frame.getPixels(values, 0, w, crop.left, crop.top, w, h)
                        val gif = encoder ?: GifEncoder(out, w, h, 0).also { encoder = it }
                        gif.addImage(values, w, ImageOptions().setDelay(d.nextDelay.toLong().coerceAtLeast(10), TimeUnit.MILLISECONDS))
                    } finally { frame.recycle() }
                }
                checkNotNull(encoder).finishEncoding()
            }
        } finally { d.clear() }
    }
}

internal fun Rect.pixels(image: Bitmap): android.graphics.Rect {
    val l = (left * image.width).toInt().coerceIn(0, image.width - 1)
    val t = (top * image.height).toInt().coerceIn(0, image.height - 1)
    return android.graphics.Rect(l, t, (right * image.width).roundToInt().coerceIn(l + 1, image.width),
        (bottom * image.height).roundToInt().coerceIn(t + 1, image.height))
}

@Composable internal fun ImageCrop(file: PickedFile, close: () -> Unit, replace: (android.net.Uri) -> Unit) {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val handles = BrandText
    var bitmap by remember { mutableStateOf<Bitmap?>(null) }
    var frames by remember { mutableStateOf<EditableFrames?>(null) }
    var trim by remember { mutableStateOf(0f..0f) }
    var rect by remember { mutableStateOf(Rect(.1f, .1f, .9f, .9f)) }
    var error by remember { mutableStateOf("") }
    var saving by remember { mutableStateOf(false) }
    var previewIndex by remember { mutableIntStateOf(0) }
    LaunchedEffect(file.uri) {
        try {
            if (file.mime == "image/gif") {
                frames = matrixIo {
                    require(file.size != null && file.size <= 16L * 1024 * 1024)
                    ctx.contentResolver.openInputStream(file.uri)!!.use { GifFrames(it.readBytes()) }
                }
                trim = 0f..(frames!!.count - 1).toFloat()
            } else {
                frames = matrixIo { AnimatedFrames.open(ctx,file) }
                if (frames != null) trim = 0f..(frames!!.count - 1).toFloat()
                else bitmap = matrixIo { StagedFiles.image(ctx, file.uri, 1024) }
            }
        } catch (e: CancellationException) { throw e } catch (_: Exception) { error = "This image can’t be edited. The original is still staged." }
    }
    LaunchedEffect(frames, previewIndex) {
        val gif = frames ?: return@LaunchedEffect
        try { bitmap = matrixIo { gif.frame(previewIndex) } }
        catch (e: CancellationException) { throw e } catch (_: Exception) { error = "Couldn’t read this frame." }
    }
    AlertDialog(onDismissRequest = { if (!saving) close() }, title = { Text("Edit image") }, text = {
        Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("Drag a corner to resize the crop, or drag inside to move it.")
            bitmap?.let { image ->
                val ratio = image.width.toFloat() / image.height
                BoxWithConstraints(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
                    val w = minOf(maxWidth, 240.dp * ratio)
                    Canvas(Modifier.width(w).aspectRatio(ratio).semantics { contentDescription = "Crop selection" }
                        .pointerInput(image) {
                            var corner = -1
                            detectDragGestures(onDragStart = { p ->
                                val corners = listOf(rect.topLeft, rect.topRight, rect.bottomLeft, rect.bottomRight)
                                corner = corners.indices.minBy { i -> (Offset(corners[i].x * size.width, corners[i].y * size.height) - p).getDistance() }
                                if ((Offset(corners[corner].x * size.width, corners[corner].y * size.height) - p).getDistance() > 36.dp.toPx()) corner = -1
                            }) { change, delta ->
                                change.consume()
                                val dx = delta.x / size.width; val dy = delta.y / size.height
                                rect = if (corner < 0) rect.translate(dx.coerceIn(-rect.left, 1f - rect.right), dy.coerceIn(-rect.top, 1f - rect.bottom))
                                else Rect(
                                    if (corner % 2 == 0) (rect.left + dx).coerceIn(0f, rect.right - .03f) else rect.left,
                                    if (corner < 2) (rect.top + dy).coerceIn(0f, rect.bottom - .03f) else rect.top,
                                    if (corner % 2 == 1) (rect.right + dx).coerceIn(rect.left + .03f, 1f) else rect.right,
                                    if (corner >= 2) (rect.bottom + dy).coerceIn(rect.top + .03f, 1f) else rect.bottom)
                            }
                        }) {
                        drawImage(image.asImageBitmap(), dstSize = IntSize(size.width.toInt(),size.height.toInt()))
                        val top = Offset(rect.left * size.width, rect.top * size.height)
                        val crop = Size(rect.width * size.width, rect.height * size.height)
                        val shade = Color.Black.copy(alpha = .55f)
                        drawRect(shade, size = Size(size.width, top.y))
                        drawRect(shade, Offset(0f, top.y + crop.height), Size(size.width, size.height - top.y - crop.height))
                        drawRect(shade, Offset(0f, top.y), Size(top.x, crop.height))
                        drawRect(shade, Offset(top.x + crop.width, top.y), Size(size.width - top.x - crop.width, crop.height))
                        drawRect(Color.White, top, crop, style = Stroke(2.dp.toPx()))
                        listOf(rect.topLeft, rect.topRight, rect.bottomLeft, rect.bottomRight).forEach {
                            drawCircle(handles, 5.dp.toPx(), Offset(it.x * size.width, it.y * size.height))
                        }
                    }
                }
                Kicker("PREVIEW")
                val crop = rect.pixels(image)
                Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
                    Canvas(Modifier.width(minOf(180.dp, 100.dp * crop.width() / crop.height())).aspectRatio(crop.width().toFloat() / crop.height())
                        .semantics { contentDescription = "Cropped preview" }) {
                        drawImage(image.asImageBitmap(), srcOffset = IntOffset(crop.left, crop.top), srcSize = IntSize(crop.width(), crop.height()),
                            dstSize = IntSize(size.width.toInt(), size.height.toInt()))
                    }
                }
            }
            frames?.takeIf { it.count > 1 }?.let { gif ->
                Text("Keep frames ${trim.start.roundToInt() + 1}–${trim.endInclusive.roundToInt() + 1} of ${gif.count}")
                RangeSlider(value = trim, onValueChange = { range ->
                    previewIndex = if (range.start != trim.start) range.start.roundToInt() else range.endInclusive.roundToInt()
                    trim = range
                }, valueRange = 0f..(gif.count - 1).toFloat())
            }
            if (error.isNotBlank()) Text(error)
        }
    }, confirmButton = {
        Button(enabled = bitmap != null && !saving, onClick = {
            saving = true
            scope.launch {
                val gif = frames
                val out = StagedFiles.create(ctx, file.name.substringBeforeLast('.') + if (gif == null) "-crop.png" else "-trim.${gif.extension}")
                try {
                    matrixIo {
                        if (gif != null) gif.export(out, rect, trim.start.roundToInt()..trim.endInclusive.roundToInt())
                        else {
                            val full = StagedFiles.image(ctx, file.uri, 4096)
                            val crop = rect.pixels(full)
                            val result = Bitmap.createBitmap(full, crop.left, crop.top, crop.width(), crop.height())
                            out.outputStream().use { check(result.compress(Bitmap.CompressFormat.PNG, 100, it)) }
                        }
                    }
                    replace(StagedFiles.uri(ctx, out)); close()
                } catch (e: CancellationException) { out.parentFile?.deleteRecursively(); throw e }
                catch (_: Exception) { out.parentFile?.deleteRecursively(); error = "Couldn’t save the crop." }
                finally { saving = false }
            }
        }) { Text(if (saving) "Applying…" else "Apply crop") }
    }, dismissButton = { ActionButton(enabled = !saving, onClick = close) { Text("Use original") } })
}
