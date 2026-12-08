// Invio "solo l'ultimo": durante un trascinamento arrivano decine di valori al secondo, ma al motore
// serve solo l'ultimo. Un invio alla volta mantiene anche l'ordine, che comandi su thread diversi
// non garantirebbero.

export interface LatestSender<T> {
  /** Accoda il valore: parte subito se non c'è un invio in corso, altrimenti sostituisce quello in attesa. */
  push(value: T): void
  /** Vero se c'è un invio in corso o in attesa. */
  readonly busy: boolean
}

/**
 * `send` invia un valore; `onError` riceve l'errore e l'ultimo valore accettato (null se nessuno),
 * ma solo se nel frattempo non è arrivato un valore più nuovo, che lo supererebbe comunque.
 */
export function latestSender<T>(send: (value: T) => Promise<void>, onError: (error: unknown, lastGood: T | null) => void): LatestSender<T> {
  let queued: { value: T } | null = null
  let running = false
  let lastGood: T | null = null

  async function drain(): Promise<void> {
    running = true
    try {
      while (queued) {
        const { value } = queued
        queued = null
        try {
          await send(value)
          lastGood = value
        } catch (e) {
          if (!queued) onError(e, lastGood)
        }
      }
    } finally {
      running = false
    }
  }

  return {
    push(value: T) {
      queued = { value }
      if (!running) void drain()
    },
    get busy() {
      return running || queued !== null
    },
  }
}
