import { describe, expect, it } from 'vitest'
import { pushFps, type FpsSample } from './fps'

describe('pushFps', () => {
  it('media sulla finestra di 2 s', () => {
    const w: FpsSample[] = []
    pushFps(w, { t: 0, frames: 100, source: 'remote' })
    pushFps(w, { t: 500, frames: 100, source: 'remote' })
    expect(pushFps(w, { t: 1000, frames: 150, source: 'remote' })).toBe(50)
  })

  it('nessun picco al collegamento remoto: il totale del server non conta come frame nuovi', () => {
    const w: FpsSample[] = []
    pushFps(w, { t: 0, frames: 0, source: 'none' })
    expect(pushFps(w, { t: 500, frames: 40000, source: 'remote' })).toBe(0)
    expect(pushFps(w, { t: 1000, frames: 40025, source: 'remote' })).toBe(50)
  })

  it('riparte se il contatore passa da zero al totale con la stessa sorgente', () => {
    const w: FpsSample[] = []
    pushFps(w, { t: 0, frames: 0, source: 'remote' })
    expect(pushFps(w, { t: 500, frames: 40000, source: 'remote' })).toBe(0)
  })

  it('riparte se il contatore cala', () => {
    const w: FpsSample[] = []
    pushFps(w, { t: 0, frames: 5000, source: 'hardware' })
    expect(pushFps(w, { t: 500, frames: 10, source: 'hardware' })).toBe(0)
  })
})
