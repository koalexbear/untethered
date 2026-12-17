package chat.untethered.android

import android.graphics.drawable.AnimatedImageDrawable
import android.net.Uri
import android.widget.ImageView
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.findViewTreeLifecycleOwner
import androidx.media3.common.*
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.ui.PlayerView
import kotlinx.coroutines.*

@Composable internal fun AnimatedPicture(reader: MediaReader, media: ReceivedMedia) {
    var drawable by remember(media) { mutableStateOf<AnimatedImageDrawable?>(null) }
    LaunchedEffect(reader, media) {
        try { reader.animation(media) { image ->
            withContext(Dispatchers.Main) { drawable = image }
            awaitCancellation()
        } } catch (e: CancellationException) { throw e } catch (_: Exception) { /* Static thumbnail remains. */ }
    }
    drawable?.let { PlayAnimation(it,Modifier.fillMaxSize()) }
}

@Composable internal fun PlayAnimation(animation: AnimatedImageDrawable, modifier: Modifier) {
    val owner = LocalView.current.findViewTreeLifecycleOwner()
    AndroidView(factory = { ImageView(it).apply { scaleType = ImageView.ScaleType.FIT_CENTER } },
        modifier = modifier, update = { it.setImageDrawable(animation) })
    DisposableEffect(owner, animation) {
        val observer = LifecycleEventObserver { _, e ->
            if (e == Lifecycle.Event.ON_STOP) animation.stop()
            else if (e == Lifecycle.Event.ON_START) animation.start()
        }
        owner?.lifecycle?.addObserver(observer)
        if (owner?.lifecycle?.currentState?.isAtLeast(Lifecycle.State.STARTED) != false) animation.start()
        onDispose { animation.stop(); owner?.lifecycle?.removeObserver(observer) }
    }
}

@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
@Composable internal fun MediaPlayback(reader: MediaReader, media: ReceivedMedia) {
    val context = LocalContext.current
    val owner = LocalView.current.findViewTreeLifecycleOwner()
    var error by remember(media) { mutableStateOf(false) }
    var attempt by remember { mutableIntStateOf(0) }
    val player = remember(media, attempt) { ExoPlayer.Builder(context).build().apply {
        setAudioAttributes(AudioAttributes.DEFAULT, true)
        setHandleAudioBecomingNoisy(true)
    } }
    DisposableEffect(player, owner) {
        val observer = LifecycleEventObserver { _, e -> if (e == Lifecycle.Event.ON_STOP) player.pause() }
        player.addListener(object : Player.Listener {
            override fun onPlayerError(e: PlaybackException) { error = true }
        })
        owner?.lifecycle?.addObserver(observer)
        onDispose { owner?.lifecycle?.removeObserver(observer); player.release() }
    }
    LaunchedEffect(reader, media, attempt) {
        error = false
        try {
            reader.play(media) { file ->
                withContext(Dispatchers.Main) {
                    player.setMediaItem(MediaItem.fromUri(Uri.fromFile(file)))
                    player.prepare()
                    player.playWhenReady = owner?.lifecycle?.currentState?.isAtLeast(Lifecycle.State.STARTED) != false
                }
                awaitCancellation()
            }
        } catch (e: CancellationException) { throw e } catch (_: Exception) { error = true }
    }
    Column {
        val waveColor = BrandText
        if (media.waveform.isNotEmpty()) Canvas(Modifier.fillMaxWidth().height(36.dp)) {
            val w = size.width / media.waveform.size
            media.waveform.forEachIndexed { i, amplitude ->
                val h = (amplitude.coerceIn(0f,1f) * size.height / 2f).coerceAtLeast(1f)
                drawLine(waveColor, Offset((i + .5f) * w, center.y - h), Offset((i + .5f) * w, center.y + h), w * .65f)
            }
        }
        if (error) ActionButton(onClick = { attempt++ }) { Text("Retry playback") }
        else AndroidView(factory = { PlayerView(it).apply { useController = true; controllerShowTimeoutMs = 0 } },
            update = { it.player = player },
            modifier = Modifier.fillMaxWidth().height(if (media.mime?.startsWith("video/") == true) 190.dp else 80.dp))
    }
}
