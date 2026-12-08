<script lang="ts">
  // Regolazione rapida della variante mobile: scelta della grandezza (tempo, CH1, CH2, trigger) e tasti −/+.
  // Tenere premuto −/+ ripete il passo. La logica dei passi sta in quick.ts; qui solo input e rendering.
  import { CH_COLORS } from '../types'
  import type { QuickAdjustProps, QuickTarget } from './types'
  import { quickLabel, quickStep, quickValue } from './quick'
  import { tr } from '../i18n/msg/mobile'

  let { view, acq, target, ontarget, onchange, onacq }: QuickAdjustProps = $props()

  const TRIGGER_COLOR = '#f59e0b'
  const HOLD_DELAY_MS = 400
  const REPEAT_MS = 120

  const targets = $derived<{ key: QuickTarget; label: string; color: string; enabled: boolean }[]>([
    { key: 'time', label: tr('quickTime'), color: '#cfd5dd', enabled: true },
    { key: 'ch1', label: 'CH1', color: CH_COLORS[0], enabled: view.channels[0].enabled },
    { key: 'ch2', label: 'CH2', color: CH_COLORS[1], enabled: view.channels[1].enabled },
    { key: 'trigger', label: tr('quickTrig'), color: TRIGGER_COLOR, enabled: true },
  ])

  let holdTimer: ReturnType<typeof setTimeout> | undefined
  let repeatTimer: ReturnType<typeof setInterval> | undefined

  function apply(dir: 1 | -1) {
    const change = quickStep(target, dir, view, acq)
    if (change.view) onchange(change.view)
    if (change.acq) onacq(change.acq)
  }

  function stopHold() {
    clearTimeout(holdTimer)
    clearInterval(repeatTimer)
    holdTimer = undefined
    repeatTimer = undefined
  }

  function press(dir: 1 | -1) {
    stopHold()
    apply(dir)
    holdTimer = setTimeout(() => {
      repeatTimer = setInterval(() => apply(dir), REPEAT_MS)
    }, HOLD_DELAY_MS)
  }

  // Smonta il componente con un tasto ancora premuto: nessun intervallo resta attivo.
  $effect(() => stopHold)
</script>

<div class="adj">
  <div class="targets" role="group" aria-label={tr('quickGroup')}>
    {#each targets as item (item.key)}
      <button
        class="tgt"
        class:off={!item.enabled}
        class:on={item.key === target}
        aria-pressed={item.key === target}
        style="--tc:{item.color}"
        onclick={() => ontarget(item.key)}
      >{item.label}</button>
    {/each}
  </div>

  <div class="stepper">
    <button
      class="sbtn"
      aria-label={tr('decrease')}
      onpointerdown={() => press(-1)}
      onpointerup={stopHold}
      onpointercancel={stopHold}
      onpointerleave={stopHold}
    >−</button>
    <div class="val" data-help={target === 'time' ? 'timePerDiv' : target === 'trigger' ? 'triggerLevel' : 'voltsPerDiv'}>
      <span class="k">{quickLabel(target)}</span>
      <span class="v mono">{quickValue(target, view, acq)}</span>
    </div>
    <button
      class="sbtn"
      aria-label={tr('increase')}
      onpointerdown={() => press(1)}
      onpointerup={stopHold}
      onpointercancel={stopHold}
      onpointerleave={stopHold}
    >+</button>
  </div>
</div>

<style>
  .adj {
    flex: none;
    padding: 10px 8px 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .targets {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 3px;
    padding: 3px;
    border-radius: 11px;
    background: #0d1013;
    border: 1px solid #20262e;
  }
  .tgt {
    height: 44px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: #8a94a3;
    font-size: 13px;
    font-weight: 700;
  }
  .tgt.on {
    background: #2c3443;
    color: #fff;
    box-shadow: inset 0 -3px 0 var(--tc);
  }
  .tgt.off {
    opacity: 0.45;
  }
  .stepper {
    display: grid;
    grid-template-columns: 52px 1fr 52px;
    gap: 8px;
    align-items: center;
  }
  .sbtn {
    width: 52px;
    height: 52px;
    border-radius: 12px;
    border: 1px solid #2a313b;
    background: #1a1f28;
    color: inherit;
    font-size: 24px;
    font-weight: 600;
    touch-action: manipulation;
    user-select: none;
  }
  .sbtn:active {
    background: #2c3443;
  }
  .val {
    height: 52px;
    border-radius: 12px;
    background: #0f1215;
    border: 1px solid #20262e;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
  }
  .val .k {
    font-size: 11px;
    color: #8a94a3;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.06em;
  }
  .val .v {
    font-size: 18px;
    font-weight: 700;
  }
</style>
