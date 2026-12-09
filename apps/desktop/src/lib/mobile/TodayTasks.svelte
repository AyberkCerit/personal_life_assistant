<script lang="ts">
  // Today's tasks above today's note on the Today tab (mobile spec § 11.2). Folded by default so the
  // note keeps the screen; the full lists live on the Tasks tab.
  import ChevronDown from "@lucide/svelte/icons/chevron-down";
  import ChevronUp from "@lucide/svelte/icons/chevron-up";
  import { api, type Task } from "../api";
  import { failure, t, tf, type Failure } from "../i18n";
  import { taskError, todayIso } from "../tasks";
  import TaskRow from "../TaskRow.svelte";
  import ErrorBanner from "../ui/ErrorBanner.svelte";

  let {
    version,
    onOpenSource,
    onChanged,
  }: { version: number; onOpenSource: (path: string, blockText: string | null) => void; onChanged: () => void } = $props();

  let open = $state(false);
  let tasks = $state<Task[]>([]);
  let error = $state<string | Failure | null>(null);
  let today = $state(todayIso());
  const pending = $derived(tasks.filter((task) => task.status === "open"));

  function errorText(e: unknown): string | Failure {
    const { key, detail } = taskError(String(e));
    return key === "tasks.error.other" ? failure(e) : tf(key, { detail });
  }

  let loads = 0;
  async function load() {
    const mine = ++loads;
    today = todayIso();
    try {
      const found = await api.listTasks("today");
      if (mine === loads) tasks = found;
    } catch (e) {
      if (mine === loads) error = errorText(e);
    }
  }

  async function run(action: () => Promise<unknown>): Promise<boolean> {
    let ok = true;
    try {
      await action();
      error = null;
      onChanged();
    } catch (e) {
      error = errorText(e);
      ok = false;
    }
    await load();
    return ok;
  }

  $effect(() => {
    void version;
    void load();
  });
</script>

<section class="today-tasks">
  <button class="head" aria-expanded={open} onclick={() => (open = !open)}>
    <span>{t("mobile.todayTasks")}</span>
    <span class="count">{pending.length}</span>
    {#if open}<ChevronUp size={18} aria-hidden="true" />{:else}<ChevronDown size={18} aria-hidden="true" />{/if}
  </button>
  {#if open}
    <div class="list">
      {#if error}<ErrorBanner {error} />{/if}
      {#each tasks as task (task.task_id)}
        <TaskRow
          {task}
          {today}
          onDone={(done) => run(() => api.setTaskDone(task.task_id, done))}
          onSave={(input) => run(() => api.editTask(task.task_id, input))}
          onDelete={() => void run(() => api.deleteTask(task.task_id))}
          onOpenSource={() => task.note_path && onOpenSource(task.note_path, task.block_text)}
        />
      {:else}
        <p class="none">{t("mobile.todayTasks.none")}</p>
      {/each}
    </div>
  {/if}
</section>

<style>
  .today-tasks { flex: none; border-bottom: 1px solid var(--color-border); background: var(--color-surface-panel); }
  .head {
    width: 100%; min-height: var(--size-touch); display: flex; align-items: center; gap: var(--space-2);
    padding: 0 var(--space-4); border: 0; background: none; color: var(--color-text); font: inherit; font-weight: 600; cursor: pointer;
  }
  .head span:first-child { flex: 1; text-align: left; }
  .count {
    min-width: 1.5rem; padding: 0 var(--space-2); border-radius: var(--radius-full);
    background: var(--color-accent-subtle); color: var(--color-accent); font-size: var(--text-sm); text-align: center;
  }
  .list { max-height: 40vh; overflow-y: auto; padding: 0 var(--space-2) var(--space-2); }
  .none { margin: 0; padding: var(--space-2); color: var(--color-text-muted); }
</style>
