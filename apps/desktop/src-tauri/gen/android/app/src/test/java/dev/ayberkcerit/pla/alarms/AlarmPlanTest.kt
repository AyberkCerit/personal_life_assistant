package dev.ayberkcerit.pla.alarms

import java.time.ZoneId
import java.time.ZonedDateTime
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AlarmPlanTest {
  private val istanbul = ZoneId.of("Europe/Istanbul")

  @Test
  fun alarms_in_the_same_minute_share_one_group() {
    assertEquals(AlarmPlan.groupOf("2026-12-09T10:00"), AlarmPlan.groupOf("2026-12-09T10:00"))
    assertNotEquals(AlarmPlan.groupOf("2026-12-09T10:00"), AlarmPlan.groupOf("2026-12-09T10:01"))
  }

  @Test
  fun inexact_window_is_used_without_permission() {
    assertEquals(AlarmMode.WINDOW, AlarmPlan.mode(canExact = false))
    assertEquals(AlarmMode.EXACT, AlarmPlan.mode(canExact = true))
  }

  @Test
  fun android_11_has_exact_alarms_without_being_asked() {
    // the permission and the call that asks for it came with API 31; minSdk is 30
    assertTrue(AlarmPlan.canExact(30) { throw NoSuchMethodError("canScheduleExactAlarms") })
    assertTrue(AlarmPlan.canExact(31) { true })
    assertFalse(AlarmPlan.canExact(31) { false })
  }

  @Test
  fun the_earliest_reminder_rings_first() {
    val alarms = listOf(
      PlannedAlarm("b", "2026-12-09T11:00", "Su"),
      PlannedAlarm("a", "2026-12-09T10:00", "İlaç"),
    )
    assertEquals(ZonedDateTime.of(2026, 12, 9, 10, 0, 0, 0, istanbul).toInstant().toEpochMilli(), AlarmPlan.next(alarms, istanbul))
    assertNull(AlarmPlan.next(emptyList(), istanbul))
  }

  @Test
  fun a_reminder_keeps_its_local_time_in_a_new_zone() {
    // MOB-NTF-004: 10:00 is 10:00 wherever the phone is when the alarms are set again
    val berlin = ZoneId.of("Europe/Berlin")
    val inBerlin = AlarmPlan.instantOf("2026-12-09T10:00", berlin)
    assertEquals(ZonedDateTime.of(2026, 12, 9, 10, 0, 0, 0, berlin).toInstant().toEpochMilli(), inBerlin)
    assertEquals(2 * 60 * 60 * 1000L, inBerlin - AlarmPlan.instantOf("2026-12-09T10:00", istanbul))
  }

  @Test
  fun the_day_change_alarm_is_the_next_five_past_midnight() {
    val evening = ZonedDateTime.of(2026, 12, 9, 22, 0, 0, 0, istanbul)
    assertEquals(ZonedDateTime.of(2026, 12, 10, 0, 5, 0, 0, istanbul).toInstant().toEpochMilli(), AlarmPlan.nextDayChange(evening))
    val justAfterMidnight = ZonedDateTime.of(2026, 12, 10, 0, 1, 0, 0, istanbul)
    assertEquals(ZonedDateTime.of(2026, 12, 10, 0, 5, 0, 0, istanbul).toInstant().toEpochMilli(), AlarmPlan.nextDayChange(justAfterMidnight))
  }

  @Test
  fun a_zone_change_plans_in_the_zone_it_names() {
    val london = ZoneId.of("Europe/London")
    assertEquals(london, AlarmPlan.zoneOf("Europe/London", istanbul))
    assertEquals(istanbul, AlarmPlan.zoneOf(null, istanbul))
    assertEquals(istanbul, AlarmPlan.zoneOf("Not/AZone", istanbul))
    // the same wall-clock minute is a later instant in London than in Istanbul
    val at = "2026-12-10T20:15"
    assertEquals(3L * 60 * 60 * 1000, AlarmPlan.instantOf(at, london) - AlarmPlan.instantOf(at, istanbul))
  }
}
