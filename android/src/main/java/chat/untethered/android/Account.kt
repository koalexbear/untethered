package chat.untethered.android

import android.app.Application
import android.content.Context
import android.content.SharedPreferences
import android.net.Uri
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.withContext
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.callbackFlow
import org.json.JSONObject
import org.matrix.rustcomponents.sdk.*
import java.io.File
import java.security.KeyStore
import java.security.SecureRandom
import java.util.UUID
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

internal fun Uri.allowedServer() = host != null && userInfo == null && (scheme == "https" ||
    ((BuildConfig.DEBUG || BuildConfig.BUILD_TYPE == "preview") && scheme == "http" && host in listOf("localhost", "127.0.0.1")))

// UniFFI polls Rust futures on the calling dispatcher. Android's trust manager may
// need network I/O during the TLS handshake, even for an async SDK method.
internal suspend fun <T> matrixIo(call: suspend () -> T): T = withContext(Dispatchers.IO) { call() }

// Only ciphertext goes into app preferences. The wrapping key never leaves Android Keystore.
class Vault(context: Context, name: String = "matrix") {
    private val prefs = context.getSharedPreferences(name, Context.MODE_PRIVATE)
    private val key: SecretKey by lazy {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        store.getKey("matrix-session", null) as? SecretKey ?: KeyGenerator
            .getInstance("AES", "AndroidKeyStore").apply {
                init(KeyGenParameterSpec.Builder("matrix-session",
                    KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build())
            }.generateKey()
    }

    fun read(name: String): String? {
        val value = prefs.getString(name, null) ?: return null
        val data = Base64.decode(value, Base64.NO_WRAP)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, data.copyOfRange(0, 12)))
        cipher.updateAAD(name.toByteArray())
        return cipher.doFinal(data, 12, data.size - 12).decodeToString()
    }

    fun write(name: String, value: String?) {
        val encrypted = value?.let {
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.ENCRYPT_MODE, key)
            cipher.updateAAD(name.toByteArray())
            Base64.encodeToString(cipher.iv + cipher.doFinal(it.toByteArray()), Base64.NO_WRAP)
        }
        check(prefs.edit().putString(name, encrypted).commit())
    }

    fun removePrefix(prefix: String) {
        val edit=prefs.edit()
        prefs.all.keys.filter { it.startsWith(prefix) }.forEach(edit::remove)
        check(edit.commit())
    }

    fun observe(name: String) = callbackFlow {
        val listener = SharedPreferences.OnSharedPreferenceChangeListener { _, changed ->
            if (changed == name) trySend(read(name))
        }
        prefs.registerOnSharedPreferenceChangeListener(listener)
        trySend(read(name))
        awaitClose { prefs.unregisterOnSharedPreferenceChangeListener(listener) }
    }
}

private fun JSONObject.optional(name: String) = if (isNull(name)) null else getString(name)

class Account(private val app: Application) {
    private val vault = Vault(app)
    private val mutex = Mutex()
    private val sync = Mutex()
    internal val syncedFromPush = java.util.concurrent.atomic.AtomicBoolean(false)
    private var alertListenerInstalled = false

    // The SDK keeps handlers for the lifetime of the Client, across service restarts.
    internal suspend fun listenForAlerts(client: Client, id: String) = mutex.withLock {
        if (client !== active || profile != id || alertListenerInstalled) return@withLock
        matrixIo { client.registerNotificationHandler(DirectListener(app as Untethered, id, client.userId())) }
        alertListenerInstalled = true
    }

    internal suspend fun sync(client: Client, timeout: ULong) = sync.withLock {
        matrixIo { client.syncOnceV2(SyncSettingsV2(timeoutMs = timeout)) }.also {
            if (timeout == 0uL) syncedFromPush.set(true)
        }
    }
    private var active: Client? = null
    private val base = File(app.noBackupFilesDir, "profiles")
    val profile: String? get() = vault.read("profile")

    private fun sessionDelegate(id: String) = object : ClientSessionDelegate {
        override fun retrieveSessionFromKeychain(userId: String): Session {
            val json = JSONObject(checkNotNull(vault.read("$id-session")))
            return Session(json.getString("access"), json.optional("refresh"), json.getString("user"),
                json.getString("device"), json.getString("server"), json.optional("oauth"),
                SlidingSyncVersion.valueOf(json.getString("sync"))).also {
                require(userId.isEmpty() || it.userId == userId)
            }
        }

        override fun saveSessionInKeychain(session: Session) {
            vault.write("$id-session", JSONObject()
                .put("access", session.accessToken).put("refresh", session.refreshToken)
                .put("user", session.userId).put("device", session.deviceId)
                .put("server", session.homeserverUrl).put("oauth", session.oauthData)
                .put("sync", session.slidingSyncVersion.name).toString())
        }
    }

    private suspend fun build(id: String, server: String, key: ByteArray): Client {
        val data = File(base, id)
        val cache = File(data, "cache")
        return matrixIo {
            ClientBuilder().serverNameOrHomeserverUrl(server)
                .threadsEnabled(true, false)
                .sqliteStore(SqliteStoreBuilder(data.path, cache.path).key(key))
                .withSearchIndexStore(File(data, "search").path, Base64.encodeToString(
                    javax.crypto.Mac.getInstance("HmacSHA256").apply {
                        init(javax.crypto.spec.SecretKeySpec(key, "HmacSHA256"))
                    }.doFinal("Untethered local search".toByteArray()), Base64.NO_WRAP))
                .enableAutomaticBackPagination(true)
                .slidingSyncVersionBuilder(SlidingSyncVersionBuilder.NONE)
                .setSessionDelegate(sessionDelegate(id))
                .backupDownloadStrategy(uniffi.matrix_sdk.BackupDownloadStrategy.AFTER_DECRYPTION_FAILURE)
                .autoEnableCrossSigning(true).autoEnableBackups(false).build()
        }
    }

    suspend fun restore(): Client? = mutex.withLock {
        active?.let { return it }
        val id = profile ?: return null
        val session = sessionDelegate(id).retrieveSessionFromKeychain("")
        val key = Base64.decode(checkNotNull(vault.read("$id-key")), Base64.NO_WRAP)
        build(id, session.homeserverUrl, key).also {
            matrixIo { it.restoreSession(session) }
            active = it
        }
    }

    class Attempt(val client: Client, val id: String, val key: ByteArray)

    suspend fun begin(server: String): Attempt {
        val uri = Uri.parse(server)
        require(uri.allowedServer())
        val id = UUID.randomUUID().toString()
        val key = ByteArray(32).also { SecureRandom().nextBytes(it) }
        try {
            return Attempt(build(id, server, key), id, key)
        } catch (e: Exception) {
            File(base, id).deleteRecursively()
            throw e
        }
    }

    suspend fun commit(attempt: Attempt) = mutex.withLock {
        check(profile == null)
        sessionDelegate(attempt.id).saveSessionInKeychain(attempt.client.session())
        vault.write("${attempt.id}-key", Base64.encodeToString(attempt.key, Base64.NO_WRAP))
        vault.write("profile", attempt.id)
        active = attempt.client
    }

    fun discard(attempt: Attempt) {
        if (profile == attempt.id) return
        attempt.client.close()
        vault.write("${attempt.id}-session", null)
        File(base, attempt.id).deleteRecursively()
    }

    suspend fun logout(everywhere: Boolean = false): Unit = mutex.withLock {
        val id = profile ?: return
        val client = checkNotNull(active)
        if (everywhere) MatrixEndpoint(client).json("POST", listOf("logout","all"), JSONObject())
        else {
            try { matrixIo { client.logout() } }
            catch (e: CancellationException) { throw e }
            catch (e: Exception) {
                if ((e as? ClientException.MatrixApi)?.kind !is ErrorKind.UnknownToken) {
                    // A delegated issuer may reject the second revocation itself.
                    // Keep the local session unless the homeserver confirms it's gone.
                    try { MatrixEndpoint(client).json("GET", listOf("account", "whoami")); throw e }
                    catch (probe: MatrixHttpError) {
                        if (probe.code != 401 || probe.challenge?.optString("errcode") != "M_UNKNOWN_TOKEN") throw e
                    }
                }
            }
        }
        vault.write("profile", null)
        active?.close()
        active = null
        alertListenerInstalled = false
        vault.write("$id-session", null)
        vault.write("$id-key", null)
        File(base, id).deleteRecursively()
        Unit
    }

    val pushVault get() = vault
}

class Untethered : Application() {
    val account by lazy { Account(this) }
    internal var ongoingCall by androidx.compose.runtime.mutableStateOf<AndroidCall?>(null)
    internal var chatVisible by androidx.compose.runtime.mutableStateOf(false)
    // Android can keep the activity STARTED through the Home animation. Keep the
    // foreground sync running then, but no longer treat new messages as seen.
    internal var chatResumed by androidx.compose.runtime.mutableStateOf(false)
    internal var directProfile by androidx.compose.runtime.mutableStateOf<String?>(null)

    override fun onCreate() {
        super.onCreate()
        org.matrix.rustsdk.Android.init(this)
    }
}
