import { describe, expect, it } from 'vitest'
import { traceColumns, type Pen } from './trace'

type Seg = [number, number, number, number]

// Penna che registra i segmenti come [x1, y1, x2, y2].
function record(min: number[], max: number[]): Seg[] {
  const segs: Seg[] = []
  let at: [number, number] = [0, 0]
  const pen: Pen = {
    moveTo: (x, y) => { at = [x, y] },
    lineTo: (x, y) => { segs.push([at[0], at[1], x, y]); at = [x, y] },
  }
  traceColumns(pen, min, max, min.length, 10, (v) => -v)
  return segs
}

// Segmenti che uniscono due colonne diverse.
const joins = (segs: Seg[]) => segs.filter((s) => s[0] !== s[2])

describe('traceColumns', () => {
  it('unisce colonne adiacenti dal punto medio al punto medio', () => {
    expect(joins(record([0, 2], [2, 4]))).toEqual([[5, -1, 15, -3]])
  })

  it('scavalca le colonne vuote interne', () => {
    // Campioni radi: un punto ogni tre colonne, come a 500 ns/div con 16 MSa/s.
    const n = NaN
    const segs = record([1, n, n, 2, n, n, 3], [1, n, n, 2, n, n, 3])
    expect(joins(segs)).toEqual([[5, -1, 35, -2], [35, -2, 65, -3]])
  })

  it('lascia vuote le colonne ai bordi fuori dai dati', () => {
    const n = NaN
    const segs = record([n, n, 1, 2, n], [n, n, 1, 2, n])
    expect(joins(segs)).toEqual([[25, -1, 35, -2]])
    expect(segs.every((s) => s[0] >= 25 && s[2] <= 35)).toBe(true)
  })

  it('non traccia nulla senza dati', () => {
    expect(record([NaN, NaN], [NaN, NaN])).toEqual([])
  })
})
