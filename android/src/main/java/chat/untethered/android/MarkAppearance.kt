package chat.untethered.android

import android.content.Context
import android.graphics.Bitmap
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.unit.IntSize
import kotlin.math.*

internal class MarkAppearance(context: Context) {
    private val prefs = context.getSharedPreferences("screen-mark-appearance", Context.MODE_PRIVATE)
    var heat by mutableStateOf(prefs.getBoolean("heat", false))
        private set

    var rings by mutableStateOf(prefs.getBoolean("rings", true))
        private set

    var reduced by mutableStateOf(prefs.getBoolean("reduced", false))
        private set

    var history by mutableIntStateOf(prefs.getInt("history", 30))
        private set

    var opacity by mutableFloatStateOf(prefs.getFloat("opacity", .85f).coerceIn(.2f, 1f))
        private set

    fun heat(on: Boolean) {
        heat = on
        prefs.edit().putBoolean("heat", on).apply()
    }

    fun rings(on: Boolean) {
        rings = on
        prefs.edit().putBoolean("rings", on).apply()
    }

    fun reduced(on: Boolean) {
        reduced = on
        prefs.edit().putBoolean("reduced", on).apply()
    }

    fun history(seconds: Int) {
        history = seconds
        prefs.edit().putInt("history", seconds).apply()
    }

    fun opacity(v: Float) {
        opacity = v
        prefs.edit().putFloat("opacity", v).apply()
    }
}

@Composable
internal fun AppearanceDialog(a: MarkAppearance, close: () -> Unit) {
    AlertDialog(
        onDismissRequest = close,
        title = { Text("Annotation appearance") },
        text = {
            Column {
                Row {
                    Checkbox(a.heat, a::heat)
                    Text("Show recent click density")
                }
                Row {
                    for (s in listOf(10, 30, 60)) ActionButton(onClick = { a.history(s) }, active = a.history == s) {
                        Text((if (a.history == s) "✓ " else "") + "${s}s")
                    }
                }
                Row {
                    Checkbox(a.rings, a::rings)
                    Text("Show point rings")
                }
                Row {
                    Checkbox(a.reduced, a::reduced)
                    Text("Reduce motion")
                }
                Text("Opacity: ${(a.opacity*100).roundToInt()}%")
                Slider(a.opacity, a::opacity, valueRange = .2f..1f)
            }
        },
        confirmButton = { ActionButton(onClick = close) { Text("Done") } },
    )
}

/**
 * Add impulses to a small image-space grid, then blur the combined field. The colour scale stays
 * fixed so the last point cools even in isolation.
 */
internal fun heatImage(
    size: IntSize,
    clicks: List<VisibleMark>,
    now: Long,
    seconds: Int,
): androidx.compose.ui.graphics.ImageBitmap? {
    val scale = 144f / max(size.width, size.height)
    val w = (size.width * scale).roundToInt().coerceAtLeast(1)
    val h = (size.height * scale).roundToInt().coerceAtLeast(1)
    val field = FloatArray(w * h)
    var any = false
    for (entry in clicks) {
        val age = (now - (entry.until - 60_000)).coerceAtLeast(0)
        if (age >= seconds * 1000L) continue
        val p = (entry.packet.mark as ShareMark.Click).at
        field[((h - 1) * p.y / 65535) * w + (w - 1) * p.x / 65535] += 1f - age / (seconds * 1000f)
        any = true
    }
    if (!any) return null
    val density = FloatArray(field.size)
    for (i in field.indices) if (field[i] > 0) {
        val cx = i % w
        val cy = i / w
        for (y in max(0, cy - 7)..min(h - 1, cy + 7)) for (x in
            max(0, cx - 7)..min(w - 1, cx + 7)) {
            val r2 = (x - cx) * (x - cx) + (y - cy) * (y - cy)
            if (r2 < 49) density[y * w + x] += field[i] * (1 - r2 / 49f).pow(2)
        }
    }
    val pixels =
        IntArray(field.size) { i ->
            val d = density[i]
            android.graphics.Color.argb(
                (185 * min(1f, d)).toInt(),
                255,
                (215 / (1 + d)).toInt(),
                16,
            )
        }
    return Bitmap.createBitmap(pixels, w, h, Bitmap.Config.ARGB_8888).asImageBitmap()
}
