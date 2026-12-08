<script lang="ts">
  import { onMount } from 'svelte'
  import Scope from './lib/display/Scope.svelte'
  import { decodeDisplay } from './lib/display/frame'
  import * as api from './lib/api'
  import type {
    AcquisitionSettings,
    ChannelSettings,
    DisplayFrame,
    DecodeView,
    DecoderSettings,
    RecordingView,
    DisplayOptions,
    CursorPositions,
    MathOp,
    ToolSettings,
    MeasureSnapshot,
    SpectrumView as SpectrumData,
    Status,
    ViewMode,
    ViewSettings,
    XyView as XyData,
  } from './lib/types'
  import SpectrumView from './lib/spectrum/SpectrumView.svelte'
  import XyView from './lib/xy/XyView.svelte'
  import DecoderStrip from './lib/decoder/DecoderStrip.svelte'
  import { channelLabel, loadDecoder, saveDecoder } from './lib/shell/controls/decoder'
  import { loadDepth, saveDepth } from './lib/shell/controls/depth'
  import MeasureGrid from './lib/measures/MeasureGrid.svelte'
  import { MeasureHistory } from './lib/measures/history'
  import { formatHz } from './lib/shell/format'
  import MobileShell from './lib/mobile/MobileShell.svelte'
  import type { PanelTab } from './lib/mobile/types'
  import { tr } from './lib/i18n/msg/display'
  import { tr as trRec } from './lib/i18n/msg/decoder'
  import { fileName } from './lib/shell/controls/file'
  import TopBar from './lib/shell/TopBar.svelte'
  import ControlPanel from './lib/shell/ControlPanel.svelte'
  import Footer from './lib/shell/Footer.svelte'
  import HelpLayer from './lib/help/HelpLayer.svelte'
  import { nextMode, shortcutFor, toggleCommand, type RunCommand } from './lib/shell/keys'
  import { pushFps, type FpsSample } from './lib/shell/fps'
  import { latestSender } from './lib/latest'

  const STATUS_INTERVAL_MS = 500
  const ERROR_MS = 5000
  const MEASURE_INTERVAL_MS = 250
  const ANALYSIS_INTERVAL_MS = 100
  const DECODE_INTERVAL_MS = 200

  /** Quota massima di tempo che un aggiornamento può occupare: la pausa tra due chiamate è almeno `durata * (1 / QUOTA - 1)`. */
  const MAX_DUTY = 0.25

  /**
   * Chiama `fn` ogni `ms` millisecondi, mai in parallelo con sé stessa. Se `fn` dura a lungo
   * (record da milioni di campioni), la pausa cresce in proporzione, così l'aggiornamento
   * non occupa più di `MAX_DUTY` del tempo. Restituisce la funzione che lo ferma.
   */
  function every(fn: () => Promise<void>, ms: number): () => void {
    let timer: ReturnType<typeof setTimeout> | undefined
    let stopped = false
    async function tick() {
      const started = performance.now()
      try {
        // Con la finestra nascosta (app in background) niente richieste: riprende al ritorno.
        if (!document.hidden) await fn()
      } finally {
        if (!stopped) {
          const took = performance.now() - started
          timer = setTimeout(tick, Math.max(ms - took, took * (1 / MAX_DUTY - 1)))
        }
      }
    }
    timer = setTimeout(tick, ms)
    return () => {
      stopped = true
      clearTimeout(timer)
    }
  }

  let view = $state<ViewSettings | null>(null)
  let status = $state<Status | null>(null)
  let frame = $state<DisplayFrame | null>(null)
  let acq = $state<AcquisitionSettings | null>(null)
  /** Modifiche iniziate in tutto: una lettura periodica partita prima di una modifica non deve
   *  sovrascriverla, anche se la modifica è già finita. */
  const edits = { acq: 0, view: 0 }
  let measures = $state<MeasureSnapshot | null>(null)
  let display = $state<DisplayOptions>({ mode: 'time', window: 'flatTop', logFrequency: false, persistence: false, cursors: 'off', cursorChannel: 0 })
  let spectrum = $state<SpectrumData | null>(null)
  let xy = $state<XyData | null>(null)
  // Il decoder riparte com'era all'ultima sessione: protocollo, parametri e acceso o spento.
  let decoder = $state<DecoderSettings>(loadDecoder())
  let recording = $state<RecordingView | null>(null)
  let decoded = $state<DecodeView | null>(null)
  let decodeError = $state<string | null>(null)
  const triggerLevel = $derived(acq?.triggerLevel ?? 0)
  const info = $derived(status ? tr('info', { freq: formatHz(status.sampleRateHz), record: status.recordLength }) : undefined)
  let tools = $state<ToolSettings>({ math: 'off', filter: { channel: 0, kind: 'none', cutoffHz: 10e3 } })
  let cursors = $state<CursorPositions>({ t1: -1e-4, t2: 1e-4, v1: 1, v2: -1 })
  let explain = $state(false)
  // Variante mobile: telefono o tablet (puntatore touch) oppure finestra stretta. Su desktop la finestra Tauri non scende sotto 1024 px.
  const MOBILE_QUERY = '(pointer: coarse), (max-width: 900px)'
  let mobile = $state(typeof matchMedia === 'function' && matchMedia(MOBILE_QUERY).matches)
  $effect(() => {
    if (typeof matchMedia !== 'function') return
    const query = matchMedia(MOBILE_QUERY)
    const update = () => (mobile = query.matches)
    query.addEventListener('change', update)
    return () => query.removeEventListener('change', update)
  })
  const history = new MeasureHistory()
  let historyVersion = $state(0)
  /** Ultima operazione scelta: il tasto M la riattiva dopo averla spenta. */
  let lastMath: MathOp = 'add'
  let fps = $state(0)
  let errorMsg = $state<string | null>(null)
  let notice = $state<string | null>(null)
  let noticeTimer: ReturnType<typeof setTimeout> | undefined

  let errorTimer: ReturnType<typeof setTimeout> | undefined
  /** Campioni (istante, frame) degli ultimi 2 s: i frame/s si calcolano su tutta la finestra. */
  const fpsWindow: FpsSample[] = []

  function showError(message: string) {
    errorMsg = message
    clearTimeout(errorTimer)
    errorTimer = setTimeout(() => (errorMsg = null), ERROR_MS)
  }

  // Un invio alla volta, sempre l'ultimo valore: durante un trascinamento la vista cambia a ogni
  // movimento, e in remoto ogni invio aspetta la risposta del server.
  const viewSender = latestSender<ViewSettings>(api.setView, (e, lastGood) => {
    if (lastGood) view = lastGood
    showError(tr('viewNotApplied', { error: String(e) }))
  })
  const acqSender = latestSender<AcquisitionSettings>(api.setAcquisition, (e, lastGood) => {
    if (lastGood) acq = lastGood
    showError(tr('acqNotApplied', { error: String(e) }))
  })

  /** Applica la vista subito a schermo e la invia al motore; se la rifiuta, torna all'ultima accettata. */
  function applyView(next: ViewSettings) {
    if (!view) return
    if (next.maxRecord !== view.maxRecord) saveDepth(next.maxRecord)
    view = next
    edits.view++
    viewSender.push(next)
  }

  async function send(command: RunCommand) {
    try {
      await api.runCommand(command)
    } catch (e) {
      showError(tr('commandFailed', { command, error: String(e) }))
    }
  }

  function onRun() {
    send(toggleCommand(status?.runState ?? 'stopped'))
  }

  function onKey(event: KeyboardEvent) {
    const target = event.target instanceof HTMLElement ? event.target : null
    const command = shortcutFor(
      { key: event.key, ctrlKey: event.ctrlKey, metaKey: event.metaKey, altKey: event.altKey, target },
      status?.runState ?? 'stopped',
    )
    if (!command) return
    event.preventDefault()
    if (command === 'view') setMode(nextMode(display.mode))
    else if (command === 'explain') explain = !explain
    else if (command === 'math') applyTools({ ...tools, math: tools.math === 'off' ? lastMath : 'off' })
    else if (command === 'screenshot') saveScreenshot()
    else send(command)
  }

  function onColumns(columns: number) {
    api.setColumns(columns).catch((e) => showError(tr('columnsError', { error: String(e) })))
  }

  function onOffset(channel: 0 | 1, offsetDiv: number) {
    if (!view) return
    const channels = [...view.channels] as [ChannelSettings, ChannelSettings]
    channels[channel] = { ...channels[channel], offsetDiv }
    applyView({ ...view, channels })
  }

  /** Applica trigger e acquisizione; se il motore li rifiuta, torna agli ultimi accettati. */
  function applyAcq(next: AcquisitionSettings) {
    if (!acq) return
    acq = next
    edits.acq++
    acqSender.push(next)
  }

  /** Allinea la UI alle modifiche arrivate da MCP/CLI. Scarta la lettura se nel frattempo è
   *  iniziata una modifica locale: il valore letto potrebbe precederla. Filtro e matematica non
   *  si impostano da fuori, quindi non si rileggono. */
  async function syncRemote() {
    if (!acq || !view) return
    const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b)
    if (!acqSender.busy) {
      const before = edits.acq
      const remote = await api.getAcquisition()
      if (!acqSender.busy && edits.acq === before && !same(remote, acq)) acq = remote
    }
    if (!viewSender.busy) {
      const before = edits.view
      const remote = await api.getView()
      if (!viewSender.busy && edits.view === before && !same(remote, view)) view = remote
    }
  }

  /** Registrazione avviata da questa finestra: al limite raggiunto la chiude App, anche con la
   *  scheda Strumenti chiusa. Quelle avviate da un agente le chiude l'agente. */
  let ownRecording: string | null = null
  let finishing = false

  function onRecording(r: RecordingView | null) {
    recording = r
    ownRecording = r?.running ? r.path : null
  }

  async function syncRecording(r: RecordingView | null) {
    recording = r
    if (r?.path !== ownRecording) ownRecording = null
    if (!r || r.running || ownRecording === null || finishing) return
    finishing = true
    try {
      const summary = await api.stopRecording()
      recording = { ...r, frames: summary.frames }
      showNotice(trRec('savedRecording', { name: fileName(summary.path), frames: summary.frames }))
    } catch {
      // Già chiusa altrove (Stop premuto o stop_recording da MCP).
    } finally {
      ownRecording = null
      finishing = false
    }
  }

  function onTriggerLevel(volts: number) {
    if (acq) applyAcq({ ...acq, triggerLevel: volts })
  }

  function setMode(mode: ViewMode) {
    display = { ...display, mode }
    refreshAnalysis()
  }

  /** Chiede al motore lo spettro o i punti XY, solo per la vista visibile. */
  async function refreshAnalysis() {
    try {
      if (display.mode === 'spectrum') spectrum = await api.getSpectrum(display.window)
      else if (display.mode === 'xy') xy = await api.getXy()
    } catch (e) {
      showError(tr('analysisUnavailable', { error: String(e) }))
    }
  }

  /** Decodifica il frame più recente se il decoder è attivo; gli errori restano nella striscia. */
  async function refreshDecode() {
    if (!decoder.enabled) return
    try {
      decoded = await api.decode(decoder.params)
      decodeError = null
    } catch (e) {
      decodeError = String(e)
    }
  }

  function applyDecoder(next: DecoderSettings) {
    decoder = next
    saveDecoder(next)
    if (!next.enabled) {
      decoded = null
      decodeError = null
    }
    refreshDecode()
  }

  /** Applica gli strumenti; se il motore li rifiuta, ripristina quelli precedenti. */
  async function applyTools(next: ToolSettings) {
    const previous = tools
    tools = next
    if (next.math !== 'off') lastMath = next.math
    try {
      await api.setTools(next)
    } catch (e) {
      tools = previous
      showError(tr('toolsNotApplied', { error: String(e) }))
    }
  }

  function showNotice(message: string) {
    notice = message
    clearTimeout(noticeTimer)
    noticeTimer = setTimeout(() => (notice = null), ERROR_MS)
  }

  /** Salva il canvas del display in PNG nella cartella delle registrazioni. */
  async function saveScreenshot() {
    // Il display è in <main> sul desktop e nell'area .screen della variante mobile.
    const canvas = document.querySelector<HTMLCanvasElement>('main canvas, .screen canvas')
    if (!canvas) return showError(tr('noDisplayToSave'))
    const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, 'image/png'))
    if (!blob) return showError(tr('imageNotCreated'))
    try {
      const path = await api.savePng(new Uint8Array(await blob.arrayBuffer()))
      // Sul telefono il percorso intero (/storage/emulated/0/…) è lungo e poco utile: basta da Download in poi.
      const shown = path.includes('/Download/') ? path.slice(path.indexOf('/Download/') + 1) : path
      showNotice(tr('imageSaved', { path: shown }))
    } catch (e) {
      showError(tr('imageNotSaved', { error: String(e) }))
    }
  }

  async function refreshMeasures() {
    try {
      measures = await api.getMeasurements()
      if (measures && status?.runState !== 'stopped') {
        history.push(measures, Date.now())
        historyVersion++
      }
    } catch (e) {
      showError(tr('measuresUnavailable', { error: String(e) }))
    }
  }

  async function refreshStatus() {
    try {
      const next = await api.getStatus()
      fps = pushFps(fpsWindow, { t: performance.now(), frames: next.frames, source: next.source })
      status = next
      await syncRecording(next.recording)
      await syncRemote()
    } catch (e) {
      showError(tr('engineStatusUnavailable', { error: String(e) }))
    }
  }

  onMount(() => {
    api
      .getView()
      .then(async (loaded) => {
        view = loaded
        // La profondità di memoria dell'ultima sessione: su un collegamento lento evita i frame
        // grandi fin dall'avvio.
        const depth = loadDepth()
        if (depth !== loaded.maxRecord) applyView({ ...loaded, maxRecord: depth })
        acq = await api.getAcquisition()
        tools = await api.getTools()
        const mode = await api.getInitialMode()
        if (mode) setMode(mode)
        await api.subscribeDisplay((buf) => {
          frame = decodeDisplay(buf)
        })
      })
      .catch((e) => showError(tr('startFailed', { error: String(e) })))

    refreshStatus()
    const timer = setInterval(() => {
      if (!document.hidden) refreshStatus()
    }, STATUS_INTERVAL_MS)
    const onVisibility = () => {
      api.setDisplayVisible(!document.hidden).catch(() => {})
      if (!document.hidden) refreshStatus()
    }
    document.addEventListener('visibilitychange', onVisibility)
    // Il backend conserva lo stato: una pagina ricaricata lo trova spento dall'evento di chiusura della precedente.
    onVisibility()
    const stopMeasures = every(refreshMeasures, MEASURE_INTERVAL_MS)
    const stopAnalysis = every(refreshAnalysis, ANALYSIS_INTERVAL_MS)
    const stopDecode = every(refreshDecode, DECODE_INTERVAL_MS)
    return () => {
      clearInterval(timer)
      document.removeEventListener('visibilitychange', onVisibility)
      stopMeasures()
      stopAnalysis()
      stopDecode()
      clearTimeout(errorTimer)
      clearTimeout(noticeTimer)
    }
  })
</script>

<svelte:window onkeydown={onKey} />

{#snippet screen()}
      {#if view}
        {#if display.mode === 'spectrum'}
          <SpectrumView data={spectrum} logFrequency={display.logFrequency} />
        {:else if display.mode === 'xy'}
          <XyView data={xy} {view} />
        {:else}
          <Scope large={mobile} {frame} {view} {display} {cursors} oncursors={(c) => (cursors = c)} {triggerLevel} triggerSource={acq?.triggerSource === 2 ? 1 : 0} frequencies={[measures?.channels[0]?.frequency ?? null, measures?.channels[1]?.frequency ?? null]} oncolumns={onColumns} onoffset={onOffset} ontriggerlevel={onTriggerLevel} />
        {/if}
        {#if decoder.enabled && display.mode === 'time'}
          <DecoderStrip
            view={decoded}
            error={decodeError}
            tStart={frame?.tStart ?? 0}
            tEnd={frame?.tEnd ?? 0}
            channelLabel={channelLabel(decoder.params)}
            compact={mobile}
          />
        {/if}
      {/if}
{/snippet}

{#snippet panel(tab: PanelTab)}
      {#if view && acq}
        <ControlPanel
          fixedTab={tab}
          remote={status?.remote != null}
          {view}
          {acq}
          {display}
          {decoder}
          {tools}
          ontools={applyTools}
          {info}
          {recording}
          onrecording={onRecording}
          onchange={applyView}
          onacq={applyAcq}
          ondecoder={applyDecoder}
          ondisplay={(next) => {
            display = next
            refreshAnalysis()
          }}
        />
      {/if}
{/snippet}

{#if mobile}
  <!-- Niente selezione del testo con la pressione lunga: è un'app, non una pagina. I campi restano modificabili. -->
  <div class={explain ? 'exp' : ''} style="-webkit-user-select:none;user-select:none;-webkit-touch-callout:none">
    {#if view && acq}
      <MobileShell
        {status}
        {recording}
        mode={display.mode}
        {explain}
        onexplain={() => (explain = !explain)}
        onrun={onRun}
        onsingle={() => send('single')}
        onmode={setMode}
        onscreenshot={saveScreenshot}
        {view}
        {acq}
        onchange={applyView}
        onacq={applyAcq}
        {measures}
        {history}
        {historyVersion}
        {notice}
        error={errorMsg}
        {screen}
        {panel}
      />
    {/if}
    <HelpLayer active={explain} />
  </div>
{:else}
<div class="app {explain ? 'exp' : ''}" style="display:flex;flex-direction:column;height:100vh;min-height:720px;background:#0b0d10;position:relative">
  <TopBar {status} {recording} mode={display.mode} triggered={frame?.triggered ?? null} {explain} onexplain={() => (explain = !explain)} onrun={onRun} onsingle={() => send('single')} onmode={setMode} />

  {#if notice}
    <div role="status" style="padding:9px 16px;background:#14261c;border-bottom:1px solid #295a3c;color:#9fe3bb;font-size:13px;font-weight:500">{notice}</div>
  {/if}
  {#if errorMsg}
    <div role="alert" style="display:flex;align-items:center;gap:10px;padding:9px 16px;background:#3a1714;border-bottom:1px solid #6a3029;color:#ffb3a6;font-size:13px;font-weight:500">
      {errorMsg}
    </div>
  {/if}

  <main style="flex:1;min-height:0;display:flex;flex-wrap:wrap;gap:14px;padding:14px 16px;overflow:auto;align-items:stretch">
    <div style="flex:1 1 640px;min-width:0;display:flex;flex-direction:column;gap:12px">
      {#if view}
        {@render screen()}
        <MeasureGrid snapshot={measures} enabled={[view.channels[0].enabled, view.channels[1].enabled]} {history} version={historyVersion} />
      {/if}
    </div>

    <!-- Il contenuto del pannello non allunga la riga: scorre dentro la sidebar. -->
    <aside class="card" style="flex:0 1 330px;min-width:300px;min-height:420px;position:relative;overflow:hidden">
      <div style="position:absolute;inset:0;display:flex;flex-direction:column;overflow:auto">
      {#if view && acq}
        <ControlPanel
          remote={status?.remote != null}
          {view}
          {acq}
          {display}
          {decoder}
          {tools}
          ontools={applyTools}
          {info}
          {recording}
          onrecording={onRecording}
          onchange={applyView}
          onacq={applyAcq}
          ondecoder={applyDecoder}
          ondisplay={(next) => {
            display = next
            refreshAnalysis()
          }}
        />
      {/if}
      </div>
    </aside>
  </main>

  <Footer {status} {fps} />
  <HelpLayer active={explain} />
</div>
{/if}
