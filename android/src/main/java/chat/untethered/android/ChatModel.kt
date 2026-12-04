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

class ChatModel(app: Application) : AndroidViewModel(app) {
    val account = (app as Untethered).account
    var user by mutableStateOf<String?>(null); private set
    var channels by mutableStateOf(emptyList<Channel>()); private set
    var room by mutableStateOf<Channel?>(null); private set
    var lines by mutableStateOf(emptyList<ChatLine>()); private set
    var busy by mutableStateOf(false); private set
    var status by mutableStateOf("")
    var verified by mutableStateOf(false); private set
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
        "Sign-in failed. Check the homeserver address and sign-in method."
    ) {
        cancelBrowser()
        val url = server.trim().let { if ("://" in it) it else "https://$it" }
        val auth = account.begin(url)
        attempt = auth
        try {
            if (name != null && password != null) {
                auth.client.login(name.trim(), password, "Untethered Android", null)
                finish(auth)
            } else {
                val details = auth.client.homeserverLoginDetails()
                val link = when {
                    details.supportsOauthLogin() -> auth.client.urlForOauth(
                        OAuthConfiguration("Untethered Android", CALLBACK,
                            "https://github.com/koalexbear/untethered", null, null, null, emptyMap()),
                        null, null, null, null).loginUrl()
                    details.supportsSsoLogin() -> {
                        nonce = UUID.randomUUID().toString()
                        auth.client.startSsoLogin("$CALLBACK?state=$nonce", null)
                            .also { sso = it }.url()
                    }
                    else -> error("Browser login unavailable")
                }
                val uri = Uri.parse(link)
                require(uri.allowedServer())
                awaitingBrowser = true
                browserUrl = link
            }
        } catch (e: Exception) {
            cancelBrowser()
            throw e
        }
    }

    fun callback(uri: Uri) {
        if (uri.buildUpon().clearQuery().fragment(null).build().toString() != CALLBACK) return
        val auth = attempt
        if (auth == null || !awaitingBrowser) {
            if (client == null) status = "Sign-in expired. Start browser sign-in again."
            return
        }
        if (sso != null && uri.getQueryParameter("state") != nonce) return
        action("Browser sign-in expired or was declined. Please try again.") {
            try {
                val handler = sso
                if (handler == null) auth.client.loginWithOauthCallback(uri.toString())
                else handler.finish(uri.toString())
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
        if (visible) syncIfVisible() else stopSync()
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
        encryption.recover(key.trim())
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
                val t = client?.getRoom(target.id)?.use { it.timeline() } ?: return@launch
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
                t.paginateBackwards(30u)
            } catch (e: CancellationException) { throw e }
            catch (_: Exception) { if (room === target) status = "Couldn’t load this conversation." }
        }
    }

    fun send(text: String, sent: () -> Unit) = action("Message could not be queued.") {
        val current = checkNotNull(timeline)
        current.send(messageEventContentFromMarkdown(text)).close()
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
        verification?.cancel()
        verification?.close()
        cancelBrowser()
    }

    companion object { const val CALLBACK = "chat.untethered.android://login/callback" }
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
