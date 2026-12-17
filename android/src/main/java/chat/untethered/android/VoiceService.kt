package chat.untethered.android

import android.app.*
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder

class VoiceService : Service() {
    private var call: String? = null
    private var notification: Notification? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val id = intent?.getStringExtra("call")
        if (intent?.action == END) {
            if (id != null) hangup?.invoke(id)
            return START_NOT_STICKY
        }
        if (intent?.action == STOP_SHARE) {
            if (id != null) stopShare?.invoke(id)
            return START_NOT_STICKY
        }
        if (id == null || hangup == null) {
            stopSelf()
            return START_NOT_STICKY
        }
        call = id
        val channel = "voice-calls"
        getSystemService(NotificationManager::class.java)
            .createNotificationChannel(
                NotificationChannel(channel, "Ongoing calls", NotificationManager.IMPORTANCE_LOW)
            )
        val open =
            PendingIntent.getActivity(
                this,
                0,
                Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
                PendingIntent.FLAG_IMMUTABLE,
            )
        val stop =
            PendingIntent.getService(
                this,
                0,
                Intent(this, VoiceService::class.java).setAction(END).putExtra("call", id),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
        val notice =
            Notification.Builder(this, channel)
                .setSmallIcon(R.drawable.yapwing)
                .setContentTitle("${getString(R.string.app_name)} voice call")
                .setOngoing(true)
                .setCategory(Notification.CATEGORY_CALL)
                .setContentIntent(open)
                .addAction(Notification.Action.Builder(null, "Hang up", stop).build())
                .build()
        notification = notice
        foreground(false)
        current = this
        return START_NOT_STICKY
    }

    private fun foreground(camera: Boolean) {
        val notice = checkNotNull(notification)
        if (Build.VERSION.SDK_INT >= 30) {
            val type =
                ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE or
                    (if (camera) ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA else 0)
            startForeground(8243, notice, type)
        } else startForeground(8243, notice)
    }

    override fun onDestroy() {
        if (current === this) current = null
        call?.let { hangup?.invoke(it) }
        super.onDestroy()
    }

    companion object {
        private var current: VoiceService? = null

        internal fun camera(token: String, on: Boolean) {
            val service = checkNotNull(current?.takeIf { it.call == token })
            service.foreground(on)
        }

        private const val END = "chat.untethered.android.END_CALL"
        private const val STOP_SHARE = "chat.untethered.android.STOP_SHARE"
        internal var hangup: ((String) -> Unit)? = null
        internal var stopShare: ((String) -> Unit)? = null

        internal fun projectionNotice(app: Application, token: String): Notification {
            val channel = "screen-sharing"
            app.getSystemService(NotificationManager::class.java)
                .createNotificationChannel(
                    NotificationChannel(
                        channel,
                        "Screen sharing",
                        NotificationManager.IMPORTANCE_LOW,
                    )
                )
            val stop =
                PendingIntent.getService(
                    app,
                    0,
                    Intent(app, VoiceService::class.java)
                        .setAction(STOP_SHARE)
                        .putExtra("call", token),
                    PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
                )
            return Notification.Builder(app, channel)
                .setSmallIcon(R.drawable.yapwing)
                .setContentTitle("${app.getString(R.string.app_name)} is sharing your screen")
                .setOngoing(true)
                .addAction(Notification.Action.Builder(null, "Stop sharing", stop).build())
                .build()
        }
    }
}
