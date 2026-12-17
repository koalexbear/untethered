package chat.untethered.android

import android.graphics.drawable.AnimatedImageDrawable
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

@Composable
internal fun ProfileArt(chat: ChatModel, user: String, avatar: String?, editable: Boolean) {
    val service = chat.profileAppearance ?: return
    val scope = rememberCoroutineScope()
    var profile by remember(user) { mutableStateOf<ExtraProfile?>(null) }
    var fields by remember(user) { mutableStateOf(emptySet<String>()) }
    var bio by rememberSaveable(user) { mutableStateOf("") }
    var accent by rememberSaveable(user) { mutableStateOf("") }
    var state by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var revision by remember { mutableIntStateOf(0) }
    LaunchedEffect(user, revision) {
        try {
            profile = service.profile(user)
            if (editable) {
                fields = service.fields()
                bio = profile?.bio.orEmpty()
                accent = profile?.accent.orEmpty()
            }
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            state = "Profile details unavailable."
        }
    }
    fun apply(job: suspend () -> Unit) {
        busy = true
        scope.launch {
            try {
                job()
                revision++
                state = "Saved."
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                state = "Couldn’t save the profile change."
            } finally {
                busy = false
            }
        }
    }
    val picker =
        rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
            if (uri != null) apply { service.save(ProfileAppearance.BANNER, null, uri) }
        }
    profile?.banner?.let {
        PackThumbnail(chat, it, "Profile banner", Modifier.fillMaxWidth().height(80.dp))
    }
    profile?.accent?.let {
        Box(
            Modifier.fillMaxWidth()
                .height(4.dp)
                .background(Color(android.graphics.Color.parseColor(it)))
        )
    }
    if (avatar != null) {
        val image by
            produceState<AnimatedImageDrawable?>(null, avatar) {
                try {
                    value = service.smallImage(avatar, 160) as? AnimatedImageDrawable
                } catch (e: CancellationException) {
                    throw e
                } catch (_: Exception) {}
            }
        image?.let { PlayAnimation(it, Modifier.size(64.dp)) }
            ?: PackThumbnail(chat, avatar, "Profile picture", Modifier.size(64.dp))
    }
    if (editable && ProfileAppearance.BIO in fields) {
        OutlinedTextField(bio, { bio = it }, label = { Text("About me") }, maxLines = 4)
        ActionButton(
            enabled = !busy && bio.codePointCount(0, bio.length) <= 190,
            onClick = { apply { service.save(ProfileAppearance.BIO, bio) } },
        ) {
            Text("Save bio")
        }
    } else profile?.bio?.takeIf(String::isNotBlank)?.let { Text(it) }
    if (editable && ProfileAppearance.ACCENT in fields) {
        OutlinedTextField(
            accent,
            { accent = it },
            label = { Text("Accent (#RRGGBB)") },
            singleLine = true,
        )
        ActionButton(
            enabled = !busy && (accent.isBlank() || ProfileAppearance.color.matches(accent)),
            onClick = { apply { service.save(ProfileAppearance.ACCENT, accent) } },
        ) {
            Text("Save accent")
        }
    }
    if (editable && ProfileAppearance.BANNER in fields) {
        ActionButton(enabled = !busy, onClick = { picker.launch(arrayOf("image/*")) }) {
            Text("Choose profile banner")
        }
        if (profile?.banner != null)
            ActionButton(
                destructive = true,
                enabled = !busy,
                onClick = { apply { service.save(ProfileAppearance.BANNER, null) } },
            ) {
                Text("Remove profile banner")
            }
    }
    if (state.isNotBlank()) Text(state)
}

@Composable
internal fun SpaceArt(chat: ChatModel, space: Channel, close: () -> Unit) {
    val service = chat.profileAppearance ?: return
    val scope = rememberCoroutineScope()
    var roles by remember { mutableStateOf(emptyList<RoleAppearance>()) }
    var banner by remember { mutableStateOf<String?>(null) }
    var allowBanner by remember { mutableStateOf(false) }
    var allowRoles by remember { mutableStateOf(false) }
    var level by rememberSaveable { mutableStateOf("") }
    var name by rememberSaveable { mutableStateOf("") }
    var color by rememberSaveable { mutableStateOf("#99aab5") }
    var revision by remember { mutableIntStateOf(0) }
    var note by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    LaunchedEffect(space.id, revision) {
        try {
            roles = service.roles(space.id)
            banner = service.banner(space.id)
            allowBanner = service.canSet(space.id, ProfileAppearance.BANNER)
            allowRoles = service.canSet(space.id, ProfileAppearance.ROLES)
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            note = "Couldn’t load space appearance."
        }
    }
    fun apply(job: suspend () -> Unit) {
        busy = true
        scope.launch {
            try {
                job()
                revision++
                note = "Saved."
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                note = "Couldn’t save space appearance."
            } finally {
                busy = false
            }
        }
    }
    val picker =
        rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
            if (uri != null) apply { service.setBanner(space.id, uri) }
        }
    AlertDialog(
        onDismissRequest = close,
        title = { Text("Space appearance") },
        text = {
            LazyColumn(Modifier.heightIn(max = 480.dp)) {
                item {
                    banner?.let {
                        PackThumbnail(
                            chat,
                            it,
                            "Space banner",
                            Modifier.fillMaxWidth().height(80.dp),
                        )
                    }
                    if (allowBanner)
                        ActionButton(
                            enabled = !busy,
                            onClick = { picker.launch(arrayOf("image/*")) },
                        ) {
                            Text("Choose space banner")
                        }
                    if (allowBanner && banner != null)
                        ActionButton(
                            destructive = true,
                            enabled = !busy,
                            onClick = { apply { service.setBanner(space.id, null) } },
                        ) {
                            Text("Remove banner")
                        }
                    Kicker("CUSTOM ROLE COLORS")
                }
                items(roles.size) { i ->
                    val role = roles[i]
                    ActionButton(
                        enabled = allowRoles,
                        onClick = {
                            level = role.level.toString()
                            name = role.name
                            color = role.color
                        },
                    ) {
                        Text(
                            "${role.name} · ${role.level}",
                            color = Color(android.graphics.Color.parseColor(role.color)),
                        )
                    }
                }
                if (allowRoles)
                    item {
                        OutlinedTextField(
                            level,
                            { level = it },
                            label = { Text("Power level (1–99, except 50)") },
                            singleLine = true,
                        )
                        OutlinedTextField(
                            name,
                            { name = it },
                            label = { Text("Role name") },
                            singleLine = true,
                        )
                        OutlinedTextField(
                            color,
                            { color = it },
                            label = { Text("Role color (#RRGGBB)") },
                            singleLine = true,
                        )
                        val n = level.toLongOrNull()
                        ActionButton(
                            enabled =
                                !busy &&
                                    n != null &&
                                    n in 1..99 &&
                                    n != 50L &&
                                    name.trim().length in 1..32 &&
                                    ProfileAppearance.color.matches(color),
                            onClick = {
                                apply { service.saveRole(space.id, checkNotNull(n), name, color) }
                            },
                        ) {
                            Text("Save role appearance")
                        }
                    }
                if (note.isNotBlank()) item { Text(note) }
            }
        },
        confirmButton = { ActionButton(enabled = !busy, onClick = close) { Text("Done") } },
    )
}
