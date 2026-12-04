package chat.untethered.android

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.unit.IntSize
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class ShareMarksTest {
    @Test
    fun desktopPacketsIncludingUnsignedStrokeIdsRoundTrip() {
        for (fields in
            listOf(
                """"mark":{"click":[16384,65535]}""",
                """"mark":{"pen":[[1,2],[3,4]]},"stroke":18446744073709551615""",
                """"mark":{"laser":[[0,0],[65535,65535]]}""",
                """"mark":{"undo_stroke":18446744073709551615}""",
                """"mark":"clear_mine"""",
                """"mark":"clear_all"""",
            )) {
            val wire = """{"track":"TR_1",$fields}""".encodeToByteArray()
            assertArrayEquals(wire, MarkPacket.decode(wire)?.encode())
        }
        for (value in
            listOf(
                """{"click":[0,-1]}""",
                """{"click":[0,65536]}""",
                """{"click":["5",0]}""",
                """{"undo_stroke":18446744073709551616}""",
                """{"pen":[[1,1]]}""",
                """{"click":[1,2],"laser":[]}""",
            )) assertNull(
            MarkPacket.decode("""{"track":"TR_1","mark":$value}""".encodeToByteArray())
        )
        assertNull(MarkPacket.decode(ByteArray(257)))
    }

    @Test
    fun authorizationLifetimeAndUndoAreScopedToOnePublicationAndAuthor() {
        val sheet = MarkSheet("TR_1", "publisher")
        val line = ShareMark.Line(MarkPoint(0, 0), MarkPoint(65535, 65535), false)
        val pen = MarkPacket(sheet.sid, line, ULong.MAX_VALUE)
        assertTrue(sheet.record(pen, "publisher", 0))
        assertTrue(sheet.record(pen, "viewer", 0))
        assertFalse(sheet.record(pen.copy(track = "previous-share"), "viewer", 0))
        assertFalse(sheet.record(MarkPacket(sheet.sid, ShareMark.ClearAll), "viewer", 0))
        sheet.record(MarkPacket(sheet.sid, ShareMark.Undo(ULong.MAX_VALUE)), "viewer", 0)
        assertEquals("publisher", sheet.visible.single().author)
        sheet.record(MarkPacket(sheet.sid, ShareMark.Click(line.from)), "viewer", 0)
        sheet.record(MarkPacket(sheet.sid, line.copy(laser = true)), "viewer", 0)
        sheet.expire(1400)
        assertEquals(2, sheet.visible.size)
        sheet.expire(1800)
        assertEquals(pen, sheet.visible.single().packet)
        sheet.expire(30_000)
        assertTrue(sheet.visible.isEmpty())
        repeat(1030) { sheet.record(pen, "viewer", 42_000) }
        assertEquals(1024, sheet.visible.size)
        sheet.record(MarkPacket(sheet.sid, ShareMark.ClearAll), "publisher", 42_000)
        sheet.select(MarkMode.Off)
        assertFalse(sheet.record(pen, "viewer", 42_001))
        assertTrue(sheet.visible.isEmpty())
    }

    @Test
    fun touchUsesOnlyTheRenderedFrameInEitherOrientation() {
        for (size in listOf(IntSize(640, 360), IntSize(360, 640))) {
            assertNull(size.markPoint(Offset(-1f, 90f)))
            assertNull(size.markPoint(Offset(240f, size.height + 1f)))
            assertEquals(
                MarkPoint(16384, 49151),
                size.markPoint(Offset(size.width / 4f, size.height * .75f)),
            )
        }
    }
}
