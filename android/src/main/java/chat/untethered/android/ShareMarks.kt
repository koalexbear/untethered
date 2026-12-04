package chat.untethered.android

import android.os.SystemClock
import androidx.compose.runtime.*
import kotlinx.serialization.json.*

internal const val MARK_TOPIC = "io.untethered.screen.annotations.v1"

internal data class MarkPoint(val x: Int, val y: Int) {
    init {
        require(x in 0..65535 && y in 0..65535)
    }

    fun json() = "[$x,$y]"
}

internal sealed interface ShareMark {
    data class Click(val at: MarkPoint) : ShareMark

    data class Line(val from: MarkPoint, val to: MarkPoint, val laser: Boolean) : ShareMark

    data class Undo(val id: ULong) : ShareMark

    data object ClearMine : ShareMark

    data object ClearAll : ShareMark
}

internal data class MarkPacket(val track: String, val mark: ShareMark, val stroke: ULong? = null) {
    fun encode(): ByteArray {
        val value =
            when (mark) {
                is ShareMark.Click -> """{"click":${mark.at.json()}}"""
                is ShareMark.Line -> {
                    val type = if (mark.laser) "laser" else "pen"
                    """{"$type":[${mark.from.json()},${mark.to.json()}]}"""
                }
                is ShareMark.Undo -> """{"undo_stroke":${mark.id}}"""
                ShareMark.ClearMine -> "\"clear_mine\""
                ShareMark.ClearAll -> "\"clear_all\""
            }
        val id = stroke?.let { ""","stroke":$it""" }.orEmpty()
        return """{"track":${JsonPrimitive(track)},"mark":$value$id}""".encodeToByteArray()
    }

    companion object {
        // Desktop pen IDs are unsigned 64-bit JSON numbers; a Double or signed
        // Long loses IDs from real drags. Read the original decimal token.
        private fun JsonElement.number() = jsonPrimitive.also { require(!it.isString) }.content

        private fun JsonElement.point(): MarkPoint {
            val pair = jsonArray
            require(pair.size == 2)
            return MarkPoint(pair[0].number().toInt(), pair[1].number().toInt())
        }

        fun decode(data: ByteArray): MarkPacket? {
            if (data.size > 256) return null
            return runCatching {
                    val json =
                        Json.parseToJsonElement(data.decodeToString(throwOnInvalidSequence = true))
                            .jsonObject
                    val track =
                        json
                            .getValue("track")
                            .jsonPrimitive
                            .also { require(it.isString && it.content.isNotEmpty()) }
                            .content
                    val value = json.getValue("mark")
                    val mark =
                        if (value is JsonObject) {
                            val (name, args) = value.entries.single()
                            when (name) {
                                "click" -> ShareMark.Click(args.point())
                                "undo_stroke" -> ShareMark.Undo(args.number().toULong())
                                "laser",
                                "pen" -> {
                                    val pair = args.jsonArray
                                    require(pair.size == 2)
                                    ShareMark.Line(
                                        pair[0].point(),
                                        pair[1].point(),
                                        name == "laser",
                                    )
                                }
                                else -> return null
                            }
                        } else
                            when (value.jsonPrimitive.content) {
                                "clear_all" -> ShareMark.ClearAll
                                "clear_mine" -> ShareMark.ClearMine
                                else -> return null
                            }
                    MarkPacket(
                        track,
                        mark,
                        json["stroke"]?.takeUnless { it is JsonNull }?.number()?.toULong(),
                    )
                }
                .getOrNull()
        }
    }
}

internal enum class MarkMode {
    Off,
    Watch,
    Point,
    Laser,
    Pen,
}

internal data class VisibleMark(val packet: MarkPacket, val author: String, val until: Long) {
    // Same four colours as desktop: hash the Matrix user, not the device.
    val color =
        author.substringBeforeLast(':').encodeToByteArray().fold(0) { hash, b -> hash * 31 + b } and
            3
}

/** Owned by one screen publication. All changes and draws run on the main thread. */
internal class MarkSheet(val sid: String, val publisher: String) {
    var mode by mutableStateOf(MarkMode.Watch)
        private set

    val visible = mutableStateListOf<VisibleMark>()
    val clicks = mutableStateListOf<VisibleMark>()

    fun clearView() {
        visible.clear()
        clicks.clear()
    }

    fun select(value: MarkMode) {
        mode = value
        if (value == MarkMode.Off) clearView()
    }

    fun expire(now: Long) {
        visible.removeAll { it.until <= now }
        clicks.removeAll { it.until <= now }
    }

    fun record(
        packet: MarkPacket,
        author: String,
        now: Long = SystemClock.elapsedRealtime(),
    ): Boolean {
        if (mode == MarkMode.Off || packet.track != sid) return false
        expire(now)
        when (val mark = packet.mark) {
            ShareMark.ClearAll -> {
                if (author != publisher) return false
                clearView()
            }
            ShareMark.ClearMine -> {
                visible.removeAll { it.author == author }
                clicks.removeAll { it.author == author }
            }
            is ShareMark.Undo ->
                visible.removeAll {
                    val line = it.packet.mark as? ShareMark.Line
                    it.author == author && line?.laser == false && it.packet.stroke == mark.id
                }
            else -> {
                val life =
                    when {
                        mark is ShareMark.Click -> 1400
                        mark is ShareMark.Line && mark.laser -> 1800
                        else -> 30_000
                    }
                if (visible.size == 1024) visible.removeAt(0)
                visible.add(VisibleMark(packet, author, now + life))
                if (mark is ShareMark.Click) {
                    if (clicks.size == 2048) clicks.removeAt(0)
                    clicks.add(VisibleMark(packet, author, now + 60_000))
                }
            }
        }
        return true
    }
}
