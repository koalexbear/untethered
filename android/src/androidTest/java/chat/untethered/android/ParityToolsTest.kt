package chat.untethered.android

import android.graphics.Color
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.unit.IntSize
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test

class ParityToolsTest {
    @Test
    fun croppedAnimationKeepsDistinctFramesAndTransparency() = runBlocking {
        val instrument = InstrumentationRegistry.getInstrumentation()
        val ctx = instrument.targetContext
        val dir =
            java.nio.file.Files.createTempDirectory(
                    File(ctx.cacheDir, "shared-media").apply { mkdirs() }.toPath(),
                    "frames-",
                )
                .toFile()
        try {
            for (ext in listOf("png", "webp")) {
                val src = File(dir, "input.$ext")
                instrument.context.assets.open("crop-animation.$ext").use { input ->
                    src.outputStream().use(input::copyTo)
                }
                fun inspect(f: File) =
                    checkNotNull(
                        AnimatedFrames.open(
                            ctx,
                            PickedFile.inspect(ctx.contentResolver, StagedFiles.uri(ctx, f)),
                        )
                    )
                val frames = inspect(src)
                assertEquals(3, frames.count)
                val out = File(dir, "cropped.png")
                frames.export(out, Rect(.25f, 0f, .75f, 1f), 1..2)
                val result = inspect(out)
                assertEquals(2, result.count)
                for (i in 0..1) {
                    val b = result.frame(i)
                    assertEquals(16, b.width)
                    assertEquals(24, b.height)
                    assertEquals(Color.TRANSPARENT, b.getPixel(15, 0))
                    assertEquals(if (i == 0) Color.rgb(0, 180, 0) else Color.BLUE, b.getPixel(2, 8))
                    b.recycle()
                }
            }
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun heatWindowAndPerAuthorClearAreIndependentOfRingLifetime() {
        val sheet = MarkSheet("TR1", "self")
        val packet = MarkPacket("TR1", ShareMark.Click(MarkPoint(15000, 25000)))
        sheet.record(packet, "first", 500)
        sheet.record(packet, "second", 700)
        sheet.expire(15_000)
        assertTrue(sheet.visible.isEmpty())
        assertNull(heatImage(IntSize(160, 90), sheet.clicks, 15_000, 10))
        assertNotNull(heatImage(IntSize(160, 90), sheet.clicks, 15_000, 30))
        sheet.record(MarkPacket("TR1", ShareMark.ClearMine), "first", 15_000)
        assertEquals("second", sheet.clicks.single().author)
        sheet.expire(60_700)
        assertTrue(sheet.clicks.isEmpty())
    }
}
