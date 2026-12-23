package dev.ayberkcerit.pla.alarms.plugin

import android.Manifest
import android.app.Activity
import android.app.AlarmManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.activity.result.ActivityResult
import androidx.core.app.NotificationManagerCompat
import app.tauri.PermissionState
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

/**
 * Mobile spec §10 (İK-07): reminders are AlarmManager alarms the app's receivers set and show.
 * This plugin gives the page what it needs around them: whether notifications and exact alarms
 * are allowed, the screens that allow them, and `rearm` when the reminders changed.
 */
@TauriPlugin(permissions = [Permission(strings = [Manifest.permission.POST_NOTIFICATIONS], alias = "notifications")])
class AlarmsPlugin(private val activity: Activity) : Plugin(activity) {

  private fun status(): JSObject {
    val alarms = activity.getSystemService(Context.ALARM_SERVICE) as AlarmManager
    val result = JSObject()
    result.put("notifications", NotificationManagerCompat.from(activity).areNotificationsEnabled())
    // before Android 12 exact alarms need no permission, and the call that asks does not exist
    result.put("exact", Build.VERSION.SDK_INT < Build.VERSION_CODES.S || alarms.canScheduleExactAlarms())
    return result
  }

  @Command
  fun alarmStatus(invoke: Invoke) {
    invoke.resolve(status())
  }

  /** MOB-NTF-005: asked when the first reminder is saved, after the page said why. */
  @Command
  fun requestNotifications(invoke: Invoke) {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU || getPermissionState("notifications") == PermissionState.GRANTED) {
      invoke.resolve(status())
      return
    }
    requestPermissionForAlias("notifications", invoke, "notificationsResult")
  }

  @PermissionCallback
  fun notificationsResult(invoke: Invoke) {
    invoke.resolve(status())
  }

  @Command
  fun openExactAlarmSettings(invoke: Invoke) {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) { // no such screen: already allowed
      invoke.resolve(status())
      return
    }
    val forPla = Intent(Settings.ACTION_REQUEST_SCHEDULE_EXACT_ALARM, Uri.parse("package:" + activity.packageName))
    startActivityForResult(invoke, forPla, "exactResult")
  }

  /** The settings screen reports no result: whatever the user chose shows in the status. */
  @ActivityCallback
  fun exactResult(invoke: Invoke, @Suppress("UNUSED_PARAMETER") result: ActivityResult) {
    invoke.resolve(status())
  }

  /** The reminders changed: the app's RescheduleReceiver sets the next alarm again. */
  @Command
  fun rearm(invoke: Invoke) {
    activity.sendBroadcast(Intent(REARM).setPackage(activity.packageName))
    invoke.resolve()
  }

  companion object {
    /** Handled by `dev.ayberkcerit.pla.alarms.RescheduleReceiver`. */
    const val REARM = "dev.ayberkcerit.pla.REARM"
  }
}
