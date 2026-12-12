package dev.ayberkcerit.pla.runtime

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class MaintenancePlanTest {
  @Test
  fun maintenance_runs_daily_only_while_charging_and_idle() {
    assertEquals(24L, MaintenancePlan.PERIOD_HOURS)
    assertEquals(MaintenancePlan.Conditions(charging = true, batteryNotLow = true, deviceIdle = true), MaintenancePlan.CONDITIONS)
  }

  @Test
  fun maintenance_never_asks_for_foreground() {
    assertFalse(MaintenancePlan.ASKS_FOR_FOREGROUND)
  }
}
