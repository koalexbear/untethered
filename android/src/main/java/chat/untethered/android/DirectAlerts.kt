package chat.untethered.android

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.util.Log
import androidx.compose.runtime.snapshotFlow
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.collectLatest
import org.matrix.rustcomponents.sdk.*

/** Fallback for phones without usable push. Use the same Matrix client, rules and
 * sync token as the chat UI; never have two independent consumers of /sync. */
class DirectAlerts : Service() {
    private val app get() = application as Untethered
    private val scope = MainScope()
    private var running: Job? = null

    override fun onBind(intent: Intent?) = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val manager = getSystemService(NotificationManager::class.java)
        val account = app.account
        val id = account.profile
        if (id == null || account.pushVault.read("$id-direct-alerts") == null ||
            !manager.areNotificationsEnabled()) {
            stopSelf()
            return START_NOT_STICKY
        }
        if (app.directProfile == id && running?.isActive == true) return START_STICKY
        manager.createNotificationChannel(NotificationChannel(
            SERVICE_CHANNEL, "Direct alert connection", NotificationManager.IMPORTANCE_LOW).apply {
            description = "Connection and reconnect status only. Message alerts use the Messages category."
            setShowBadge(false)
        })
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE)
        val notice = Notification.Builder(this, SERVICE_CHANNEL)
            .setSmallIcon(R.drawable.yapwing)
            .setContentTitle("Direct alerts")
            .setContentText("Listening for Matrix messages")
            .setContentIntent(open)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setCategory(Notification.CATEGORY_SERVICE)
        startForeground(SERVICE_ID, notice.build())
        running?.cancel()
        app.directProfile = id
        running = scope.launch {
            var retryMs = 1000L
            while (isActive && app.directProfile == id) {
                try {
                    val client = account.restore() ?: break
                    if (account.profile != id) break
                    account.listenForAlerts(client, id)
                    // ChatModel already syncs during calls and while visible. Cancel a
                    // background long-poll promptly when the user returns to the inbox.
                    snapshotFlow { app.chatVisible || app.ongoingCall != null }.collectLatest { hasUiSync ->
                        if (hasUiSync) return@collectLatest
                        account.syncedFromPush.set(true)
                        while (isActive && app.directProfile == id) {
                            account.sync(client, 30_000u)
                            if (retryMs > 1000L) {
                                manager.notify(SERVICE_ID, notice.setContentText("Listening for Matrix messages").build())
                                retryMs = 1000L
                            }
                        }
                    }
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    if (id != account.profile) break
                    if ((e as? ClientException.MatrixApi)?.kind is ErrorKind.UnknownToken) {
                        account.pushVault.write("$id-direct-alerts", null)
                        account.pushVault.write("$id-push-status", "This Matrix session was revoked. Sign in again to receive alerts.")
                        break
                    }
                    if (retryMs == 1000L)
                        manager.notify(SERVICE_ID, notice.setContentText("Reconnecting to your homeserver…").build())
                    delay(retryMs)
                    retryMs = (retryMs * 2).coerceAtMost(30_000L)
                }
            }
            stopSelf(startId)
        }
        return START_STICKY
    }

    override fun onDestroy() {
        scope.cancel()
        app.directProfile = null
        super.onDestroy()
    }

    companion object {
        internal const val SERVICE_CHANNEL = "direct-alerts"
        private const val SERVICE_ID = 8246

        fun start(context: Context, id: String) {
            val app = context.applicationContext as Untethered
            if (app.account.profile != id || app.directProfile == id) return
            val vault = app.account.pushVault
            if (vault.read("$id-direct-alerts") == null) {
                vault.write("$id-push-off", null)
                vault.write("$id-direct-alerts", "on")
            }
            try {
                context.startForegroundService(Intent(context, DirectAlerts::class.java))
            } catch (e: RuntimeException) {
                if (e !is IllegalStateException && e !is SecurityException) throw e
                vault.write("$id-direct-alerts", null)
                vault.write("$id-push-status", "Android couldn’t start direct alerts. Try again with the app open.")
            }
        }

        fun stop(context: Context, id: String) {
            val app = context.applicationContext as Untethered
            app.account.pushVault.write("$id-direct-alerts", null)
            if (app.directProfile == id) {
                app.directProfile = null
                context.stopService(Intent(context, DirectAlerts::class.java))
            }
        }
    }
}

internal class DirectListener(
    private val app: Untethered,
    private val profile: String,
    private val user: String,
) : SyncNotificationListener {
    override fun onNotification(notification: NotificationItem, roomId: String) {
        try {
            if (app.directProfile != profile || app.chatResumed) return
            val event = (notification.event as? NotificationEvent.Timeline)?.event ?: return
            if (event.senderId() == user || notification.actions?.none { it is Action.Notify } == true) return
            val sender = notification.senderInfo
            val room = notification.roomInfo
            val title = room.displayName.takeUnless { (room.isDirect || room.isDm) && room.joinedMembersCount <= 2u }
            MatrixPush.post(app, profile, roomId, event.eventId(),
                event.preview(sender.displayName, sender.isNameAmbiguous, title),
                event.threadRootEventId() ?: notification.threadId)
        } catch (e: Exception) {
            // Never propagate an Android notification failure through the native SDK callback.
            Log.w("DirectAlerts", "Couldn’t post alert: ${e.javaClass.simpleName}")
        } finally {
            notification.destroy()
        }
    }
}
