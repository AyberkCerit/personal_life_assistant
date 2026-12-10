package dev.ayberkcerit.pla

import android.content.Context

/**
 * PLA's headless entry points (mobile spec §5.2, MOB-PLT-003): alarm receivers and workers call
 * these without the web view. The Rust side (`headless.rs`) opens the process's one session if
 * it is not open, on the vault in PLA's settings, and the window joins it when it comes.
 *
 * Every call blocks while it works on the database: call it off the main thread (a receiver's
 * `goAsync`, a worker). Each answers JSON: `{"ok": ...}` or `{"error": "<code>"}`.
 */
object Headless {
  init {
    System.loadLibrary("pla_desktop_lib") // a no-op when the activity already loaded it
  }

  /** Where Tauri keeps PLA's folders (`app_data_dir`), for a process the window never set up. */
  fun dataDir(context: Context): String = context.dataDir.absolutePath

  /** Rolls today's routines, then the reminders to ring for up to `horizonMinutes` from now:
   * `[{"task_id", "at": "YYYY-MM-DDTHH:MM" local time, "title"}]`. */
  @JvmStatic external fun nextAlarms(dataDir: String, horizonMinutes: Long): String

  /** The reminder alarm rang: the reminders due now, each marked shown, with the notification's
   * texts in PLA's language: `{"reminders": [{"task_id", "title", "notify_at"}], "channel", "done", "snooze"}`. */
  @JvmStatic external fun takeDueReminders(dataDir: String): String

  /** `action` is `done` or `snooze` (ten minutes). */
  @JvmStatic external fun reminderAction(dataDir: String, taskId: String, action: String): String

  /** The model-free background jobs (İK-19): the daily maintenance when it is due. */
  @JvmStatic external fun runPendingJobs(dataDir: String): String
}
