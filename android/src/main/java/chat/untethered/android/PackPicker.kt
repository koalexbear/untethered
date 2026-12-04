package chat.untethered.android

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

@Composable
internal fun PackThumbnail(chat: ChatModel, url: String, description: String?, modifier: Modifier) {
    val bitmap by
        produceState(chat.cachedAvatar(url), chat.user, url) {
            value = chat.cachedAvatar(url) ?: chat.avatar(url)
        }
    bitmap?.let { Image(it.asImageBitmap(), description, modifier) } ?: Spacer(modifier)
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
    var edit by rememberSaveable { mutableStateOf(choose == null) }
    var stickers by rememberSaveable { mutableStateOf(false) }
    val catalog = if (!edit && !stickers && unicode != null) unicodeEmoji() else emptyList()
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
    AlertDialog(
        onDismissRequest = { if (!busy) close() },
        title = { Text(if (edit) "Manage image packs" else "Emoji and stickers") },
        text = {
            LazyColumn(
                Modifier.heightIn(max = 500.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                if (choose != null)
                    item {
                        Row {
                            for (tab in listOf("Emoji", "Stickers", "Manage")) TextButton(
                                enabled = !busy,
                                onClick = {
                                    edit = tab == "Manage"
                                    stickers = tab == "Stickers"
                                    selected = null
                                },
                            ) {
                                Text(tab)
                            }
                        }
                    }
                if (error.isNotBlank())
                    item {
                        Text(error)
                        TextButton(
                            onClick = {
                                error = ""
                                revision++
                            }
                        ) {
                            Text("Retry")
                        }
                    }
                if (!loaded && error.isBlank()) item { LinearProgressIndicator() }
                item {
                    OutlinedTextField(
                        search,
                        { search = it },
                        singleLine = true,
                        label = { Text("Find shortcode") },
                    )
                }
                for (p in packs) {
                    val matches =
                        p.items.filter {
                            it.code.contains(search, true) &&
                                (edit || if (stickers) it.sticker else it.emoji)
                        }
                    if (matches.isEmpty() && (!edit || !p.editable)) continue
                    item {
                        TextButton(onClick = { selected = if (selected == p.id) null else p.id }) {
                            Text(p.name + if (p.id.key.isEmpty()) "" else " · ${p.id.key}")
                        }
                    }
                    if (selected != null && selected != p.id) continue
                    if (edit && p.editable)
                        item {
                            TextButton(
                                onClick = {
                                    old = null
                                    editing = p
                                }
                            ) {
                                Text("Add image to ${p.name}")
                            }
                        }
                    items(matches) { image ->
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            PackThumbnail(chat, image.url, null, Modifier.size(36.dp))
                            TextButton(
                                enabled = !busy && (!edit || p.editable),
                                onClick = {
                                    if (edit) {
                                        old = image
                                        editing = p
                                    } else if (stickers && room != null) {
                                        busy = true
                                        scope.launch {
                                            try {
                                                service.sticker(
                                                    room.id,
                                                    image,
                                                    chat.threadRoot,
                                                    chat.draft.reply,
                                                )
                                                close()
                                            } catch (e: CancellationException) {
                                                throw e
                                            } catch (_: Exception) {
                                                error = "Couldn’t send the sticker."
                                            } finally {
                                                busy = false
                                            }
                                        }
                                    } else {
                                        choose?.invoke(image)
                                        close()
                                    }
                                },
                            ) {
                                Text(":${image.code}:")
                            }
                        }
                    }
                }
                if (matchesUnicode.isNotEmpty()) item { Kicker("UNICODE EMOJI") }
                items(matchesUnicode) { row ->
                    Row { row.forEach { entry ->
                        TextButton(onClick = { unicode?.invoke(entry.glyph); close() }, modifier = Modifier.weight(1f),
                            contentPadding = PaddingValues(0.dp)) { Text(entry.glyph, modifier = Modifier.semantics { contentDescription = entry.name }) }
                    } }
                }
            }
        },
        confirmButton = { TextButton(enabled = !busy, onClick = close) { Text("Done") } },
    )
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
                    TextButton(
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
                        TextButton(onClick = { delete = true }) { Text("Remove image") }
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
        dismissButton = { TextButton(enabled = !busy, onClick = close) { Text("Cancel") } },
    )
}
