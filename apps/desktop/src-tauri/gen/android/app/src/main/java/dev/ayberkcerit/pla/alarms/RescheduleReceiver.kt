package dev.ayberkcerit.pla.alarms

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import java.time.ZoneId

/**
 * Sets the alarms again whenever they may be lost or wrong (MOB-NTF-003, -004, -008): after a
 * reboot or an update, when the clock or the time zone changed, when exact alarms were allowed,
 * when the page changed a reminder (`REARM`) and at the day change (`DAY_CHANGE`).
 */
class RescheduleReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    val named = if (intent.action == Intent.ACTION_TIMEZONE_CHANGED) intent.getStringExtra(Intent.EXTRA_TIMEZONE) else null
    val zone = AlarmPlan.zoneOf(named, ZoneId.systemDefault())
    AlarmScheduler.inBackground(this) { AlarmScheduler.rearm(context, zone) }
  }
}
