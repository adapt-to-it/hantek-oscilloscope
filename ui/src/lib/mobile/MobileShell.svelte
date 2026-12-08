<script lang="ts">
  // Guscio della variante mobile: barra superiore, area schermo, regolazione rapida, misure e navigazione.
  // Verticale: barra in basso e foglio dal basso per le schede. Orizzontale: colonna laterale con le schede.
  // Stato locale solo di navigazione; i valori e le azioni arrivano da App come props.
  import { TIME_STEPS, VOLT_STEPS, step } from '../shell/format'
  import MeasureGrid from '../measures/MeasureGrid.svelte'
  import type { MobileShellProps, MobileTab, PanelTab, QuickTarget } from './types'
  import MobileTopBar from './MobileTopBar.svelte'
  import QuickAdjust from './QuickAdjust.svelte'
  import MeasureStrip from './MeasureStrip.svelte'
  import ConnectScreen from './ConnectScreen.svelte'
  import { PINCH_STEP, pinchSteps } from './quick'
  import { tr as trShell } from '../i18n/msg/shell'
  import { tr } from '../i18n/msg/mobile'
  import { onBackButtonPress } from '@tauri-apps/api/app'

  let {
    status, recording, mode, explain, onrun, onsingle, onmode, onexplain, onscreenshot,
    view, acq, onchange, onacq, measures, history, historyVersion, notice, error, screen, panel,
  }: MobileShellProps = $props()

  // Icone costanti del prototipo, non derivate da dati dell'utente.
  const ICONS: Record<MobileTab, string> = {
    scope: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="2.5" y="4" width="19" height="16" rx="3"/><path d="M5 13h3l2-5 3 9 2-6 1.5 2H19"/></svg>',
    controls: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M4 7h10M18 7h2M4 17h4M12 17h8"/><circle cx="16" cy="7" r="2"/><circle cx="10" cy="17" r="2"/></svg>',
    decoder: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 15h3V9h4v6h3V9h4v6h4"/></svg>',
    tools: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M14.5 5.5a4 4 0 0 0-5 5L4 16l4 4 5.5-5.5a4 4 0 0 0 5-5l-2.5 2.5-2-2z"/></svg>',
  }

  const tabs = $derived<{ key: MobileTab; label: string }[]>([
    { key: 'scope', label: tr('navScope') },
    { key: 'controls', label: trShell('tabControls') },
    { key: 'decoder', label: trShell('tabDecoder') },
    { key: 'tools', label: trShell('tabTools') },
  ])

  let tab = $state<MobileTab>('scope')
  let target = $state<QuickTarget>('time')
  let allOpen = $state(false)
  let width = $state(0)
  let height = $state(0)

  const landscape = $derived(width > height && width >= 640)
  const wide = $derived(width >= 1000)
  const panelTab = $derived<PanelTab | null>(tab === 'scope' ? null : tab)
  // In orizzontale le schede stanno nella colonna laterale: il foglio resta solo per la tabella completa.
  const sheetOpen = $derived(allOpen || (!landscape && panelTab !== null))
  const sheetTitle = $derived(allOpen ? tr('allMeasuresTitle') : (tabs.find((t) => t.key === tab)?.label ?? ''))
  const enabled = $derived<[boolean, boolean]>([view.channels[0].enabled, view.channels[1].enabled])

  function closeSheet() {
    if (allOpen) allOpen = false
    else tab = 'scope'
  }

  // Tasto Indietro di Android: chiude il foglio o la scheda aperta. Il gestore esiste solo finché c'è
  // qualcosa da chiudere: senza gestore Android applica il comportamento normale ed esce dall'app.
  const canGoBack = $derived(allOpen || panelTab !== null)
  $effect(() => {
    if (!canGoBack) return
    let listener: { unregister: () => Promise<void> } | null = null
    let gone = false
    onBackButtonPress(() => closeSheet())
      .then((l) => (gone ? void l.unregister() : (listener = l)))
      .catch(() => {}) // fuori da Tauri (anteprima nel browser) l'evento non esiste
    return () => {
      gone = true
      void listener?.unregister()
    }
  })

  // Pizzico: due dita sullo schermo. Dita affiancate in orizzontale regolano t/div; una sopra
  // l'altra regolano V/div del canale scelto nella regolazione rapida (CH1 se è scelto Tempo o Trig).
  // Ogni variazione di PINCH_STEP nella distanza vale un passo della sequenza 1-2-5.
  const touches = new Map<number, { x: number; y: number }>()
  let baseDistance = 0
  let vertical = false

  function distance(): number {
    const [a, b] = [...touches.values()]
    return Math.hypot(a.x - b.x, a.y - b.y)
  }

  function startPinch() {
    const [a, b] = [...touches.values()]
    vertical = Math.abs(a.y - b.y) > Math.abs(a.x - b.x)
    baseDistance = distance()
  }

  function zoom(steps: number) {
    const dir = steps > 0 ? 1 : -1
    if (vertical) {
      const ch = target === 'ch2' ? 1 : 0
      const channels = [...view.channels] as typeof view.channels
      let voltsPerDiv = channels[ch].voltsPerDiv
      for (let i = 0; i < Math.abs(steps); i++) voltsPerDiv = step(VOLT_STEPS, voltsPerDiv, dir)
      if (voltsPerDiv === channels[ch].voltsPerDiv) return
      channels[ch] = { ...channels[ch], voltsPerDiv }
      onchange({ ...view, channels })
      return
    }
    let timePerDiv = view.timePerDiv
    for (let i = 0; i < Math.abs(steps); i++) timePerDiv = step(TIME_STEPS, timePerDiv, dir)
    if (timePerDiv !== view.timePerDiv) onchange({ ...view, timePerDiv })
  }

  function pointerDown(event: PointerEvent) {
    if (event.pointerType !== 'touch') return
    touches.set(event.pointerId, { x: event.clientX, y: event.clientY })
    if (touches.size === 2) startPinch()
  }

  function pointerMove(event: PointerEvent) {
    if (event.pointerType !== 'touch' || !touches.has(event.pointerId)) return
    touches.set(event.pointerId, { x: event.clientX, y: event.clientY })
    if (touches.size !== 2 || baseDistance <= 0) return
    const current = distance()
    const ratio = current / baseDistance
    if (ratio < PINCH_STEP && ratio > 1 / PINCH_STEP) return
    baseDistance = current
    const steps = pinchSteps(ratio)
    if (steps !== 0) zoom(steps)
  }

  function pointerUp(event: PointerEvent) {
    if (!touches.delete(event.pointerId)) return
    if (touches.size === 2) startPinch()
  }
</script>

{#if status?.source === 'none'}
  <ConnectScreen {error} />
{:else}
  <div class="root" bind:clientWidth={width} bind:clientHeight={height}>
    <MobileTopBar {status} {recording} {mode} {explain} {onrun} {onsingle} {onmode} {onexplain} {onscreenshot} />

    <div class="body" class:row={landscape}>
      <div
        class="screen"
        role="presentation"
        onpointerdown={pointerDown}
        onpointermove={pointerMove}
        onpointerup={pointerUp}
        onpointercancel={pointerUp}
      >
        {@render screen()}
      </div>

      {#if landscape}
        <aside class="side" class:wide>
          <div class="stabs" role="group" aria-label={tr('navAria')}>
            {#each tabs as item (item.key)}
              <button
                class="stab"
                class:on={item.key === tab}
                aria-label={item.label}
                title={item.label}
                aria-pressed={item.key === tab}
                onclick={() => (tab = item.key)}
              >{@html ICONS[item.key]}</button>
            {/each}
          </div>
          <div class="sbody">
            {#if panelTab === null}
              <QuickAdjust {view} {acq} {target} ontarget={(t) => (target = t)} {onchange} {onacq} />
              <MeasureStrip snapshot={measures} {enabled} onall={() => (allOpen = true)} compact />
            {:else}
              {@render panel(panelTab)}
            {/if}
          </div>
        </aside>
      {:else}
        <QuickAdjust {view} {acq} {target} ontarget={(t) => (target = t)} {onchange} {onacq} />
        <MeasureStrip snapshot={measures} {enabled} onall={() => (allOpen = true)} />

        <nav class="nav" aria-label={tr('navAria')}>
          {#each tabs as item (item.key)}
            <button class:on={item.key === tab} aria-current={item.key === tab ? 'page' : undefined} onclick={() => (tab = item.key)}>
              {@html ICONS[item.key]}
              <span>{item.label}</span>
            </button>
          {/each}
        </nav>
      {/if}
    </div>

    {#if sheetOpen}
      <div class="scrim" role="presentation" onclick={closeSheet}></div>
      <div class="sheet" class:edge={landscape} role="dialog" aria-modal="true" aria-label={sheetTitle}>
        {#if !landscape}<div class="grab"></div>{/if}
        <div class="shead">
          <h2>{sheetTitle}</h2>
          <button class="x" aria-label={trShell('close')} onclick={closeSheet}>✕</button>
        </div>
        <div class="sbody">
          {#if allOpen}
            <MeasureGrid snapshot={measures} {enabled} {history} version={historyVersion} />
          {:else if panelTab !== null}
            {@render panel(panelTab)}
          {/if}
        </div>
      </div>
    {/if}

    <div class="toasts" class:above-nav={!landscape}>
      {#if notice}<div class="toast" role="status">{notice}</div>{/if}
      {#if error}<div class="toast err" role="alert">{error}</div>{/if}
    </div>
  </div>
{/if}

<style>
  .root {
    position: fixed;
    inset: 0;
    z-index: 10;
    display: flex;
    flex-direction: column;
    padding: env(safe-area-inset-top) env(safe-area-inset-right) env(safe-area-inset-bottom) env(safe-area-inset-left);
    background: #0b0d10;
    color: #e8ebef;
    overflow: hidden;
  }
  .body {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    position: relative;
  }
  .body.row {
    flex-direction: row;
  }
  .screen {
    flex: 1;
    min-height: 0;
    min-width: 0;
    display: flex;
    flex-direction: column;
    /* Il pizzico è gestito qui: il browser non deve zoomare la pagina. Un dito resta libero per lo Scope. */
    touch-action: none;
  }
  .nav {
    flex: none;
    height: 60px;
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    border-top: 1px solid #20262e;
    background: #0d1013;
  }
  .nav button {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 3px;
    border: 0;
    background: transparent;
    color: #8a94a3;
    font-size: 11px;
    font-weight: 600;
  }
  .nav button :global(svg) {
    width: 22px;
    height: 22px;
  }
  .nav button.on {
    color: #fff;
  }
  .nav button.on :global(svg) {
    color: #8ab4ff;
  }
  .side {
    flex: none;
    width: 300px;
    min-height: 0;
    display: flex;
    flex-direction: column;
    border-left: 1px solid #20262e;
  }
  .side.wide {
    width: 360px;
  }
  .stabs {
    flex: none;
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 4px;
    padding: 8px;
    border-bottom: 1px solid #20262e;
  }
  .stab {
    height: 44px;
    display: flex;
    align-items: center;
    justify-content: center;
    border: 0;
    border-radius: 10px;
    background: transparent;
    color: #8a94a3;
  }
  .stab.on {
    background: #2c3443;
    color: #fff;
  }
  .stab :global(svg) {
    width: 22px;
    height: 22px;
  }
  .sbody {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding-bottom: 8px;
  }
  .scrim {
    position: absolute;
    inset: 0;
    background: #0008;
    z-index: 5;
  }
  .sheet {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    height: 72%;
    display: flex;
    flex-direction: column;
    background: #101318;
    border-top: 1px solid #2a313b;
    border-radius: 20px 20px 0 0;
    box-shadow: 0 -12px 40px #000a;
    z-index: 6;
  }
  .sheet.edge {
    left: auto;
    top: 0;
    width: 360px;
    height: auto;
    border-radius: 18px 0 0 18px;
    border-top: 0;
    border-left: 1px solid #2a313b;
  }
  .grab {
    width: 40px;
    height: 5px;
    border-radius: 3px;
    background: #3a4350;
    margin: 8px auto 2px;
    flex: none;
  }
  .shead {
    flex: none;
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 6px 12px 6px 16px;
  }
  .shead h2 {
    margin: 0;
    font-size: 16px;
  }
  .x {
    width: 44px;
    height: 44px;
    border: 0;
    background: transparent;
    color: inherit;
    font-size: 18px;
  }
  .toasts {
    position: absolute;
    left: 50%;
    bottom: 12px;
    transform: translateX(-50%);
    z-index: 20;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    max-width: 90%;
    pointer-events: none;
  }
  .toasts.above-nav {
    bottom: 68px;
  }
  .toast {
    padding: 10px 16px;
    border-radius: 12px;
    background: #1b2029;
    border: 1px solid #3a4350;
    font-size: 13px;
    font-weight: 600;
    white-space: normal;
    text-align: center;
  }
  .toast.err {
    color: #f87171;
  }
</style>
