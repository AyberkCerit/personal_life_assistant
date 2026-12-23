<script lang="ts">
  import type { Failure } from "../i18n";
  import ErrorBanner from "../ui/ErrorBanner.svelte";
  import { onMount, tick } from "svelte";
  import { api, type SettingsView } from "../api";
  import { lang, t, type Lang } from "../i18n";
  import { buttons } from "../platform";
  import { describeError } from "../settings";
  import type { ThemePref } from "../../theme/mode";
  import Checkbox from "../ui/Checkbox.svelte";
  import Row from "./Row.svelte";

  let {
    onLanguage,
    onTheme,
    focusLanguage = false,
  }: { onLanguage: (l: Lang) => Promise<void>; onTheme: (theme: ThemePref) => Promise<void>; focusLanguage?: boolean } = $props();
  let languageSelect: HTMLSelectElement | undefined = $state();

  let view = $state<SettingsView | null>(null);
  // MOB-CAP-001: only a phone receives shares from other apps
  const phone = document.documentElement.dataset.shell === "mobile";
  let error = $state<string | Failure | null>(null);
  let revision = $state(0); // bumped after a refused change: the controls are drawn again from what is saved

  async function run(action: () => Promise<void>) {
    error = null;
    try {
      await action();
    } catch (e) {
      error = describeError(e);
      view = await api.settingsGet(); // the controls show what is really saved (settings final review M5)
      revision++;
    }
  }

  onMount(() => {
    void api.settingsGet().then(async (v) => {
      view = v;
      await tick();
      if (focusLanguage) languageSelect?.focus();
    });
    const un = api.onAutostartChanged((on) => view && (view = { ...view, autostart: on }));
    return () => void un.then((f) => f());
  });
</script>

{#if view}
  {#key revision}
  <Row label={t("settings.language")} hint={t("settings.language.hint")} forId="set-language">
    <select id="set-language" bind:this={languageSelect} value={lang} onchange={(e) => void run(() => onLanguage(e.currentTarget.value as Lang))}>
      <option value="tr">Türkçe</option>
      <option value="en">English</option>
    </select>
  </Row>
  <Row label={t("settings.theme")} forId="set-theme">
    <select id="set-theme" value={view.theme} onchange={(e) => void run(() => onTheme(e.currentTarget.value as ThemePref))}>
      <option value="system">{t("settings.theme.system")}</option>
      <option value="dark">{t("settings.theme.dark")}</option>
      <option value="light">{t("settings.theme.light")}</option>
    </select>
  </Row>
  {#if phone}
    <Row label={t("settings.captureTarget")} hint={t("settings.captureTarget.hint")} forId="set-capture">
      <select id="set-capture" value={view.capture_target} onchange={(e) => void run(async () => void (view = await api.settingsSet("capture_target", e.currentTarget.value)))}>
        <option value="today">{t("settings.captureTarget.today")}</option>
        <option value="inbox">{t("settings.captureTarget.inbox")}</option>
      </select>
    </Row>
  {/if}
  <Row label={t("settings.notesOnly")} hint={t("settings.notesOnly.hint")}>
    <Checkbox checked={view.notes_only} label={t("settings.notesOnly")} hideLabel onchange={(on) => void run(async () => void (view = await api.setNotesOnly(on)))} />
  </Row>
  {#if phone}
    <Row label={t("settings.onlyCharging")} hint={t("settings.onlyCharging.hint")}>
      <Checkbox
        checked={view.model_only_while_charging}
        label={t("settings.onlyCharging")}
        hideLabel
        onchange={(on) => void run(async () => void (view = await api.setOnlyWhileCharging(on)))}
      />
    </Row>
  {/if}
  {#if buttons.autostart}
    <Row label={t("settings.autostart")} hint={t("settings.autostart.hint")}>
      <Checkbox checked={view.autostart} label={t("settings.autostart")} hideLabel onchange={(on) => void run(() => api.setAutostart(on))} />
    </Row>
  {/if}
  {/key}
{/if}
{#if error}<ErrorBanner {error} />{/if}
