package dev.ayberkcerit.pla.alarms

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Build
import android.util.Log
import dev.ayberkcerit.pla.Headless
import dev.ayberkcerit.pla.widget.TodayWidget
import java.time.ZoneId
import java.time.ZonedDateTime
import org.json.JSONObject

/**
 * Sets PLA's two alarms (mobile spec §10, İK-07): the next reminder, and the day change at 00:05
 * that makes the day's routine tasks (MOB-NTF-008). Both PendingIntents are fixed, so setting one
 * again replaces it; Android keeps neither across a reboot, hence RescheduleReceiver.
 */
object AlarmScheduler {
  private const val TAG = "PLA alarms"
  private const val REMINDER_REQUEST = 1
  private const val DAY_CHANGE_REQUEST = 2
  const val DAY_CHANGE = "dev.ayberkcerit.pla.DAY_CHANGE"

  /**
   * Sets both alarms again, with reminder times read as wall-clock times in `zone`, then draws the
   * Today widget: this runs when PLA leaves the front, a reminder was shown or answered, the day
   * changed and after a boot (MOB-WDG-003). A failure with the alarms does not cost the drawing.
   */
  fun rearm(context: Context, zone: ZoneId = ZoneId.systemDefault()) {
    try {
      setAlarms(context, zone)
    } finally {
      TodayWidget.refresh(context)
    }
  }

  /** Asks PLA for the coming reminders (rolling today's routines first) and sets both alarms. */
  private fun setAlarms(context: Context, zone: ZoneId) {
    val answer = JSONObject(Headless.nextAlarms(Headless.dataDir(context), AlarmPlan.HORIZON_MINUTES))
    val alarms = answer.optJSONArray("ok")
    if (alarms == null) {
      // no vault yet, or storage access gone: the day-change alarm still asks again tomorrow
      Log.w(TAG, "no alarms: ${answer.optString("error")}")
    }
    val planned = (0 until (alarms?.length() ?: 0)).map { i ->
      val a = alarms!!.getJSONObject(i)
      PlannedAlarm(a.getString("task_id"), a.getString("at"), a.getString("title"))
    }
    val manager = context.getSystemService(Context.ALARM_SERVICE) as AlarmManager
    val mode = AlarmPlan.mode(AlarmPlan.canExact(Build.VERSION.SDK_INT) { manager.canScheduleExactAlarms() })
    val reminder = pending(context, REMINDER_REQUEST, Intent(context, ReminderReceiver::class.java))
    when (val at = AlarmPlan.next(planned, zone)) {
      null -> manager.cancel(reminder)
      else -> set(manager, mode, at, reminder)
    }
    val dayChange = pending(context, DAY_CHANGE_REQUEST, Intent(context, RescheduleReceiver::class.java).setAction(DAY_CHANGE))
    manager.setWindow(AlarmManager.RTC_WAKEUP, AlarmPlan.nextDayChange(ZonedDateTime.now(zone)), AlarmPlan.WINDOW_MILLIS, dayChange)
  }

  private fun set(manager: AlarmManager, mode: AlarmMode, at: Long, intent: PendingIntent) {
    when (mode) {
      AlarmMode.EXACT -> manager.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, intent)
      AlarmMode.WINDOW -> manager.setWindow(AlarmManager.RTC_WAKEUP, at, AlarmPlan.WINDOW_MILLIS, intent)
    }
  }

  private fun pending(context: Context, request: Int, intent: Intent): PendingIntent =
    PendingIntent.getBroadcast(context, request, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)

  /** Runs `work` off the main thread and keeps the receiver alive until it ends (≈10 s at most). */
  fun inBackground(receiver: BroadcastReceiver, work: () -> Unit) {
    val result = receiver.goAsync()
    Thread {
      try {
        work()
      } catch (e: Throwable) {
        Log.e(TAG, "background work failed", e)
      } finally {
        result.finish()
      }
    }.start()
  }

  /** From the activity (it went to the background): on a thread of its own. */
  fun rearmLater(context: Context) {
    val app = context.applicationContext
    Thread {
      try {
        rearm(app)
      } catch (e: Throwable) {
        Log.e(TAG, "rearm failed", e)
      }
    }.start()
  }
}
