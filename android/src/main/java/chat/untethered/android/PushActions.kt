package chat.untethered.android

import android.app.*
import android.content.*
import android.net.Uri
import android.os.Build
import androidx.work.*
import java.util.UUID
import kotlinx.coroutines.*
import org.json.JSONObject
import org.matrix.rustcomponents.sdk.*
import uniffi.ruma_events.messageLikeEventTypeFromString

internal object PushActions {
    const val OPEN_CALL = "chat.untethered.android.OPEN_CALL"
    const val REPLY = "chat.untethered.android.REPLY"
    const val DECLINE = "chat.untethered.android.DECLINE"
    private const val RINGS = "incoming-calls"
    private const val NOTICE = 24

    internal fun reply(
        c: Context,
        profile: String,
        room: String,
        event: String,
    ): Notification.Action {
        val uri =
            Uri.Builder()
                .scheme("reply")
                .authority("message")
                .appendPath(profile)
                .appendPath(room)
                .appendPath(event)
                .build()
        val flags = if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
        val pi =
            PendingIntent.getBroadcast(
                c,
                0,
                Intent(c, PushActionReceiver::class.java).setAction(REPLY).setData(uri),
                flags or PendingIntent.FLAG_UPDATE_CURRENT,
            )
        return Notification.Action.Builder(null, "Reply", pi)
            .addRemoteInput(RemoteInput.Builder("text").setLabel("Reply to message").build())
            .apply { if (Build.VERSION.SDK_INT >= 31) setAuthenticationRequired(true) }
            .build()
    }

    fun resolveEvent(c: Context, profile: String, room: String, event: String) {
        val job =
            OneTimeWorkRequestBuilder<PushEventWorker>()
                .setInputData(
                    workDataOf(
                        "profile" to profile,
                        "room" to room,
                        "event" to event,
                        "received" to System.currentTimeMillis(),
                    )
                )
                .apply {
                    if (Build.VERSION.SDK_INT >= 31)
                        setExpedited(OutOfQuotaPolicy.RUN_AS_NON_EXPEDITED_WORK_REQUEST)
                }
                .build()
        WorkManager.getInstance(c)
            .enqueueUniqueWork("ring:$profile:$event", ExistingWorkPolicy.KEEP, job)
    }

    fun show(c: Context, profile: String, ring: CallOffer) {
        val ttl = ring.expires - System.currentTimeMillis()
        if (ttl <= 0) return
        val app = c.applicationContext as Untethered
        if (app.chatVisible || app.ongoingCall != null || app.account.profile != profile) return
        val nonce = UUID.randomUUID().toString()
        val vault = app.account.pushVault
        vault.write(
            "$profile-ring",
            JSONObject()
                .put("nonce", nonce)
                .put("room", ring.room)
                .put("event", ring.event)
                .put("caller", ring.caller)
                .put("member", ring.membership)
                .put("expires", ring.expires)
                .put("roomMention", ring.roomMention)
                .put("video", ring.video)
                .put("device", ring.device)
                .put("created", ring.created)
                .toString(),
        )
        val uri = Uri.fromParts("call", nonce, null)
        fun open(answer: Boolean) =
            PendingIntent.getActivity(
                c,
                if (answer) 2 else 1,
                Intent(c, MainActivity::class.java)
                    .setAction(OPEN_CALL)
                    .setData(uri)
                    .putExtra("answer", answer)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
        val decline =
            PendingIntent.getBroadcast(
                c,
                0,
                Intent(c, PushActionReceiver::class.java).setAction(DECLINE).setData(uri),
                PendingIntent.FLAG_IMMUTABLE,
            )
        val manager = c.getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(RINGS, "Incoming calls", NotificationManager.IMPORTANCE_HIGH)
                .apply {
                    setSound(
                        android.media.RingtoneManager.getDefaultUri(
                            android.media.RingtoneManager.TYPE_RINGTONE
                        ),
                        android.media.AudioAttributes.Builder()
                            .setUsage(android.media.AudioAttributes.USAGE_NOTIFICATION_RINGTONE)
                            .build(),
                    )
                }
        )
        val notice =
            Notification.Builder(c, RINGS)
                .setSmallIcon(R.drawable.yapwing)
                .setContentTitle(if (ring.video) "Incoming video call" else "Incoming voice call")
                .setContentText(c.getString(R.string.app_name))
                .setContentIntent(open(false))
                .setVisibility(Notification.VISIBILITY_PRIVATE)
                .setCategory(Notification.CATEGORY_CALL)
                .setTimeoutAfter(ttl)
                .setOnlyAlertOnce(true)
        // A CallStyle notice requires a foreground service or a full-screen
        // intent on some Android releases. Neither is needed until you answer.
        notice
            .addAction(Notification.Action.Builder(null, "Decline", decline).build())
            .addAction(
                Notification.Action.Builder(null, "Answer", open(true))
                    .apply { if (Build.VERSION.SDK_INT >= 31) setAuthenticationRequired(true) }
                    .build()
            )
        manager.notify(NOTICE, notice.build())
        // Replace only the room notification for this same event.
        if (
            manager.activeNotifications.any {
                it.tag == ring.room &&
                    it.id == 1 &&
                    it.notification.extras.getString("event") == ring.event
            }
        )
            manager.cancel(ring.room, 1)
    }

    @Synchronized
    fun takeOffer(c: Context, intent: Intent): CallOffer? {
        val account = (c.applicationContext as Untethered).account
        val profile = account.profile ?: return null
        val json = account.pushVault.read("$profile-ring")?.let(::JSONObject) ?: return null
        if (
            intent.data?.scheme != "call" ||
                intent.data?.schemeSpecificPart != json.getString("nonce")
        )
            return null
        account.pushVault.write("$profile-ring", null)
        c.getSystemService(NotificationManager::class.java).cancel(NOTICE)
        return CallOffer(
                json.getString("room"),
                json.getString("event"),
                json.getString("caller"),
                json.getString("member"),
                json.getLong("expires"),
                json.getBoolean("roomMention"),
                json.optString("device").takeIf { it.isNotBlank() },
                json.optLong("created", -1),
                json.getBoolean("video"),
            )
            .takeIf { it.expires > System.currentTimeMillis() }
    }
}

class PushActionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val account = (context.applicationContext as Untethered).account
        val profile = account.profile ?: return
        val data =
            when (intent.action) {
                PushActions.DECLINE -> {
                    val ring = PushActions.takeOffer(context, intent) ?: return
                    workDataOf(
                        "profile" to profile,
                        "room" to ring.room,
                        "decline" to ring.event,
                        "expires" to ring.expires,
                    )
                }
                PushActions.REPLY -> {
                    if (context.getSystemService(KeyguardManager::class.java).isDeviceLocked) return
                    val parts = intent.data?.pathSegments ?: return
                    if (parts.size != 3 || parts[0] != profile) return
                    val text =
                        RemoteInput.getResultsFromIntent(intent)
                            ?.getCharSequence("text")
                            ?.toString()
                            ?.takeIf { it.isNotBlank() } ?: return
                    val key = UUID.randomUUID().toString()
                    // WorkManager's database is not an encrypted message store.
                    account.pushVault.write(
                        "$profile-reply-$key",
                        JSONObject().put("text", text).toString(),
                    )
                    workDataOf(
                        "profile" to profile,
                        "room" to parts[1],
                        "event" to parts[2],
                        "reply" to key,
                    )
                }
                else -> return
            }
        val pending = goAsync()
        val operation =
            WorkManager.getInstance(context)
                .enqueue(OneTimeWorkRequestBuilder<PushEventWorker>().setInputData(data).build())
        operation.result.addListener({ pending.finish() }, context.mainExecutor)
    }
}

class PushEventWorker(c: Context, p: WorkerParameters) : CoroutineWorker(c, p) {
    override suspend fun doWork(): Result =
        withContext(Dispatchers.IO) {
            val app = applicationContext as Untethered
            val id = inputData.getString("profile") ?: return@withContext Result.failure()
            val rid = inputData.getString("room") ?: return@withContext Result.failure()
            val reply = inputData.getString("reply")?.let { "$id-reply-$it" }
            var retry = false
            try {
                if (id != app.account.profile) return@withContext Result.success()
                val c = app.account.restore() ?: return@withContext Result.success()
                if (id != app.account.profile) return@withContext Result.success()
                val room = c.getRoom(rid) ?: return@withContext Result.success()
                room.use { r ->
                    if (r.membership() != Membership.JOINED) return@use
                    val event = inputData.getString("event")
                    val decline = inputData.getString("decline")
                    when {
                        reply != null && event != null -> {
                            val payload =
                                app.account.pushVault.read(reply)?.let(::JSONObject) ?: return@use
                            // If Android killed us between enqueue and acknowledgment, the
                            // SDK may already own the send. Never enqueue that reply twice.
                            check(!payload.optBoolean("dispatching"))
                            r.timeline().use { t ->
                                messageEventContentFromMarkdown(payload.getString("text")).use {
                                    app.account.pushVault.write(
                                        reply,
                                        payload.put("dispatching", true).toString(),
                                    )
                                    t.sendReply(it, event).close()
                                }
                            }
                            val manager = app.getSystemService(NotificationManager::class.java)
                            if (
                                manager.activeNotifications.any {
                                    it.tag == rid &&
                                        it.id == 1 &&
                                        it.notification.extras.getString("event") == event
                                }
                            )
                                manager.cancel(rid, 1)
                        }
                        decline != null ->
                            if (inputData.getLong("expires", 0) > System.currentTimeMillis())
                                r.declineCall(decline)
                        event != null &&
                            !app.chatVisible &&
                            app.ongoingCall == null &&
                            System.currentTimeMillis() - inputData.getLong("received", 0) <
                                45_000 &&
                            app.account.pushVault.read("$id-push-off") == null -> {
                            val received = CompletableDeferred<CallOffer>()
                            val type = messageLikeEventTypeFromString(CALL_RING)
                            val me = c.userId()
                            val listener =
                                r.subscribeToMessageLikeEvents(
                                    type,
                                    object : RoomMessageLikeEventsListener {
                                        override fun onEvent(eventData: RoomMessageLikeEvent) {
                                            if (eventData.eventId == event)
                                                runCatching { CallSignal.offer(rid, me, eventData) }
                                                    .getOrNull()
                                                    ?.let(received::complete)
                                        }
                                    },
                                )
                            try {
                                app.account.sync(c, 0u)
                                for (sticky in
                                    r.stickyEvents().filter {
                                        it.eventId == event && it.encryptionInfo != null
                                    }) {
                                    val json = JSONObject(sticky.eventJson)
                                    if (json.optString("type") == CALL_RING)
                                        CallSignal.offer(
                                                rid,
                                                me,
                                                RoomMessageLikeEvent(
                                                    type,
                                                    event,
                                                    json.getString("sender"),
                                                    json.getLong("origin_server_ts").toULong(),
                                                    json.getJSONObject("content").toString(),
                                                    sticky.encryptionInfo,
                                                ),
                                            )
                                            ?.let(received::complete)
                                }
                                val offer = withTimeoutOrNull(1200) { received.await() }
                                if (offer != null) {
                                    CallController.validateCallOffer(c, offer)?.let {
                                        PushActions.show(app, id, it)
                                    }
                                    return@use
                                }
                            } finally {
                                listener.cancel()
                                listener.close()
                            }
                        }
                    }
                    if (event != null && reply == null && decline == null &&
                        app.account.pushVault.read("$id-push-off") == null) {
                        // UnifiedPush delivers IDs only. Resolve the matching event with
                        // this session's SDK after sync has had a chance to import keys.
                        r.loadOrFetchEvent(event).use preview@{ item ->
                            if (item.eventId() != event || item.senderId() == c.userId()) return@preview
                            val member = r.member(item.senderId())
                            val title = if (r.isDirect() && r.joinedMembersCount() <= 2u) null else r.displayName()
                            MatrixPush.updatePreview(app, id, rid, event,
                                item.preview(member?.displayName, member?.isNameAmbiguous == true, title),
                                item.threadRootEventId())
                        }
                    }
                    Unit
                }
                Result.success()
            } catch (e: CancellationException) {
                // WorkManager may restart a stopped worker. Keep the encrypted
                // reply and its dispatch flag so that restart cannot lose or repeat it.
                retry = true
                throw e
            } catch (e: Exception) {
                if (BuildConfig.DEBUG)
                    android.util.Log.w(
                        "PushEventWorker",
                        "${e.javaClass.simpleName} at ${e.stackTrace.take(4).joinToString()}",
                    )
                retry =
                    runAttemptCount < 2 &&
                        reply != null &&
                        id == app.account.profile &&
                        app.account.pushVault.read(reply)?.let {
                            !JSONObject(it).optBoolean("dispatching")
                        } == true
                if (!retry && reply != null && id == app.account.profile) {
                    val open =
                        PendingIntent.getActivity(
                            app,
                            0,
                            Intent(app, MainActivity::class.java)
                                .setAction(MatrixPush.OPEN_ROOM)
                                .setData(Uri.fromParts("room", rid, null))
                                .putExtra("profile", id)
                                .putExtra("event", inputData.getString("event")),
                            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
                        )
                    app.getSystemService(NotificationManager::class.java)
                        .notify(
                            rid,
                            1,
                            Notification.Builder(app, "messages")
                                .setSmallIcon(R.drawable.yapwing)
                                .setContentTitle(app.getString(R.string.app_name))
                                .setContentText(
                                    "Reply not confirmed. Open the conversation to check."
                                )
                                .setVisibility(Notification.VISIBILITY_PRIVATE)
                                .setContentIntent(open)
                                .setAutoCancel(true)
                                .build(),
                        )
                }
                if (retry) Result.retry() else Result.failure()
            } finally {
                if (reply != null && !retry) app.account.pushVault.write(reply, null)
            }
        }
}
