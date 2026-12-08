<script lang="ts">
  // Barra superiore della variante mobile: dispositivo (apre il remoto), pallino di registrazione, 1×, Run/Stop e menu ⋮.
  // Il menu raccoglie viste, screenshot, registrazioni, Spiegazioni, lingua, simulatore e disconnessione.
  import type { Status, ViewMode } from '../types'
  import type { MobileTopBarProps } from './types'
  import { disconnectRemote, useSimulator } from '../api'
  import { toggleCommand } from '../shell/keys'
  import { deviceChip } from '../shell/remote'
  import RemoteModal from '../shell/RemoteModal.svelte'
  import RecordingsPanel from '../shell/RecordingsPanel.svelte'
  import { tr as trShell } from '../i18n/msg/shell'
  import { DOWNLOAD_ATTEMPTS } from '../shell/remote'
  import { tr } from '../i18n/msg/mobile'
  import { backendText } from '../i18n/msg/rust'
  import { LOCALES, LOCALE_NAMES, getLocale, setLocale, type Locale } from '../i18n/i18n.svelte'

  let { status, recording, mode, explain, onrun, onsingle, onmode, onexplain, onscreenshot }: MobileTopBarProps = $props()

  const VIEWS = [
    { mode: 'time', label: 'viewTime' },
    { mode: 'spectrum', label: 'viewSpectrum' },
    { mode: 'xy', label: 'viewXy' },
  ] as const

  let menuOpen = $state(false)
  let remoteOpen = $state(false)
  let recordingsOpen = $state(false)
  let commandError = $state<string | null>(null)
  let wrap: HTMLDivElement | undefined = $state()

  let chip = $derived(deviceChip(status))
  let isStopped = $derived(!status || status.runState === 'stopped')
  let runCls = $derived(isStopped ? 'run' : 'stop')
  let runLabel = $derived(toggleCommand(status?.runState ?? 'stopped') === 'run' ? 'Run' : 'Stop')
  // Download di una registrazione remota: sul desktop è un chip nella barra, qui una riga sotto.
  let download = $derived.by(() => {
    const d = status?.download
    if (!d) return null
    if (d.error) return { error: true, text: tr('downloadFailed', { name: d.name, error: backendText(d.error) }) }
    const pct = d.total > 0 ? Math.min(100, Math.floor((d.done * 100) / d.total)) : 0
    if (d.attempt > 1) return { error: false, text: tr('downloadRetrying', { name: d.name, pct, attempt: d.attempt, max: DOWNLOAD_ATTEMPTS }) }
    return { error: false, text: tr('downloadProgress', { name: d.name, pct }) }
  })

  function onwindowpointer(event: PointerEvent) {
    if (menuOpen && wrap && !wrap.contains(event.target as Node)) menuOpen = false
  }

  async function command(action: () => Promise<void>) {
    commandError = null
    try {
      await action()
    } catch (err) {
      commandError = String(err)
    }
  }

  function choose(action: () => void) {
    menuOpen = false
    action()
  }
</script>

<svelte:window onpointerdown={onwindowpointer} />

<div class="wrap" bind:this={wrap}>
  <div class="top">
    <button class="conn" data-help="device" onclick={() => (remoteOpen = true)} aria-label={trShell('deviceAria', { stato: chip.label })}>
      <span class="dot" style="background:{chip.color};box-shadow:0 0 8px {chip.color}"></span>
      <span class="host mono">{chip.name}</span>
    </button>
    {#if recording?.running}
      <span class="rec" title={recording.path} aria-hidden="true"></span>
    {/if}
    <button class="btn icon" data-help="single" aria-label={tr('singleAria')} title={trShell('single')} onclick={onsingle}>1×</button>
    <button class="btn {runCls}" data-help={isStopped ? 'run' : 'stop'} onclick={onrun}>{runLabel}</button>
    <button class="btn icon" aria-label={tr('menu')} aria-expanded={menuOpen} onclick={() => (menuOpen = !menuOpen)}>⋮</button>
  </div>

  {#if menuOpen}
    <div class="menu">
      <div class="segrow" role="group" aria-label={trShell('viewGroup')}>
        {#each VIEWS as view (view.mode)}
          <button class="seg {view.mode === mode ? 'on' : ''}" aria-pressed={view.mode === mode}
            onclick={() => onmode(view.mode)}>{trShell(view.label)}</button>
        {/each}
      </div>
      <button onclick={() => choose(onscreenshot)}>{tr('menuScreenshot')} <span>⤓</span></button>
      {#if status?.source === 'remote'}
        <button onclick={() => choose(() => (recordingsOpen = true))}>{tr('menuRecordings')} <span>›</span></button>
      {/if}
      <button class={explain ? 'on' : ''} aria-pressed={explain} onclick={() => choose(onexplain)}>{trShell('explain')} <span>i</span></button>
      <label class="row">
        <span>{trShell('langLabel')}</span>
        <select class="lang" aria-label={trShell('langLabel')} value={getLocale()}
          onchange={(event) => setLocale(event.currentTarget.value as Locale)}>
          {#each LOCALES as locale (locale)}
            <option value={locale}>{LOCALE_NAMES[locale]}</option>
          {/each}
        </select>
      </label>
      {#if status?.source !== 'simulator'}
        <button onclick={() => choose(() => command(useSimulator))}>{trShell('simulator')}</button>
      {/if}
      {#if status?.source === 'remote'}
        <button class="danger" onclick={() => choose(() => command(disconnectRemote))}>{trShell('deviceDisconnect')}</button>
      {/if}
    </div>
  {/if}
</div>

{#if explain}
  <div class="helpbar" role="status">
    <span>{tr('explainHint')}</span>
    <button class="btn" onclick={onexplain}>{tr('explainDone')}</button>
  </div>
{/if}
{#if download}
  <div role={download.error ? 'alert' : 'status'} class="line {download.error ? 'err' : 'dl'}">{download.text}</div>
{/if}
{#if commandError}
  <div role="alert" class="line err">{backendText(commandError)}</div>
{/if}
{#if remoteOpen}
  <RemoteModal onclose={() => (remoteOpen = false)} />
{/if}
{#if recordingsOpen}
  <RecordingsPanel onclose={() => (recordingsOpen = false)} />
{/if}

<style>
  .wrap {
    position: relative;
    flex: none;
    z-index: 8;
  }
  .top {
    height: 54px;
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 12px;
    border-bottom: 1px solid #20262e;
  }
  .conn {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    height: 38px;
    padding: 0 12px;
    border-radius: 999px;
    background: #0f1215;
    border: 1px solid #20262e;
    font-size: 13px;
    font-weight: 600;
    text-align: left;
    color: inherit;
  }
  .conn .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    flex: none;
  }
  .conn .host {
    min-width: 0;
    font-size: 12px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .rec {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: #ff6b6b;
    flex: none;
  }
  .btn.icon {
    padding: 0;
    width: 42px;
  }
  .menu {
    position: absolute;
    top: 58px;
    right: 10px;
    width: 230px;
    padding: 6px;
    border-radius: 14px;
    background: #141820;
    border: 1px solid #2a313b;
    box-shadow: 0 16px 40px #000c;
    display: flex;
    flex-direction: column;
  }
  .menu > button,
  .menu .row {
    width: 100%;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    height: 46px;
    min-height: 46px;
    padding: 0 12px;
    border: 0;
    border-radius: 9px;
    background: transparent;
    font-size: 14px;
    font-weight: 600;
    text-align: left;
    color: inherit;
  }
  .menu > button:active {
    background: #222833;
  }
  .menu > button.on {
    background: #2c3443;
    color: #fff;
  }
  .menu > button.danger {
    color: #f87171;
  }
  .menu .segrow {
    align-self: stretch;
    justify-content: space-between;
    margin: 2px 0 4px;
  }
  .menu .segrow .seg {
    flex: 1;
    min-height: 44px;
  }
  .menu .lang {
    cursor: pointer;
    color: #e8ebef;
    background: transparent;
    border: 0;
    font: inherit;
    font-weight: 600;
    font-size: 13px;
  }
  .line {
    flex: none;
    font-size: 13px;
    padding: 6px 12px;
    text-wrap: pretty;
    overflow-wrap: anywhere;
  }
  .err {
    color: #f87171;
  }
  .dl {
    color: #4da3ff;
  }
  .helpbar {
    flex: none;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 12px;
    background: #16233a;
    color: #cfe0ff;
    font-size: 13px;
  }
  .helpbar span {
    flex: 1;
  }
  .helpbar .btn {
    height: 34px;
    padding: 0 14px;
  }
</style>
