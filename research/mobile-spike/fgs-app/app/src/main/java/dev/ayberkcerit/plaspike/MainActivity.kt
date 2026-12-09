package dev.ayberkcerit.plaspike

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.util.Log
import android.widget.TextView
import androidx.work.Constraints
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.workDataOf
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Started from adb (research/mobile-spike/app-run.sh):
 *   am start -n dev.ayberkcerit.plaspike/.MainActivity --es mode fg|fgs|worker --es model <file> --ei threads 4 --ei minutes 10
 * fg runs in the activity (app in front); fgs starts the foreground service; worker enqueues a
 * one-time job that needs the device to be charging.
 */
class MainActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val status = TextView(this).apply { textSize = 16f; setPadding(32, 64, 32, 32) }
        setContentView(status)
        // Create the files dir as the app before adb pushes the model into it: a dir made by the
        // shell user leaves the model unreadable to the app (EACCES through FUSE).
        getExternalFilesDir(null)
        if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1)
        }
        val mode = intent.getStringExtra("mode") ?: return run { status.text = "idle: start with --es mode fg|fgs|worker" }
        val model = intent.getStringExtra("model") ?: "gemma-4-E2B-it-Q3_K_M.gguf"
        val threads = intent.getIntExtra("threads", 4)
        val minutes = intent.getIntExtra("minutes", 10)
        status.text = "mode=$mode model=$model threads=$threads minutes=$minutes"
        when (mode) {
            "fg" -> Thread {
                val csv = runCatching { Runner(this, "fg", AtomicBoolean(false)).run(model, threads, minutes * 60) }
                // app-run.sh waits for this line, as it does for the service and the worker
                csv.fold({ Log.i(ExtractionService.TAG, "done: $it") }, { Log.e(ExtractionService.TAG, "run failed", it) })
                runOnUiThread { status.append("\n${csv.getOrElse { "failed: $it" }}") }
            }.start()
            "fgs" -> startForegroundService(Intent(this, ExtractionService::class.java)
                .putExtra("model", model).putExtra("threads", threads).putExtra("minutes", minutes))
            "worker" -> WorkManager.getInstance(this).enqueue(
                OneTimeWorkRequestBuilder<ExtractionWorker>()
                    .setConstraints(Constraints.Builder().setRequiresCharging(true).build())
                    .setInputData(workDataOf("model" to model, "threads" to threads, "minutes" to minutes))
                    .build()
            )
        }
    }
}
