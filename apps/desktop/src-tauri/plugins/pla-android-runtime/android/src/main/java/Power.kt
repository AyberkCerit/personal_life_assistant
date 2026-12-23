package dev.ayberkcerit.pla.runtime.plugin

import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.BatteryManager

object Power {
  /**
   * Whether a charger is connected (MOB-BG-009). Not `BatteryManager.isCharging`: Android calls the
   * battery "charging" only some time after the plug (seen on the owner's phone: still no while the
   * level already rose), and a charge limit may keep it at no.
   */
  fun plugged(context: Context): Boolean {
    val battery: Intent? = context.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
    return (battery?.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) ?: 0) != 0
  }
}
