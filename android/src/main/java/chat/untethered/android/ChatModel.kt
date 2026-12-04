package chat.untethered.android

import android.app.Application
import android.app.NotificationManager
import android.net.Uri
import androidx.compose.runtime.*
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.matrix.rustcomponents.sdk.*
import java.util.UUID

data class Channel(val id: String, val name: String)
data class ChatLine(val author: String, val text: String, val failed: Boolean)

private class SignInFailure(val reason: String) : Exception()

class ChatModel(app: Application) : AndroidViewModel(app) {
    val account = (app as Untethered).account
    var user by mutableStateOf<String?>(null); private set
    var channels by mutableStateOf(emptyList<Channel>()); private set
    var room by mutableStateOf<Channel?>(null); private set
    var lines by mutableStateOf(emptyList<ChatLine>()); private set
    var busy by mutableStateOf(false); private set
    var status by mutableStateOf("")
    var verified by mutableStateOf(false); private set
    internal var emojiVerification by mutableStateOf<EmojiVerification?>(null); private set
    var browserUrl by mutableStateOf<String?>(null)
    var awaitingBrowser by mutableStateOf(false); private set
    private var attempt: Account.Attempt? = null
    private var sso: SsoHandler? = null
    private var nonce: String? = null
    private var client: Client? = null
    private var foreground = false
    private var sync: TaskHandle? = null
    private var verification: TaskHandle? = null
    private var timeline: Timeline? = null
    private var listener: TaskHandle? = null
    private var pendingRoom: String? = null

    init { action("Couldn’t open the saved Matrix session.") { account.restore()?.let(::signedIn) } }

    private fun action(error: String, job: suspend () -> Unit) {
        if (busy) return
        busy = true
        status = ""
        viewModelScope.launch {
            try { job() }
            catch (e: CancellationException) { throw e }
            catch (e: SignInFailure) { status = e.reason }
            catch (_: Exception) { status = error }
            finally { busy = false }
        }
    }

    fun cancelBrowser() {
        awaitingBrowser = false
        sso?.close()
        sso = null
        nonce = null
        attempt?.let(account::discard)
        attempt = null
    }

    fun login(server: String, name: String?, password: String?) = action(
        "Couldn’t complete sign-in. Please try again."
    ) {
        cancelBrowser()
        val url = server.trim().let { if ("://" in it) it else "https://$it" }
        if (!Uri.parse(url).allowedServer())
            throw SignInFailure("Enter your homeserver domain (such as matrix.org) or its HTTPS address.")
        try {
            val auth = account.begin(url)
            attempt = auth
            val details = matrixIo { auth.client.homeserverLoginDetails() }
            if (name != null && password != null) {
                if (!details.supportsPasswordLogin())
                    throw SignInFailure("This homeserver doesn’t offer password sign-in. Choose Use browser sign-in.")
                matrixIo { auth.client.login(name.trim(), password, "Untethered Android", null) }
                finish(auth)
            } else {
                val link = when {
                    details.supportsOauthLogin() -> oauthLoginUrl(auth.client)
                    details.supportsSsoLogin() -> {
                        nonce = UUID.randomUUID().toString()
                        matrixIo { auth.client.startSsoLogin("$SSO_CALLBACK?state=$nonce", null) }
                            .also { sso = it }.url()
                    }
                    details.supportsPasswordLogin() -> throw SignInFailure(
                        "This homeserver doesn’t offer browser sign-in. Choose Use password instead.")
                    else -> throw SignInFailure("This homeserver doesn’t offer a supported sign-in method.")
                }
                val uri = Uri.parse(link)
                require(uri.allowedServer())
                awaitingBrowser = true
                browserUrl = link
            }
        } catch (e: Exception) {
            cancelBrowser()
            throw when (e) {
                is ClientBuildException.InvalidServerName -> SignInFailure("That address doesn’t identify a Matrix homeserver.")
                is ClientBuildException.ServerUnreachable, is ClientBuildException.WellKnownLookupFailed ->
                    SignInFailure("Couldn’t reach the Matrix homeserver. Check its address and your connection.")
                is ClientException.MatrixApi -> when (e.kind) {
                    ErrorKind.Forbidden -> SignInFailure("The homeserver declined sign-in. Check your username and password or use browser sign-in.")
                    is ErrorKind.LimitExceeded -> SignInFailure("Too many sign-in attempts. Wait a little before trying again.")
                    else -> SignInFailure("The homeserver rejected the sign-in request.")
                }
                is OAuthException -> SignInFailure("Couldn’t start browser authorization with this homeserver.")
                else -> e
            }
        }
    }

    fun callback(uri: Uri) {
        val base = uri.buildUpon().clearQuery().fragment(null).build().toString()
        if (base != OAUTH_CALLBACK && base != SSO_CALLBACK) return
        val auth = attempt
        if (auth == null || !awaitingBrowser) {
            if (client == null) status = "Sign-in expired. Start browser sign-in again."
            return
        }
        if (base != (if (sso == null) OAUTH_CALLBACK else SSO_CALLBACK)) return
        if (sso != null && uri.getQueryParameter("state") != nonce) return
        action("Browser sign-in expired or was declined. Please try again.") {
            try {
                val handler = sso
                matrixIo {
                    if (handler == null) auth.client.loginWithOauthCallback(uri.toString())
                    else handler.finish(uri.toString())
                }
                finish(auth)
            } finally { cancelBrowser() }
        }
    }

    private suspend fun finish(auth: Account.Attempt) {
        account.commit(auth)
        attempt = null
        signedIn(auth.client)
    }

    private fun signedIn(c: Client) {
        client = c
        user = c.userId()
        emojiVerification = EmojiVerification(c, viewModelScope).also { it.listen() }
        c.encryption().use { encryption ->
            verified = encryption.verificationState() == VerificationState.VERIFIED
            verification = encryption.verificationStateListener(object : VerificationStateListener {
                override fun onUpdate(status: VerificationState) {
                    viewModelScope.launch { if (client === c) verified = status == VerificationState.VERIFIED }
                }
            })
        }
        refreshRooms(c)
        syncIfVisible()
    }

    private fun refreshRooms(c: Client) {
        emojiVerification?.listen()
        channels = c.rooms().mapNotNull { r ->
            r.use { if (it.membership() == Membership.JOINED && !it.isSpace())
                Channel(it.id(), it.displayName() ?: it.id()) else null }
        }.sortedBy { it.name.lowercase() }
        channels.find { it.id == pendingRoom }?.let {
            pendingRoom = null
            open(it)
        }
    }

    fun visibility(visible: Boolean) {
        foreground = visible
        if (visible) {
            emojiVerification?.listen()
            syncIfVisible()
        } else stopSync()
    }

    private fun syncIfVisible() {
        val c = client ?: return
        if (!foreground || sync != null) return
        sync = c.syncV2(SyncSettingsV2(), object : SyncListenerV2 {
            override fun onUpdate(response: SyncResponseV2) {
                viewModelScope.launch { if (client === c && foreground) refreshRooms(c) }
            }
        })
    }

    private fun stopSync() {
        sync?.cancel()
        sync?.close()
        sync = null
    }

    fun recover(key: String) = action("Couldn’t verify this device. Check the recovery key.") {
        val encryption = checkNotNull(client).encryption()
        matrixIo { encryption.recover(key.trim()) }
        verified = encryption.verificationState() == VerificationState.VERIFIED
        status = if (verified) "Device verified." else "Recovery complete. Waiting for verification."
    }

    fun openNotification(id: String) {
        if (room?.id == id) return
        pendingRoom = id
        client?.let(::refreshRooms)
    }

    fun open(target: Channel) {
        getApplication<Application>().getSystemService(NotificationManager::class.java).cancel(target.id, 1)
        back()
        room = target
        viewModelScope.launch {
            try {
                val t = client?.getRoom(target.id)?.use { r -> matrixIo { r.timeline() } } ?: return@launch
                if (room !== target) { t.close(); return@launch }
                timeline = t
                val items = mutableListOf<ChatLine?>()
                val handle = t.addListener(object : TimelineListener {
                    override fun onUpdate(diff: List<TimelineDiff>) {
                        val snapshot = synchronized(items) {
                            diff.forEach { items.applyDiff(it) }
                            items.filterNotNull()
                        }
                        viewModelScope.launch { if (timeline === t) lines = snapshot }
                    }
                })
                if (timeline !== t) { handle.cancel(); handle.close(); return@launch }
                listener = handle
                matrixIo { t.paginateBackwards(30u) }
            } catch (e: CancellationException) { throw e }
            catch (_: Exception) { if (room === target) status = "Couldn’t load this conversation." }
        }
    }

    fun send(text: String, sent: () -> Unit) = action("Message could not be queued.") {
        val current = checkNotNull(timeline)
        matrixIo { current.send(messageEventContentFromMarkdown(text)).close() }
        if (timeline === current) sent()
    }

    fun back() {
        room = null
        listener?.cancel()
        listener?.close()
        listener = null
        timeline?.close()
        timeline = null
        lines = emptyList()
    }

    fun logout() = action("Sign-out failed. Your session is still saved.") {
        val id = account.profile
        back()
        stopSync()
        try { account.logout() } catch (e: Exception) { syncIfVisible(); throw e }
        emojiVerification?.close()
        emojiVerification = null
        client = null
        verification?.cancel()
        verification?.close()
        verification = null
        user = null
        verified = false
        pendingRoom = null
        channels = emptyList()
        if (id != null) MatrixPush.forget(getApplication(), id)
    }

    override fun onCleared() {
        back()
        stopSync()
        emojiVerification?.close()
        verification?.cancel()
        verification?.close()
        cancelBrowser()
    }

    companion object {
        private const val SSO_CALLBACK = "chat.untethered.android://login/callback"
        // Native OAuth registration requires no authority and a scheme derived from the client URI's host.
        private const val OAUTH_CALLBACK = "com.github.koalexbear.untethered.android:/oauth/callback"

        internal suspend fun oauthLoginUrl(client: Client): String = matrixIo {
            val config = OAuthConfiguration("Untethered Android", OAUTH_CALLBACK,
                "https://github.com/koalexbear/untethered", null, null, null, emptyMap())
            client.urlForOauth(config, null, null, null, null).use { it.loginUrl() }
        }
    }
}

private fun TimelineItem.line(): ChatLine? = use {
    val event = it.asEvent() ?: return null
    try {
        val kind = (event.content as? TimelineItemContent.MsgLike)?.content?.kind ?: return null
        val body = when (kind) {
            is MsgLikeKind.Message -> kind.content.body
            is MsgLikeKind.UnableToDecrypt -> "Waiting for encryption keys…"
            else -> return null
        }
        ChatLine(event.sender, body, event.localSendState is EventSendState.SendingFailed)
    } finally { event.destroy() }
}

// Keep a slot for virtual and non-message items: SDK indexes include them.
private fun MutableList<ChatLine?>.applyDiff(d: TimelineDiff) {
    when (d) {
        is TimelineDiff.Reset -> { clear(); addAll(d.values.map { it.line() }) }
        TimelineDiff.Clear -> clear()
        is TimelineDiff.Append -> addAll(d.values.map { it.line() })
        is TimelineDiff.PushBack -> add(d.value.line())
        is TimelineDiff.PushFront -> add(0, d.value.line())
        TimelineDiff.PopBack -> removeAt(lastIndex)
        TimelineDiff.PopFront -> removeAt(0)
        is TimelineDiff.Insert -> add(d.index.toInt(), d.value.line())
        is TimelineDiff.Set -> set(d.index.toInt(), d.value.line())
        is TimelineDiff.Remove -> removeAt(d.index.toInt())
        is TimelineDiff.Truncate -> subList(d.length.toInt(), size).clear()
    }
}
