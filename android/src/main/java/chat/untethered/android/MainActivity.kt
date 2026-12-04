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
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import org.unifiedpush.android.connector.UnifiedPush

class MainActivity : ComponentActivity() {
    private val chat by viewModels<ChatModel>()
    private val permission = registerForActivityResult(ActivityResultContracts.RequestPermission()) { allowed ->
        if (allowed) pickDistributor() else chat.status = "Notifications are off."
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (savedInstanceState == null || intent.action == MatrixPush.OPEN_ROOM) receive(intent)
        setContent {
            MaterialTheme(colorScheme = darkColorScheme(primary = Color(0xffbcc2ff),
                background = Color(0xff1a1b1e), surface = Color(0xff202126))) {
                Surface(Modifier.fillMaxSize()) {
                    Column(Modifier.fillMaxSize().safeDrawingPadding().imePadding().padding(16.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        if (chat.status.isNotEmpty()) Text(chat.status, color = MaterialTheme.colorScheme.tertiary)
                        when {
                            chat.user == null -> Login(chat)
                            chat.room != null -> Conversation(chat)
                            else -> Rooms(chat, ::enablePush)
                        }
                    }
                }
                chat.emojiVerification?.let { VerificationDialog(it) }
            }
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
    override fun onStart() { super.onStart(); chat.visibility(true) }
    override fun onStop() { chat.visibility(false); super.onStop() }

    private fun receive(intent: Intent) {
        val uri = intent.data ?: return
        if (intent.action == Intent.ACTION_VIEW) chat.callback(uri)
        if (intent.action == MatrixPush.OPEN_ROOM && uri.scheme == "room" &&
            intent.getStringExtra("profile") == chat.account.profile && chat.account.profile != null)
            chat.openNotification(uri.schemeSpecificPart)
    }

    private fun enablePush() {
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS)
            != PackageManager.PERMISSION_GRANTED) permission.launch(Manifest.permission.POST_NOTIFICATIONS)
        else pickDistributor()
    }

    private fun pickDistributor() {
        val id = chat.account.profile ?: return
        UnifiedPush.tryUseCurrentOrDefaultDistributor(this) { ok ->
            if (ok) {
                UnifiedPush.register(this, id, "Untethered messages")
                chat.status = "Requested push notifications."
            } else chat.status = "Install a Matrix-compatible UnifiedPush distributor such as ntfy, then try again."
        }
    }
}

@Composable private fun Login(chat: ChatModel) {
    var server by rememberSaveable { mutableStateOf("") }
    var passwordMode by rememberSaveable { mutableStateOf(false) }
    var name by rememberSaveable { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    LazyColumn(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        item { Text("Untethered", style = MaterialTheme.typography.headlineLarge) }
        item { Text("Sign in to your Matrix account") }
        item { OutlinedTextField(server, { server = it }, label = { Text("Homeserver") }, singleLine = true,
            placeholder = { Text("matrix.org") }, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri)) }
        if (chat.awaitingBrowser) {
            item { Text("Finish signing in in your browser.") }
            item { TextButton(onClick = chat::cancelBrowser) { Text("Cancel sign-in") } }
        } else {
            if (passwordMode) {
                item { OutlinedTextField(name, { name = it }, singleLine = true, label = { Text("Username") }) }
                item { OutlinedTextField(password, { password = it }, singleLine = true, label = { Text("Password") },
                    visualTransformation = PasswordVisualTransformation(),
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password)) }
            }
            item { Button(enabled = !chat.busy && server.isNotBlank() &&
                (!passwordMode || (name.isNotBlank() && password.isNotEmpty())), onClick = {
                if (passwordMode) { chat.login(server, name, password); password = "" }
                else chat.login(server, null, null)
            }) { Text(if (passwordMode) "Sign in" else "Continue in browser") } }
            item { TextButton(onClick = { passwordMode = !passwordMode }) {
                Text(if (passwordMode) "Use browser sign-in" else "Use password instead")
            } }
        }
    }
}

@Composable private fun ColumnScope.Rooms(chat: ChatModel, push: () -> Unit) {
    var settings by rememberSaveable { mutableStateOf(false) }
    var key by remember { mutableStateOf("") }
    var useRecoveryKey by rememberSaveable { mutableStateOf(false) }
    BackHandler(settings) { settings = false }
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        Text(if (settings) "Account" else "Rooms", style = MaterialTheme.typography.headlineMedium)
        TextButton(onClick = { settings = !settings }) { Text(if (settings) "Rooms" else "Account") }
    }
    if (settings) {
        LazyColumn(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            item { Text(chat.user.orEmpty()) }
            item { Text(if (chat.verified) "Device verified" else "Verify this device") }
            if (!chat.verified) {
                item { Button(enabled = !chat.busy, onClick = { chat.emojiVerification?.request() }) { Text("Verify with another device") } }
                item { TextButton(onClick = { useRecoveryKey = !useRecoveryKey; key = "" }) {
                    Text(if (useRecoveryKey) "Hide recovery key" else "Use recovery key instead")
                } }
                if (useRecoveryKey) {
                    item { OutlinedTextField(key, { key = it }, singleLine = true, label = { Text("Recovery key") },
                        visualTransformation = PasswordVisualTransformation(), keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password)) }
                    item { Button(enabled = key.isNotBlank() && !chat.busy, onClick = { chat.recover(key); key = "" }) { Text("Verify device") } }
                }
            }
            item { TextButton(onClick = push) { Text("Enable notifications") } }
            item {
                val updates = remember(chat.user) { chat.account.pushVault.observe("${chat.account.profile}-push-status") }
                val pushStatus by updates.collectAsState(initial = null)
                pushStatus?.let { Text(it) }
            }
            item { TextButton(enabled = !chat.busy, onClick = chat::logout) { Text("Sign out") } }
        }
    } else {
        if (chat.channels.isEmpty()) Text("No joined rooms yet.")
        LazyColumn(Modifier.weight(1f)) {
            items(chat.channels, key = { it.id }) { channel ->
                TextButton(onClick = { chat.open(channel) }, modifier = Modifier.fillMaxWidth()) {
                    Text(channel.name, Modifier.fillMaxWidth(), style = MaterialTheme.typography.titleMedium)
                }
                HorizontalDivider()
            }
        }
    }
}

@Composable private fun ColumnScope.Conversation(chat: ChatModel) {
    val room = chat.room ?: return
    var draft by rememberSaveable(room.id) { mutableStateOf("") }
    BackHandler { chat.back() }
    TextButton(onClick = chat::back) { Text("‹  Rooms") }
    Text(room.name, style = MaterialTheme.typography.titleLarge)
    LazyColumn(Modifier.weight(1f).fillMaxWidth(), reverseLayout = true,
        verticalArrangement = Arrangement.spacedBy(12.dp)) {
        items(chat.lines.asReversed()) { line ->
            Column {
                Text(line.author, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
                Text(line.text)
                if (line.failed) Text("Not sent", color = MaterialTheme.colorScheme.error)
            }
        }
    }
    Row {
        OutlinedTextField(draft, { draft = it }, Modifier.weight(1f), maxLines = 4, label = { Text("Message") })
        TextButton(enabled = !chat.busy && draft.isNotBlank(), onClick = {
            val text = draft
            chat.send(text) { if (draft == text) draft = "" }
        }) { Text("Send") }
    }
}
