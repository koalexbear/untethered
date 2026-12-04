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
import org.matrix.rustcomponents.sdk.*
import org.unifiedpush.android.connector.*
import org.unifiedpush.android.connector.data.PushEndpoint
import org.unifiedpush.android.connector.data.PushMessage

/** A distributor can wake this service even when no Activity or Matrix sync is running. */
class MatrixPush : PushService() {
    private val account get() = (application as Untethered).account

    override fun onNewEndpoint(endpoint: PushEndpoint, instance: String) {
        if (instance != account.profile) return
        account.pushVault.write("$instance-endpoint", endpoint.url)
        PushRegistration.enqueue(this, instance)
    }

    override fun onRegistrationFailed(reason: FailedReason, instance: String) {
        if (instance == account.profile)
            account.pushVault.write("$instance-push-status", "Distributor registration failed.")
    }

    override fun onUnregistered(instance: String) {
        if (instance != account.profile) return
        account.pushVault.write("$instance-endpoint", null)
        PushRegistration.enqueue(this, instance)
    }

    override fun onMessage(message: PushMessage, instance: String) {
        if (instance != account.profile) return
        val json = runCatching { JSONObject(message.content.decodeToString()) }.getOrNull() ?: return
        val payload = json.optJSONObject("notification") ?: json
        val room = payload.optString("room_id").takeIf { it.startsWith("!") } ?: return
        val manager = getSystemService(NotificationManager::class.java)
        if (!manager.areNotificationsEnabled()) return
        manager.createNotificationChannel(NotificationChannel(CHANNEL, "Messages", NotificationManager.IMPORTANCE_DEFAULT))
        val intent = Intent(this, MainActivity::class.java)
            .setAction(OPEN_ROOM).setData(Uri.fromParts("room", room, null))
            .putExtra("profile", instance)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        val open = PendingIntent.getActivity(this, 0, intent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        // Do not display untrusted push text or wake the encrypted store for a preview.
        val notification = Notification.Builder(this, CHANNEL)
            .setSmallIcon(android.R.drawable.stat_notify_chat)
            .setGroup(room)
            .setContentTitle("Untethered").setContentText("New activity in a room")
            .setContentIntent(open).setAutoCancel(true).build()
        manager.notify(room, 1, notification)
    }

    companion object {
        const val OPEN_ROOM = "chat.untethered.android.OPEN_ROOM"
        private const val CHANNEL = "messages"

        fun forget(context: Context, id: String) {
            UnifiedPush.unregister(context, id)
            val vault = (context.applicationContext as Untethered).account.pushVault
            for (field in listOf("endpoint", "registered", "push-status")) vault.write("$id-$field", null)
            context.getSystemService(NotificationManager::class.java).cancelAll()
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
        if (desired == old) return Result.success()
        return try {
            val client = account.restore() ?: return Result.success()
            if (account.profile != id) return Result.success()
            if (desired != null) {
                val endpoint = Uri.parse(desired)
                if (!endpoint.allowedServer()) {
                    vault.write("$id-push-status", "The push distributor must provide an HTTPS endpoint.")
                    return Result.failure()
                }
                // ntfy and other Matrix-compatible distributors expose a gateway on the push origin.
                val gateway = endpoint.buildUpon().path("/_matrix/push/v1/notify").clearQuery().fragment(null).build()
                client.setPusher(PusherIdentifiers(desired, APP_ID),
                    PusherKind.Http(HttpPusherData(gateway.toString(), PushFormat.EVENT_ID_ONLY, null)),
                    "Untethered", "Android", null, "en", false)
            }
            if (old != null) client.deletePusher(PusherIdentifiers(old, APP_ID))
            if (account.profile == id) {
                vault.write("$id-registered", desired)
                vault.write("$id-push-status", if (desired == null) "Notifications disabled." else "Notifications registered.")
            }
            Result.success()
        } catch (e: CancellationException) { throw e }
        catch (_: Exception) {
            vault.write("$id-push-status", "Couldn’t register the Matrix push gateway.")
            Result.retry()
        }
    }

    companion object {
        private const val APP_ID = "chat.untethered.android"
        fun enqueue(context: Context, id: String) {
            val request = OneTimeWorkRequestBuilder<PushRegistration>().setInputData(workDataOf("profile" to id))
                .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build()).build()
            WorkManager.getInstance(context).enqueueUniqueWork("push-$id", ExistingWorkPolicy.APPEND_OR_REPLACE, request)
        }
    }
}
