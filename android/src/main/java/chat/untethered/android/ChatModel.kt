package chat.untethered.android

import android.app.Application
import android.app.NotificationManager
import android.net.Uri
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.runtime.*
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel as UpdateChannel
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import org.matrix.rustcomponents.sdk.*
import java.util.UUID

private class SignInFailure(val reason: String) : Exception()

internal enum class HistoryState { Opening, Loading, Ready, Start, Failed }

class ChatModel(app: Application) : AndroidViewModel(app) {
    val account = (app as Untethered).account
    var user by mutableStateOf<String?>(null); private set
    internal var channels by mutableStateOf(emptyList<Channel>()); private set
    private var receivedInitialSync = false
    internal var room by mutableStateOf<Channel?>(null); private set
    internal var lines by mutableStateOf(emptyList<ChatLine>()); private set
    internal var history by mutableStateOf(HistoryState.Opening); private set
    var loadingRooms by mutableStateOf(true); private set
    private val dirtyRooms = mutableSetOf<String>()
    private var refreshAll = false
    private var roomRefresh: Job? = null
    private val avatars = LruCache<String, Bitmap>(160)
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
    internal var mediaReader by mutableStateOf<MediaReader?>(null); private set
    private var foreground = false
    private var sync: TaskHandle? = null
    private var verification: TaskHandle? = null
    private var timeline: Timeline? = null
    private var listener: TaskHandle? = null
    private var timelineUpdates: Job? = null
    private var historyJob: Job? = null
    private var requestedOldest: String? = null
    private var lastReadEvent: String? = null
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
            catch (_: FileTooLarge) { status = "This file exceeds your homeserver’s upload limit." }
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
        mediaReader = MediaReader(getApplication(), c)
        viewModelScope.launch { matrixIo { MediaReader.expireShares(getApplication()) } }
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

    private fun refreshRooms(c: Client, changed: Set<String>? = null) {
        emojiVerification?.listen()
        if (changed == null) refreshAll = true else dirtyRooms.addAll(changed)
        if (roomRefresh?.isActive == true) return
        roomRefresh = viewModelScope.launch {
            // Read each dirty room once per pass even if many syncs arrive while the
            // SDK is computing summaries. Never discard changes to a different room.
            while (client === c && (refreshAll || dirtyRooms.isNotEmpty())) {
                val ids = if (refreshAll) null else dirtyRooms.toSet()
                dirtyRooms.clear()
                refreshAll = false
                val previous = channels
                val result = matrixIo {
                    val old = previous.associateBy { it.id }
                    val rows = if (ids == null) mutableMapOf() else old.toMutableMap().apply { keys.removeAll(ids) }
                    val rooms = if (ids == null) c.rooms() else ids.mapNotNull { c.getRoom(it) }
                    for (r in rooms) r.use {
                        val id = it.id()
                        val row = try { it.channel() }
                        catch (e: CancellationException) { throw e }
                        catch (_: Exception) {
                            if (it.membership() == Membership.JOINED && !it.isSpace()) old[id] ?: Channel(id, it.displayName() ?: id)
                            else null
                        }
                        if (row == null) rows.remove(id) else rows[id] = row
                    }
                    rows.values.sortedWith(compareByDescending<Channel> { it.time }.thenBy { it.name.lowercase() }.thenBy { it.id })
                }
                if (client !== c) return@launch
                channels = result
                loadingRooms = result.isEmpty() && !receivedInitialSync
                openPendingRoom()
            }
        }
    }

    private fun openPendingRoom() {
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
                val updated = (response.rooms.joined + response.rooms.left).toSet()
                viewModelScope.launch {
                    if (client === c && foreground) {
                        receivedInitialSync = true
                        if (updated.isNotEmpty()) refreshRooms(c, updated)
                        else if (loadingRooms && roomRefresh?.isActive != true) loadingRooms = false
                    }
                }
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
        openPendingRoom()
    }

    internal fun open(target: Channel) {
        getApplication<Application>().getSystemService(NotificationManager::class.java).cancel(target.id, 1)
        back()
        room = target
        historyJob = viewModelScope.launch {
            try {
                val t = checkNotNull(client?.getRoom(target.id)).use { r -> matrixIo { r.timeline() } }
                if (room !== target) { t.close(); return@launch }
                timeline = t
                val items = mutableListOf<ChatLine?>()
                val snapshots = UpdateChannel<List<ChatLine>>(UpdateChannel.CONFLATED)
                timelineUpdates = viewModelScope.launch {
                    try {
                        for (snapshot in snapshots) if (timeline === t) lines = snapshot
                    } finally { snapshots.cancel() }
                }
                val handle = matrixIo { t.addListener(object : TimelineListener {
                    override fun onUpdate(diff: List<TimelineDiff>) {
                        synchronized(items) {
                            diff.forEach { items.applyDiff(it) }
                            // Apply every diff in order; the UI only needs the latest complete snapshot.
                            snapshots.trySend(items.filterNotNull())
                        }
                    }
                }) }
                if (timeline !== t) { handle.cancel(); handle.close(); return@launch }
                listener = handle
                fetchOlder(t)
            } catch (e: CancellationException) { throw e }
            catch (_: Exception) { if (room === target) history = HistoryState.Failed }
        }
    }

    internal fun loadOlder(roomId: String, visibleBoundary: String? = null) {
        val target = room ?: return
        if (target.id != roomId || historyJob?.isActive == true) return
        if (history != HistoryState.Ready && history != HistoryState.Failed) return
        if (visibleBoundary != null && (history != HistoryState.Ready ||
                visibleBoundary != lines.firstOrNull()?.id || visibleBoundary == requestedOldest)) return
        val t = timeline
        if (t == null || listener == null) {
            open(target)
            return
        }
        historyJob = viewModelScope.launch { fetchOlder(t) }
    }

    private suspend fun fetchOlder(t: Timeline) {
        // The SDK may return before its listener delivers the older rows. Only auto-page
        // once per displayed boundary, but also cross pages containing just state/relations.
        requestedOldest = lines.firstOrNull()?.id
        val before = requestedOldest
        history = HistoryState.Loading
        val next = try {
            var start = false
            for (page in 1..3) {
                start = matrixIo { t.paginateBackwards(30u) }
                if (start || page == 3) break
                val advanced = withTimeoutOrNull(500) {
                    snapshotFlow { lines.firstOrNull()?.id }.first { it != before }
                }
                if (advanced != null) break
            }
            if (start) HistoryState.Start else HistoryState.Ready
        } catch (e: CancellationException) { throw e }
        catch (_: Exception) { HistoryState.Failed }
        if (timeline === t) history = next
    }

    internal fun send(text: String, replyTo: String?, file: PickedFile?, sent: () -> Unit) = action("Couldn’t send. Your draft is still here.") {
        val current = checkNotNull(timeline)
        val c = checkNotNull(client)
        matrixIo {
            if (file != null) {
                val app = getApplication<Application>()
                file.send(app.contentResolver, app.cacheDir, c.getMaxMediaUploadSize(), current, text, replyTo)
            } else messageEventContentFromMarkdown(text).use { msg ->
                if (replyTo == null) current.send(msg).close() else current.sendReply(msg, replyTo).close()
            }
        }
        if (timeline === current) sent()
    }

    internal fun cachedAvatar(url: String): Bitmap? = avatars.get(url)

    suspend fun avatar(url: String): Bitmap? {
        val c = client ?: return null
        avatars.get(url)?.let { return it }
        val bitmap = try {
            matrixIo {
                val bytes = MediaSource.fromUrl(url).use { c.getMediaThumbnail(it, 96u, 96u) }
                val opts = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts)
                opts.inJustDecodeBounds = false
                opts.inSampleSize = 1
                while (maxOf(opts.outWidth, opts.outHeight) / opts.inSampleSize > 192) opts.inSampleSize *= 2
                BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts)
            }
        } catch (e: CancellationException) { throw e } catch (_: Exception) { null }
        if (client !== c) return null
        bitmap?.let { avatars.put(url, it) }
        return bitmap
    }

    fun readThrough(eventId: String) {
        val t = timeline ?: return
        val c = client ?: return
        val id = room?.id ?: return
        if (eventId == lastReadEvent) return
        lastReadEvent = eventId
        viewModelScope.launch {
            try {
                val marked = channels.find { it.id == id }?.markedUnread == true
                matrixIo {
                    t.sendReadReceipt(ReceiptType.READ_PRIVATE, eventId)
                    if (marked) c.getRoom(id)?.use { it.setUnreadFlag(false) }
                }
                if (client === c) refreshRooms(c, setOf(id))
            } catch (e: CancellationException) { throw e } catch (_: Exception) {
                if (timeline === t && lastReadEvent == eventId) lastReadEvent = null
            }
        }
    }

    fun back() {
        room = null
        historyJob?.cancel()
        historyJob = null
        requestedOldest = null
        history = HistoryState.Opening
        listener?.cancel()
        listener?.close()
        listener = null
        timeline?.close()
        timeline = null
        lastReadEvent = null
        timelineUpdates?.cancel()
        timelineUpdates = null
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
        mediaReader = null
        matrixIo { MediaReader.expireShares(getApplication(), all = true) }
        roomRefresh?.cancel()
        roomRefresh = null
        refreshAll = false
        dirtyRooms.clear()
        verification?.cancel()
        verification?.close()
        verification = null
        user = null
        verified = false
        pendingRoom = null
        channels = emptyList()
        avatars.evictAll()
        receivedInitialSync = false
        loadingRooms = true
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
