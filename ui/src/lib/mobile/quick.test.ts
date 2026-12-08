import { describe, expect, it } from 'vitest'
import type { AcquisitionSettings, ChannelMeasures, MeasureSnapshot, ViewSettings } from '../types'
import { CH_COLORS } from '../types'
import { TIME_STEPS, VOLT_STEPS, formatTime, formatVolts } from '../shell/format'
import { formatValue } from '../measures/rows'
import { tr } from '../i18n/msg/mobile'
import { compactMeasures, pinchSteps, quickLabel, quickStep, quickValue } from './quick'

const view: ViewSettings = {
  channels: [
    { enabled: true, voltsPerDiv: 1, offsetDiv: 0 },
    { enabled: true, voltsPerDiv: 0.5, offsetDiv: 0 },
  ],
  timePerDiv: 1e-3,
  horizontalOffset: 0,
  maxRecord: 1_000_000,
}

const acq: AcquisitionSettings = {
  mode: 'auto',
  probe: [1, 1],
  ac: [false, false],
  pretrigger: 0,
  triggerSource: 1,
  trigger: { kind: 'edge', slope: 'rising' },
  triggerLevel: 0,
  hysteresis: 0,
  holdoff: 0,
}

function meas(over: Partial<ChannelMeasures> = {}): ChannelMeasures {
  return {
    vmax: 2,
    vmin: -2,
    vpp: 4,
    vmean: 0,
    vrms: 1.5,
    vacRms: 1.4,
    vtop: 2,
    vbase: -2,
    vamp: 2,
    frequency: 1100,
    period: null,
    dutyPositive: 50,
    pulseWidthPositive: null,
    pulseWidthNegative: null,
    riseTime: null,
    fallTime: null,
    overshootPct: null,
    preshootPct: null,
    risingEdges: 0,
    fallingEdges: 0,
    ...over,
  }
}

function snap(ch1: ChannelMeasures | null, ch2: ChannelMeasures | null): MeasureSnapshot {
  return { sequence: 1, channels: [ch1, ch2], phaseDeg: null, delayS: null }
}

describe('quickLabel', () => {
  it('usa le etichette dei testi mobile, con il canale nel testo', () => {
    expect(quickLabel('time')).toBe(tr('quickTimeLabel'))
    expect(quickLabel('trigger')).toBe(tr('quickTrigLabel'))
    expect(quickLabel('ch1')).toBe(tr('quickVoltsLabel', { n: 1 }))
    expect(quickLabel('ch2')).toBe(tr('quickVoltsLabel', { n: 2 }))
    expect(quickLabel('ch1')).not.toBe(quickLabel('ch2'))
  })
})

describe('quickValue', () => {
  it('mostra il tempo per divisione', () => {
    expect(quickValue('time', view, acq)).toBe(`${formatTime(1e-3)}/div`)
  })

  it('mostra i V/div del canale', () => {
    expect(quickValue('ch1', view, acq)).toBe(`${formatVolts(1)}/div`)
    expect(quickValue('ch2', view, acq)).toBe(`${formatVolts(0.5)}/div`)
  })

  it('mostra il livello di trigger con + se non negativo', () => {
    expect(quickValue('trigger', view, { ...acq, triggerLevel: 0.5 })).toBe(`+${formatVolts(0.5)}`)
    expect(quickValue('trigger', view, { ...acq, triggerLevel: 0 })).toBe(`+${formatVolts(0)}`)
    const neg = quickValue('trigger', view, { ...acq, triggerLevel: -0.25 })
    expect(neg).toBe(formatVolts(-0.25))
    expect(neg.startsWith('+')).toBe(false)
  })
})

describe('quickStep', () => {
  it('cambia la base dei tempi di un passo senza mutare gli ingressi', () => {
    const out = quickStep('time', 1, view, acq)
    expect(out).toEqual({ view: { ...view, timePerDiv: 2e-3 } })
    expect(out.acq).toBeUndefined()
    expect(view.timePerDiv).toBe(1e-3)
    expect(quickStep('time', -1, view, acq).view?.timePerDiv).toBe(5e-4)
  })

  it('cambia i V/div del canale indicato e lascia l\'altro invariato', () => {
    const down = quickStep('ch1', -1, view, acq)
    expect(down.view?.channels[0].voltsPerDiv).toBe(0.5)
    expect(down.view?.channels[1]).toEqual(view.channels[1])
    expect(down.acq).toBeUndefined()

    const up = quickStep('ch2', 1, view, acq)
    expect(up.view?.channels[1].voltsPerDiv).toBe(1)
    expect(up.view?.channels[0]).toEqual(view.channels[0])
    expect(view.channels[1].voltsPerDiv).toBe(0.5)
  })

  it('sposta il livello di trigger di 1/5 dei V/div della sorgente, al mV', () => {
    // Sorgente CH1: 1 V/div, quindi passo 0.2 V.
    expect(quickStep('trigger', 1, view, acq)).toEqual({ acq: { ...acq, triggerLevel: 0.2 } })
    expect(quickStep('trigger', -1, view, acq).acq?.triggerLevel).toBe(-0.2)
    // Sorgente CH2: 0.5 V/div, quindi passo 0.1 V; l'errore di virgola mobile sparisce.
    const src2 = { ...acq, triggerSource: 2 as const, triggerLevel: 0.1 }
    expect(quickStep('trigger', 1, view, src2).acq?.triggerLevel).toBe(0.2)
    expect(quickStep('trigger', 1, view, src2).view).toBeUndefined()
    expect(acq.triggerLevel).toBe(0)
  })
})

describe('pinchSteps', () => {
  it('fa un passo ogni 1,5 volte di distanza, verso il basso se le dita si allontanano', () => {
    expect(pinchSteps(1.4)).toBe(0)
    expect(pinchSteps(1.5)).toBe(-1)
    expect(pinchSteps(2)).toBe(-1)
    expect(pinchSteps(2.25)).toBe(-2)
    expect(pinchSteps(1 / 1.5)).toBe(1)
    expect(pinchSteps(0.5)).toBe(1)
    expect(pinchSteps(1)).toBe(0)
  })

  it('restituisce 0 per rapporti non validi', () => {
    expect(pinchSteps(0)).toBe(0)
    expect(pinchSteps(-1)).toBe(0)
    expect(pinchSteps(NaN)).toBe(0)
    expect(pinchSteps(Infinity)).toBe(0)
  })
})

describe('compactMeasures', () => {
  it('restituisce vuoto senza snapshot o senza canali attivi', () => {
    expect(compactMeasures(null, [true, true])).toEqual([])
    expect(compactMeasures(snap(meas(), meas()), [false, false])).toEqual([])
  })

  it('con due canali attivi mostra Vpp e freq per ciascuno', () => {
    const out = compactMeasures(snap(meas(), meas({ vpp: 1, frequency: 50 })), [true, true])
    expect(out.map((m) => m.label)).toEqual(['Vpp', tr('freq'), 'Vpp', tr('freq')])
    expect(out.map((m) => m.color)).toEqual([CH_COLORS[0], CH_COLORS[0], CH_COLORS[1], CH_COLORS[1]])
    expect(out.map((m) => m.value)).toEqual([
      formatValue('vpp', 4),
      formatValue('frequency', 1100),
      formatValue('vpp', 1),
      formatValue('frequency', 50),
    ])
  })

  it('con un solo canale mostra Vpp, freq, Vrms e duty di quel canale', () => {
    const out = compactMeasures(snap(meas(), meas()), [false, true])
    expect(out.map((m) => m.label)).toEqual(['Vpp', tr('freq'), 'Vrms', tr('duty')])
    expect(out.every((m) => m.color === CH_COLORS[1])).toBe(true)
    expect(out.map((m) => m.value)).toEqual([
      formatValue('vpp', 4),
      formatValue('frequency', 1100),
      formatValue('vrms', 1.5),
      formatValue('dutyPositive', 50),
    ])
  })

  it('usa il trattino per canale mancante o valori nulli o non finiti', () => {
    const missing = compactMeasures(snap(null, meas()), [true, true])
    expect(missing.slice(0, 2).map((m) => m.value)).toEqual(['—', '—'])
    expect(missing[2].value).toBe(formatValue('vpp', 4))

    const nullFreq = compactMeasures(snap(meas({ frequency: null }), meas()), [true, false])
    expect(nullFreq[1].value).toBe('—')

    const nan = compactMeasures(snap(meas({ vpp: NaN }), null), [true, false])
    expect(nan[0].value).toBe('—')
  })
})
