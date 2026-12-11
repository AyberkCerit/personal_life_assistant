package dev.ayberkcerit.pla.runtime

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class RuntimeNoticeTest {
  @Test
  fun state_json_has_every_field_rust_reads() {
    assertEquals(
      """{"headroom": 0.970, "thermal_status": 1, "battery_pct": 54, "charging": true}""",
      RuntimeNotice.stateJson(0.97f, 1, 54, true),
    )
  }

  @Test
  fun nan_headroom_goes_as_null() {
    assertTrue(RuntimeNotice.stateJson(Float.NaN, 0, 80, false).startsWith("""{"headroom": null,"""))
  }

  @Test
  fun out_of_range_readings_are_clamped() {
    assertEquals(
      """{"headroom": 0.500, "thermal_status": 0, "battery_pct": 100, "charging": false}""",
      RuntimeNotice.stateJson(0.5f, -1, 120, false),
    )
  }

  @Test
  fun stop_action_targets_the_service() {
    // the runtime plugin starts the service by this name: a rename must change both
    assertEquals(PlaRuntimeService::class.java.name, RuntimeNotice.SERVICE_CLASS)
  }
}
