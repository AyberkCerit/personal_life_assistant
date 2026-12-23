package dev.ayberkcerit.pla.widget

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.util.Log
import android.view.View
import android.widget.RemoteViews
import androidx.core.app.NotificationManagerCompat
import dev.ayberkcerit.pla.Headless
import dev.ayberkcerit.pla.MainActivity
import dev.ayberkcerit.pla.R
import dev.ayberkcerit.pla.alarms.AlarmPlan
import dev.ayberkcerit.pla.alarms.AlarmScheduler
import org.json.JSONObject

/**
 * The "Today" home screen widget (mobile M6 Task 6.3, MOB-WDG-001…003): today's tasks from the
 * headless session, no web view and no model. It has no periodic wake-up (`updatePeriodMillis` 0);
 * PLA draws it again through `refresh` whenever it was awake anyway (`AlarmScheduler.rearm`, the
 * foreground service's end) and on its refresh button.
 */
class TodayWidget : AppWidgetProvider() {
  override fun onReceive(context: Context, intent: Intent) {
    when (intent.action) {
      ACTION_SET -> {
        val taskId = intent.getStringExtra(TASK) ?: return
        val done = intent.getBooleanExtra(DONE, true)
        AlarmScheduler.inBackground(this) { set(context, taskId, done) }
      }
      ACTION_REFRESH -> AlarmScheduler.inBackground(this) { refresh(context) }
      else -> super.onReceive(context, intent)
    }
  }

  override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
    AlarmScheduler.inBackground(this) { refresh(context) }
  }

  /** Another size: another number of rows. */
  override fun onAppWidgetOptionsChanged(context: Context, manager: AppWidgetManager, id: Int, options: Bundle) {
    AlarmScheduler.inBackground(this) { refresh(context) }
  }

  /** A tap on a check (MOB-WDG-002). `rearm` drops or returns the task's alarm and draws the widget. */
  private fun set(context: Context, taskId: String, done: Boolean) {
    val answer = JSONObject(Headless.widgetSetTask(Headless.dataDir(context), taskId, done))
    if (answer.has("error")) {
      Log.w(TAG, "setting a task failed: ${answer.getString("error")}")
    } else if (done) {
      NotificationManagerCompat.from(context).cancel(AlarmPlan.notificationId(taskId))
    }
    AlarmScheduler.rearm(context)
  }

  /** An answer of `Headless.widgetToday` with its texts, in PLA's language (`{n}` in `more`). */
  private class Today(
    val answer: WidgetAnswer,
    val title: String,
    val empty: String,
    val notesOnly: String,
    val more: String,
    val states: WidgetStates,
  )

  companion object {
    private const val TAG = "PLA widget"
    private const val ACTION_SET = "dev.ayberkcerit.pla.widget.SET"
    private const val ACTION_REFRESH = "dev.ayberkcerit.pla.widget.REFRESH"
    private const val TASK = "task_id"
    private const val DONE = "done"

    /**
     * Draws every placed widget again; without one it does nothing and PLA is not asked. Call it off
     * the main thread. One at a time: of two callers the later one also reads later, so an older
     * list is never drawn over a newer one. It must not call `rearm`, which calls it.
     */
    @Synchronized
    fun refresh(context: Context) {
      val manager = AppWidgetManager.getInstance(context) ?: return
      val ids = manager.getAppWidgetIds(ComponentName(context, TodayWidget::class.java))
      if (ids.isEmpty()) return
      // the launcher gives the height in landscape (MIN) and in portrait (MAX)
      val rows = ids.associateWith { id ->
        val options = manager.getAppWidgetOptions(id)
        fun fitting(height: String) = WidgetPlan.rows(options.getInt(height))
        fitting(AppWidgetManager.OPTION_APPWIDGET_MIN_HEIGHT) to fitting(AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT)
      }
      // asked once, for the most rows: every question is a sync round
      val today = ask(context, rows.values.maxOf { (landscape, portrait) -> maxOf(landscape, portrait) })
      for ((id, fitting) in rows) {
        val (landscape, portrait) = fitting
        val views = draw(context, today, portrait)
        manager.updateAppWidget(id, if (landscape == portrait) views else RemoteViews(draw(context, today, landscape), views))
      }
    }

    /** `refresh` on a thread of its own, for a caller on the main thread. */
    fun refreshLater(context: Context) {
      val app = context.applicationContext
      Thread {
        try {
          refresh(app)
        } catch (e: Throwable) {
          Log.e(TAG, "drawing the widget failed", e)
        }
      }.start()
    }

    /** Today's tasks for `rows` rows, or null when PLA cannot say: then the widget asks to open it. */
    private fun ask(context: Context, rows: Int): Today? =
      try {
        val answer = JSONObject(Headless.widgetToday(Headless.dataDir(context), rows))
        answer.optJSONObject("ok")?.let(::parse).also {
          if (it == null) Log.w(TAG, "no tasks: ${answer.optString("error")}")
        }
      } catch (e: Throwable) {
        Log.e(TAG, "asking for today's tasks failed", e)
        null
      }

    private fun parse(ok: JSONObject): Today {
      val today = ok.getJSONObject("today")
      val texts = ok.getJSONObject("texts")
      val tasks = today.getJSONArray("tasks")
      val rows = (0 until tasks.length()).map { i ->
        val t = tasks.getJSONObject(i)
        val time = if (t.isNull("time")) null else t.getString("time")
        WidgetRow(t.getString("task_id"), t.getString("title"), time, t.getBoolean("overdue"), t.getBoolean("done"))
      }
      return Today(
        WidgetAnswer(today.getBoolean("notes_only"), today.getInt("open"), today.getInt("more"), rows),
        texts.getString("title"),
        texts.getString("empty"),
        texts.getString("notes_only"),
        texts.getString("more"),
        WidgetStates(texts.getString("todo"), texts.getString("overdue"), texts.getString("done")),
      )
    }

    /** Sets every part anew: the launcher may apply this over what it already shows. */
    private fun draw(context: Context, today: Today?, rows: Int): RemoteViews {
      val views = RemoteViews(context.packageName, R.layout.widget_today)
      val view = WidgetPlan.view(today?.answer?.let { WidgetPlan.fit(it, rows) })
      val message = when (view) {
        is WidgetView.Rows -> null
        WidgetView.Empty -> today?.empty
        WidgetView.NotesOnly -> today?.notesOnly
        WidgetView.Failed -> context.getString(R.string.widget_failed)
      }
      views.setTextViewText(R.id.widget_title, today?.title ?: context.getString(R.string.app_name))
      val more = if (view is WidgetView.Rows) view.more else 0
      show(views, R.id.widget_more, today?.more?.replace("{n}", more.toString()).takeIf { more > 0 })
      show(views, R.id.widget_message, message)
      views.setViewVisibility(R.id.widget_rows, if (view is WidgetView.Rows) View.VISIBLE else View.GONE)
      views.removeAllViews(R.id.widget_rows)
      if (view is WidgetView.Rows && today != null) {
        for (row in view.list) views.addView(R.id.widget_rows, task(context, row, today.states))
      }
      val open = openApp(context, "pla://today")
      views.setOnClickPendingIntent(R.id.widget_header, open)
      views.setOnClickPendingIntent(R.id.widget_message, open)
      views.setOnClickPendingIntent(R.id.widget_add, openApp(context, "pla://capture"))
      views.setOnClickPendingIntent(R.id.widget_refresh, broadcast(context, 0, Intent(context, TodayWidget::class.java).setAction(ACTION_REFRESH)))
      return views
    }

    /**
     * One task. Colours come from the layout (`@color/widget_*`), not from here: the launcher then
     * follows a change to the dark theme without PLA. Hence two views for each text that has two.
     */
    private fun task(context: Context, row: WidgetRow, states: WidgetStates): RemoteViews {
      val views = RemoteViews(context.packageName, R.layout.widget_task)
      show(views, R.id.task_title, row.title.takeUnless { row.done })
      show(views, R.id.task_title_done, row.title.takeIf { row.done })
      show(views, R.id.task_time, row.time.takeUnless { row.overdue })
      show(views, R.id.task_overdue, states.overdue.takeIf { row.overdue })
      views.setImageViewResource(R.id.task_check, if (row.done) R.drawable.ic_widget_check else R.drawable.ic_widget_circle)
      views.setContentDescription(R.id.task_check, WidgetPlan.spoken(row, states))
      val wanted = !row.done
      val set = Intent(context, TodayWidget::class.java).setAction(ACTION_SET).putExtra(TASK, row.taskId).putExtra(DONE, wanted)
      views.setOnClickPendingIntent(R.id.task_check, broadcast(context, WidgetPlan.requestCode(row.taskId, wanted), set))
      return views
    }

    private fun show(views: RemoteViews, id: Int, text: String?) {
      views.setTextViewText(id, text ?: "")
      views.setViewVisibility(id, if (text == null) View.GONE else View.VISIBLE)
    }

    private fun broadcast(context: Context, request: Int, intent: Intent): PendingIntent =
      PendingIntent.getBroadcast(context, request, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)

    /** As the launcher's shortcuts do: the storage plugin reads the `pla://` link. */
    private fun openApp(context: Context, link: String): PendingIntent =
      PendingIntent.getActivity(
        context, 0,
        Intent(Intent.ACTION_VIEW, Uri.parse(link), context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        PendingIntent.FLAG_IMMUTABLE
      )
  }
}
