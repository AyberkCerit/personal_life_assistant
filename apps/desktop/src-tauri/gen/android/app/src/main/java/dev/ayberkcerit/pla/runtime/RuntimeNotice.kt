package dev.ayberkcerit.pla.runtime

import java.util.Locale

/**
 * The decisions behind `PlaRuntimeService`, without Android: plain JVM code, unit-tested in
 * `src/test`. Rust decides what the readings mean (`runtime.rs`); this side only reads, sends and
 * shows (mobile M3 plan, Task 3.5).
 */
object RuntimeNotice {
  /** The service's class, as the runtime plugin names it (it cannot see the app's classes). */
  const val SERVICE_CLASS = "dev.ayberkcerit.pla.runtime.PlaRuntimeService"

  /** The notification's Stop button sends this to the service. */
  const val ACTION_STOP = "dev.ayberkcerit.pla.runtime.STOP"

  const val CHANNEL = "runtime"
  const val NOTIFICATION_ID = 4_210

  /** How often the phone is read: `getThermalHeadroom` gives NaN when asked more than every ~10 s. */
  const val SAMPLE_MILLIS = 10_000L

  /** After `onTimeout`, Android ends the app unless the service stops within a few seconds. */
  const val TIMEOUT_STOP_MILLIS = 3_000L

  /** A reading for `Headless.runtimeState`; a NaN headroom (asked too often) goes as `null`. */
  fun stateJson(headroom: Float, thermalStatus: Int, batteryPct: Int, charging: Boolean): String {
    val h = if (headroom.isNaN()) "null" else String.format(Locale.ROOT, "%.3f", headroom)
    return """{"headroom": $h, "thermal_status": ${thermalStatus.coerceIn(0, 255)}, "battery_pct": ${batteryPct.coerceIn(0, 100)}, "charging": $charging}"""
  }
}
