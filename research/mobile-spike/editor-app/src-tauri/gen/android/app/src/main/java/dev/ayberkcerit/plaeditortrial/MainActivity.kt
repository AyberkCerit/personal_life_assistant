package dev.ayberkcerit.plaeditortrial

import android.os.Bundle
import android.view.View
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    // Android plan Task 0.7 step 2: edge-to-edge leaves the web view under the keyboard (tauri
    // #7868/#13479), so the root view is padded by the keyboard and the system bars.
    // `adb shell am start -n <pkg>/.MainActivity --ez noImeFix true` starts without it, to compare.
    if (intent.getBooleanExtra("noImeFix", false)) return
    val root = findViewById<View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(root) { view, insets ->
      val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars())
      val ime = insets.getInsets(WindowInsetsCompat.Type.ime())
      view.setPadding(bars.left, bars.top, bars.right, maxOf(bars.bottom, ime.bottom))
      WindowInsetsCompat.CONSUMED
    }
  }
}
