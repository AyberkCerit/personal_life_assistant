package dev.ayberkcerit.pla.storage

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.os.Environment
import android.provider.Settings
import android.webkit.WebView
import androidx.activity.result.ActivityResult
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

/**
 * Mobile spec §6.2 (İK-05): the vault is a plain folder read with std::fs, either under the shared
 * Documents folder (needs all-files access) or in PLA's own folder on shared storage, which goes
 * with the app. pla.db and the models stay in the private data folder in both modes.
 *
 * It also hands the page what the activity was opened with (MOB-CAP-001…003): text shared from
 * another app, and the launcher shortcuts. They wait here until the page takes them, so one sent
 * while PLA was closed is not lost before the page has loaded.
 */
@TauriPlugin
class StoragePlugin(private val activity: Activity) : Plugin(activity) {

  private val captures = mutableListOf<JSObject>()

  override fun load(webView: WebView) {
    super.load(webView)
    keep(activity.intent)
  }

  override fun onNewIntent(intent: Intent) {
    keep(intent)
  }

  /** A share or a shortcut, once: the intent is cleared so a recreated activity does not repeat it. */
  private fun keep(intent: Intent?) {
    val capture = captureOf(intent ?: return) ?: return
    synchronized(captures) { captures.add(capture) }
    activity.intent = Intent(Intent.ACTION_MAIN)
  }

  private fun captureOf(intent: Intent): JSObject? {
    val capture = JSObject()
    when {
      intent.action == Intent.ACTION_SEND && intent.type?.startsWith("text/") == true -> {
        val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
          ?: intent.getStringExtra(Intent.EXTRA_SUBJECT)
          ?: return null
        capture.put("kind", "share")
        capture.put("text", text)
        capture.put("source", sourceApp())
      }
      intent.action == Intent.ACTION_VIEW && intent.data?.scheme == "pla" -> {
        val kind = intent.data?.host
        if (kind != "today" && kind != "new" && kind != "capture") return null
        capture.put("kind", kind)
      }
      else -> return null
    }
    return capture
  }

  /** The sharing app's name as the launcher shows it; the package name when it cannot be read. */
  private fun sourceApp(): String? {
    val referrer = activity.referrer ?: return null
    if (referrer.scheme != "android-app") return null
    val pkg = referrer.host ?: return null
    if (pkg == activity.packageName) return null
    return try {
      val pm = activity.packageManager
      pm.getApplicationLabel(pm.getApplicationInfo(pkg, 0)).toString()
    } catch (e: Exception) {
      pkg
    }
  }

  @Command
  fun takeCaptures(invoke: Invoke) {
    val taken = JSArray()
    synchronized(captures) {
      captures.forEach { taken.put(it) }
      captures.clear()
    }
    val result = JSObject()
    result.put("captures", taken)
    invoke.resolve(result)
  }

  private fun status(): JSObject {
    val result = JSObject()
    result.put("all_files", Environment.isExternalStorageManager())
    result.put("documents_dir", Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOCUMENTS).absolutePath)
    // null when shared storage is not mounted; the app then refuses App mode with a message
    result.put("app_dir", activity.getExternalFilesDir(null)?.absolutePath ?: "")
    return result
  }

  @Command
  fun storageStatus(invoke: Invoke) {
    invoke.resolve(status())
  }

  @Command
  fun requestAllFiles(invoke: Invoke) {
    if (Environment.isExternalStorageManager()) {
      invoke.resolve(status())
      return
    }
    val forPla = Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.parse("package:" + activity.packageName))
    try {
      startActivityForResult(invoke, forPla, "allFilesResult")
    } catch (e: ActivityNotFoundException) {
      // some phones only have the list of all apps
      startActivityForResult(invoke, Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION), "allFilesResult")
    }
  }

  /** The settings screen reports no result: whatever the user chose shows in the status. */
  @ActivityCallback
  fun allFilesResult(invoke: Invoke, @Suppress("UNUSED_PARAMETER") result: ActivityResult) {
    invoke.resolve(status())
  }
}
