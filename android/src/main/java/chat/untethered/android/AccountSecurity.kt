package chat.untethered.android

import android.net.Uri
import androidx.compose.runtime.*
import kotlinx.coroutines.*
import org.json.JSONArray
import org.json.JSONObject
import org.matrix.rustcomponents.sdk.*

internal data class MatrixDevice(val id: String, val name: String, val lastSeen: Long?)

internal class AccountSecurity(private val client: Client) : AutoCloseable {
    val ownDevice = client.deviceId()
    val delegated = client.session().oauthData != null
    private val api = MatrixEndpoint(client)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    var devices by mutableStateOf(emptyList<MatrixDevice>()); private set
    var recovery by mutableStateOf(RecoveryState.UNKNOWN); private set
    var backup by mutableStateOf(BackupState.UNKNOWN); private set
    var serverBackup by mutableStateOf<Boolean?>(null); private set
    var newKey by mutableStateOf<String?>(null); private set
    var busy by mutableStateOf(false); private set
    var error by mutableStateOf(""); private set
    private var reset: IdentityResetHandle? = null
    var browserApproval by mutableStateOf<String?>(null); private set

    fun perform(failure: String, block: suspend () -> Unit) {
        if (busy) return
        busy = true
        error = ""
        scope.launch {
            try { block() }
            catch (e: CancellationException) { throw e }
            catch (_: Exception) { error = failure }
            finally { busy = false }
        }
    }

    suspend fun refresh() {
        val list = api.json("GET", listOf("devices")).getJSONArray("devices")
        devices = (0 until list.length()).map { i ->
            val row = list.getJSONObject(i)
            MatrixDevice(row.getString("device_id"), row.optString("display_name").takeUnless { row.isNull("display_name") }.orEmpty(),
                row.optLong("last_seen_ts").takeIf { it > 0 })
        }.sortedWith(compareByDescending<MatrixDevice> { it.id == ownDevice }.thenByDescending { it.lastSeen })
        client.encryption().use { encryption ->
            matrixIo { encryption.waitForE2eeInitializationTasks() }
            recovery = encryption.recoveryState()
            backup = encryption.backupState()
            serverBackup = matrixIo { encryption.backupExistsOnServer() }
        }
    }

    suspend fun management(action: AccountManagementAction): String {
        val url = matrixIo { client.accountUrl(action) ?: client.accountUrl(null) }
        return checkNotNull(url).also { require(Uri.parse(it).allowedServer()) }
    }

    suspend fun revoke(device: String, password: String) {
        require(device != ownDevice && devices.any { it.id == device } && !delegated)
        val path = listOf("delete_devices")
        val body = JSONObject().put("devices", JSONArray().put(device))
        try { api.json("POST", path, body) }
        catch (e: MatrixHttpError) {
            val challenge = e.challenge ?: throw e
            val passwordFlow = Preferences.objects(challenge.optJSONArray("flows")).any {
                val stages = it.optJSONArray("stages")
                stages?.length() == 1 && stages.optString(0) == "m.login.password"
            }
            if (!passwordFlow || password.isBlank()) throw e
            val identifier = JSONObject().put("type", "m.id.user").put("user", client.userId())
            val auth = JSONObject().put("type", "m.login.password").put("identifier", identifier)
                .put("password", password).put("session", challenge.getString("session"))
            api.json("POST", path, body.put("auth", auth))
        }
        refresh()
    }

    suspend fun recoveryKey(rotate: Boolean) {
        check(newKey == null)
        newKey = matrixIo {
            client.encryption().use { encryption ->
                check(encryption.verificationState() == VerificationState.VERIFIED)
                if (rotate) {
                    check(encryption.recoveryState() == RecoveryState.ENABLED)
                    encryption.resetRecoveryKey()
                } else {
                    check(encryption.recoveryState() == RecoveryState.DISABLED)
                    enable(encryption)
                }
            }
        }
        refresh()
    }

    private suspend fun enable(encryption: Encryption) =
        encryption.enableRecovery(true, null, object : EnableRecoveryProgressListener {
            override fun onUpdate(status: EnableRecoveryProgress) = Unit
        })

    fun acknowledgeKey() { newKey = null }

    /** Called only after confirming loss of the old backup. The SDK removes it
     * when starting the reset, even if the later re-authentication is cancelled. */
    suspend fun resetIdentity(password: String) {
        check(reset == null && newKey == null)
        val handle = matrixIo { client.encryption().use { it.resetIdentity() } }
        if (handle != null) {
            when (val type = handle.authType()) {
                is CrossSigningResetAuthType.OAuth -> {
                    reset = handle
                    browserApproval = type.info.approvalUrl.also { require(Uri.parse(it).allowedServer()) }
                    return
                }
                is CrossSigningResetAuthType.Uiaa -> handle.use {
                    matrixIo { it.reset(AuthData.Password(AuthDataPasswordDetails(client.userId(), password, type.info.session))) }
                }
            }
        }
        provisionAfterReset()
    }

    suspend fun finishApproval() {
        val handle = checkNotNull(reset)
        val info = (handle.authType() as CrossSigningResetAuthType.OAuth).info
        matrixIo { handle.reset(info.asAuthData()) }
        clearApproval()
        provisionAfterReset()
    }

    suspend fun cancelApproval() {
        val handle = reset ?: return
        try { matrixIo { handle.cancel() } } finally { clearApproval() }
        refresh()
    }

    private suspend fun provisionAfterReset() {
        newKey = matrixIo { client.encryption().use { enable(it) } }
        refresh()
    }

    private fun clearApproval() { reset?.close(); reset = null; browserApproval = null }
    override fun close() { scope.cancel(); clearApproval(); newKey = null }
}
