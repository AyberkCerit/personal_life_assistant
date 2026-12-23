<script lang="ts">
  import RecoveredBanner from "../RecoveredBanner.svelte";
  // The phone's first-run wizard (mobile plan Task 2.4): language → storage → folder name → done.
  // The desktop wizard does not fit a phone (a centred column in a window that never scrolls, a
  // folder path to type, a model step the phone has no use for in M2), so the phone has its own,
  // a full-screen page that scrolls between the system bars, with the buttons always in reach.
  import { onMount, tick, untrack } from "svelte";
  import ArrowLeft from "@lucide/svelte/icons/arrow-left";
  import ArrowRight from "@lucide/svelte/icons/arrow-right";
  import Check from "@lucide/svelte/icons/check";
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import Info from "@lucide/svelte/icons/info";
  import { api, type VaultInfo } from "../api";
  import { failure, lang, t, tf, type Failure, type Lang } from "../i18n";
  import { folderAdvice, setupError, type Advice } from "../wizard";
  import { DEFAULT_VAULT_NAME, MOBILE_STEPS, mobileSetupError, storageReady, validName, vaultPathFor, wizardBack, type MobileProgress, type MobileStep, type StorageStatus } from "../storageChoice";
  import StorageChoice from "./StorageChoice.svelte";
  import Banner from "../ui/Banner.svelte";
  import Button from "../ui/Button.svelte";
  import ErrorBanner from "../ui/ErrorBanner.svelte";
  import Logo from "../ui/Logo.svelte";

  let { progress = $bindable(), onLang, onFinish, onCancel, recovered = false, onDismiss = () => {} }: {
    progress: MobileProgress;
    onLang: (l: Lang) => void;
    onFinish: (v: VaultInfo) => void;
    /** Opened from the settings: Back from the first step returns to the open vault (Y7). */
    onCancel?: () => void;
    /** The settings file was broken and set aside (FR-SET-018). */
    recovered?: boolean;
    onDismiss?: () => void;
  } = $props();

  let heading: HTMLHeadingElement | undefined = $state();
  let page: HTMLElement | undefined = $state();
  let status = $state<StorageStatus | null>(null);
  let asking = $state(false);
  let denied = $state(false);
  let busy = $state(false);
  let error = $state<string | Failure | null>(null);
  let checked = $state<{ path: string; advice: Advice[] }>({ path: "", advice: [] });

  const path = $derived(status && progress.mode ? vaultPathFor(progress.mode, status, progress.name) : "");
  const nameOk = $derived(validName(progress.name));
  const advice = $derived(checked.path === path ? checked.advice : []);
  const usable = $derived(nameOk && path !== "" && advice.every((a) => a.usable));

  async function go(step: MobileStep) {
    error = null;
    progress.step = step;
    await tick();
    page?.scrollTo(0, 0);
    heading?.focus(); // screen readers hear the new step
  }

  /** The Back button, and the phone's back; none while the folder is being set up. */
  export function back() {
    if (busy) return;
    const previous = onCancel ? wizardBack(progress.step, true) : wizardBack(progress.step);
    if (previous === "cancel") onCancel?.();
    else if (previous) void go(previous);
  }

  async function refreshStatus() {
    try {
      status = await api.storageStatus();
    } catch (e) {
      error = failure(e);
    }
  }

  async function chooseLanguage(l: Lang): Promise<boolean> {
    try {
      await api.setLanguage(l);
    } catch (e) {
      error = failure(e);
      return false;
    }
    if (l !== lang) {
      progress.refocus = true;
      onLang(l); // re-mounts the app in the new language
    }
    return true;
  }

  async function grant() {
    asking = true;
    error = null;
    try {
      status = await api.requestAllFiles();
      denied = !status.all_files;
    } catch (e) {
      error = failure(e);
    } finally {
      asking = false;
    }
  }

  async function useFolder() {
    if (!progress.mode) return;
    busy = true;
    error = null;
    try {
      progress.opened = await api.mobileSetupVault(progress.mode, progress.name, lang);
      await go("done");
    } catch (e) {
      const own = mobileSetupError(String(e));
      if (own) error = t(own);
      else {
        const { key, path: p, reason, reasonKey } = setupError(String(e));
        error = key === "wizard.error.other" ? failure(e) : tf(key, { path: p, reason: reasonKey ? t(reasonKey) : reason });
      }
    } finally {
      busy = false;
    }
  }

  async function finish() {
    if (!progress.opened) return;
    busy = true;
    try {
      await api.finishSetup();
      onFinish(progress.opened);
    } catch (e) {
      error = failure(e);
      busy = false;
    }
  }

  // What choosing this folder will do (FR-SET-005), a moment after the name stops changing.
  $effect(() => {
    const p = path;
    if (progress.step !== "vault" || p === "" || !nameOk) return;
    untrack(() => (error = null));
    const timer = setTimeout(() => {
      void api.inspectVaultFolder(p).then((r) => (checked = { path: p, advice: folderAdvice(r) }));
    }, 200);
    return () => clearTimeout(timer);
  });

  onMount(() => {
    void refreshStatus();
    if (progress.refocus) {
      progress.refocus = false; // the language switch re-mounted us: keep the focus on the choice
      document.querySelector<HTMLInputElement>(".mwizard input[name=lang]:checked")?.focus();
    }
    // Access given from the system settings by another route shows when PLA comes back.
    const visible = () => document.visibilityState === "visible" && void refreshStatus();
    document.addEventListener("visibilitychange", visible);
    return () => document.removeEventListener("visibilitychange", visible);
  });

  const adviceIcon = (a: Advice) => (a.tone === "danger" ? CircleAlert : Info);
  const adviceKind = (a: Advice) => (a.tone === "info" ? "reminder" : a.tone);
</script>

<main class="mwizard" bind:this={page}>
  <header>
    <Logo size={32} />
    <ol class="dots" aria-hidden="true">
      {#each MOBILE_STEPS as s, i (s)}
        <li class:current={s === progress.step} class:past={i < MOBILE_STEPS.indexOf(progress.step)}></li>
      {/each}
    </ol>
    <p class="step">{tf("wizard.step", { n: MOBILE_STEPS.indexOf(progress.step) + 1 })}</p>
  </header>

  {#if recovered}<RecoveredBanner onClose={onDismiss} />{/if}

  <section class="content">
    {#if progress.step === "language"}
      <h1 bind:this={heading} tabindex="-1">{t("wizard.language.title")}</h1>
      <p class="body">{t("wizard.language.body")}</p>
      <div class="langs" role="radiogroup" aria-label={t("wizard.language.title")}>
        {#each [["tr", "Türkçe"], ["en", "English"]] as [code, name] (code)}
          <label class="lang" class:selected={lang === code}>
            <input type="radio" name="lang" value={code} checked={lang === code} onchange={() => void chooseLanguage(code as Lang)} />
            <span>{name}</span>
          </label>
        {/each}
      </div>
    {:else if progress.step === "storage"}
      <h1 bind:this={heading} tabindex="-1">{t("mobile.storage.title")}</h1>
      <p class="body">{t("mobile.storage.body")}</p>
      {#if status}
        <StorageChoice {status} bind:mode={progress.mode} {asking} {denied} onGrant={() => void grant()} />
      {/if}
    {:else if progress.step === "vault"}
      <h1 bind:this={heading} tabindex="-1">{t("mobile.vault.title")}</h1>
      <p class="body">{t("mobile.vault.body")}</p>
      <label class="field">
        <span>{t("mobile.vault.name")}</span>
        <input type="text" bind:value={progress.name} placeholder={DEFAULT_VAULT_NAME} spellcheck="false" autocapitalize="off" aria-invalid={!nameOk} enterkeyhint="done"
          onkeydown={(e) => e.key === "Enter" && usable && !busy && void useFolder()} />
      </label>
      {#if !nameOk}<p class="bad" role="status">{t("mobile.storage.error.bad_name")}</p>{/if}
      <p class="where"><span>{t("mobile.vault.where")}</span><code>{path}</code></p>
      <div class="advice" aria-live="polite">
        {#each advice as a (a.key)}
          <Banner kind={adviceKind(a)} icon={adviceIcon(a)}>{tf(a.key, { count: a.count ?? 0 })}</Banner>
        {/each}
      </div>
    {:else}
      <h1 bind:this={heading} tabindex="-1">{t("wizard.done.title")}</h1>
      <p class="where"><span>{t("wizard.done.vault")}</span><code>{progress.opened?.path}</code></p>
      {#if progress.mode === "app"}
        <Banner kind="warning" icon={CircleAlert}>{t("mobile.appStorage.banner")}</Banner>
      {/if}
    {/if}

    {#if error}<ErrorBanner {error} />{/if}
  </section>

  <footer>
    {#if wizardBack(progress.step)}
      <Button variant="quiet" icon={ArrowLeft} disabled={busy} onclick={back}>{t("wizard.back")}</Button>
    {/if}
    <span class="spacer"></span>
    {#if progress.step === "language"}
      <Button variant="primary" icon={ArrowRight} onclick={() => void chooseLanguage(lang).then((ok) => (ok ? go("storage") : undefined))}>{t("wizard.next")}</Button>
    {:else if progress.step === "storage"}
      <Button variant="primary" icon={ArrowRight} disabled={!storageReady(progress.mode, status)} onclick={() => void go("vault")}>{t("wizard.next")}</Button>
    {:else if progress.step === "vault"}
      <Button variant="primary" disabled={!usable || busy} onclick={() => void useFolder()}>{t("wizard.vault.use")}</Button>
    {:else}
      <Button variant="primary" icon={Check} disabled={busy} onclick={() => void finish()}>{t("wizard.done.start")}</Button>
    {/if}
  </footer>
</main>

<style>
  /* the whole screen, scrolling between the system bars; the footer stays in reach of the thumb */
  .mwizard {
    position: fixed; inset: 0; overflow-y: auto; overscroll-behavior: contain;
    display: flex; flex-direction: column;
    padding: var(--safe-top) 0 0;
    background: var(--color-surface-reading);
  }
  header { display: flex; align-items: center; gap: var(--space-3); padding: var(--space-4) var(--space-4) 0; }
  .dots { display: flex; gap: var(--space-1); list-style: none; margin: 0; padding: 0; }
  .dots li { width: 1.25rem; height: 0.25rem; border-radius: var(--radius-full); background: var(--color-border-strong); }
  .dots li.past { background: var(--color-accent); }
  .dots li.current { width: 2rem; background: var(--color-accent); }
  .step { margin: 0 0 0 auto; color: var(--color-text-muted); font-size: var(--text-sm); }
  .content { flex: 1; display: flex; flex-direction: column; gap: var(--space-3); padding: var(--space-6) var(--space-4); }
  h1 { margin: 0; font-size: var(--text-2xl); font-weight: 600; outline: none; }
  p { margin: 0; }
  .body { color: var(--color-text-muted); }
  .langs { display: flex; flex-direction: column; gap: var(--space-2); }
  .lang {
    display: flex; align-items: center; gap: var(--space-3); min-height: var(--size-touch); padding: 0 var(--space-4);
    border: 1px solid var(--color-border-strong); border-radius: var(--radius-lg); cursor: pointer;
  }
  .lang.selected { border-color: var(--color-accent); background: var(--color-accent-subtle); }
  .lang input { accent-color: var(--color-accent); margin: 0; width: 1.25rem; height: 1.25rem; }
  .field { display: flex; flex-direction: column; gap: var(--space-1); font-size: var(--text-sm); color: var(--color-text-muted); }
  .field input {
    min-height: var(--size-touch); font: inherit; font-size: var(--text-lg); color: var(--color-text);
    background: var(--color-surface-raised); border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-md); padding: 0 var(--space-3);
  }
  .field input:focus-visible { outline: 2px solid var(--color-accent); outline-offset: 1px; }
  .field input[aria-invalid="true"] { border-color: var(--color-danger); }
  .bad { color: var(--color-danger); font-size: var(--text-sm); }
  .where { display: flex; flex-direction: column; gap: var(--space-1); font-size: var(--text-sm); color: var(--color-text-muted); }
  .where code { font-family: var(--font-mono); color: var(--color-text); overflow-wrap: anywhere; }
  .advice { display: flex; flex-direction: column; }
  .content :global(.banner) { margin: 0 0 var(--space-2); }
  footer {
    position: sticky; bottom: 0; display: flex; align-items: center; gap: var(--space-2);
    padding: var(--space-3) var(--space-4) calc(var(--space-3) + var(--safe-bottom));
    background: var(--color-surface-reading); border-top: 1px solid var(--color-border);
  }
  footer :global(.btn) { min-height: var(--size-touch); }
  .spacer { flex: 1; }
</style>
