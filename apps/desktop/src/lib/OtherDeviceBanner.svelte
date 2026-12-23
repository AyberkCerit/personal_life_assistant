<script lang="ts">
  // MOB-VLT-006: the vault is also used by another PLA device and sync is off. The user turns sync
  // on (M5), or picks "notes only" (no extraction or reminders on this device) or goes on; the answer
  // is saved and the warning is not shown again. The choice can be changed in the settings. On the
  // computer too: it said nothing while a phone used its vault (user test finding B-09).
  import MonitorSmartphone from "@lucide/svelte/icons/monitor-smartphone";
  import { t } from "./i18n";
  import { deviceNames, type otherDeviceWarning } from "./otherDevices.svelte";
  import Banner from "./ui/Banner.svelte";
  import Button from "./ui/Button.svelte";

  let { warning }: { warning: ReturnType<typeof otherDeviceWarning> } = $props();
</script>

{#if warning.devices.length > 0}
  <Banner kind="warning" icon={MonitorSmartphone} role="alert">
    <p>{t("mobile.otherDevice.body").replace("{devices}", deviceNames(warning.devices, t("mobile.otherDevice.unknown")))}</p>
    <!-- under the text, not beside it: a phone is too narrow for both -->
    <div class="choices">
      <Button variant="primary" disabled={warning.busy} onclick={() => void warning.sync()}>{t("mobile.otherDevice.sync")}</Button>
      <Button variant="secondary" disabled={warning.busy} onclick={() => void warning.notesOnly()}>{t("mobile.otherDevice.notesOnly")}</Button>
      <Button variant="secondary" disabled={warning.busy} onclick={() => void warning.goOn()}>{t("mobile.otherDevice.continue")}</Button>
    </div>
  </Banner>
{/if}

<style>
  p { margin: 0; overflow-wrap: break-word; }
  .choices { display: flex; flex-wrap: wrap; gap: var(--space-2); margin-top: var(--space-2); }
</style>
