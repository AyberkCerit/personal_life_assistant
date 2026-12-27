package dev.ayberkcerit.pla.runtime

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.BatteryManager
import android.os.Handler
import android.os.HandlerThread
import android.os.IBinder
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.ServiceCompat
import dev.ayberkcerit.pla.Headless
import dev.ayberkcerit.pla.MainActivity
import dev.ayberkcerit.pla.R
import dev.ayberkcerit.pla.runtime.plugin.Power
import dev.ayberkcerit.pla.widget.TodayWidget
import org.json.JSONObject

/**
 * The `dataSync` foreground service (mobile spec §8.2, İK-19; MOB-BG-001, -003, -006, -007): while
 * it runs, the model may finish this device's edits after PLA goes to the background. The worker
 * asks for it (runtime plugin), and so does leaving PLA before a question is answered; it reads the phone every ten seconds and hands the reading to Rust,
 * which pauses model work or says the session is over. Stop on the notification, Android's time
 * limit (`onTimeout`) and an empty queue all end it; what is left stays queued for the next one.
 */
class PlaRuntimeService : Service() {
  private var worker: HandlerThread? = null
  private var handler: Handler? = null
  private var texts: JSONObject? = null
  private var stopped = false

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    if (intent?.action == RuntimeNotice.ACTION_STOP) {
      finish("user")
      return START_NOT_STICKY
    }
    if (worker != null) return START_NOT_STICKY // already running: the worker asked again
    val answer = JSONObject(Headless.runtimeStarted(Headless.dataDir(this)))
    val t = answer.optJSONObject("ok")
    if (t == null) { // no vault to work on
      stopSelf()
      return START_NOT_STICKY
    }
    texts = t
    NotificationManagerCompat.from(this).createNotificationChannel(
      NotificationChannel(RuntimeNotice.CHANNEL, t.getString("channel"), NotificationManager.IMPORTANCE_LOW)
    )
    ServiceCompat.startForeground(this, RuntimeNotice.NOTIFICATION_ID, notification(t.getString("title"), ""), ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
    val thread = HandlerThread("pla-runtime").also { it.start() }
    worker = thread
    handler = Handler(thread.looper).also { it.post(::read) }
    return START_NOT_STICKY // after the process dies the queue waits for PLA to be in front again
  }

  /** One reading: Rust applies it and says whether the session is over. */
  private fun read() {
    if (stopped) return
    val power = getSystemService(Context.POWER_SERVICE) as PowerManager
    val battery = getSystemService(Context.BATTERY_SERVICE) as BatteryManager
    val state = RuntimeNotice.stateJson(
      power.getThermalHeadroom(10),
      power.currentThermalStatus,
      battery.getIntProperty(BatteryManager.BATTERY_PROPERTY_CAPACITY),
      Power.plugged(this),
    )
    val answer = JSONObject(Headless.runtimeState(Headless.dataDir(this), state)).optJSONObject("ok")
    if (answer == null || answer.getJSONObject("progress").getBoolean("finished")) {
      finish("done")
      return
    }
    NotificationManagerCompat.from(this).let { manager ->
      if (manager.areNotificationsEnabled()) manager.notify(RuntimeNotice.NOTIFICATION_ID, notification(answer.getString("title"), answer.getString("text")))
    }
    handler?.postDelayed(::read, RuntimeNotice.SAMPLE_MILLIS)
  }

  /** MOB-BG-007: Android's daily foreground-service time ran out; stop at once. */
  override fun onTimeout(startId: Int, fgsType: Int) {
    finish("timeout")
  }

  override fun onDestroy() {
    finish("done")
    super.onDestroy()
  }

  /** Tells Rust (the model stops at the next block), then leaves the foreground. Once. */
  @Synchronized
  private fun finish(reason: String) {
    if (stopped) return
    stopped = true
    Headless.runtimeStop(Headless.dataDir(this), reason)
    handler?.removeCallbacksAndMessages(null)
    worker?.quitSafely()
    ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
    stopSelf()
    // MOB-WDG-003: the notes just read may have brought tasks. Not here on this thread: it may be the
    // main one, and Android wants the service gone at once.
    TodayWidget.refreshLater(this)
  }

  private fun notification(title: String, text: String) =
    NotificationCompat.Builder(this, RuntimeNotice.CHANNEL)
      .setSmallIcon(R.drawable.ic_stat_pla)
      .setContentTitle(title)
      .setContentText(text)
      .setOngoing(true)
      .setOnlyAlertOnce(true)
      .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
      .setContentIntent(
        PendingIntent.getActivity(
          this, 0, Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), PendingIntent.FLAG_IMMUTABLE
        )
      )
      .addAction(
        0, texts?.optString("stop") ?: "Stop",
        PendingIntent.getService(
          this, 1, Intent(this, PlaRuntimeService::class.java).setAction(RuntimeNotice.ACTION_STOP), PendingIntent.FLAG_IMMUTABLE
        )
      )
      .build()
}
