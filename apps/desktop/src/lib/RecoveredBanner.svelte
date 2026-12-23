<script lang="ts">
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import Banner from "./ui/Banner.svelte";
  import { t } from "./i18n";

  // FR-SET-018: a broken settings.json was set aside; without a word the wizard comes from nowhere.
  let { onClose }: { onClose: () => void } = $props();
</script>

<Banner kind="warning" icon={CircleAlert} role="alert" {onClose}>{t("settings.recovered")}</Banner>
