package io.github.xiecheesejohn.copym

import android.Manifest
import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.IBinder
import android.service.quicksettings.TileService
import android.util.Log
import android.widget.Toast
import androidx.core.content.ContextCompat
import androidx.core.content.IntentCompat
import kotlin.concurrent.thread

private const val TAG = "copym"
private const val BOOT_NOTIFICATION = 2

private fun openCopym(ctx: Context): PendingIntent = PendingIntent.getActivity(
    ctx, 0, Intent(ctx, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE,
)

/** Resume background sync after a reboot or an update, only by request. */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val action = intent.action
        if (action != Intent.ACTION_BOOT_COMPLETED && action != Intent.ACTION_MY_PACKAGE_REPLACED) return
        try {
            val prefs = Prefs(context)
            if (!prefs.startOnBoot || !prefs.backgroundSync) return
            // Android 15 forbids starting a dataSync service from BOOT_COMPLETED.
            if (action == Intent.ACTION_BOOT_COMPLETED && Build.VERSION.SDK_INT >= 35) {
                Log.i(TAG, "Boot requires user interaction for dataSync on Android 15+")
                promptToResume(context)
            } else {
                SyncService.start(context)
            }
        } catch (e: Exception) {
            Log.w(TAG, "Could not resume sync after $action", e)
        }
    }

    private fun promptToResume(ctx: Context) {
        if (Build.VERSION.SDK_INT >= 33 && ctx.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            Log.w(TAG, "Boot notification disabled. Open copym to resume sync.")
            return
        }
        val nm = checkNotNull(ctx.getSystemService(NotificationManager::class.java))
        val channel = "boot"
        nm.createNotificationChannel(NotificationChannel(channel, tr("开机自启", "Start on boot"), NotificationManager.IMPORTANCE_DEFAULT))
        val n = Notification.Builder(ctx, channel)
            .setSmallIcon(R.drawable.ic_stat)
            .setContentTitle(tr("恢复 copym 后台同步", "Resume copym background sync"))
            .setContentText(tr("点按打开 copym，继续同步剪贴板", "Tap to open copym and resume clipboard sync"))
            .setContentIntent(openCopym(ctx))
            .setAutoCancel(true)
            .build()
        nm.notify(BOOT_NOTIFICATION, n)
    }
}

/**
 * Optional foreground service that keeps the process (and so the sync
 * engine) alive while the app is in the background.
 */
class SyncService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_QUIT) {
            // "退出" in the notification: stop syncing and end the process.
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf()
            android.os.Process.killProcess(android.os.Process.myPid())
            return START_NOT_STICKY
        }
        try {
            val n = notification()
            if (Build.VERSION.SDK_INT >= 29) {
                startForeground(1, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
            } else {
                startForeground(1, n)
            }
            Core.init(this)
            if (Core.ready) return START_STICKY
            Log.w(TAG, "Could not initialize sync: ${Core.error}")
        } catch (e: Exception) {
            // Promotion can be refused even after startForegroundService succeeded.
            Log.w(TAG, "Could not run sync in the foreground", e)
        }
        stopSelf()
        return START_NOT_STICKY
    }

    private fun notification(): Notification {
        val nm = checkNotNull(getSystemService(NotificationManager::class.java))
        nm.cancel(BOOT_NOTIFICATION)
        nm.createNotificationChannel(NotificationChannel(CHANNEL, tr("后台同步", "Background sync"), NotificationManager.IMPORTANCE_MIN))
        return Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat)
            .setContentTitle(tr("copym 正在同步", "copym is syncing"))
            .setContentText(tr("局域网剪贴板同步在后台运行", "LAN clipboard sync is running in the background"))
            .setContentIntent(openCopym(this))
            .addAction(
                Notification.Action.Builder(
                    null,
                    tr("退出", "Quit"),
                    PendingIntent.getService(
                        this, 1, Intent(this, SyncService::class.java).setAction(ACTION_QUIT), PendingIntent.FLAG_IMMUTABLE,
                    ),
                ).build(),
            )
            .setOngoing(true)
            .build()
    }

    /** Android 15 limits dataSync services to 6 h a day. */
    override fun onTimeout(startId: Int, fgsType: Int) {
        stopSelf()
    }

    companion object {
        private const val CHANNEL = "sync"
        private const val ACTION_QUIT = "io.github.xiecheesejohn.copym.QUIT"
        fun start(ctx: Context) {
            try {
                ContextCompat.startForegroundService(ctx, Intent(ctx, SyncService::class.java))
            } catch (e: Exception) {
                // Includes ForegroundServiceStartNotAllowedException (12+) and SecurityException.
                Log.w(TAG, "Could not start the sync service", e)
            }
        }

        fun stop(ctx: Context) {
            ctx.stopService(Intent(ctx, SyncService::class.java))
        }
    }
}

/** Quick-settings tile: save the current clipboard into copym. */
class CaptureTileService : TileService() {
    override fun onClick() {
        val intent = Intent(this, CaptureActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        if (Build.VERSION.SDK_INT >= 34) {
            startActivityAndCollapse(PendingIntent.getActivity(this, 0, intent, PendingIntent.FLAG_IMMUTABLE))
        } else {
            @Suppress("DEPRECATION")
            startActivityAndCollapse(intent)
        }
    }
}

/**
 * Invisible activity. Handles "share to copym" (text or image) and, when
 * started from the tile, reads the clipboard once it has window focus.
 */
class CaptureActivity : Activity() {
    private var waitingForFocus = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        Core.init(this)
        if (intent?.action == Intent.ACTION_SEND) {
            val text = intent.getStringExtra(Intent.EXTRA_TEXT)
            val uri = IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java)
            val app = applicationContext
            thread {
                val msg = when {
                    uri != null && intent.type?.startsWith("image/") == true -> Clip.saveImage(app, uri)
                    !text.isNullOrEmpty() -> Clip.saveText(text)
                    else -> tr("没有可保存的内容", "Nothing to save")
                }
                // Finish only afterwards: the URI grant lives as long as this activity.
                runOnUiThread {
                    Toast.makeText(app, msg, Toast.LENGTH_SHORT).show()
                    finish()
                }
            }
        } else {
            waitingForFocus = true
        }
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (!hasFocus || !waitingForFocus) return
        waitingForFocus = false
        val snap = Clip.snapshot(this)
        val app = applicationContext
        thread {
            val msg = Clip.save(app, snap, force = true)
            if (msg != null) android.os.Handler(app.mainLooper).post { Toast.makeText(app, msg, Toast.LENGTH_SHORT).show() }
        }
        finish()
    }
}
