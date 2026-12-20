<script lang="ts">
  // MOB-VLT-006: the vault is also used by another PLA device and sync is off. The user turns sync
  // on (M5), or picks "notes only" (no extraction or reminders on this phone) or goes on; the answer is
  // saved and the warning is not shown again. The choice can be changed in the settings.
  import MonitorSmartphone from "@lucide/svelte/icons/monitor-smartphone";
  import type { OtherDevice } from "../api";
  import { t } from "../i18n";
  import { deviceNames } from "../otherDevices";
  import Banner from "../ui/Banner.svelte";
  import Button from "../ui/Button.svelte";

  let { devices, busy, onAnswer, onSync }: { devices: OtherDevice[]; busy: boolean; onAnswer: (notesOnly: boolean) => void; onSync: () => void } = $props();
</script>

<Banner kind="warning" icon={MonitorSmartphone} role="alert">
  <p>{t("mobile.otherDevice.body").replace("{devices}", deviceNames(devices, t("mobile.otherDevice.unknown")))}</p>
  <!-- under the text, not beside it: a phone is too narrow for both -->
  <div class="choices">
    <Button variant="primary" disabled={busy} onclick={onSync}>{t("mobile.otherDevice.sync")}</Button>
    <Button variant="secondary" disabled={busy} onclick={() => onAnswer(true)}>{t("mobile.otherDevice.notesOnly")}</Button>
    <Button variant="secondary" disabled={busy} onclick={() => onAnswer(false)}>{t("mobile.otherDevice.continue")}</Button>
  </div>
</Banner>

<style>
  p { margin: 0; overflow-wrap: break-word; }
  .choices { display: flex; flex-wrap: wrap; gap: var(--space-2); margin-top: var(--space-2); }
  .choices :global(.btn) { min-height: var(--size-touch); }
</style>
