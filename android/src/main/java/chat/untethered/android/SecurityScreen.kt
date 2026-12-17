package chat.untethered.android

import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.SecureFlagPolicy
import org.matrix.rustcomponents.sdk.AccountManagementAction
import org.matrix.rustcomponents.sdk.RecoveryState
import java.text.DateFormat
import java.util.Date

private enum class SecurityChange { Revoke, Rotate, Reset, SignOutAll }

@Composable internal fun SecurityScreen(chat: ChatModel, security: AccountSecurity, close: () -> Unit) {
    var change by remember { mutableStateOf<SecurityChange?>(null) }
    var selected by remember { mutableStateOf<MatrixDevice?>(null) }
    var password by remember(change) { mutableStateOf("") }
    val context = LocalContext.current
    val secure = DialogProperties(securePolicy = SecureFlagPolicy.SecureOn)
    fun browser(url: String) = context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)))
    fun refresh() = security.perform("Couldn’t load all security details.") { security.refresh() }
    LaunchedEffect(security) { refresh() }
    val secret = security.newKey
    if (secret != null) {
        AlertDialog(onDismissRequest = {}, properties = secure, title = { Text("Save your recovery key") }, text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text("Keep this key somewhere private. It can restore encrypted history on a new device.")
                SelectionContainer { Text(secret) }
            }
        }, confirmButton = { Button(onClick = security::acknowledgeKey) { Text("I saved the key") } })
        return
    }
    val approval = security.browserApproval
    if (approval != null) {
        AlertDialog(onDismissRequest = {}, properties = secure, title = { Text("Approve encryption reset") }, text = {
            Column {
                Text("Approve the new identity with your account provider, then return here. The old backup has already been removed.")
                ActionButton(onClick = { browser(approval) }) { Text("Open approval page") }
                Text(security.error)
            }
        }, confirmButton = {
            Button(enabled = !security.busy, onClick = { security.perform("Approval is not complete. Try again after approving.") { security.finishApproval() } }) { Text("Finish reset") }
        }, dismissButton = {
            ActionButton(enabled = !security.busy, onClick = { security.perform("Couldn’t cancel approval.") { security.cancelApproval() } }) { Text("Cancel approval") }
        })
        return
    }
    val operation = change
    if (operation != null) {
        val target = selected
        val title = when (operation) {
            SecurityChange.Revoke -> "Sign out ${target?.name?.ifBlank { target.id }}?"
            SecurityChange.Rotate -> "Replace recovery key?"
            SecurityChange.Reset -> "Reset encryption?"
            SecurityChange.SignOutAll -> "Sign out everywhere?"
        }
        AlertDialog(onDismissRequest = { change = null }, properties = secure, title = { Text(title) }, text = {
            Column {
                Text(when (operation) {
                    SecurityChange.Revoke -> "Device ${target?.id} will lose access. Other sessions stay signed in."
                    SecurityChange.Rotate -> "Your old recovery key will stop working. Save the new key before closing this screen."
                    SecurityChange.Reset -> "This immediately deletes the current key backup and invalidates the old recovery key, even if you cancel later authentication. Messages with no remaining keys cannot be recovered. Other devices must verify again."
                    SecurityChange.SignOutAll -> "Every session for ${chat.user}, including this one, will lose access. Save your recovery key first."
                })
                if (!security.delegated && operation in setOf(SecurityChange.Revoke, SecurityChange.Reset))
                    OutlinedTextField(password, { password = it }, singleLine = true,
                        visualTransformation = PasswordVisualTransformation(), label = { Text("Account password") })
            }
        }, confirmButton = {
            val needsPassword = !security.delegated && operation in setOf(SecurityChange.Revoke, SecurityChange.Reset)
            Button(enabled = !security.busy && (!needsPassword || password.isNotBlank()), onClick = {
                val credential = password
                password = ""; change = null
                when (operation) {
                    SecurityChange.Revoke -> target?.let { device ->
                        security.perform("Couldn’t sign out this device. Check the password or finish in your account provider.") {
                            if (security.delegated) browser(security.management(AccountManagementAction.DeviceDelete(device.id)))
                            else security.revoke(device.id, credential)
                        }
                    }
                    SecurityChange.Rotate -> security.perform("Couldn’t replace the recovery key.") { security.recoveryKey(true) }
                    SecurityChange.Reset -> security.perform("Reset could not be completed. Check backup health before retrying.") { security.resetIdentity(credential) }
                    SecurityChange.SignOutAll -> { close(); chat.signOut(true) }
                }
            }) { Text("Confirm") }
        }, dismissButton = { ActionButton(onClick = { change = null }) { Text("Cancel") } })
        return
    }
    AlertDialog(onDismissRequest = { if (!security.busy) close() }, title = { Text("Sessions and recovery") }, text = {
        LazyColumn(Modifier.heightIn(max = 480.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            item {
                Kicker("ENCRYPTED BACKUP")
                Text("Recovery: ${security.recovery.name.lowercase()} · Local backup: ${security.backup.name.lowercase()}")
                security.serverBackup?.let { Text(if (it) "A backup exists on the homeserver." else "No backup on the homeserver.") }
                if (security.error.isNotBlank()) Text(security.error)
                if (security.busy) LinearProgressIndicator() else ActionButton(onClick = ::refresh) { Text("Refresh security details") }
            }
            if (chat.verified && security.recovery == RecoveryState.DISABLED) item {
                Button(enabled = !security.busy, onClick = { security.perform("Couldn’t set up recovery.") { security.recoveryKey(false) } }) { Text("Set up recovery") }
            }
            if (chat.verified && security.recovery == RecoveryState.ENABLED) item {
                ActionButton(enabled = !security.busy, onClick = { change = SecurityChange.Rotate }) { Text("Change recovery key") }
            }
            item {
                ActionButton(enabled = !security.busy, destructive = true, onClick = { change = SecurityChange.Reset }) { Text("Reset encryption identity") }
                Kicker("SIGNED-IN DEVICES")
            }
            items(security.devices, key = { it.id }) { device ->
                val current = device.id == security.ownDevice
                Column {
                    Text(device.name.ifBlank { device.id } + if (current) " · This device" else "")
                    Text(device.id, color = Muted)
                    device.lastSeen?.let { Text("Last seen ${DateFormat.getDateTimeInstance().format(Date(it))}", color = Muted) }
                    if (!current) ActionButton(destructive = true, modifier = Modifier.semantics { contentDescription = "Sign out device ${device.id}" },
                        enabled = !security.busy, onClick = { selected = device; change = SecurityChange.Revoke }) { Text("Sign out device") }
                }
            }
            item {
                if (security.delegated) ActionButton(enabled = !security.busy, onClick = {
                    security.perform("Couldn’t open session management.") { browser(security.management(AccountManagementAction.DevicesList)) }
                }) { Text("Manage all sessions with account provider") }
                else ActionButton(enabled = !security.busy, destructive = true, onClick = { change = SecurityChange.SignOutAll }) { Text("Sign out everywhere") }
            }
        }
    }, confirmButton = { ActionButton(enabled = !security.busy, onClick = close) { Text("Done") } })
}
