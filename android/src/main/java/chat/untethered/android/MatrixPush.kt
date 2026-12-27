package chat.untethered.android

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.work.*
import kotlinx.coroutines.CancellationException
import org.json.JSONObject
import org.json.JSONArray
import org.matrix.rustcomponents.sdk.*
import org.unifiedpush.android.connector.*
import org.unifiedpush.android.connector.data.PushEndpoint
import org.unifiedpush.android.connector.data.PushMessage

/** A distributor can wake this service even when no Activity or Matrix sync is running. */
class MatrixPush : PushService() {
    private val account get() = (application as Untethered).account

    override fun onNewEndpoint(endpoint: PushEndpoint, instance: String) {
        if (instance != account.profile || account.pushVault.read("$instance-push-off") != null) return
        account.pushVault.write("$instance-endpoint", endpoint.url)
        PushRegistration.enqueue(this, instance)
    }

    override fun onRegistrationFailed(reason: FailedReason, instance: String) {
        if (instance == account.profile)
            account.pushVault.write("$instance-push-status", when (reason) {
                FailedReason.ACTION_REQUIRED -> "Open the distributor and enable UnifiedPush, then register again."
                FailedReason.NETWORK -> "The distributor couldn’t connect. Check the network and register again."
                FailedReason.VAPID_REQUIRED -> "This distributor requires a VAPID key. Choose a Matrix-compatible distributor."
                FailedReason.INTERNAL_ERROR -> "Distributor registration failed. Try registering again."
            })
    }

    override fun onUnregistered(instance: String) {
        if (instance != account.profile) return
        account.pushVault.write("$instance-endpoint", null)
        PushRegistration.enqueue(this, instance)
    }

    override fun onMessage(message: PushMessage, instance: String) {
        if (instance != account.profile || account.pushVault.read("$instance-push-off") != null ||
            account.pushVault.read("$instance-registered") == null) return
        val json = runCatching { JSONObject(message.content.decodeToString()) }.getOrNull() ?: return
        val payload = json.optJSONObject("notification") ?: json
        val room = payload.optString("room_id").takeIf { it.startsWith("!") } ?: return
        val event = payload.optString("event_id").takeIf { it.startsWith('$') && it.length <= 1024 } ?: return
        post(application as Untethered, instance, room, event)
    }

    companion object {
        const val OPEN_ROOM = "chat.untethered.android.OPEN_ROOM"
        const val CHANNEL = "messages"

        fun channel(context: Context) {
            context.getSystemService(NotificationManager::class.java).createNotificationChannel(
                NotificationChannel(CHANNEL, "Messages", NotificationManager.IMPORTANCE_DEFAULT))
        }

        private fun openRoom(app: Untethered, instance: String, room: String, event: String, thread: String?): PendingIntent {
            val intent = Intent(app, MainActivity::class.java)
                .setAction(OPEN_ROOM).setData(Uri.fromParts("room", room, null))
                .putExtra("profile", instance)
                .putExtra("event", event)
                .putExtra("thread", thread)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
            return PendingIntent.getActivity(app, 0, intent,
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        }

        // A distributor and an in-flight direct sync can overlap while switching modes.
        @Synchronized
        internal fun post(app: Untethered, instance: String, room: String, event: String,
                          preview: MessagePreview? = null, thread: String? = null) {
            val account = app.account
            if (account.profile != instance || account.pushVault.read("$instance-push-off") != null) return
            val recentKey = "$instance-push-events"
            val recent = JSONArray(account.pushVault.read(recentKey) ?: "[]")
            if ((0 until recent.length()).any { recent.optString(it) == event }) return
            val manager = app.getSystemService(NotificationManager::class.java)
            if (!manager.areNotificationsEnabled()) return
            channel(app)
            val open = openRoom(app, instance, room, event, thread)
            val redacted = Notification.Builder(app, CHANNEL)
                .setSmallIcon(R.drawable.yapwing)
                .setContentTitle(app.getString(R.string.app_name)).setContentText("New message").build()
            val notification = Notification.Builder(app, CHANNEL)
                .setSmallIcon(R.drawable.yapwing)
                .setGroup(room)
                .addExtras(android.os.Bundle().apply { putString("event", event) })
                .setCategory(Notification.CATEGORY_MESSAGE)
                .setVisibility(Notification.VISIBILITY_PRIVATE).setPublicVersion(redacted)
                .setContentIntent(open).setAutoCancel(true)
                .addAction(PushActions.reply(app, instance, room, event))
            if (preview != null) {
                val previous = manager.activeNotifications.firstOrNull { it.tag == room && it.id == 1 }
                notification.setStyle(preview.style(app, previous?.notification))
            } else {
                notification.setContentTitle(app.getString(R.string.app_name)).setContentText("New message")
            }
            manager.notify(room, 1, notification.build())
            if (recent.length() >= 128) recent.remove(0)
            account.pushVault.write(recentKey, recent.put(event).toString())
            if (preview == null) PushActions.resolveEvent(app, instance, room, event)
        }

        // Check the event under the same lock as post/updatePreview. A newer
        // alert may have replaced this room's notification during the receipt.
        @Synchronized
        internal fun dismissRead(context: Context, room: String, lines: List<ChatLine>) {
            val manager = context.getSystemService(NotificationManager::class.java)
            val current = manager.activeNotifications.firstOrNull { it.tag == room && it.id == 1 } ?: return
            val event = current.notification.extras.getString("event") ?: return
            if (lines.any { it.sourceRoom == room && it.eventId == event }) manager.cancel(room, 1)
        }

        /** A slow push lookup must not resurrect a dismissed notification or replace a newer one. */
        @Synchronized
        internal fun updatePreview(app: Untethered, instance: String, room: String, event: String,
                                   preview: MessagePreview, thread: String?) {
            if (app.account.profile != instance || app.account.pushVault.read("$instance-push-off") != null) return
            val manager = app.getSystemService(NotificationManager::class.java)
            val current = manager.activeNotifications.firstOrNull {
                it.tag == room && it.id == 1 && it.notification.extras.getString("event") == event
            } ?: return
            val updated = Notification.Builder.recoverBuilder(app, current.notification)
                .setContentIntent(openRoom(app, instance, room, event, thread))
                .setOnlyAlertOnce(true).setStyle(preview.style(app, null)).build()
            manager.notify(room, 1, updated)
        }

        fun forget(context: Context, id: String) {
            DirectAlerts.stop(context, id)
            UnifiedPush.unregister(context, id)
            val vault = (context.applicationContext as Untethered).account.pushVault
            vault.removePrefix("$id-reply-")
            for (field in listOf("endpoint", "registered", "push-status", "push-off", "push-events", "ring")) vault.write("$id-$field", null)
            context.getSystemService(NotificationManager::class.java).cancelAll()
        }

        fun disable(context: Context, id: String) {
            val vault = (context.applicationContext as Untethered).account.pushVault
            vault.write("$id-push-off", "yes")
            DirectAlerts.stop(context, id)
            vault.write("$id-endpoint", null)
            vault.write("$id-ring",null)
            vault.write("$id-push-status", "Notifications disabled.")
            UnifiedPush.unregister(context, id)
            context.getSystemService(NotificationManager::class.java).cancelAll()
            PushRegistration.enqueue(context, id)
        }
    }
}

class PushRegistration(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        val id = inputData.getString("profile") ?: return Result.failure()
        val account = (applicationContext as Untethered).account
        if (account.profile != id) return Result.success()
        val vault = account.pushVault
        val desired = vault.read("$id-endpoint")
        val old = vault.read("$id-registered")
        if (desired == null && old == null) {
            vault.write("$id-push-status", "Notifications disabled.")
            return Result.success()
        }
        return try {
            val client = account.restore() ?: return Result.success()
            if (account.profile != id) return Result.success()
            if (desired != null) {
                val endpoint = Uri.parse(desired)
                if (!endpoint.allowedServer()) {
                    if (old != null) client.deletePusher(PusherIdentifiers(old, APP_ID))
                    vault.write("$id-registered", null)
                    vault.write("$id-push-status", "This distributor returned a non-HTTPS endpoint. In ntfy, set Default server to an HTTPS Matrix gateway, disable notifications here, then enable them again.")
                    return Result.failure()
                }
                // ntfy and other Matrix-compatible distributors expose a gateway on the push origin.
                val gateway = endpoint.buildUpon().path("/_matrix/push/v1/notify").clearQuery().fragment(null).build()
                client.setPusher(PusherIdentifiers(desired, APP_ID),
                    PusherKind.Http(HttpPusherData(gateway.toString(), PushFormat.EVENT_ID_ONLY, null)),
                    applicationContext.getString(R.string.app_name), "Android", null, "en", false)
            }
            if (old != null && old != desired) client.deletePusher(PusherIdentifiers(old, APP_ID))
            if (account.profile == id) {
                vault.write("$id-registered", desired)
                vault.write("$id-push-status", if (desired == null) "Notifications disabled." else "Notifications registered.")
            }
            Result.success()
        } catch (e: CancellationException) { throw e }
        catch (e: Exception) {
            if (account.profile != id) return Result.success()
            if ((e as? ClientException.MatrixApi)?.kind is ErrorKind.UnknownToken) {
                vault.write("$id-push-off", "yes")
                vault.write("$id-registered", null)
                vault.write("$id-push-status", "This Matrix session was revoked. Sign in again to receive notifications.")
                applicationContext.getSystemService(NotificationManager::class.java).cancelAll()
                return Result.failure()
            }
            vault.write("$id-push-status", "Couldn’t register the Matrix push gateway.")
            Result.retry()
        }
    }

    companion object {
        private const val APP_ID = BuildConfig.APPLICATION_ID
        fun enqueue(context: Context, id: String) {
            val request = OneTimeWorkRequestBuilder<PushRegistration>().setInputData(workDataOf("profile" to id))
                .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build()).build()
            WorkManager.getInstance(context).enqueueUniqueWork("push-$id", ExistingWorkPolicy.APPEND_OR_REPLACE, request)
        }
    }
}
