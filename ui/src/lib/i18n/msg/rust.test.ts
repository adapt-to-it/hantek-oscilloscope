import { afterEach, describe, expect, it } from 'vitest'
import type { ClassificationView, DecodeView } from '../../types'
import { setLocale } from '../i18n.svelte'
import { backendText, classificationText, decodeSummaryText } from './rust'

afterEach(() => setLocale('it'))

const dc: ClassificationView = {
  class: 'dc',
  confidence: 1,
  summary: 'Constant level, vac_rms 19.1 mV',
  code: 'dc',
  params: { vac_rms_mv: 19.1 },
  baud_estimate: null,
  suggested_decoders: [],
}

const clock: ClassificationView = {
  ...dc,
  class: 'clock',
  code: 'clock',
  summary: 'Clock 1.00 kHz, duty 50.0 %',
  params: { freq_hz: 1000, duty_pct: 50 },
}

describe('classificationText', () => {
  it('traduce dal codice e usa il decimale della lingua', () => {
    setLocale('it')
    expect(classificationText(dc)).toBe('Livello costante, vac_rms 19,1 mV')
    setLocale('de')
    expect(classificationText(dc)).toBe('Konstanter Pegel, vac_rms 19,1 mV')
    setLocale('en')
    expect(classificationText(clock)).toBe('Clock 1.00 kHz, duty 50.0 %')
  })
  it('con un codice sconosciuto mostra il riepilogo del server', () => {
    expect(classificationText({ ...dc, code: 'nuovo' })).toBe('Constant level, vac_rms 19.1 mV')
  })
})

describe('decodeSummaryText', () => {
  const view: DecodeView = {
    protocol: 'uart',
    channel: 1,
    annotations: [],
    truncated: false,
    summary: '2 bytes, 0 errors: 41 42 "AB"',
    byte_count: 2,
    error_count: 0,
  }
  it('traduce i conteggi e tiene l’elenco dei byte', () => {
    setLocale('it')
    expect(decodeSummaryText(view)).toBe('2 byte, 0 errori: 41 42 "AB"')
  })
  it('senza conteggi lascia il testo del server', () => {
    expect(decodeSummaryText({ ...view, byte_count: undefined as unknown as number })).toBe(view.summary)
  })
})

describe('backendText', () => {
  it('traduce i testi fissi e lascia gli altri', () => {
    setLocale('de')
    expect(backendText('missing mid-bit transition')).toBe('Übergang in der Bitmitte fehlt')
    expect(backendText('parity')).toBe('parity')
    setLocale('it')
    expect(backendText('no presence')).toBe('nessuna presenza')
    expect(backendText('repeated start')).toBe('start ripetuto')
  })
  it('traduce i testi con numeri e usa il decimale della lingua', () => {
    setLocale('it')
    expect(backendText('1.50 ms (90°)')).toBe('1,50 ms (90°)')
    expect(backendText('3.10 ms out of range')).toBe('3,10 ms fuori intervallo')
    expect(backendText('duty 25.0 %')).toBe('duty 25,0 %')
    expect(backendText('0x1A2B expected 0x3C4D')).toBe('0x1A2B atteso 0x3C4D')
    setLocale('en')
    expect(backendText('duty 25.0 %')).toBe('duty 25.0 %')
  })
})
