package chat.untethered.android

import android.graphics.drawable.AnimatedImageDrawable
import android.graphics.drawable.BitmapDrawable
import android.graphics.drawable.Drawable
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitLongPressOrCancellation
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.grid.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.round
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay

private data class StickerCell(val pack: ImagePack, val image: PackImage? = null)

@Composable
internal fun StickerGrid(
    chat: ChatModel,
    packs: List<ImagePack>,
    search: String,
    selected: PackId?,
    enabled: Boolean,
    select: (PackId?) -> Unit,
    preview: (PackImage?) -> Unit,
    send: (PackImage) -> Unit,
) {
    val cells = remember(packs, search, selected) {
        buildList {
            for (pack in packs) {
                val matches = pack.items.filter { it.sticker && it.code.contains(search.trim(), true) }
                if (matches.isEmpty()) continue
                add(StickerCell(pack))
                if (selected == null || selected == pack.id)
                    for (image in matches) add(StickerCell(pack, image))
            }
        }
    }
    if (cells.isEmpty()) {
        Text(if (search.isBlank()) "No stickers yet. Add one in Manage." else "No matching stickers.", color = Muted)
        return
    }
    val grid = rememberLazyGridState()
    val haptics = LocalHapticFeedback.current
    var held by remember { mutableStateOf<StickerCell?>(null) }
    fun hit(position: Offset): StickerCell? {
        val point = position.round()
        val layout = grid.layoutInfo
        if (!IntRect(IntOffset.Zero, layout.viewportSize).contains(point)) return null
        val item = layout.visibleItemsInfo.firstOrNull {
            IntRect(it.offset, it.size).contains(point)
        } ?: return null
        return cells.getOrNull(item.index)?.takeIf { it.image != null }
    }
    LazyVerticalGrid(
        columns = GridCells.Adaptive(68.dp),
        state = grid,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
        modifier = Modifier.pointerInput(cells, enabled) {
            if (!enabled) return@pointerInput
            awaitEachGesture {
                // Leave short taps to clickable and early drags to the scrolling grid.
                val down = awaitFirstDown(requireUnconsumed = false)
                val start = hit(down.position) ?: return@awaitEachGesture
                val press = awaitLongPressOrCancellation(down.id) ?: return@awaitEachGesture
                try {
                    haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                    held = start
                    preview(start.image)
                    while (true) {
                        // Consume even a stationary release before the tile can send.
                        val event = awaitPointerEvent(PointerEventPass.Initial)
                        event.changes.forEach { it.consume() }
                        val finger = event.changes.singleOrNull { it.id == press.id && it.pressed } ?: break
                        val next = hit(finger.position) ?: continue
                        if (next != held) {
                            held = next
                            preview(next.image)
                        }
                    }
                } finally {
                    held = null
                    preview(null)
                }
            }
        },
    ) {
        items(cells, span = { GridItemSpan(if (it.image == null) maxLineSpan else 1) }) { cell ->
            val image = cell.image
            if (image == null) {
                val pack = cell.pack
                ActionButton(onClick = { select(if (selected == pack.id) null else pack.id) },
                    enabled = enabled, active = selected == pack.id) {
                    Text(pack.name + if (pack.id.key.isEmpty()) "" else " · ${pack.id.key}")
                }
            } else {
                Column(
                    Modifier.clip(MaterialTheme.shapes.medium)
                        .background(if (cell == held) Accent else Chat)
                        .clickable(enabled, onClickLabel = "Send sticker", role = Role.Button) { send(image) }
                        .padding(4.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    PackThumbnail(chat, image.url, null, Modifier.fillMaxWidth().aspectRatio(1f))
                    Text(":${image.code}:", color = if (cell == held) Color.White else Normal,
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                        style = MaterialTheme.typography.labelSmall)
                }
            }
        }
    }
}

@Composable
internal fun StickerPreview(chat: ChatModel, image: PackImage, modifier: Modifier) {
    key(chat.user, image.url) {
        val original by produceState<Drawable?>(null) {
            try {
                // Show the cached thumbnail immediately. Skip original downloads for tiles crossed in passing.
                delay(100)
                value = chat.profileAppearance?.smallImage(image.url, 480)
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                // Keep the grid thumbnail if the original is unavailable.
            }
        }
        Column(modifier.background(Side), horizontalAlignment = Alignment.CenterHorizontally) {
            val picture = Modifier.weight(1f).fillMaxWidth()
            when (val drawable = original) {
                is AnimatedImageDrawable -> PlayAnimation(drawable, picture)
                is BitmapDrawable -> Image(drawable.bitmap.asImageBitmap(), null, picture)
                else -> PackThumbnail(chat, image.url, null, picture)
            }
            Text(":${image.code}:", maxLines = 1, overflow = TextOverflow.Ellipsis,
                style = MaterialTheme.typography.titleSmall)
        }
    }
}
