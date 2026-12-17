package chat.untethered.android

import android.content.Intent
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ExitToApp
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.matrix.rustcomponents.sdk.*
import kotlin.math.roundToInt

@Composable private fun SettingSwitch(label: String, on: Boolean, change: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).toggleable(on, role = Role.Switch, onValueChange = change),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Text(label, Modifier.weight(1f)); Switch(on, null)
    }
}

@Composable internal fun SpacePreferences(chat: ChatModel, settings: Preferences, space: Channel, sections: List<SpaceSection>, close: () -> Unit) {
    var art by rememberSaveable { mutableStateOf(false) }
    if(art){SpaceArt(chat,space){art=false};return}
    var manage by rememberSaveable { mutableStateOf(false) }
    if (manage) { RoomAdministration(chat,space) { manage=false }; return }
    var name by rememberSaveable { mutableStateOf("") }
    var mode by remember { mutableStateOf("default") }
    var error by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    val channels = sections.flatMap { it.edges.map(ChildEdge::child) }.filter { id -> chat.channels.any { it.id==id } } +
        sections.map { it.parent }
    val scope = rememberCoroutineScope()
    fun apply(job:suspend ()->Unit) { busy=true;scope.launch {
        try { job(); error="Saved." } catch(e:CancellationException){throw e}
        catch(_:Exception){error="Couldn’t update every room. Check permissions and retry."} finally { busy=false }
    } }
    LaunchedEffect(space.id) { try { mode=settings.spaceMode(space.id) } catch(e:CancellationException){throw e} catch(_:Exception){error="Couldn’t load the space preference."} }
    val picker=rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()){uri->if(uri!=null)apply{settings.spacePicture(space.id,channels,uri)}}
    AlertDialog(onDismissRequest=close,title={Text("Space settings")},text={ Column(Modifier.verticalScroll(rememberScrollState())) {
        if (space.rights.manage && chat.verified) ActionRow("Manage space", Icons.Default.Settings, opensPage = true) { manage = true }
        ActionRow("Space appearance", Icons.Default.Edit, opensPage = true) { art = true }
        Kicker("SPACE ALERTS")
        ChoiceButtons(listOf("default","all","quiet"), mode, !busy) { m ->
            apply { settings.setSpaceMode(space.id, m, chat.places); mode = m }
        }
        OutlinedTextField(name,{name=it},singleLine=true,label={Text("Server nickname")})
        ActionButton(enabled=!busy,onClick={apply{settings.nick(space.id,channels,name)}}){Text(if(name.isBlank()) "Reset nickname" else "Save nickname")}
        ActionButton(enabled=!busy,onClick={picker.launch(arrayOf("image/*"))}){Text("Set server picture")}
        if(error.isNotBlank())Text(error)
    } },confirmButton={ActionButton(onClick=close){Text("Done")}})
}

@Composable internal fun AccountPreferences(chat: ChatModel, settings: Preferences, close: () -> Unit) {
    var tab by rememberSaveable { mutableStateOf("Appearance") }
    var name by rememberSaveable { mutableStateOf("") }
    var about by rememberSaveable { mutableStateOf("") }
    var word by rememberSaveable { mutableStateOf("") }
    var error by remember { mutableStateOf("") }
    var publicPresence by remember { mutableStateOf(false) }
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    fun apply(job: suspend () -> Unit) { scope.launch {
        try { error = ""; job() }
        catch (e: CancellationException) { throw e } catch (_: Exception) { error = "The change wasn’t confirmed. Check your connection and permissions." }
    } }
    val picture = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) apply { settings.updateAvatar(uri) }
    }
    LaunchedEffect(settings) {
        try { settings.refresh(); settings.rules() } catch (e: CancellationException) { throw e } catch (_: Exception) { error = "Some account settings are unavailable." }
    }
    LaunchedEffect(tab) {
        if (tab == "Profile") try {
            val me = checkNotNull(chat.user)
            name = settings.profile(me).displayName.orEmpty()
            val presence = settings.presenceOf(me)
            publicPresence = presence != null
            about = presence?.second.orEmpty()
        } catch (e: CancellationException) { throw e } catch (_: Exception) { error = "Couldn’t load the profile." }
    }
    AlertDialog(onDismissRequest = close, title = { Text("Account settings") }, text = {
        LazyColumn(Modifier.heightIn(max = 480.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            item { ChoiceButtons(listOf("Appearance", "Privacy", "Profile"), tab) { tab = it } }
            if (error.isNotBlank()) item { Text(error) }
            when (tab) {
                "Appearance" -> {
                    item { Kicker("THEME · THIS DEVICE") }
                    items(PhoneTheme.entries.toList()) { theme -> ActionButton(onClick = { chat.theme(theme) },
                        modifier = Modifier.fillMaxWidth(), active = chat.theme == theme) {
                        Text((if (chat.theme == theme) "✓ " else "") + theme.name)
                    } }
                    item { Text("Message size · ${chat.fontSize} sp"); Slider(chat.fontSize.toFloat(), { chat.font(it.roundToInt()) },
                        valueRange = 12f..24f, steps = 11) }
                    item { SettingSwitch("Compact messages", settings.compact) { apply { settings.set(Preferences.APPEARANCE,it) } } }
                }
                "Privacy" -> {
                    item { SettingSwitch("Share read receipts", settings.publicReads) { apply { settings.set(Preferences.READ,it) } } }
                    item { SettingSwitch("Send typing indicators", settings.typing) { apply { settings.set(Preferences.TYPING,it) } } }
                    item { SettingSwitch("Link previews in unencrypted rooms", settings.previews) { apply { settings.set(Preferences.PREVIEW,it) } } }
                    item { settings.dnd?.let { on -> SettingSwitch("Do Not Disturb", on) { apply { settings.dnd(it) } } } }
                    item { Kicker("GROUP ROOM DEFAULT"); ChoiceButtons(listOf("All","Mentions"), "") { mode ->
                        apply { settings.groupAlerts(mode == "All") }
                    } }
                    item { Kicker("NOTIFY ON KEYWORDS"); OutlinedTextField(word,{word = it},singleLine = true,label={Text("Keyword")})
                        ActionButton(enabled = word.isNotBlank(),onClick = { apply { settings.keyword(word.trim(),true); word = "" } }) { Text("Add keyword") } }
                    items(settings.keywords.entries.toList(), key = { it.key }) { (id, word) ->
                        ActionButton(onClick = { apply { settings.keyword(id, false) } }, destructive = true) { Text("Remove $word") }
                    }
                    item { ActionButton(onClick = {
                        context.startActivity(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE,context.packageName))
                    }) { Text("Android notification sounds") } }
                }
                "Profile" -> {
                    item { OutlinedTextField(name,{name=it},singleLine=true,label={Text("Display name")}) }
                    item { ActionButton(enabled=name.isNotBlank(),onClick={apply { settings.updateName(name) }}) { Text("Save display name") } }
                    item { ActionButton(onClick={picture.launch(arrayOf("image/*"))}) { Text("Change profile picture") } }
                    item { chat.user?.let{ProfileArt(chat,it,null,true)} }
                    if (publicPresence) {
                        item { OutlinedTextField(about,{about=it},singleLine=true,label={Text("Status message")}) }
                        item { ChoiceButtons(listOf("online","unavailable","offline"), "") { state ->
                            apply { settings.publishPresence(state,about) }
                        } }
                    } else item { Text("Presence is unavailable on this homeserver.",color=Muted) }
                }
            }
        }
    }, confirmButton = { ActionButton(onClick=close) { Text("Done") } })
}

@Composable internal fun RoomPreferences(chat: ChatModel, settings: Preferences, room: Channel, leave: () -> Unit, close: () -> Unit) {
    var manage by rememberSaveable { mutableStateOf(false) }
    if (manage) { RoomAdministration(chat,room) { manage=false }; return }
    var members by remember { mutableStateOf(emptyList<RoomMember>()) }
    var person by remember { mutableStateOf<RoomMember?>(null) }
    var presence by remember { mutableStateOf<Pair<String,String>?>(null) }
    var query by rememberSaveable { mutableStateOf("") }
    var mode by remember { mutableStateOf("Inherit") }
    var error by remember { mutableStateOf("") }
    val scope = rememberCoroutineScope()
    fun apply(work:suspend ()->Unit) { scope.launch {
        try { work(); error = "" } catch (e:CancellationException){throw e} catch (_:Exception){error="Couldn’t update room settings."}
    } }
    LaunchedEffect(room.id) {
        try { members=settings.people(room.id); mode=settings.roomMode(room.id) }
        catch (e:CancellationException){throw e} catch (_:Exception){error="Some room details are unavailable."}
    }
    LaunchedEffect(person) {
        presence = null
        val user = person?.userId ?: return@LaunchedEffect
        try { presence = settings.presenceOf(user) }
        catch (e: CancellationException) { throw e }
        catch (_: Exception) { /* Presence is optional and may be private. */ }
    }
    AlertDialog(onDismissRequest=close,title={Text(person?.displayName ?: room.name)},text={
        val selected = person
        LazyColumn(Modifier.heightIn(max=460.dp),verticalArrangement=Arrangement.spacedBy(6.dp)) {
            if (error.isNotBlank()) item { Text(error) }
            if (selected == null) {
                item { Text(listOf(room.kind, room.identity()).filter(String::isNotBlank).joinToString(" · "), color = Muted) }
                if (room.rights.manage && chat.verified) item { ActionRow("Manage room", Icons.Default.Settings, opensPage = true) { manage = true } }
                if (!room.rights.manage) item { ActionRow("Room activity", Icons.Default.Info, opensPage = true) { manage = true } }
                item { Kicker("ROOM ALERTS"); ChoiceButtons(listOf("Inherit","All","Mentions"), mode) { value ->
                    apply { settings.roomAlerts(room.id,value); mode=value }
                } }
                item { SettingSwitch("Preview web links in this room",settings.roomPreviews) { apply { settings.setRoomPreviews(room.id,it) } } }
                item { Text("When enabled, your homeserver receives the link to fetch its preview.",color=Muted) }
                item { ActionRow("Leave room", Icons.AutoMirrored.Filled.ExitToApp, destructive = true, onClick = leave) }
                item { Kicker("PEOPLE"); OutlinedTextField(query,{query=it},singleLine=true,label={Text("Find a member")}) }
                items(members.filter { it.membership == MembershipState.Join &&
                    (it.userId.contains(query,true) || it.displayName?.contains(query,true) == true) },key={it.userId}) { m ->
                    ActionRow("${m.displayName ?: m.userId} · ${m.suggestedRoleForPowerLevel.name.lowercase()}",
                        Icons.Default.Person, opensPage = true) { person = m }
                }
            } else {
                item { Text(selected.userId);Text(selected.suggestedRoleForPowerLevel.name.lowercase(),color=BrandText) }
                item {
                    val role by produceState<RoleAppearance?>(null,chat.activeSpace,selected.userId,selected.rank) {
                        value=try { chat.activeSpace?.let { chat.profileAppearance?.roles(it)?.firstOrNull { role->role.level<=selected.rank && selected.rank<50 || role.level in 51..selected.rank && selected.rank<100 } } }
                        catch(e:CancellationException){throw e}catch(_:Exception){null}
                    }
                    role?.let{Text(it.name,color=androidx.compose.ui.graphics.Color(android.graphics.Color.parseColor(it.color)))}
                    ProfileArt(chat,selected.userId,selected.avatarUrl,false)
                }
                presence?.let { item { Text("${it.first}  ${it.second}") } }
                item { ActionButton(onClick={apply { chat.goTo(checkNotNull(chat.navigation).direct(listOf(selected.userId)));close() }},enabled=selected.userId!=chat.user) { Text("Message") } }
                item { ActionButton(onClick={person=null}) { Text("Back to members") } }
            }
        }
    },confirmButton={ActionButton(onClick=close){Text("Done")}})
}
