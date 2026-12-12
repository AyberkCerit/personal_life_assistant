package dev.ayberkcerit.pla.runtime

/**
 * When the daily maintenance runs (mobile M3 Task 3.7; MOB-BG-004, NFR-MOB-PWR-003), without
 * Android: plain JVM code, unit-tested in `src/test`. The maintenance is model-free (backup and
 * pruning through `Headless.runPendingJobs`); extraction stays queued for the foreground service.
 */
object MaintenancePlan {
  /** One schedule for the app: enqueued again on every start, kept as it is (`KEEP`). */
  const val UNIQUE_NAME = "pla-maintenance"

  const val PERIOD_HOURS = 24L

  /** Only while the phone charges, its battery is not low and nobody uses it. */
  data class Conditions(val charging: Boolean, val batteryNotLow: Boolean, val deviceIdle: Boolean)

  val CONDITIONS = Conditions(charging = true, batteryNotLow = true, deviceIdle = true)

  /** No `setForeground` and no foreground service: the work is short and runs out of sight. */
  const val ASKS_FOR_FOREGROUND = false
}
