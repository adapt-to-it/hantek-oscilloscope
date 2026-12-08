<script lang="ts">
  // Corpo della sezione Orizzontale: tempo/div, offset con Centra, pretrigger, profondità di
  // memoria e riga di frequenza.
  import { tr } from '../../i18n/msg/trigger'
  import type { AcquisitionSettings, ViewSettings } from '../../types'
  import { TIME_STEPS, formatTime, step } from '../format'
  import { RECORD_LIMITS, depthLabel } from './depth'

  interface Props {
    view: ViewSettings
    acq: AcquisitionSettings
    onchange: (view: ViewSettings) => void
    onacq: (acq: AcquisitionSettings) => void
    /** Riga informativa, per esempio "Frequenza 48 MHz, record 4096 campioni". */
    info?: string
  }

  let { view, acq, onchange, onacq, info }: Props = $props()

  /** Passo del pretrigger, in percentuale. */
  const PRETRIGGER_STEP_PCT = 5

  const pretriggerPct = $derived(Math.round(acq.pretrigger * 100))

  function withTime(timePerDiv: number) {
    onchange({ ...view, timePerDiv })
  }

  function withHorizontal(horizontalOffset: number) {
    onchange({ ...view, horizontalOffset })
  }

  function withDepth(maxRecord: number) {
    onchange({ ...view, maxRecord })
  }

  function withPretrigger(pct: number) {
    onacq({ ...acq, pretrigger: pct / 100 })
  }
</script>

<div style="display:flex;flex-direction:column;gap:4px">
  <div class="rw" data-help="timePerDiv">
    <span class="lb">{tr('timePerDiv')}</span>
    <div style="display:flex;align-items:center;gap:6px">
      <button class="step" aria-label={tr('decreaseTimePerDiv')}
        onclick={() => withTime(step(TIME_STEPS, view.timePerDiv, -1))}>−</button>
      <span class="mono" style="min-width:74px;text-align:center;font-size:14px;font-weight:600">{formatTime(view.timePerDiv)}</span>
      <button class="step" aria-label={tr('increaseTimePerDiv')}
        onclick={() => withTime(step(TIME_STEPS, view.timePerDiv, 1))}>+</button>
    </div>
  </div>
  <div class="rw" data-help="horizontalOffset">
    <span class="lb">{tr('offset')}</span>
    <div style="display:flex;align-items:center;gap:6px">
      <button class="step" aria-label={tr('moveLeft')}
        onclick={() => withHorizontal(view.horizontalOffset - view.timePerDiv)}>−</button>
      <span class="mono" style="min-width:74px;text-align:center;font-size:13px">{formatTime(view.horizontalOffset)}</span>
      <button class="step" aria-label={tr('moveRight')}
        onclick={() => withHorizontal(view.horizontalOffset + view.timePerDiv)}>+</button>
      <button class="lnk" onclick={() => withHorizontal(0)}>{tr('center')}</button>
    </div>
  </div>
  <div class="rw" data-help="pretrigger">
    <span class="lb">Pretrigger</span>
    <div style="display:flex;align-items:center;gap:10px;flex:1;justify-content:flex-end">
      <input type="range" min="0" max="100" step={PRETRIGGER_STEP_PCT} value={pretriggerPct}
        oninput={(event) => withPretrigger(Number(event.currentTarget.value))}
        aria-label="Pretrigger" style="width:120px;accent-color:#ff9f43">
      <span class="mono" style="min-width:42px;text-align:right;font-size:13px">{pretriggerPct} %</span>
    </div>
  </div>
  <div class="rw" data-help="memoryDepth">
    <span class="lb">{tr('memoryDepth')}</span>
    <div class="segrow" role="group" aria-label={tr('memoryDepth')}>
      {#each RECORD_LIMITS as limit (limit)}
        <button class="seg {view.maxRecord === limit ? 'on' : ''}" aria-pressed={view.maxRecord === limit}
          onclick={() => withDepth(limit)}>{depthLabel(limit) ?? tr('depthAuto')}</button>
      {/each}
    </div>
  </div>
  {#if info}
    <div class="mono" data-help="recordLength" style="font-size:12px;color:#8a94a1;padding-top:4px">{info}</div>
  {/if}
</div>
