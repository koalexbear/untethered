package chat.untethered.android

import android.app.Application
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
    private val localSettings = app.getSharedPreferences("appearance", android.content.Context.MODE_PRIVATE)
    internal var preferences by mutableStateOf<Preferences?>(null); private set
    internal var security by mutableStateOf<AccountSecurity?>(null); private set
    internal var administration by mutableStateOf<RoomAdmin?>(null); private set
    internal var imagePacks by mutableStateOf<ImagePacks?>(null); private set
    internal var profileAppearance by mutableStateOf<ProfileAppearance?>(null); private set
    internal var calls by mutableStateOf<CallController?>(null); private set
    internal var theme by mutableStateOf(PhoneTheme.entries.find { it.name == localSettings.getString("theme","Dark") } ?: PhoneTheme.Dark); private set
    var fontSize by mutableIntStateOf(localSettings.getInt("font",16).coerceIn(12,24)); private set
    internal fun theme(value: PhoneTheme) { theme = value; localSettings.edit().putString("theme", value.name).apply() }
    internal fun font(value: Int) { fontSize = value.coerceIn(12,24); localSettings.edit().putInt("font",fontSize).apply() }
    var user by mutableStateOf<String?>(null); private set
    internal var places by mutableStateOf(emptyList<Channel>()); private set
    internal val channels by derivedStateOf {
        val replaced = places.filter { !it.invited }.associateBy { it.id }
        places.filter { !it.space && !it.invited && replaced[it.successor]?.predecessor != it.id }
    }
    internal val invitations by derivedStateOf { places.filter { it.invited } }
    internal var navigation by mutableStateOf<RoomNavigation?>(null); private set
    internal var spaces by mutableStateOf<Spaces?>(null); private set
    internal var localSearch by mutableStateOf<LocalSearch?>(null); private set
    internal var lastSearchQuery = ""
    internal var lastSearchScope: String? = null
    internal var lastSearchMentions = false
    internal var fromSearch by mutableStateOf(false)
    internal var indexEnabled by mutableStateOf(false); private set
    private var backfill: TaskHandle? = null
    private var resumeBackfill: Job? = null
    private var scrolling = false
    internal var spaceRevision by mutableIntStateOf(0); private set
    internal var link by mutableStateOf<RoomAddress?>(null); private set
    internal var activeSpace by mutableStateOf<String?>(null); private set
    private var receivedInitialSync = false
    internal var room by mutableStateOf<Channel?>(null); private set
    internal var draft by mutableStateOf(RoomDraft()); private set
    internal var composerReady by mutableStateOf(false); private set
    private var drafts: Drafts? = null
    internal var typing by mutableStateOf(emptyList<String>()); private set
    private var typingListener: TaskHandle? = null
    private var typingRoom: Room? = null
    private var typingTimer: Job? = null
    private var typingSent = false
    private var lastTyping = 0L
    private var shareTyping = false
    internal var members by mutableStateOf(emptyList<Pair<String, String>>()); private set
    private var memberLoad: Job? = null
    internal var lines by mutableStateOf(emptyList<ChatLine>()); private set
    internal var history by mutableStateOf(HistoryState.Opening); private set
    var loadingRooms by mutableStateOf(true); private set
    private val dirtyRooms = mutableSetOf<String>()
    private var refreshAll = false
    private var roomRefresh: Job? = null
    private var alertInheritance: Job? = null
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
    internal var transfers by mutableStateOf<MediaTransfers?>(null); private set
    internal val transferKey: String get() = room?.id?.let(::draftKey).orEmpty()
    internal var incomingFiles by mutableStateOf(emptyList<Uri>()); private set
    internal fun shareInto(uris: List<Uri>) { incomingFiles = uris.filter { it.scheme == "content" }.distinct().take(10) }
    internal fun dismissShare() { incomingFiles = emptyList() }
    internal fun importShare(target: Channel) = action("Couldn’t open the shared files.") {
        val files = mutableListOf<Uri>()
        try {
            val store = checkNotNull(drafts)
            val existing = store.load(target.id)
            require(existing.files.size + incomingFiles.size <= 10)
            for (file in incomingFiles) files += StagedFiles.import(getApplication(), file)
            store.save(target.id, existing.copy(files = existing.files + files.map(Uri::toString)))
            dismissShare()
            open(target)
        } catch (e: Exception) { files.forEach { StagedFiles.discard(getApplication(), it) }; throw e }
    }
    private var foreground = false
    private var sync: Job? = null
    private var verification: TaskHandle? = null
    private var timeline: Timeline? = null
    private var listener: TaskHandle? = null
    private var timelineUpdates: Job? = null
    private var historyJob: Job? = null
    private var requestedOldest: String? = null
    private var lastReadEvent: String? = null
    private var pendingRoom: String? = null
    private var pendingEvent: ScrollTarget? = null
    private var readingPlaces: ReadingPlaces? = null
    private var reading: ReadingPosition? = null
    internal var scrollTarget by mutableStateOf<ScrollTarget?>(null); private set
    internal var focusedEvent by mutableStateOf<String?>(null); private set
    internal var timelineRevision by mutableIntStateOf(0); private set
    internal var alertRevision by mutableIntStateOf(0); private set
    internal var returnToReading by mutableStateOf(false); private set
    internal var unreadMarker by mutableStateOf<String?>(null); private set
    internal var threadRoot by mutableStateOf<String?>(null); private set
    private var previousPosition: ReadingPosition? = null
    internal var viewingArchive by mutableStateOf(false); private set
    private var olderSource: String? = null
    private var archiveTimeline: Timeline? = null
    private var archiveListener: TaskHandle? = null
    private val visitedHistory = mutableSetOf<String>()
    private var recentRows = emptyList<ChatLine>()
    private var olderRows = emptyList<ChatLine>()
    private var archivedPrefix = emptyList<ChatLine>()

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

    fun login(server: String, name: String?, password: String?, create: Boolean = false) = action(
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
                matrixIo { auth.client.login(name.trim(), password, "Yapwing Android", null) }
                finish(auth)
            } else {
                val link = when {
                    create && OAuthPrompt.Create !in details.supportedOauthPrompts() ->
                        throw SignInFailure("This homeserver doesn’t offer account creation through Yapwing.")
                    details.supportsOauthLogin() -> oauthLoginUrl(auth.client, create)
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
        calls = CallController(getApplication(), c, viewModelScope,
            changed = {
                scheduleBackfill()
                if (!foreground && calls?.active == null) stopSync() else syncIfVisible()
            },
            notify = { status = it },
            quiet = { preferences?.dnd == true || !verified || !foreground })
        navigation = RoomNavigation(c)
        preferences = Preferences(getApplication(), c)
        security = AccountSecurity(c)
        administration = RoomAdmin(getApplication(), c)
        imagePacks = ImagePacks(getApplication(),c).also { profileAppearance=ProfileAppearance(c,it) }
        spaces = Spaces(c)
        localSearch = LocalSearch(c)
        val stored = ReadingPlaces(getApplication(), checkNotNull(account.profile))
        readingPlaces = stored
        viewModelScope.launch {
            val enabled = stored.load("indexOlder") == "true"
            if (client !== c) return@launch
            indexEnabled = enabled
            scheduleBackfill()
            val last = stored.load("lastRoom")
            if (client === c && room == null && pendingRoom == null && link == null && last != null) goTo(last)
        }
        drafts = Drafts(getApplication(), checkNotNull(account.profile))
        mediaReader = MediaReader(getApplication(), c)
        transfers = MediaTransfers(getApplication(), c, viewModelScope)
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
                val previous = places
                val result = matrixIo {
                    val old = previous.associateBy { it.id }
                    val rows = if (ids == null) mutableMapOf() else old.toMutableMap().apply { keys.removeAll(ids) }
                    val rooms = if (ids == null) c.rooms() else ids.mapNotNull { c.getRoom(it) }
                    for (r in rooms) r.use {
                        val id = it.id()
                        val row = try { it.channel(old[id]?.voice) }
                        catch (e: CancellationException) { throw e }
                        catch (_: Exception) {
                            if (it.membership() in listOf(Membership.JOINED, Membership.INVITED)) old[id] ?:
                                Channel(id, it.displayName() ?: id, invited = it.membership() == Membership.INVITED, space = it.isSpace())
                            else null
                        }
                        if (row == null) rows.remove(id) else rows[id] = row
                    }
                    rows.values.sortedWith(compareByDescending<Channel> { it.time }.thenBy { it.name.lowercase() }.thenBy { it.id })
                }
                if (client !== c) return@launch
                places = result
                calls?.rooms(result)
                if (ids == null || previous.size != result.size ||
                    previous.any { it.space && it.id in ids } || result.any { it.space && it.id in ids } ||
                    previous.any { it.invited && it.id in ids } || result.any { it.invited && it.id in ids }) {
                    spaceRevision++
                    alertInheritance?.cancel()
                    alertInheritance = viewModelScope.launch {
                        kotlinx.coroutines.delay(1000)
                        try { if (receivedInitialSync) preferences?.inherit(result) }
                        catch (e: CancellationException) { throw e } catch (_: Exception) { /* Retry on the next space update. */ }
                    }
                }
                loadingRooms = result.isEmpty() && !receivedInitialSync
                openPendingRoom()
            }
        }
    }

    private fun openPendingRoom() {
        places.find { it.id == pendingRoom && !it.invited }?.let {
            pendingRoom = null
            val event = pendingEvent
            pendingEvent = null
            if (it.space) { back(); activeSpace = it.id } else if (event != null) {
                if (!event.fromAlert && room?.id == it.id && threadRoot == event.thread)
                    jump(event.position.event)
                else open(it, event)
            } else open(it)
        }
    }

    fun receiveRoomLink(uri: Uri) {
        RoomAddress.parse(uri.toString())?.let { link = it }
    }

    fun closeRoomLink() { link = null }
    internal fun showRoomLink(address: RoomAddress) { link = address }

    internal fun goTo(id: String, event: String? = null) {
        val old = places.find { it.id == id }
        val newer = places.find { it.id == old?.successor && !it.invited && it.predecessor == id }
        if (newer != null) {
            if (event != null) open(newer, ScrollTarget(ReadingPosition(event, source = id), true)) else open(newer)
            return
        }
        pendingRoom = id
        pendingEvent = event?.let { ScrollTarget(ReadingPosition(it), true) }
        openPendingRoom()
        client?.let { refreshRooms(it, setOf(id)) }
    }

    internal fun answerInvite(id: String, accept: Boolean) = action("Couldn’t update the invitation.") {
        val c = checkNotNull(client)
        matrixIo { checkNotNull(c.getRoom(id)).use { if (accept) it.join() else it.leave() } }
        if (accept) pendingRoom = id
        refreshRooms(c, setOf(id))
    }

    internal fun leaveChannel(id: String) = action("Couldn’t leave the room.") {
        val c = checkNotNull(client)
        matrixIo { checkNotNull(c.getRoom(id)).use { it.leave() } }
        if (room?.id == id) back()
        if (activeSpace == id) activeSpace = null
        refreshRooms(c, setOf(id))
    }

    internal fun chooseSpace(id: String?) {
        activeSpace = id
    }

    internal suspend fun lastChannel(space: String) = readingPlaces?.load("space:$space")

    internal fun openSpaceChannel(space: String, channel: Channel) {
        readingPlaces?.store("space:$space", channel.id)
        open(channel)
    }

    internal fun indexHistory(enabled: Boolean) {
        indexEnabled = enabled
        readingPlaces?.store("indexOlder", enabled.toString())
        scheduleBackfill()
    }

    internal fun listScrolling(value: Boolean) {
        if (scrolling != value) {
            scrolling = value
            scheduleBackfill()
        }
    }

    private fun scheduleBackfill() {
        resumeBackfill?.cancel()
        if (!foreground || scrolling || !indexEnabled || calls?.active != null) {
            backfill?.cancel(); backfill?.close(); backfill = null
        } else if (backfill == null) {
            resumeBackfill = viewModelScope.launch {
                kotlinx.coroutines.delay(1200)
                backfill = client?.runSearchBackfill(uniffi.matrix_sdk.SearchBackfillStrategy.FOREGROUND)
            }
        }
    }

    fun visibility(visible: Boolean) {
        foreground = visible
        scheduleBackfill()
        if (visible) {
            emojiVerification?.listen()
            if (account.syncedFromPush.getAndSet(false)) client?.let { refreshRooms(it) }
            syncIfVisible()
        } else {
            typingChanged(false)
            if (calls?.active == null) stopSync()
        }
    }

    private fun syncIfVisible() {
        val c = client ?: return
        if ((!foreground && calls?.active == null) || sync != null) return
        sync = viewModelScope.launch {
            var retryMs = 1000L
            while (client === c && (foreground || calls?.active != null)) {
                try {
                    // Reuses the SDK store's last sync token. The FFI syncV2 loop exits
                    // on its first transport error without notifying its listener.
                    val response = account.sync(c, 30_000u)
                    val updated = (response.rooms.joined + response.rooms.left + response.rooms.invited).toSet()
                    refreshTypingPreference(c)
                    receivedInitialSync = true
                    if (updated.isNotEmpty()) refreshRooms(c, updated)
                    else if (loadingRooms && roomRefresh?.isActive != true) loadingRooms = false
                    retryMs = 1000L
                } catch (e: CancellationException) { throw e }
                catch (e: Exception) {
                    if ((e as? ClientException.MatrixApi)?.kind is ErrorKind.UnknownToken) {
                        status = "This session is no longer authorized. Sign out and sign in again."
                        break
                    }
                    kotlinx.coroutines.delay(retryMs)
                    retryMs = (retryMs * 2).coerceAtMost(30_000L)
                }
            }
        }
    }

    private var typingPreferenceJob: Job? = null
    private fun refreshTypingPreference(c: Client) {
        if (typingPreferenceJob?.isActive == true) return
        typingPreferenceJob = viewModelScope.launch {
            val enabled = try { preferences?.refresh(); preferences?.typing == true }
                catch (e: CancellationException) { throw e } catch (_: Exception) { false }
            if (client === c) {
                shareTyping = enabled
                if (!enabled) typingChanged(false)
            }
        }
    }

    private fun stopSync() {
        sync?.cancel()
        sync = null
    }

    fun recover(key: String) = action("Couldn’t verify this device. Check the recovery key.") {
        val encryption = checkNotNull(client).encryption()
        matrixIo { encryption.recover(key.trim()) }
        verified = encryption.verificationState() == VerificationState.VERIFIED
        status = if (verified) "Device verified." else "Recovery complete. Waiting for verification."
    }

    fun openNotification(id: String, event: String?, thread: String? = null) {
        if (room?.id == id && event == null) return
        fromSearch = false
        pendingRoom = id
        pendingEvent = event?.let { ScrollTarget(ReadingPosition(it), highlight = true, fromAlert = true, thread = thread) }
        openPendingRoom()
    }

    internal fun openSearchHit(hit: SearchHit) = action("Couldn’t open this search result.") {
        val revision = timelineRevision
        val origin = room
        val c = checkNotNull(client)
        // The local search index can return a reply without its relation.
        // Resolve it before loading a draft or letting the composer send.
        val root = hit.thread ?: if (hit.room == room?.id && threadRoot == null &&
            lines.any { it.eventId == hit.event }) null else matrixIo {
            c.getRoom(hit.room)?.use { r ->
                r.loadOrFetchEvent(hit.event).use { it.threadRootEventId() }
            }
        }
        if (client !== c || timelineRevision != revision || room !== origin) return@action
        fromSearch = true
        if (root == null || root == hit.event) goTo(hit.room, hit.event)
        else {
            pendingRoom = hit.room
            pendingEvent = ScrollTarget(ReadingPosition(hit.event), highlight = true, thread = root)
            openPendingRoom()
        }
    }

    internal fun open(target: Channel, at: ScrollTarget? = null, restore: Boolean = true, thread: String? = at?.thread) {
        closeTimeline()
        timelineRevision++
        if (at?.fromAlert == true) alertRevision++
        previousPosition = null
        returnToReading = false
        room = target
        viewModelScope.launch { try { preferences?.loadRoom(target.id) } catch (e: CancellationException) { throw e } catch (_: Exception) {} }
        threadRoot = thread
        unreadMarker = target.readMarker
        readingPlaces?.store("lastRoom", target.id)
        historyJob = viewModelScope.launch {
            try {
                val destination = at ?: if (restore && thread == null) readingPlaces?.position(target.id)?.let { ScrollTarget(it, false) } else null
                if (room !== target) return@launch
                val source = destination?.position?.source ?: target.id
                // Event focus is a finite /context window. An alert is normally
                // for the live tail, even when it arrives before the next sync.
                focusedEvent = destination?.takeUnless { it.fromAlert }?.position?.event
                scrollTarget = destination
                reading = destination?.position
                viewingArchive = source != target.id || target.successor != null
                visitedHistory.add(source)
                val saved = drafts?.load(draftKey(target.id)) ?: RoomDraft()
                if (room !== target) return@launch
                draft = saved
                composerReady = !viewingArchive
                typingRoom = client?.getRoom(target.id)
                if (target.hasUnread && unreadMarker == null) unreadMarker = typingRoom?.let { r ->
                    matrixIo { r.loadUserReceipt(ReceiptType.READ_PRIVATE, ReceiptThread.Unthreaded, r.ownUserId())?.eventId }
                }
                typingListener = typingRoom?.subscribeToTypingNotifications(object : TypingNotificationsListener {
                    override fun call(typingUserIds: List<String>) {
                        viewModelScope.launch {
                            if (room === target) typing = typingUserIds.filter { it != user }
                        }
                    }
                })
                val t = checkNotNull(client?.getRoom(source)).use { r ->
                    matrixIo { when {
                        destination != null && !destination.fromAlert -> r.around(destination.position.event)
                        thread != null -> r.discussionTimeline(TimelineFocus.Thread(thread))
                        else -> r.discussionTimeline(TimelineFocus.Live(true))
                    } }
                }
                if (room !== target) { t.close(); return@launch }
                timeline = t
                val myId = checkNotNull(user)
                val items = mutableListOf<ChatLine?>()
                val snapshots = UpdateChannel<List<ChatLine>>(UpdateChannel.CONFLATED)
                timelineUpdates = viewModelScope.launch {
                    try {
                        for (snapshot in snapshots) if (timeline === t) {
                            recentRows = snapshot
                            publishHistory()
                            if (destination != null && !destination.fromAlert && snapshot.isNotEmpty() &&
                                scrollTarget == destination && snapshot.none { it.eventId == destination.position.event }) {
                                status = "This message is unavailable or has been deleted."
                                scrollTarget = null
                            }
                        }
                    } finally { snapshots.cancel() }
                }
                val handle = matrixIo { t.addListener(object : TimelineListener {
                    override fun onUpdate(diff: List<TimelineDiff>) {
                        synchronized(items) {
                            diff.forEach { items.applyDiff(it, myId, source) }
                            // Apply every diff in order; the UI only needs the latest complete snapshot.
                            snapshots.trySend(items.filterNotNull())
                        }
                    }
                }) }
                if (timeline !== t) { handle.cancel(); handle.close(); return@launch }
                listener = handle
                if (destination == null || destination.fromAlert) {
                    if (destination != null) resolveAlert(t, target, destination)
                    fetchOlder(t)
                } else {
                    history = HistoryState.Ready
                    viewModelScope.launch {
                        kotlinx.coroutines.delay(8000)
                        if (timeline === t && scrollTarget === destination && lines.none { it.eventId == destination.position.event }) {
                            status = "This message is unavailable or has been deleted."
                            scrollTarget = null
                        }
                    }
                }
            } catch (e: CancellationException) { throw e }
            catch (_: Exception) { if (room === target) {
                history = HistoryState.Failed
                if (scrollTarget != null) { status = "Couldn’t open this message. It may be inaccessible."; scrollTarget = null }
            } }
        }
    }

    private fun resolveAlert(t: Timeline, target: Channel, alert: ScrollTarget) {
        val event = alert.position.event
        viewModelScope.launch {
            fun resolved() = timeline !== t || scrollTarget !== alert || lines.any { it.eventId == event }
            suspend fun waitForEvent(ms: Long) {
                withTimeoutOrNull(ms) { snapshotFlow { resolved() }.first { it } }
            }
            // A busy thread may have moved past the notified reply. The SDK's
            // event focus automatically restricts context to its thread.
            if (alert.thread != null) {
                waitForEvent(4000)
                if (!resolved()) open(target, alert.copy(fromAlert = false))
                return@launch
            }
            // Let cached rows arrive first. An ID-only tap can beat the preview
            // worker; look up the thread before waiting for a full room sync.
            waitForEvent(300)
            if (resolved()) return@launch
            val detail = try {
                withTimeoutOrNull(4000) { matrixIo {
                    client?.getRoom(target.id)?.use { r ->
                        r.loadOrFetchEvent(event).use { it.threadRootEventId() to it.timestamp().toLong() }
                    }
                } }
            } catch (e: CancellationException) { throw e } catch (_: Exception) { null }
            if (resolved()) return@launch
            val root = detail?.first
            if (root != null && root != event) {
                open(target, alert.copy(thread = root))
                return@launch
            }
            // A missing event alone doesn't mean we need a historical timeline.
            waitForEvent(3700)
            if (resolved()) return@launch
            if (detail != null && lines.firstOrNull()?.let { detail.second < it.time } == true)
                open(target, alert.copy(fromAlert = false))
            else scrollTarget = null
        }
    }

    // At the bottom of a restored or quoted context, check whether this is
    // actually the live edge. A short room may already fit entirely on screen.
    internal suspend fun followContextEnd() {
        val t = timeline ?: return
        if (focusedEvent == null || viewingArchive || scrollTarget != null) return
        val last = lines.lastOrNull()?.id ?: return
        val atEnd = try { matrixIo { t.paginateForwards(1u) } }
        catch (e: CancellationException) { throw e } catch (_: Exception) { return }
        if (atEnd && timeline === t && scrollTarget == null && lines.lastOrNull()?.id == last) present()
    }

    internal fun rememberReading(position: ReadingPosition?) {
        val r = room ?: return
        if (scrollTarget != null || !composerReady || lines.isEmpty() || threadRoot != null) return
        reading = position
        if (!returnToReading) readingPlaces?.position(r.id, position)
    }

    internal fun scrolledTo(target: ScrollTarget) { if (scrollTarget === target) scrollTarget = null }

    internal fun jump(event: String, source: String? = null) {
        val r = room ?: return
        val origin = if (returnToReading) previousPosition else reading
        val at = ScrollTarget(ReadingPosition(event, source = source), true, thread = threadRoot)
        if (lines.any { it.eventId == event }) scrollTarget = at else open(r, at, restore = false)
        previousPosition = origin
        returnToReading = true
    }

    internal fun returnFromJump() {
        val r = room ?: return
        val at = previousPosition
        if (at == null) present() else open(r, ScrollTarget(at, false, thread = threadRoot), restore = false)
        returnToReading = false
    }

    internal fun present() {
        val r = room ?: return
        if (threadRoot == null) readingPlaces?.position(r.id, null)
        open(r, restore = false, thread = threadRoot)
    }

    internal fun loadOlder(roomId: String, visibleBoundary: String? = null) {
        val target = room ?: return
        if (target.id != roomId || historyJob?.isActive == true) return
        if (history != HistoryState.Ready && history != HistoryState.Failed) return
        if (visibleBoundary != null && (history != HistoryState.Ready ||
                visibleBoundary != lines.firstOrNull()?.id || visibleBoundary == requestedOldest)) return
        val t = archiveTimeline ?: timeline
        if (t == null || listener == null) {
            open(target, thread = threadRoot)
            return
        }
        historyJob = viewModelScope.launch {
            val prior = olderSource
            if (prior == null) fetchOlder(t) else openArchive(prior)
        }
    }

    private fun publishHistory() { lines = if (olderRows.isEmpty() && archivedPrefix.isEmpty()) recentRows else olderRows + archivedPrefix + recentRows }

    private suspend fun openArchive(source: String) {
        val live = timeline ?: return
        history = HistoryState.Loading
        try {
            val r = checkNotNull(client?.getRoom(source))
            val t = r.use { matrixIo { it.timeline() } }
            if (timeline !== live) { t.close(); return }
            archivedPrefix = olderRows + archivedPrefix
            olderRows = emptyList()
            archiveListener?.cancel(); archiveListener?.close(); archiveTimeline?.close()
            archiveTimeline = t
            visitedHistory.add(source)
            val mirror = mutableListOf<ChatLine?>()
            val myId = checkNotNull(user)
            val handle = matrixIo { t.addListener(object : TimelineListener {
                override fun onUpdate(diff: List<TimelineDiff>) {
                    val rows = synchronized(mirror) {
                        diff.forEach { mirror.applyDiff(it, myId, source) }
                        mirror.filterNotNull()
                    }
                    viewModelScope.launch { if (archiveTimeline === t) { olderRows = rows; publishHistory() } }
                }
            }) }
            if (archiveTimeline !== t) { handle.cancel(); handle.close(); return }
            archiveListener = handle
            olderSource = null
            fetchOlder(t)
        } catch (e: CancellationException) { throw e }
        catch (_: Exception) { if (timeline === live) history = HistoryState.Failed }
    }

    private suspend fun fetchOlder(t: Timeline) {
        // The SDK may return before its listener delivers the older rows. Only auto-page
        // once per displayed boundary, but also cross pages containing just state/relations.
        requestedOldest = lines.firstOrNull()?.id
        val before = requestedOldest
        history = HistoryState.Loading
        val next = try {
            // A busy thread can fill many pages without adding a single row
            // to its parent. With no row there is no scroll edge to trigger
            // the next load. Keep looking until a row arrives or history ends.
            // Bound unattended work on a server that never makes progress.
            val deadline = android.os.SystemClock.elapsedRealtime() + 15_000
            var pages = 0
            var start: Boolean
            do {
                val batch = if (pages > 0 && lines.isEmpty()) 100u else 30u
                start = matrixIo { t.paginateBackwards(batch.toUShort()) }
                pages++
                if (start || (pages >= 3 && before != null)) break
                val advanced = withTimeoutOrNull(if (before == null) 150L else 500L) {
                    snapshotFlow { lines.firstOrNull()?.id }.first { it != before }
                }
                if (advanced != null) break
            } while (android.os.SystemClock.elapsedRealtime() < deadline)
            if (start) HistoryState.Start else HistoryState.Ready
        } catch (e: CancellationException) { throw e }
        catch (_: Exception) { HistoryState.Failed }
        if (timeline !== t && archiveTimeline !== t) return
        if (next == HistoryState.Start && threadRoot == null) {
            val id = visitedHistory.lastOrNull()
            val c = client
            val prior = if (id == null || c == null) null else matrixIo {
                c.getRoom(id)?.use { it.predecessorRoom()?.roomId }?.let { previous ->
                    c.getRoom(previous)?.use { r ->
                        previous.takeIf { r.membership() in listOf(Membership.JOINED, Membership.LEFT) && r.successorRoom()?.roomId == id }
                    }
                }
            }
            if (timeline !== t && archiveTimeline !== t) return
            if (prior != null && prior !in visitedHistory) {
                olderSource = prior
                requestedOldest = null
                history = HistoryState.Ready
                return
            }
        }
        history = next
    }

    internal fun updateDraft(value: RoomDraft) {
        val r = room ?: return
        if (!composerReady || draft == value) return
        val changedText = value.text != draft.text
        draft = value
        drafts?.save(draftKey(r.id), value)
        if (changedText) typingChanged(value.text.isNotBlank())
    }

    private fun draftKey(room: String) = threadRoot?.let { "$room/thread/$it" } ?: room

    internal fun thread(event: String) { room?.let { open(it, restore = false, thread = event) } }
    internal fun closeThread() {
        fromSearch = false
        room?.let { open(it) }
    }

    internal suspend fun threadList(roomId: String): List<Pair<String, String>> = matrixIo {
        checkNotNull(client?.getRoom(roomId)).use { r ->
            r.threadListService().use { list ->
                list.paginate()
                list.items().map { item ->
                    try {
                        val root = item.rootEvent
                        root.eventId to (root.content?.let { content ->
                            ((content as? TimelineItemContent.MsgLike)?.content?.kind as? MsgLikeKind.Message)?.content?.body
                        } ?: root.eventId)
                    } finally { item.destroy() }
                }
            }
        }
    }

    internal fun pin(event: String, pin: Boolean) = action("Couldn’t change the pinned messages.") {
        val t = checkNotNull(timeline)
        val c = checkNotNull(client)
        val id = checkNotNull(room).id
        matrixIo { if (pin) t.pinEvent(event) else t.unpinEvent(event) }
        refreshRooms(c, setOf(id))
    }

    internal fun createPoll(question: String, answers: List<String>, max: Int, hidden: Boolean, done: () -> Unit) =
        action("Couldn’t send the poll.") {
            val t = checkNotNull(timeline)
            matrixIo { t.createPoll(question, answers, max.toUByte(), if (hidden) PollKind.UNDISCLOSED else PollKind.DISCLOSED) }
            if (t === timeline) done()
        }

    internal fun vote(event: String, answers: List<String>) = action("Couldn’t update your vote.") {
        val t = checkNotNull(timeline)
        matrixIo { t.sendPollResponse(event, answers) }
    }

    internal fun endPoll(event: String) = action("Couldn’t end the poll.") {
        val t = checkNotNull(timeline)
        matrixIo { t.endPoll(event, "The poll has ended.") }
    }

    private fun typingChanged(active: Boolean) {
        val r = typingRoom ?: return
        if (active && (!shareTyping || preferences?.typing != true || !foreground)) return
        typingTimer?.cancel()
        val now = android.os.SystemClock.elapsedRealtime()
        if (active != typingSent || active && now - lastTyping >= 4000) {
            typingSent = active
            lastTyping = now
            val c = client ?: return
            val id = r.id()
            viewModelScope.launch {
                try { matrixIo { c.getRoom(id)?.use { it.typingNotice(active) } } }
                catch (e: CancellationException) { throw e }
                catch (_: Exception) { /* Typing is ephemeral: the next change will refresh it. */ }
            }
        }
        if (active) typingTimer = viewModelScope.launch {
            kotlinx.coroutines.delay(4500)
            if (typingRoom === r) typingChanged(false)
        }
    }

    internal fun loadMembers() {
        val target = room ?: return
        if (memberLoad?.isActive == true || members.isNotEmpty()) return
        memberLoad = viewModelScope.launch {
            try {
                val result = matrixIo {
                    checkNotNull(client?.getRoom(target.id)).use { r ->
                        r.members().use { iterator -> buildList {
                            while (true) {
                                val chunk = iterator.nextChunk(256u) ?: break
                                if (chunk.isEmpty()) break
                                addAll(chunk.filter { it.membership == MembershipState.Join }.map { it.userId to (it.displayName ?: it.userId) })
                            }
                        } }
                    }
                }
                if (room === target) members = result
            } catch (e: CancellationException) { throw e } catch (_: Exception) { /* A full Matrix ID can still be picked. */ }
        }
    }

    internal fun send(input: RoomDraft, sent: () -> Unit) = action("Couldn’t send. Your draft is still here.") {
        require(channels.find { it.id == room?.id }?.rights?.post == true)
        val current = checkNotNull(timeline)
        if (input.files.isNotEmpty()) {
            val id = checkNotNull(room).id
            val key = transferKey
            val store = checkNotNull(drafts)
            transfers?.start(id, threadRoot, input) { remaining ->
                store.save(key, remaining)
                if (transferKey == key) { draft = remaining; typingChanged(false) }
            }
        } else {
            matrixIo { input.contents().use { msg ->
                if (input.reply == null) current.send(msg).close() else current.sendReply(msg, input.reply).close()
            } }
            if (timeline === current) sent()
        }
    }

    internal fun reaction(id: String, emoji: String) = action("Couldn’t update the reaction.") {
        val t = checkNotNull(timeline)
        matrixIo { t.toggleReaction(EventOrTransactionId.EventId(id), emoji) }
    }

    internal fun edit(id: String, body: String, saved: () -> Unit) = action("Couldn’t save the edit.") {
        val t = checkNotNull(timeline)
        matrixIo { messageEventContentFromMarkdown(body).use { t.edit(EventOrTransactionId.EventId(id), EditedContent.RoomMessage(it)) } }
        if (timeline === t) saved()
    }

    internal fun redact(id: String) = action("Couldn’t delete the message.") {
        val t = checkNotNull(timeline)
        matrixIo { t.redactEvent(EventOrTransactionId.EventId(id), null) }
    }

    internal fun copyLink(id: String, sourceRoom: String, copy: (String) -> Unit) = action("Couldn’t get the message link.") {
        val r = checkNotNull(room)
        val url = checkNotNull(client?.getRoom(sourceRoom)).use { matrixIo { it.matrixToEventPermalink(id) } }
        if (room === r) copy(url)
    }

    internal fun markUnread() = action("Couldn’t mark the room unread.") {
        val c = checkNotNull(client)
        val r = checkNotNull(room)
        checkNotNull(c.getRoom(r.id)).use { matrixIo { it.setUnreadFlag(true) } }
        if (room === r) back()
        refreshRooms(c, setOf(r.id))
    }

    internal fun forward(id: String, destinations: List<String>, allowPlain: Set<String>, queued: (String) -> Unit, sent: () -> Unit) =
        action("Couldn’t forward the message. Check the destination and its permissions.") {
            val c = checkNotNull(client)
            val t = checkNotNull(timeline)
            val sourceRoom = checkNotNull(room).id
            require(destinations.size in 1..5 && destinations.distinct() == destinations)
            for (destination in destinations) {
              matrixIo {
                checkNotNull(c.getRoom(destination)).use { dest ->
                    val encryptedSource = checkNotNull(c.getRoom(sourceRoom)).use { it.isEncrypted() }
                    require(!encryptedSource || dest.isEncrypted() || destination in allowPlain)
                    val e = t.getEventTimelineItemByEventId(id)
                    try {
                        val msg = ((e.content as TimelineItemContent.MsgLike).content.kind as MsgLikeKind.Message).content
                        // Keep the original media descriptor, strip reply relations and mention notifications.
                        messageEventContentNew(msg.msgType).use { content ->
                            content.withMentions(Mentions(emptyList(), false)).use { clean ->
                                dest.timeline().use { it.send(clean).close() }
                            }
                        }
                    } finally { e.destroy() }
                }
              }
              queued(destination)
            }
            if (timeline === t) sent()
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
        if (focusedEvent != null || returnToReading) return
        val t = timeline ?: return
        val c = client ?: return
        val id = room?.id ?: return
        val readLines = lines
        if (eventId == lastReadEvent || readLines.lastOrNull { it.eventId != null }?.eventId != eventId) return
        lastReadEvent = eventId
        val thread = threadRoot
        if (thread == eventId) return
        viewModelScope.launch {
            try {
                val marked = channels.find { it.id == id }?.markedUnread == true
                matrixIo {
                    // The SDK chooses the receipt thread from the timeline focus.
                    // A thread receipt must not remove a manual reminder on the room.
                    t.sendReadReceipt(if (preferences?.publicReads == true) ReceiptType.READ else ReceiptType.READ_PRIVATE, eventId)
                    if (thread == null && marked) c.getRoom(id)?.use { it.setUnreadFlag(false) }
                    MatrixPush.dismissRead(getApplication(), id, readLines)
                }
                if (client === c) refreshRooms(c, setOf(id))
            } catch (e: CancellationException) { throw e } catch (_: Exception) {
                if (timeline === t && lastReadEvent == eventId) lastReadEvent = null
            }
        }
    }

    fun back() {
        fromSearch = false
        val leaving = room?.id
        readingPlaces?.store("lastRoom", null)
        closeTimeline()
        // The SDK's room summary can lag the timeline diff. When reading
        // history there's no live-edge read receipt to refresh it for us.
        if (leaving != null) client?.let { refreshRooms(it, setOf(leaving)) }
    }
    private fun closeTimeline() {
        preferences?.clearRoom()
        archiveListener?.cancel(); archiveListener?.close(); archiveTimeline?.close()
        archiveListener = null; archiveTimeline = null; olderSource = null
        visitedHistory.clear(); recentRows = emptyList(); olderRows = emptyList(); archivedPrefix = emptyList()
        viewingArchive = false
        scrollTarget = null
        threadRoot = null
        focusedEvent = null
        unreadMarker = null
        reading = null
        typingChanged(false)
        typingTimer?.cancel()
        typingListener?.cancel()
        typingListener?.close()
        typingListener = null
        typingRoom?.close()
        typingRoom = null
        typingSent = false
        typing = emptyList()
        memberLoad?.cancel()
        members = emptyList()
        composerReady = false
        draft = RoomDraft()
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

    fun logout() = signOut(false)
    internal fun signOut(everywhere: Boolean) = action("Sign-out failed. Your session is still saved.") {
        val id = account.profile
        calls?.active?.endAndWait()
        readingPlaces?.store("lastRoom", null)
        closeTimeline()
        stopSync()
        try { account.logout(everywhere) } catch (e: Exception) { syncIfVisible(); throw e }
        emojiVerification?.close()
        emojiVerification = null
        calls?.close()
        calls = null
        client = null
        transfers?.close()
        transfers = null
        readingPlaces?.forget(getApplication())
        readingPlaces = null
        typingPreferenceJob?.cancel()
        shareTyping = false
        drafts?.forget(getApplication())
        drafts = null
        mediaReader = null
        matrixIo { MediaReader.expireShares(getApplication(), all = true) }
        roomRefresh?.cancel()
        alertInheritance?.cancel()
        roomRefresh = null
        refreshAll = false
        dirtyRooms.clear()
        verification?.cancel()
        verification?.close()
        verification = null
        user = null
        verified = false
        pendingRoom = null
        pendingEvent = null
        places = emptyList()
        activeSpace = null
        link = null
        navigation = null
        preferences = null
        security?.close()
        security = null
        administration = null
        imagePacks = null
        profileAppearance = null
        spaces = null
        localSearch = null
        lastSearchQuery = ""; lastSearchScope = null; lastSearchMentions = false; fromSearch = false
        indexEnabled = false
        scheduleBackfill()
        avatars.evictAll()
        receivedInitialSync = false
        loadingRooms = true
        if (id != null) MatrixPush.forget(getApplication(), id)
        if (id != null) matrixIo { StagedFiles.clearProfile(getApplication(), id) }
    }

    override fun onCleared() {
        calls?.close()
        security?.close()
        closeTimeline()
        readingPlaces?.close()
        transfers?.close()
        backfill?.cancel(); backfill?.close()
        drafts?.close()
        stopSync()
        emojiVerification?.close()
        verification?.cancel()
        verification?.close()
        cancelBrowser()
    }

    companion object {
        private const val SSO_CALLBACK = "${BuildConfig.APPLICATION_ID}://login/callback"
        // Native OAuth registration requires no authority and a scheme derived from the client URI's host.
        private const val OAUTH_CALLBACK = "com.github.${BuildConfig.APPLICATION_ID}:/oauth/callback"

        internal suspend fun oauthLoginUrl(client: Client, create: Boolean = false): String = matrixIo {
            val config = OAuthConfiguration("Yapwing Android", OAUTH_CALLBACK,
                "https://github.com/koalexbear/untethered", null, null, null, emptyMap())
            client.urlForOauth(config, if (create) OAuthPrompt.Create else null, null, null, null).use { it.loginUrl() }
        }
    }
}

// Keep a slot for virtual and non-message items: SDK indexes include them.
private fun MutableList<ChatLine?>.applyDiff(d: TimelineDiff, myId: String, source: String) {
    fun TimelineItem.row() = line(myId)?.let { it.copy(id = "$source/${it.id}", sourceRoom = source) }
    when (d) {
        is TimelineDiff.Reset -> { clear(); addAll(d.values.map { it.row() }) }
        TimelineDiff.Clear -> clear()
        is TimelineDiff.Append -> addAll(d.values.map { it.row() })
        is TimelineDiff.PushBack -> add(d.value.row())
        is TimelineDiff.PushFront -> add(0, d.value.row())
        TimelineDiff.PopBack -> removeAt(lastIndex)
        TimelineDiff.PopFront -> removeAt(0)
        is TimelineDiff.Insert -> add(d.index.toInt(), d.value.row())
        is TimelineDiff.Set -> set(d.index.toInt(), d.value.row())
        is TimelineDiff.Remove -> removeAt(d.index.toInt())
        is TimelineDiff.Truncate -> subList(d.length.toInt(), size).clear()
    }
}
