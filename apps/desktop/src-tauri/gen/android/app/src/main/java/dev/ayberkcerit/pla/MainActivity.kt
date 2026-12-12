package dev.ayberkcerit.pla

import android.os.Bundle
import android.view.View
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    // Back on the shell's root must not finish this activity: the process lives on, and Tauri
    // builds its web view once per process, so PLA would reopen to a blank screen. Send the task
    // to the back instead, as the launcher's home would. Registered before super.onCreate, so
    // Tauri's own back callback (web view history, the shell's back-button listener) comes first
    // whenever it is enabled.
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        moveTaskToBack(true)
      }
    })
    super.onCreate(savedInstanceState)
    keepAboveTheKeyboard()
    // MOB-BG-004 (mobile M3 Task 3.7): the daily model-free maintenance; kept if already planned
    dev.ayberkcerit.pla.runtime.MaintenanceWorker.schedule(this)
  }

  /** Leaving PLA: the reminders saved meanwhile get their alarm now (mobile plan Task 2.13). */
  override fun onStop() {
    super.onStop()
    dev.ayberkcerit.pla.alarms.AlarmScheduler.rearmLater(this)
  }

  /**
   * MOB-PLT-006 (mobile M3 Task 3.6): short of memory, a model with nothing to do stops, so
   * Android does not end PLA for it. The call only sends the worker a message.
   */
  override fun onTrimMemory(level: Int) {
    super.onTrimMemory(level)
    Headless.trimMemory(level)
  }

  /**
   * MOB-UI-003 (mobile plan Task 2.6, editor trial M0 0.7): edge to edge, the keyboard covers the
   * web view instead of shrinking it (tauri #7868 / #13479). Pad the root by the keyboard so the
   * page ends where the keyboard starts. The system bars are left to the page (its safe-area
   * insets), except the bottom bar while the keyboard is up: the keyboard already covers it.
   */
  private fun keepAboveTheKeyboard() {
    val root = findViewById<View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(root) { view, insets ->
      val ime = insets.getInsets(WindowInsetsCompat.Type.ime())
      view.setPadding(0, 0, 0, ime.bottom)
      if (ime.bottom == 0) return@setOnApplyWindowInsetsListener insets
      val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars())
      WindowInsetsCompat.Builder(insets)
        .setInsets(WindowInsetsCompat.Type.systemBars(), Insets.of(bars.left, bars.top, bars.right, 0))
        .setInsets(WindowInsetsCompat.Type.ime(), Insets.NONE)
        .build()
    }
  }
}
