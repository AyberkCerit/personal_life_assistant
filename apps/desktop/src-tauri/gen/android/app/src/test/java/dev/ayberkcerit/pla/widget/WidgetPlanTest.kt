package dev.ayberkcerit.pla.widget

import org.junit.Assert.assertEquals
import org.junit.Test

class WidgetPlanTest {
  private fun row(id: String, overdue: Boolean = false, done: Boolean = false, time: String? = null) =
    WidgetRow(id, "Görev $id", time, overdue, done)

  @Test
  fun rows_keep_their_order_and_state() {
    val rows = listOf(row("a", overdue = true), row("b", time = "09:00"), row("c", done = true))
    assertEquals(WidgetView.Rows(rows, 3), WidgetPlan.view(WidgetAnswer(notesOnly = false, open = 5, more = 3, tasks = rows)))
  }

  @Test
  fun an_error_is_not_an_empty_day() {
    // Review Focus 5: no vault yet, or its folder cannot be read
    assertEquals(WidgetView.Failed, WidgetPlan.view(null))
  }

  @Test
  fun no_tasks_is_an_empty_day() {
    assertEquals(WidgetView.Empty, WidgetPlan.view(WidgetAnswer(notesOnly = false, open = 0, more = 0, tasks = emptyList())))
  }

  @Test
  fun notes_only_is_not_an_empty_day() {
    assertEquals(WidgetView.NotesOnly, WidgetPlan.view(WidgetAnswer(notesOnly = true, open = 0, more = 0, tasks = emptyList())))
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

  /** What `widget.rs` answers, by its rule: the last row is kept for the task done last. */
  private fun today(open: Int, done: Int, rows: Int): WidgetAnswer {
    val shown = minOf(open, if (rows > 1 && done > 0) rows - 1 else rows)
    val tasks = (1..open).map { row("open$it") }.take(shown) + (1..done).map { row("done$it", done = true) }.takeLast(rows - shown)
    return WidgetAnswer(notesOnly = false, open = open, more = open - shown, tasks = tasks)
  }

  @Test
  fun a_smaller_view_cut_from_the_larger_answer_is_what_rust_would_say() {
    // PLA is asked once per refresh (one sync round), for the most rows any view has
    for (open in 0..8) for (done in 0..7) for (most in 1..5) for (rows in 1..most) {
      assertEquals("$open open, $done done, $most -> $rows", today(open, done, rows), WidgetPlan.fit(today(open, done, most), rows))
    }
  }

  @Test
  fun notes_only_stays_notes_only_in_a_smaller_view() {
    val answer = WidgetAnswer(notesOnly = true, open = 0, more = 0, tasks = emptyList())
    assertEquals(answer, WidgetPlan.fit(answer, 1))
  }

  @Test
  fun a_screen_reader_hears_the_task_and_its_state() {
    val states = WidgetStates(todo = "Yapılacak", overdue = "Gecikmiş", done = "Tamamlandı")
    assertEquals("Görev a, 09:00, Yapılacak", WidgetPlan.spoken(row("a", time = "09:00"), states))
    assertEquals("a time of an earlier day is not said", "Görev b, Gecikmiş", WidgetPlan.spoken(row("b", overdue = true, time = "09:00"), states))
    assertEquals("Görev c, Tamamlandı", WidgetPlan.spoken(row("c", done = true), states))
  }
}
