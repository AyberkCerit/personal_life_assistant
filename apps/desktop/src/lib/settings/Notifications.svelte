<script lang="ts">
  import type { Failure } from "../i18n";
  import ErrorBanner from "../ui/ErrorBanner.svelte";
  import { onMount } from "svelte";
  import Bell from "@lucide/svelte/icons/bell";
  import BellOff from "@lucide/svelte/icons/bell-off";
  import ExternalLink from "@lucide/svelte/icons/external-link";
  import { api } from "../api";
  import { t } from "../i18n";
  import { buttons, system } from "../platform";
  import { attempt, describeError, notifySection } from "../settings";
  import Button from "../ui/Button.svelte";
  import Icon from "../ui/Icon.svelte";

  // FR-TSK-015: say when the system hides PLA's notifications, and where to turn them on.
  let on = $state<boolean | null>(null);
  let sent = $state(false);
  let asking = $state(false);
  let refused = $state(false);
  let error = $state<string | Failure | null>(null);

  const section = $derived(notifySection(system, on, refused));

  async function act(action: () => Promise<void>) {
    error = null;
    error = await attempt(action);
  }

  async function sendTest() {
    sent = false;
    await act(async () => {
      await api.sendTestNotification();
      sent = true;
    });
  }

  /** MOB-NTF-005: the phone's own question; it answers with what is allowed afterwards. */
  async function ask() {
    asking = true;
    await act(async () => {
      on = (await api.requestNotifications()).notifications;
      refused = !on;
    });
    asking = false;
  }

  onMount(() => {
    const check = () => void api.notificationStatus().then((v) => (on = v), (e) => (error = describeError(e)));
    // back from the system's settings: a window gets the focus, a phone's page becomes visible
    const visible = () => document.visibilityState === "visible" && !asking && check();
    check();
    window.addEventListener("focus", check);
    document.addEventListener("visibilitychange", visible);
    return () => {
      window.removeEventListener("focus", check);
      document.removeEventListener("visibilitychange", visible);
    };
  });
</script>

{#if section.state}
  <p class="state" class:off={!on} role="status"><Icon icon={on ? Bell : BellOff} />{t(section.state)}</p>
{/if}
<div class="actions">
  {#if buttons.notificationSettings}
    <Button icon={ExternalLink} onclick={() => void act(() => api.openPlace("notification_settings"))}>{t("settings.notify.openWindows")}</Button>
  {/if}
  {#if section.ask}
    <Button variant="primary" disabled={asking} onclick={() => void ask()}>{t("mobile.alarms.allowNotifications")}</Button>
  {/if}
  {#if section.test}
    <Button onclick={() => void sendTest()}>{t("settings.notify.test")}</Button>
  {/if}
</div>
{#each section.notes as note (note)}<p class="hint">{t(note)}</p>{/each}
{#if sent}<p class="hint" role="status">{t("settings.notify.sent")}</p>{/if}
{#if error}<ErrorBanner {error} />{/if}

<style>
  .state { display: flex; gap: var(--space-2); align-items: flex-start; margin: var(--space-2) 0 var(--space-3); font-size: var(--text-md); }
  .state :global(svg) { flex: none; margin-top: 2px; color: var(--color-accent); }
  .state.off :global(svg) { color: var(--color-warning); }
  .actions { display: flex; gap: var(--space-2); flex-wrap: wrap; }
  .hint { margin: var(--space-2) 0 0; color: var(--color-text-muted); font-size: var(--text-sm); }
</style>
