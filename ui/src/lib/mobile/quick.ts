// Logica pura della regolazione rapida (tasti −/+ e pizzico) e della striscia di misure.
// Riceve valori già letti da App e restituisce valori nuovi: non muta gli ingressi.
import { CH_COLORS } from '../types'
import type { AcquisitionSettings, ChannelMeasures, MeasureSnapshot, ViewSettings } from '../types'
import { TIME_STEPS, VOLT_STEPS, formatTime, formatVolts, step } from '../shell/format'
import { formatValue } from '../measures/rows'
import { tr } from '../i18n/msg/mobile'
import type { CompactMeasure, QuickChange, QuickTarget } from './types'

/** Indice del canale (0 o 1) di una grandezza CH1 o CH2. */
function channelIndex(t: 'ch1' | 'ch2'): 0 | 1 {
  return t === 'ch1' ? 0 : 1
}

/** Etichetta della grandezza regolata dai tasti −/+. */
export function quickLabel(t: QuickTarget): string {
  switch (t) {
    case 'time':
      return tr('quickTimeLabel')
    case 'trigger':
      return tr('quickTrigLabel')
    default:
      return tr('quickVoltsLabel', { n: channelIndex(t) + 1 })
  }
}

/** Valore corrente della grandezza, con la sua unità. */
export function quickValue(t: QuickTarget, view: ViewSettings, acq: AcquisitionSettings): string {
  switch (t) {
    case 'time':
      return `${formatTime(view.timePerDiv)}/div`
    case 'trigger': {
      const level = acq.triggerLevel
      return `${level >= 0 ? '+' : ''}${formatVolts(level)}`
    }
    default:
      return `${formatVolts(view.channels[channelIndex(t)].voltsPerDiv)}/div`
  }
}

/** Passo di −/+ su una grandezza: restituisce solo l'oggetto cambiato. */
export function quickStep(
  t: QuickTarget,
  dir: 1 | -1,
  view: ViewSettings,
  acq: AcquisitionSettings,
): QuickChange {
  switch (t) {
    case 'time':
      return { view: { ...view, timePerDiv: step(TIME_STEPS, view.timePerDiv, dir) } }
    case 'trigger': {
      // Il livello si muove di 1/5 del V/div del canale della trigger, arrotondato al mV.
      const volts = view.channels[acq.triggerSource - 1].voltsPerDiv / 5
      const level = Math.round((acq.triggerLevel + dir * volts) * 1000) / 1000
      return { acq: { ...acq, triggerLevel: level } }
    }
    default: {
      const i = channelIndex(t)
      const ch = view.channels[i]
      const next = { ...ch, voltsPerDiv: step(VOLT_STEPS, ch.voltsPerDiv, dir) }
      const channels: ViewSettings['channels'] = i === 0 ? [next, view.channels[1]] : [view.channels[0], next]
      return { view: { ...view, channels } }
    }
  }
}

/** Rapporto tra le distanze delle dita che vale un passo della sequenza 1-2-5. */
export const PINCH_STEP = 1.5

/** Passi della scala per un pizzico: uno ogni PINCH_STEP di variazione, negativi se le dita si
 *  allontanano (scala più fine, si ingrandisce). */
export function pinchSteps(ratio: number): number {
  if (!(ratio > 0) || !Number.isFinite(ratio)) return 0
  // 0 - x invece di -x: evita il -0 quando ratio è 1.
  return 0 - Math.trunc(Math.log(ratio) / Math.log(PINCH_STEP) + 1e-9 * Math.sign(Math.log(ratio)))
}

/** Valore di una misura, o '—' se manca o non è finito. */
function measure(ch: ChannelMeasures | null, field: keyof ChannelMeasures, label: string, color: string): CompactMeasure {
  const v = ch ? ch[field] : null
  return {
    label,
    value: typeof v === 'number' && Number.isFinite(v) ? formatValue(field, v) : '—',
    color,
  }
}

/** Schede della striscia di misure per i canali attivi. */
export function compactMeasures(snapshot: MeasureSnapshot | null, enabled: [boolean, boolean]): CompactMeasure[] {
  if (!snapshot) return []
  const [on1, on2] = enabled
  if (on1 && on2) {
    return [
      measure(snapshot.channels[0], 'vpp', 'Vpp', CH_COLORS[0]),
      measure(snapshot.channels[0], 'frequency', tr('freq'), CH_COLORS[0]),
      measure(snapshot.channels[1], 'vpp', 'Vpp', CH_COLORS[1]),
      measure(snapshot.channels[1], 'frequency', tr('freq'), CH_COLORS[1]),
    ]
  }
  if (on1 || on2) {
    const i = on1 ? 0 : 1
    const ch = snapshot.channels[i]
    const color = CH_COLORS[i]
    return [
      measure(ch, 'vpp', 'Vpp', color),
      measure(ch, 'frequency', tr('freq'), color),
      measure(ch, 'vrms', 'Vrms', color),
      measure(ch, 'dutyPositive', tr('duty'), color),
    ]
  }
  return []
}
