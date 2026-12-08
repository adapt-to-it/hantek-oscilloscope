import { Channel, invoke } from '@tauri-apps/api/core'
import type { AcquisitionSettings, ClassificationView, ToolSettings, DecodeParams, DecodeView, ExportParams, ExportView, RecordingView, RecordParams, RecordSummaryView, MeasureSnapshot, RemoteRecording, SpectrumView, Status, ViewSettings, ViewMode, WindowName, XyView } from './types'
import type { RunCommand } from './shell/keys'

// Wrapper tipizzati dei comandi definiti in crates/h6022-app/src/commands.rs.
// Tauri converte gli argomenti snake_case in camelCase: qui i nomi sono già camelCase.

export function getStatus(): Promise<Status> {
  return invoke<Status>('status')
}

export function getView(): Promise<ViewSettings> {
  return invoke<ViewSettings>('get_view')
}

/** Rifiutata dal motore: la vista precedente resta in vigore. */
export function setView(view: ViewSettings): Promise<void> {
  return invoke<void>('set_view', { view })
}

export function runCommand(command: RunCommand): Promise<void> {
  return invoke<void>('run_command', { command })
}

export function setColumns(columns: number): Promise<void> {
  return invoke<void>('set_columns', { columns })
}

/** Con `false` il backend smette di inviare frame al display (finestra nascosta); l'acquisizione continua. */
export function setDisplayVisible(visible: boolean): Promise<void> {
  return invoke<void>('set_display_visible', { visible })
}

/** Riceve ogni frame del display codificato (vedi crates/h6022-view/src/trace.rs): in binario, o in base64 se piccolo. */
export function subscribeDisplay(cb: (message: ArrayBuffer | string) => void): Promise<void> {
  const channel = new Channel<ArrayBuffer | string>()
  channel.onmessage = cb
  return invoke<void>('subscribe_display', { channel })
}

export function getTriggerLevel(): Promise<number> {
  return invoke<number>('get_trigger_level')
}

export function setTriggerLevel(volts: number): Promise<void> {
  return invoke<void>('set_trigger_level', { volts })
}

export function getAcquisition(): Promise<AcquisitionSettings> {
  return invoke('get_acquisition')
}

export function setAcquisition(settings: AcquisitionSettings): Promise<void> {
  return invoke('set_acquisition', { settings })
}

export function getMeasurements(): Promise<MeasureSnapshot | null> {
  return invoke('measurements')
}

export function getSpectrum(window: WindowName): Promise<SpectrumView | null> {
  return invoke('spectrum', { window })
}

export function getXy(): Promise<XyView | null> {
  return invoke('xy')
}

/** Vista iniziale richiesta con H6022_MODE, se presente. */
export function getInitialMode(): Promise<ViewMode | null> {
  return invoke<ViewMode | null>('initial_mode')
}

/** Decodifica il frame più recente; null se non c'è ancora un frame. Rifiutata se i parametri non sono validi. */
export function decode(params: DecodeParams): Promise<DecodeView | null> {
  return invoke<DecodeView | null>('decode', { params })
}

/** Rifiutata se i parametri non sono validi o se una registrazione è già attiva. */
export function startRecording(params: RecordParams): Promise<RecordingView> {
  return invoke<RecordingView>('start_recording', { params })
}

export function stopRecording(): Promise<RecordSummaryView> {
  return invoke<RecordSummaryView>('stop_recording')
}


/** Rifiutata se non c'è ancora un frame o se il file esiste già. */
export function exportLogic(params: ExportParams): Promise<ExportView> {
  return invoke<ExportView>('export_logic', { params })
}

export function getTools(): Promise<ToolSettings> {
  return invoke<ToolSettings>('get_tools')
}

/** Rifiutata se il canale del filtro o la frequenza di taglio non sono validi. */
export function setTools(tools: ToolSettings): Promise<void> {
  return invoke<void>('set_tools', { tools })
}

/** `null` se non c'è ancora un frame o se il canale manca nel frame. */
export function classify(channel: 1 | 2): Promise<ClassificationView | null> {
  return invoke<ClassificationView | null>('classify', { channel })
}

/** Salva il PNG del display in ~/h6022-recordings; restituisce il percorso del file. */
export function savePng(png: Uint8Array): Promise<string> {
  return invoke<string>('save_png', { png: Array.from(png) })
}

/** Collega un 6022BE in rete; rifiutato con un messaggio se host, porta o token non sono validi o il collegamento fallisce. */
export function connectRemote(target: { host: string; port: number; token: string | null; keepCopy: boolean }): Promise<void> {
  return invoke<void>('connect_remote', { ...target })
}

export function disconnectRemote(): Promise<void> {
  return invoke<void>('disconnect_remote')
}

/** Torna al simulatore. */
export function useSimulator(): Promise<void> {
  return invoke<void>('use_simulator')
}

/** Cerca di nuovo il dispositivo USB. */
export function retryDevice(): Promise<void> {
  return invoke<void>('retry_device')
}

/** Registrazioni salvate sul dispositivo remoto. */
export function remoteRecordings(): Promise<RemoteRecording[]> {
  return invoke<RemoteRecording[]>('remote_recordings')
}

/** Scarica una registrazione remota; restituisce il percorso del file locale. */
export function downloadRecording(name: string): Promise<string> {
  return invoke<string>('download_recording', { name })
}

export function deleteRecording(name: string): Promise<void> {
  return invoke<void>('delete_recording', { name })
}
