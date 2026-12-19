package chat.untethered.android

import android.app.PictureInPictureParams
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.os.Bundle
import android.util.Rational
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext

@Composable
internal fun FloatingButton(call: AndroidCall, target: String) {
    val context = LocalContext.current
    if (context.packageManager.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE))
        ActionButton(
            onClick = {
                call.floating(target)
                context.startActivity(
                    Intent(context, FloatingVideo::class.java)
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                        .putExtra("call", call.token)
                        .putExtra("target", target)
                )
            }
        ) {
            Text("Picture in picture")
        }
}

class FloatingVideo : ComponentActivity() {
    private val app
        get() = application as Untethered

    private val target
        get() = intent.getStringExtra("target")

    private var requested = false
    private var small by mutableStateOf(false)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            val call =
                app.ongoingCall?.takeIf {
                    it.token == intent.getStringExtra("call") && it.floating == target
                }
            val screen = call?.screens?.find { it.sid == target }
            val person = call?.people?.find { it.identity == target }
            val room = screen?.room ?: person?.room
            val track = screen?.video ?: person?.camera
            if (room != null && track != null && call?.live == true) {
                val publication =
                    room.remoteParticipants.values.firstNotNullOfOrNull { peer ->
                        peer.trackPublications.values.find { it.track === track }
                    }
                val dimensions = publication?.dimensions
                val ratio =
                    dimensions
                        ?.takeIf { it.width > 0 && it.height > 0 }
                        ?.let { it.width.toFloat() / it.height } ?: 16f / 9
                SideEffect {
                    val allowed = ratio.coerceIn(1f / 2.39f, 2.39f)
                    setPictureInPictureParams(
                        PictureInPictureParams.Builder()
                            .setAspectRatio(Rational((allowed * 1000).toInt(), 1000))
                            .build()
                    )
                }
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    CallVideo(room, track, "Call video", modifier = Modifier.aspectRatio(ratio))
                    if (!small)
                        ActionButton(
                            onClick = {
                                startActivity(Intent(this@FloatingVideo, MainActivity::class.java))
                                finishAndRemoveTask()
                            },
                            modifier = Modifier.align(Alignment.TopStart),
                        ) {
                            Text("Return to call")
                        }
                }
            } else LaunchedEffect(Unit) { finishAndRemoveTask() }
        }
    }

    override fun onPostResume() {
        super.onPostResume()
        if (!requested) {
            requested = true
            if (
                !runCatching { enterPictureInPictureMode(PictureInPictureParams.Builder().build()) }
                    .getOrDefault(false)
            )
                finish()
        }
    }

    override fun onPictureInPictureModeChanged(
        inPictureInPictureMode: Boolean,
        newConfig: Configuration,
    ) {
        super.onPictureInPictureModeChanged(inPictureInPictureMode, newConfig)
        small = inPictureInPictureMode
    }

    override fun onStop() {
        super.onStop()
        if (!isChangingConfigurations) finishAndRemoveTask()
    }

    override fun onDestroy() {
        app.ongoingCall
            ?.takeIf { it.token == intent.getStringExtra("call") && it.floating == target }
            ?.let {
                it.floating(null)
                if (it.watching == target) it.watch(null)
            }
        super.onDestroy()
    }
}
