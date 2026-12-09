package dev.ayberkcerit.plaspike

import android.content.Context
import android.util.Log
import androidx.work.Worker
import androidx.work.WorkerParameters
import java.util.concurrent.atomic.AtomicBoolean

/** WorkManager channel (spec §8.2, automatic channel): no setForeground, slices of at most 8 minutes. */
class ExtractionWorker(ctx: Context, params: WorkerParameters) : Worker(ctx, params) {
    private val stop = AtomicBoolean(false)

    override fun doWork(): Result = try {
        val model = inputData.getString("model") ?: "gemma-4-E2B-it-Q3_K_M.gguf"
        val threads = inputData.getInt("threads", 4)
        val seconds = minOf(inputData.getInt("minutes", 8), 8) * 60
        val csv = Runner(applicationContext, "worker", stop).run(model, threads, seconds)
        Log.i(ExtractionService.TAG, "worker done: $csv")
        Result.success()
    } catch (e: Exception) {
        Log.e(ExtractionService.TAG, "worker failed", e)
        Result.failure()
    }

    override fun onStopped() {
        Log.w(ExtractionService.TAG, "worker stopped by the system, reason=$stopReason")
        stop.set(true)
    }
}
