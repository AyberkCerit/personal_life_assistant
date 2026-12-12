package dev.ayberkcerit.pla.runtime

import android.content.Context
import android.util.Log
import androidx.work.Constraints
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.PeriodicWorkRequest
import androidx.work.WorkManager
import androidx.work.Worker
import androidx.work.WorkerParameters
import dev.ayberkcerit.pla.Headless
import java.util.concurrent.TimeUnit

/**
 * The daily maintenance (mobile M3 Task 3.7, MOB-BG-004): the database backup and pruning when
 * they are due, never the model (İK-19: model work runs only in front or in `PlaRuntimeService`).
 */
class MaintenanceWorker(context: Context, params: WorkerParameters) : Worker(context, params) {
  override fun doWork(): Result {
    val answer = Headless.runPendingJobs(Headless.dataDir(applicationContext))
    // a failure (no vault yet, a full disk) is tried again tomorrow, not in a retry loop
    if (answer.contains("\"error\"")) Log.w(TAG, "maintenance: $answer")
    return Result.success()
  }

  companion object {
    private const val TAG = "PLA"

    fun schedule(context: Context) {
      val c = MaintenancePlan.CONDITIONS
      val constraints = Constraints.Builder()
        .setRequiresCharging(c.charging)
        .setRequiresBatteryNotLow(c.batteryNotLow)
        .setRequiresDeviceIdle(c.deviceIdle)
        .build()
      val request = PeriodicWorkRequest.Builder(MaintenanceWorker::class.java, MaintenancePlan.PERIOD_HOURS, TimeUnit.HOURS)
        .setConstraints(constraints)
        .build()
      WorkManager.getInstance(context).enqueueUniquePeriodicWork(MaintenancePlan.UNIQUE_NAME, ExistingPeriodicWorkPolicy.KEEP, request)
    }
  }
}
