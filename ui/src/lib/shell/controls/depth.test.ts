import { afterEach, describe, expect, it, vi } from 'vitest'
import { MAX_RECORD, RECORD_LIMITS, depthLabel, loadDepth, saveDepth } from './depth'

describe('depthLabel', () => {
  it('mostra Auto per la profondità massima e i k per le altre', () => {
    expect(RECORD_LIMITS.map(depthLabel)).toEqual([null, '100k', '10k'])
  })
})

describe('loadDepth e saveDepth', () => {
  function memoryStorage(initial: Record<string, string> = {}) {
    const store = { ...initial }
    vi.stubGlobal('localStorage', {
      getItem: (k: string) => store[k] ?? null,
      setItem: (k: string, v: string) => {
        store[k] = v
      },
    })
    return store
  }

  afterEach(() => vi.unstubAllGlobals())

  it('senza nulla di salvato restituisce Auto', () => {
    memoryStorage()
    expect(loadDepth()).toBe(MAX_RECORD)
  })

  it('rilegge la profondità salvata', () => {
    memoryStorage()
    saveDepth(10_000)
    expect(loadDepth()).toBe(10_000)
  })

  it('un valore che non è in lista riporta ad Auto', () => {
    memoryStorage({ 'h6022.memoryDepth': '12345' })
    expect(loadDepth()).toBe(MAX_RECORD)
    memoryStorage({ 'h6022.memoryDepth': 'abc' })
    expect(loadDepth()).toBe(MAX_RECORD)
  })

  it('senza localStorage non fallisce', () => {
    vi.stubGlobal('localStorage', undefined)
    expect(loadDepth()).toBe(MAX_RECORD)
    expect(() => saveDepth(10_000)).not.toThrow()
  })
})
