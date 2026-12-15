package dev.ayberkcerit.pla.alarms

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import dev.ayberkcerit.pla.Headless
import dev.ayberkcerit.pla.MainActivity
import dev.ayberkcerit.pla.R
import org.json.JSONObject

/**
 * The reminder alarm rang (MOB-NTF-001): shows what is due now, each reminder once, with Done and
 * Snooze; reminders of the same minute are one group (MOB-NTF-007). Then sets the next alarm.
 */
class ReminderReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    AlarmScheduler.inBackground(this) {
      val answer = JSONObject(Headless.takeDueReminders(Headless.dataDir(context))).optJSONObject("ok")
      if (answer != null) show(context, answer)
      AlarmScheduler.rearm(context)
    }
  }

  private fun show(context: Context, due: JSONObject) {
    val reminders = due.getJSONArray("reminders")
    if (reminders.length() == 0) return // done, moved or deleted since the alarm was set
    val manager = NotificationManagerCompat.from(context)
    if (!manager.areNotificationsEnabled()) return // the page asks for it when a reminder is saved
    manager.createNotificationChannel(
      NotificationChannel(CHANNEL, due.getString("channel"), NotificationManager.IMPORTANCE_HIGH)
    )
    val groups = mutableMapOf<String, Int>()
    for (i in 0 until reminders.length()) {
      val r = reminders.getJSONObject(i)
      val taskId = r.getString("task_id")
      val at = r.getString("notify_at")
      val group = AlarmPlan.groupOf(at)
      groups[group] = (groups[group] ?: 0) + 1
      val id = AlarmPlan.notificationId(taskId)
      val notification = NotificationCompat.Builder(context, CHANNEL)
        .setSmallIcon(R.drawable.ic_stat_pla)
        .setContentTitle(r.getString("title"))
        .setContentText(at.substring(11))
        .setCategory(NotificationCompat.CATEGORY_REMINDER)
        .setPriority(NotificationCompat.PRIORITY_HIGH)
        .setGroup(group)
        .setAutoCancel(true)
        .setContentIntent(openApp(context))
        .addAction(0, due.getString("done"), ActionReceiver.intent(context, taskId, ActionReceiver.DONE))
        .addAction(0, due.getString("snooze"), ActionReceiver.intent(context, taskId, ActionReceiver.SNOOZE))
        .build()
      manager.notify(id, notification)
    }
    for ((group, count) in groups) {
      if (count < 2) continue
      val summary = NotificationCompat.Builder(context, CHANNEL)
        .setSmallIcon(R.drawable.ic_stat_pla)
        .setContentTitle(due.getString("channel"))
        .setGroup(group)
        .setGroupSummary(true)
        .setAutoCancel(true)
        .setContentIntent(openApp(context))
        .build()
      manager.notify(group.hashCode(), summary)
    }
  }

  private fun openApp(context: Context): PendingIntent =
    PendingIntent.getActivity(
      context, 0,
      Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
      PendingIntent.FLAG_IMMUTABLE
    )

  companion object {
    const val CHANNEL = "reminders"
  }
}
