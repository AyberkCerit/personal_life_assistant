package dev.ayberkcerit.pla.alarms

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/**
 * Sets the alarms again whenever they may be lost or wrong (MOB-NTF-003, -004, -008): after a
 * reboot or an update, when the clock or the time zone changed, when exact alarms were allowed,
 * when the page changed a reminder (`REARM`) and at the day change (`DAY_CHANGE`).
 */
class RescheduleReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    AlarmScheduler.inBackground(this) { AlarmScheduler.rearm(context) }
  }
}
