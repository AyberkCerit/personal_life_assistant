package dev.ayberkcerit.pla.alarms

import java.time.LocalDateTime
import java.time.LocalTime
import java.time.ZoneId
import java.time.ZonedDateTime

/** A reminder to ring for, as `Headless.nextAlarms` returns it: `at` is local `YYYY-MM-DDTHH:MM`. */
data class PlannedAlarm(val taskId: String, val at: String, val title: String)

/** How an alarm is set: exactly with the user's permission, else within a window (MOB-NTF-006). */
enum class AlarmMode { EXACT, WINDOW }

/**
 * The decisions behind the alarms, without Android: plain JVM code, unit-tested in `src/test`.
 * One reminder alarm is set at a time, for the earliest reminder; when it rings, the receiver shows
 * whatever is due then (two in one minute come together) and sets the next one.
 */
object AlarmPlan {
  /** How far ahead `Headless.nextAlarms` looks; the day-change alarm asks again every day. */
  const val HORIZON_MINUTES = 48L * 60

  /** Without the exact-alarm permission an alarm may come this much after its time. */
  const val WINDOW_MILLIS = 5L * 60 * 1000

  /** The day-change alarm (MOB-NTF-008): today's routine tasks and their reminders are made then. */
  val DAY_CHANGE: LocalTime = LocalTime.of(0, 5)

  /** The instant of a local wall-clock minute in `zone`: a time-zone change only needs a rearm. */
  fun instantOf(at: String, zone: ZoneId): Long = LocalDateTime.parse(at).atZone(zone).toInstant().toEpochMilli()

  /** When to ring next: the earliest reminder, or none. One already past rings at once. */
  fun next(alarms: List<PlannedAlarm>, zone: ZoneId): Long? = alarms.minOfOrNull { instantOf(it.at, zone) }

  /**
   * The zone to plan in. On a time-zone change the broadcast names the new zone; the process's
   * default may still be the old one when the broadcast arrives (seen on the phone, 2026-12-10).
   */
  fun zoneOf(named: String?, fallback: ZoneId): ZoneId =
    named?.let { runCatching { ZoneId.of(it) }.getOrNull() } ?: fallback

  /**
   * Whether exact alarms may be set. Android 11 (API 30, PLA's lowest) needs no permission for them
   * and lacks the call that asks (`canScheduleExactAlarms`, API 31), so `granted` is not called there.
   */
  fun canExact(sdk: Int, granted: () -> Boolean): Boolean = sdk < 31 || granted()

  fun mode(canExact: Boolean): AlarmMode = if (canExact) AlarmMode.EXACT else AlarmMode.WINDOW

  /** Reminders of the same minute share one notification group (MOB-NTF-007). */
  fun groupOf(at: String): String = "pla-reminders-$at"

  /** The next 00:05 after `now`, in `now`'s zone. */
  fun nextDayChange(now: ZonedDateTime): Long {
    val today = now.toLocalDate().atTime(DAY_CHANGE).atZone(now.zone)
    val next = if (today.isAfter(now)) today else today.plusDays(1)
    return next.toInstant().toEpochMilli()
  }

  /** A stable notification id for a task, so Done or Snooze can take its notification away. */
  fun notificationId(taskId: String): Int = taskId.hashCode()
}
