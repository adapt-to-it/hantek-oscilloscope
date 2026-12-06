// Frame al secondo mostrati nel piè di pagina, da letture successive del contatore del motore.

export interface FpsSample {
  t: number
  frames: number
  source: string
}

/** Ampiezza della finestra: in remoto i contatori arrivano a scatti, su 2 s il valore non oscilla. */
export const FPS_WINDOW_MS = 2000

/**
 * Aggiunge una lettura alla finestra e restituisce i frame/s. La finestra riparte quando cambia la
 * sorgente, quando il contatore cala o quando parte da zero: un remoto appena collegato porta il
 * totale del server, che non è il numero di frame arrivati nell'intervallo.
 */
export function pushFps(window: FpsSample[], sample: FpsSample): number {
  const last = window[window.length - 1]
  if (last && (last.source !== sample.source || sample.frames < last.frames || last.frames === 0)) {
    window.length = 0
  }
  window.push(sample)
  while (window.length > 2 && sample.t - window[1].t >= FPS_WINDOW_MS) window.shift()
  const first = window[0]
  return sample.t > first.t ? (sample.frames - first.frames) * (1000 / (sample.t - first.t)) : 0
}
