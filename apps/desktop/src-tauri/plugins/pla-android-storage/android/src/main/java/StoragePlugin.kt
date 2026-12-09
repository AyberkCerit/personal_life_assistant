package dev.ayberkcerit.pla.storage

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.os.Environment
import android.provider.Settings
import androidx.activity.result.ActivityResult
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

/**
 * Mobile spec §6.2 (İK-05): the vault is a plain folder read with std::fs, either under the shared
 * Documents folder (needs all-files access) or in PLA's own folder on shared storage, which goes
 * with the app. pla.db and the models stay in the private data folder in both modes.
 */
@TauriPlugin
class StoragePlugin(private val activity: Activity) : Plugin(activity) {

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
