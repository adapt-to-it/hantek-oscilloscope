// Tracciato di una traccia ridotta a colonne (min e max per colonna).
//
// A basi dei tempi rapide i campioni visibili sono meno delle colonne: molte colonne
// interne restano vuote (NaN). Il tracciato le scavalca e unisce i punti con un
// segmento, come la linea tra due campioni. Le colonne vuote ai bordi, fuori dai
// dati, restano vuote perché non hanno un punto prima o dopo.

/** Sottoinsieme di CanvasRenderingContext2D usato per il tracciato. */
export interface Pen {
  moveTo(x: number, y: number): void
  lineTo(x: number, y: number): void
}

/**
 * Traccia su `pen` le prime `len` colonne di `min`/`max`: per ogni colonna con dati
 * un segmento verticale da min a max, e un segmento dal punto medio della colonna
 * con dati precedente a quello della colonna corrente.
 */
export function traceColumns(
  pen: Pen,
  min: ArrayLike<number>,
  max: ArrayLike<number>,
  len: number,
  colW: number,
  yOf: (volts: number) => number,
): void {
  let prevX = 0
  let prevY = 0
  let hasPrev = false
  for (let c = 0; c < len; c++) {
    const lo = min[c]
    const hi = max[c]
    if (Number.isNaN(lo) || Number.isNaN(hi)) continue
    const x = (c + 0.5) * colW
    const mid = yOf((lo + hi) / 2)
    pen.moveTo(x, yOf(lo))
    pen.lineTo(x, yOf(hi))
    if (hasPrev) {
      pen.moveTo(prevX, prevY)
      pen.lineTo(x, mid)
    }
    prevX = x
    prevY = mid
    hasPrev = true
  }
}
