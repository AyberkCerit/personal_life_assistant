package dev.ayberkcerit.pla

import android.os.Bundle
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge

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
  }
}
