// Tipi e props della variante mobile (telefono e tablet). La logica e lo stato restano in App.svelte:
// questi componenti ricevono valori e callback, come ControlPanel.
import type { Snippet } from 'svelte'
import type { MeasureHistory } from '../measures/history'
import type { AcquisitionSettings, MeasureSnapshot, RecordingView, Status, ViewMode, ViewSettings } from '../types'

/** Grandezza regolata dai tasti −/+ della regolazione rapida. */
export type QuickTarget = 'time' | 'ch1' | 'ch2' | 'trigger'

/** Pagina della barra in basso. `scope` chiude il foglio; le altre lo aprono con quella scheda. */
export type MobileTab = 'scope' | 'controls' | 'decoder' | 'tools'

/** Scheda di ControlPanel mostrata nel foglio. */
export type PanelTab = Exclude<MobileTab, 'scope'>

/** Risultato di un passo: solo l'oggetto cambiato è presente. */
export interface QuickChange {
  view?: ViewSettings
  acq?: AcquisitionSettings
}

/** Una scheda della striscia di misure. */
export interface CompactMeasure {
  /** Etichetta già tradotta, per esempio "Vpp" o "Freq.". */
  label: string
  /** Valore già formattato con l'unità; "—" se manca. */
  value: string
  /** Colore del canale (CH_COLORS). */
  color: string
}

export interface QuickAdjustProps {
  view: ViewSettings
  acq: AcquisitionSettings
  target: QuickTarget
  ontarget: (target: QuickTarget) => void
  onchange: (view: ViewSettings) => void
  onacq: (acq: AcquisitionSettings) => void
}

export interface MeasureStripProps {
  snapshot: MeasureSnapshot | null
  enabled: [boolean, boolean]
  /** Apre la tabella completa. */
  onall: () => void
}

export interface MobileTopBarProps {
  status: Status | null
  recording: RecordingView | null
  mode: ViewMode
  explain: boolean
  onrun: () => void
  onsingle: () => void
  onmode: (mode: ViewMode) => void
  onexplain: () => void
  onscreenshot: () => void
}

export interface ConnectScreenProps {
  /** Errore da mostrare sotto il modulo, oltre a quelli di validazione. */
  error?: string | null
}

export interface MobileShellProps extends MobileTopBarProps {
  view: ViewSettings
  acq: AcquisitionSettings
  onchange: (view: ViewSettings) => void
  onacq: (acq: AcquisitionSettings) => void
  measures: MeasureSnapshot | null
  history: MeasureHistory
  historyVersion: number
  /** Avviso e errore correnti di App: compaiono come toast in basso. */
  notice: string | null
  error: string | null
  /** Area di visualizzazione: Scope, Spettro o XY e la striscia del decoder, già cablati da App. */
  screen: Snippet
  /** ControlPanel con la scheda indicata e senza la riga delle schede. */
  panel: Snippet<[PanelTab]>
}
