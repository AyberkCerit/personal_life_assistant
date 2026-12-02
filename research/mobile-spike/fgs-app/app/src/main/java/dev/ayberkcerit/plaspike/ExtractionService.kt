package dev.ayberkcerit.plaspike

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.IBinder
import android.util.Log
import java.util.concurrent.atomic.AtomicBoolean

/** dataSync foreground service (spec §8.2, interactive channel). */
class ExtractionService : Service() {
    private val stop = AtomicBoolean(false)

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val nm = getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel("work", "Background work", NotificationManager.IMPORTANCE_LOW))
        val n = Notification.Builder(this, "work").setContentTitle("PLA spike").setContentText("Extraction run")
            .setSmallIcon(android.R.drawable.stat_sys_download).setOngoing(true).build()
        startForeground(1, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        val model = intent?.getStringExtra("model") ?: "gemma-4-E2B-it-Q3_K_M.gguf"
        val threads = intent?.getIntExtra("threads", 4) ?: 4
        val minutes = intent?.getIntExtra("minutes", 10) ?: 10
        Thread {
            try {
                val csv = Runner(this, "fgs", stop).run(model, threads, minutes * 60)
                Log.i(TAG, "done: $csv")
            } catch (e: Exception) {
                Log.e(TAG, "run failed", e)
            } finally {
                stopSelf()
            }
        }.start()
        return START_NOT_STICKY
    }

    /** Android 15+: the dataSync time limit (spec MOB-BG-007). */
    override fun onTimeout(startId: Int, fgsType: Int) {
        Log.w(TAG, "onTimeout fgsType=$fgsType")
        stop.set(true)
        stopSelf()
    }

    override fun onDestroy() {
        stop.set(true)
    }

    companion object { const val TAG = "PlaSpike" }
}
