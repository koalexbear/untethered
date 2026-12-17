package chat.untethered.android

import android.content.ClipData
import android.content.Intent
import android.graphics.Bitmap
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

@Composable internal fun MediaCard(media: ReceivedMedia, reader: MediaReader, playing: Boolean, play: () -> Unit, open: () -> Unit) {
    if (!media.image) {
        if (media.playable) {
            if (playing) MediaPlayback(reader, media)
            else Column {
                if (media.thumbnail != null) Box(Modifier.fillMaxWidth().height(130.dp).clickable(onClick = play), contentAlignment = Alignment.Center) {
                    MediaPicture(reader, media, full = false)
                }
                ActionButton(onClick = play) { Text("Play ${media.name}") }
            }
        }
        Row(Modifier.clip(RoundedCornerShape(8.dp)).background(Side).clickable(onClick = open)
            .padding(horizontal = 12.dp, vertical = 9.dp), horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically) {
            Kicker("FILE", BrandText)
            Text(media.name, color = Strong, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
        return
    }
    val ratio = if (media.width != null && media.height != null && media.height > 0u)
        (media.width.toFloat() / media.height.toFloat()).coerceIn(.75f, 2.4f) else 1.5f
    Box(Modifier.widthIn(max = 280.dp).fillMaxWidth().aspectRatio(ratio)
        .clip(RoundedCornerShape(8.dp)).background(Side).clickable(onClick = open)
        .semantics { contentDescription = "Open image ${media.name}" }, contentAlignment = Alignment.Center) {
        MediaPicture(reader, media, full = false)
        if (media.animated) AnimatedPicture(reader, media)
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable internal fun GalleryTile(chat: ChatModel, line: ChatLine, selected: Boolean, open: () -> Unit, actions: () -> Unit, modifier: Modifier) {
    val media = line.media ?: return
    val reader = chat.mediaReader ?: return
    Box(modifier.aspectRatio(1f).clip(RoundedCornerShape(6.dp)).background(Side)
        .then(if (selected) Modifier.border(3.dp,BrandText) else Modifier)
        .combinedClickable(onClickLabel = "Open ${media.name}", onClick=open,onLongClickLabel="Message actions",onLongClick=actions),
        contentAlignment=Alignment.Center) {
        MediaPicture(reader,media,false)
        if (media.animated) AnimatedPicture(reader,media)
    }
}

@Composable private fun MediaPicture(reader: MediaReader, media: ReceivedMedia, full: Boolean) {
    var bitmap by remember(reader, media) { mutableStateOf<Bitmap?>(if (full) null else reader.cached(media)) }
    var failed by remember(reader, media) { mutableStateOf(false) }
    var attempt by remember { mutableIntStateOf(0) }
    LaunchedEffect(reader, media, attempt) {
        if (bitmap == null) {
            failed = false
            try { bitmap = reader.picture(media, full) }
            catch (e: CancellationException) { throw e }
            catch (_: Exception) { failed = true }
        }
    }
    val image = bitmap
    when {
        image != null && full -> ZoomImage(image, media.name)
        image != null -> Image(image.asImageBitmap(), media.name, Modifier.fillMaxSize(), contentScale = ContentScale.Fit)
        failed -> ActionButton(onClick = { attempt++ }) { Text(if (full) "Retry image" else "Retry preview") }
        else -> Text("Loading image…", color = Muted)
    }
}

@Composable private fun ZoomImage(bitmap: Bitmap, name: String) {
    var zoom by remember(bitmap) { mutableFloatStateOf(1f) }
    var pan by remember(bitmap) { mutableStateOf(Offset.Zero) }
    Box(Modifier.fillMaxSize().clipToBounds().pointerInput(bitmap) {
        detectTransformGestures { centroid, drag, factor, _ ->
            val next = (zoom * factor).coerceIn(1f, 8f)
            val fit = minOf(size.width.toFloat() / bitmap.width, size.height.toFloat() / bitmap.height)
            val maxX = ((bitmap.width * fit * next - size.width) / 2).coerceAtLeast(0f)
            val maxY = ((bitmap.height * fit * next - size.height) / 2).coerceAtLeast(0f)
            val pivot = centroid - Offset(size.width / 2f, size.height / 2f)
            val target = pivot + (pan - pivot) * (next / zoom) + drag
            pan = Offset(target.x.coerceIn(-maxX, maxX), target.y.coerceIn(-maxY, maxY))
            zoom = next
        }
    }) {
        Image(bitmap.asImageBitmap(), name, Modifier.fillMaxSize().graphicsLayer {
            scaleX = zoom; scaleY = zoom; translationX = pan.x; translationY = pan.y
        }, contentScale = ContentScale.Fit)
    }
}

@Composable internal fun MediaViewer(reader: MediaReader, media: ReceivedMedia, previous: (() -> Unit)?, next: (() -> Unit)?, close: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var working by remember { mutableStateOf(false) }
    var status by remember { mutableStateOf("") }
    fun transfer(error: String, work: suspend () -> Unit) {
        if (working) return
        working = true
        status = "Preparing original…"
        scope.launch {
            try { work() }
            catch (e: CancellationException) { throw e }
            catch (_: Exception) { status = error }
            finally { working = false }
        }
    }
    val save = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument(media.contentType)) { uri ->
        if (uri != null) transfer("Couldn’t save the original. Try again.") {
            reader.save(media, uri)
            status = "Original saved."
        }
    }
    Dialog(onDismissRequest = close, properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        Column(Modifier.fillMaxSize().background(Rail).safeDrawingPadding()) {
            Row(Modifier.fillMaxWidth().padding(8.dp), verticalAlignment = Alignment.CenterVertically) {
                ActionButton(onClick = close) { Text("Back") }
                Text(media.name, Modifier.weight(1f), color = Strong, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
            Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(enabled = !working, onClick = { save.launch(media.safeName) }) { Text("Save original") }
                ActionButton(enabled = !working, onClick = {
                    transfer("Couldn’t share the original. Try again.") {
                        val uri = reader.share(media)
                        val intent = Intent(Intent.ACTION_SEND).setType(media.contentType)
                            .putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                        intent.clipData = ClipData.newRawUri("Attachment", uri)
                        context.startActivity(Intent.createChooser(intent, null))
                        status = ""
                    }
                }) { Text("Share") }
            }
            if (status.isNotEmpty()) Text(status, Modifier.padding(horizontal = 16.dp), color = Muted)
            if (previous != null || next != null) Row {
                ActionButton(enabled = previous != null, onClick = { previous?.invoke() }) { Text("Previous") }
                ActionButton(enabled = next != null, onClick = { next?.invoke() }) { Text("Next") }
            }
            Box(Modifier.fillMaxWidth().weight(1f), contentAlignment = Alignment.Center) {
                if (media.image) MediaPicture(reader, media, full = true)
                else if (media.playable) MediaPlayback(reader, media)
                else Column(Modifier.padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    Kicker("ATTACHMENT", BrandText)
                    Text(media.name, color = Strong)
                    Text(media.contentType, color = Muted)
                }
            }
        }
    }
}
