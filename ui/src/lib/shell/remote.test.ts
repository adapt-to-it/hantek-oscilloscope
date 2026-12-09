import { afterEach, describe, expect, it, vi } from 'vitest'
import type { Status } from '../types'
import { tr } from '../i18n/msg/shell'
import { deviceChip, downloadLabel, loadTarget, parseTarget, saveTarget } from './remote'

function status(over: Partial<Status> = {}): Status {
  return {
    source: 'simulator',
    firmware: null,
    runState: 'running',
    triggerMode: 'normal',
    frames: 0,
    sampleRateHz: 48e6,
    sampleRateMeasuredHz: 48e6,
    recordLength: 4096,
    server: 'MCP http://127.0.0.1:7878',
    recording: null,
    remote: null,
    download: null,
    ...over,
  }
}

afterEach(() => {
  vi.unstubAllGlobals()
})

describe('deviceChip', () => {
  it('mostra In avvio senza stato', () => {
    expect(deviceChip(null)).toEqual({ name: 'Hantek 6022BE', label: tr('starting'), color: '#8a94a1' })
  })

  it('distingue hardware e simulatore', () => {
    expect(deviceChip(status({ source: 'hardware' }))).toEqual({ name: 'Hantek 6022BE', label: tr('hardware'), color: '#3fd68a' })
    expect(deviceChip(status({ source: 'simulator' }))).toEqual({ name: 'Hantek 6022BE', label: tr('simulator'), color: '#ff9f43' })
  })

  it('invita a connettersi quando non c è dispositivo', () => {
    expect(deviceChip(status({ source: 'none' })))
      .toEqual({ name: tr('deviceNone'), label: tr('deviceConnectRemote'), color: '#8a94a1' })
  })

  it('mostra il remoto connesso con la sorgente riportata dal server', () => {
    const remote = { host: '10.0.0.5', port: 6022, connected: true, source: 'hardware', quotaUsed: null, quotaTotal: null, waking: false, deviceMissing: false }
    expect(deviceChip(status({ source: 'remote', remote })))
      .toEqual({ name: tr('remoteName', { host: '10.0.0.5' }), label: 'hardware', color: '#4da3ff' })
  })

  it('mostra il risveglio quando il server era inattivo', () => {
    const remote = { host: '10.0.0.5', port: 6022, connected: true, source: 'hardware', quotaUsed: null, quotaTotal: null, waking: true, deviceMissing: false }
    expect(deviceChip(status({ source: 'remote', remote })))
      .toEqual({ name: tr('remoteName', { host: '10.0.0.5' }), label: tr('remoteWaking'), color: '#ff9f43' })
  })

  it('mostra che sul server manca l\'Hantek', () => {
    const remote = { host: '10.0.0.5', port: 6022, connected: true, source: 'hardware', quotaUsed: null, quotaTotal: null, waking: false, deviceMissing: true }
    expect(deviceChip(status({ source: 'remote', remote })))
      .toEqual({ name: tr('remoteName', { host: '10.0.0.5' }), label: tr('remoteNoDevice'), color: '#ff5d5d' })
  })

  it('mostra la riconnessione quando il remoto non è connesso', () => {
    const remote = { host: '10.0.0.5', port: 6022, connected: false, source: '', quotaUsed: null, quotaTotal: null, waking: false, deviceMissing: false }
    expect(deviceChip(status({ source: 'remote', remote })))
      .toEqual({ name: tr('remoteName', { host: '10.0.0.5' }), label: tr('remoteReconnecting'), color: '#ff9f43' })
  })
})

describe('parseTarget', () => {
  it('ripulisce host e token e legge la porta del campo', () => {
    expect(parseTarget(' 10.0.0.5 ', '7000', ' abc '))
      .toEqual({ ok: true, target: { host: '10.0.0.5', port: 7000, token: 'abc' } })
  })

  it('toglie lo schema e il percorso e usa token nullo se vuoto', () => {
    expect(parseTarget('http://lab.local/api', 6022, ''))
      .toEqual({ ok: true, target: { host: 'lab.local', port: 6022, token: null } })
    expect(parseTarget('ws://10.0.0.5', 6022, '   '))
      .toEqual({ ok: true, target: { host: '10.0.0.5', port: 6022, token: null } })
  })

  it('usa la porta scritta nell host al posto di quella del campo', () => {
    expect(parseTarget('10.0.0.5:7001', 6022, ''))
      .toEqual({ ok: true, target: { host: '10.0.0.5', port: 7001, token: null } })
  })

  it('rifiuta host vuoto o con spazi', () => {
    expect(parseTarget('', 6022, '')).toEqual({ ok: false, error: 'remoteErrHost' })
    expect(parseTarget('   ', 6022, '')).toEqual({ ok: false, error: 'remoteErrHost' })
    expect(parseTarget('10.0 0.5', 6022, '')).toEqual({ ok: false, error: 'remoteErrHost' })
  })

  it('rifiuta porte fuori da 1..65535 o non intere', () => {
    for (const port of [0, 65536, 'abc', '60.5']) {
      expect(parseTarget('10.0.0.5', port, '')).toEqual({ ok: false, error: 'remoteErrPort' })
    }
  })
})

describe('loadTarget e saveTarget', () => {
  it('usa i valori di default senza dati salvati', () => {
    vi.stubGlobal('localStorage', { getItem: () => null, setItem: () => {} })
    expect(loadTarget()).toEqual({ host: '', port: 6022, token: '', keepCopy: false })
  })

  it('usa i valori di default se i dati salvati non sono JSON', () => {
    vi.stubGlobal('localStorage', { getItem: () => '{non json', setItem: () => {} })
    expect(loadTarget()).toEqual({ host: '', port: 6022, token: '', keepCopy: false })
  })

  it('rilegge quanto salvato', () => {
    const store = new Map<string, string>()
    vi.stubGlobal('localStorage', {
      getItem: (key: string) => store.get(key) ?? null,
      setItem: (key: string, value: string) => {
        store.set(key, value)
      },
    })
    saveTarget({ host: '10.0.0.5', port: 7000, token: 'abc', keepCopy: true })
    expect(loadTarget()).toEqual({ host: '10.0.0.5', port: 7000, token: 'abc', keepCopy: true })
  })
})

describe('downloadLabel', () => {
  it('mostra la percentuale completata', () => {
    const download = { name: 'a.csv', done: 45, total: 100, attempt: 1, error: null }
    expect(downloadLabel(download)).toBe(tr('downloadPct', { pct: 45 }))
  })

  it('mostra il testo dell errore quando c è', () => {
    const download = { name: 'a.csv', done: 10, total: 100, attempt: 1, error: 'Collegamento perso' }
    expect(downloadLabel(download)).toBe('Collegamento perso')
  })

  it('dal secondo tentativo mostra anche il tentativo in corso', () => {
    const download = { name: 'a.csv', done: 30, total: 100, attempt: 3, error: null }
    expect(downloadLabel(download)).toBe(tr('downloadRetry', { pct: 30, attempt: 3, max: 10 }))
  })

  it('non divide per zero quando il totale è zero', () => {
    const download = { name: 'a.csv', done: 0, total: 0, attempt: 1, error: null }
    expect(downloadLabel(download)).toBe(tr('downloadPct', { pct: 0 }))
  })
})
