package chat.untethered.android

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.background
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ExitToApp
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.res.colorResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import org.unifiedpush.android.connector.UnifiedPush

class MainActivity : ComponentActivity() {
    internal var notificationRing by mutableStateOf<Pair<CallOffer,Boolean>?>(null)
    private val chat by viewModels<ChatModel>()
    private val permission = registerForActivityResult(ActivityResultContracts.RequestPermission()) { allowed ->
        if (allowed) pickDistributor() else chat.status = "Notifications are off. Allow notifications in Android’s app settings to receive alerts."
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (savedInstanceState == null || intent.action == MatrixPush.OPEN_ROOM) receive(intent)
        setContent {
            CompositionLocalProvider(LocalPalette provides chat.theme) { MaterialTheme(colorScheme = chatColors) {
                Surface(Modifier.fillMaxSize(), color = Rail) {
                    Column(Modifier.fillMaxSize().safeDrawingPadding().imePadding()
                        .background(if (chat.room == null) Side else Chat)) {
                        if (chat.status.isNotEmpty()) Text(chat.status, Modifier.fillMaxWidth().background(Input).padding(10.dp), color = Strong)
                        CallControls(chat)
                        key(chat.user) {
                            val screens = rememberSaveableStateHolder()
                            when {
                                chat.user == null -> Login(chat)
                                chat.room != null -> screens.SaveableStateProvider(chat.room!!.id) { Conversation(chat) }
                                else -> screens.SaveableStateProvider("inbox") { Rooms(chat, ::enablePush) }
                            }
                        }
                    }
                }
                chat.emojiVerification?.let { VerificationDialog(it) }
                chat.link?.let { RoomLinkDialog(chat, it, chat::closeRoomLink) }
                if (chat.incomingFiles.isNotEmpty() && chat.user != null)
                    key(chat.user, chat.incomingFiles) { DestinationPicker(chat, chat::dismissShare) }
            } }
            val url = chat.browserUrl
            LaunchedEffect(url) {
                if (url != null) {
                    chat.browserUrl = null
                    try { startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url))) }
                    catch (_: android.content.ActivityNotFoundException) {
                        chat.cancelBrowser()
                        chat.status = "Install a browser to sign in."
                    }
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) { super.onNewIntent(intent); receive(intent) }
    override fun onStart() { super.onStart(); (application as Untethered).chatVisible = true; chat.visibility(true) }
    override fun onStop() { (application as Untethered).chatVisible = false; chat.visibility(false); super.onStop() }

    private fun receive(intent: Intent) {
        if (intent.action == PushActions.OPEN_CALL) {
            PushActions.takeOffer(this, intent)?.let {
                chat.openNotification(it.room, null)
                notificationRing = it to intent.getBooleanExtra("answer", false)
            }
            return
        }
        if (intent.action == Intent.ACTION_SEND || intent.action == Intent.ACTION_SEND_MULTIPLE) {
            val uris = buildList {
                intent.clipData?.let { clip -> for (i in 0 until clip.itemCount) clip.getItemAt(i).uri?.let(::add) }
                @Suppress("DEPRECATION")
                if (intent.action == Intent.ACTION_SEND) intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM)?.let(::add)
                else intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM)?.let(::addAll)
            }
            chat.shareInto(uris)
            return
        }
        val uri = intent.data ?: return
        if (intent.action == Intent.ACTION_VIEW) {
            if (uri.scheme == "matrix" || uri.scheme == "https" && uri.host == "matrix.to") chat.receiveRoomLink(uri)
            else chat.callback(uri)
        }
        if (intent.action == MatrixPush.OPEN_ROOM && uri.scheme == "room" &&
            intent.getStringExtra("profile") == chat.account.profile && chat.account.profile != null)
            chat.openNotification(uri.schemeSpecificPart, intent.getStringExtra("event"))
    }

    private fun enablePush() {
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS)
            != PackageManager.PERMISSION_GRANTED) permission.launch(Manifest.permission.POST_NOTIFICATIONS)
        else pickDistributor()
    }

    private fun pickDistributor() {
        val id = chat.account.profile ?: return
        val choices = UnifiedPush.getDistributors(this)
        fun register(distributor: String) {
            if (chat.account.profile != id) return
            UnifiedPush.saveDistributor(this, distributor)
            chat.account.pushVault.write("$id-push-off", null)
            chat.account.pushVault.write("$id-push-status", "Waiting for the distributor’s endpoint…")
            UnifiedPush.register(this, id, "${getString(R.string.app_name)} messages")
        }
        when (choices.size) {
            0 -> chat.status = "Install a Matrix-compatible UnifiedPush distributor such as ntfy, then try again."
            1 -> register(choices.single())
            else -> android.app.AlertDialog.Builder(this).setTitle("Choose push distributor")
                .setItems(choices.toTypedArray()) { _, index -> register(choices[index]) }.show()
        }
    }
}

@Composable private fun Login(chat: ChatModel) {
    var server by rememberSaveable { mutableStateOf("") }
    var passwordMode by rememberSaveable { mutableStateOf(false) }
    var name by rememberSaveable { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    val navy = colorResource(R.color.yapwing_navy)
    Box(Modifier.fillMaxSize().background(Brush.verticalGradient(listOf(navy, Rail)))
        .verticalScroll(rememberScrollState()).padding(20.dp), contentAlignment = Alignment.Center) {
        Column(Modifier.widthIn(max = 440.dp).fillMaxWidth().background(Chat, RoundedCornerShape(16.dp)).padding(20.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                BrandLogo(52.dp)
                Text(stringResource(R.string.app_name), style = MaterialTheme.typography.headlineLarge,
                    color = Strong, fontWeight = FontWeight.Bold)
            }
            Text("Sign in to your Matrix account", color = Muted)
            OutlinedTextField(server, { server = it }, Modifier.fillMaxWidth(), label = { Text("Homeserver") }, singleLine = true,
                placeholder = { Text("matrix.org") }, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri))
            if (chat.awaitingBrowser) {
                Text("Finish signing in in your browser.")
                ActionButton(onClick = chat::cancelBrowser) { Text("Cancel sign-in") }
            } else {
                if (passwordMode) {
                    OutlinedTextField(name, { name = it }, Modifier.fillMaxWidth(), singleLine = true, label = { Text("Username") })
                    OutlinedTextField(password, { password = it }, Modifier.fillMaxWidth(), singleLine = true, label = { Text("Password") },
                        visualTransformation = PasswordVisualTransformation(),
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password))
                }
                Button(modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
                    colors = ButtonDefaults.buttonColors(containerColor = colorResource(R.color.yapwing_lime), contentColor = navy),
                    enabled = !chat.busy && server.isNotBlank() && (!passwordMode || (name.isNotBlank() && password.isNotEmpty())),
                    onClick = {
                        if (passwordMode) { chat.login(server, name, password); password = "" }
                        else chat.login(server, null, null)
                    }) { Text(if (passwordMode) "Sign in" else "Continue in browser") }
                ActionButton(onClick = { passwordMode = !passwordMode }, modifier = Modifier.fillMaxWidth()) {
                    Text(if (passwordMode) "Use browser sign-in" else "Use password instead")
                }
                if (!passwordMode) ActionButton(enabled = !chat.busy && server.isNotBlank(), modifier = Modifier.fillMaxWidth(),
                    onClick = { chat.login(server, null, null, create = true) }) { Text("Create an account") }
            }
        }
    }
}

@Composable private fun ColumnScope.Rooms(chat: ChatModel, push: () -> Unit) {
    var settings by rememberSaveable { mutableStateOf(false) }
    var key by remember { mutableStateOf("") }
    var useRecoveryKey by rememberSaveable { mutableStateOf(false) }
    var showBlocked by rememberSaveable { mutableStateOf(false) }
    var moreSettings by rememberSaveable { mutableStateOf(false) }
    var sessionSettings by rememberSaveable { mutableStateOf(false) }
    var personalPack by rememberSaveable { mutableStateOf(false) }
    BackHandler(settings) { settings = false }
    if (!settings) {
        Inbox(chat) { settings = true }
        return
    }
    Row(Modifier.fillMaxWidth().background(Rail).padding(horizontal = 16.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
        Column { BrandLabel(); Text("Account", style = MaterialTheme.typography.headlineMedium, fontWeight = FontWeight.Bold, color = Strong) }
        ActionButton(onClick = { settings = false }) { Text("Rooms") }
    }
    LazyColumn(contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        item { Text(chat.user.orEmpty(), color = Strong, style = MaterialTheme.typography.titleMedium) }
        item { ActionRow("Profile, appearance and privacy", Icons.Default.Settings, opensPage = true) { moreSettings = true } }
        item { ActionRow("Personal emoji and stickers", Icons.Default.Face, opensPage = true) { personalPack = true } }
        item { ActionRow("Blocked people", Icons.Default.Person, opensPage = true) { showBlocked = true } }
        item { Spacer(Modifier.height(8.dp)); Kicker("DEVICE SECURITY") }
        item { ActionRow("Sessions and recovery", Icons.Default.Lock, opensPage = true) { sessionSettings = true } }
        item {
            Row(Modifier.padding(6.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Icon(if (chat.verified) Icons.Default.CheckCircle else Icons.Default.Warning, null, tint = BrandText)
                Text(if (chat.verified) "Device verified" else "Verify this device")
            }
        }
        if (!chat.verified) {
            item { Button(enabled = !chat.busy, onClick = { chat.emojiVerification?.request() }) { Text("Verify with another device") } }
            item { ActionButton(onClick = { useRecoveryKey = !useRecoveryKey; key = "" }) {
                Text(if (useRecoveryKey) "Hide recovery key" else "Use recovery key instead")
            } }
            if (useRecoveryKey) {
                item { OutlinedTextField(key, { key = it }, singleLine = true, label = { Text("Recovery key") },
                    visualTransformation = PasswordVisualTransformation(), keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password)) }
                item { Button(enabled = key.isNotBlank() && !chat.busy, onClick = { chat.recover(key); key = "" }) { Text("Verify device") } }
            }
        }
        item { Spacer(Modifier.height(8.dp)); Kicker("NOTIFICATIONS") }
        item { ActionRow("Enable notifications", Icons.Default.Notifications, onClick = push) }
        item {
            val context = androidx.compose.ui.platform.LocalContext.current
            ActionRow("Disable notifications", Icons.Default.Close) { chat.account.profile?.let { MatrixPush.disable(context, it) } }
        }
        item {
            val updates = remember(chat.user) { chat.account.pushVault.observe("${chat.account.profile}-push-status") }
            val pushStatus by updates.collectAsState(initial = null)
            pushStatus?.let { Text(it) }
        }
        item { ActionRow("Sign out", Icons.AutoMirrored.Filled.ExitToApp, enabled = !chat.busy,
            destructive = true, onClick = chat::logout) }
    }
    if (showBlocked) chat.navigation?.let { BlockedPeople(it) { showBlocked = false } }
    if (moreSettings) chat.preferences?.let { AccountPreferences(chat, it) { moreSettings = false } }
    if (sessionSettings) chat.security?.let { SecurityScreen(chat, it) { sessionSettings = false } }
    if (personalPack) PackPicker(chat,null,null){personalPack=false}
}
