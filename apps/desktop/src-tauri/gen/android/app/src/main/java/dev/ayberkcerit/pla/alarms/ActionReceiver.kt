package dev.ayberkcerit.pla.alarms

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log
import androidx.core.app.NotificationManagerCompat
import dev.ayberkcerit.pla.Headless
import org.json.JSONObject

/** Done or Snooze on a reminder, with the app closed (MOB-NTF-002): PLA records it, the
 * notification goes, and the next alarm is set (a snoozed one rings again in ten minutes). */
class ActionReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    val taskId = intent.getStringExtra(TASK) ?: return
    val action = intent.getStringExtra(ACTION) ?: return
    AlarmScheduler.inBackground(this) {
      val answer = JSONObject(Headless.reminderAction(Headless.dataDir(context), taskId, action))
      if (answer.has("error")) Log.w("PLA alarms", "$action failed: ${answer.getString("error")}")
      NotificationManagerCompat.from(context).cancel(AlarmPlan.notificationId(taskId))
      AlarmScheduler.rearm(context)
    }
  }

  companion object {
    const val DONE = "done"
    const val SNOOZE = "snooze"
    private const val TASK = "task_id"
    private const val ACTION = "action"

    fun intent(context: Context, taskId: String, action: String): PendingIntent {
      val intent = Intent(context, ActionReceiver::class.java).putExtra(TASK, taskId).putExtra(ACTION, action)
      // one PendingIntent per task and button: the extras must not replace another's
      val request = AlarmPlan.notificationId(taskId) * 2 + if (action == DONE) 0 else 1
      return PendingIntent.getBroadcast(context, request, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
    }
  }
}
