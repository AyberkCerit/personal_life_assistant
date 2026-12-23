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

  /** The Today widget (MOB-WDG-001): `{"today": {"notes_only", "open", "more", "tasks": [{"task_id",
   * "title", "time", "overdue", "done"}]}, "texts": {"title", "empty", "notes_only", "more", "todo",
   * "overdue", "done"}}`, the texts in PLA's language (`more` with `{n}` to fill in). `rows` is how many fit (1 to
   * 5). Each call is a sync round. */
  @JvmStatic external fun widgetToday(dataDir: String, rows: Int): String

  /** A tap on the widget (MOB-WDG-002): `done` is the state wanted, not a flip. */
  @JvmStatic external fun widgetSetTask(dataDir: String, taskId: String, done: Boolean): String

  /** The model-free background jobs (İK-19): the daily maintenance when it is due. */
  @JvmStatic external fun runPendingJobs(dataDir: String): String

  /** `PlaRuntimeService` is in the foreground: model work may go on in the background. Answers the
   * notification's texts in PLA's language: `{"channel", "title", "stop"}`. */
  @JvmStatic external fun runtimeStarted(dataDir: String): String

  /** A reading (`RuntimeNotice.stateJson`): `{"progress": {"queued_notes", "busy", "paused",
   * "finished"}, "text"}`. `finished`: stop the service, what is left waits for the next session. */
  @JvmStatic external fun runtimeState(dataDir: String, state: String): String

  /** `onTrimMemory`'s level (mobile M3 Task 3.6): a model with nothing to do stops. */
  @JvmStatic external fun trimMemory(level: Int): String
  /** The service is stopping: `user` (Stop), `timeout` (Android's limit) or `done`. */
  @JvmStatic external fun runtimeStop(dataDir: String, reason: String): String
}
