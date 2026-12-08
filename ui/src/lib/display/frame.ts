import type { ChannelTrace, DisplayFrame } from '../types'

/** Lunghezza dell'header in byte, come in crates/h6022-view/src/trace.rs. */
const HEADER_LEN = 36
/** Bit della maschera per la traccia matematica M (dopo CH1 = bit 0 e CH2 = bit 1). */
const MATH_BIT = 2
/** Byte di `lo` e `step` all'inizio di ogni traccia. */
const TRACE_HEADER_LEN = 8
/** Codice u16 di una colonna senza dati. */
const NO_DATA = 0xffff

/** Byte di una stringa base64: Rust invia così i frame piccoli, che Tauri consegna senza fetch. */
function fromBase64(text: string): ArrayBuffer {
  const bin = atob(text)
  const bytes = new Uint8Array(bin.length)
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i)
  return bytes.buffer
}

/**
 * Decodifica un frame del display prodotto da `encode_display` (little endian), in binario o in base64.
 * Lancia Error se il buffer è più corto di quanto dichiarano header e maschera canali.
 */
export function decodeDisplay(message: ArrayBuffer | string): DisplayFrame {
  const buf = typeof message === 'string' ? fromBase64(message) : message
  if (buf.byteLength < HEADER_LEN) {
    throw new Error(`frame display troncato: ${buf.byteLength} byte, header di ${HEADER_LEN}`)
  }
  const view = new DataView(buf)
  const mask = view.getUint8(33)
  const columns = view.getUint16(34, true)
  const present: Array<0 | 1 | 2> = ([0, 1, MATH_BIT] as const).filter((ch) => (mask & (1 << ch)) !== 0)
  const expected = HEADER_LEN + present.length * (TRACE_HEADER_LEN + columns * 4)
  if (buf.byteLength < expected) {
    throw new Error(`frame display troncato: ${buf.byteLength} byte, attesi ${expected}`)
  }

  const traces: [ChannelTrace | null, ChannelTrace | null] = [null, null]
  let math: ChannelTrace | null = null
  let offset = HEADER_LEN
  for (const ch of present) {
    const lo = view.getFloat32(offset, true)
    const step = view.getFloat32(offset + 4, true)
    offset += TRACE_HEADER_LEN
    const read = (out: Float32Array) => {
      for (let c = 0; c < columns; c++) {
        const code = view.getUint16(offset + c * 2, true)
        out[c] = code === NO_DATA ? NaN : lo + code * step
      }
      offset += columns * 2
      return out
    }
    const min = read(new Float32Array(columns))
    const max = read(new Float32Array(columns))
    if (ch === MATH_BIT) math = { min, max }
    else traces[ch] = { min, max }
  }

  return {
    sequence: Number(view.getBigUint64(0, true)),
    tStart: view.getFloat64(8, true),
    tEnd: view.getFloat64(16, true),
    sampleRate: view.getFloat64(24, true),
    triggered: (view.getUint8(32) & 1) !== 0,
    columns,
    traces,
    math,
  }
}
