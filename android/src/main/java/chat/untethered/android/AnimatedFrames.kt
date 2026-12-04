package chat.untethered.android

import android.content.Context
import android.graphics.*
import androidx.compose.ui.geometry.Rect
import java.io.*
import java.util.zip.CRC32
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive

private val pngMagic = byteArrayOf(-119, 80, 78, 71, 13, 10, 26, 10)

private fun ByteArray.tag(at: Int) = String(this, at, 4, Charsets.US_ASCII)

private fun ByteArray.uint(at: Int, size: Int, little: Boolean = false): Int {
    var value = 0L
    for (i in 0 until size) value =
        value * 256 + (this[at + if (little) size - 1 - i else i].toInt() and 255)
    require(value <= Int.MAX_VALUE)
    return value.toInt()
}

private fun ints(vararg values: Int): ByteArray =
    ByteArrayOutputStream()
        .also { out -> DataOutputStream(out).use { for (v in values) it.writeInt(v) } }
        .toByteArray()

private fun DataOutputStream.chunk(type: String, data: ByteArray) {
    val tag = type.toByteArray(Charsets.US_ASCII)
    writeInt(data.size)
    write(tag)
    write(data)
    writeInt(
        CRC32()
            .apply {
                update(tag)
                update(data)
            }
            .value
            .toInt()
    )
}

private data class Part(
    val x: Int,
    val y: Int,
    val w: Int,
    val h: Int,
    val num: Int,
    val den: Int,
    val dispose: Int,
    val replace: Boolean,
    val compressed: MutableList<IntRange> = mutableListOf(),
)

/**
 * Rebuild each PNG/WebP subimage for Android's bitmap decoder. Composite the source rectangles with
 * the file's blend/disposal rules before cropping.
 */
internal class AnimatedFrames
private constructor(private val data: ByteArray, private val png: Boolean) : EditableFrames {
    private val frames = mutableListOf<Part>()
    private var width = 0
    private var height = 0
    private var loops = 0
    private var background = Color.TRANSPARENT
    private var header = byteArrayOf()
    private val palette = mutableListOf<Pair<String, ByteArray>>()
    override val extension = "png"
    override val count
        get() = frames.size

    init {
        var pos = if (png) 8 else 12
        var declared = 0
        var chunkCount = 0
        while (pos < data.size) {
            require(++chunkCount <= 65_536)
            val n = data.uint(if (png) pos else pos + 4, 4, !png)
            val type = data.tag(if (png) pos + 4 else pos)
            val start = pos + 8
            require(n <= data.size - start - (if (png) 4 else n % 2))
            val end = start + n
            fun read(offset: Int, size: Int) = data.uint(start + offset, size, !png)
            when (type) {
                "IHDR" -> {
                    require(png && n == 13)
                    width = read(0, 4)
                    height = read(4, 4)
                    header = data.copyOfRange(start + 8, end)
                }
                "acTL" -> {
                    require(n == 8)
                    declared = read(0, 4)
                    loops = read(4, 4)
                }
                "PLTE",
                "tRNS" -> {
                    require(n <= 768)
                    palette.add(type to data.copyOfRange(start, end))
                }
                "fcTL" -> {
                    require(png && n == 26)
                    frames.add(
                        Part(
                            read(12, 4),
                            read(16, 4),
                            read(4, 4),
                            read(8, 4),
                            read(20, 2),
                            read(22, 2).let { if (it == 0) 100 else it },
                            read(24, 1),
                            read(25, 1) == 0,
                        )
                    )
                }
                "fdAT",
                "IDAT" ->
                    if (png && frames.isNotEmpty()) {
                        require(type == "IDAT" || n >= 4)
                        frames
                            .last()
                            .compressed
                            .add((start + if (type == "fdAT") 4 else 0) until end)
                    }
                "VP8X" -> {
                    require(!png && n == 10)
                    width = 1 + read(4, 3)
                    height = 1 + read(7, 3)
                }
                "ANIM" -> {
                    require(!png && n == 6)
                    background = Color.argb(read(3, 1), read(2, 1), read(1, 1), read(0, 1))
                    loops = read(4, 2)
                }
                "ANMF" -> {
                    require(!png && n >= 24)
                    val flag = read(15, 1)
                    frames.add(
                        Part(
                            2 * read(0, 3),
                            2 * read(3, 3),
                            1 + read(6, 3),
                            1 + read(9, 3),
                            read(12, 3),
                            1000,
                            flag and 1,
                            flag and 2 != 0,
                            mutableListOf(start + 16 until end),
                        )
                    )
                }
            }
            require(frames.size <= 300)
            pos = end + if (png) 4 else n % 2
        }
        require(count > 0 && (!png || declared == count))
        require(
            width in 1..8192 &&
                height in 1..8192 &&
                width.toLong() * height <= 4_000_000 &&
                width.toLong() * height * count <= 100_000_000
        )
        require(
            frames.all {
                it.w in 1..width &&
                    it.h in 1..height &&
                    it.x <= width - it.w &&
                    it.y <= height - it.h &&
                    it.dispose in 0..2 &&
                    it.compressed.isNotEmpty()
            }
        )
    }

    private fun image(p: Part): Bitmap {
        val bytes = ByteArrayOutputStream()
        DataOutputStream(bytes).use { out ->
            if (png) {
                out.write(pngMagic)
                out.chunk("IHDR", ints(p.w, p.h) + header)
                for ((tag, body) in palette) out.chunk(tag, body)
                for (range in p.compressed) out.chunk(
                    "IDAT",
                    data.copyOfRange(range.first, range.last + 1),
                )
                out.chunk("IEND", byteArrayOf())
            } else {
                val range = p.compressed.single()
                val size = range.last - range.first + 1
                val alpha = data.tag(range.first) == "ALPH"
                out.writeBytes("RIFF")
                out.writeInt(Integer.reverseBytes(4 + size + if (alpha) 18 else 0))
                out.writeBytes("WEBP")
                if (alpha) {
                    out.writeBytes("VP8X")
                    out.writeInt(Integer.reverseBytes(10))
                    out.write(byteArrayOf(16, 0, 0, 0))
                    for (v in listOf(p.w - 1, p.h - 1)) repeat(3) { out.write(v shr (8 * it)) }
                }
                out.write(data, range.first, size)
            }
        }
        val buf = bytes.toByteArray()
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(buf, 0, buf.size, bounds)
        require(bounds.outWidth == p.w && bounds.outHeight == p.h)
        return checkNotNull(BitmapFactory.decodeByteArray(buf, 0, buf.size))
    }

    private fun walk(last: Int, emit: (Int, Bitmap) -> Unit) {
        require(last in frames.indices)
        val screen = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(screen)
        val replace = Paint().apply { xfermode = PorterDuffXfermode(PorterDuff.Mode.SRC) }
        screen.eraseColor(background)
        try {
            for (i in 0..last) {
                val p = frames[i]
                val area = android.graphics.Rect(p.x, p.y, p.x + p.w, p.y + p.h)
                val saved =
                    if (p.dispose == 2) screen.copy(Bitmap.Config.ARGB_8888, false) else null
                val bitmap = image(p)
                try {
                    canvas.drawBitmap(bitmap, null, area, if (p.replace) replace else null)
                    emit(i, screen)
                } finally {
                    bitmap.recycle()
                }
                if (saved != null) {
                    canvas.drawBitmap(saved, 0f, 0f, replace)
                    saved.recycle()
                } else if (p.dispose == 1) {
                    canvas.save()
                    canvas.clipRect(area)
                    canvas.drawColor(background, PorterDuff.Mode.SRC)
                    canvas.restore()
                }
            }
        } finally {
            screen.recycle()
        }
    }

    override fun frame(index: Int): Bitmap {
        lateinit var result: Bitmap
        walk(index) { i, b -> if (i == index) result = b.copy(Bitmap.Config.ARGB_8888, false) }
        return result
    }

    override suspend fun export(file: File, rect: Rect, range: IntRange) {
        val context = currentCoroutineContext()
        DataOutputStream(file.outputStream().buffered()).use { out ->
            out.write(pngMagic)
            var seq = 0
            walk(range.last) { i, b ->
                context.ensureActive()
                if (i in range) {
                    val crop = rect.pixels(b)
                    val frame =
                        Bitmap.createBitmap(b, crop.left, crop.top, crop.width(), crop.height())
                    val encoded = ByteArrayOutputStream()
                    try {
                        check(frame.compress(Bitmap.CompressFormat.PNG, 100, encoded))
                    } finally {
                        if (frame !== b) frame.recycle()
                    }
                    val raw = encoded.toByteArray()
                    val p = frames[i]
                    if (i == range.first) {
                        out.chunk("IHDR", raw.copyOfRange(16, 29))
                        out.chunk("acTL", ints(range.count(), loops))
                    }
                    // APNG uses unsigned 16-bit delay fractions; keep as much
                    // precision as possible for WebP's 24-bit millisecond delays.
                    val divisor = maxOf(1, (p.num + 65534) / 65535)
                    val den = if (divisor == 1) p.den else maxOf(1, p.den / divisor)
                    val num =
                        if (divisor == 1) p.num
                        else
                            ((p.num.toLong() * den + p.den / 2) / p.den).toInt().coerceAtMost(65535)
                    out.chunk(
                        "fcTL",
                        ints(seq++, crop.width(), crop.height(), 0, 0) +
                            byteArrayOf(
                                (num shr 8).toByte(),
                                num.toByte(),
                                (den shr 8).toByte(),
                                den.toByte(),
                                0,
                                0,
                            ),
                    )
                    var pos = 8
                    while (pos < raw.size) {
                        val n = raw.uint(pos, 4)
                        if (raw.tag(pos + 4) == "IDAT") {
                            val compressed = raw.copyOfRange(pos + 8, pos + 8 + n)
                            if (i == range.first) out.chunk("IDAT", compressed)
                            else out.chunk("fdAT", ints(seq++) + compressed)
                        }
                        pos += 12 + n
                    }
                    require(out.size() <= 64 * 1024 * 1024)
                }
            }
            out.chunk("IEND", byteArrayOf())
        }
    }

    companion object {
        fun animated(input: InputStream, png: Boolean): Boolean =
            DataInputStream(input.buffered()).use { stream ->
                if (png) {
                    val magic = ByteArray(8)
                    stream.readFully(magic)
                    require(magic.contentEquals(pngMagic))
                    repeat(65_536) {
                        val n = stream.readInt()
                        val type = stream.readInt()
                        if (type == 0x6163544c) return@use true
                        if (type == 0x49444154 || type == 0x49454e44) return@use false
                        require(n >= 0)
                        var left = n.toLong() + 4
                        while (left > 0) {
                            val skipped = stream.skip(left)
                            if (skipped > 0) left -= skipped
                            else {
                                stream.readUnsignedByte()
                                left--
                            }
                        }
                    }
                    error("Too many PNG chunks")
                } else {
                    val h = ByteArray(21)
                    stream.readFully(h)
                    h.tag(8) == "WEBP" && h.tag(12) == "VP8X" && h[20].toInt() and 2 != 0
                }
            }

        fun open(ctx: Context, file: PickedFile): AnimatedFrames? {
            if (file.mime !in listOf("image/png", "image/apng", "image/webp")) return null
            // Detect animation before loading the whole file, including for large still PNGs.
            val png = file.mime != "image/webp"
            val animated =
                animated(checkNotNull(ctx.contentResolver.openInputStream(file.uri)), png)
            if (!animated) return null
            val bytes = ByteArrayOutputStream()
            ctx.contentResolver.openInputStream(file.uri)!!.use { input ->
                val buffer = ByteArray(65536)
                while (true) {
                    val n = input.read(buffer)
                    if (n < 0) break
                    require(bytes.size() + n <= 16 * 1024 * 1024)
                    bytes.write(buffer, 0, n)
                }
            }
            return AnimatedFrames(bytes.toByteArray(), png)
        }
    }
}
