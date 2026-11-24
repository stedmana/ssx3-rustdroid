package io.github.stedmana.ssx3rustdroid

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder

/**
 * Keeps the app in the foreground while [DiscCopier] copies the disc image
 * (a few GB: a minute or more), with a progress notification and a Cancel
 * action. The copy itself runs on [DiscCopier]'s thread; this service only
 * follows it and stops when it ends.
 *
 * Without the notification permission (Android 13+, asked for when a copy
 * starts) the service still runs; its notification is just not shown.
 */
class CopyService : Service() {
    private val listener: (DiscCopier.State) -> Unit = { update(it) }
    private var lastPercent = -1

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_CANCEL) {
            DiscCopier.cancel()
            return START_NOT_STICKY
        }
        val n = notification(0, 0)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(ID, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } else {
            startForeground(ID, n)
        }
        DiscCopier.addListener(listener)
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        DiscCopier.removeListener(listener)
        super.onDestroy()
    }

    private fun update(s: DiscCopier.State) {
        when (s) {
            is DiscCopier.State.Running -> {
                val pct = if (s.total > 0) (s.done * 100 / s.total).toInt() else 0
                if (pct != lastPercent) {
                    lastPercent = pct
                    getSystemService(NotificationManager::class.java)?.notify(ID, notification(s.done, s.total))
                }
            }
            else -> {
                stopForeground(STOP_FOREGROUND_REMOVE)
                stopSelf()
            }
        }
    }

    private fun notification(done: Long, total: Long): Notification {
        val nm = getSystemService(NotificationManager::class.java)
        if (nm?.getNotificationChannel(CHANNEL) == null) {
            nm?.createNotificationChannel(
                NotificationChannel(CHANNEL, getString(R.string.copy_channel), NotificationManager.IMPORTANCE_LOW),
            )
        }
        val open = PendingIntent.getActivity(
            this, 0, Intent(this, LauncherActivity::class.java), PendingIntent.FLAG_IMMUTABLE,
        )
        val cancel = PendingIntent.getService(
            this, 1, Intent(this, CopyService::class.java).setAction(ACTION_CANCEL), PendingIntent.FLAG_IMMUTABLE,
        )
        val pct = if (total > 0) (done * 100 / total).toInt() else 0
        return Notification.Builder(this, CHANNEL)
            .setSmallIcon(android.R.drawable.stat_sys_download)
            .setContentTitle(getString(R.string.copy_title))
            .setContentText("%.2f / %.2f GB".format(done / 1e9, total / 1e9))
            .setProgress(100, pct, total <= 0)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(open)
            .addAction(Notification.Action.Builder(null, getString(R.string.cancel), cancel).build())
            .build()
    }

    companion object {
        private const val CHANNEL = "copy"
        private const val ID = 1
        private const val ACTION_CANCEL = "cancel"

        fun start(context: Context) {
            context.startForegroundService(Intent(context, CopyService::class.java))
        }
    }
}
