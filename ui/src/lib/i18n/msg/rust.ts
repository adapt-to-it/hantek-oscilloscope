// Frasi del backend: il server le scrive in inglese e invia anche `code` e `params`.
// Qui si riscrivono nella lingua corrente. Un codice o un testo sconosciuto resta com'è.
import type { ClassificationView, DecodeView } from '../../types'
import { getLocale, translator } from '../i18n.svelte'

export const tr = translator({
  it: {
    dc: 'Livello costante, vac_rms {v} mV',
    noise: 'Rumore senza fronti, vac_rms {v} mV',
    analog_slow: 'Analogico {f}, fronti lenti',
    analog_thd: 'Analogico {f}, THD {v} %',
    clock: 'Clock {f}, duty {d} %',
    pwm: 'PWM {f}, duty medio {d} %',
    serial: 'Seriale, {n} pacchetti, baud stimato {b}',
    burst: 'Raffiche di {n} pacchetti senza unità comune',
    other: 'Forma non riconosciuta',
    decoded: '{n} byte, {e} errori',
    missingMid: 'transizione a metà bit mancante',
    i2cTwo: 'I2C richiede due canali: SCL e SDA',
    noPresence: 'nessuna presenza',
    badTiming: 'tempo non valido',
    necBadTiming: 'NEC: temporizzazione non valida',
    repeatedStart: 'start ripetuto',
    necRepeat: 'NEC ripetizione',
    servoOut: '{ms} ms fuori intervallo',
    duty: 'duty {d} %',
    crcExpected: '{rx} atteso {calc}',
    servo: '{ms} ms ({a}°)',
  },
  en: {
    dc: 'Constant level, vac_rms {v} mV',
    noise: 'Noise without edges, vac_rms {v} mV',
    analog_slow: 'Analog {f}, slow edges',
    analog_thd: 'Analog {f}, THD {v} %',
    clock: 'Clock {f}, duty {d} %',
    pwm: 'PWM {f}, average duty {d} %',
    serial: 'Serial, {n} packets, estimated baud {b}',
    burst: 'Bursts of {n} packets without a common unit',
    other: 'Shape not recognized',
    decoded: '{n} bytes, {e} errors',
    missingMid: 'missing mid-bit transition',
    i2cTwo: 'I2C needs two channels: SCL and SDA',
    noPresence: 'no presence',
    badTiming: 'invalid timing',
    necBadTiming: 'NEC: invalid timing',
    repeatedStart: 'repeated start',
    necRepeat: 'NEC repeat',
    servoOut: '{ms} ms out of range',
    duty: 'duty {d} %',
    crcExpected: '{rx} expected {calc}',
    servo: '{ms} ms ({a}°)',
  },
  fr: {
    dc: 'Niveau constant, vac_rms {v} mV',
    noise: 'Bruit sans fronts, vac_rms {v} mV',
    analog_slow: 'Analogique {f}, fronts lents',
    analog_thd: 'Analogique {f}, THD {v} %',
    clock: 'Horloge {f}, rapport cyclique {d} %',
    pwm: 'PWM {f}, rapport cyclique moyen {d} %',
    serial: 'Série, {n} paquets, baud estimé {b}',
    burst: 'Rafales de {n} paquets sans unité commune',
    other: 'Forme non reconnue',
    decoded: '{n} octets, {e} erreurs',
    missingMid: 'transition au milieu du bit manquante',
    i2cTwo: 'I2C nécessite deux canaux : SCL et SDA',
    noPresence: 'aucune présence',
    badTiming: 'temporisation invalide',
    necBadTiming: 'NEC : temporisation invalide',
    repeatedStart: 'start répété',
    necRepeat: 'NEC répétition',
    servoOut: '{ms} ms hors plage',
    duty: 'rapport cyclique {d} %',
    crcExpected: '{rx} attendu {calc}',
    servo: '{ms} ms ({a}°)',
  },
  es: {
    dc: 'Nivel constante, vac_rms {v} mV',
    noise: 'Ruido sin flancos, vac_rms {v} mV',
    analog_slow: 'Analógica {f}, flancos lentos',
    analog_thd: 'Analógica {f}, THD {v} %',
    clock: 'Reloj {f}, ciclo de trabajo {d} %',
    pwm: 'PWM {f}, ciclo de trabajo medio {d} %',
    serial: 'Serie, {n} paquetes, baudios estimados {b}',
    burst: 'Ráfagas de {n} paquetes sin unidad común',
    other: 'Forma no reconocida',
    decoded: '{n} bytes, {e} errores',
    missingMid: 'falta la transición a mitad del bit',
    i2cTwo: 'I2C necesita dos canales: SCL y SDA',
    noPresence: 'sin presencia',
    badTiming: 'temporización no válida',
    necBadTiming: 'NEC: temporización no válida',
    repeatedStart: 'start repetido',
    necRepeat: 'NEC repetición',
    servoOut: '{ms} ms fuera de rango',
    duty: 'ciclo de trabajo {d} %',
    crcExpected: '{rx} esperado {calc}',
    servo: '{ms} ms ({a}°)',
  },
  de: {
    dc: 'Konstanter Pegel, vac_rms {v} mV',
    noise: 'Rauschen ohne Flanken, vac_rms {v} mV',
    analog_slow: 'Analog {f}, langsame Flanken',
    analog_thd: 'Analog {f}, THD {v} %',
    clock: 'Takt {f}, Tastverhältnis {d} %',
    pwm: 'PWM {f}, mittleres Tastverhältnis {d} %',
    serial: 'Seriell, {n} Pakete, geschätzte Baudrate {b}',
    burst: 'Bursts aus {n} Paketen ohne gemeinsame Einheit',
    other: 'Form nicht erkannt',
    decoded: '{n} Bytes, {e} Fehler',
    missingMid: 'Übergang in der Bitmitte fehlt',
    i2cTwo: 'I2C braucht zwei Kanäle: SCL und SDA',
    noPresence: 'keine Präsenz',
    badTiming: 'ungültiges Timing',
    necBadTiming: 'NEC: ungültiges Timing',
    repeatedStart: 'wiederholter Start',
    necRepeat: 'NEC-Wiederholung',
    servoOut: '{ms} ms außerhalb des Bereichs',
    duty: 'Tastverhältnis {d} %',
    crcExpected: '{rx} erwartet {calc}',
    servo: '{ms} ms ({a}°)',
  },
})

type Key = Parameters<typeof tr>[0]

function num(value: number, digits: number): string {
  return value.toLocaleString(getLocale(), { minimumFractionDigits: digits, maximumFractionDigits: digits })
}

function freq(hz: number): string {
  return hz >= 1000 ? `${num(hz / 1000, 2)} kHz` : `${num(hz, 2)} Hz`
}

/** Riepilogo della classificazione nella lingua corrente, dal codice e dai numeri del server. */
export function classificationText(view: ClassificationView): string {
  const p = view.params ?? {}
  const code = view.code as Key
  switch (code) {
    case 'dc':
    case 'noise':
      return tr(code, { v: num(p.vac_rms_mv ?? 0, 1) })
    case 'analog_slow':
      return tr(code, { f: freq(p.freq_hz ?? 0) })
    case 'analog_thd':
      return tr(code, { f: freq(p.freq_hz ?? 0), v: num(p.thd_pct ?? 0, 1) })
    case 'clock':
    case 'pwm':
      return tr(code, { f: freq(p.freq_hz ?? 0), d: num(p.duty_pct ?? 0, 1) })
    case 'serial':
      return tr(code, { n: p.packets ?? 0, b: num(p.baud ?? 0, 0) })
    case 'burst':
      return tr(code, { n: p.packets ?? 0 })
    case 'other':
      return tr(code)
    default:
      return view.summary
  }
}

/** Riepilogo del decoder: conteggi tradotti, elenco dei byte come lo scrive il server. */
export function decodeSummaryText(view: DecodeView): string {
  const tail = /^\d+ bytes, \d+ errors(.*)$/s.exec(view.summary)
  if (!tail || view.byte_count === undefined || view.error_count === undefined) return view.summary
  return tr('decoded', { n: view.byte_count, e: view.error_count }) + tail[1]
}

const FIXED: Record<string, Key> = {
  'missing mid-bit transition': 'missingMid',
  'I2C needs two channels: SCL and SDA': 'i2cTwo',
  'no presence': 'noPresence',
  'invalid timing': 'badTiming',
  'NEC: invalid timing': 'necBadTiming',
  'repeated start': 'repeatedStart',
  'NEC repeat': 'necRepeat',
}

/** Testi del decoder con numeri: il server usa il punto decimale, qui si usa quello della lingua. */
const PATTERNS: [RegExp, (m: RegExpExecArray) => string][] = [
  [/^(\d+\.\d+) ms \((\d+)°\)$/, (m) => tr('servo', { ms: num(Number(m[1]), 2), a: m[2] })],
  [/^(\d+\.\d+) ms out of range$/, (m) => tr('servoOut', { ms: num(Number(m[1]), 2) })],
  [/^duty (\d+\.\d+) %$/, (m) => tr('duty', { d: num(Number(m[1]), 1) })],
  [/^(0x[0-9A-F]+) expected (0x[0-9A-F]+)$/, (m) => tr('crcExpected', { rx: m[1], calc: m[2] })],
]

/** Testi del decoder (annotazioni ed errori) nella lingua corrente; un testo sconosciuto resta com'è. */
export function backendText(text: string): string {
  const key = FIXED[text]
  if (key) return tr(key)
  for (const [re, render] of PATTERNS) {
    const m = re.exec(text)
    if (m) return render(m)
  }
  return text
}
