<script lang="ts">
  // Barra superiore: dispositivo (USB, simulatore o remoto), Run/Stop, Singolo, stato, selettore di vista, registrazione, download, Spiegazioni, lingua e server MCP.
  // Screenshot è fuori da questa unità.
  import type { RecordingView, Status, ViewMode } from '../types'
  import Tip from '../help/Tip.svelte'
  import { disconnectRemote, retryDevice, useSimulator } from '../api'
  import { toggleCommand } from './keys'
  import { firmwareLabel, mcpChip, runPill } from './status'
  import { formatBytes } from './controls/file'
  import { deviceChip, downloadLabel } from './remote'
  import RemoteModal from './RemoteModal.svelte'
  import RecordingsPanel from './RecordingsPanel.svelte'
  import { tr } from '../i18n/msg/shell'
  import { LOCALES, LOCALE_NAMES, getLocale, setLocale, type Locale } from '../i18n/i18n.svelte'

  interface Props {
    status: Status | null
    mode: ViewMode
    /** Trigger agganciato; null se non si sa. */
    triggered: boolean | null
    /** Modalità Spiegazioni attiva. */
    explain: boolean
    onrun: () => void
    onsingle: () => void
    onmode: (mode: ViewMode) => void
    onexplain: () => void
    /** Registrazione in corso: la barra mostra REC e i frame scritti. */
    recording: RecordingView | null
  }

  let { status, mode, triggered, explain, onrun, onsingle, onmode, onexplain, recording }: Props = $props()

  const DEVICE_NOTE_KEY = { hardware: 'noteHardware', simulator: 'noteSimulator' } as const
  const VIEWS = [
    { mode: 'time', label: 'viewTime' },
    { mode: 'spectrum', label: 'viewSpectrum' },
    { mode: 'xy', label: 'viewXy' },
  ] as const

  let devOpen = $state(false)
  let remoteOpen = $state(false)
  let recordingsOpen = $state(false)
  let commandError = $state<string | null>(null)

  let chip = $derived(deviceChip(status))
  let remote = $derived(status?.remote ?? null)
  let quota = $derived(
    remote && remote.quotaUsed !== null && remote.quotaTotal !== null
      ? tr('remoteQuotaValue', { usato: formatBytes(remote.quotaUsed), totale: formatBytes(remote.quotaTotal) })
      : '—',
  )
  let calibration = $derived(status?.source === 'hardware' ? tr('calibrationRead') : '—')
  let firmware = $derived(firmwareLabel(status?.firmware ?? null))
  let devNote = $derived(
    status?.source === 'hardware' || status?.source === 'simulator'
      ? tr(DEVICE_NOTE_KEY[status.source])
      : status
        ? ''
        : tr('noteMissing'),
  )
  let pill = $derived(runPill(status, triggered))
  let mcp = $derived(status ? mcpChip(status.server) : { text: '—', color: '#8a94a1' })
  let isStopped = $derived(!status || status.runState === 'stopped')
  let runCls = $derived(isStopped ? 'run' : 'stop')
  let runLabel = $derived(toggleCommand(status?.runState ?? 'stopped') === 'run' ? 'Run' : 'Stop')

  function onDeviceClick() {
    if (status?.source === 'none') remoteOpen = true
    else devOpen = !devOpen
  }

  async function command(action: () => Promise<void>) {
    commandError = null
    try {
      await action()
    } catch (err) {
      commandError = String(err)
    }
  }
</script>

<header style="position:relative;z-index:40;display:flex;flex-wrap:wrap;align-items:center;gap:10px 14px;padding:10px 16px;background:#0f1216;border-bottom:1px solid #20262e">
  <Tip id="device">
    <div style="position:relative;display:flex;align-items:center;gap:8px">
      <button class="chip" onclick={onDeviceClick} aria-expanded={status?.source === 'none' ? false : devOpen} aria-label={tr('deviceAria', { stato: chip.label })}>
        <span style="width:8px;height:8px;border-radius:50%;background:{chip.color};display:inline-block"></span>
        <span>{chip.name}</span><span style="color:#9aa3af;font-weight:500">{chip.label}</span>
      </button>
      {#if status?.source === 'none'}
        <button class="btn" onclick={() => command(useSimulator)}>{tr('simulator')}</button>
        <button class="btn" onclick={() => command(retryDevice)}>{tr('deviceRetryUsb')}</button>
      {/if}
      {#if devOpen && status?.source !== 'none'}
        <div class="card" style="position:absolute;left:0;top:42px;width:320px;padding:14px 16px;display:flex;flex-direction:column;gap:10px;background:#0b0d10;border-color:#3a4350;box-shadow:0 12px 32px #000b">
          <div style="font-size:14px;font-weight:700">{tr('devicePanel')}</div>
          <div class="rw" style="min-height:26px"><span class="lb">{tr('deviceState')}</span><span class="mono" style="font-size:13px;color:{chip.color}">{chip.label}</span></div>
          {#if remote}
            <div class="rw" style="min-height:26px"><span class="lb">{tr('remoteHost')}</span><span class="mono" style="font-size:13px;color:#9aa3af">{remote.host}</span></div>
            <div class="rw" style="min-height:26px"><span class="lb">{tr('remoteSource')}</span><span class="mono" style="font-size:13px;color:#9aa3af">{remote.source || '—'}</span></div>
            <div class="rw" style="min-height:26px"><span class="lb">{tr('remoteQuota')}</span><span class="mono" style="font-size:13px;color:#9aa3af">{quota}</span></div>
          {:else}
            <div class="rw" style="min-height:26px"><span class="lb">{tr('firmware')}</span><span class="mono" style="font-size:13px;color:#9aa3af">{firmware}</span></div>
            <div class="rw" style="min-height:26px"><span class="lb">{tr('calibration')}</span><span class="mono" style="font-size:13px;color:#9aa3af">{calibration}</span></div>
          {/if}
          {#if devNote}
            <div style="font-size:13px;line-height:1.45;color:#9aa3af;text-wrap:pretty;border-top:1px solid #20262e;padding-top:10px">{devNote}</div>
          {/if}
          <div style="display:flex;flex-wrap:wrap;gap:8px;border-top:1px solid #20262e;padding-top:10px">
            {#if status?.source === 'remote'}
              <button class="btn" onclick={() => command(useSimulator)}>{tr('simulator')}</button>
              <button class="btn" onclick={() => { devOpen = false; command(disconnectRemote) }}>{tr('deviceDisconnect')}</button>
              <button class="btn" onclick={() => { devOpen = false; recordingsOpen = true }}>{tr('deviceRecordings')}</button>
            {:else}
              <button class="btn" onclick={() => { devOpen = false; remoteOpen = true }}>{tr('deviceConnectRemote')}</button>
            {/if}
          </div>
        </div>
      {/if}
    </div>
  </Tip>

  {#if commandError}
    <div role="alert" style="font-size:13px;color:#ff7a6b;max-width:360px;text-wrap:pretty">{commandError}</div>
  {/if}

  <div style="display:flex;gap:8px;align-items:center">
    <Tip id="run">
      <button class="btn {runCls}" style="min-width:112px" onclick={onrun}>
        {runLabel} <span class="kbd">{tr('kbdSpace')}</span>
      </button>
    </Tip>
    <Tip id="single">
      <button class="btn" onclick={onsingle}>{tr('single')} <span class="kbd">S</span></button>
    </Tip>
  </div>

  <div class="chip" role="status" data-help="status" style="gap:8px"><span style="width:8px;height:8px;border-radius:50%;background:{pill.color};display:inline-block"></span>{pill.text}</div>

  <div style="flex:1 1 10px"></div>

  <div style="display:flex;align-items:center;gap:6px">
    <Tip id="view">
      <div class="segrow" role="group" aria-label={tr('viewGroup')}>
        {#each VIEWS as view (view.mode)}
          <button class="seg {view.mode === mode ? 'on' : ''}" aria-pressed={view.mode === mode}
            onclick={() => onmode(view.mode)}>{tr(view.label)}</button>
        {/each}
      </div>
    </Tip>
    <span class="kbd" title={tr('viewKeyTitle')}>F</span>
  </div>

  <button data-help="explain" class="btn {explain ? 'on' : ''}" aria-pressed={explain} onclick={onexplain}>{tr('explain')} <span class="kbd">i</span></button>

  <select class="chip" style="cursor:pointer;color:#e8ebef;font-size:13px;font-weight:600" aria-label={tr('langLabel')} value={getLocale()}
    onchange={(event) => setLocale(event.currentTarget.value as Locale)}>
    {#each LOCALES as locale (locale)}
      <option value={locale}>{LOCALE_NAMES[locale]}</option>
    {/each}
  </select>

  {#if recording?.running}
    <div class="chip mono" role="status" style="font-size:12px;color:#ff6b6b" title={recording.path}>
      <span style="width:8px;height:8px;border-radius:50%;background:#ff6b6b;display:inline-block"></span>{tr('recFrames', { n: recording.frames })}
    </div>
  {/if}

  {#if status?.download}
    <div class="chip mono" role="status" style="font-size:12px;color:{status.download.error ? '#ff7a6b' : '#4da3ff'}" title={status.download.name}>
      {downloadLabel(status.download)}
    </div>
  {/if}

  <Tip id="mcp">
    <div class="chip mono" style="font-size:12px;font-weight:500;color:{mcp.color}" title={tr('mcpServerTitle')}>
      <span style="width:8px;height:8px;border-radius:50%;background:{mcp.color};display:inline-block"></span>{mcp.text}
    </div>
  </Tip>
</header>

{#if remoteOpen}
  <RemoteModal onclose={() => (remoteOpen = false)} />
{/if}
{#if recordingsOpen}
  <RecordingsPanel onclose={() => (recordingsOpen = false)} />
{/if}
