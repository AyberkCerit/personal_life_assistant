package dev.ayberkcerit.pla.runtime.plugin

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import androidx.core.content.ContextCompat
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

/**
 * Mobile spec §8.2 (İK-19): the model works on the phone only while PLA is in front or its
 * foreground service runs. The worker asks for the service when an edit made here waits; this
 * starts it. The service is in the app (`dev.ayberkcerit.pla.runtime.PlaRuntimeService`), named
 * here by class name because the plugin cannot see the app's classes.
 */
@InvokeArg
class MailArgs {
  lateinit var url: String
}

@TauriPlugin
class RuntimePlugin(private val activity: Activity) : Plugin(activity) {

  @Command
  fun startService(invoke: Invoke) {
    val result = JSObject()
    val service = Intent().setClassName(activity.packageName, SERVICE)
    try {
      ContextCompat.startForegroundService(activity, service)
      result.put("started", true)
    } catch (e: IllegalStateException) {
      // ForegroundServiceStartNotAllowedException (API 31+) is one; minSdk is 30, so catch the
      // parent. MOB-BG-006: the queue keeps the work for the next time PLA is in front.
      result.put("started", false)
    }
    invoke.resolve(result)
  }

  /** Mobile M3 Task 3.9: the "Report" draft goes to the user's mail app; nothing is sent here. */
  @Command
  fun openMail(invoke: Invoke) {
    val args = invoke.parseArgs(MailArgs::class.java)
    val result = JSObject()
    if (!args.url.startsWith("mailto:")) {
      invoke.reject("not a mailto: link")
      return
    }
    try {
      activity.startActivity(Intent(Intent.ACTION_SENDTO, Uri.parse(args.url)))
      result.put("opened", true)
    } catch (e: ActivityNotFoundException) {
      result.put("opened", false) // no mail app: the page says so
    }
    invoke.resolve(result)
  }

  companion object {
    const val SERVICE = "dev.ayberkcerit.pla.runtime.PlaRuntimeService"
  }
}
