package chat.untethered.android

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

@Composable
internal fun PackThumbnail(chat: ChatModel, url: String, description: String?, modifier: Modifier) {
    key(chat.user, url) {
        val bitmap by produceState(chat.cachedAvatar(url)) {
            if (value == null) value = chat.avatar(url)
        }
        bitmap?.let { Image(it.asImageBitmap(), description, modifier) } ?: Spacer(modifier)
    }
}

private enum class PickerTab { Emoji, Stickers, Manage }

@Composable
private fun PickerTabs(tab: PickerTab?, enabled: Boolean, change: (PickerTab) -> Unit, close: () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        if (tab == null) {
            Text("Manage image packs", Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
        } else {
            Row(Modifier.weight(1f).horizontalScroll(rememberScrollState())) {
                for (option in PickerTab.entries) {
                    val active = option == tab
                    TextButton(
                        modifier = Modifier.semantics { selected = active },
                        enabled = enabled,
                        colors = if (active) ButtonDefaults.buttonColors(containerColor = Accent, contentColor = Color.White)
                            else ButtonDefaults.textButtonColors(),
                        onClick = { change(option) },
                    ) { Text(option.name) }
                }
            }
        }
        IconButton(enabled = enabled, onClick = close) { Icon(Icons.Default.Close, "Done") }
    }
}

@Composable
internal fun PackPicker(
    chat: ChatModel,
    room: Channel?,
    choose: ((PackImage) -> Unit)?,
    unicode: ((String) -> Unit)? = null,
    close: () -> Unit,
) {
    val service = chat.imagePacks ?: return
    val scope = rememberCoroutineScope()
    var packs by remember { mutableStateOf(emptyList<ImagePack>()) }
    var selected by remember { mutableStateOf<PackId?>(null) }
    var search by rememberSaveable { mutableStateOf("") }
    var tab by rememberSaveable { mutableStateOf(if (choose == null) PickerTab.Manage else PickerTab.Emoji) }
    val edit = tab == PickerTab.Manage
    val catalog = if (tab == PickerTab.Emoji && unicode != null) unicodeEmoji() else emptyList()
    val matchesUnicode = remember(catalog,search) { catalog.filter { it.matches(search.trim()) }.chunked(5) }
    var error by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var editing by remember { mutableStateOf<ImagePack?>(null) }
    var old by remember { mutableStateOf<PackImage?>(null) }
    var revision by remember { mutableIntStateOf(0) }
    var loaded by remember { mutableStateOf(false) }
    LaunchedEffect(room?.id, revision) {
        loaded = false
        try {
            packs = service.available(room, chat.places)
            loaded = true
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            error = "Couldn’t load the available image packs."
        }
    }
    val pack = editing
    if (pack != null) {
        PackImageEditor(chat, service, pack, old, { editing = null }) {
            editing = null
            revision++
        }
        return
    }
    fun sendSticker(image: PackImage) {
        if (room == null || busy) return
        busy = true
        error = ""
        scope.launch {
            try {
                service.sticker(room.id, image, chat.threadRoot, chat.draft.reply)
                close()
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                error = "Couldn’t send the sticker. Tap it to try again."
            } finally {
                busy = false
            }
        }
    }
    var preview by remember(tab, search, selected) { mutableStateOf<PackImage?>(null) }
    Dialog(onDismissRequest = { if (!busy) close() }) {
        Surface(shape = MaterialTheme.shapes.extraLarge, color = Side) {
            // Keep the tabs in place when packs arrive or the search narrows.
            Column(Modifier.fillMaxWidth().height(560.dp).padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp)) {
                // The preview takes over the controls, never the grid under the finger.
                Box {
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        PickerTabs(if (choose == null) null else tab, !busy, change = {
                            tab = it
                            selected = null
                            if (loaded) error = ""
                        }, close = close)
                        OutlinedTextField(search, { search = it; selected = null }, Modifier.fillMaxWidth(),
                            singleLine = true, label = { Text("Find shortcode") })
                        if (tab == PickerTab.Stickers)
                            Text("Tap to send · Hold and slide to preview",
                                style = MaterialTheme.typography.bodySmall, color = Muted)
                    }
                    preview?.let { StickerPreview(chat, it, Modifier.matchParentSize()) }
                }
                if (error.isNotBlank()) {
                    Text(error)
                    if (!loaded) ActionButton(onClick = { error = ""; revision++ }) { Text("Retry") }
                }
                if ((!loaded && error.isBlank()) || busy) LinearProgressIndicator(Modifier.fillMaxWidth())
                if (tab == PickerTab.Stickers) {
                    if (loaded) StickerGrid(chat, packs, search, selected, !busy,
                        select = { selected = it }, preview = { preview = it }, send = ::sendSticker)
                } else LazyColumn(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    for (p in packs) {
                        val matches = p.items.filter { it.code.contains(search, true) && (edit || it.emoji) }
                        if (matches.isEmpty() && (!edit || !p.editable)) continue
                        item {
                            ActionButton(active = selected == p.id, onClick = { selected = if (selected == p.id) null else p.id }) {
                                Text(p.name + if (p.id.key.isEmpty()) "" else " · ${p.id.key}")
                            }
                        }
                        if (selected != null && selected != p.id) continue
                        if (edit && p.editable) item {
                            ActionButton(onClick = { old = null; editing = p }) {
                                Text("Add image to ${p.name}")
                            }
                        }
                        items(matches) { image ->
                            ActionButton(enabled = !edit || p.editable, modifier = Modifier.fillMaxWidth(), onClick = {
                                if (edit) {
                                    old = image
                                    editing = p
                                } else {
                                    choose?.invoke(image)
                                    close()
                                }
                            }) {
                                PackThumbnail(chat, image.url, null, Modifier.size(32.dp))
                                Spacer(Modifier.width(10.dp))
                                Text(":${image.code}:", Modifier.weight(1f))
                            }
                        }
                    }
                    if (matchesUnicode.isNotEmpty()) item { Kicker("UNICODE EMOJI") }
                    items(matchesUnicode) { row ->
                        Row {
                            for (entry in row) {
                                TextButton(onClick = { unicode?.invoke(entry.glyph); close() },
                                    modifier = Modifier.weight(1f), contentPadding = PaddingValues(0.dp)) {
                                    Text(entry.glyph, Modifier.semantics { contentDescription = entry.name })
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun PackImageEditor(
    chat: ChatModel,
    service: ImagePacks,
    pack: ImagePack,
    old: PackImage?,
    close: () -> Unit,
    saved: () -> Unit,
) {
    var code by rememberSaveable { mutableStateOf(old?.code.orEmpty()) }
    var uri by remember { mutableStateOf<Uri?>(null) }
    var emoji by rememberSaveable { mutableStateOf(old?.emoji ?: true) }
    var sticker by rememberSaveable { mutableStateOf(old?.sticker ?: true) }
    var delete by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf("") }
    val scope = rememberCoroutineScope()
    val picker =
        rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri = it }
    fun submit(remove: Boolean) {
        if (busy) return
        busy = true
        scope.launch {
            try {
                service.edit(
                    pack,
                    old,
                    if (remove) null else code.trim(),
                    if (remove) null else uri,
                    emoji,
                    sticker,
                )
                saved()
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                error =
                    "Couldn’t save this image. Check permissions, the shortcode, and the 1 MiB image limit."
            } finally {
                busy = false
            }
        }
    }
    AlertDialog(
        onDismissRequest = { if (!busy) close() },
        title = { Text(if (delete) "Remove :${old?.code}:?" else pack.name) },
        text = {
            Column {
                if (!delete) {
                    old?.let { PackThumbnail(chat, it.url, it.code, Modifier.size(56.dp)) }
                    OutlinedTextField(
                        code,
                        { code = it },
                        singleLine = true,
                        label = { Text("Shortcode") },
                    )
                    ActionButton(
                        onClick = {
                            picker.launch(
                                arrayOf("image/png", "image/jpeg", "image/gif", "image/webp")
                            )
                        }
                    ) {
                        Text(if (uri == null) "Choose image" else "Change selected image")
                    }
                    Row {
                        Checkbox(emoji, { emoji = it })
                        Text("Emoji")
                        Checkbox(sticker, { sticker = it })
                        Text("Sticker")
                    }
                    if (old != null)
                        ActionButton(onClick = { delete = true }, destructive = true) { Text("Remove image") }
                }
                if (error.isNotBlank()) Text(error)
            }
        },
        confirmButton = {
            Button(
                enabled =
                    !busy &&
                        (delete ||
                            code.isNotBlank() &&
                                (old != null || uri != null) &&
                                (emoji || sticker)),
                onClick = { submit(delete) },
            ) {
                Text(if (delete) "Confirm removal" else "Save image")
            }
        },
        dismissButton = { ActionButton(enabled = !busy, onClick = close) { Text("Cancel") } },
    )
}
