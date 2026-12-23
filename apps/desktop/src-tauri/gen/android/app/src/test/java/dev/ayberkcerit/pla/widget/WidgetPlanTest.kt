package dev.ayberkcerit.pla.widget

import org.junit.Assert.assertEquals
import org.junit.Test

class WidgetPlanTest {
  private fun row(id: String, overdue: Boolean = false, done: Boolean = false, time: String? = null) =
    WidgetRow(id, "Görev $id", time, overdue, done)

  @Test
  fun rows_keep_their_order_and_state() {
    val rows = listOf(row("a", overdue = true), row("b", time = "09:00"), row("c", done = true))
    assertEquals(WidgetView.Rows(rows, 3), WidgetPlan.view(WidgetAnswer(notesOnly = false, more = 3, tasks = rows)))
  }

  @Test
  fun an_error_is_not_an_empty_day() {
    // Review Focus 5: no vault yet, or its folder cannot be read
    assertEquals(WidgetView.Failed, WidgetPlan.view(null))
  }

  @Test
  fun no_tasks_is_an_empty_day() {
    assertEquals(WidgetView.Empty, WidgetPlan.view(WidgetAnswer(notesOnly = false, more = 0, tasks = emptyList())))
  }

  @Test
  fun notes_only_is_not_an_empty_day() {
    assertEquals(WidgetView.NotesOnly, WidgetPlan.view(WidgetAnswer(notesOnly = true, more = 0, tasks = emptyList())))
  }

  @Test
  fun each_task_and_state_has_its_own_request_code() {
    val codes = listOf("a", "b", "c").flatMap { id -> listOf(true, false).map { WidgetPlan.requestCode(id, it) } }
    assertEquals(codes.size, codes.toSet().size)
    assertEquals(WidgetPlan.requestCode("a", true), WidgetPlan.requestCode("a", true))
  }

  @Test
  fun rows_follow_the_height() {
    assertEquals(1, WidgetPlan.rows(110))
    assertEquals(3, WidgetPlan.rows(200))
    assertEquals(5, WidgetPlan.rows(400))
    assertEquals("a launcher that does not say", 1, WidgetPlan.rows(0))
  }

  @Test
  fun a_screen_reader_hears_the_task_and_its_state() {
    val states = WidgetStates(todo = "Yapılacak", overdue = "Gecikmiş", done = "Tamamlandı")
    assertEquals("Görev a, 09:00, Yapılacak", WidgetPlan.spoken(row("a", time = "09:00"), states))
    assertEquals("a time of an earlier day is not said", "Görev b, Gecikmiş", WidgetPlan.spoken(row("b", overdue = true, time = "09:00"), states))
    assertEquals("Görev c, Tamamlandı", WidgetPlan.spoken(row("c", done = true), states))
  }
}
