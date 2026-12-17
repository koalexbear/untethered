package chat.untethered.android

import android.os.SystemClock
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogWindowProvider
import io.livekit.android.renderer.TextureViewRenderer
import io.livekit.android.room.Room
import io.livekit.android.room.track.VideoTrack
import kotlin.math.roundToInt
import kotlin.random.Random
import kotlinx.coroutines.delay

internal fun IntSize.markPoint(at: Offset): MarkPoint? {
    if (width <= 0 || height <= 0 || at.x !in 0f..width.toFloat() || at.y !in 0f..height.toFloat())
        return null
    return MarkPoint((at.x / width * 65535).roundToInt(), (at.y / height * 65535).roundToInt())
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun ShareViewer(
    call: AndroidCall,
    room: Room,
    sheet: MarkSheet,
    video: VideoTrack,
    label: String,
    closeLabel: String,
    close: () -> Unit,
) =
    key(sheet, video) {
        val author = room.localParticipant.identity?.value.orEmpty()
        var menu by remember { mutableStateOf(false) }
        var appearance by remember { mutableStateOf(false) }
        Dialog(onDismissRequest = close) {
            // Compose 1.7's usePlatformDefaultWidth=false measures the display
            // including system bars. Let WindowManager size this dialog to its
            // actual available space instead, including in landscape/split screen.
            val window = (LocalView.current.parent as DialogWindowProvider).window
            LaunchedEffect(window) { window.setLayout(MATCH_PARENT, MATCH_PARENT) }
            if (appearance) AppearanceDialog(call.markAppearance) { appearance = false }
            Surface(Modifier.fillMaxSize()) {
                Column(Modifier.safeDrawingPadding()) {
                    FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                        Box {
                            ActionButton(onClick = { menu = true }, active = sheet.mode != MarkMode.Watch) {
                                Text("Marks: ${sheet.mode.name}")
                            }
                            DropdownMenu(menu, { menu = false }) {
                                for (mode in MarkMode.entries) DropdownMenuItem(
                                    text = { Text(mode.name) },
                                    onClick = {
                                        sheet.select(mode)
                                        menu = false
                                    },
                                )
                                HorizontalDivider()
                                DropdownMenuItem(
                                    text = { Text("Appearance") },
                                    onClick = {
                                        menu = false
                                        appearance = true
                                    },
                                )
                                DropdownMenuItem(
                                    text = { Text("Clear my view") },
                                    onClick = {
                                        sheet.clearView()
                                        menu = false
                                    },
                                )
                                val stroke =
                                    sheet.visible
                                        .lastOrNull {
                                            it.author == author &&
                                                (it.packet.mark as? ShareMark.Line)?.laser ==
                                                    false &&
                                                it.packet.stroke != null
                                        }
                                        ?.packet
                                        ?.stroke
                                DropdownMenuItem(
                                    text = { Text("Undo stroke") },
                                    enabled = stroke != null,
                                    onClick = {
                                        stroke?.let { call.mark(sheet, ShareMark.Undo(it)) }
                                        menu = false
                                    },
                                )
                                DropdownMenuItem(
                                    text = { Text("Clear mine") },
                                    enabled = sheet.mode != MarkMode.Off,
                                    onClick = {
                                        call.mark(sheet, ShareMark.ClearMine)
                                        menu = false
                                    },
                                )
                                if (sheet.publisher == author)
                                    DropdownMenuItem(
                                        text = { Text("Clear all") },
                                        enabled = sheet.mode != MarkMode.Off,
                                        onClick = {
                                            call.mark(sheet, ShareMark.ClearAll)
                                            menu = false
                                        },
                                    )
                            }
                        }
                        if (sheet === call.watchedMarks) FloatingButton(call, sheet.sid)
                        ActionButton(onClick = close) { Text(closeLabel) }
                    }
                    if (call.controlError.isNotEmpty())
                        Text(call.controlError, Modifier.padding(horizontal = 12.dp))
                    Box(
                        Modifier.fillMaxWidth().weight(1f).background(Color.Black),
                        contentAlignment = Alignment.Center,
                    ) {
                        var source by remember { mutableStateOf(IntSize.Zero) }
                        // A fixed-size TextureView crops. Instead size the renderer
                        // and the input canvas together to the actual rotated frame.
                        val frame =
                            if (source.height > 0)
                                Modifier.aspectRatio(source.width.toFloat() / source.height)
                            else Modifier.fillMaxSize()
                        Box(frame.clipToBounds()) {
                            AndroidView(
                                factory = { context ->
                                    object : TextureViewRenderer(context) {
                                            override fun onFrameResolutionChanged(
                                                w: Int,
                                                h: Int,
                                                rotation: Int,
                                            ) {
                                                super.onFrameResolutionChanged(w, h, rotation)
                                                post {
                                                    source =
                                                        if (rotation % 180 == 0) IntSize(w, h)
                                                        else IntSize(h, w)
                                                }
                                            }
                                        }
                                        .also {
                                            room.initVideoRenderer(it)
                                            it.contentDescription = label
                                            video.addRenderer(it)
                                        }
                                },
                                modifier = Modifier.matchParentSize(),
                                onRelease = {
                                    video.removeRenderer(it)
                                    it.release()
                                },
                            )
                            if (source.height > 0 && sheet.mode != MarkMode.Off)
                                MarkCanvas(
                                    sheet,
                                    source,
                                    call.markAppearance,
                                    Modifier.matchParentSize(),
                                ) { mark, stroke ->
                                    call.mark(sheet, mark, stroke)
                                }
                        }
                    }
                }
            }
        }
    }

private val inks =
    listOf(Color(0xffffc21f), Color(0xff26e6ff), Color(0xffff5c9e), Color(0xffb3ff57))

@Composable
private fun MarkCanvas(
    sheet: MarkSheet,
    source: IntSize,
    appearance: MarkAppearance,
    modifier: Modifier,
    send: (ShareMark, ULong?) -> Unit,
) {
    val mode = sheet.mode
    val touch =
        if (mode == MarkMode.Watch) Modifier
        else
            Modifier.pointerInput(sheet, mode, source) {
                awaitEachGesture {
                    val down = awaitFirstDown()
                    val bounds = size
                    var last = bounds.markPoint(down.position) ?: return@awaitEachGesture
                    down.consume()
                    if (mode == MarkMode.Point) {
                        send(ShareMark.Click(last), null)
                        return@awaitEachGesture
                    }
                    val laser = mode == MarkMode.Laser
                    val stroke = if (laser) null else Random.nextLong().toULong()
                    send(ShareMark.Line(last, last, laser), stroke)
                    var sent = down.uptimeMillis
                    do {
                        val event = awaitPointerEvent()
                        val change =
                            event.changes.singleOrNull()?.takeIf {
                                it.id == down.id && !it.isConsumed
                            } ?: break
                        val next = bounds.markPoint(change.position) ?: break
                        change.consume()
                        if (size != bounds) break
                        if (next != last && (!change.pressed || change.uptimeMillis - sent >= 32)) {
                            send(ShareMark.Line(last, next, laser), stroke)
                            last = next
                            sent = change.uptimeMillis
                        }
                    } while (change.pressed)
                }
            }
    var now by remember { mutableLongStateOf(SystemClock.elapsedRealtime()) }
    val hasMarks = sheet.visible.isNotEmpty() || appearance.heat && sheet.clicks.isNotEmpty()
    LaunchedEffect(sheet, hasMarks) {
        while (
            hasMarks && (sheet.visible.isNotEmpty() || appearance.heat && sheet.clicks.isNotEmpty())
        ) {
            now = SystemClock.elapsedRealtime()
            sheet.expire(now)
            delay(if (sheet.visible.isEmpty()) 160 else 40)
        }
    }
    val heat =
        if (appearance.heat)
            remember(sheet, source, now / 160, appearance.history, sheet.clicks.toList()) {
                heatImage(source, sheet.clicks, now, appearance.history)
            }
        else null
    Canvas(modifier.then(touch)) {
        if (heat != null)
            drawImage(
                heat,
                dstSize = IntSize(size.width.roundToInt(), size.height.roundToInt()),
                alpha = appearance.opacity,
            )
        fun position(p: MarkPoint) = Offset(size.width * p.x / 65535, size.height * p.y / 65535)
        // Paint all outlines first, so adjoining round-capped pen segments
        // have a continuous coloured centre.
        for (outline in listOf(true, false)) for (entry in sheet.visible) {
            val alpha = appearance.opacity * ((entry.until - now) / 1400f).coerceIn(0f, 1f)
            val ink =
                if (outline) Color.Black.copy(alpha = alpha * .8f)
                else inks[entry.color].copy(alpha = alpha)
            val width = if (outline) 5.dp.toPx() else 3.dp.toPx()
            when (val mark = entry.packet.mark) {
                is ShareMark.Click -> {
                    if (!appearance.rings) continue
                    val age = 1f - ((entry.until - now) / 1400f).coerceIn(0f, 1f)
                    drawCircle(
                        ink,
                        (if (appearance.reduced) 10f else 7f + age * 12f).dp.toPx(),
                        position(mark.at),
                        style = Stroke(width),
                    )
                    if (!outline) drawCircle(ink, 2.dp.toPx(), position(mark.at))
                }
                is ShareMark.Line -> {
                    val a = position(mark.from)
                    val b = position(mark.to)
                    drawLine(ink, a, b, width, StrokeCap.Round)
                }
                else -> Unit
            }
        }
    }
}
