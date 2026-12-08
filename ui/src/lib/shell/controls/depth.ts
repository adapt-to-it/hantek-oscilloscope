// Profondità di memoria: campioni massimi per canale in un frame. Specchio di RECORD_LIMITS
// in crates/h6022-view/src/timebase.rs. Si salva in localStorage come il decoder.

/** Profondità predefinita, la più grande: si mostra come "Auto". */
export const MAX_RECORD = 1_000_000

/** Profondità selezionabili, dalla più grande. */
export const RECORD_LIMITS: readonly number[] = [MAX_RECORD, 100_000, 10_000]

const STORAGE_KEY = 'h6022.memoryDepth'

/** "100k", "10k"; `null` per MAX_RECORD, che il pannello mostra come "Auto". */
export function depthLabel(limit: number): string | null {
  return limit >= MAX_RECORD ? null : `${limit / 1000}k`
}

/** Profondità dell'ultima sessione, o MAX_RECORD se non salvata o non valida. */
export function loadDepth(): number {
  try {
    const saved = Number(globalThis.localStorage?.getItem(STORAGE_KEY))
    return RECORD_LIMITS.includes(saved) ? saved : MAX_RECORD
  } catch {
    // localStorage non disponibile: si parte da Auto.
    return MAX_RECORD
  }
}

/** Salva la profondità per la prossima sessione. */
export function saveDepth(limit: number): void {
  try {
    globalThis.localStorage?.setItem(STORAGE_KEY, String(limit))
  } catch {
    // localStorage pieno o non disponibile: la profondità vale solo per questa sessione.
  }
}
