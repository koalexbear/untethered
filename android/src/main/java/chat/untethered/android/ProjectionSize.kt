package chat.untethered.android

import android.content.Context
import android.hardware.display.DisplayManager
import android.media.projection.MediaProjection
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.DisplayMetrics
import android.view.Display
import io.livekit.android.room.track.LocalVideoTrack
import io.livekit.android.room.track.VideoCaptureParameter
import kotlin.math.roundToInt
import livekit.org.webrtc.ScreenCapturerAndroid

/**
 * Rotation may be requested by Android or an app without an orientation sensor event. Resize the
 * existing projection; never obtain another consent token.
 */
internal class ProjectionSize(
    context: Context,
    private val capturer: ScreenCapturerAndroid,
    private val quality: VideoCaptureParameter,
) : DisplayManager.DisplayListener, MediaProjection.Callback(), AutoCloseable {
    private val displays = context.getSystemService(DisplayManager::class.java)
    private val projection = capturer.mediaProjection
    private var lastSize: Pair<Int, Int>? = null
    private var closed = false
    private var hasContentSize = false

    init {
        val main = Handler(Looper.getMainLooper())
        displays.registerDisplayListener(this, main)
        if (Build.VERSION.SDK_INT >= 34) projection?.registerCallback(this, main)
    }

    override fun onCapturedContentResize(width: Int, height: Int) {
        if (width <= 0 || height <= 0) return
        hasContentSize = true
        resize(width, height)
    }

    @Suppress("DEPRECATION")
    override fun onDisplayChanged(displayId: Int) {
        // A shared app can stay portrait or change size independently of its display.
        if (displayId != Display.DEFAULT_DISPLAY || hasContentSize) return
        val metrics = DisplayMetrics()
        displays.getDisplay(displayId)?.getRealMetrics(metrics)
        resize(metrics.widthPixels, metrics.heightPixels)
    }

    override fun onDisplayAdded(displayId: Int) = Unit

    override fun onDisplayRemoved(displayId: Int) = Unit

    private fun resize(width: Int, height: Int) {
        if (closed || width <= 0 || height <= 0) return
        val scale =
            if (quality.width == 0) 1.0
            else
                minOf(
                    1.0,
                    quality.width.toDouble() / maxOf(width, height),
                    quality.height.toDouble() / minOf(width, height),
                )
        val size =
            ((width * scale / 2).roundToInt().coerceAtLeast(1) * 2) to
                ((height * scale / 2).roundToInt().coerceAtLeast(1) * 2)
        if (size != lastSize) {
            try {
                capturer.changeCaptureFormat(size.first, size.second, quality.maxFps)
                lastSize = size
            } catch (_: RuntimeException) {
                // WebRTC throws RuntimeException when onStop has disposed its
                // capturer before Android dispatches a queued size notification.
                close()
            }
        }
    }

    override fun onStop() = close()

    override fun close() {
        if (closed) return
        closed = true
        displays.unregisterDisplayListener(this)
        if (Build.VERSION.SDK_INT >= 34) projection?.unregisterCallback(this)
    }

    companion object {
        fun follow(
            context: Context,
            track: LocalVideoTrack?,
            quality: ShareQuality,
        ): ProjectionSize? {
            val capturer = track?.capturer as? ScreenCapturerAndroid ?: return null
            return ProjectionSize(context, capturer, quality.preset.capture)
        }
    }
}
