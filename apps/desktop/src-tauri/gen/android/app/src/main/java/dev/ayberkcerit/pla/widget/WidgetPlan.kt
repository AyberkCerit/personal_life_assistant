package dev.ayberkcerit.pla.widget

import dev.ayberkcerit.pla.alarms.AlarmPlan

/** A task on the widget, as `Headless.widgetToday` returns it. */
data class WidgetRow(val taskId: String, val title: String, val time: String?, val overdue: Boolean, val done: Boolean)

/** What PLA answered: the rows that fit, all `open` tasks counted and how many did not fit (`more`). */
data class WidgetAnswer(val notesOnly: Boolean, val open: Int, val more: Int, val tasks: List<WidgetRow>)

/** A task's state in PLA's language, for a screen reader. */
data class WidgetStates(val todo: String, val overdue: String, val done: String)

/** What the widget shows. */
sealed interface WidgetView {
  data class Rows(val list: List<WidgetRow>, val more: Int) : WidgetView

  data object Empty : WidgetView

  data object NotesOnly : WidgetView

  data object Failed : WidgetView
}

/**
 * The decisions behind the "Today" widget, without Android: plain JVM code, unit-tested in
 * `src/test`. Which tasks it shows is Rust's (`widget.rs`).
 */
object WidgetPlan {
  /** The header and the widget's padding; what is left goes to rows of one touch target each. */
  private const val HEADER_DP = 56
  private const val ROW_DP = 48
  private const val ROWS_MAX = 5

  /** No answer (no vault yet, storage access gone) is a failure to say, never an empty day. */
  fun view(answer: WidgetAnswer?): WidgetView =
    when {
      answer == null -> WidgetView.Failed
      answer.notesOnly -> WidgetView.NotesOnly
      answer.tasks.isEmpty() -> WidgetView.Empty
      else -> WidgetView.Rows(answer.tasks, answer.more)
    }

  /** How many tasks fit a widget of this height. */
  fun rows(heightDp: Int): Int = ((heightDp - HEADER_DP) / ROW_DP).coerceIn(1, ROWS_MAX)

  /**
   * `answer` cut to `rows`, no more than it was asked for: what `widget::today` would answer for that
   * many, without another sync round. Its rule, then, and the two change together: the last row is
   * kept for the task done last, a single row is an open task's while there is one.
   */
  fun fit(answer: WidgetAnswer, rows: Int): WidgetAnswer {
    val (done, open) = answer.tasks.partition { it.done }
    val shown = minOf(open.size, if (rows > 1 && done.isNotEmpty()) rows - 1 else rows)
    return answer.copy(more = answer.open - shown, tasks = open.take(shown) + done.takeLast(rows - shown))
  }

  /** One PendingIntent per task and wanted state: the extras must not replace another's. */
  fun requestCode(taskId: String, done: Boolean): Int = AlarmPlan.notificationId(taskId) * 2 + if (done) 0 else 1

  /** The check's label: the task, its time and its state. */
  fun spoken(row: WidgetRow, states: WidgetStates): String {
    val state = when {
      row.done -> states.done
      row.overdue -> states.overdue
      else -> states.todo
    }
    return listOfNotNull(row.title, row.time.takeUnless { row.overdue }, state).joinToString(", ")
  }
}
