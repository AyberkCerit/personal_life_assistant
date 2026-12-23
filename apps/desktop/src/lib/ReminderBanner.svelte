<script lang="ts">
  import { onMount } from "svelte";
  import { api, type DueReminder } from "./api";
  import { lang, t } from "./i18n";
  import { reminderWhen, todayIso } from "./tasks";
  import AlarmClock from "@lucide/svelte/icons/alarm-clock";
  import Check from "@lucide/svelte/icons/check";
  import Clock from "@lucide/svelte/icons/clock";
  import History from "@lucide/svelte/icons/history";
  import X from "@lucide/svelte/icons/x";
  import Banner from "./ui/Banner.svelte";
  import Button from "./ui/Button.svelte";
  import IconButton from "./ui/IconButton.svelte";

  // `version` changes whenever tasks change in the panel, so answered reminders disappear here too.
  let { version, onChanged }: { version: number; onChanged: () => void } = $props();
  let due = $state<DueReminder[]>([]);
  let missed = $state<DueReminder[]>([]);
  const both = $derived(due.length > 0 && missed.length > 0);
  const labels = $derived({ today: t("tasks.today"), tomorrow: t("tasks.tomorrow"), noDate: t("tasks.noDate"), overdue: t("tasks.overdue") });

  // The list lives in the app, not only in events: the scheduler's first tick may come before this
  // banner listens (final review C1), and a reminder answered elsewhere must go (M2).
  async function refresh() {
    const lists = await api.pendingReminders();
    due = lists.due;
    missed = lists.missed;
  }

  async function act(id: string, action: "done" | "snooze") {
    due = due.filter((r) => r.task_id !== id);
    missed = missed.filter((r) => r.task_id !== id);
    await (action === "done" ? api.reminderDone(id) : api.reminderSnooze(id));
    onChanged();
  }

  async function dismiss() {
    missed = [];
    await api.dismissMissed();
  }

  $effect(() => {
    void version;
    void refresh();
  });

  onMount(() => {
    const subs = [api.onReminderDue(() => void refresh()), api.onMissedReminders(() => void refresh()), api.onTasksChanged(() => void refresh())];
    return () => subs.forEach((s) => void s.then((f) => f()));
  });
</script>

{#snippet item(r: DueReminder)}
  <li>
    <span class="what"><strong>{r.title}</strong> <span class="time">{reminderWhen(r.notify_at, todayIso(), labels, lang)}</span></span>
    <span class="acts">
      <Button variant="primary" icon={Check} aria-label={`${t("reminder.done")}: ${r.title}`} onclick={() => void act(r.task_id, "done")}>{t("reminder.done")}</Button>
      <Button icon={Clock} aria-label={`${t("reminder.snooze")}: ${r.title}`} onclick={() => void act(r.task_id, "snooze")}>{t("reminder.snooze")}</Button>
    </span>
  </li>
{/snippet}

{#if due.length}
  <Banner kind="reminder" icon={AlarmClock} role="alert">
    <ul class:both>{#each due as r (r.task_id)}{@render item(r)}{/each}</ul>
  </Banner>
{/if}
{#if missed.length}
  <Banner kind="reminder" icon={History} role="region" label={t("reminder.missed")}>
    <h3>{t("reminder.missed")} ({missed.length})</h3>
    <ul class:both>{#each missed as r (r.task_id)}{@render item(r)}{/each}</ul>
    {#snippet actions()}
      <IconButton icon={X} label={t("reminder.dismiss")} onclick={() => void dismiss()} />
    {/snippet}
  </Banner>
{/if}

<style>
  h3 { margin: 0 0 var(--space-1); font-size: var(--text-sm); font-weight: 600; color: var(--color-text-muted); }
  /* a long list scrolls inside, so the note and the phone's tab bar stay on the screen; two lists
     share the height, and the padding keeps the buttons' focus rings from being cut */
  ul {
    list-style: none; margin: calc(-1 * var(--space-1)); padding: var(--space-1); display: flex; flex-direction: column; gap: var(--space-2);
    max-height: 40vh; overflow-y: auto;
  }
  ul.both { max-height: 20vh; }
  li { display: flex; gap: var(--space-2); align-items: center; flex-wrap: wrap; justify-content: space-between; }
  .what { min-width: 0; overflow-wrap: anywhere; }
  .time { color: var(--color-text-muted); font-size: var(--text-sm); }
  .acts { display: flex; flex-wrap: wrap; gap: var(--space-2); }
</style>
