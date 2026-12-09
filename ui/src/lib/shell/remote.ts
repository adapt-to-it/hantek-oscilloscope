// Logica pura del collegamento remoto: chip del dispositivo, indirizzo del 6022BE in rete, progresso dei download.
import type { Status } from '../types'
import { tr } from '../i18n/msg/shell'

export interface RemoteTarget {
  host: string
  port: number
  token: string | null
}

/** Campi del modulo di collegamento, come salvati in localStorage. */
export interface RemoteForm {
  host: string
  port: number
  token: string
  keepCopy: boolean
}

export type TargetResult = { ok: true; target: RemoteTarget } | { ok: false; error: 'remoteErrHost' | 'remoteErrPort' }

export interface DeviceChip {
  name: string
  label: string
  color: string
}

type Download = NonNullable<Status['download']>

const STORAGE_KEY = 'h6022.remote'
const DEFAULT_PORT = 6022
/** Come `DOWNLOAD_ATTEMPTS` in remote.rs. */
export const DOWNLOAD_ATTEMPTS = 10

/** Chip del dispositivo: nome, etichetta e colore. `null` finché non arriva lo stato. */
export function deviceChip(status: Status | null): DeviceChip {
  if (!status) return { name: 'Hantek 6022BE', label: tr('starting'), color: '#8a94a1' }
  if (status.source === 'hardware') return { name: 'Hantek 6022BE', label: tr('hardware'), color: '#3fd68a' }
  if (status.source === 'simulator') return { name: 'Hantek 6022BE', label: tr('simulator'), color: '#ff9f43' }
  if (status.source === 'none') return { name: tr('deviceNone'), label: tr('deviceConnectRemote'), color: '#8a94a1' }
  const host = status.remote?.host ?? ''
  const name = tr('remoteName', { host })
  if (status.remote?.connected && status.remote.deviceMissing) return { name, label: tr('remoteNoDevice'), color: '#ff5d5d' }
  if (status.remote?.connected && status.remote.waking) return { name, label: tr('remoteWaking'), color: '#ff9f43' }
  if (status.remote?.connected) return { name, label: status.remote.source, color: '#4da3ff' }
  return { name, label: tr('remoteReconnecting'), color: '#ff9f43' }
}

/**
 * Indirizzo digitato dall'utente. Accetta `http://`, `https://` o `ws://` davanti all'host, un percorso
 * dopo l'host e `ip:porta` nell'host, che ha la precedenza sulla porta del campo.
 */
export function parseTarget(host: string, port: string | number, token: string): TargetResult {
  let address = host.trim().replace(/^(https?|ws):\/\//i, '').split('/')[0]
  let portText = String(port).trim()
  const withPort = /^(.+):(\d+)$/.exec(address)
  if (withPort) {
    address = withPort[1]
    portText = withPort[2]
  }
  if (!/^[^\s:/]+$/.test(address)) return { ok: false, error: 'remoteErrHost' }
  if (!/^\d+$/.test(portText)) return { ok: false, error: 'remoteErrPort' }
  const number = Number(portText)
  if (number < 1 || number > 65535) return { ok: false, error: 'remoteErrPort' }
  const trimmedToken = token.trim()
  return { ok: true, target: { host: address, port: number, token: trimmedToken === '' ? null : trimmedToken } }
}

/** Ultimo indirizzo usato; senza dati o con dati non validi, valori di default. */
export function loadTarget(): RemoteForm {
  const fallback: RemoteForm = { host: '', port: DEFAULT_PORT, token: '', keepCopy: false }
  try {
    const saved = globalThis.localStorage?.getItem(STORAGE_KEY)
    if (!saved) return fallback
    const data: unknown = JSON.parse(saved)
    if (typeof data !== 'object' || data === null) return fallback
    const { host, port, token, keepCopy } = data as Record<string, unknown>
    return {
      host: typeof host === 'string' ? host : '',
      port: typeof port === 'number' && Number.isInteger(port) && port >= 1 && port <= 65535 ? port : DEFAULT_PORT,
      token: typeof token === 'string' ? token : '',
      keepCopy: keepCopy === true,
    }
  } catch {
    return fallback
  }
}

export function saveTarget(form: RemoteForm): void {
  try {
    globalThis.localStorage?.setItem(STORAGE_KEY, JSON.stringify(form))
  } catch {
    // Persistenza non disponibile: il modulo parte vuoto alla prossima apertura.
  }
}

/** Testo del download: l'errore se c'è, altrimenti la percentuale completata. */
export function downloadLabel(download: Download): string {
  if (download.error) return download.error
  const pct = download.total > 0 ? Math.min(100, Math.max(0, Math.floor((download.done * 100) / download.total))) : 0
  if (download.attempt > 1) return tr('downloadRetry', { pct, attempt: download.attempt, max: DOWNLOAD_ATTEMPTS })
  return tr('downloadPct', { pct })
}
