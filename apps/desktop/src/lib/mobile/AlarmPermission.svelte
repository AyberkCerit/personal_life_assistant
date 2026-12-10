<script lang="ts">
  // MOB-NTF-005, -006: once a reminder exists, the phone says what its reminders need. Without
  // notifications none shows; without exact alarms they come within a few minutes of their time,
  // which PLA lives with (İK-07). Each card is shown once; "Not now" counts as an answer.
  import BellRing from "@lucide/svelte/icons/bell-ring";
  import type { AlarmAsk } from "../alarmPermission";
  import { t } from "../i18n";
  import Banner from "../ui/Banner.svelte";
  import Button from "../ui/Button.svelte";

  let { ask, busy, onAllow, onLater }: { ask: AlarmAsk; busy: boolean; onAllow: () => void; onLater: () => void } = $props();
</script>

<Banner kind="reminder" icon={BellRing} role="status">
  <p>{t(ask === "notifications" ? "mobile.alarms.notificationsBody" : "mobile.alarms.exactBody")}</p>
  <!-- under the text, not beside it: a phone is too narrow for both -->
  <div class="choices">
    <Button variant="primary" disabled={busy} onclick={onAllow}>
      {t(ask === "notifications" ? "mobile.alarms.allowNotifications" : "mobile.alarms.openExact")}
    </Button>
    <Button variant="secondary" disabled={busy} onclick={onLater}>{t("mobile.alarms.later")}</Button>
  </div>
</Banner>

<style>
  p { margin: 0; overflow-wrap: break-word; }
  .choices { display: flex; flex-wrap: wrap; gap: var(--space-2); margin-top: var(--space-2); }
  .choices :global(.btn) { min-height: var(--size-touch); }
</style>
